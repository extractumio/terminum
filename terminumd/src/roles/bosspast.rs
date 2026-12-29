// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The seat's last exchanges with the owner, for a chapter's brief (`terminum-boss.md` AC-320): its chapters' transcripts,
//! read as the Boss reads its own past (AC-330).

use std::time::Duration;

use serde_json::{json, Value};
use tokio::time::{timeout_at, Instant};

use super::bossasked::{kept, no_history, read, when, Asked, NO_TRANSCRIPT};
use super::bossread::turns;
use crate::app::Shared;
use crate::boss::lives::{self, Session};
use crate::boss::brief::ASKS;
use crate::tasks::api::store;
use crate::tasks::store::HUMAN;
use crate::transcript::ask::{Answer, Ask};
use crate::transcript::rows::{Place, Row, Which};
use crate::transcript::turns::{Since, Source, Turn};
use crate::transcript::Kind;

/// How many exchanges a brief gives, and the most characters of each side of one.
const EXCHANGES: usize = 10;
const MOST: usize = 2000;
/// How long the way back through the chapters may take in all: the call waits for it, and its client gives a call 30 s.
pub(crate) const LONGEST: Duration = Duration::from_secs(8);

/// The last exchanges, the oldest first, as far as they are read `within` this time; and what of the seat's past was not
/// read for them, in words.
pub(crate) async fn exchanges(app: &Shared, project: &str, within: Duration) -> Result<(Vec<Value>, String), String> {
    let p = project.to_string();
    let all = store(app, move |tx| Ok(lives::chapters(tx, &p)?.len())).await?;
    let (mut found, mut unread, until) = (Vec::new(), Vec::new(), Instant::now() + within);
    let mut left = all;
    while left > 0 && found.len() < EXCHANGES {
        match timeout_at(until, of_chapter(app, project, left, &mut found)).await {
            Err(_) => break,
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::info!(event = "boss.past", project, chapter = left, error);
                // its own conversation the Boss has before it, and as it begins its agent has written none of it yet
                if left < all {
                    unread.push(left.to_string());
                }
            }
        }
        left -= 1;
    }
    let mut not = if unread.is_empty() { String::new() } else { format!("; chapters {} could not be read, or not to the end: get_history says why", unread.join(", ")) };
    if left > 0 && found.len() < EXCHANGES {
        not.push_str(&format!("; chapters 1 to {left} were not read to the end, for want of time"));
    }
    found.reverse();
    Ok((found, not))
}

/// The last exchanges of chapter `n` added to `found`, the newest first, as far as they fill it: one by one, so that
/// what was read stands where the time ends.
async fn of_chapter(app: &Shared, project: &str, n: usize, found: &mut Vec<Value>) -> Result<(), String> {
    let (p, name) = (project.to_string(), format!("chapter {n}"));
    let session = store(app, move |tx| lives::chapter(tx, &p, n)).await?.0.ok_or_else(|| no_history(&name, NO_TRANSCRIPT))?;
    let asked = Asked { name, session: Session { open: false, ..session }, seat: true };
    let list = asked.session.talks.iter().map(|t| (t.clone(), Since::default())).collect();
    let mut all: Vec<(Source, Turn)> = Vec::new();
    for (reading, turns) in turns(app, &asked, list, None, usize::MAX).await? {
        let turns = turns.map_err(|e| super::bossasked::why(&e))?;
        if turns.partial {
            return Err("it is too long to be read at once".into());
        }
        all.extend(turns.turns.into_iter().map(|t| (reading.source.clone(), t)));
    }
    let numbers: Vec<(i64, Vec<String>)> = asked.session.talks.iter().map(|t| (t.number, all.iter().filter(|(s, _)| s.number == t.number).map(|(_, turn)| turn.own.clone()).collect())).collect();
    let senders = store(app, move |tx| lives::senders(tx, &numbers)).await?;
    // a prompt of terminumd's typed just before it ended may be heard as a human's
    all.retain(|(s, t)| senders.get(&s.number).and_then(|of| of.get(&t.own)).is_some_and(|by| by == HUMAN) && !t.prompt.starts_with(ASKS));
    for (source, turn) in all.iter().rev().take(EXCHANGES - found.len()) {
        found.push(exchange(app, &asked.session.key, n, source, turn).await?);
    }
    Ok(())
}

/// One exchange: what the owner wrote in that turn, and the Boss's last words in it.
async fn exchange(app: &Shared, key: &str, chapter: usize, source: &Source, turn: &Turn) -> Result<Value, String> {
    let which = Which { turn: turn.byte, kinds: vec![Kind::Prompt, Kind::Answer], agent: Some("main".into()), after: None };
    let rows = match read(app, key, Ask::Rows(source.clone(), which, usize::MAX)).await? { Answer::Rows(Ok(Some(rows))) => rows.rows, _ => Vec::new() };
    let mut owner = Vec::new();
    for row in rows.iter().filter(|r| r.kind == Kind::Prompt) {
        owner.push(whole(app, key, source, row).await?);
    }
    let you = match rows.iter().rfind(|r| r.kind == Kind::Answer) { Some(row) => whole(app, key, source, row).await?, None => turn.words.clone() };
    let owner = if owner.is_empty() { turn.prompt.clone() } else { owner.join("\n") };
    let id = Place { byte: turn.byte, ..Place::default() }.id(source.number);
    Ok(kept(json!({"when": when(turn.at), "chapter": chapter, "turn": id, "owner": owner, "you": you})))
}

/// A row's text as far as a brief gives one, and how much it leaves out.
async fn whole(app: &Shared, key: &str, source: &Source, row: &Row) -> Result<String, String> {
    let Answer::Item(Ok(Some(item))) = read(app, key, Ask::Item(source.clone(), row.place.clone(), 0, MOST)).await? else { return Ok(row.text.clone()) };
    Ok(if item.size > MOST { format!("{}… (its first {MOST} characters of {})", item.text, item.size) } else { item.text })
}

#[cfg(test)]
#[path = "bosspast_tests.rs"]
mod tests;
