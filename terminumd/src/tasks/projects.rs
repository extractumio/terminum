// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The session list's projects in the store (AC-110, AC-119): read at the start, each change
//! written whole in a transaction. Default stays out of the list: it is the board's alone.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use rusqlite::{OptionalExtension, Transaction};
use serde::Deserialize;
use serde_json::Value;

use super::ops::{log, rows, sql};
use super::store::{Store, DEFAULT_PROJECT, DISPATCHER, HUMAN};
use crate::page::projects::Project;
use crate::termtext::has_control;

const MOST_FOLDER: usize = 1000;

/// A project's folder as it may be kept (terminum-kanban.md AC-139).
pub fn check_folder(dir: &str) -> Result<(), String> {
    if !dir.is_empty() && !(dir.starts_with('/') || dir.starts_with('~')) {
        return Err("A folder starts with / or ~.".into());
    }
    if dir.chars().count() > MOST_FOLDER || has_control(dir) {
        return Err(format!("A folder is one line of {MOST_FOLDER} characters at most, with no control or invisible characters."));
    }
    Ok(())
}

/// What the session list's projects hold.
#[derive(Default, Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct Saved {
    #[serde(rename = "projects")]
    pub list: Vec<Project>,
    pub servers: BTreeMap<String, String>,
    pub order: Vec<String>,
}

fn read(tx: &Transaction) -> Result<Saved, String> {
    let mut list = rows(tx, "SELECT id, name, color, host, dir FROM projects WHERE is_default = 0 ORDER BY place", [], |r| Ok(Project { id: r.get(0)?, name: r.get(1)?, color: r.get::<_, i64>(2)? as usize, host: r.get(3)?, dir: r.get(4)?, members: Vec::new() }))?;
    for p in &mut list {
        p.members = rows(tx, "SELECT pane_key FROM project_members WHERE project = ?1 ORDER BY place", [&p.id], |r| r.get(0))?;
    }
    let servers = rows(tx, "SELECT start, terminum_id FROM servers", [], |r| Ok((r.get(0)?, r.get(1)?)))?.into_iter().collect();
    let order = rows(tx, "SELECT part FROM list_order ORDER BY place", [], |r| r.get(0))?;
    Ok(Saved { list, servers, order })
}

/// Writes them whole. A project gone from `list` that still holds tasks is refused by the foreign
/// key: `move_tasks_to_default` comes first.
pub fn write(tx: &Transaction, saved: &Saved) -> Result<(), String> {
    tx.execute("DELETE FROM project_members", []).map_err(sql)?;
    let kept: Vec<&str> = saved.list.iter().map(|p| p.id.as_str()).collect();
    let on_disk: Vec<String> = rows(tx, "SELECT id FROM projects WHERE is_default = 0", [], |r| r.get(0))?;
    for gone in on_disk.iter().filter(|id| !kept.contains(&id.as_str())) {
        tx.execute("DELETE FROM projects WHERE id = ?1", [gone]).map_err(sql)?;
    }
    for (place, p) in saved.list.iter().enumerate() {
        tx.execute("INSERT INTO projects (id, name, color, host, dir, place) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                    ON CONFLICT (id) DO UPDATE SET name = ?2, color = ?3, host = ?4, dir = ?5, place = ?6",
                   (&p.id, &p.name, p.color as i64, &p.host, &p.dir, place as i64)).map_err(sql)?;
        for (at, key) in p.members.iter().enumerate() {
            tx.execute("INSERT INTO project_members (project, pane_key, place) VALUES (?1, ?2, ?3)", (&p.id, key, at as i64)).map_err(sql)?;
        }
    }
    tx.execute("DELETE FROM servers", []).map_err(sql)?;
    for (start, id) in &saved.servers {
        tx.execute("INSERT INTO servers (start, terminum_id) VALUES (?1, ?2)", (start, id)).map_err(sql)?;
    }
    tx.execute("DELETE FROM list_order", []).map_err(sql)?;
    for (place, part) in saved.order.iter().enumerate() {
        tx.execute("INSERT INTO list_order (place, part) VALUES (?1, ?2)", (place as i64, part)).map_err(sql)?;
    }
    super::slugs::fill(tx)    // a new project's ID letters (AC-148)
}

/// A deleted project's tasks stand in Default, each one's history saying so (AC-110). How many.
/// Existing schedules refuse deletion; deleted ones keep their history in Default (terminum-schedules.md AC-160).
pub fn move_tasks_to_default(tx: &Transaction, project: &str, name: &str, now: i64) -> Result<usize, String> {
    let schedules: Vec<String> = rows(tx, "SELECT 'SCH-' || number FROM schedules WHERE project = ?1 AND deleted_at IS NULL ORDER BY number", [project], |r| r.get(0))?;
    if !schedules.is_empty() {
        return Err(format!("{name} has schedules {}: move or delete them first.", schedules.join(", ")));
    }
    let tasks: Vec<String> = rows(tx, "SELECT id FROM tasks WHERE project = ?1", [project], |r| r.get(0))?;
    for task in &tasks {
        log(tx, task, HUMAN, "project", &format!("Project {name} was deleted: moved to Default"), None, now)?;
    }
    tx.execute("UPDATE tasks SET project = ?1, updated_at = ?2 WHERE project = ?3", (DEFAULT_PROJECT, now, project)).map_err(sql)?;
    super::agents::move_to_default(tx, project)?;   // its agents too: what names them still finds them (terminum-dispatcher.md AC-137)
    for task in &tasks {
        super::slugs::assign(tx, task, DEFAULT_PROJECT, "")?;   // TASK-n; the ID it had still finds it (AC-148)
    }
    tx.execute("UPDATE runs SET project = ?1 WHERE project = ?2", (DEFAULT_PROJECT, project)).map_err(sql)?;   // they go with their tasks
    tx.execute("UPDATE reports SET project = ?1 WHERE project = ?2", (DEFAULT_PROJECT, project)).map_err(sql)?;   // so do its reports, their IDs kept
    tx.execute("UPDATE schedules SET project = ?1 WHERE project = ?2 AND deleted_at IS NOT NULL", (DEFAULT_PROJECT, project)).map_err(sql)?;
    Ok(tasks.len())
}

/// A server was restored (`panes`: old id, new id): its tasks' links take the new panes' keys; one not
/// made again drops, said on its task (AC-113).
pub fn links_restored(tx: &Transaction, prefix: &str, panes: &[(String, String)], now: i64) -> Result<usize, String> {
    // where a task was made follows its pane too, so a new pane of an old number counts none of them (AC-150)
    follow(tx, "tasks", "made_in", prefix, Some(panes))?;
    follow(tx, "runs", "pane_key", prefix, Some(panes))?;
    supervisor_panes(tx, prefix, panes)?;
    let linked = on_server(tx, "tasks", "session_key", prefix)?;
    let mut changed = 0;
    for (task, key) in linked {
        let old = key.strip_prefix(prefix).unwrap_or(&key);
        match panes.iter().find(|(o, _)| o == old) {
            Some((_, new)) if new == old => {}
            Some((_, new)) => {
                tx.execute("UPDATE tasks SET session_key = ?1, updated_at = ?2 WHERE id = ?3", (format!("{prefix}{new}"), now, &task)).map_err(sql)?;
                changed += 1;
            }
            None => {
                drop_link(tx, &task, now)?;
                changed += 1;
            }
        }
    }
    Ok(changed)
}

/// A server started anew without a restore: its pane IDs name other panes now, so its tasks' links
/// drop, said on each task (AC-113). How many.
pub fn links_dropped(tx: &Transaction, prefix: &str, now: i64) -> Result<usize, String> {
    follow(tx, "tasks", "made_in", prefix, None)?;
    follow(tx, "runs", "pane_key", prefix, None)?;
    supervisor_panes(tx, prefix, &[])?;
    let linked = on_server(tx, "tasks", "session_key", prefix)?;
    for (task, _) in &linked {
        drop_link(tx, task, now)?;
    }
    Ok(linked.len())
}

/// A restored pane keeps its restricted identity but has no live Supervisor authority.
fn supervisor_panes(tx: &Transaction, prefix: &str, panes: &[(String, String)]) -> Result<(), String> {
    let like = format!("{}%", super::query::like_escaped(prefix));
    let marks: Vec<(String, String)> = rows(tx, "SELECT pane_key, project FROM supervisor_panes WHERE pane_key LIKE ?1 ESCAPE '\\'",
        [&like], |r| Ok((r.get(0)?, r.get(1)?)))?;
    tx.execute("DELETE FROM supervisor_panes WHERE pane_key LIKE ?1 ESCAPE '\\'", [&like]).map_err(sql)?;
    for (key, project) in marks {
        if let Some((_, new)) = panes.iter().find(|(old, _)| key.strip_prefix(prefix) == Some(old.as_str())) {
            tx.execute("INSERT INTO supervisor_panes (pane_key, project, generation) VALUES (?1, ?2, 0)", (format!("{prefix}{new}"), project)).map_err(sql)?;
        }
    }
    Ok(())
}

/// `table`'s `column` naming a pane of the server whose keys start with `prefix` follows it (`panes`: old id, new id;
/// none: started anew), or names none: a pane of a reused number is never taken for the one it was. Dispatcher's runs
/// so too: a worker's pane is never a human's by mistake, nor a human's a worker's (terminum-agents.md AC-174).
fn follow(tx: &Transaction, table: &str, column: &str, prefix: &str, panes: Option<&[(String, String)]>) -> Result<(), String> {
    for (id, key) in on_server(tx, table, column, prefix)? {
        let old = key.strip_prefix(prefix).unwrap_or(&key);
        let new = panes.and_then(|p| p.iter().find(|(o, _)| o == old)).map(|(_, n)| format!("{prefix}{n}"));
        tx.execute(&format!("UPDATE {table} SET {column} = ?1 WHERE id = ?2"), (new, &id)).map_err(sql)?;
    }
    Ok(())
}

/// Rows of `table` whose `column` (a task's `session_key` or `made_in`, a run's `pane_key`) names a pane of the server
/// whose keys start with `prefix`.
fn on_server(tx: &Transaction, table: &str, column: &str, prefix: &str) -> Result<Vec<(String, String)>, String> {
    let like = format!("{}%", super::query::like_escaped(prefix));
    rows(tx, &format!("SELECT id, {column} FROM {table} WHERE {column} LIKE ?1 ESCAPE '\\'"), [like], |r| Ok((r.get(0)?, r.get(1)?)))
}

fn drop_link(tx: &Transaction, task: &str, now: i64) -> Result<(), String> {
    tx.execute("UPDATE tasks SET session_key = NULL, updated_at = ?1 WHERE id = ?2", (now, task)).map_err(sql)?;
    log(tx, task, DISPATCHER, "session", "Its tmux server started anew: the session's link was dropped", None, now)?;
    session_ended(tx, task, now).map(drop)
}

/// Why a task left IN PROGRESS when its session closed (AC-113).
pub const SESSION_CLOSED: &str = "Its session closed with this task open, without a result. RUN takes it up again.";

/// The tasks linked to panes of the server of `prefix` that its full list (`every`, every pane it has) lacks: their
/// sessions closed (AC-113). How many moved; one moved or linked too lately is judged by a later list (each server's
/// is read at least every 30 s).
pub fn sessions_closed(tx: &Transaction, prefix: &str, every: &HashSet<String>, now: i64) -> Result<usize, String> {
    let like = format!("{}%", super::query::like_escaped(prefix));
    // its last move or link: a list read since may predate a pane it names
    let open: Vec<(String, String, i64)> = rows(tx, "SELECT t.id, t.session_key,
        coalesce((SELECT max(e.at) FROM events e WHERE e.task = t.id AND e.kind IN ('session', 'move')), 0)
        FROM tasks t WHERE t.archived_at IS NULL AND t.status = 'IN PROGRESS' AND t.session_key LIKE ?1 ESCAPE '\\'",
        [like], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let mut moved = 0;
    for (task, _, _) in open.into_iter().filter(|(_, key, at)| !every.contains(key) && *at <= now - link_settle()) {
        if session_ended(tx, &task, now)? {
            moved += 1;
        }
    }
    Ok(moved)
}

/// A list read takes up to this long (over ssh): a task moved or linked within it may name a pane newer than the list.
fn link_settle() -> i64 {
    60 / crate::dispatcher::scale()
}

/// A task IN PROGRESS whose session is gone goes FAILED: nobody works on it any more (AC-113). One a Dispatcher run
/// still holds is left to its walk, which fails it or resumes it (terminum-dispatcher.md AC-123, AC-205); a live
/// batch's integration task ends with its batch (terminum-integration.md AC-194). Whether it moved.
fn session_ended(tx: &Transaction, task: &str, now: i64) -> Result<bool, String> {
    let open: bool = tx.query_row("SELECT status = 'IN PROGRESS' AND archived_at IS NULL FROM tasks WHERE id = ?1", [task], |r| r.get(0)).map_err(sql)?;
    if !open || crate::dispatcher::runs::last_of(tx, task)?.is_some_and(|r| !r.is_over())
        || crate::integrate::store::live_by_task(tx, task)?.is_some() {
        return Ok(false);
    }
    super::columns::move_to(tx, DISPATCHER, task, "FAILED", now)?;
    log(tx, task, DISPATCHER, "why", SESSION_CLOSED, None, now)?;
    Ok(true)
}

/// What projects.json held, read as an older terminum wrote it; one that cannot be read is set
/// aside as before (`projects.json.bak`).
fn legacy(path: &Path) -> Saved {
    crate::auth::store::read_or_set_aside(path, |v: Value| {
        if !v.is_object() {
            return Err("expected a projects object".into());
        }
        serde_json::from_value(v).map_err(|e| e.to_string())
    }).unwrap_or_default()
}

/// The store's projects; on its first start with this store, those of `projects_json` copied in
/// once, and the file left in place for an older terminum (AC-110).
pub fn load(store: &Store, projects_json: &Path) -> Result<Saved, String> {
    store.with(|tx| {
        let imported: Option<String> = tx.query_row("SELECT value FROM meta WHERE key = 'projects_imported'", [], |r| r.get(0)).optional().map_err(sql)?;
        if imported.is_none() {
            write(tx, &legacy(projects_json))?;
            tx.execute("INSERT INTO meta (key, value) VALUES ('projects_imported', '1')", []).map_err(sql)?;
        }
        read(tx)
    })
}
