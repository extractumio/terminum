// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The texts a Boss's sessions could not take when they were sent (`terminum-boss.md` AC-322): one a session, each with
//! what its session was then. What becomes of one is a row of the Boss's journal: typed, dropped, cancelled.

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::journal::{self, New, Outcome, ACT};
use super::answers::{self, Answer};
use super::{led, lives};
use super::seat::{self, State};
use crate::app::Shared;
use crate::dispatcher::{digest, runs, takes_only_its_prompt, Front, Missed, MAY_STAND};
use crate::tasks::api::store;
use crate::tasks::ops::{self, sql};
use crate::tasks::projects::has_member;
use crate::tasks::store::{DISPATCHER, HUMAN};
use crate::tmux::hookstate::asks_in_dialog;
use crate::tmux::PaneState;

/// How long a text is kept.
const DAY: i64 = 24 * 3600;
const DROPPED: &str = "Kept text dropped";
const PROMPTED: &str = "a human's prompt went into it after the text was sent";
pub(crate) const BESIDE: &str = "its agent asked a question and goes on: a text sent once its turn is over would answer it";
const TASK_CHANGED: &str = "the session's task changed";
/// Why a text a try was typing when terminumd ended is typed no more.
pub(super) const STOPPED: &str = "terminumd stopped while typing it";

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
    /// its stay in the project (boss/lives.rs): one that left and came back has another
    pub stay: Option<i64>,
    /// how far the tasks' history went: what came after it is judged, also what was undone since
    pub seen: i64,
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
    /// the question of a task it answers in the owner's place (AC-326)
    pub answer: Option<Answer>,
}

const COLUMNS: &str = "SELECT id, pane_key, project, title, text, reason, facts, why, typing, at, answer FROM boss_texts";

fn of_row(r: &rusqlite::Row) -> rusqlite::Result<Kept> {
    // facts nobody can read match no session: the text is dropped
    Ok(Kept { id: r.get(0)?, key: r.get(1)?, project: r.get(2)?, title: r.get(3)?, text: r.get(4)?, reason: r.get(5)?,
        facts: serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default(), why: r.get(7)?, typing: r.get(8)?, at: r.get(9)?,
        answer: r.get::<_, Option<String>>(10)?.and_then(|a| serde_json::from_str(&a).ok()) })
}

pub(crate) fn get(tx: &Transaction, id: i64) -> Result<Option<Kept>, String> {
    tx.query_row(&format!("{COLUMNS} WHERE id = ?1"), [id], of_row).optional().map_err(sql)
}

fn of_pane(tx: &Transaction, key: &str) -> Result<Option<Kept>, String> {
    tx.query_row(&format!("{COLUMNS} WHERE pane_key = ?1"), [key], of_row).optional().map_err(sql)
}

/// Every kept text, the oldest first, with its session's pane.
pub(super) fn all(tx: &Transaction) -> Result<Vec<(i64, String)>, String> {
    ops::rows(tx, "SELECT id, pane_key FROM boss_texts ORDER BY id", [], |r| Ok((r.get(0)?, r.get(1)?)))
}

/// `project`'s for its Boss panel.
pub(crate) fn list(tx: &Transaction, project: &str) -> Result<Vec<Value>, String> {
    let all = ops::rows(tx, &format!("{COLUMNS} WHERE project = ?1 ORDER BY id"), [project], of_row)?;
    Ok(all.into_iter().map(|k| json!({"id": k.id, "session": k.title, "text": crate::sent::redact(&k.text), "reason": journal::line(&k.reason, crate::roles::boss::WHY_MOST), "why": k.why, "at": k.at, "until": k.at + DAY})).collect())
}

/// Keeps `text`, in the place of the one its session had: its ID, and whether it took another's place.
pub(crate) fn keep(tx: &Transaction, text: &Kept) -> Result<(i64, bool), String> {
    let there = of_pane(tx, &text.key)?;
    let replaced = there.is_some();
    match there {
        Some(before) if before.typing.is_some() => drop_it(tx, &before, STOPPED)?,
        Some(before) => { remove(tx, before.id)?; }
        None => {}
    }
    tx.execute("INSERT INTO boss_texts (pane_key, project, title, text, reason, facts, why, at, answer) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        (&text.key, &text.project, &text.title, &text.text, &text.reason, json!(text.facts).to_string(), &text.why, text.at, text.answer.as_ref().map(|a| json!(a).to_string()))).map_err(sql)?;
    Ok((tx.last_insert_rowid(), replaced))
}

/// Whether it waits on, `why` said, no try typing it: one dropped or cancelled meanwhile does not. `row`: the try's own row
/// of the journal, which ends with it.
pub(super) fn waits(tx: &Transaction, id: i64, why: &str, row: Option<i64>) -> Result<bool, String> {
    let stays = tx.execute("UPDATE boss_texts SET why = ?2, typing = NULL WHERE id = ?1", (id, why)).map_err(sql)? == 1;
    if let Some(row) = row {
        journal::end(tx, row, Outcome::Refused, &format!("Not typed: {why}.{}", if stays { " It stays kept." } else { "" }), None, ops::now())?;
    }
    Ok(stays)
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

/// `text` is typed no more, a journal row saying why. One a try was typing may have gone: that try's row says so, or a new
/// one where that has its end.
pub(super) fn drop_it(tx: &Transaction, text: &Kept, why: &str) -> Result<(), String> {
    let Some(row) = text.typing else { return gone(tx, text, DROPPED, &format!("Not typed: {why}.")) };
    let words = format!("Not known to be sent: {why}{MAY_STAND}.");
    if journal::end(tx, row, Outcome::Partly, &words, None, ops::now())? { remove(tx, text.id).map(drop) } else { gone(tx, text, DROPPED, &words) }
}

/// The owner turned `project`'s Boss off: its texts are dropped.
pub(super) fn turned_off(tx: &Transaction, project: &str) -> Result<(), String> {
    ops::rows(tx, &format!("{COLUMNS} WHERE project = ?1"), [project], of_row)?.iter().try_for_each(|text| drop_it(tx, text, "the Boss was turned off"))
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

/// Whether `text` may go to its session and to the open tasks it had: no question of the owner's stands there but the one it
/// answers by a rule (AC-326).
pub(crate) fn may(tx: &Transaction, text: &Kept) -> Result<(), String> {
    answers::may(tx, &text.project, &text.facts.tasks, led::Place { conversation: Some(&text.facts.conversation), pane: Some(&text.key) }, text.answer.as_ref())?;
    text.answer.as_ref().map_or(Ok(()), |answer| answers::asked_there(tx, answer, &text.facts.conversation))
}

/// The owner decided otherwise on the tasks `keys` or in the session at `place`: `project`'s texts for them are dropped.
pub(super) fn decided(tx: &Transaction, project: &str, keys: &[String], place: led::Place) -> Result<(), String> {
    for text in ops::rows(tx, &format!("{COLUMNS} WHERE project = ?1"), [project], of_row)? {
        let there = Some(text.key.as_str()) == place.pane || Some(text.facts.conversation.as_str()) == place.conversation;
        let of = text.facts.tasks.iter().map(|id| ops::key_of(tx, id)).collect::<Result<Vec<_>, _>>()?;
        if there || of.iter().any(|key| keys.contains(key)) {
            drop_it(tx, &text, "the owner decided here")?;
        }
    }
    Ok(())
}

/// How far the tasks' history goes now.
pub(crate) fn seen(tx: &Transaction) -> Result<i64, String> {
    tx.query_row("SELECT coalesce(max(rowid), 0) FROM events", [], |r| r.get(0)).map_err(sql)
}

/// What the history says since a text with `facts` was sent: its session was linked or unlinked, or its agent asked a
/// question of its task, which its owner may have answered since.
fn since(tx: &Transaction, facts: &Facts) -> Result<Option<&'static str>, String> {
    let all: Vec<(String, bool, Option<String>)> = ops::rows(tx, "SELECT t.slug, e.kind = 'session', json_extract(e.data, '$.asked_in') FROM events e JOIN tasks t ON t.id = e.task
        WHERE e.rowid > ?1 AND (e.kind = 'session' OR json_extract(e.data, '$.questions')) ORDER BY e.rowid", [facts.seen], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let its = |task: &String| facts.tasks.contains(task);
    Ok(all.iter().find_map(|(task, linked, asked_in)| match linked {
        true => its(task).then_some(TASK_CHANGED),
        false => (its(task) || asked_in.as_ref() == Some(&facts.conversation)).then_some("its agent asked its owner a question after the text was sent"),
    }))
}

/// Why `text` is to be typed no more, by what the store and tmux's list say now; none while it stands.
pub(super) fn ends(app: &Shared, tx: &Transaction, text: &Kept, now: i64) -> Result<Option<String>, String> {
    if seat::of(tx, &text.project)?.is_none_or(|s| s.state != State::On) {
        return Ok(Some("the Boss is off".into()));
    }
    if app.tmux.pane_state(&text.key) == PaneState::Closed {
        return Ok(Some("the session closed".into()));
    }
    if !has_member(tx, &text.project, &text.key)? || lives::stay(tx, &text.key)? != text.facts.stay {
        return Ok(Some("the session left the project".into()));
    }
    if now - text.at >= DAY {
        return Ok(Some(format!("the session did not take it in 24 hours ({})", text.why)));
    }
    let (tasks, run) = work(tx, &text.key)?;
    if run.map(|r| r.id) != text.facts.run {
        return Ok(Some("the session's run changed".into()));
    }
    if tasks != text.facts.tasks {
        return Ok(Some(TASK_CHANGED.into()));
    }
    let no = may(tx, text).err().map(|no| match no.as_str() {
        answers::OWNERS => "its task asks its owner a question, which is theirs to answer".into(),
        no => format!("{}{}", no[..1].to_lowercase(), no[1..].trim_end_matches('.')),
    });
    Ok(match no {
        None => since(tx, &text.facts)?.map(str::to_string),
        no => no,
    })
}

/// Whether the turn that is the session's last now holds `text` back: one a human began since, one whose beginning
/// terminumd did not hear, a human's answer, typed by Dispatcher, to the question that stood there; or a question its
/// agent asked since, which a text sent before it does not answer, and would take from its owner.
pub(super) fn turned(tx: &Transaction, text: &Kept, at: &Front) -> Result<Option<Missed>, String> {
    let facts = &text.facts;
    if !at.run.is_empty() && takes_only_its_prompt(tx, &at.run)? {
        return Ok(Some(Missed::CalledOff("the session takes no words but its own prompt's".into())));
    }
    if work(tx, &text.key)?.1.is_some_and(|run| run.is_starting()) {
        return Ok(Some(Missed::NotNow("its run is starting".into())));
    }
    if at.conversation.as_ref() != Some(&facts.conversation) {
        return Ok(None);                           // another conversation is the gate's to say
    }
    let asked = Missed::NotNow(if at.beside { BESIDE } else { "its agent asked a question after the text was sent: a text sent now would answer it" }.into());
    let Some(turn) = at.turn.as_ref().filter(|turn| Some(*turn) != facts.turn.as_ref()) else {
        return Ok((at.asks && !facts.asks).then_some(asked));
    };
    let by: Option<String> = tx.query_row("SELECT t.sender FROM conversation_turns t JOIN conversations c ON c.id = t.conversation WHERE c.session = ?1 AND t.turn = ?2",
        (&facts.conversation, turn), |r| r.get(0)).optional().map_err(sql)?;
    let over = |why: &str| Missed::CalledOff(why.into());
    Ok(match by.as_deref() {
        None => Some(over("a prompt terminumd did not hear of went into it after the text was sent")),
        Some(HUMAN) => Some(over(PROMPTED)),
        Some(DISPATCHER) if facts.asks => Some(over("its question was answered meanwhile")),
        Some(_) => at.asks.then_some(asked),
    })
}

/// A main agent's hook that says a human's word went into pane `key`, a prompt or the answer to a question its agent
/// asked in a dialog: a text kept from before it is dropped. `sender`: whose the prompt is. A lookup where none is kept.
pub(crate) fn heard(app: &Shared, key: &str, ev: &Value, sender: &str) {
    let settled = app.dispatcher.later.settled();
    let why = match ev["event"].as_str() {
        Some("UserPromptSubmit") if sender == HUMAN && ev["own"] != true => PROMPTED,
        // a human's prompt it missed as it restarted would stand behind this one, seen by nobody
        Some("UserPromptSubmit") if !settled => "a prompt went into it while terminumd was starting, and one before it may not have been heard",
        Some("PostToolUse") if ev["tool"].as_str().is_some_and(asks_in_dialog) => "a human answered its question meanwhile",
        _ => return,
    };
    // the text that waits as the hook comes, not one sent after it; as terminumd starts, what the store has for the pane
    let id = app.boss.waits.lock().get(key).copied();
    if id.is_none() && settled {
        return;
    }
    let (app, key) = (app.clone(), key.to_string());
    tokio::spawn(async move {
        let dropped = store(&app, move |tx| {
            let text = match id { Some(id) => get(tx, id)?, None => of_pane(tx, &key)? };
            text.map_or(Ok(()), |text| drop_it(tx, &text, why))
        });
        if let Err(error) = dropped.await {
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
    let text = get(tx, id)?;
    remove(tx, id)?;
    journal::end(tx, row, outcome, words, None, ops::now())?;
    match text.as_ref().and_then(|text| Some((text, text.answer.as_ref()?))) {
        Some((text, answer)) if outcome == Outcome::Done => answers::typed(tx, text, answer),
        _ => Ok(()),
    }
}

/// A try is about to type `id`, or to send what it pasted: the row of the journal that will say how it ended is `sent`'s own
/// call's, else a new one. Refused, with why, where the text no longer stands.
pub(crate) fn claim(app: &Shared, tx: &Transaction, id: i64, sent: Option<i64>) -> Result<Result<i64, String>, String> {
    let Some(text) = get(tx, id)? else { return Ok(Err("it was cancelled, or another took its place".into())) };
    if let Some(why) = ends(app, tx, &text, ops::now())? {
        return Ok(Err(why));
    }
    let row = match text.typing.or(sent) {
        Some(row) => row,
        None => journal::open(tx, &text.project, &New { typed: Some(&text.text), lasting: true, ..told(&text, "Kept text typed") }, ops::now())?,
    };
    tx.execute("UPDATE boss_texts SET typing = ?2 WHERE id = ?1", (id, row)).map_err(sql)?;
    if text.typing.is_none() {
        let words = digest(&super::typing::worded(&text.text, led::reaches_production(tx, &text.project)?));
        led::told(tx, &text.project, led::Place { conversation: Some(&text.facts.conversation), pane: Some(&text.key) }, Some((row, &words)), crate::inputs::now_ms())?;
    }
    Ok(Ok(row))
}
