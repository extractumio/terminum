// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The seat's last exchanges with the owner, for a chapter's brief (`terminum-boss.md` AC-320): its chapters' transcripts,
//! read as the Boss reads its own past (AC-330).

use std::time::Duration;

use serde_json::{json, Value};
use tokio::time::{timeout_at, Instant};

use super::bossasked::{asked, kept, read, stands, when, why, SEAT};
use super::bossread::turns;
use crate::app::Shared;
use crate::boss::lives;
use crate::boss::brief::asks;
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
/// read for them, in words. `again`: the chapter that goes on read them before, so it has a past of its own.
pub(crate) async fn exchanges(app: &Shared, project: &str, again: bool, within: Duration) -> Result<(Vec<Value>, String), String> {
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
                // as a conversation begins, its agent has written none of it yet
                if left < all || again {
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
/// what was read stands where the time ends, and each only while its conversation is still the seat's as it was.
async fn of_chapter(app: &Shared, project: &str, n: usize, found: &mut Vec<Value>) -> Result<(), String> {
    let (p, args) = (project.to_string(), json!({"session": SEAT, "chapter": n.to_string()}));
    let (project, named) = (p.clone(), args.clone());
    lives::caught_up(app).await?;
    let mut asked = store(app, move |tx| asked(tx, &project, &named)).await?;
    let list = asked.session.talks.iter().map(|t| (t.clone(), Since::default())).collect();
    let mut all: Vec<(Source, Turn)> = Vec::new();
    for (reading, turns) in turns(app, &asked, list, None, usize::MAX).await? {
        let turns = turns.map_err(|e| why(&e))?;
        if turns.partial {
            return Err("it is too long to be read at once".into());
        }
        all.extend(turns.turns.into_iter().map(|t| (reading.source.clone(), t)));
    }
    let numbers: Vec<(i64, Vec<String>)> = asked.session.talks.iter().map(|t| (t.number, all.iter().filter(|(s, _)| s.number == t.number).map(|(_, turn)| turn.own.clone()).collect())).collect();
    lives::caught_up(app).await?;
    let senders = store(app, move |tx| lives::senders(tx, &numbers)).await?;
    // terminumd and the owner alone type into the seat: a prompt whose hook was not heard, on a busy machine, is the
    // owner's unless its words are terminumd's; one of terminumd's typed as it ended may be heard as a human's
    all.retain(|(s, t)| senders.get(&s.number).and_then(|of| of.get(&t.own)).map_or(!t.by_itself, |by| by == HUMAN) && !asks(&t.prompt) && !crate::boss::wakes::ours(&t.prompt));
    for (source, turn) in all.iter().rev().take(EXCHANGES - found.len()) {
        let one = exchange(app, &asked.session.key, n, source, turn).await?;
        lives::caught_up(app).await?;
        let (project, named) = (p.clone(), args.clone());
        asked = store(app, move |tx| stands(tx, &project, &named, &asked).map(|()| asked)).await?;
        found.push(one);
    }
    Ok(())
}

/// One exchange: what the owner wrote in that turn, and the Boss's last words in it.
async fn exchange(app: &Shared, key: &str, chapter: usize, source: &Source, turn: &Turn) -> Result<Value, String> {
    let mut rows: Vec<Row> = Vec::new();
    let mut after = None;
    loop {
        let which = Which { turn: turn.byte, kinds: vec![Kind::Prompt, Kind::Answer], agent: Some("main".into()), after: after.take() };
        let Answer::Rows(Ok(Some(page))) = read(app, key, Ask::Rows(source.clone(), which, usize::MAX)).await? else { return Err("a turn of it could not be read".into()) };
        rows.extend(page.rows);
        after = page.next.filter(|_| page.partial || page.more > 0);
        if after.is_none() {
            break;
        }
    }
    let (mut owner, mut size) = (Vec::new(), 0);
    for row in rows.iter().filter(|r| r.kind == Kind::Prompt) {
        let (text, all) = whole(app, key, source, row).await?;
        owner.push(text);
        size += all;
    }
    let you = match rows.iter().rfind(|r| r.kind == Kind::Answer) { Some(row) => whole(app, key, source, row).await?, None => (turn.words.clone(), 0) };
    let id = Place { byte: turn.byte, ..Place::default() }.id(source.number);
    Ok(kept(json!({"when": when(turn.at), "chapter": chapter, "turn": id, "owner": first(&owner.join("\n"), size), "you": first(&you.0, you.1)})))
}

/// A row's text as far as a brief gives one, and how many characters it has in all.
async fn whole(app: &Shared, key: &str, source: &Source, row: &Row) -> Result<(String, usize), String> {
    match read(app, key, Ask::Item(source.clone(), row.place.clone(), 0, MOST)).await? {
        Answer::Item(Ok(Some(item))) => Ok((item.text, item.size)),
        _ => Err("an item of it could not be read".into()),
    }
}

/// The text of one side as a brief gives it, `size` characters in all.
fn first(text: &str, size: usize) -> String {
    if size > MOST { format!("{}… (its first {MOST} characters of {size})", crate::inputs::text::cut(text, MOST)) } else { text.into() }
}

#[cfg(test)]
#[path = "bosspast_tests.rs"]
mod tests;
