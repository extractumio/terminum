// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The texts a Boss's sessions could not take when they were sent (`terminum-boss.md` AC-322): one a session, each with
//! what its session was then. What becomes of one is a row of the Boss's journal: typed, dropped, cancelled.

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::journal::{self, New, Outcome, ACT};
use super::seat::{self, State};
use crate::app::Shared;
use crate::dispatcher::{asks_the_owner, runs, Front};
use crate::tasks::api::store;
use crate::tasks::ops::{self, sql};
use crate::tasks::store::{DISPATCHER, HUMAN};
use crate::tmux::PaneState;

/// How long a text is kept.
const DAY: i64 = 24 * 3600;
const DROPPED: &str = "Kept text dropped";
const PROMPTED: &str = "a human's prompt went into it after the text was sent";

/// What a session was when a text was sent to it: a text is typed into the same alone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Facts {
    pub conversation: String,
    /// its last turn, and whether that ended leaving a question to the user
    pub turn: Option<String>,
    pub asks: bool,
    /// its open tasks, and the run that holds it
    pub tasks: Vec<String>,
    pub run: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Kept {
    pub id: i64,
    pub key: String,
    pub project: String,
    /// the session's title when the text was sent
    pub title: String,
    pub text: String,
    /// the Boss's `why`
    pub reason: String,
    pub facts: Facts,
    /// why it is not typed yet
    pub why: String,
    /// the journal's row of the try that types it
    pub typing: Option<i64>,
    pub at: i64,
}

const COLUMNS: &str = "SELECT id, pane_key, project, title, text, reason, facts, why, typing, at FROM boss_texts";

fn of_row(r: &rusqlite::Row) -> rusqlite::Result<Kept> {
    // facts nobody can read match no session: the text is dropped
    Ok(Kept { id: r.get(0)?, key: r.get(1)?, project: r.get(2)?, title: r.get(3)?, text: r.get(4)?, reason: r.get(5)?,
        facts: serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default(), why: r.get(7)?, typing: r.get(8)?, at: r.get(9)? })
}

pub(crate) fn get(tx: &Transaction, id: i64) -> Result<Option<Kept>, String> {
    tx.query_row(&format!("{COLUMNS} WHERE id = ?1"), [id], of_row).optional().map_err(sql)
}

/// Every kept text, the oldest first, with its session's pane.
pub(super) fn all(tx: &Transaction) -> Result<Vec<(i64, String)>, String> {
    ops::rows(tx, "SELECT id, pane_key FROM boss_texts ORDER BY id", [], |r| Ok((r.get(0)?, r.get(1)?)))
}

/// `project`'s for its Boss panel.
pub(crate) fn list(tx: &Transaction, project: &str) -> Result<Vec<Value>, String> {
    let all = ops::rows(tx, &format!("{COLUMNS} WHERE project = ?1 ORDER BY id"), [project], of_row)?;
    Ok(all.into_iter().map(|k| json!({"id": k.id, "session": k.title, "text": crate::sent::redact(&k.text), "reason": k.reason, "why": k.why, "at": k.at, "until": k.at + DAY})).collect())
}

/// Keeps `text`, in the place of the one its session had: its ID, and whether it took another's place.
pub(crate) fn keep(tx: &Transaction, text: &Kept) -> Result<(i64, bool), String> {
    let replaced = tx.execute("DELETE FROM boss_texts WHERE pane_key = ?1", [&text.key]).map_err(sql)? > 0;
    tx.execute("INSERT INTO boss_texts (pane_key, project, title, text, reason, facts, why, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        (&text.key, &text.project, &text.title, &text.text, &text.reason, json!(text.facts).to_string(), &text.why, text.at)).map_err(sql)?;
    Ok((tx.last_insert_rowid(), replaced))
}

/// It waits on, `why` said; no try is typing it.
pub(super) fn waits(tx: &Transaction, id: i64, why: &str) -> Result<(), String> {
    tx.execute("UPDATE boss_texts SET why = ?2, typing = NULL WHERE id = ?1", (id, why)).map(drop).map_err(sql)
}

pub(super) fn remove(tx: &Transaction, id: i64) -> Result<bool, String> {
    tx.execute("DELETE FROM boss_texts WHERE id = ?1", [id]).map(|n| n == 1).map_err(sql)
}

/// The row of the journal that tells of `text`: `what` became of it, by terminumd or the owner.
fn told<'a>(text: &'a Kept, what: &'a str) -> New<'a> {
    New { kind: ACT, what, task: text.facts.tasks.first().map(String::as_str), session: Some(&text.title), why: Some(&text.reason), ..New::default() }
}

fn gone(tx: &Transaction, text: &Kept, what: &str, words: &str) -> Result<(), String> {
    if !remove(tx, text.id)? {
        return Ok(());
    }
    let row = journal::open(tx, &text.project, &told(text, what), ops::now())?;
    journal::done(tx, row, words, None, ops::now())
}

/// `text` is typed no more, a journal row saying why. One a try was typing has that try's row, which says itself how it ended.
pub(super) fn drop_it(tx: &Transaction, text: &Kept, why: &str) -> Result<(), String> {
    match text.typing {
        Some(_) => remove(tx, text.id).map(drop),
        None => gone(tx, text, DROPPED, &format!("Not typed: {why}.")),
    }
}

/// The texts kept for pane `key`, or of `project`, are dropped, `why` their rows' word.
fn drop_all(tx: &Transaction, column: &str, of: &str, why: &str) -> Result<(), String> {
    ops::rows(tx, &format!("{COLUMNS} WHERE {column} = ?1"), [of], of_row)?.iter().try_for_each(|text| drop_it(tx, text, why))
}

/// The owner turned `project`'s Boss off.
pub(super) fn turned_off(tx: &Transaction, project: &str) -> Result<(), String> {
    drop_all(tx, "project", project, "the Boss was turned off")
}

/// The owner's Cancel of text `id`.
pub(crate) fn cancel(tx: &Transaction, project: &str, id: i64) -> Result<(), String> {
    let text = get(tx, id)?.filter(|k| k.project == project).ok_or("That text is not kept any more: it was typed, dropped or replaced.")?;
    if text.typing.is_some() {
        return Err("It is being typed now.".into());
    }
    gone(tx, &text, "Kept text cancelled", "Cancelled by the owner; not typed.")
}

/// What the session in pane `key` works on: its open tasks, and the run that holds it.
pub(crate) fn work(tx: &Transaction, key: &str) -> Result<(Vec<String>, Option<runs::Run>), String> {
    Ok((crate::tasks::marks::of_session(tx, key)?, runs::in_pane(tx, key)?))
}

/// Whether a question of one of `tasks` waits for its owner alone (AC-326).
pub(crate) fn owners(tx: &Transaction, tasks: &[String]) -> Result<bool, String> {
    for id in tasks {
        if asks_the_owner(tx, id)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Why `text` is to be typed no more, by what the store and tmux's list say now; none while it stands.
pub(super) fn ends(app: &Shared, tx: &Transaction, text: &Kept, now: i64) -> Result<Option<String>, String> {
    if seat::of(tx, &text.project)?.is_none_or(|s| s.state != State::On) {
        return Ok(Some("the Boss is off".into()));
    }
    if app.tmux.pane_state(&text.key) == PaneState::Closed {
        return Ok(Some("the session closed".into()));
    }
    let member: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM project_members WHERE project = ?1 AND pane_key = ?2)", (&text.project, &text.key), |r| r.get(0)).map_err(sql)?;
    if !member {
        return Ok(Some("the session left the project".into()));
    }
    if now - text.at >= DAY {
        return Ok(Some(format!("the session did not take it in 24 hours ({})", text.why)));
    }
    let (tasks, run) = work(tx, &text.key)?;
    let why = if run.map(|r| r.id) != text.facts.run { "the session's run changed" }
        else if tasks != text.facts.tasks { "the session's task changed" }
        else if owners(tx, &tasks)? { "its task asks its owner a question, which is theirs to answer" }
        else { return Ok(None) };
    Ok(Some(why.into()))
}

/// Why a text does not go to its session as `front` found it.
pub(super) enum Held {
    /// it is to be typed no more
    Over(&'static str),
    /// it passes by itself
    Now(&'static str),
}

/// Whether the turn that is the session's last now holds `text` back: one a human began since, one whose beginning
/// terminumd did not hear, a human's answer, typed by Dispatcher, to the question that stood there; or a question its
/// agent asked since, which a text sent before it does not answer, and would take from its owner.
pub(super) fn turned(tx: &Transaction, text: &Kept, at: &Front) -> Result<Option<Held>, String> {
    let facts = &text.facts;
    if work(tx, &text.key)?.1.is_some_and(|run| run.is_starting()) {
        return Ok(Some(Held::Now("its run is starting")));
    }
    if at.conversation.as_ref() != Some(&facts.conversation) {
        return Ok(None);                           // another conversation is the gate's to say
    }
    let asked = Held::Now("its agent asked a question after the text was sent: a text sent now would answer it");
    let Some(turn) = at.turn.as_ref().filter(|turn| Some(*turn) != facts.turn.as_ref()) else {
        return Ok(Some(asked).filter(|_| at.asks && !facts.asks));
    };
    let by: Option<String> = tx.query_row("SELECT t.sender FROM conversation_turns t JOIN conversations c ON c.id = t.conversation WHERE c.session = ?1 AND t.turn = ?2",
        (&facts.conversation, turn), |r| r.get(0)).optional().map_err(sql)?;
    Ok(match by.as_deref() {
        None => Some(Held::Over("a prompt terminumd did not hear of went into it after the text was sent")),
        Some(HUMAN) => Some(Held::Over(PROMPTED)),
        Some(DISPATCHER) if facts.asks => Some(Held::Over("its question was answered meanwhile")),
        Some(_) => Some(asked).filter(|_| at.asks),
    })
}

/// A main agent's hook that says a human's word went into pane `key`, a prompt or the answer to a question its agent
/// asked in a dialog: a text kept from before it is dropped. `sender`: whose the prompt is. A lookup where none is kept.
pub(crate) fn heard(app: &Shared, key: &str, ev: &Value, sender: &str) {
    let tool = ev["tool"].as_str().unwrap_or("");
    // an asynchronous question's tool ends as it is asked
    let dialog = tool.starts_with("AskUserQuestion") || tool.starts_with("request_user_input") && !tool.starts_with("request_user_input_async");
    let why = match ev["event"].as_str() {
        Some("UserPromptSubmit") if sender == HUMAN && ev["own"] != true => PROMPTED,
        Some("PostToolUse") if dialog => "a human answered its question meanwhile",
        _ => return,
    };
    if !app.boss.text_waits(key) {
        return;
    }
    let (app, key) = (app.clone(), key.to_string());
    tokio::spawn(async move {
        if let Err(error) = store(&app, move |tx| drop_all(tx, "pane_key", &key, why)).await {
            tracing::warn!(event = "boss.kept", %error);
        }
        let _ = super::read(&app).await;
    });
}

/// The list's rows of sessions a kept text waits for say so.
pub(crate) fn mark(app: &Shared, groups: &mut [Value]) {
    for it in groups.iter_mut().flat_map(|g| g["items"].as_array_mut().into_iter().flatten()) {
        let waits = it["id"].as_str().is_some_and(|key| app.boss.text_waits(key));
        match it.as_object_mut() {
            Some(o) if waits => { o.insert("bossWaits".into(), Value::Bool(true)); }
            Some(o) => { o.remove("bossWaits"); }
            None => {}
        }
    }
}

/// The try whose journal's row is `row` ended: with the text's going, `Partly` where its Enter is not known to have gone.
pub(super) fn went(tx: &Transaction, id: i64, row: i64, outcome: Outcome, words: &str) -> Result<(), String> {
    remove(tx, id)?;
    journal::end(tx, row, outcome, words, None, ops::now()).map(drop)
}

/// A try is about to type `id`: the row of the journal that will say how it ended is `sent`'s own call's, else a new one.
/// Refused, with why, where the text no longer stands.
pub(crate) fn claim(app: &Shared, tx: &Transaction, id: i64, sent: Option<i64>) -> Result<i64, String> {
    let text = get(tx, id)?.ok_or("it was cancelled, or another took its place")?;
    if let Some(why) = ends(app, tx, &text, ops::now())? {
        return Err(why);
    }
    let row = match sent {
        Some(row) => row,
        None => journal::open(tx, &text.project, &New { typed: Some(&text.text), lasting: true, ..told(&text, "Kept text typed") }, ops::now())?,
    };
    tx.execute("UPDATE boss_texts SET typing = ?2 WHERE id = ?1", (id, row)).map_err(sql)?;
    Ok(row)
}
