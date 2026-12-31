// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! `terminum relocate` (terminum-lifecycle.md AC-297): turns a copy of one server's state into a valid state for
//! another server, offline and never in place. It reads a source home (`~/.terminum` and its `state/`) and writes a
//! new one beside it, by a map of servers and the servers or hosts dropped; with `--rehearsal` the copy can run next
//! to the live installation and act on nothing.

mod files;
mod history;
mod home;
mod leftover;
pub mod map;
mod projects;
pub mod rehearsal;
mod store;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_rehearsal;
#[cfg(test)]
mod tests_source;
#[cfg(test)]
mod tests_drop;
#[cfg(test)]
mod tests_projects;
#[cfg(test)]
mod tests_history;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use map::{Fate, Map, LOCAL};

pub const USAGE: &str = "usage: terminum relocate --from <home> --to <new home> [--server OLD=NEW]... [--drop HOST|SERVER]... \
    [--keep-project P... | --drop-project P...] [--same-machine | --history NAME] [--rehearsal]";

/// What the copy holds of the source state folder; the store is copied apart. Anything else is named, not copied:
/// sign-ins and the password (the user signs in again), this machine's id for its hosts' links, runtime files, backups.
const STATE_FILES: [&str; 8] = ["plans.json", "unread.json", "workspaces.json", "scheduled-prompts.json", "layout.json", "compactions.json", "web-bookmarks.json", "attachments"];
/// The same of the home folder (`state/`, `sessions/` apart).
const HOME_FILES: [&str; 4] = ["settings.json", "themes", "hotkeys.json", "custom.css"];
const STORE: &str = "kanban.sqlite";
/// What a relocation leaves as it is, said in every report.
const LEFT: &str = "left as they are: folders and paths (projects.dir, runs.folder, messages.cwd, inputs.cwd, workspaces' roots, \
    integration trees), inputs.machine (the machine's name when the input was sent), the session list's order of tmux groups \
    (a moved server's groups go to the end of the list), identities, free text and attachments";

#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub from: PathBuf,
    pub to: PathBuf,
    pub servers: Vec<String>,
    pub drops: Vec<String>,
    /// only these projects stay (their ID letters or ids)
    pub keep_projects: Vec<String>,
    /// these projects go
    pub drop_projects: Vec<String>,
    /// the server's own machine stays its own: a pruned copy for the same machine
    pub same_machine: bool,
    /// the old machine's servers neither mapped nor dropped become history under this host name
    pub history: Option<String>,
    pub rehearsal: bool,
}

pub fn parse(rest: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| USAGE.to_string());
        match flag.as_str() {
            "--from" => a.from = PathBuf::from(value()?),
            "--to" => a.to = PathBuf::from(value()?),
            "--server" => a.servers.push(value()?),
            "--drop" => a.drops.push(value()?),
            "--keep-project" => a.keep_projects.push(value()?),
            "--drop-project" => a.drop_projects.push(value()?),
            "--same-machine" => a.same_machine = true,
            "--history" => a.history = Some(value()?),
            "--rehearsal" => a.rehearsal = true,
            _ => return Err(USAGE.into()),
        }
    }
    if a.from.as_os_str().is_empty() || a.to.as_os_str().is_empty() {
        return Err(USAGE.into());
    }
    Ok(a)
}

/// Counts per table or file and what was done, and notes for the user.
#[derive(Debug, Default)]
pub struct Report {
    counts: BTreeMap<String, BTreeMap<String, usize>>,
    notes: Vec<String>,
}

impl Report {
    pub fn add(&mut self, what: &str, done: &str, n: usize) {
        if n > 0 {
            *self.counts.entry(what.to_string()).or_default().entry(done.to_string()).or_default() += n;
        }
    }

    pub fn note(&mut self, text: String) {
        self.notes.push(text);
    }

    pub fn text(&self) -> String {
        let mut out: Vec<String> = self.counts.iter().map(|(what, done)| {
            format!("  {what}: {}", done.iter().map(|(d, n)| format!("{n} {d}")).collect::<Vec<_>>().join(", "))
        }).collect();
        if out.is_empty() {
            out.push("  nothing named a changed server".into());
        }
        out.extend(self.notes.iter().map(|n| format!("  note: {n}")));
        out.join("\n")
    }
}

/// Copies a file or folder (folders 0700, files with their mode).
pub fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    let err = |e: std::io::Error| format!("{}: {e}", from.display());
    if from.is_dir() {
        mkdir(to, false)?;
        for e in std::fs::read_dir(from).map_err(err)?.flatten() {
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(drop).map_err(err)
    }
}

/// The file in a copy being built that says relocate made it, so a run removes only its own leftover.
const MARK: &str = ".relocate";

/// `p` absolute, its existing part resolved (links, `..`), the rest as written.
fn resolved(p: &Path) -> Result<PathBuf, String> {
    let abs = std::path::absolute(p).map_err(|e| format!("{}: {e}", p.display()))?;
    crate::files::resolved(&abs).ok_or_else(|| format!("{}: not a folder's path", p.display()))
}

/// Whether the existing part of resolved path `inner` lies in folder `outer`, judged by the folders' identity:
/// a path's case on a case-insensitive disk or a hard-linked name does not hide it.
fn within(inner: &Path, outer: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(o) = std::fs::metadata(outer) else { return false };
    inner.ancestors().filter_map(|a| std::fs::metadata(a).ok()).any(|m| (m.dev(), m.ino()) == (o.dev(), o.ino()))
}

/// Makes folder `dir` (0700), with its parents when `all`.
fn mkdir(dir: &Path, all: bool) -> Result<(), String> {
    std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(all), 0o700).create(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Whether a terminumd answers on the source's socket.
fn running(state: &Path) -> bool {
    std::os::unix::net::UnixStream::connect(crate::sock::path(state)).is_ok()
}

/// Removes the partial copy unless it was published.
struct Partial(PathBuf);

impl Drop for Partial {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// Names what the copy leaves out of `dir`.
fn not_copied(dir: &Path, kept: &[&str], where_: &str, report: &mut Report) {
    let mut left: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten()
        .map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| !kept.contains(&n.as_str())).collect();
    left.sort();
    if !left.is_empty() {
        report.note(format!("not copied from {where_}: {}", left.join(", ")));
    }
}

/// Relocates `a.from` into `a.to`; the report, or why nothing was written.
pub fn run(a: &Args) -> Result<Report, String> {
    if !a.keep_projects.is_empty() && !a.drop_projects.is_empty() {
        return Err("--keep-project and --drop-project together: name the projects that stay, or those that go".into());
    }
    if a.same_machine && a.drop_projects.is_empty() {
        return Err("--same-machine makes the old machine's pruned copy: name the projects it drops (--drop-project)".into());
    }
    let mut map = Map::new(&a.servers, &a.drops, a.same_machine, a.history.as_deref())?;
    let src_state = a.from.join("state");
    if !src_state.join(STORE).is_file() {
        return Err(format!("{} holds no {STORE}: --from names a terminum home folder (~/.terminum)", src_state.display()));
    }
    if !a.rehearsal && running(&src_state) {
        return Err("Its terminumd runs: stop it first (a copy of a running server is only a rehearsal: --rehearsal).".into());
    }
    if a.to.exists() {
        return Err(format!("{} exists: relocate writes a new folder", a.to.display()));
    }
    let (from, to) = (resolved(&a.from)?, resolved(&a.to)?);
    if within(&to, &from) || within(&from, &to) {
        return Err(format!("{} and {} hold one another: write the new home outside the source", to.display(), from.display()));
    }
    let name = to.file_name().ok_or("--to names no folder")?.to_string_lossy().to_string();
    let tmp = to.with_file_name(format!(".{name}.relocating"));
    if tmp.exists() {
        if !tmp.join(MARK).is_file() {
            return Err(format!("{} exists and relocate did not make it: move it away or choose another --to", tmp.display()));
        }
        std::fs::remove_dir_all(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;      // one a killed run left
    }
    if let Some(parent) = tmp.parent() {
        mkdir(parent, true)?;
    }
    mkdir(&tmp, false)?;
    let mut partial = Partial(tmp.clone());
    std::fs::write(tmp.join(MARK), "").map_err(|e| format!("{}: {e}", tmp.display()))?;
    let state = tmp.join("state");
    for dir in [&state, &state.join("lastlines"), &tmp.join("sessions")] {
        mkdir(dir, false)?;
    }
    let mut report = Report::default();
    report.note(LEFT.into());
    store::copy(&src_state.join(STORE), &state.join(STORE))?;
    for (src, dst, kept) in [(&src_state, &state, &STATE_FILES[..]), (&a.from, &tmp, &HOME_FILES[..])] {
        for f in kept.iter().filter(|f| src.join(f).exists()) {
            copy_tree(&src.join(f), &dst.join(f))?;
        }
    }
    not_copied(&src_state, &[&STATE_FILES[..], &[STORE, "lastlines"]].concat(), "state", &mut report);
    not_copied(&a.from, &[&HOME_FILES[..], &["state", "sessions"]].concat(), "the home folder", &mut report);
    let settings: serde_json::Value = std::fs::read_to_string(tmp.join("settings.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let private = format!("{LOCAL}:{}", settings["tmux"]["socket"].as_str().unwrap_or(&crate::settings::Settings::default().tmux_socket));
    let (seen, scope) = {
        let conn = rusqlite::Connection::open(state.join(STORE)).map_err(store::sql)?;
        let seen = seen(&conn, &state, &src_state, &settings, &private)?;
        // every host the source names: its servers', its records' and the store's
        let mut hosts: BTreeSet<String> = seen.iter().map(|id| map::name(id).to_string()).collect();
        hosts.extend(settings["hosts"].as_object().into_iter().flat_map(|o| o.keys().cloned()));
        let scope = scoped(&conn, a, &mut map, hosts.clone(), &mut report)?;
        hosts.extend(store::hosts(&conn)?);
        map.check(&seen, &private, &hosts, |h| home::host_socket(&settings, h))?;
        if map.machine_left() && !a.rehearsal {
            history::live_work(&conn, scope.as_ref().map_or(&BTreeSet::new(), |s| &s.removed))?;
        }
        (seen, scope)
    };
    if let Some(name) = &a.history {
        report.note(history::note(name, &map.host(LOCAL)));
    }
    store::relocate(&state.join(STORE), &map, scope.as_ref(), a.rehearsal, &mut report)?;
    if let Some(scope) = &scope {
        projects::compare(&state.join(STORE), scope, &mut report)?;
        projects::attachments(&state, &mut report)?;
    }
    let shown = files::relocate(&state, &map, &private, &mut report)?;
    files::lastlines(&src_state.join("lastlines"), &state.join("lastlines"), &map, &mut report)?;
    home::settings(&tmp, &map, &shown, a.rehearsal, &mut report)?;
    if let Some(note) = home::listed(&map, &private, &shown, &settings, a.rehearsal) {
        report.note(note);
    }
    if a.rehearsal {
        files::edit(&tmp, "settings.json", &mut Report::default(), |v, _| rehearsal::settings(v, &mut report))?;
        std::fs::write(tmp.join(rehearsal::MARK), format!("{}\n", rehearsal::WHY)).map_err(|e| format!("{}: {e}", tmp.display()))?;
    }
    // a file terminumd would not read is not published: it would run on the defaults, a rehearsal copy on the live tmux
    crate::settings::read_capped(&tmp.join("settings.json")).map_err(|e| format!("the copy's settings.json: {e}"))?;
    home::sessions(&a.from.join("sessions"), &tmp.join("sessions"), &map, &mut report)?;
    let gone: BTreeSet<String> = seen.iter().filter(|id| !matches!(map.server(id), Fate::Same)).cloned().collect();
    let dropped: BTreeSet<String> = gone.iter().filter(|id| matches!(map.server(id), Fate::Drop)).cloned().collect();
    leftover::check(&state.join(STORE), &[&state, &tmp.join("sessions"), &tmp.join("settings.json")], &gone, &dropped, &map, &mut report)?;
    std::fs::remove_file(tmp.join(MARK)).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &to).map_err(|e| format!("{}: {e}", a.to.display()))?;
    partial.0 = PathBuf::new();
    Ok(report)
}

/// The projects `a` removes, said per project, their panes set in `map`, and in a keep scope the hosts nothing
/// kept names dropped; `hosts` the hosts the source names outside the store.
fn scoped(conn: &rusqlite::Connection, a: &Args, map: &mut Map, hosts: BTreeSet<String>, report: &mut Report) -> Result<Option<projects::Scope>, String> {
    let Some(mut scope) = projects::scope(conn, &a.keep_projects, &a.drop_projects)? else { return Ok(None) };
    projects::count(conn, &mut scope, report)?;
    let panes = projects::panes(conn, &scope)?;
    let unused = projects::unused_hosts(conn, &scope, &panes, hosts, |h| map.names_host(h) || map.host(LOCAL) == Fate::To(h.to_string()))?;
    if !unused.is_empty() && scope.keep {
        report.note(format!("hosts no kept project, agent or pane names are dropped with their records: {}", unused.join(", ")));
        map.drop_hosts(unused);
    } else if !unused.is_empty() {
        report.note(format!("hosts only the removed projects used are kept: {}; drop each the other installation now owns (--drop)", unused.join(", ")));
    }
    map.set_panes(panes);
    Ok(Some(scope))
}

/// Every server id the source names: in the store's structured columns, the state's JSON, layout.json's servers
/// and own sessions, the lastlines folders and the attach map's sockets.
fn seen(conn: &rusqlite::Connection, state: &Path, src_state: &Path, settings: &serde_json::Value, private: &str) -> Result<BTreeSet<String>, String> {
    let mut ids = store::seen(conn)?;
    ids.extend(leftover::ids_in_files(state));
    let layout: serde_json::Value = std::fs::read_to_string(state.join("layout.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    ids.extend(layout["servers"].as_object().into_iter().flat_map(|o| o.keys().cloned()));
    if layout["sessions"].as_array().is_some_and(|s| !s.is_empty()) {
        ids.insert(private.to_string());
    }
    ids.extend(std::fs::read_dir(src_state.join("lastlines")).into_iter().flatten().flatten().filter_map(|e| files::lastlines_id(&e.file_name().to_string_lossy())));
    ids.extend(settings["attach"].as_object().into_iter().flat_map(|o| o.keys()).map(|s| format!("{LOCAL}:{s}")));
    Ok(ids.into_iter().filter(|id| map::split_id(id).is_some()).collect())
}

/// The command: runs it and says the report.
pub fn command(ctx: &crate::cli::Ctx, rest: &[String]) -> Result<i32, String> {
    let a = parse(rest)?;
    let report = run(&a)?;
    ctx.say(format!("Relocated {} into {}{}:\n{}", a.from.display(), a.to.display(), if a.rehearsal { " as a rehearsal copy" } else { "" }, report.text()));
    if !a.keep_projects.is_empty() || !a.drop_projects.is_empty() {
        ctx.say("The copy and its source are separate installations from now on: each numbers its own tasks, schedules and reports, and they are never merged back.");
    }
    if !a.rehearsal {
        ctx.say("Sign in again: sign-ins and the password are not copied (terminum password).");
    }
    Ok(0)
}
