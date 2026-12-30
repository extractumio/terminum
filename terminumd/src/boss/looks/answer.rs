// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The end of a look (`terminum-boss.md` AC-324): once its turn is over, the Boss's answer and the tokens its model calls
//! took, read from the seat's transcript and kept with the look's row of the journal.

use std::time::Duration;

use rusqlite::{OptionalExtension, Transaction};

use crate::app::Shared;
use crate::boss::journal::{self, Outcome, ON_PLAN};
use crate::boss::lives;
use crate::boss::seat::Seat;
use crate::cli::commands::plural;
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

/// The look of a seat whose answer is not read yet, a column in a read of the seats: its row of the journal.
pub(in crate::boss) const OPEN: &str = "(SELECT CASE WHEN j.ended_at IS NULL THEN j.id END FROM boss_journal j WHERE j.project = boss_seats.project AND j.kind = 'look' ORDER BY j.id DESC LIMIT 1)";

/// A look whose answer is not read yet.
struct Asked {
    row: i64,
    turn: String,
    /// when it was asked
    from: i64,
    /// how its turn ended, and when, once a hook said so: nothing says that Esc stopped it
    over: Option<(String, i64)>,
    source: Option<Source>,
}

/// What its transcript says of a look's turn.
#[derive(Debug, PartialEq)]
struct Said {
    words: String,
    calls: u32,
    /// none: no model call of it answered
    tokens: Option<Totals>,
    /// it was stopped
    cut: bool,
    /// its last line's time
    at: i64,
}

/// Gives the look of the seat `s` its end once its turn is over: whether it did.
pub(in crate::boss) async fn read(app: &Shared, s: &Seat) -> Result<bool, String> {
    let Some(row) = s.look else { return Ok(false) };
    lives::caught_up(app).await?;
    let asked = snapshot(app, move |tx| asked(tx, row)).await?;
    if asked.over.is_none() && s.pane.as_ref().is_none_or(|key| crate::idle_exit::busy(app, key)) {
        return Ok(false);
    }
    let (asked, said) = tokio::task::spawn_blocking(move || {
        let said = asked.source.as_ref().and_then(|source| said(source, &asked.turn, asked.from));
        (asked, said)
    }).await.map_err(|e| e.to_string())?;
    if said.is_none() && asked.over.as_ref().is_none_or(|(_, at)| ops::now() - at < LATE) {
        return Ok(false);
    }
    store(app, move |tx| kept(tx, &asked, said.as_ref())).await.map(|()| true)
}

/// Conversation `number` is at `turn` since `at` (unix ms), which ended as `how` says: a look asked in that turn ended so, and
/// one asked in a turn before it was cut short, if nothing said its end.
pub(in crate::boss) fn turned(tx: &Transaction, number: i64, turn: &str, how: Option<&str>, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_looks SET how = iif(turn = ?2, ?3, 'cut'), over_at = ?4 WHERE over_at IS NULL AND conversation = (SELECT session FROM conversations WHERE id = ?1) AND (turn <> ?2 OR ?3 IS NOT NULL)",
        (number, turn, how, at / 1000)).map(drop).map_err(sql)
}

fn asked(tx: &Transaction, row: i64) -> Result<Asked, String> {
    let (conversation, asked): (String, Asked) = tx.query_row("SELECT l.conversation, l.turn, l.how, l.over_at, j.at FROM boss_looks l JOIN boss_journal j ON j.id = l.row WHERE l.row = ?1", [row], |r| {
        let over = r.get::<_, Option<String>>(2)?.zip(r.get::<_, Option<i64>>(3)?);
        Ok((r.get(0)?, Asked { row, turn: r.get(1)?, over, from: r.get(4)?, source: None }))
    }).map_err(sql)?;
    Ok(Asked { source: lives::talk(tx, &conversation)?, ..asked })
}

/// What the transcript `source` says of turn `turn`, begun after `from`; none until it holds the turn's end.
fn said(source: &Source, turn: &str, from: i64) -> Option<Said> {
    let budget = Budget::new(MOST.0, MOST.1);
    let conversation = Conversation::open(source, &budget).ok()?;
    let read = conversation.turns(&Since { from: (from - LATE) * 1000, ..Since::default() }, usize::MAX, Some("")).ok()?;
    let at = read.turns.iter().position(|t| t.own == turn && t.ended)?;
    let (one, next) = (&read.turns[at], read.turns.get(at + 1).map_or(conversation.main.meta.len(), |t| t.byte));
    let tokens = hooktokens::claude_part(&conversation.main.file, one.byte, next);
    (tokens.is_some() || one.cut).then(|| Said { words: one.words.clone(), calls: one.calls, tokens, cut: one.cut, at: one.last_at / 1000 })
}

/// "on plan" where `said` is that alone, with no tool called; else its words, and after "on plan" how many it called.
fn answer(said: &Said) -> String {
    let plain = said.words.trim_matches(|c: char| !c.is_alphanumeric()).eq_ignore_ascii_case(ON_PLAN);
    match said.calls {
        0 if plain => ON_PLAN.into(),
        calls if plain => format!("{ON_PLAN}, after {}", plural(calls.into(), "tool call")),
        _ => said.words.clone(),
    }
}

/// The end of the look's row, and its tokens.
fn kept(tx: &Transaction, asked: &Asked, said: Option<&Said>) -> Result<(), String> {
    if let Some(t) = said.and_then(|s| s.tokens.as_ref()) {
        tx.execute("UPDATE boss_looks SET input = ?2, cache_read = ?3, cache_write = ?4, output = ?5 WHERE row = ?1", (asked.row, t.input, t.cache_read, t.cache_write, t.output)).map_err(sql)?;
    }
    let how = asked.over.as_ref().map(|(how, _)| how.as_str());
    let (outcome, words) = match said {
        _ if how == Some("failed") => (Outcome::Refused, "Its turn failed.".into()),
        // a turn another came into reads as one that ended
        Some(said) if !said.cut && how != Some("cut") => (Outcome::Done, answer(said)),
        None if how != Some("cut") => (Outcome::Done, "Its answer and its tokens could not be read from the agent's transcript.".into()),
        _ => (Outcome::Refused, "Its turn was stopped before its answer.".into()),
    };
    let at = asked.over.as_ref().map(|(_, at)| *at).or(said.map(|s| s.at)).unwrap_or(asked.from);
    journal::end(tx, asked.row, outcome, &words, None, at.max(asked.from)).map(drop)
}

/// The look of `project` whose answer is not read yet has no other end: its conversation ended, or another look came.
pub(in crate::boss) fn cut(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    let row: Option<i64> = tx.query_row(&format!("SELECT {OPEN} FROM boss_seats WHERE project = ?1"), [project], |r| r.get(0)).optional().map_err(sql)?.flatten();
    row.map_or(Ok(()), |row| journal::end(tx, row, Outcome::Refused, "Over before terminum read its answer.", None, at).map(drop))
}

#[cfg(test)]
#[path = "answer_tests.rs"]
mod tests;
