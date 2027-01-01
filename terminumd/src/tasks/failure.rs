// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Why a task is FAILED (terminum-kanban.md AC-296): every move there keeps its cause and its mover's reason, and a
//! FAILED task says who failed it, why, whether it can be run again and what to do first. One writer (`fail`), one
//! reader (`of`); the page draws what the reader says.

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use super::ops::{self, sql, Task};
use super::{agents, schedules};
use crate::cli::agentsetup::label;
use crate::dispatcher::runs;

/// What failed a task, by what running it again takes. Its code is kept on the move (`$.cause`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cause {
    /// its session, agent or run ended or went quiet under it: nothing of the task itself
    Interrupted,
    /// nobody answered its agent's question in time
    Unanswered,
    /// its agent's turn failed: a usage limit, the model's service
    TurnFailed,
    /// its time budget ran out
    Budget,
    /// its session used more memory than allowed
    Memory,
    /// its session did not start, or its wait for a start was called off
    NotStarted,
    /// its agent's conversation cannot go on
    NoConversation,
    /// a human gave up on its run
    GaveUp,
    /// a human closed it as not wanted
    NotWanted,
    /// its agent: it cannot be done at all
    AgentSaid,
    /// its agent: it depends on another task that failed first
    Blocked,
    /// failed before causes were kept, by words no cause is known for (schema72.sql)
    Unknown,
}

const ALL: [Cause; 12] = [Cause::Interrupted, Cause::Unanswered, Cause::TurnFailed, Cause::Budget, Cause::Memory, Cause::NotStarted, Cause::NoConversation,
    Cause::GaveUp, Cause::NotWanted, Cause::AgentSaid, Cause::Blocked, Cause::Unknown];

/// What RUN does with a task (terminum-dispatcher.md AC-122): whose agent has a conversation, and with none.
const GOES_ON: &str = "it goes on in its agent's conversation";
const STARTS: &str = "a new conversation starts with the task's text and its comments";

/// How the reason begins of a session whose window opened and whose agent did not take its task
/// (terminum-dispatcher.md AC-121).
pub(crate) const DID_NOT_START: &str = "Session did not start: ";
/// What follows it when the window's folder was not there: the agent's command did not run.
pub(crate) fn no_folder(folder: &str) -> String {
    format!("The folder {folder} does not exist there")
}

impl Cause {
    pub fn code(self) -> &'static str {
        match self {
            Cause::Interrupted => "interrupted",
            Cause::Unanswered => "unanswered",
            Cause::TurnFailed => "turn_failed",
            Cause::Budget => "budget",
            Cause::Memory => "memory",
            Cause::NotStarted => "not_started",
            Cause::NoConversation => "no_conversation",
            Cause::GaveUp => "gave_up",
            Cause::NotWanted => "not_wanted",
            Cause::AgentSaid => "agent_said",
            Cause::Blocked => "blocked",
            Cause::Unknown => "unknown",
        }
    }

    /// A code no cause has (none, a newer terminum's): unknown.
    fn of_code(code: Option<&str>) -> Cause {
        ALL.into_iter().find(|c| Some(c.code()) == code).unwrap_or(Cause::Unknown)
    }

    /// Whether running it again can finish it (none: not known), and what a human does: the steps to run it again,
    /// or why there are none. `run`: what RUN does with it, `GOES_ON` or `STARTS`.
    fn recovery(self, run: &str) -> (Option<bool>, String) {
        match self {
            Cause::Interrupted => (Some(true), format!("Press Run: {run}.")),
            Cause::Unanswered => (Some(true), format!("Write your answer as a comment, then press Run: {run}.")),
            Cause::TurnFailed => (Some(true), format!("Wait until what failed the turn is over (a usage limit until it resets, the model's service until it answers), then press Run: {run}.")),
            Cause::Budget => (Some(true), format!("Press Run: {run}, its time budget anew. If the work needs longer, raise Budget in this window first.")),
            Cause::Memory => (Some(true), format!("Press Run: {run}. If it reaches the limit again, raise it in the project's window (Memory limits) or split the task.")),
            Cause::NotStarted => (Some(true), "Remove the cause named above, then press Run.".into()),
            Cause::NoConversation => (Some(true), format!("Press Run from scratch, on its Status line: {STARTS}.")),
            Cause::GaveUp => (Some(true), format!("Press Run to take it up again: {run}.")),
            Cause::NotWanted => (Some(false), "Nothing is to be done. Bring back returns it to the board if it is wanted after all.".into()),
            Cause::AgentSaid => (Some(false), "Its agent found that it cannot be done as it is written, so running it again as it is would end the same. Change its text or split it, then press Run; or close it.".into()),
            // its words name the tasks: `of`
            Cause::Blocked => (Some(true), String::new()),
            Cause::Unknown => (None, format!("Its cause was not recorded, so terminum cannot say whether it can be run again. Press Run to try: {run}.")),
        }
    }
}

/// The reason its mover gave with move `m` (an event's alias), its `column`: the `why` it wrote with it, the first
/// after it at its time, never a later note of the same author. One rule for a failed task's line (AC-117), its
/// window and a firing's Out (AC-164).
pub(crate) fn why_of(column: &str) -> String {
    format!("(SELECT e.{column} FROM events e WHERE e.task = m.task AND e.kind = 'why' AND e.author = m.author AND e.at = m.at AND e.rowid > m.rowid ORDER BY e.rowid LIMIT 1)")
}

/// Task `id` is FAILED by `author` for `cause`, `why` its reason in words: the only way there. One already FAILED
/// stays as it failed.
pub fn fail(tx: &Transaction, author: &str, id: &str, cause: Cause, why: &str, at: i64) -> Result<(), String> {
    fail_with(tx, author, id, json!({"cause": cause.code()}), why, at)
}

fn fail_with(tx: &Transaction, author: &str, id: &str, kept: Value, why: &str, at: i64) -> Result<(), String> {
    let t = ops::get(tx, id)?;
    if t.status == "FAILED" {
        return Ok(());
    }
    super::columns::move_with(tx, author, id, "FAILED", None, kept, at)?;
    ops::log(tx, &t.key, author, "why", why, None, at).map(drop)
}

/// Task `id`, already FAILED, failed anew: a run of it ended before its agent took it (a session that did not
/// start, a conversation that cannot go on). This failure is its own from now on. Whether it was FAILED.
pub fn again(tx: &Transaction, author: &str, id: &str, cause: Cause, why: &str, at: i64) -> Result<bool, String> {
    let t = ops::get(tx, id)?;
    if t.status != "FAILED" {
        return Ok(false);
    }
    super::columns::place_marked(tx, author, &t, "FAILED", None, json!({"cause": cause.code()}), at)?;
    ops::log(tx, &t.key, author, "why", why, None, at).map(|_| true)
}

/// An agent's `move_task` to FAILED: refused without `why`, so no task fails without a reason. FAILED is for work
/// that cannot be done at all (a cause a human can remove asks by ask_human), or, with `waits_for`, for a task that
/// depends on one of its project that failed first.
pub(super) fn by_agent(tx: &Transaction, me: &str, t: &Task, args: &Value, at: i64) -> Result<(), String> {
    let id = &t.id;
    let why = crate::plans::rules::clean(args["why"].as_str().unwrap_or(""));
    if why.chars().count() > super::attrs::REASON_MOST {
        return Err(format!("why: at most {} characters.", super::attrs::REASON_MOST));
    }
    if why.is_empty() {
        return Err(format!("{id} goes to FAILED only with its reason: execute_tool(\"move_task\", {{id, to, why}}), why saying in a sentence or two what makes it impossible; a task that only depends on another that failed names that one too: {{id, to, why, waits_for}}. A cause a human can remove is no failure: ask by execute_tool(\"ask_human\", {{id, questions}})."));
    }
    let kept = match args["waits_for"].as_str().filter(|s| !s.is_empty()) {
        None => json!({"cause": Cause::AgentSaid.code()}),
        Some(other) => {
            let other = ops::get(tx, other)?;
            if other.key == t.key || other.project != t.project || other.status != "FAILED" {
                return Err(format!("waits_for: another task of {id}'s project, the one that failed first"));
            }
            json!({"cause": Cause::Blocked.code(), "waits_for": other.key})
        }
    };
    fail_with(tx, me, id, kept, &why, at)
}

/// A session of `t` that did not start, `run` its last: the agent and the command line it ran, without secrets, and what
/// to do: what to put right, the agent Run starts on, and whether its schedule starts it so again.
fn failed_start(tx: &Transaction, t: &Task, run: &runs::Run) -> Result<(Value, String), String> {
    let agent = agents::in_project(tx, &run.agent_id, &t.project)?;
    let name = agent.as_ref().map_or(&run.agent_name, |a| &a.name);
    let as_it_ran = agent.as_ref().filter(|a| a.line == run.command);
    let next = agents::starts_on(tx, t)?;
    let on = next.as_ref().map(|a| format!(": it starts on {}", a.name)).unwrap_or_default();
    let steps = match (&agent, as_it_ran) {
        (None, _) => format!("{name} is no longer in the pool. Press Run{on}."),
        _ if next.is_some_and(|a| a.id != run.agent_id) => format!("Press Run{on}, not {name}."),
        (_, None) => format!("{name} has another command line now. Press Run{on}."),
        (_, Some(a)) => match agents::other_program(&a.kind, &a.command) {
            Some(other) => format!("{name}'s command starts {}, and its Kind is {}: change one of them in its window, then press Run{on}.", label(other), label(&a.kind)),
            None => format!("Remove the cause named above, then press Run{on}."),
        },
    };
    let again = schedules::of_task(tx, &t.key)?.filter(|s| as_it_ran.is_some() && !s.paused && s.deleted_at.is_none() && s.agent == run.agent_id)
        .map(|s| format!(" {} starts {name} the same way at each firing until the cause is removed.", s.key)).unwrap_or_default();
    let start = json!({"agent": name, "agent_id": agent.as_ref().map(|a| &a.id), "command": crate::sent::redact(&run.command)});
    Ok((start, steps + &again))
}

/// Why `t` failed, for its window and the tools (AC-296); none unless it stands in FAILED.
pub fn of(tx: &Transaction, t: &Task) -> Result<Option<Value>, String> {
    if t.status != "FAILED" {
        return Ok(None);
    }
    let last = runs::last_of(tx, &t.key)?;
    let run = if last.as_ref().is_some_and(|r| r.agent_session.is_some()) { GOES_ON } else { STARTS };
    // a move of before a reason was required: an agent's comment just before it said why, never a question
    let moved = tx.query_row(&format!("SELECT m.at, u.name, m.text, json_extract(m.data, '$.cause'), json_extract(m.data, '$.waits_for'), json_extract(m.data, '$.run'), coalesce({why},
            (SELECT c.text FROM events c WHERE u.kind = 'agent' AND c.task = m.task AND c.kind = 'comment' AND c.author = m.author AND c.rowid < m.rowid
                AND c.at >= m.at - 60 AND json_extract(c.data, '$.questions') IS NULL ORDER BY c.rowid DESC LIMIT 1))
        FROM events m JOIN users u ON u.id = m.author WHERE m.task = ?1 AND m.kind = 'move' AND json_extract(m.data, '$.to') = 'FAILED'
        ORDER BY m.at DESC, m.rowid DESC LIMIT 1", why = why_of("text")), [&t.key], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, Option<String>>(4)?, r.get::<_, Option<String>>(5)?, r.get::<_, Option<String>>(6)?))).optional().map_err(sql)?;
    let Some((at, by, words, code, waits_for, in_run, why)) = moved else {
        let (recoverable, recover) = Cause::Unknown.recovery(run);
        return Ok(Some(json!({"why": "No reason was recorded.", "cause": Cause::Unknown.code(), "recoverable": recoverable, "recover": recover})));
    };
    let cause = Cause::of_code(code.as_deref());
    let (recoverable, mut recover) = cause.recovery(run);
    if cause == Cause::Blocked {
        let slug = |key: &str| tx.query_row("SELECT slug FROM tasks WHERE id = ?1", [key], |r| r.get::<_, String>(0)).optional().map_err(sql);
        let other = match waits_for { Some(key) => slug(&key)?, None => None }.unwrap_or_else(|| "a task that is gone".into());
        let run = t.parent.as_deref().map_or_else(|| "Run".to_string(), |main| format!("Run on its main task {main}"));
        recover = format!("It depends on {other}, which failed first. Deal with {other} as its window says, then press {run}: what is not DONE runs again.");
    }
    // no reason at all: its own words, who moved it
    let why = why.or(words).unwrap_or_default();
    let mut start = None;
    if let Some(run) = last.filter(|run| cause == Cause::NotStarted && in_run.as_ref() == Some(&run.id) && why.strip_prefix(DID_NOT_START).is_some_and(|w| !w.starts_with(&no_folder(&run.folder)))) {
        let (what, steps) = failed_start(tx, t, &run)?;
        (start, recover) = (Some(what), steps);
    }
    let mut said = json!({"why": why, "by": by, "at": at, "cause": cause.code(), "recoverable": recoverable, "recover": recover});
    if cause == Cause::Unanswered && let Some(question) = super::reminders::expired(tx, t)? {
        said["remind"] = json!(question);
        said["recover"] = json!(format!("Only a manual check left? Keep it as a reminder without a deadline. To continue work, write your answer and press Answer. Then {run}."));
    }
    if let Some(start) = start {
        said["start"] = start;
    }
    Ok(Some(said))
}

#[cfg(test)]
#[path = "failure_tests.rs"]
mod tests;
