// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! finish_task (`terminum-dispatcher.md` AC-123, AC-166): an agent's result in its sections makes its task DONE, a
//! routine's result a report in the human's Inbox too (terminum-reports.md AC-272); a result without them, or of work
//! not done, stays a comment.

use rusqlite::Transaction;
use serde_json::Value;

use super::closeout;
use super::tools::{arg, movable, Who};
use super::ops::{self, Task};
use crate::plans::rules;

/// `args.id`'s result `args.result`, written by `me`: what the agent is told, and the tasks it changed.
pub(super) fn finish(tx: &Transaction, who: &Who, args: &Value, me: &str, at: i64, auto_round: bool) -> Result<(String, Vec<String>), String> {
    let id = arg(args, "id")?;
    if args.get("report").is_some_and(|r| !r.is_null()) {
        return Err(GONE_REPORT.into());
    }
    let t = movable(tx, who, id)?;
    if let Some(why) = crate::integrate::agent::finish_refused(tx, &t.key)? {
        return Err(why);
    }
    super::integration_queue::stays_queued(tx, &t)?;
    after_its_subtasks(tx, &t)?;
    let raw = arg(args, "result")?;
    let result = rules::clean(raw);
    // A malformed result stays a comment and leaves the task in place (AC-123).
    let form = closeout::form_of(tx, &t.key)?;
    if let Some(why) = closeout::refusal(id, &t.status, &result, form) {
        ops::comment(tx, me, id, &result, at)?;
        return Ok((why, vec![id.to_string()]));
    }
    crate::supervisor::experiment_review::finish(tx,&t.key,&who.key,&result,at)?;
    let document = closeout::result_document(&result, form);
    ops::comment(tx, me, id, &document, at)?;
    let changed = vec![id.to_string()];
    ops::move_to(tx, me, id, "DONE", at)?;
    let made = crate::reports::sources::routine_result(tx, &t, &document, me, at)?;
    let mut said = vec![match made {
        Some(report) => format!("{id} is DONE; its result went to the human's Inbox as {report}."),
        None => format!("{id} is DONE, with your result."),
    }];
    crate::dispatcher::runs::finished(tx, &t.key)?;
    // what it leaves is on the board by terminum's word, and what it names and is not there is said (AC-166)
    said.extend(closeout::made_line(tx, &t)?);
    let unknown = closeout::unknown_ids(tx, &result)?;
    if !unknown.is_empty() {
        said.push(closeout::unknown_words(&unknown));
    }
    let untracked = closeout::untracked(tx, &result)?;
    if !untracked.is_empty() {
        said.push(closeout::untracked_words(&untracked));
    }
    // an agent's own task done: where it learns to say what got in its way (terminum-agents.md AC-300)
    if !who.supervisor && !auto_round {
        said.push(crate::feedback::tools::AT_FINISH.into());
    }
    Ok((said.join(" "), changed))
}

/// What finish_task's old report argument is refused with: the report goes by its own tool (terminum-reports.md AC-266).
pub(crate) const GONE_REPORT: &str = "finish_task takes no report: give the report by execute_tool(\"create_report\", {task, title, summary, body}), then call finish_task again without it.";

/// A main task ends last: refused while a subtask its run took is not DONE (terminum-dispatcher.md AC-185).
pub(super) fn after_its_subtasks(tx: &Transaction, t: &Task) -> Result<(), String> {
        if tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_experiments WHERE task=?1 AND submitted_sha IS NOT NULL
            AND candidate IS NULL)",[&t.key],|r|r.get::<_,bool>(0)).map_err(crate::tasks::ops::sql)? {
            return Err("The repair is still unpublished. Resolve the return and resubmit this task, or record the blocker.".into());
        }
    let open = crate::dispatcher::runs::subtasks_open(tx, &t.key)?;
    if open.is_empty() {
        return Ok(());
    }
    Err(format!("{0} is a main task: its subtasks of this run are not DONE: {1}. Finish them first; when a cause that can be removed {2} holds one, ask by execute_tool(\"ask_human\", {{id, questions}}); when one cannot be done at all, move {0} to FAILED saying why by execute_tool(\"move_task\", {{id, to, why}}).", t.id, open.join(", "), super::closeout::removable!()))
}
