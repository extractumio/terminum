// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A rehearsal copy (terminum-lifecycle.md AC-297): started next to the live installation, it acts on nothing. Its
//! store starts, types, pushes and alerts nothing; its settings reach no live tmux server or host.

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::store::sql;
use super::Report;

/// What a rehearsal copy says it is, where a stopped actor keeps its reason.
pub const WHY: &str = "A rehearsal copy (terminum relocate --rehearsal): turned off in the copy.";

/// The store's actors off: schedules paused, Auto-Dispatcher, integration and the Supervisor off, the critical line
/// without channels, every open run let go (its tasks stay where they stand, so the board counts as the source's),
/// and no integration batch left to follow or tidy (its trees are the live installation's).
pub fn store(tx: &Transaction, report: &mut Report) -> Result<(), String> {
    let steps: [(&str, &str); 7] = [
        ("schedules paused", "UPDATE schedules SET paused = 1, paused_why = ?1 WHERE paused = 0 AND deleted_at IS NULL"),
        ("projects' Auto-Dispatcher off", "UPDATE projects SET auto_on = 0, auto_off_why = ?1 WHERE auto_on = 1"),
        ("projects' integration off", "UPDATE project_integration SET is_on = 0 WHERE is_on = 1 AND ?1 IS NOT NULL"),
        ("projects' Supervisor off", "UPDATE project_supervisor SET enabled = 0 WHERE enabled = 1 AND ?1 IS NOT NULL"),
        ("open runs let go", "UPDATE runs SET state = 'left' WHERE state NOT IN ('closed', 'left') AND ?1 IS NOT NULL"),
        ("integration batches given up", "UPDATE integration_batches SET state = 'given up' WHERE state NOT IN ('ended', 'given up') AND ?1 IS NOT NULL"),
        ("integration trees forgotten", "UPDATE integration_batches SET agent_tree = NULL, pane = NULL WHERE (agent_tree IS NOT NULL OR pane IS NOT NULL) AND ?1 IS NOT NULL"),
    ];
    for (what, statement) in steps {
        report.add("rehearsal", what, tx.execute(statement, [WHY]).map_err(sql)?);
    }
    report.add("rehearsal", "integration checks forgotten",
        tx.execute("UPDATE integration_verifies SET pane = NULL, tree = NULL WHERE pane IS NOT NULL OR tree IS NOT NULL", []).map_err(sql)?);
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
    report.note(format!("the copy's own tmux is socket {socket}; start it with TM_HOME=<the copy> and a free TM_PORT"));
}
