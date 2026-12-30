// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Projects' part in terminumd (AC-92, AC-110): the pages told of them, a server's list read
//! and restore applied to them, the page's project actions; the rules stay in projects.rs.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;

use serde_json::{json, Value};

use super::{stored, Closed};
use crate::app::Shared;
use crate::tmux::Server;
use crate::page::{lost_marks, Page};

fn message(app: &Shared) -> String {
    let projects = app.projects.lock();
    let mut items = json!(projects.list());
    for p in items.as_array_mut().into_iter().flatten() {
        if let Some(row) = p["id"].as_str().and_then(|id| app.boss.row(id)) {
            p["boss"] = row;                            // its Boss's seat, the group's first row (terminum-boss.md AC-318)
        }
    }
    json!({"t": "projects", "items": items, "order": projects.list_order()}).to_string()
}

/// A page that connects learns the projects.
pub fn hello(app: &Shared, page: &Page) {
    page.send(message(app));
    crate::tasks::marks::hello(app, page);
}

/// Refresh the projects and board on each page, including after an integration beat.
pub fn broadcast(app: &Shared) {
    app.pages.tell(&message(app));
}

/// Every page learns the projects (after a change).
pub fn tell(app: &Shared) {
    broadcast(app);
    crate::dispatcher::Dispatcher::members_changed(app);   // a session the human put in a project manages it: its crown
}

/// The servers' lists were read and told: the projects those reads changed are told now, after the
/// list without the closed panes (their rows do not stand in their tmux groups meanwhile). Kept until
/// told: a read cut short tells them with the next.
pub fn tell_read(app: &Shared) {
    if app.projects_untold.swap(false, Ordering::AcqRel) {
        tell(app);
    }
}

/// A failed check proves no close. For a detached pane keep its task links and bookmarks,
/// but only a pane still shown keeps its project (AC-89, AC-92).
fn confirmed(server: &Server, missing: &mut Vec<String>, panes: Option<HashMap<String, bool>>, every: &mut Vec<String>) -> HashSet<String> {
    let mut all: HashSet<_> = every.iter().cloned().collect();
    let mut rejected = 0;
    let mut absent = 0;
    missing.retain(|key| {
        let shown = match &panes {
            Some(panes) => match panes.get(key) {
                None => return false,
                Some(shown) => *shown,
            },
            None => true,
        };
        if all.insert(key.clone()) {
            every.push(key.clone());
            absent += 1;
        } else if shown {
            rejected += 1;
        }
        shown
    });
    if rejected + absent > 0 {
        tracing::warn!(event = "projects.incomplete", server = %server.id(), checked = panes.is_some(), rejected, absent);
    }
    all
}

/// A server's list was read with these pane keys, `every` its panes shown or not: those no longer
/// shown leave their projects; the bookmarks of those that closed are orphaned (a session detached
/// keeps its own, and shows them when attached again); the pages are told by `tell_read`.
pub async fn seen(app: &Shared, server: &Server, keys: &[String], every: &mut Vec<String>) {
    let identity = server.identity().await;
    let mut live: HashSet<&str> = keys.iter().map(String::as_str).collect();
    let prefix = server.key("");
    ready(app).await;
    let mut missing = app.projects.lock().missing(&prefix, &live);
    let panes = if missing.is_empty() { None } else { crate::tmux::layout::inventory(server).await };
    let checked: HashSet<_> = missing.iter().cloned().collect();
    let mut all = confirmed(server, &mut missing, panes, every);
    let (changed, closed, left) = {
        let mut p = app.projects.lock();
        // Another page may have added a pane while tmux answered, even longer ago than FRESH.
        let late = p.unchecked(&prefix, &live, &checked);
        if !late.is_empty() {
            app.dirty.notify_one();
        }
        for key in &late {
            if all.insert(key.clone()) {
                every.push(key.clone());
            }
        }
        live.extend(missing.iter().chain(&late).map(String::as_str));
        let (changed, closed) = p.seen(&prefix, identity.as_deref(), &live);
        if changed {
            p.untold.store(true, Ordering::Release);
        }
        (changed, closed, p.fresh_left(&prefix, &live))
    };
    if let Some(wait) = left {
        let dirty = app.dirty.clone();
        tokio::spawn(async move {
            tokio::time::sleep(wait).await;
            dirty.notify_one();                         // the list read again: a closed fresh member goes
        });
    }
    if changed {
        save(app).await;
    }
    if closed == Closed::All {
        crate::tasks::notify::panes_seen(app, &prefix, &[]);         // its pane IDs name other panes now (AC-209)
        links_changed(app, {
            let (a, prefix) = (app.clone(), prefix.clone());
            move |tx, now| {
                // forgotten in the store's turn: an earlier list's word on the old server, still waiting for it, reads them first
                a.dispatcher.closers.forget(&prefix);
                stored::links_dropped(tx, &prefix, now)
            }
        }).await;
    }
    let live = all;
    if closed == Closed::NotLive && app.task_marks.working_gone(&prefix, &live) {
        // a task still IN PROGRESS in a session that closed fails: nobody works on it any more (AC-113); the list
        // goes on without waiting for the store's turn, and a task linked too lately is judged by a later one
        let (app, a, prefix, live) = (app.clone(), app.clone(), prefix.clone(), live.clone());
        tokio::spawn(async move { links_changed(&app, move |tx, now| crate::dispatcher::closed::sessions_closed(tx, &prefix, &live, &a.dispatcher.closers, now)).await });
    }
    lost_marks::orphan(app, move |k| k.starts_with(&prefix) && match closed {
        Closed::None => false,
        Closed::All => true,
        Closed::NotLive => !live.contains(k),
    }).await;
}

/// The server of `prefix` was restored (AC-15; `panes`: old id, new id, its kept panes paired
/// with themselves): its sessions keep their projects and bookmarks, before its lists are read. Unless `identity`
/// says it is the server last seen, the comments' notices waiting there are settled: their agents ended (AC-209).
pub async fn restarted(app: &Shared, prefix: &str, identity: Option<&str>, panes: &[(String, String)]) {
    app.dispatcher.closers.forget(prefix);
    ready(app).await;
    if !app.projects.lock().last_seen(prefix, identity) {
        crate::tasks::notify::panes_seen(app, prefix, &[]);
    }
    if app.projects.lock().restarted(prefix, panes) {
        save(app).await;
        tell(app);
    }
    links_changed(app, {
        let (prefix, panes) = (prefix.to_string(), panes.to_vec());
        move |tx, now| stored::links_restored(tx, &prefix, &panes, now)
    }).await;
    let (a, prefix, panes) = (app.clone(), prefix.to_string(), panes.to_vec());
    lost_marks::told(app, tokio::task::spawn_blocking(move || a.bookmarks.lock().restarted(&prefix, &panes)).await);
}

/// Tasks' links changed with a server (AC-113): the board and the rows' marks hear of it.
async fn links_changed(app: &Shared, f: impl FnOnce(&rusqlite::Transaction, i64) -> Result<usize, String> + Send + 'static) {
    match crate::tasks::api::store(app, move |tx| f(tx, crate::tasks::ops::now())).await {
        Ok(0) => {}
        Ok(_) => crate::tasks::api::told(app, ""),
        Err(e) => tracing::warn!(event = "tasks.links", error = %e),
    }
}

/// A store unread at start read off the async workers, before a server's panes are judged against it.
async fn ready(app: &Shared) {
    let a = app.clone();
    if a.projects.lock().unread()
        && let Ok(Err(e)) = tokio::task::spawn_blocking(move || a.projects.lock().ready()).await
    {
        tracing::warn!(event = "projects.unread", error = %e);
    }
}

/// Written to the store off the async workers.
async fn save(app: &Shared) {
    let a = app.clone();
    if let Ok(Err(e)) = tokio::task::spawn_blocking(move || a.projects.lock().save()).await {
        tracing::warn!(event = "projects.unsaved", error = %e);
    }
}

/// Row `key`'s agent took a message: true when it is a project's session, which goes to its
/// project's top, every page told (AC-92).
pub async fn raise(app: &Shared, key: &str) -> bool {
    ready(app).await;
    if app.projects.lock().of(key).is_none() {
        return false;
    }
    let (a, key) = (app.clone(), key.to_string());
    match crate::http::off(move || a.projects.lock().raise(&key)).await {
        Ok(true) => tell(app),
        Ok(false) => {}
        Err(e) => tracing::warn!(event = "projects.unsaved", error = %e),
    }
    true
}

/// `project {action, …}` from the page's session list (AC-92).
pub async fn handle(app: &Shared, page: &Page, msg: &Value) {
    let s = |k: &str| msg[k].as_str().map(str::to_string);
    let ids = |k: &str| crate::config::strings(&msg[k]);
    let action = s("action").unwrap_or_default();
    let (key, project, given) = (s("id").unwrap_or_default(), s("project"), s("name").filter(|n| !n.trim().is_empty()));
    let name = given.clone().unwrap_or_default();
    let (order, keys) = (ids("ids"), ids("keys"));
    // the pane's host and folder, for a new project's [+]
    let (host, dir) = if action == "add" { crate::page::marks::find_item(&app.layout.read(), &key).map(crate::page::marks::project_of).unwrap_or_default() } else { Default::default() };
    let a = app.clone();
    let done = crate::http::off(move || {
        if matches!(action.as_str(), "add" | "remove") {
            a.boss.may_leave(&key)?;
        }
        let mut ps = a.projects.lock();
        match action.as_str() {
            "add" if crate::tmux::parse_key(&key).is_some() => match project.as_deref() {
                Some(to) => ps.add_to(&key, to, None),
                None => ps.add_new(&key, given.as_deref(), host, dir.unwrap_or_default()).map(|_| ()),
            },
            "remove" => ps.remove(&key),
            "rename" => ps.rename(project.as_deref().unwrap_or(""), &name),
            "delete" => ps.delete(project.as_deref().unwrap_or("")),
            "order" => ps.order(&order),
            "members" => ps.arrange(project.as_deref().unwrap_or(""), &keys),
            _ => Err(format!("Not a project action: {action}")),
        }
    }).await;
    match done {
        Ok(()) => tell(app),
        Err(e) => crate::page::client::error(page, e, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tmux::server::Link;
    use std::sync::Arc;

    #[tokio::test]
    async fn ac92_confirm_members_on_their_own_server() {
        let link = Link::Ssh { ssh: "ssh".into(), args: vec!["devbox.example".into()] };
        let server = Server::new("devbox", "default", link, Arc::default());
        // No connection for the second read. Neither a rejected row nor an absent ID proves closure.
        let mut missing = vec![server.key("%1"), server.key("%2")];
        let mut every = vec![server.key("%1")];
        let panes = crate::tmux::layout::inventory(&server).await;
        assert!(panes.is_none());
        let all = confirmed(&server, &mut missing, panes, &mut every);
        assert_eq!(all.len(), 2);
        assert_eq!(missing, [server.key("%1"), server.key("%2")]);
        assert_eq!(every, missing);
    }

    #[test]
    fn ac92_an_omitted_id_a_detach_a_close_and_a_late_addition() {
        let link = Link::Ssh { ssh: "ssh".into(), args: vec!["devbox.example".into()] };
        let server = Server::new("devbox", "default", link, Arc::default());
        let [a, b, c, d] = ["%1", "%2", "%3", "%4"].map(|id| server.key(id));
        let prefix = server.key("");
        let mut p = super::super::Projects::default();
        let id = p.add_new(&a, None, None, "/a".into()).unwrap();
        p.add_to(&b, &id, None).unwrap();
        p.add_to(&c, &id, None).unwrap();
        let mut live = HashSet::new();
        p.seen(&prefix, Some("same"), &live);
        let mut missing = p.missing(&prefix, &live);
        let checked: HashSet<_> = missing.iter().cloned().collect();
        p.add_to(&d, &id, None).unwrap();
        p.fresh.clear(); // the check took longer than the grace period
        let late = p.unchecked(&prefix, &live, &checked);
        assert_eq!(late.as_slice(), std::slice::from_ref(&d));
        let mut every = vec![];
        let panes = HashMap::from([(a.clone(), true), (b.clone(), false)]);
        let all = confirmed(&server, &mut missing, Some(panes), &mut every);
        live.extend(missing.iter().chain(&late).map(String::as_str));
        p.seen(&prefix, Some("same"), &live);
        assert_eq!(p.of(&a).unwrap().members, [a.clone(), d]);
        assert_eq!(all, HashSet::from([a.clone(), b.clone()]));
        assert_eq!(every, [a, b]);
    }
}
