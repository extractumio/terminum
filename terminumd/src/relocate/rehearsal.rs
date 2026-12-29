// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A rehearsal copy (terminum-lifecycle.md AC-297): started next to the live installation, it acts on nothing. Its
//! store starts, types, pushes and alerts nothing; its settings reach no live tmux server or host.

use std::path::Path;

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::store::sql;
use super::Report;

/// What a rehearsal copy says it is, where a stopped actor keeps its reason.
pub const WHY: &str = "A rehearsal copy (terminum relocate --rehearsal): turned off in the copy.";

/// The file in a rehearsal copy's home that says what it is: terminumd started there checks its environment.
pub const MARK: &str = "rehearsal";

/// A rehearsal copy at `home` starts only on its own state, sockets and pastes: an environment (`env`) that would
/// point it at another installation refuses it. A home that is no rehearsal copy is not judged.
pub fn confined(home: &Path, env: impl Fn(&str) -> Option<std::ffi::OsString>) -> Result<(), String> {
    if !home.join(MARK).is_file() {
        return Ok(());
    }
    let refuse = |why: String| Err(format!("{} is a rehearsal copy (terminum relocate --rehearsal): {why}, so it would act on another installation; start it with only TM_HOME and TM_PORT", home.display()));
    let set = |var: &str| env(var).filter(|v| !v.is_empty());
    if set("TM_PORT").is_none() {
        return refuse("TM_PORT is not set, so it takes the port its settings name: the live installation's".into());
    }
    if set("TM_TMUX_SOCKET").is_some() {
        return refuse("TM_TMUX_SOCKET names a tmux other than its own".into());
    }
    let inside = super::resolved(home)?;
    for var in ["TM_APP_DIR", "TM_PASTE_DIR"] {
        if let Some(dir) = set(var).map(std::path::PathBuf::from) && !super::resolved(&dir)?.starts_with(&inside) {
            return refuse(format!("{var} {} is outside it", dir.display()));
        }
    }
    Ok(())
}

/// The store's actors off: schedules paused, Auto-Dispatcher, integration and the Supervisor off, the critical line
/// without channels, every open run let go (its tasks stay where they stand, so the board counts as the source's),
/// and no integration batch left to follow or tidy (its trees are the live installation's).
pub fn store(tx: &Transaction, report: &mut Report) -> Result<(), String> {
    let steps: [(&str, &str); 9] = [
        ("schedules paused", "UPDATE schedules SET paused = 1, paused_why = ?1 WHERE paused = 0 AND deleted_at IS NULL"),
        ("projects' Auto-Dispatcher off", "UPDATE projects SET auto_on = 0, auto_off_why = ?1 WHERE auto_on = 1"),
        ("projects' integration off", "UPDATE project_integration SET is_on = 0 WHERE is_on = 1"),
        ("projects' Supervisor off", "UPDATE project_supervisor SET enabled = 0 WHERE enabled = 1"),
        ("projects' Bosses off", "UPDATE boss_seats SET state = 'off', pane_key = NULL, again = NULL WHERE state <> 'off'"),
        ("open runs let go", "UPDATE runs SET state = 'left' WHERE state NOT IN ('closed', 'left')"),
        ("integration batches given up", "UPDATE integration_batches SET state = 'given up' WHERE state NOT IN ('ended', 'given up')"),
        ("integration trees forgotten", "UPDATE integration_batches SET agent_tree = NULL, pane = NULL WHERE agent_tree IS NOT NULL OR pane IS NOT NULL"),
        ("integration checks forgotten", "UPDATE integration_verifies SET pane = NULL, tree = NULL WHERE pane IS NOT NULL OR tree IS NOT NULL"),
    ];
    for (what, statement) in steps {
        let n = if statement.contains("?1") { tx.execute(statement, [WHY]) } else { tx.execute(statement, []) };
        report.add("rehearsal", what, n.map_err(sql)?);
    }
    let line: Option<String> = tx.query_row("SELECT settings FROM supervisor_line", [], |r| r.get(0)).ok();
    if let Some(mut line) = line.and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(|l| l["channels"].as_array().is_some_and(|c| !c.is_empty())) {
        line["channels"] = json!([]);
        tx.execute("UPDATE supervisor_line SET settings = ?1, revision = revision + 1", [line.to_string()]).map_err(sql)?;
        report.add("rehearsal", "critical line's channels removed", 1);
    }
    Ok(())
}

/// settings.json's part: idle agents' exit, usage asking and restore off, every host off, nothing of the user's own
/// tmux attached, and its own tmux on a socket of its own (never the live installation's).
pub fn settings(v: &mut Value, report: &mut Report) {
    v["agentExitDays"] = json!(0);
    v["restore"] = json!(false);
    if !v["dispatcher"].is_object() {
        v["dispatcher"] = json!({});
    }
    v["dispatcher"]["usageCommands"] = json!({"claude": "", "codex": ""});
    let mut off = 0;
    for rec in v["hosts"].as_object_mut().into_iter().flat_map(|h| h.values_mut()) {
        rec["off"] = json!(true);
        off += 1;
    }
    report.add("rehearsal", "hosts off", off);
    report.add("rehearsal", "attached tmux sockets left out", v["attach"].as_object().map_or(0, |a| a.len()));
    v["attach"] = json!({});
    // a copy of its own: two rehearsal copies never share one tmux
    let socket = format!("{}-rehearsal-{:x}", v["tmux"]["socket"].as_str().unwrap_or(&crate::settings::Settings::default().tmux_socket), std::process::id() & 0xffff);
    if !v["tmux"].is_object() {
        v["tmux"] = json!({});
    }
    v["tmux"]["socket"] = json!(socket);
    report.note(format!("the copy's own tmux is socket {socket}; start it as `TM_HOME=<the copy> TM_PORT=<a free port> terminumd` (it refuses no TM_PORT, TM_APP_DIR or TM_PASTE_DIR outside it, and TM_TMUX_SOCKET), never by `terminum install` or `restart`"));
}
