// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's ask_status (`terminum-boss.md` AC-334): terminumd's fixed words that ask a session of its project where it
//! stands, typed as its text is (bosssend.rs), or not at all: a session at work, one that waits with a question, a cold
//! one and one asked already are left alone, and nothing is kept for later.

use rusqlite::OptionalExtension;
use serde_json::Value;

use super::bossasked::{read, OTHER_ANSWER};
use super::{arg, bosssend, opt, Actor};
use crate::app::Shared;
use crate::boss::answers::OWNERS;
use crate::boss::kept::Kept;
use crate::boss::{lives, reports, typing};
use crate::dispatcher::{human_there, scale, Missed};
use crate::inputs::now_ms;
use crate::tasks::api::store;
use crate::tasks::ops::sql;
use crate::tmux::agentstate::State;
use crate::transcript::ask::{Answer, Ask};
use crate::transcript::turns::Source;

/// A session with no turn for as long is cold, ms: its model's cache of the conversation is gone by an hour.
const COLD: i64 = 50 * 60_000;

pub(super) async fn ask(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let name = arg(args, "session")?.to_string();
    let cold = opt(args, "cold").map(|said| if said == "yes" { Ok(()) } else { Err("cold: yes, or leave it out.") }).transpose()?.is_some();
    let waits = || Err(format!("Not asked: {name} waits with a question; get_session has it."));
    let in_use = || Err(format!("Not asked: {name} is at work, or a human is typing. Read it with get_history."));
    let held = typing::still(app).await;
    let (text, at) = bosssend::found(app, actor, args, Kept { text: reports::WORDS.into(), ..Kept::default() }).await?;
    lives::caught_up(app).await?;
    let (of, one, run) = (name.clone(), text.clone(), at.run.clone());
    let (asked, asks, may, last) = store(app, move |tx| Ok((reports::asked(tx, &one.project, &one.key)?, reports::asks(tx, &one.facts.conversation)?, bosssend::takes(tx, &of, &run, &one), cold_one(tx, &one.facts.conversation, now_ms())?))).await?;
    if asked {
        return Err("Already asked.".into());
    }
    // a prompt would clear it, in its window or on its task
    if at.asks || asks || matches!(app.hooks.ended_as(&text.key), Some((State::Waiting, _))) || may.as_ref().is_err_and(|no| no == OWNERS) {
        return waits();
    }
    may?;
    if at.works || app.hooks.working(&text.key) || human_there(app, &text.key).await {
        return in_use();
    }
    if !cold && let Some(source) = last {
        drop(held);                                  // its transcript may be read on another machine: no Boss waits for that
        let what = size(app, &text.key, source).await.map_or_else(|| "whole conversation".to_string(), |n| format!("{} tokens", grouped(n)));
        return Err(format!("Not asked: {name} is cold, and a question makes it read its {what} again uncached. Its last words and what is new are in get_session. To ask anyway: cold: yes."));
    }
    match typing::ask(app, &text, &at, &held).await? {
        Ok(()) => Ok(format!("{name} is asked for a report. You are woken once it is given, or will not be: end your turn.")),
        Err(missed) if missed.asks() => waits(),
        Err(missed) if missed.in_use() => in_use(),
        Err(Missed::NoEnter(why)) => Err(format!("Not sent: {why}.")),
        Err(missed) => Err(format!("Not asked: {missed}.")),
    }
}

/// The transcript of a conversation that had no turn for 50 minutes, or none that terminumd heard of. Not one known from its
/// beginning on with no turn yet, which has nothing to read again; and of one at a turn, or that the store does not know,
/// the gate says that.
fn cold_one(tx: &rusqlite::Transaction, conversation: &str, now: i64) -> Result<Option<Source>, String> {
    let named = lives::named(tx)?;
    let found = tx.query_row("SELECT c.id, c.agent, c.session, c.path, c.turned_at, EXISTS (SELECT 1 FROM last_turns t WHERE t.conversation = c.id AND t.how IS NULL),
            NOT EXISTS (SELECT 1 FROM conversation_turns t WHERE t.conversation = c.id) AND (SELECT began_at FROM conversation_runs r WHERE r.conversation = c.id ORDER BY r.id LIMIT 1) = 0
        FROM conversations c WHERE c.session = ?1 ORDER BY c.turned_at DESC LIMIT 1", [conversation], |r| {
        let source = Source { number: r.get(0)?, agent: r.get(1)?, session: r.get(2)?, path: r.get(3)?, named, ..Source::default() };
        Ok((source, r.get::<_, Option<i64>>(4)?, r.get::<_, bool>(5)?, r.get::<_, Option<bool>>(6)?))
    }).optional().map_err(sql)?;
    Ok(found.and_then(|(source, turned, runs, new)| {
        let cold = turned.map_or(new != Some(true), |at| now - at >= COLD / scale());
        (cold && !runs).then_some(source)
    }))
}

/// The tokens its model read for the last message; none where nobody can say.
async fn size(app: &Shared, key: &str, source: Source) -> Option<i64> {
    match read(app, key, Ask::Size(source)).await.and_then(|said| if let Answer::Size(size) = said { size.map_err(|e| super::bossasked::why(&e)) } else { Err(OTHER_ANSWER.into()) }) {
        Ok(size) => size,
        Err(error) => {
            tracing::info!(event = "boss.ask_size", %error);
            None
        }
    }
}

/// 310,000.
fn grouped(n: i64) -> String {
    let digits = n.to_string();
    let head = digits.len() % 3;
    let groups = (head..digits.len()).step_by(3).map(|i| &digits[i..i + 3]);
    Some(&digits[..head]).filter(|h| !h.is_empty()).into_iter().chain(groups).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
#[path = "bossask_tests.rs"]
mod tests;
