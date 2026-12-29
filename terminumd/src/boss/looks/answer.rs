// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The end of a look (`terminum-boss.md` AC-324): once its turn is over, the Boss's answer and the tokens its model calls
//! took, read from the seat's transcript and kept with the look's row of the journal.

use std::time::Duration;

use rusqlite::{OptionalExtension, Transaction};

use crate::app::Shared;
use crate::boss::journal::{self, Outcome, ON_PLAN};
use crate::boss::lives;
use crate::boss::seat::Seat;
use crate::cli::hooktokens;
use crate::dispatcher::usage::Totals;
use crate::tasks::api::{snapshot, store};
use crate::tasks::ops::{self, sql};
use crate::transcript::lines::Budget;
use crate::transcript::turns::{Conversation, Since, Source};

/// The agent may write its last lines after its hooks said the turn ended: they are waited for as many seconds.
const LATE: i64 = 60;
/// The most a reading takes: bytes, and time.
const MOST: (u64, Duration) = (64 << 20, Duration::from_secs(5));

/// A look whose turn is over.
struct Over {
    row: i64,
    turn: String,
    /// when it was asked
    from: i64,
    failed: bool,
    /// when it ended
    at: i64,
    source: Option<Source>,
}

/// What its transcript says of a look's turn.
#[derive(Debug, PartialEq)]
struct Said {
    words: String,
    calls: u32,
    tokens: Totals,
}

/// Gives the look of the seat `s` its end once its turn is over: whether it did.
pub(in crate::boss) async fn read(app: &Shared, s: &Seat) -> Result<bool, String> {
    let Some(row) = s.look else { return Ok(false) };
    lives::caught_up(app).await?;
    let project = s.project.clone();
    let Some(mut over) = snapshot(app, move |tx| over(tx, &project, row)).await? else { return Ok(false) };
    let (from, turn, source) = (over.from, over.turn.clone(), over.source.take());
    let said = match source {
        Some(source) => tokio::task::spawn_blocking(move || said(&source, &turn, from)).await.map_err(|e| e.to_string())?,
        None => None,
    };
    if said.is_none() && ops::now() - over.at < LATE {
        return Ok(false);
    }
    let project = s.project.clone();
    store(app, move |tx| kept(tx, &project, &over, said.as_ref())).await.map(|()| true)
}

/// The look of `row`, once its turn is over: its hooks said so, or a later one began.
fn over(tx: &Transaction, project: &str, row: i64) -> Result<Option<Over>, String> {
    let (conversation, turn, from): (String, String, i64) = tx.query_row("SELECT l.conversation, l.turn, j.at FROM boss_looks l JOIN boss_journal j ON j.id = l.row WHERE l.row = ?1", [row],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(sql)?;
    let last: Option<(String, Option<String>, i64)> = tx.query_row("SELECT t.turn, t.how, t.at / 1000 FROM last_turns t JOIN conversations c ON c.id = t.conversation WHERE c.agent = 'claude' AND c.session = ?1", [&conversation],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(sql)?;
    let Some((now, how, at)) = last.filter(|(now, how, at)| if *now == turn { how.is_some() } else { *at >= from }) else { return Ok(None) };
    let number = lives::chapters(tx, project)?.len();
    let source = lives::chapter(tx, project, number)?.0.and_then(|s| s.talks.into_iter().find(|t| t.session == conversation));
    Ok(Some(Over { row, failed: now == turn && how.as_deref() == Some("failed"), turn, from, at, source }))
}

/// What the transcript `source` says of turn `turn`, begun after `from`; none until it holds the turn's end.
fn said(source: &Source, turn: &str, from: i64) -> Option<Said> {
    let budget = Budget::new(MOST.0, MOST.1);
    let conversation = Conversation::open(source, &budget).ok()?;
    let read = conversation.turns(&Since { from: (from - LATE) * 1000, ..Since::default() }, usize::MAX, Some("")).ok()?;
    let at = read.turns.iter().position(|t| t.own == turn && t.ended)?;
    let (one, next) = (&read.turns[at], read.turns.get(at + 1).map_or(conversation.main.meta.len(), |t| t.byte));
    let tokens = hooktokens::claude_part(&conversation.main.file, one.byte, next)?;
    Some(Said { words: one.words.clone(), calls: one.calls, tokens })
}

/// "on plan" where `said` is that alone, with no tool called; else its words.
fn answer(said: &Said) -> &str {
    let plain = said.words.trim_matches(|c: char| !c.is_alphanumeric());
    if said.calls == 0 && plain.eq_ignore_ascii_case(ON_PLAN) { ON_PLAN } else { &said.words }
}

/// The end of the look's row, and its tokens.
fn kept(tx: &Transaction, project: &str, over: &Over, said: Option<&Said>) -> Result<(), String> {
    if let Some(Said { tokens: t, .. }) = said {
        tx.execute("UPDATE boss_looks SET input = ?2, cache_read = ?3, cache_write = ?4, output = ?5 WHERE row = ?1", (over.row, t.input, t.cache_read, t.cache_write, t.output)).map_err(sql)?;
    }
    let (outcome, words) = match said {
        _ if over.failed => (Outcome::Refused, "Its turn failed."),
        Some(said) => (Outcome::Done, answer(said)),
        None => (Outcome::Done, "Its answer and its tokens could not be read from the agent's transcript."),
    };
    end(tx, project, over.row, outcome, words, over.at)
}

fn end(tx: &Transaction, project: &str, row: i64, outcome: Outcome, words: &str, at: i64) -> Result<(), String> {
    journal::end(tx, row, outcome, words, None, at)?;
    tx.execute("UPDATE boss_seats SET look = NULL WHERE project = ?1", [project]).map(drop).map_err(sql)
}

/// The look of `project` whose answer is not read yet has no other end: its conversation ended, or another look came.
pub(in crate::boss) fn cut(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    let row: Option<i64> = tx.query_row("SELECT look FROM boss_seats WHERE project = ?1", [project], |r| r.get(0)).optional().map_err(sql)?.flatten();
    row.map_or(Ok(()), |row| end(tx, project, row, Outcome::Refused, "Over before terminum read its answer.", at))
}

#[cfg(test)]
#[path = "answer_tests.rs"]
mod tests;
