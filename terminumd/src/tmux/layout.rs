// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The session list (AC-01, AC-39): one `list-panes -a` per server, turned into the page's
//! groups (a tmux session each; a host's group is named after the host) and rows (a pane
//! each, panes after a window's first shifted in under it), with coding agents' states
//! read from their screens' last rows when their title changed or 6 s passed.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use serde_json::{json, Value};

use super::agentstate::{self, States};
use super::hookstate::Hooks;
use super::server::{Link, Server, Status, HOST_SESSION};
use super::titles::{self, PaneFields, LIST_PANES_FORMAT};

/// What a server's list read gives: its groups and the pane -> session map.
pub struct Read {
    pub groups: Vec<Value>,
    pub panes: HashMap<String, String>,
    /// every pane key, for workspace expiry (AC-71)
    pub keys: Vec<String>,
    /// every pane key of the server, of a session not shown too: a pane not here closed
    pub every: Vec<String>,
    /// every session the server has, shown or not: name and `$id` (a host's offer, AC-89)
    pub sessions: Vec<(String, String)>,
}

/// Confirm a possible close without the titles, paths and commands that can break a list
/// row (AC-92). Each pane maps to whether any session showing it is attached (AC-89).
pub async fn inventory(server: &Server) -> Option<HashMap<String, bool>> {
    let epoch = server.epoch();
    let rows = server.run("list-panes -a -F '#{pane_id}\t#{session_name}'").await.ok()?;
    if server.epoch() != epoch || rows.is_empty() {
        return None;
    }
    parse_inventory(server, &rows)
}

fn parse_inventory(server: &Server, rows: &[String]) -> Option<HashMap<String, bool>> {
    let mut panes = HashMap::new();
    for row in rows {
        let (pane, session) = row.split_once('\t')?;
        let key = server.key(pane);
        super::parse_key(&key)?;
        if session.is_empty() {
            return None;
        }
        *panes.entry(key).or_insert(false) |= server.shows(session);
    }
    Some(panes)
}

/// Reads `server`'s panes; `theme(session)` names the theme a session wears (its dot); `ending`:
/// the panes whose hooks ended a turn that waits (page/turns.rs).
pub async fn read(server: &Arc<Server>, states: &Mutex<States>, hooks: &Hooks, ending: &HashMap<String, bool>, home: &str, theme: impl Fn(&str) -> String) -> Result<Read, String> {
    let lines = server.run(format!("list-panes -a -F '#{{pane_id}}\t{LIST_PANES_FORMAT}'")).await?;
    let mut every = Vec::new();
    let mut all = Vec::new();
    for (id, fields) in lines.iter().filter_map(|line| line.split_once('\t')) {
        // A row's title or path can prevent its fields from parsing; its pane ID still counts.
        let key = server.key(id);
        if super::parse_key(&key).is_some() {
            every.push(key);
        }
        all.extend(titles::parse_list_panes(fields));
    }
    let mut sessions: Vec<(String, String)> = Vec::new();
    for p in &all {
        if !sessions.iter().any(|(n, _)| *n == p.session) {
            sessions.push((p.session.clone(), p.session_id.clone()));
        }
    }
    // a host shows the session terminumd holds there and those the user attached, never the
    // host's others (OQ-81, AC-89)
    let panes: Vec<PaneFields> = all.into_iter().filter(|p| server.shows(&p.session)).collect();
    let (agents, views, behind) = agent_states(server, states, hooks, ending, &panes).await;
    // a restored pane's title (AC-15) gives way once a coding agent runs there again: its own
    for p in panes.iter().filter(|p| !p.restored_title.is_empty() && titles::agent_of(&p.command).is_some()) {
        let (s, pane) = (server.clone(), p.pane_id.clone());
        tokio::spawn(async move { s.run(format!("set -pqu -t {} @tm-title", super::args::word(&pane))).await });
    }
    let live: Vec<String> = panes.iter().map(|p| server.key(&p.pane_id)).collect();
    hooks.retain(&server.key(""), &live);
    states.lock().retain(&server.key(""), &live);
    let mut groups: Vec<Value> = Vec::new();
    let mut map = HashMap::new();
    let mut keys = Vec::new();
    let mut by_session: Vec<(String, Vec<&PaneFields>)> = Vec::new();
    for p in &panes {
        map.insert(p.pane_id.clone(), p.session.clone());
        keys.push(server.key(&p.pane_id));
        match by_session.iter_mut().find(|(s, _)| *s == p.session) {
            Some((_, v)) => v.push(p),
            None => by_session.push((p.session.clone(), vec![p])),
        }
    }
    for (session, mut ps) in by_session {
        ps.sort_by_key(|p| (p.window_index, p.pane_index));
        let profile = theme(&session);
        let mut items = Vec::new();
        let mut panes_of = Vec::new();
        let mut i = 0;
        while i < ps.len() {
            let w = ps[i].window_id.clone();
            let n = ps[i..].iter().take_while(|p| p.window_id == w).count();
            for (k, p) in ps[i..i + n].iter().enumerate() {
                let it = titles::item(p, k + 1, n, home);
                let key = server.key(&p.pane_id);
                let state = agents.get(&p.pane_id).copied().flatten();
                // the hooks say what runs and does (AC-39), else the program's name and the screen
                let hook = views.get(&p.pane_id);
                let agent = it.agent.or(hook.as_ref().map(|h| h.agent)).or_else(|| agents.contains_key(&p.pane_id).then_some("codex"));
                let mut row = json!({
                    "id": key, "title": it.title, "sub": it.sub, "index": p.window_index.to_string(), "dir": p.path,
                    "pane": it.pane, "host": (!server.is_local()).then(|| server.name.clone()),
                    "profile": profile, "agent": agent, "shell": it.shell && !p.alternate_on,
                    "state": state.map(|s| s.as_str()), "window": p.window_id, "alt": p.alternate_on,
                });
                // the folder its coding agent works in when not the pane's (a worktree it moved to, AC-51)
                if let Some(d) = hooks.cwd(&key).filter(|d| *d != p.path) {
                    row["agentFolder"] = json!(titles::tilde(&d, home));
                    row["agentDir"] = json!(d);
                }
                // its session's compactions, one dot each by the terminal (AC-293)
                let compactions = hooks.compactions(&key);
                if compactions > 0 {
                    row["compactions"] = json!(compactions);
                }
                // done, a shell, a monitor or a task it started still running (its quiet mark)
                if behind.contains(&p.pane_id) && state == Some(agentstate::State::Done) {
                    row["background"] = json!(true);
                }
                if let Some(h) = hook.filter(|h| h.state != agentstate::State::Done) {
                    for (k, v) in [("tool", &h.tool), ("why", &h.why)] {
                        if !v.is_empty() { row[k] = json!(v); }
                    }
                    if h.subagents > 0 { row["subagents"] = json!(h.subagents); }
                    if h.turn_over { row["turnOver"] = json!(true); }
                }
                items.push(row);
                panes_of.push(*p);
            }
            i += n;
        }
        let items = quick_rows(server, items, &panes_of);
        let users = server.users(&session);
        let label = if server.is_local() || users { session.clone() } else { server.name.clone() };
        let mut g = json!({
            "kind": "tmux", "label": label, "session": (!server.is_local()).then(|| session.clone()), "attach": attach_command(server, &session),
            "where": "", "host": (!server.is_local()).then(|| server.name.clone()), "server": server.id(),
            "wid": format!("{}/{session}", server.group_prefix()), "new": "New window", "pool": null, "items": items,
        });
        if users {
            attached_fields(&mut g, server);
        }
        groups.push(g);
    }
    Ok(Read { groups, panes: map, keys, every, sessions })
}

/// Quick shells (AC-88): the rows of a window marked `@tm-quick %N`, whose pane %N is in the
/// same session and not in a quick shell itself, get `quickOf` (the page lists them under
/// %N's), and %N's row names the first such window (`quick`, `quickSide`). Any other mark (the
/// pane gone, a second quick shell) leaves an ordinary window. Rows keep tmux's order.
fn quick_rows(server: &Server, mut items: Vec<Value>, panes: &[&PaneFields]) -> Vec<Value> {
    let mut of_window: HashMap<&str, usize> = HashMap::new();     // quick window -> its parent row
    let mut has: std::collections::HashSet<usize> = std::collections::HashSet::new();
    for p in panes {
        if p.quick_for.is_empty() || of_window.contains_key(p.window_id.as_str()) {
            continue;
        }
        let parent = panes.iter().position(|x| x.pane_id == p.quick_for && x.window_id != p.window_id && x.quick_for.is_empty());
        if let Some(i) = parent.filter(|i| !has.contains(i)) {
            has.insert(i);
            of_window.insert(p.window_id.as_str(), i);
            items[i]["quick"] = json!(server.key(&p.pane_id));
            items[i]["quickSide"] = json!(match p.quick_side.as_str() { "left" => "left", "right" => "right", _ => "bottom" });
        }
    }
    for (row, p) in items.iter_mut().zip(panes) {
        if let Some(&i) = of_window.get(p.window_id.as_str()) {
            row["quickOf"] = json!(server.key(&panes[i].pane_id));
            if let Some(sub) = row["sub"].as_array_mut() {
                sub.insert(0, json!("quick shell"));
            }
        }
    }
    items
}

/// An attached session's group (AC-89): which of the user's tmux servers it is on (the page
/// tells them apart by `server`); its label is its name, so no session chip.
fn attached_fields(g: &mut Value, server: &Server) {
    g["where"] = json!(if server.socket == "default" { "tmux".to_string() } else { format!("tmux -L {}", server.socket) });
    g["attached"] = json!(server.socket);
    g["session"] = Value::Null;
}

/// The group of an attached session that does not run (AC-89): it attaches when it appears; its
/// [+] starts it.
pub fn absent_group(server: &Server, session: &str, why: &str) -> Value {
    let host = (!server.is_local()).then(|| server.name.clone());
    let mut g = json!({"kind": "tmux", "label": session, "session": null, "attach": attach_command(server, session), "host": host,
        "server": server.id(), "wid": format!("{}/{session}", server.group_prefix()), "new": "Start session", "pool": null, "items": [],
        "state": "absent", "why": why});
    attached_fields(&mut g, server);
    g
}

/// The group a host shows while it is not attached (AC-81): its state and why; no new window
/// while there is no tmux to make it in.
pub fn host_group(server: &Server, files: Option<&str>) -> Value {
    let status = server.status.lock().clone();
    let (state, why) = match &status {
        Status::Attached => ("attached", server.held.lock().clone().unwrap_or_default()),
        Status::Connecting => ("reconnecting", "connecting".to_string()),
        Status::Reconnecting { why, retry_s } => ("reconnecting", format!("reconnecting ({retry_s} s){}", if why.is_empty() { String::new() } else { format!(": {why}") })),
        Status::Failed { why } | Status::Stopped { why } => ("failed", why.clone()),
        Status::Off => ("off", "off".to_string()),
    };
    json!({"kind": "tmux", "label": server.name, "session": HOST_SESSION, "attach": attach_command(server, HOST_SESSION), "where": "", "host": server.name, "server": server.id(),
           "wid": format!("{}/{}", server.name, HOST_SESSION),
           "new": (state == "attached").then_some("New window"), "pool": null, "items": [], "state": state, "why": why, "files": files, "reconnect": matches!(status, Status::Stopped { .. })})
}

/// One word for a POSIX shell and zsh: as is when plain, else single-quoted (a leading `=` too:
/// zsh reads `=main` as the path of a program named main).
pub(crate) fn sh(s: &str) -> String {
    if !s.is_empty() && !s.starts_with('=') && s.chars().all(|c| c.is_ascii_alphanumeric() || "@%_+=:,./-".contains(c)) {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// The command that attaches another terminal to `session` (the group's copy button):
/// `tmux -L <socket> attach -t <session>` here, `ssh -t <recipe> 'tmux attach -t terminum'` on a host.
pub fn attach_command(server: &Server, session: &str) -> String {
    let attach = format!("tmux attach -t {}", sh(&format!("={session}")));
    match &server.link {
        Link::Local { socket, .. } if socket == "default" => attach,
        Link::Local { socket, .. } => format!("tmux -L {} attach -t {}", sh(socket), sh(&format!("={session}"))),
        Link::Ssh { args, .. } => {
            let recipe: Vec<String> = super::super::hosts::recipe::argv(args).iter().map(|a| sh(a)).collect();
            // in double quotes when nothing in it would expand there: the inner quotes stay readable
            let remote = if attach.contains(['"', '$', '`', '\\', '!']) { sh(&attach) } else { format!("\"{attach}\"") };
            format!("ssh -t {} {remote}", recipe.join(" "))
        }
    }
}

/// Whether pane `p` runs a coding agent by its program, title or window's name.
fn named_agent(p: &PaneFields) -> bool {
    titles::agent_of(&p.command).is_some() || agentstate::claude_marked(&p.pane_title)
        || titles::agent_of_window(&p.window_name, &p.command).is_some()
}

/// Whether pane `p` may run Codex installed with npm (its program is `node`): its screen says.
fn maybe_codex(p: &PaneFields) -> bool {
    p.command.trim() == "node"
}

/// The hooks' state while it holds (AC-39), no screen read for that pane; but a wait they said
/// gives way to a screen that shows the agent at work (an approval answered fires no event until
/// its tool ends), and a Stop whose turn waits (`ending`) to a footer that counts a shell or an
/// agent it started, still running in the background (its screen read then, only its footer;
/// past BACKGROUND_LIMIT, `ending`'s true, only an agent; then, done, its footer is read every
/// STATE_EVERY while it counts a shell, a monitor or a task, for the row's mark).
/// Also the hooks' views, by pane, for the rows, and the panes done with work in the background.
async fn agent_states(server: &Server, states: &Mutex<States>, hooks: &Hooks, ending: &HashMap<String, bool>, panes: &[PaneFields])
    -> (HashMap<String, Option<agentstate::State>>, HashMap<String, super::hookstate::View>, HashSet<String>) {
    use agentstate::State::{Done, Failed, Waiting, Working};
    let now = Instant::now();
    let (mut held, mut read, mut ended, mut behind) = (HashMap::new(), Vec::new(), Vec::new(), HashSet::new());
    let mut counted = Vec::new();
    {
        let mut g = states.lock();
        for p in panes {
            let key = server.key(&p.pane_id);
            match hooks.view(&key, &p.command, now) {
                Some(h) => {
                    let done = h.state == Done && h.agent == "claude";
                    let lingers = if done { g.lingers(&key, now) } else { g.linger(&key, now, false); None };
                    if h.state == Waiting || h.state == Failed {    // answered with no event; a refusal's words say more
                        read.push(p);
                    } else if let Some(&late) = ending.get(&key).filter(|_| done) {
                        ended.push((p, late));
                    } else if lingers == Some(true) {
                        ended.push((p, true));
                    } else if lingers == Some(false) {
                        behind.insert(p.pane_id.clone());
                    }
                    if h.subagents > 0 && h.agent == "claude" {   // Codex's Stop ends its turn, and it lists none
                        counted.push((p, h.check_subs));
                    }
                    held.insert(p.pane_id.clone(), h);
                }
                None => read.push(p),
            }
        }
    }
    // the screens and the stopped panes' footers asked at once: one round trip over ssh, not two
    let counted_panes: Vec<&PaneFields> = counted.iter().map(|(p, _)| *p).collect();
    let ((mut out, seen), footers, counted_rows) = tokio::join!(screen_states(server, states, &read, now), background(server, &ended), captured(server, &counted_panes));
    behind.extend(seen);
    // panes with subagents counted: how many Claude Code lists; after a Stop, whether any runs:
    // an interrupted, killed or failed one fires no SubagentStop (AC-39)
    for ((p, check), rows) in counted.iter().zip(counted_rows) {
        let Ok(rows) = rows else { continue };
        if *check && !agentstate::agents_run(&rows) {
            hooks.drop_ghosts(&server.key(&p.pane_id));
        } else if let Some(h) = held.get_mut(&p.pane_id) {
            h.subagents = h.subagents.max(agentstate::listed_agents(&rows));
        }
    }
    let mut busy = HashSet::new();
    {
        let mut g = states.lock();
        for ((p, late), footer) in ended.iter().zip(footers) {
            let key = server.key(&p.pane_id);
            let (keeps, mark) = agentstate::after_stop(*late, footer);
            if keeps {
                busy.insert(p.pane_id.clone());
            }
            if let Some(on) = mark {
                g.linger(&key, now, on);
            }
            if g.lingers(&key, now).is_some() {
                behind.insert(p.pane_id.clone());
            }
        }
    }
    for (id, h) in &held {
        let screen_wins = match (h.state, out.get(id).copied().flatten()) {
            (Waiting, Some(Working)) => !h.turn_over,      // answered with no event
            (Failed, Some(Waiting)) => true,               // a refusal: the user decides
            _ => false,
        };
        if !screen_wins {
            out.insert(id.clone(), Some(if h.state == Done && busy.contains(id) { Working } else { h.state }));
        }
    }
    (out, held, behind)
}

/// What the Claude Code footers of `panes` count in the background, read now (no cached read: one
/// from before the turn would say nothing); None for a pane that could not be read.
async fn background(server: &Server, panes: &[(&PaneFields, bool)]) -> Vec<Option<agentstate::Background>> {
    let panes: Vec<&PaneFields> = panes.iter().map(|(p, _)| *p).collect();
    captured(server, &panes).await.into_iter().map(|a| a.ok().map(|rows| agentstate::background_tasks(&rows))).collect()
}

/// The screens of `panes`, read now.
async fn captured(server: &Server, panes: &[&PaneFields]) -> Vec<Result<Vec<String>, String>> {
    let Some(client) = server.reader().filter(|_| !panes.is_empty()) else { return panes.iter().map(|_| Err(String::new())).collect() };
    client.run_all(panes.iter().map(|p| format!("capture-pane -p -J -t {}", p.pane_id)).collect()).await
}

/// Agent states of the panes that run a coding agent, read only when due; a `node` pane is one
/// while its last read screen is Codex's (its state is `None` otherwise, as for any program).
async fn screen_states(server: &Server, states: &Mutex<States>, panes: &[&PaneFields], now: Instant)
    -> (HashMap<String, Option<agentstate::State>>, HashSet<String>) {
    let (mut out, mut behind) = (HashMap::new(), HashSet::new());
    // not due, not asked or no answer: as last read, never "no state", which would end a turn (AC-132);
    // true when it is an agent's pane
    let as_last_read = |g: &States, p: &PaneFields, out: &mut HashMap<String, Option<agentstate::State>>| {
        let key = server.key(&p.pane_id);
        let agent = named_agent(p) || g.codex(&key);
        if agent {
            out.insert(p.pane_id.clone(), g.last(&key));
        }
        agent
    };
    let mut due = Vec::new();
    for &p in panes {
        if !named_agent(p) && !maybe_codex(p) {
            continue;
        }
        let key = server.key(&p.pane_id);
        let g = states.lock();
        if g.due(&key, &p.pane_title, now, p.window_activity) {
            due.push(p);
        } else if as_last_read(&g, p, &mut out) && g.behind(&key) {
            behind.insert(p.pane_id.clone());
        }
    }
    if due.is_empty() {
        return (out, behind);
    }
    let Some(client) = server.reader() else {
        let g = states.lock();
        for p in &due {
            as_last_read(&g, p, &mut out);
        }
        return (out, behind);
    };
    let lines: Vec<String> = due.iter().map(|p| format!("capture-pane -p -J -t {}", p.pane_id)).collect();
    let answers = client.run_all(lines).await;
    for (p, a) in due.iter().zip(answers) {
        let key = server.key(&p.pane_id);
        let unanswered = a.as_ref().err().is_some_and(|e| client.no_answer(e));
        let rows = a.ok();
        let mut g = states.lock();
        if unanswered {
            as_last_read(&g, p, &mut out);
            continue;
        }
        let codex = !named_agent(p) && rows.as_deref().map_or(g.codex(&key), agentstate::codex_screen);
        // a pane that cannot be read shows no state this time (AC-39 failure)
        let read = rows.map(|rows| g.limited(&key, agentstate::read(&p.pane_title, &rows), now));
        if let Some(r) = read {
            g.store(&key, &p.pane_title, now, p.window_activity, r, codex);
        }
        if named_agent(p) || codex {
            out.insert(p.pane_id.clone(), read.map(|r| r.0));
            if read.is_some_and(|r| r.1) {
                behind.insert(p.pane_id.clone());
            }
        }
    }
    (out, behind)
}

/// Every pane listed once (AC-89): a tmux server reached twice (two hosts that are one machine,
/// a host that is this Mac: the same `identity` by server id) or a window in two of its sessions
/// (grouped sessions, a linked window) shows its panes in the first group of the list only; a
/// group left without rows says where they are, and offers no new window.
pub fn once_each(groups: &mut [Value], identity: &HashMap<String, String>) {
    let mut seen: HashMap<(String, String), String> = HashMap::new();     // (identity, %N) -> where it is shown
    for g in groups.iter_mut() {
        let Some(id) = g["server"].as_str().and_then(|s| identity.get(s)) else { continue };
        let label = g["label"].as_str().unwrap_or_default();
        let place = match (g["host"].as_str(), g["session"].as_str()) {
            (Some(h), Some(s)) if h == label => format!("{h}'s {s}"),
            (Some(h), _) => format!("{label} on {h}"),
            _ => label.to_string(),
        };
        let Some(items) = g["items"].as_array_mut().filter(|a| !a.is_empty()) else { continue };
        let mut elsewhere = None;
        items.retain(|it| {
            let pane = it["id"].as_str().and_then(|k| k.rsplit_once(':')).map_or("", |(_, p)| p);
            match seen.get(&(id.clone(), pane.to_string())) {
                Some(at) => {
                    elsewhere.get_or_insert_with(|| at.clone());
                    false
                }
                None => {
                    seen.insert((id.clone(), pane.to_string()), place.clone());
                    true
                }
            }
        });
        if items.is_empty() && let Some(at) = elsewhere {
            g["state"] = json!("absent");
            g["why"] = json!(format!("the same tmux as {at}: shown there"));
            g["new"] = Value::Null;
        }
    }
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
