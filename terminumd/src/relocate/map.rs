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
    /// the panes a project scope removes (projects.rs), by their old keys
    panes: Panes,
    /// the old machine's servers stay its own (--same-machine)
    same_machine: bool,
    /// the name its servers no --server maps and no --drop names are history under (--history)
    history: Option<String>,
}

impl Panes {
    /// Whether pane key `key` (an old one) goes with a removed project.
    pub fn gone(&self, key: &str) -> bool {
        match self {
            Panes::All => false,
            Panes::Keep(kept, _) => !kept.contains(key),
            Panes::Drop(gone) => gone.contains(key),
        }
    }
}

/// Which panes go with the projects a relocation removes: all but the kept ones, or the named ones.
#[derive(Debug, Default)]
pub enum Panes {
    #[default]
    All,
    /// --keep-project: (the kept panes' old keys, the same after the server map)
    Keep(BTreeSet<String>, BTreeSet<String>),
    /// --drop-project: the removed panes' old keys
    Drop(BTreeSet<String>),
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
    /// From `--server OLD=NEW`, `--drop NAME|ID`, `--same-machine` and `--history NAME`; Err: a map that cannot be
    /// followed.
    pub fn new(servers: &[String], drops: &[String], same_machine: bool, history: Option<&str>) -> Result<Map, String> {
        let mut m = Map { same_machine, history: history.map(str::to_string), ..Map::default() };
        if let Some(h) = history {
            if same_machine {
                return Err("--history keeps the old machine's sessions as history on another server: --same-machine keeps them its own".into());
            }
            if h == LOCAL || !crate::settings::is_name(h) {
                return Err(format!("--history {h}: {}: name the old machine by a name no host has", if h == LOCAL { "the server's own machine is `local`" } else { "not a host's name" }));
            }
        }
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
            if name(&new) != LOCAL {
                crate::hosts::recipe::name_ok(name(&new)).map_err(|e| format!("--server {pair}: {e}"))?;
            }
            if m.servers.contains_key(&old) || m.dropped_hosts.contains(name(&old)) {
                return Err(format!("{old} is named twice"));
            }
            if same_machine && name(&old) == LOCAL {
                return Err(format!("--server {pair}: --same-machine keeps the old machine's servers as they are; map only hosts' servers"));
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
        if let Some(h) = history.filter(|h| m.names_host(h) || targets.iter().any(|t| name(t) == *h)) {
            return Err(format!("--history {h}: the map names host {h}: name the old machine by a name no host has"));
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

    /// Drops `hosts` whole too (a project scope's hosts no kept project, agent or pane names).
    pub fn drop_hosts(&mut self, hosts: impl IntoIterator<Item = String>) {
        self.dropped_hosts.extend(hosts);
    }

    /// Whether host `host` is named by the user's map, as an old server's or a dropped one.
    pub fn names_host(&self, host: &str) -> bool {
        self.dropped_hosts.contains(host) || self.servers.keys().any(|id| name(id) == host)
    }

    /// Whether the old machine's own NULL or `local` stays the server's own machine for runs that were there: no
    /// server of it becomes a host's and it is not the same machine (`--history`, `--drop`).
    pub fn machine_left(&self) -> bool {
        !self.same_machine && !self.hosts.contains_key(LOCAL)
    }

    /// The history key of pane key `key` (an old one): `tmux:<history>:<socket>:%N` for a pane of the old machine's
    /// server that no --server maps and no --drop names and no project scope removes.
    pub fn history_key(&self, key: &str) -> Option<String> {
        if self.pane_gone(key) {
            return None;
        }
        self.history_of(key)
    }

    /// The same by its server alone.
    fn history_of(&self, key: &str) -> Option<String> {
        let h = self.history.as_deref()?;
        let (host, socket, pane) = crate::tmux::parse_key(key)?;
        (host == LOCAL && !self.servers.contains_key(&format!("{host}:{socket}"))).then(|| format!("tmux:{h}:{socket}:{pane}"))
    }

    /// The panes a project scope removes; set after the server map, whose rewrite of the kept keys it reads.
    pub fn set_panes(&mut self, panes: Panes) {
        self.panes = match panes {
            Panes::Keep(kept, _) => {
                let after = kept.iter().map(|k| match self.server_key(k) { Fate::To(new) => new, _ => self.history_of(k).unwrap_or_else(|| k.clone()) }).collect();
                Panes::Keep(kept, after)
            }
            p => p,
        };
    }

    /// Whether pane state key `key` (an old one) goes with a removed project: in a keep scope, any key not kept.
    pub fn pane_gone(&self, key: &str) -> bool {
        self.panes.gone(key)
    }

    /// Whether a project scope removes what belongs to no project (a keep scope's rule).
    pub fn unowned_goes(&self) -> bool {
        matches!(self.panes, Panes::Keep(..))
    }

    /// Whether a project scope removes panes.
    pub fn scoped(&self) -> bool {
        !matches!(self.panes, Panes::All)
    }

    /// Whether a value of the rewritten copy names a removed pane (the leftover check's).
    pub fn pane_left(&self, value: &str) -> bool {
        match &self.panes {
            Panes::All => false,
            Panes::Keep(_, after) => crate::tmux::parse_key(value).is_some() && !after.contains(value),
            Panes::Drop(gone) => gone.contains(value),
        }
    }

    /// Refusals that need what the source holds: `seen` every server id it names, `private` its own tmux's id,
    /// `hosts` every host name it holds, `host_socket(name)` the tmux socket the source's settings give host `name`
    /// (a host's is `default`).
    pub fn check(&self, seen: &BTreeSet<String>, private: &str, hosts: &BTreeSet<String>, host_socket: impl Fn(&str) -> String) -> Result<(), String> {
        if let Some(h) = self.history.as_ref().filter(|h| hosts.contains(*h)) {
            return Err(format!("--history {h}: the state names a host {h}: name the old machine by a name no host has"));
        }
        let open: Vec<&str> = seen.iter().filter(|s| name(s) == LOCAL && self.server(s) == Fate::Same).map(String::as_str).collect();
        if !open.is_empty() && !self.same_machine {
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

    /// A server id's fate; a history server's is Drop: what is not a record of it goes (`history_key`).
    pub fn server(&self, id: &str) -> Fate {
        match self.servers.get(id) {
            Some(Some(new)) => Fate::To(new.clone()),
            Some(None) => Fate::Drop,
            None if self.dropped_hosts.contains(name(id)) => Fate::Drop,
            None if self.history.is_some() && name(id) == LOCAL => Fate::Drop,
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

    /// A pane key's fate (`tmux:<name>:<socket>:%N`): gone with its project, or by its server; anything else is Same.
    pub fn key(&self, key: &str) -> Fate {
        if crate::tmux::parse_key(key).is_some() && self.pane_gone(key) {
            return Fate::Drop;
        }
        self.server_key(key)
    }

    /// The same by its server alone.
    pub fn server_key(&self, key: &str) -> Fate {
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
        // a web pane is a kept project's only as one of its panes
        if self.pane_gone(&id) {
            return Fate::Drop;
        }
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
