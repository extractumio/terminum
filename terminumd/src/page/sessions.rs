// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Sessions, windows and panes from the page (AC-07): new window after the shown one in its
//! folder, new session, split, rename, reorder, move to another session, close. Names and
//! folders reach tmux as single quoted arguments with `#` doubled where tmux expands formats
//! (AS-11); a folder with a control character is not used. tmux's refusals are said in words.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::client::{error, reply, request_error};
use super::Page;
use crate::app::Shared;
use crate::restore_srv::Exec;
use crate::tmux::server::{Link, HOST_SESSION};
use crate::tmux::control::Answer;
use crate::tmux::{args, Server};

/// One change to a session's window order at a time (a drag's, a raise's: AC-07, AC-92), so each
/// moves from the order the other left.
static ORDERING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// One new window, session or split a second per page (AC-07).
const NEW_EVERY: Duration = Duration::from_secs(1);

/// The server and session a group id names (`Server::group_prefix`; a bare name is a session
/// of the private server).
pub(super) fn group(app: &Shared, wid: &str) -> Option<(Arc<Server>, String)> {
    match wid.split_once('/') {
        Some(("local", s)) => Some((app.tmux.local.clone(), s.to_string())),
        Some((h, s)) => match h.strip_prefix("local:") {
            Some(socket) => app.tmux.attached(socket),
            None => app.tmux.host(h),
        }.map(|srv| (srv, s.to_string())),
        None if !wid.is_empty() => Some((app.tmux.local.clone(), wid.to_string())),
        None => None,
    }
}

fn home_of(server: &Server) -> String {
    if server.is_local() { crate::config::home().display().to_string() } else { "~".to_string() }
}

/// A pane's folder for a new window there: "~" (with a note) when its name cannot be used.
pub(super) async fn folder_of(server: &Server, pane: &str) -> (String, Option<String>) {
    let cwd = server.run(format!("display -p -t {pane} '#{{pane_current_path}}'")).await.ok().and_then(|l| l.into_iter().next()).unwrap_or_default();
    if cwd.is_empty() {
        return (home_of(server), None);
    }
    match args::check_text(&cwd) {
        Ok(()) => (cwd, None),
        Err(_) => (home_of(server), Some("folder name not usable: opened in ~".to_string())),
    }
}

/// tmux's answer as one line of words.
pub(super) fn said(e: &str) -> String {
    let e = e.lines().next().unwrap_or("").trim();
    if e.is_empty() { "tmux refused it".into() } else { e.to_string() }
}

pub(super) fn allowed_now(page: &Page) -> bool {
    let mut st = page.state.lock();
    if st.last_new.is_some_and(|t| t.elapsed() < NEW_EVERY) {
        return false;
    }
    st.last_new = Some(Instant::now());
    true
}

/// Something new was made: the list has it before the page is told to show it.
async fn created(app: &Shared, page: &Page, asked_on: Option<&str>, server: &Arc<Server>, pane_id: &str, note: Option<String>, request: Option<&Value>) {
    crate::lists::refresh_server(app, server).await;
    let listed = super::marks::find_item(&app.layout.read(), &server.key(pane_id)).is_some();
    page.send_json(&json!({"t": "layout", "groups": app.layout.read().clone()}));
    // the user went on meanwhile, or the list does not have it yet: they stay where they are (AC-132)
    let moved = page.state.lock().shown.as_ref().map(|s| s.key.as_str()) != asked_on;
    let answer = json!({"t": "created", "id": server.key(pane_id), "note": note, "stay": moved || !listed});
    if let Some(request) = request { reply(page, request, answer); } else { page.send_json(&answer); }
}

pub async fn handle(app: &Shared, page: &Arc<Page>, msg: &Value, at: super::client::At) {
    let t = msg["t"].as_str().unwrap_or("");
    let asked_on = at.as_ref().map(|(key, ..)| key.as_str());
    let s = |k: &str| msg[k].as_str().unwrap_or("").to_string();
    if matches!(t, "new" | "newsession" | "split" | "clone" | "projectwindow") && !allowed_now(page) {
        request_error(page, msg, "Wait a second: one new window, session or split a second.");
        return;
    }
    let result = match t {
        "new" => new_window(app, page, at.as_ref(), &s("group")).await,
        "newsession" => new_session(app, page, asked_on, &s("name"), msg).await,
        "split" => split(app, page, asked_on, &s("id"), &s("how")).await,
        "clone" => clone_window(app, page, asked_on, &s("id"), msg["project"].as_str()).await,
        "projectwindow" => project_window(app, page, asked_on, &s("project"), &s("dir")).await,
        "rename" => rename(app, &s("id"), msg["name"].as_str().unwrap_or("")).await,
        "renamegroup" => rename_group(app, &s("group"), &s("name")).await,
        "reorder" => reorder(app, &s("group"), msg["ids"].as_array().cloned().unwrap_or_default()).await,
        "move" => move_window(app, &s("id"), &s("session")).await,
        "kill" => kill(app, &s("id")).await,
        _ => Ok(()),
    };
    match result {
        Ok(()) if matches!(t, "rename" | "renamegroup" | "reorder" | "move" | "kill") => {
            // its server's list alone: nothing else changed
            match about(app, msg) {
                Some((server, _)) => { crate::lists::request(app, &server); }
                None => crate::lists::request_all(app),
            }
        }
        Ok(()) => {}
        Err(e) => request_error(page, msg, e),
    }
}

/// The server a message names: its pane's, else its group's.
pub(super) fn about(app: &Shared, msg: &Value) -> Option<(Arc<Server>, String)> {
    msg["id"].as_str().and_then(|id| app.tmux.resolve(id)).or_else(|| msg["group"].as_str().and_then(|g| group(app, g)))
}

async fn new_window(app: &Shared, page: &Page, at: Option<&(String, Arc<Server>, String)>, wid: &str) -> Result<(), String> {
    let (server, session) = group(app, wid).ok_or("That session is gone.")?;
    let asked_on = at.map(|(key, ..)| key.as_str());
    // the list's group that drew this [+]: an attached session that does not run starts (AC-89)
    let start = app.layout.read().as_array().is_some_and(|gs| gs.iter().any(|g| g["wid"] == wid && g["state"] == "absent" && !g["new"].is_null()));
    if start {
        return start_users(app, page, asked_on, &server, &session).await;
    }
    // after the window of the pane shown when it was asked, in its folder, when it is in this session (AC-132)
    let shown = at.filter(|(_, s, _)| s.id() == server.id()).map(|(_, _, pane)| pane.clone());
    let place = match &shown {
        Some(pane) => server.run(format!("display -p -t {pane} '#{{session_name}}\t#{{window_id}}'")).await.ok().and_then(|l| l.into_iter().next())
            .and_then(|l| l.split_once('\t').map(|(s, w)| (s.to_string(), w.to_string()))).filter(|(s, _)| *s == session),
        None => None,
    };
    // a host's folder, when the human set one, wins over the shown pane's (terminum-remote.md AC-290)
    let host = if server.is_local() { Default::default() } else { crate::hosts::place::of(app, &server.name) };
    let (dir, note) = match (&place, &shown) {
        _ if !host.dir.is_empty() => (host_folder(app, &server, &host.dir).await?, None),
        (Some(_), Some(pane)) => folder_of(&server, pane).await,
        _ => (home_of(&server), None),
    };
    let target = match &place {
        Some((_, w)) => format!("-a -t {w}"),
        None => format!("-t {}", args::quote(&format!("={session}:"))),
    };
    let pane = open_window(&server, grid_for(page, &server, Some(&session)), &target, &dir).await?;
    if !host.project.is_empty() {
        join(app, page, &server.key(&pane), &host.project, None).await;   // a session the human opened: its project's manager (AC-174)
    }
    created(app, page, asked_on, &server, &pane, note, None).await;
    Ok(())
}

/// A host's folder for its [+], from its home (terminum-remote.md AC-290).
async fn host_folder(app: &Shared, server: &Server, dir: &str) -> Result<String, String> {
    folder_there(app, server, dir).await?;
    Ok(crate::tasks::folder::folder_in(&server.home_folder().await.unwrap_or_else(|| home_of(server)), dir))
}

/// Refused when tmux would not take `dir`, or `server`'s machine says it is not there; a host that does not answer
/// gets the window: tmux says what it can (AC-92, AC-290).
async fn folder_there(app: &Shared, server: &Server, dir: &str) -> Result<(), String> {
    args::check_text(dir)?;
    if crate::dispatcher::procs::is_folder(app, server, dir).await == Some(false) {
        let on = if server.is_local() { String::new() } else { format!(" on {}", server.name) };
        return Err(format!("The folder {dir} does not exist{on}."));
    }
    Ok(())
}

/// Pane `key` joins project `pid`, after `after` (AC-92); every page told.
async fn join(app: &Shared, page: &Page, key: &str, pid: &str, after: Option<&str>) {
    let (key, pid, after, a) = (key.to_string(), pid.to_string(), after.map(str::to_string), app.clone());
    let r = tokio::task::spawn_blocking(move || a.projects.lock().add_to(&key, &pid, after.as_deref())).await;
    if let Ok(Err(e)) = r {
        error(page, e, None);
    }
    super::projects::tell(app);
}

/// The [+] of an attached session of the user's own tmux that does not run (AC-89): the user's
/// press starts it by its name in the home folder, on this Mac by tmux with the user's own config
/// (their tmux too when it does not run), on a host in the tmux its link is on; it attaches as it
/// appears; a list that was late gets tmux's own refusal.
async fn start_users(app: &Shared, page: &Page, asked_on: Option<&str>, server: &Arc<Server>, session: &str) -> Result<(), String> {
    let name = args::check_session_name(session)?;
    let home = home_of(server);
    let words = ["new-session", "-d", "-E", "-s", &name, "-c", &home, "-P", "-F", "#{pane_id}"];
    let made = match &server.link {
        Link::Local { tmux, socket, .. } => Exec::Local { tmux, socket, conf: None }.run(&words).await,
        _ => Exec::Ctl(server).run(&words).await,
    }.map_err(|e| format!("No new session: {}", said(&e)))?;
    created(app, page, asked_on, server, &made, None, None).await;
    Ok(())
}

/// The grid a window `page` makes in `session` starts at: the page's (AC-13), so its shell never
/// prints its prompt at tmux's 80×24 and again, re-wrapped, at the page's size. None for a page
/// that sent no grid and in the user's own tmux, whose options stay the user's (AC-89).
fn grid_for(page: &Page, server: &Server, session: Option<&str>) -> Option<(u16, u16)> {
    let users = server.is_users() || session.is_some_and(|s| server.users(s));
    page.state.lock().view.filter(|_| !users)
}

/// Runs `make`, a "new-window …" in the session of `at` (its "-t …"): the window starts at `grid`,
/// by the session's default-size, set, used and unset in one write (tmux sizes a new window by it
/// while no client with a size of its own is attached): no later window of the session, Dispatcher's
/// among them, starts at this page's size. A tmux that refuses the option still makes the window.
async fn make_window(server: &Server, grid: Option<(u16, u16)>, at: &str, make: String) -> Answer {
    let Some((cols, rows)) = grid else { return server.run(make).await };
    let lines = vec![format!("set-option {at} default-size {cols}x{rows}"), make, format!("set-option -u {at} default-size")];
    server.run_all(lines).await.into_iter().nth(1).unwrap_or_else(|| Err("tmux said nothing".into()))
}

/// Runs a "new-session -d -s `name` `rest`" whose window starts at `grid`: tmux keeps a session's
/// "-x -y" as its default-size, unset in the same write (`make_window`).
async fn make_session(server: &Server, grid: Option<(u16, u16)>, name: &str, rest: &str) -> Answer {
    let Some((cols, rows)) = grid else { return server.run(format!("new-session -d -s {} {rest}", args::format_arg(name))).await };
    let lines = vec![format!("new-session -d -x {cols} -y {rows} -s {} {rest}", args::format_arg(name)),
        format!("set-option -u -t {} default-size", args::quote(&format!("={name}")))];
    server.run_all(lines).await.into_iter().next().unwrap_or_else(|| Err("tmux said nothing".into()))
}

/// A new window at `target` ("-a -t @2": right after it) in `dir`, at `grid` from its start: its pane's id.
async fn open_window(server: &Server, grid: Option<(u16, u16)>, target: &str, dir: &str) -> Result<String, String> {
    let line = format!("new-window {target} -c {} -P -F '#{{pane_id}}'", args::format_arg(dir));
    let made = make_window(server, grid, target.trim_start_matches("-a "), line).await.map_err(|e| format!("No new window: {}", said(&e)))?;
    Ok(made.into_iter().next().unwrap_or_default())
}

/// Clone (AC-07): a new window right after pane `id`'s, in its folder, with a shell (what runs
/// there is not copied); a session of a project gives the project's window, after it (AC-92).
/// The project's [+] (`project`) opens in the project's folder while that is usable.
async fn clone_window(app: &Shared, page: &Page, asked_on: Option<&str>, id: &str, project: Option<&str>) -> Result<(), String> {
    let (server, pane) = app.tmux.resolve(id).ok_or(super::CLOSED)?;
    let window = window_of(&server, &pane).await?;
    let joins = {
        let ps = app.projects.lock();
        project.and_then(|p| ps.list().iter().find(|x| x.id == p)).or_else(|| ps.of(id)).map(|p| (p.id.clone(), p.dir.clone()))
    };
    let (dir, note) = match (&joins, project) {
        (Some((_, d)), Some(_)) if !d.is_empty() && args::check_text(d).is_ok() && crate::dispatcher::procs::is_folder(app, &server, d).await != Some(false) => (d.clone(), None),
        _ => folder_of(&server, &pane).await,
    };
    let grid = grid_for(page, &server, server.session_of(&pane).as_deref());
    let new = open_window(&server, grid, &format!("-a -t {window}"), &dir).await?;
    if let Some((pid, _)) = joins {
        join(app, page, &server.key(&new), &pid, Some(id)).await;
    }
    created(app, page, asked_on, &server, &new, note, None).await;
    Ok(())
}

/// The [+] of a project with no session (AC-110): a window in its folder, in the tmux session named
/// after it, on a host in the one session terminumd holds there (terminum-remote.md OQ-81). `dir`, when
/// given, is its folder from now on.
async fn project_window(app: &Shared, page: &Page, asked_on: Option<&str>, project: &str, dir: &str) -> Result<(), String> {
    let (name, host, kept) = {
        let ps = app.projects.lock();
        let p = ps.by_id(project).ok_or("That project is gone.")?;
        (p.name.clone(), p.host.clone(), p.dir.clone())
    };
    let dir = if dir.is_empty() { kept } else { dir.to_string() };
    let server = match &host {
        Some(h) => app.tmux.host(h).ok_or_else(|| format!("{h} is not connected."))?,
        None => app.tmux.local.clone(),
    };
    if dir.is_empty() {
        return Err("This project has no folder yet.".into());
    }
    folder_there(app, &server, &dir).await?;
    let session = if server.is_local() { args::project_session(&name)? } else { HOST_SESSION.to_string() };
    let exists = server.run(format!("has-session -t {}", args::quote(&format!("={session}")))).await.is_ok();
    let grid = grid_for(page, &server, Some(&session));
    let made = if exists {
        let at = format!("-t {}", args::quote(&format!("={session}:")));
        make_window(&server, grid, &at, format!("new-window {at} -c {} -P -F '#{{pane_id}}'", args::format_arg(&dir))).await
    } else {
        make_session(&server, grid, &session, &format!("-c {} -P -F '#{{pane_id}}'", args::format_arg(&dir))).await
    }.map_err(|e| format!("No new window: {}", said(&e)))?;
    let pane = made.into_iter().next().unwrap_or_default();
    let (key, pid, a) = (server.key(&pane), project.to_string(), app.clone());
    crate::http::off(move || {
        let mut ps = a.projects.lock();
        ps.set_dir(&pid, dir)?;
        ps.add_to(&key, &pid, None)
    }).await?;
    super::projects::tell(app);
    created(app, page, asked_on, &server, &pane, None, None).await;
    Ok(())
}

async fn new_session(app: &Shared, page: &Page, asked_on: Option<&str>, name: &str, msg: &Value) -> Result<(), String> {
    let name = args::check_session_name(name)?;
    let server = app.tmux.local.clone();
    let home = home_of(&server);
    let pane = make_session(&server, grid_for(page, &server, None), &name, &format!("-c {} -P -F '#{{pane_id}}'", args::format_arg(&home))).await.map_err(|e| format!("No new session: {}", said(&e)))?;
    created(app, page, asked_on, &server, pane.first().map_or("", |s| s.as_str()), None, Some(msg)).await;
    Ok(())
}

async fn split(app: &Shared, page: &Page, asked_on: Option<&str>, id: &str, how: &str) -> Result<(), String> {
    let (server, pane) = app.tmux.resolve(id).ok_or(super::CLOSED)?;
    let (dir, note) = folder_of(&server, &pane).await;
    let flag = if how == "below" { "-v" } else { "-h" };
    let line = format!("split-window {flag} -t {pane} -c {} -P -F '#{{pane_id}}'", args::format_arg(&dir));
    let new = server.run(line).await.map_err(|e| format!("No split: {}", said(&e)))?;
    created(app, page, asked_on, &server, new.first().map_or("", |s| s.as_str()), note, None).await;
    Ok(())
}

pub(crate) async fn window_of(server: &Server, pane: &str) -> Result<String, String> {
    server.run(format!("display -p -t {pane} '#{{window_id}}'")).await.ok().and_then(|l| l.into_iter().next()).filter(|w| w.starts_with('@')).ok_or_else(|| super::CLOSED.to_string())
}

/// The pencil: names the window and the pane; an empty name gives tmux the naming back.
async fn rename(app: &Shared, id: &str, name: &str) -> Result<(), String> {
    let (server, pane) = app.tmux.resolve(id).ok_or(super::CLOSED)?;
    let window = window_of(&server, &pane).await?;
    let name = name.trim();
    let lines = if name.is_empty() {
        vec![format!("set-option -w -t {window} automatic-rename on"), format!("select-pane -t {pane} -T ''")]
    } else {
        let name = args::check_name(name)?;
        // `--`: a name that starts with "-" is the name, not a flag (-T's value is safe as it is)
        vec![format!("rename-window -t {window} -- {}", args::format_arg(&name)), format!("select-pane -t {pane} -T {}", args::format_arg(&name))]
    };
    for a in server.run_all_on(&pane, lines).await {
        a.map_err(|e| format!("Not renamed: {}", said(&e)))?;
    }
    Ok(())
}

/// A tmux session's group renamed (its menu's Rename…): its session, on terminum's own tmux only
/// (the user's own sessions and a host's keep the names they have there, AC-89).
async fn rename_group(app: &Shared, wid: &str, name: &str) -> Result<(), String> {
    let (server, session) = group(app, wid).ok_or("That session is gone.")?;
    if !server.is_local() || server.is_users() {
        return Err("Only a session of terminum's own tmux is renamed here.".into());
    }
    let name = args::check_session_name(name.trim())?;
    if name == session {
        return Ok(());
    }
    // `--`: a name that starts with "-" is the name, not a flag
    let line = format!("rename-session -t {} -- {}", args::quote(&format!("={session}")), args::format_arg(&name));
    server.run(line).await.map(drop).map_err(|e| format!("Not renamed: {}", said(&e)))
}

/// Windows of a session in the order the page dragged them to (rows of another session
/// are never moved).
async fn reorder(app: &Shared, wid: &str, ids: Vec<Value>) -> Result<(), String> {
    let (server, session) = group(app, wid).ok_or("That session is gone.")?;
    let _turn = ORDERING.lock().await;
    let current = windows(&server, &session).await?;
    let mut want: Vec<String> = Vec::new();
    for id in ids.iter().filter_map(Value::as_str) {
        let Some((s, pane)) = app.tmux.resolve(id) else { continue };
        if s.id() != server.id() {
            continue;
        }
        if let Ok(w) = window_of(&server, &pane).await
            && current.contains(&w) && !want.contains(&w) {
                want.push(w);
            }
    }
    place(&server, current, &want).await.map(drop)
}

/// Window `top` of `session` goes before the other windows `free` names, which keep their order
/// as tmux has it now; the rest keep their places (AC-92). True when something moved.
pub(super) async fn to_top(server: &Server, session: &str, top: &str, free: &[String]) -> Result<bool, String> {
    let _turn = ORDERING.lock().await;
    let current = windows(server, session).await?;
    let mut want = vec![top.to_string()];
    want.extend(current.iter().filter(|w| *w != top && free.contains(w)).cloned());
    place(server, current, &want).await
}

/// A session's windows, in tmux's order.
async fn windows(server: &Server, session: &str) -> Result<Vec<String>, String> {
    let target = args::quote(&format!("={session}"));
    let lines = server.run(format!("list-windows -t {target} -F '#{{window_id}}'")).await.map_err(|e| said(&e))?;
    Ok(lines.into_iter().filter(|w| w.starts_with('@')).collect())
}

/// The windows `want` names (of `current`, a session's in tmux's order) take, in their order,
/// the places they hold; the others keep theirs (a project's, listed elsewhere, AC-92). True
/// when something moved.
async fn place(server: &Server, mut current: Vec<String>, want: &[String]) -> Result<bool, String> {
    let named: Vec<String> = want.iter().filter(|w| current.contains(w)).cloned().collect();
    let mut order = named.iter();
    let want: Vec<String> = current.iter().map(|w| if named.contains(w) { order.next().cloned().unwrap_or_else(|| w.clone()) } else { w.clone() }).collect();
    // the swaps worked out here, sent together: one round trip over ssh too
    let mut swaps = Vec::new();
    for i in 0..current.len() {
        if current[i] != want[i] {
            let j = current.iter().position(|w| *w == want[i]).ok_or("The windows changed meanwhile.")?;
            swaps.push(format!("swap-window -d -s {} -t {}", current[j], current[i]));
            current.swap(i, j);
        }
    }
    if let Some(e) = server.run_all(swaps.clone()).await.into_iter().find_map(Result::err) {
        return Err(format!("Not moved: {}", said(&e)));
    }
    Ok(!swaps.is_empty())
}

/// "Move to session…": the window goes to the end of another session of its server.
async fn move_window(app: &Shared, id: &str, to: &str) -> Result<(), String> {
    let (server, pane) = app.tmux.resolve(id).ok_or(super::CLOSED)?;
    let session = match group(app, to) {
        Some((srv, s)) if srv.id() == server.id() => s,
        _ => return Err("A window moves only between sessions of its own tmux server.".into()),
    };
    let window = window_of(&server, &pane).await?;
    server.run(format!("move-window -s {window} -t {}", args::quote(&format!("={session}:")))).await.map_err(|e| format!("Not moved: {}", said(&e)))?;
    Ok(())
}

/// "Close pane" (the page asked first): the program in it ends.
pub(crate) async fn kill(app: &Shared, id: &str) -> Result<(), String> {
    let (server, pane) = app.tmux.resolve(id).ok_or(super::CLOSED)?;
    server.run(format!("kill-pane -t {pane}")).await.map_err(|e| format!("Not closed: {}", said(&e)))?;
    Ok(())
}

/// Host, attach and restore actions, from either listener's page (§9 "What each listener allows").
pub async fn admin(app: &Shared, page: &Arc<Page>, msg: &Value) {
    let s = |k: &str| msg[k].as_str().unwrap_or("").to_string();
    let result = match msg["t"].as_str().unwrap_or("") {
        "addhost" => crate::hosts::add(app, &s("name"), &s("recipe"), false).await.map(|name| {
            reply(page, msg, json!({"t": "hostadded", "name": name}));
        }),
        "hostagents" => {
            let on = msg["on"].as_bool().unwrap_or(false);
            let got = crate::hosts::agents::set_agents(app, &s("name"), on, msg["target"].as_str().or(on.then_some(""))).await;
            let (ok, lines) = match got { Ok(l) => (true, l), Err(e) => (false, vec![e]) };
            page.send_json(&json!({"t": "hostagents", "name": s("name"), "on": on, "ok": ok, "lines": lines}));
            crate::lists::request_all(app);
            return;
        }
        "hostaction" => crate::hosts::action(app, &s("name"), &s("action"), Some(&s("target"))).await,
        // a host's folder and project (terminum-remote.md AC-290)
        "hostplace" => crate::hosts::place::set(app, &s("name"), &s("dir"), &s("project")).map(|()| reply(page, msg, json!({"t": "hostplaced", "name": s("name")}))),
        // AC-89: a place is its server's id (`local:<socket>`, `<host>:default`)
        "addtmux" => {
            let names = crate::config::strings(&msg["sessions"]);
            crate::attach::Place::parse(app, &s("server")).and_then(|place| crate::attach::add(app, &place, &names).map(|()| {
                reply(page, msg, json!({"t": "tmuxadded", "server": place.id(), "sessions": names}));
            }))
        }
        "detachtmux" => match crate::attach::Place::parse(app, &s("server")) {
            Ok(place) => crate::attach::detach(app, &place, &s("session")).await,
            Err(e) => Err(e),
        },
        "tmuxsessions" => {
            let (server, running) = match crate::attach::Place::parse(app, &s("server")) {
                Ok(place) => (place.id(), crate::attach::running(app, &place).await),
                Err(_) => (s("server"), Vec::new()),
            };
            // `ends`: those tmux destroys once terminum is their last client (destroy-unattached)
            let names: Vec<&str> = running.iter().map(|r| r.name.as_str()).collect();
            let ends: Vec<&str> = running.iter().filter(|r| r.ends).map(|r| r.name.as_str()).collect();
            reply(page, msg, json!({"t": "tmuxsessions", "server": server, "names": names, "ends": ends}));
            return;
        }
        "restore" => crate::restore::again(app).await,
        _ => Ok(()),
    };
    match result {
        Ok(()) => crate::lists::request_all(app),
        Err(e) => request_error(page, msg, e),
    }
}

#[cfg(test)]
#[path = "sessions_tests.rs"]
mod tests;
