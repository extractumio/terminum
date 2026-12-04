// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A run that waits for other tasks (`terminum-dispatcher.md` AC-210): its agent said so by wait_for_task; the session
//! closes as after a question (AC-157), and a kept press (AC-158) goes on in the same conversation once every task it
//! waits for is DONE, with fixed words and their IDs alone; one of them FAILED, archived or gone asks a human.

use std::collections::HashMap;

use rusqlite::Transaction;

use super::api::Press;
use super::runs::Run;
use crate::tasks::ops::{self, rows, Task};
use crate::tasks::store::DISPATCHER;

/// Where the tasks a wait names stand.
#[derive(Debug, PartialEq)]
pub enum Blockers {
    /// one is still to be done
    Open,
    /// every one is DONE
    Done,
    /// one will not be DONE: the questions for the human
    Gone(Asked),
}

/// What Dispatcher asks a human when a task waited for will not be DONE: its words, and its one option, going on
/// without that task (terminum-supervisor.md AC-230): an ID that says so, as the agent hears it, and its label.
#[derive(Debug, PartialEq)]
pub struct Asked {
    pub words: String,
    pub option: String,
    pub label: String,
}

/// How task `t` ended without being DONE, if it did: it never will be.
pub(crate) fn ended(status: &str, archived: bool) -> Option<&'static str> {
    if archived { Some("archived") } else if status == "FAILED" { Some("FAILED") } else { None }
}

/// "is" or "are", for `n` tasks.
pub(crate) fn is_are(n: usize) -> &'static str {
    if n == 1 { "is" } else { "are" }
}

/// Where the tasks of store keys `keys`, which task `id` waits for, stand: one narrow read a walk, of status alone.
pub(super) fn blockers(tx: &Transaction, id: &str, keys: &[String]) -> Result<Blockers, String> {
    let found: Vec<(String, String, bool)> = rows(tx, "SELECT slug, status, archived_at IS NOT NULL FROM tasks WHERE id IN (SELECT value FROM json_each(?1))",
        [serde_json::json!(keys).to_string()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    if found.len() < keys.len() {
        return Ok(Blockers::Gone(gone(id, None, "deleted")));
    }
    if let Some((slug, how)) = found.iter().find_map(|(slug, status, archived)| ended(status, *archived).map(|how| (slug, how))) {
        return Ok(Blockers::Gone(gone(id, Some(slug), how)));
    }
    Ok(if found.iter().all(|(_, status, _)| status == "DONE") { Blockers::Done } else { Blockers::Open })
}

/// A task waiting for others that a human must RUN one of (AC-210): its project's Auto-Dispatch is off and no run,
/// no session and no queue holds these TODO tasks it waits for.
#[derive(Debug, PartialEq)]
pub(crate) struct NeedsRun {
    /// the waiting task's store key, ID and project
    pub key: String,
    pub id: String,
    pub project: String,
    /// the IDs of the tasks it waits for that need a RUN, in the wait's order
    pub tasks: Vec<String>,
    /// the newest move among them: one back in TODO is a new line, even after a close (terminum-kanban.md AC-117)
    pub moved: i64,
    /// the waiting task's line a human closed or saw last (terminum-kanban.md AC-117)
    pub seen: Option<String>,
}

/// One task waited for that may need a RUN, with its waiting task: the store key of each, and the latter's ID, project
/// and line seen.
struct Row {
    key: String,
    id: String,
    project: String,
    seen: Option<String>,
    prerequisite: String,
    task: String,
    moved: i64,
}

/// The waits for other tasks that need a human's RUN, newest task first; or only those of the waiting tasks of store keys
/// `of`. `any`: whatever the project's Auto-Dispatch, for wait_for_task's answer, which so names what the card and the
/// line name.
pub(crate) fn needing_run(tx: &Transaction, of: Option<&[&str]>, any: bool) -> Result<Vec<NeedsRun>, String> {
    let of = of.map(|keys| serde_json::json!(keys).to_string());
    let found: Vec<Row> = rows(tx, &format!("WITH queued AS MATERIALIZED ({})
        SELECT w.task, t.slug, t.project, t.line_seen, p.id, p.slug, COALESCE((SELECT max(e.rowid) FROM events e WHERE e.task = p.id AND e.kind = 'move'), 0) FROM run_waits w
            JOIN tasks t ON t.id = w.task AND t.status = w.status AND t.archived_at IS NULL
            JOIN projects pr ON pr.id = w.project AND (?2 OR NOT pr.auto_on)
            JOIN json_each(w.after) j JOIN tasks p ON p.id = j.value
        WHERE w.after IS NOT NULL AND (?1 IS NULL OR w.task IN (SELECT value FROM json_each(?1)))
            AND p.status = 'TODO' AND p.archived_at IS NULL AND p.session_key IS NULL AND p.id NOT IN (SELECT task FROM queued)
        ORDER BY t.number DESC, j.key", super::waits::members()),
        (of, any), |r| Ok(Row { key: r.get(0)?, id: r.get(1)?, project: r.get(2)?, seen: r.get(3)?, prerequisite: r.get(4)?, task: r.get(5)?, moved: r.get(6)? }))?;
    let mut out: Vec<NeedsRun> = Vec::new();
    // a run being started, or one whose agent still holds it in a turn, is no task nobody runs: read once a task
    let mut held: HashMap<String, bool> = HashMap::new();
    for Row { key, id, project, seen, prerequisite, task, moved } in found {
        let busy = match held.get(&prerequisite) {
            Some(b) => *b,
            None => {
                let b = super::runs::holding(tx, &prerequisite)?.is_some();
                held.insert(prerequisite, b);
                b
            }
        };
        if busy {
            continue;
        }
        match out.last_mut() {
            Some(n) if n.key == key => {
                n.tasks.push(task);
                n.moved = n.moved.max(moved);
            }
            _ => out.push(NeedsRun { key, id, project, tasks: vec![task], moved, seen }),
        }
    }
    Ok(out)
}

/// The questions when `blocker` (none: deleted), which `id` waited for, ended `how`, in AC-157's three parts: going on
/// without it is the one choice its window keys; the other ways are keys of their own (Archive, Answer) or the
/// blocker's own RUN.
fn gone(id: &str, blocker: Option<&str>, how: &str) -> Asked {
    let named = blocker.unwrap_or("a task that was deleted");
    let again = blocker.map_or(String::new(), |b| format!("; or RUN {b} again from its own card first, then come back to {id}"));
    let words = format!("Why you are needed: {id} waited for {named}, which is {how}, so Dispatcher cannot go on with {id} by itself.\n\
        Recommended:\n1. Go on without it: {id}'s conversation goes on. Other options: Answer with your own words instead; Archive {id}{again}.\n\
        Details: {id}'s agent said it could not go on before {named} was DONE (Blocked by on its card says why). Dispatcher goes on with a waiting task by itself only once every task it waits for is DONE; {named} is {how} instead.");
    // the agent hears the option's ID alone ("Go ahead with option without-api-9."), never a label (AC-209)
    let option = blocker.map(|b| format!("without-{}", b.to_ascii_lowercase()))
        .filter(|o| o.len() <= crate::tasks::choices::ID_MOST && o.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'))
        .unwrap_or_else(|| "without-it".into());
    Asked { words, option, label: format!("Go on without {}", blocker.unwrap_or("it")) }
}

/// The wait of store key `key` (task `id`) ends: `asked` asks a human, its going on a key, and it waits for them
/// (AC-157's RUN goes on).
pub(super) fn ask(tx: &Transaction, key: &str, id: &str, asked: &Asked) -> Result<(), String> {
    super::waits::remove(tx, key)?;
    let choices = serde_json::json!({"kind": "operational", "recommended": asked.option,
        "options": [{"id": asked.option, "label": asked.label}]});
    crate::tasks::comments::wait_for_owner(tx, DISPATCHER, &ops::get(tx, id)?, &asked.words, &choices, ops::now()).map(drop)
}

/// What the agent hears through the gate once the tasks `after` it waited for are DONE: fixed words with IDs.
pub(super) fn go_on(id: &str, after: &[String]) -> String {
    format!("[terminum Dispatcher] {id}: {}, which it waited for, {} DONE, and Dispatcher resumed this conversation. \
        Go on with {id}: bring in their work (merge the project's branch where they landed), run your checks again, then finish it as you were asked.", after.join(", "), is_are(after.len()))
}

/// The words of a session closed while its task waits for other tasks.
pub const CLOSED: &str = "Session closed: it waits for other tasks. Dispatcher resumes this conversation once they are DONE.";

/// Task `id`, which `run` holds, now waits for `blockers` (tasks of its project, none DONE, FAILED or archived), moved
/// to TODO by `author`: its press is kept, as who started the run and how (AC-183), to go on once they are DONE, and its
/// session closes as after a question. The wait remembers TODO, the column a move away from calls it off (AC-158).
pub(crate) fn keep(tx: &Transaction, run: &Run, author: &str, id: &str, blockers: &[Task], at: i64) -> Result<(), String> {
    ops::move_to(tx, author, id, "TODO", at)?;
    super::runs::change(tx, &run.id, |r| r.asked = true)?;
    let (how, by) = super::runs::started(tx, &run.id)?;
    let ids: Vec<String> = blockers.iter().map(|b| b.id.clone()).collect();
    let body = serde_json::to_value(Press::after(how, &by, &ids)).map_err(|e| e.to_string())?;
    // store keys, which stay when a task moves to another project and its ID changes
    let keys: Vec<String> = blockers.iter().map(|b| b.key.clone()).collect();
    let t = ops::get(tx, id)?;
    super::waits::add_after(tx, &t, &run.agent_id, &t.project, &body, &keys, at)?;
    ops::log(tx, &t.key, DISPATCHER, "told", &format!("It waits for {}: Dispatcher goes on with it in its conversation once {} DONE.", ids.join(", "), if ids.len() == 1 { "that is" } else { "they are" }), None, at).map(drop)
}

#[cfg(test)]
#[path = "after_tests.rs"]
mod tests;
