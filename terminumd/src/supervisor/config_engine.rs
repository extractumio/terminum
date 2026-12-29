// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-253: a typed engine request; on another project's board it carries nothing of the project that asked.

use rusqlite::Transaction;
use serde::{Deserialize, Serialize};

use crate::tasks::ops::{self, NewTask, Task, sql};

use super::Rule;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum EngineRequirement { Query, Tool, ProbeKind, RecordedField }

impl EngineRequirement {
    /// What terminum would have to gain, in words; `what`: which one, in the round's.
    pub(super) fn missing(self, what: Option<&str>) -> String {
        let kind = match self {
            Self::Query => "a new way to count what terminum keeps",
            Self::Tool => "a new tool for the investigating agent",
            Self::ProbeKind => "a new kind of reading from outside terminum",
            Self::RecordedField => "a fact terminum does not record",
        };
        what.map_or_else(|| kind.into(), |what| format!("{kind}: “{}”", what.trim_end_matches('.')))
    }
}

/// The project the owner chose to receive the engine requests of `project`, if any: its ID and its name.
pub(super) fn chosen(tx: &Transaction, project: &str) -> Result<Option<(String, String)>, String> {
    let Some(board) = super::settings::read(tx, project)?.settings.engine_board else { return Ok(None) };
    let name = tx.query_row("SELECT name FROM projects WHERE id = ?1", [&board], |r| r.get(0)).map_err(sql)?;
    Ok(Some((board, name)))
}

pub(super) fn create(tx: &Transaction, board: &str, detector: Rule, requirement: EngineRequirement, what: Option<&str>, change: i64, at: i64) -> Result<Task, String> {
    let kind = match requirement {
        EngineRequirement::Query => "named query",
        EngineRequirement::Tool => "tool",
        EngineRequirement::ProbeKind => "probe kind",
        EngineRequirement::RecordedField => "recorded field",
    };
    let author = crate::roles::supervisor::author(tx, board)?;
    let text = format!("The Supervisor's {} (detector `{}`) would need {} (a new {kind}). Review whether it does. \
        Specify its contract and add tests before enabling it.", detector.check(), detector.id(), requirement.missing(what));
    let task = ops::create(tx, &author, NewTask { title: format!("Feat: Review a Supervisor {kind}"),
        text, project: Some(board.into()), ..Default::default() }, at)?;
    super::task_policy::mark_outside(tx, &task)?;
    tx.execute("UPDATE supervisor_config_changes SET task = ?2, decision = 'queued' WHERE id = ?1",
        (change, &task.key)).map_err(sql)?;
    Ok(task)
}
