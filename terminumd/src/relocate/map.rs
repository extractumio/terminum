// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What `terminum relocate` makes of each stored place (terminum-lifecycle.md AC-297): a map of servers
//! (`<name>:<socket>`, `local` the server's own machine) and the servers or hosts dropped. Pane keys, key prefixes,
//! server ids and web panes' keys are judged by their server; a host name alone (a project's, a run's, a message's)
//! by the name the server map gives its servers.

use std::collections::{BTreeMap, BTreeSet};

/// The name of the server's own machine in keys and ids.
pub const LOCAL: &str = "local";

/// What becomes of one stored value.
#[derive(Clone, Debug, PartialEq)]
pub enum Fate {
    /// it names nothing the maps touch
    Same,
    To(String),
    /// it names a dropped server or host: its row, entry or folder goes
    Drop,
}

#[derive(Debug, Default)]
pub struct Map {
    /// server id → its new id, None: dropped
    servers: BTreeMap<String, Option<String>>,
    /// hosts dropped whole
    dropped_hosts: BTreeSet<String>,
    /// host name → its new name, from the server map
    hosts: BTreeMap<String, String>,
}

/// A server id's (name, socket), each a settings name (letters, digits, `-`, `_`, `.`).
pub fn split_id(id: &str) -> Option<(&str, &str)> {
    let (name, socket) = id.split_once(':')?;
    (crate::settings::is_name(name) && crate::settings::is_name(socket)).then_some((name, socket))
}

fn id_of(arg: &str) -> Result<String, String> {
    split_id(arg).map(|_| arg.to_string()).ok_or_else(|| format!("{arg:?} is no server: <name>:<socket>, name `local` for the server's own machine"))
}

impl Map {
    /// From `--server OLD=NEW` and `--drop NAME|ID`; Err: a map that cannot be followed.
    pub fn new(servers: &[String], drops: &[String]) -> Result<Map, String> {
        let mut m = Map::default();
        for d in drops {
            if d.contains(':') {
                m.servers.insert(id_of(d)?, None);
            } else if crate::settings::is_name(d) {
                m.dropped_hosts.insert(d.clone());
            } else {
                return Err(format!("{d:?} is neither a host nor a server to drop"));
            }
        }
        let mut targets = BTreeSet::new();
        for pair in servers {
            let (old, new) = pair.split_once('=').ok_or_else(|| format!("--server {pair:?}: OLD=NEW, as local:terminum=devbox:terminum"))?;
            let (old, new) = (id_of(old)?, id_of(new)?);
            if m.servers.contains_key(&old) || m.dropped_hosts.contains(name(&old)) {
                return Err(format!("{old} is named twice"));
            }
            if name(&old) == LOCAL && name(&new) == LOCAL {
                return Err(format!("{old}: a server of the old machine cannot stay `local`: map it to a host's server or drop it"));
            }
            if !targets.insert(new.clone()) {
                return Err(format!("two servers map to {new}"));
            }
            if let Some(was) = m.hosts.insert(name(&old).to_string(), name(&new).to_string()).filter(|w| w != name(&new)) {
                return Err(format!("host {} maps to both {was} and {}: its projects and messages would have two machines", name(&old), name(&new)));
            }
            m.servers.insert(old, Some(new));
        }
        for t in &targets {
            if m.servers.contains_key(t) {
                return Err(format!("{t} is mapped and mapped to: relocate once for each step"));
            }
            if m.dropped_hosts.contains(name(t)) {
                return Err(format!("{t} is a server of dropped host {}", name(t)));
            }
        }
        Ok(m)
    }

    /// Refusals that need what the source holds: `seen` every server id it names, `private` its own tmux's id,
    /// `host_socket(name)` the tmux socket the source's settings give host `name` (a host's is `default`).
    pub fn check(&self, seen: &BTreeSet<String>, private: &str, host_socket: impl Fn(&str) -> String) -> Result<(), String> {
        let open: Vec<&str> = seen.iter().filter(|s| name(s) == LOCAL && self.server(s) == Fate::Same).map(String::as_str).collect();
        if !open.is_empty() {
            return Err(format!("the old machine's servers must be mapped to a host's (--server) or dropped (--drop): {}", open.join(", ")));
        }
        for (old, new) in self.servers.iter().filter_map(|(o, n)| Some((o, n.as_ref()?))) {
            if let Some((host, socket)) = split_id(new).filter(|(h, _)| *h != LOCAL)
                && socket != host_socket(host) {
                return Err(format!("{old} cannot become {new}: terminum reaches host {host}'s tmux on socket {}, so those keys would name no server", host_socket(host)));
            }
            if new == private {
                return Err(format!("{old} cannot become {new}: that is the new server's own tmux, which starts empty"));
            }
            if seen.contains(new) && self.server(new) == Fate::Same {
                return Err(format!("{old} cannot become {new}: the state already names {new}, and their panes would merge"));
            }
        }
        Ok(())
    }

    /// A server id's fate.
    pub fn server(&self, id: &str) -> Fate {
        match self.servers.get(id) {
            Some(Some(new)) => Fate::To(new.clone()),
            Some(None) => Fate::Drop,
            None if self.dropped_hosts.contains(name(id)) => Fate::Drop,
            None => Fate::Same,
        }
    }

    /// A host name's fate (`local` for the server's own machine).
    pub fn host(&self, host: &str) -> Fate {
        if self.dropped_hosts.contains(host) {
            return Fate::Drop;
        }
        self.hosts.get(host).map_or(Fate::Same, |h| Fate::To(h.clone()))
    }

    /// The same for a column where NULL is the server's own machine.
    pub fn host_or_local(&self, host: Option<&str>) -> Fate {
        match self.host(host.unwrap_or(LOCAL)) {
            Fate::To(h) if h == LOCAL => Fate::To(String::new()),
            f => f,
        }
    }

    /// A pane key's fate (`tmux:<name>:<socket>:%N`); anything else is Same.
    pub fn key(&self, key: &str) -> Fate {
        let Some((host, socket, pane)) = crate::tmux::parse_key(key) else { return Fate::Same };
        self.under(&format!("{host}:{socket}"), |id| format!("tmux:{id}:{pane}"))
    }

    /// A key prefix's fate (`tmux:<name>:<socket>:`, the servers' identities' keys).
    pub fn prefix(&self, prefix: &str) -> Fate {
        let Some(id) = prefix.strip_prefix("tmux:").and_then(|p| p.strip_suffix(':')).filter(|id| split_id(id).is_some()) else { return Fate::Same };
        self.under(id, |id| format!("tmux:{id}:"))
    }

    /// A pane's state key as workspaces.json keeps it: a pane key or a web pane's `web:["<host>","<id>"]` ("" this
    /// machine), whose id may itself be a pane key.
    pub fn state_key(&self, key: &str) -> Fate {
        let Some(inner) = key.strip_prefix("web:") else { return self.key(key) };
        let Ok([host, id]) = serde_json::from_str::<[String; 2]>(inner) else { return Fate::Same };
        let host = match self.host(if host.is_empty() { LOCAL } else { &host }) {
            Fate::Drop => return Fate::Drop,
            Fate::To(h) => if h == LOCAL { String::new() } else { h },
            Fate::Same => host,
        };
        let id = match self.key(&id) {
            Fate::Drop => return Fate::Drop,
            Fate::To(k) => k,
            Fate::Same => id,
        };
        let new = format!("web:{}", serde_json::to_string(&[&host, &id]).expect("json"));
        if new == key { Fate::Same } else { Fate::To(new) }
    }

    fn under(&self, id: &str, make: impl Fn(&str) -> String) -> Fate {
        match self.server(id) {
            Fate::To(new) => Fate::To(make(&new)),
            f => f,
        }
    }
}

/// A server id's name.
pub fn name(id: &str) -> &str {
    id.split_once(':').map_or(id, |(n, _)| n)
}
