// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The waits for a human that `terminum-boss.md` AC-329 counts, from the tasks' history: how long each task of a project
//! stood in the board's WAIT FOR HUMAN.

use std::collections::HashMap;

use rusqlite::Transaction;

use crate::tasks::ops::{rows, ARCHIVED};

/// From when, until when; no end: it goes on.
pub(super) type Stretch = (i64, Option<i64>);

/// Each time a task of the project's came to wait on its board, until it was moved on or archived: moved there, brought back
/// from the archive, moved here from another project as it waits, whose own waits are not this one's, or, a main task, once
/// none of its subtasks is open: until then its card stands in TODO (terminum-kanban.md AC-112).
pub(super) fn waits(tx: &Transaction, project: &str) -> Result<Vec<Stretch>, String> {
    let held = stretches(tx, project, "t.parent", "parent", |status, archived| status != "DONE" && !archived)?;
    let waits = stretches(tx, project, "t.id", "project", |status, archived| status == "WAIT FOR HUMAN" && !archived)?;
    Ok(waits.into_iter().flat_map(|(task, waits)| {
        let held = held.get(&task).map_or(&[][..], Vec::as_slice);
        waits.into_iter().flat_map(|wait| without(wait, held)).collect::<Vec<_>>()
    }).collect())
}

/// The stretches in which `stands` held for the project's tasks, by status and whether archived, under each one's `of`
/// (none: left out). What was before an event of the kind `anew` is not told: there the task came to where it is now.
fn stretches(tx: &Transaction, project: &str, of: &str, anew: &str, stands: impl Fn(&str, bool) -> bool) -> Result<HashMap<String, Vec<Stretch>>, String> {
    /// a task, its `of`, when, the status a move or its making gave it, whether it was archived or brought back
    type Told = (String, String, i64, Option<String>, Option<bool>);
    let told: Vec<Told> = rows(tx, &format!("SELECT t.id, {of}, e.at, CASE e.kind WHEN 'made' THEN 'TODO' WHEN 'move' THEN json_extract(e.data, '$.to') END,
            CASE e.kind WHEN 'archive' THEN coalesce(substr(e.text, 1, length(?2)) = ?2, 0) END
        FROM tasks t JOIN events e ON e.task = t.id AND e.kind IN ('made', 'move', 'archive', ?3) WHERE t.project = ?1 AND {of} IS NOT NULL ORDER BY t.id, e.rowid"),
        (project, ARCHIVED, anew), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
    let mut all: HashMap<String, Vec<Stretch>> = HashMap::new();
    for task in told.chunk_by(|a, b| a.0 == b.0) {
        let mut own: Vec<Stretch> = Vec::new();
        let (mut status, mut archived, mut stood) = ("", false, false);
        for (_, _, at, moved, put_away) in task {
            if moved.is_none() && put_away.is_none() {
                own.clear();
                stood = false;
            }
            status = moved.as_deref().unwrap_or(status);
            archived = put_away.unwrap_or(archived);
            let now = stands(status, archived);
            match (stood, now) {
                (true, false) => own.last_mut().expect("the one that stood").1 = Some(*at),
                (false, true) => own.push((*at, None)),
                _ => {}
            }
            stood = now;
        }
        all.entry(task[0].1.clone()).or_default().extend(own);
    }
    Ok(all)
}

/// What of `wait` is left outside all of `held`.
fn without((mut from, until): Stretch, held: &[Stretch]) -> Vec<Stretch> {
    let mut held = held.to_vec();
    held.sort_unstable();
    let mut left = Vec::new();
    let over = |at: i64| until.is_some_and(|end| at >= end);
    for (began, ended) in held {
        if over(from) || over(began) { break }
        if began > from { left.push((from, Some(began))) }
        match ended {
            Some(at) => from = from.max(at),
            None => return left,
        }
    }
    if !over(from) { left.push((from, until)) }
    left
}
