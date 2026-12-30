// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's questions to its owner (`terminum-boss.md` AC-326): a card on its panel, For you, with what it is about, why
//! a person decides, what the Boss recommends and the other options; a line of the banner in every browser until it is
//! closed there, and counted until it is answered. The owner's answer closes it and wakes the Boss. One may hold a call for
//! the owner's Confirm instead (AC-333, acts.rs).

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::{OptionalExtension, Transaction};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{acts, journal, notes, wakes};
use crate::app::Shared;
use crate::roles::boss::{self, Call};
use crate::roles::bossact;
use crate::plans::rules::clean;
use crate::tasks::api::{answer, snapshot, store};
use crate::tasks::cron::stamp;
use crate::tasks::marks::{self, read_later};
use crate::tasks::ops::{self, sql};

/// The most characters a field holds, and an option; how many options a card has.
const FIELD_MOST: usize = 1500;
const OPTION_MOST: usize = 500;
const OPTIONS_MOST: usize = 8;
const ANSWER_MOST: usize = 4000;
/// The answered cards the panel shows, the newest first.
const SHOWN: i64 = 50;
pub(super) const TAKEN: &str = "It was answered already: look at it again.";
pub(super) const GONE: &str = "That question is gone.";

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/task-projects/{id}/boss/cards", get(shown))
        .route("/api/task-projects/{id}/boss/cards/{card}", post(answered))
        .route("/api/task-projects/{id}/boss/cards/{card}/seen", post(seen))
        .merge(acts::routes())
}

/// A field's words as a card keeps them, a secret in them left out.
fn words(name: &str, given: &Value, most: usize) -> Result<String, String> {
    let text = crate::sent::redact(&clean(given.as_str().unwrap_or_default()));
    match text.chars().count() {
        0 => Err(format!("{name} is required.")),
        n if n > most => Err(format!("{name} is {n} characters: at most {most}.")),
        _ => Ok(text),
    }
}

/// ask_owner: the card, with the call it proposes (its session's title) where it holds one, and the end of its `row` of the
/// journal, in one transaction.
fn asked(tx: &Transaction, project: &str, args: &Value, act: Option<&(Call, Option<String>)>, row: i64, now: i64) -> Result<String, String> {
    let field = |name: &str| words(name, &args[name], FIELD_MOST);
    let (about, why, recommended) = (field("about")?, field("why_you")?, field("recommended")?);
    let given = args["options"].as_array().map(Vec::as_slice).unwrap_or_default();
    if given.len() > OPTIONS_MOST {
        return Err(format!("options: at most {OPTIONS_MOST}."));
    }
    let options = given.iter().map(|o| words("each option", o, OPTION_MOST)).collect::<Result<Vec<_>, _>>()?;
    let default_at = args["default_at"].as_str().map(str::trim).filter(|at| !at.is_empty()).map(|at| notes::due_at("default_at", at, now)).transpose()?;
    if act.is_some() && default_at.is_some() {
        return Err("default_at goes with no act: its call runs at the owner's Confirm alone.".into());
    }
    let held = act.map(|(call, session)| bossact::proposed(tx, call, session.as_deref())).transpose()?;
    tx.execute("INSERT INTO boss_cards (project, about, why_you, recommended, options, default_at, at, act, says, relies) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        (project, about, why, recommended, json!(options).to_string(), default_at, now, held.as_ref().map(|h| h.act.to_string()), held.as_ref().map(|h| &h.says), held.as_ref().map(|h| h.relies.to_string()))).map_err(sql)?;
    let id = tx.last_insert_rowid();
    let said = match &held {
        Some(held) => {
            format!("Proposed as card {id}: {} It runs once, as it stands, if the owner presses Confirm within 7 days and nothing it relies on changed; Decline, or no press by then, wakes you.", held.says)
        }
        None => {
            let then = default_at.map_or_else(|| "It waits for their answer, however long.".into(), |at| format!("With no answer by {} go on with what you recommended.", stamp(at)));
            format!("Asked as card {id}: the owner is told now, and their answer wakes you. {then}")
        }
    };
    journal::done(tx, row, &format!("Asked as card {id}."), None, now)?;
    Ok(said)
}

/// `by`: the Boss's call of ask_owner.
pub(crate) async fn ask(app: &Shared, by: &Call, args: &Value, row: Option<i64>) -> Result<String, String> {
    let (project, args) = (by.project.clone(), args.clone());
    let row = row.ok_or("Not asked: its row of the journal was not opened.")?;
    let act = if args["act"].is_null() { None } else {
        let call = bossact::of(&by.key, &project, &args["act"], args["recommended"].as_str().unwrap_or_default())?;
        let session = boss::session_named(app, &call).await.map(|(_, title)| title);
        Some((call, session))
    };
    let said = store(app, move |tx| asked(tx, &project, &args, act.as_ref(), row, ops::now())).await?;
    read_later(app);
    Ok(said)
}

/// `project`'s cards for its Boss's brief, the oldest first: those it waits for, and those answered in the last day, so an
/// answer that came as a conversation of its ended, or terminumd did, is read all the same. A card's call is told in words, with
/// what became of it.
pub(crate) fn of_brief(tx: &Transaction, project: &str, now: i64) -> Result<Vec<Value>, String> {
    ops::rows(tx, "SELECT id, about, recommended, default_at, at, answer, answered_at, says, result FROM boss_cards WHERE project = ?1 AND (answer IS NULL OR answered_at > ?2) ORDER BY id", (project, now - 24 * 3600), |r| {
        let mut card = json!({"card": r.get::<_, i64>(0)?, "about": r.get::<_, String>(1)?, "recommended": r.get::<_, String>(2)?, "asked": stamp(r.get(4)?)});
        if let Some(at) = r.get::<_, Option<i64>>(3)? { card["default_at"] = json!(stamp(at)); }
        if let (Some(answer), Some(at)) = (r.get::<_, Option<String>>(5)?, r.get::<_, Option<i64>>(6)?) {
            card["answer"] = json!(answer);
            card["answered"] = json!(stamp(at));
        }
        if let Some(says) = r.get::<_, Option<String>>(7)? { card["call"] = json!(says); }
        if let Some(result) = r.get::<_, Option<String>>(8)? { card["result"] = json!(result); }
        Ok(card)
    })
}

/// The open cards past their `default_at` at `now`, the longest first: each its ID, what it is about, that time.
pub(super) fn past(tx: &Transaction, project: &str, now: i64) -> Result<Vec<(i64, String, i64)>, String> {
    ops::rows(tx, "SELECT id, about, default_at FROM boss_cards WHERE project = ?1 AND answer IS NULL AND default_at <= ?2 ORDER BY default_at, id", (project, now), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
}

/// Every open card, for the banner: its ID, its project, the project's name, and whether its line was closed.
pub(crate) fn waiting(tx: &Transaction) -> Result<Vec<(i64, String, String, bool)>, String> {
    ops::rows(tx, "SELECT c.id, c.project, p.name, c.seen FROM boss_cards c JOIN projects p ON p.id = c.project WHERE c.answer IS NULL ORDER BY c.id DESC", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
}

/// The panel's: the open ones, the newest first, then the answered. A call's card has its `act` (what it says, the exact
/// call) and, once confirmed, its `outcome` as its row of the journal has it, `unknown` where that has no end and is up to
/// `found`, the last from before this terminumd; and its `result`.
pub(super) fn list(tx: &Transaction, project: &str, found: i64) -> Result<Vec<Value>, String> {
    ops::rows(tx, "SELECT c.id, about, why_you, recommended, options, default_at, c.at, answer, answered_at, act, says, how, c.result, j.id, j.outcome, j.result
        FROM boss_cards c LEFT JOIN boss_journal j ON j.id = c.row WHERE c.project = ?1
        AND (answer IS NULL OR c.id IN (SELECT id FROM boss_cards WHERE project = ?1 AND answer IS NOT NULL ORDER BY answered_at DESC, id DESC LIMIT ?2))
        ORDER BY answer IS NOT NULL, coalesce(answered_at, c.at) DESC, c.id DESC", (project, SHOWN), |r| {
        let text = |i: usize| r.get::<_, Option<String>>(i);
        let outcome = match r.get::<_, Option<i64>>(13)? { Some(row) => Some(journal::outcome(text(14)?, row, found)), None => None };
        let act = text(9)?.map(|call| Ok::<_, rusqlite::Error>(json!({"call": serde_json::from_str::<Value>(&call).unwrap_or_default(), "says": text(10)?, "how": text(11)?, "outcome": outcome, "result": text(12)?.or(text(15)?)}))).transpose()?;
        Ok(json!({"act": act, "id": r.get::<_, i64>(0)?, "about": r.get::<_, String>(1)?, "why_you": r.get::<_, String>(2)?, "recommended": r.get::<_, String>(3)?,
            "options": serde_json::from_str::<Value>(&r.get::<_, String>(4)?).unwrap_or_default(), "default_at": r.get::<_, Option<i64>>(5)?, "at": r.get::<_, i64>(6)?,
            "answer": r.get::<_, Option<String>>(7)?, "answered_at": r.get::<_, Option<i64>>(8)?}))
    })
}

/// The owner's answer: the first one closes the card and wakes the Boss, on or not.
fn answer_it(tx: &Transaction, project: &str, card: i64, said: &str, at: i64) -> Result<(), String> {
    let said = clean(said);
    // as the agent's program measures what a prompt brings it, which the answer must fit whole
    if said.is_empty() || said.encode_utf16().count() > ANSWER_MOST {
        return Err(format!("An answer: 1 to {ANSWER_MOST} characters."));
    }
    let row: Option<(String, bool, bool)> = tx.query_row("SELECT about, answer IS NOT NULL, act IS NOT NULL FROM boss_cards WHERE id = ?1 AND project = ?2", (card, project), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(sql)?;
    let (about, before, act) = row.ok_or(GONE)?;
    if before {
        return Err(TAKEN.into());
    }
    if act {
        return Err("This card holds a call: Confirm or Decline it.".into());
    }
    tx.execute("UPDATE boss_cards SET answer = ?2, answered_at = ?3 WHERE id = ?1", (card, &said, at)).map_err(sql)?;
    wakes::answered(tx, project, card, &about, &said, at)
}

/// `project`'s cards as the panel reads them, and the tasks that wait for its owner with them (AC-328).
pub(super) async fn listed(app: &Shared, project: String) -> Result<Value, String> {
    let found = app.tasks.journal_found();
    snapshot(app, move |tx| Ok(json!({"cards": list(tx, &project, found)?, "tasks": marks::waiting_in(tx, &project)?}))).await
}

/// The answer to a press on a card: the cards as they stand after it, or why it did not count.
pub(super) async fn pressed(app: &Shared, project: String, done: Result<(), String>) -> Response {
    answer(match done { Ok(()) => listed(app, project).await, Err(why) => Err(why) })
}

async fn shown(State(app): State<Shared>, Path(project): Path<String>) -> Response {
    answer(listed(&app, project).await)
}

#[derive(Deserialize)]
struct Said {
    answer: String,
}

async fn answered(State(app): State<Shared>, Path((project, card)): Path<(String, i64)>, Json(said): Json<Said>) -> Response {
    let p = project.clone();
    let done = store(&app, move |tx| answer_it(tx, &p, card, &said.answer, ops::now())).await;
    if done.is_ok() {
        read_later(&app);
        app.boss.soon();                           // the Boss hears of it now
    }
    pressed(&app, project, done).await
}

/// The owner closed its line in the banner: in every browser, while the card stays open and counted.
async fn seen(State(app): State<Shared>, Path((project, card)): Path<(String, i64)>) -> Response {
    let done = store(&app, move |tx| tx.execute("UPDATE boss_cards SET seen = 1 WHERE id = ?1 AND project = ?2", (card, project)).map_err(sql)).await;
    if done.is_ok() {
        read_later(&app);
    }
    answer(done.map(|_| json!({"ok": true})))
}
