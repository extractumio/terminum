// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What becomes of a card's call (`terminum-boss.md` AC-333): the owner's Confirm runs it once, Decline or 7 days run
//! nothing and wake the Boss, and it is called off where the owner decided otherwise or turned the Boss off. The first of
//! these alone takes the card.

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::post;
use axum::Router;
use rusqlite::{OptionalExtension, Transaction};
use serde_json::Value;

use super::led::Place;
use super::{cards, wakes};
use crate::app::Shared;
use crate::roles::boss::{self, Call, Judged};
use crate::roles::bossact::{self, Proposed};
use crate::tasks::api::{answer, snapshot, store};
use crate::tasks::marks::read_later;
use crate::tasks::ops::{self, sql};

/// How long a card's call waits for the owner's press, in seconds.
const WAITS: i64 = 7 * 24 * 3600;
const STARTING: &str = "The Boss is starting: press again in a moment.";

pub(super) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/task-projects/{id}/boss/cards/{card}/confirm", post(confirm))
        .route("/api/task-projects/{id}/boss/cards/{card}/decline", post(decline))
}

/// Card `card` holds the call `held`.
pub(super) fn keep(tx: &Transaction, card: i64, held: &Proposed) -> Result<(), String> {
    tx.execute("UPDATE boss_cards SET act = ?2, says = ?3, relies = ?4 WHERE id = ?1", (card, held.act.to_string(), &held.says, held.relies.to_string())).map(drop).map_err(sql)
}

/// An open card's call.
struct Open {
    card: i64,
    project: String,
    about: String,
    recommended: String,
    act: Value,
    relies: Value,
    at: i64,
}

const OPEN: &str = "SELECT id, project, about, recommended, act, relies, at FROM boss_cards WHERE act IS NOT NULL AND answer IS NULL";

fn of_row(r: &rusqlite::Row) -> rusqlite::Result<Open> {
    let json = |i| Ok::<Value, rusqlite::Error>(serde_json::from_str(&r.get::<_, String>(i)?).unwrap_or_default());
    Ok(Open { card: r.get(0)?, project: r.get(1)?, about: r.get(2)?, recommended: r.get(3)?, act: json(4)?, relies: json(5)?, at: r.get(6)? })
}

/// The open call of `project`'s card; one that something took already is refused.
fn open(tx: &Transaction, project: &str, card: i64) -> Result<Open, String> {
    if let Some(open) = tx.query_row(&format!("{OPEN} AND id = ?1 AND project = ?2"), (card, project), of_row).optional().map_err(sql)? {
        return Ok(open);
    }
    let there: Option<bool> = tx.query_row("SELECT act IS NOT NULL FROM boss_cards WHERE id = ?1 AND project = ?2", (card, project), |r| r.get(0)).optional().map_err(sql)?;
    Err(match there { Some(true) => cards::TAKEN, Some(false) => "That card holds no call.", None => cards::GONE }.into())
}

impl Open {
    /// `how` it closed, and in words.
    fn closes(&self, tx: &Transaction, how: &str, words: &str, at: i64) -> Result<(), String> {
        tx.execute("UPDATE boss_cards SET how = ?2, answer = ?3, answered_at = ?4 WHERE id = ?1 AND answer IS NULL", (self.card, how, words, at)).map(drop).map_err(sql)
    }

    /// Its 7 days passed with no press.
    fn passes(&self, tx: &Transaction, at: i64) -> Result<(), String> {
        self.closes(tx, "late", "No press in 7 days: not run.", at)?;
        wakes::not_run(tx, &self.project, self.card, &self.about, wakes::Kind::Late, at)
    }

    fn call(&self, key: &str) -> Result<Call, String> {
        bossact::of(key, &self.project, &self.act, &self.recommended)
    }
}

/// A confirmed call: judged, its row of the journal, and what it relies on.
type Taken = (Call, Judged, i64, Value);

/// The owner's Confirm at `now`: the card is closed, its call's row of the journal opened, and the call given to run;
/// none where it does not run, and the card says why.
fn take(tx: &Transaction, project: &str, card: i64, session: Option<(String, String)>, now: i64) -> Result<Option<Taken>, String> {
    let open = open(tx, project, card)?;
    if now - open.at >= WAITS {
        return open.passes(tx, now).map(|()| None);
    }
    let seat = super::seat::of(tx, project)?.filter(|s| s.state == super::seat::State::On).ok_or(boss::OFF)?;
    let call = open.call(&seat.pane.ok_or(STARTING)?)?;
    let judged = bossact::stands(tx, &call, &open.relies).and_then(|()| boss::judge(tx, &call));
    let row = boss::opened(tx, &call, session, judged.as_ref().err())?;
    open.closes(tx, "confirmed", "Confirmed.", now)?;
    tx.execute("UPDATE boss_cards SET row = ?2, result = ?3 WHERE id = ?1", (card, row, judged.as_ref().err())).map_err(sql)?;
    Ok(judged.ok().map(|judged| (call, judged, row, open.relies)))
}

/// The call of `row` ended, as `said`: its card shows it.
pub(crate) fn ran(tx: &Transaction, row: i64, said: &str) -> Result<(), String> {
    tx.execute("UPDATE boss_cards SET result = ?2 WHERE row = ?1", (row, said)).map(drop).map_err(sql)
}

/// The whole of a Confirm, which no page that goes away cuts off.
async fn confirmed(app: Shared, project: String, card: i64) -> Result<(), String> {
    let p = project.clone();
    let named = snapshot(&app, move |tx| open(tx, &p, card)?.call("")).await?;
    let session = boss::session_named(&app, &named).await;
    let taken = store(&app, move |tx| take(tx, &project, card, session, ops::now())).await?;
    read_later(&app);
    app.boss.soon();                                       // 7 days passed: the Boss hears of it
    if let Some(taken) = taken {
        runs(&app, taken).await;
    }
    Ok(())
}

/// Runs a call that `take` gave, what it relies on judged anew where it writes; its end is the card's and its row's to say.
async fn runs(app: &Shared, (call, judged, row, relies): Taken) {
    let again = call.clone();
    let _ = boss::acted(app, call, judged, Some(row), move |tx| bossact::stands(tx, &again, &relies)).await;
}

async fn confirm(State(app): State<Shared>, Path((project, card)): Path<(String, i64)>) -> Response {
    let done = tokio::spawn(confirmed(app.clone(), project.clone(), card)).await.unwrap_or_else(|_| Err("terminum could not run the call: its row of the journal says how far it came.".into()));
    answer(match done { Ok(()) => cards::listed(&app, project).await, Err(why) => Err(why) })
}

fn declined(tx: &Transaction, project: &str, card: i64, at: i64) -> Result<(), String> {
    let open = open(tx, project, card)?;
    open.closes(tx, "declined", "Declined: not run.", at)?;
    wakes::not_run(tx, project, card, &open.about, wakes::Kind::Declined, at)
}

async fn decline(State(app): State<Shared>, Path((project, card)): Path<(String, i64)>) -> Response {
    let p = project.clone();
    let done = store(&app, move |tx| declined(tx, &p, card, ops::now())).await;
    if done.is_ok() {
        read_later(&app);
        app.boss.soon();
    }
    answer(match done { Ok(()) => cards::listed(&app, project).await, Err(why) => Err(why) })
}

fn late(tx: &Transaction, project: &str, now: i64) -> Result<Vec<Open>, String> {
    ops::rows(tx, &format!("{OPEN} AND project = ?1 AND at <= ?2"), (project, now - WAITS), of_row)
}

/// Whether the 7 days of one of `project`'s cards have passed.
pub(super) fn is_late(tx: &Transaction, project: &str, now: i64) -> Result<bool, String> {
    late(tx, project, now).map(|all| !all.is_empty())
}

/// Closes those, each a wake.
pub(super) fn pass(tx: &Transaction, project: &str, now: i64) -> Result<(), String> {
    late(tx, project, now)?.iter().try_for_each(|open| open.passes(tx, now))
}

/// The owner decided otherwise on the tasks `keys` or in the session at `place` (AC-326): the calls about them are off.
pub(super) fn decided(tx: &Transaction, project: &str, keys: &[String], place: Place, at: i64) -> Result<(), String> {
    ops::rows(tx, &format!("{OPEN} AND project = ?1"), [project], of_row)?.iter().filter(|open| bossact::is_about(&open.relies, keys, place))
        .try_for_each(|open| open.closes(tx, "called off", "Called off: you decided otherwise here.", at))
}

/// The owner turned `project`'s Boss off (AC-318).
pub(super) fn turned_off(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    ops::rows(tx, &format!("{OPEN} AND project = ?1"), [project], of_row)?.iter().try_for_each(|open| open.closes(tx, "called off", "Called off: the Boss was turned off.", at))
}

#[cfg(test)]
#[path = "acts_tests.rs"]
mod tests;
