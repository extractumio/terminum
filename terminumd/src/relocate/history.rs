// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What of the old machine a relocation leaves behind when its servers do not travel to a host
//! (terminum-lifecycle.md AC-297 "History"): its sessions' records stay, under `--history`'s name, or go with
//! `--drop`; its live work would start again on the new machine (a run resumed in its folder there, an integration
//! stage run again), so it refuses the relocation until it ends.

use std::collections::BTreeSet;

use rusqlite::Connection;

use super::map::Fate;
use super::store::sql;

/// Live work of kept projects on the old machine, each with the tasks it is for: (what, SQL of (project, label)),
/// `{still}` a run not ended (`runs::STILL`), `{id}` a task `t`'s ID, `{old}` a run `r` on the old machine.
const LIVE: [(&str, &str); 4] = [
    ("a run not ended", "SELECT r.project, COALESCE((SELECT group_concat({id}, ' ') FROM run_tasks m JOIN tasks t ON t.id = m.task WHERE m.run = r.id), r.id) \
        FROM runs r WHERE {still} AND {old}"),
    ("an integration batch not ended", "SELECT b.project, 'batch ' || b.number || COALESCE(' ' || (SELECT {id} FROM tasks t WHERE t.id = b.task), '') \
        FROM integration_batches b WHERE b.state NOT IN ('ended', 'given up')"),
    ("a Supervisor round not ended", "SELECT s.project, 'round ' || s.id FROM supervisor_rounds s JOIN runs r ON r.id = s.run WHERE s.ended_at IS NULL AND {old}"),
    ("a task IN PROGRESS linked to one of its sessions", "SELECT t.project, {id} FROM tasks t WHERE t.status = 'IN PROGRESS' AND t.session_key LIKE 'tmux:local:%'"),
];

/// Refuses while a project not in `removed` has live work on the old machine.
pub fn live_work(conn: &Connection, removed: &BTreeSet<String>) -> Result<(), String> {
    let mut found = Vec::new();
    for (what, query) in LIVE {
        let query = query.replace("{still}", crate::dispatcher::runs::STILL).replace("{id}", "COALESCE(t.slug, '#' || t.number)")
            .replace("{old}", "(r.host IS NULL OR r.host = 'local')");
        let mut st = conn.prepare(&query).map_err(sql)?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(sql)?;
        let labels: Vec<String> = rows.collect::<Result<Vec<_>, _>>().map_err(sql)?.into_iter().filter(|(p, _)| !removed.contains(p)).map(|(_, l)| l).collect();
        if !labels.is_empty() {
            found.push(format!("{what} ({})", labels.join(", ")));
        }
    }
    if found.is_empty() {
        return Ok(());
    }
    Err(format!("Live work on the old machine does not travel: end it first, then relocate: {}", found.join("; ")))
}

/// What the report says of a history name; `machine`: what became of the old machine itself.
pub fn note(name: &str, machine: &Fate) -> String {
    let there = if let Fate::To(host) = machine { format!("host {host}") } else { "this machine".to_string() };
    format!("the old machine's sessions on servers no --server maps and no --drop names are history under host {name}: their messages, inputs and measures keep their rows \
        (tmux:{name}:<socket>:%N), their runs and links lose the pane, their memberships and state files' entries go; \
        no host record names {name} and none of them is restored. A run continued later resumes in its folder on \
        {there}, so its agent's conversation must be there with the project; a host added later as {name} reaches its `default` socket only")
}
