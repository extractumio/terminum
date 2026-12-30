// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Whose work a session, a run and a commit are (`terminum-boss.md` AC-327): the Boss's where it started the run, wrote
//! to the session since its last human's prompt, or made the task. Decided from what the store keeps, never from a
//! session's words; what is not known counts as the Boss's where the project ever had one.

use rusqlite::{OptionalExtension, Transaction};

use crate::app::Shared;
use crate::dispatcher::runs;
use crate::tasks::api::store;
use crate::tasks::ops::{self, sql, Task};

/// terminumd's second line on what the Boss's word sets going where a landing reaches production.
pub(crate) const SECOND_LINE: &str = "This is no go-ahead to land: a landing here reaches production, and the owner decides.";

/// Whether a landing of project `$project`, an SQL term, counts as reaching production: unless its owner said that it does not.
macro_rules! reaches {
    ($project:literal) => { concat!("NOT EXISTS (SELECT 1 FROM boss_seats bs WHERE bs.project = ", $project, " AND bs.production = 0)") };
}
pub(crate) use reaches;

pub(crate) fn reaches_production(tx: &Transaction, project: &str) -> Result<bool, String> {
    tx.query_row(concat!("SELECT ", reaches!("?1")), [project], |r| r.get(0)).map_err(sql)
}

/// A session as the marks know it: its agent's conversation, and its pane.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Place<'a> {
    pub conversation: Option<&'a str>,
    pub pane: Option<&'a str>,
}

/// A mark on a session, by which it goes when the words it was made for were not typed: its row, or, with no conversation
/// to mark, its run, and what the run was before.
#[derive(Clone, Debug)]
pub(crate) enum Mark {
    /// with its time: a row's number may come again once the row is gone
    Told(i64, i64),
    Run(String, Option<bool>),
}

/// The session at `place` takes words the Boss set going, at `at` (unix ms); `text`: the journal's row of a text of its, and
/// the `digest` of what is typed for it.
pub(crate) fn told(tx: &Transaction, project: &str, place: Place, text: Option<(i64, &str)>, at: i64) -> Result<Option<Mark>, String> {
    let Some(conversation) = place.conversation else { return Ok(None) };
    let (row, words) = text.unzip();
    tx.execute("INSERT INTO boss_told (conversation, project, pane_key, row, words, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", (conversation, project, place.pane, row, words, at)).map_err(sql)?;
    Ok(Some(Mark::Told(tx.last_insert_rowid(), at)))
}

/// Run `id`, which has no conversation to mark, is the Boss's work from here on.
pub(crate) fn told_run(tx: &Transaction, id: &str) -> Result<Mark, String> {
    let was = tx.query_row("SELECT led FROM runs WHERE id = ?1", [id], |r| r.get(0)).map_err(sql)?;
    tx.execute("UPDATE runs SET led = 1 WHERE id = ?1", [id]).map_err(sql)?;
    Ok(Mark::Run(id.into(), was))
}

/// The words `mark` was made for did not reach the session: it is what it was before.
pub(crate) fn unmarked(tx: &Transaction, mark: &Mark) -> Result<(), String> {
    match mark {
        Mark::Told(id, at) => tx.execute("DELETE FROM boss_told WHERE id = ?1 AND at = ?2", (id, at)),
        Mark::Run(id, was) => tx.execute("UPDATE runs SET led = ?2 WHERE id = ?1", (id, was)),
    }.map(drop).map_err(sql)
}

/// Whether a prompt with this `digest` is what the Boss's text typed into `conversation` said, though no hook told it in time
/// or another hand pressed its Enter; what was typed there is not known of a mark from before it was kept.
pub(super) fn said(tx: &Transaction, conversation: &str, words: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM boss_told WHERE conversation = ?1 AND row IS NOT NULL AND coalesce(words, ?2) = ?2)", (conversation, words), |r| r.get(0)).map_err(sql)
}

/// Nothing of the text whose journal's row is `row` was typed: the session is what it was before.
pub(super) fn untold(tx: &Transaction, row: i64) -> Result<(), String> {
    tx.execute("DELETE FROM boss_told WHERE row = ?1", [row]).map(drop).map_err(sql)
}

/// A human's prompt went into `place` at `at` (unix ms): what the Boss said there before is no longer its last word. A
/// mark of another conversation stays with that one, and leaves the pane.
pub(crate) fn prompted(tx: &Transaction, place: Place, at: i64) -> Result<(), String> {
    tx.execute("DELETE FROM boss_told WHERE conversation = ?1 AND at <= ?2", (place.conversation, at)).map_err(sql)?;
    tx.execute("UPDATE boss_told SET pane_key = NULL WHERE pane_key = ?1 AND at <= ?2", (place.pane, at)).map(drop).map_err(sql)
}

/// A human's start goes on in `place`, its prompt not taken yet: the marks there count no more, and come back where it is missed.
pub(crate) fn lifted(tx: &Transaction, place: Place, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_told SET lifted = 1 WHERE conversation = ?1 AND at <= ?2", (place.conversation, at)).map_err(sql)?;
    tx.execute("UPDATE boss_told SET pane_key = NULL WHERE pane_key = ?1 AND conversation IS NOT ?2 AND at <= ?3", (place.pane, place.conversation, at)).map(drop).map_err(sql)
}

/// An agent took the prompt of the start that goes on in `conversation`: what that lifted is gone.
pub(crate) fn taken(tx: &Transaction, conversation: Option<&str>) -> Result<(), String> {
    tx.execute("DELETE FROM boss_told WHERE conversation = ?1 AND lifted = 1", [conversation]).map(drop).map_err(sql)
}

/// Run `run`, still starting, ends there: what a human's prompt it never took lifted counts again.
pub(crate) fn missed(tx: &Transaction, run: &str) -> Result<(), String> {
    tx.execute("UPDATE boss_told SET lifted = 0 WHERE lifted = 1 AND conversation = (SELECT agent_session FROM runs WHERE id = ?1)", [run]).map(drop).map_err(sql)
}

/// Whether the session at `place` took words the Boss set going since its last human's prompt.
pub(crate) fn took(tx: &Transaction, place: Place) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM boss_told WHERE (conversation = ?1 OR pane_key = ?2) AND lifted = 0)", (place.conversation, place.pane), |r| r.get(0)).map_err(sql)
}

/// The same of the session in pane `key`, whose call of a tool this is: what it sets going is the Boss's work.
pub(crate) async fn caller(app: &Shared, key: &str) -> Result<bool, String> {
    let (key, conversation) = (key.to_string(), app.hooks.session(key).map(|(_, session)| session));
    store(app, move |tx| Ok(session(tx, Place { conversation: conversation.as_deref(), pane: Some(&key) })?.is_some())).await
}

/// Whether the Boss made task `key`.
fn made(tx: &Transaction, key: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM events WHERE task = ?1 AND kind = 'made' AND author GLOB 'boss:*')", [key], |r| r.get(0)).map_err(sql)
}

/// Why run `id` is the Boss's work, none where it is not. What is not known of a run is held against it where its project
/// ever had a Boss.
fn run(tx: &Transaction, id: &str) -> Result<Option<String>, String> {
    // who started it, whether such a session did, its conversation, whether its project ever had a Boss
    type Known = (Option<String>, Option<bool>, Option<String>, bool);
    let known: Option<Known> = tx.query_row("SELECT r.started_by, r.led, r.agent_session,
        EXISTS (SELECT 1 FROM boss_chapters c WHERE c.project = r.project) FROM runs r WHERE r.id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional().map_err(sql)?;
    let Some((by, led, conversation, had)) = known else { return Ok(None) };
    if by.is_some_and(|by| by.starts_with("boss:")) {
        return Ok(Some("the Boss started its run".into()));
    }
    match led {
        Some(true) => return Ok(Some("the Boss's words set its run going".into())),
        None if had => return Ok(Some("who set its run going was not kept".into())),
        _ => {}
    }
    for (key, slug) in ops::rows(tx, "SELECT t.id, t.slug FROM run_tasks m JOIN tasks t ON t.id = m.task WHERE m.run = ?1 ORDER BY t.number", [id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        if made(tx, &key)? {
            return Ok(Some(format!("the Boss made {slug}")));
        }
    }
    Ok(took(tx, Place { conversation: conversation.as_deref(), pane: None })?.then(|| TOOK.to_string()))
}

const TOOK: &str = "its session took the Boss's words, and no human prompted there since";

/// Whether run `id` is the Boss's work: its prompts carry the second line, and what goes on from it is too.
pub(crate) fn is_run(tx: &Transaction, id: &str) -> Result<bool, String> {
    Ok(run(tx, id)?.is_some())
}

/// Why what the session at `place` does is the Boss's work, none where it is not: it took its words, or the run there is.
fn session(tx: &Transaction, place: Place) -> Result<Option<String>, String> {
    if took(tx, place)? {
        return Ok(Some(TOOK.into()));
    }
    match place.pane.map(|key| runs::in_pane(tx, key)).transpose()?.flatten() {
        Some(r) => run(tx, &r.id),
        None => Ok(None),
    }
}

/// Why a commit of `task` queued from `caller` is the Boss's work, none where it is not: the run in the caller's pane, or
/// the task's last, is; the caller's session took its words; or it made the task.
pub(crate) fn work(tx: &Transaction, task: &Task, caller: Place) -> Result<Option<String>, String> {
    if made(tx, &task.key)? {
        return Ok(Some(format!("the Boss made {}", task.id)));
    }
    if let Some(why) = session(tx, caller)? {
        return Ok(Some(why));
    }
    runs::last_of(tx, &task.key)?.map_or(Ok(None), |r| run(tx, &r.id))
}

/// `text`, about to be typed into run `id` of `project`, with the second line where the run is the Boss's work.
pub(crate) fn with_line(tx: &Transaction, project: &str, id: &str, text: &str) -> Result<String, String> {
    if text.contains(SECOND_LINE) || !reaches_production(tx, project)? || !is_run(tx, id)? {
        return Ok(text.to_string());
    }
    Ok(format!("{text}\n\n{SECOND_LINE}"))
}

#[cfg(test)]
#[path = "led_tests.rs"]
mod tests;
