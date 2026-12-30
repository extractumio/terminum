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

pub(super) async fn ask(app: &Shared, actor: &Actor, args: &Value, why: &str) -> Result<String, String> {
    let name = arg(args, "session")?.to_string();
    let mut cold = opt(args, "cold").map(|said| if said == "yes" { Ok(()) } else { Err("cold: yes, or leave it out.") }).transpose()?.is_some();
    let waits = || Err(format!("Not asked: {name} waits with a question; get_session has it."));
    let in_use = || Err(format!("Not asked: {name} is at work, or a human is typing. Read it with get_history."));
    loop {
        let held = typing::still(app).await;
        let (text, at) = bosssend::found(app, actor, args, Kept { text: reports::WORDS.into(), reason: why.to_string(), ..Kept::default() }).await?;
        lives::caught_up(app).await?;
        let (of, one, run) = (name.clone(), text.clone(), at.run.clone());
        let (asked, asks, may, last) = store(app, move |tx| Ok((reports::asked(tx, &one.project, &one.key)?, reports::asks(tx, &one.facts.conversation)?, bosssend::takes(tx, &of, &run, &one), last(tx, &one.facts.conversation)?))).await?;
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
        // of one whose end was not heard the gate says that
        if !cold && !last.runs && last.ended.is_none_or(|at| now_ms() - at >= COLD / scale()) {
            drop(held);                                  // its transcript may be read on another machine: no Boss waits for that
            let size = size(app, &text.key, last.source).await;
            if last.ended.is_some() || size.is_some() {
                let what = size.map_or_else(|| "whole conversation".to_string(), |n| format!("{} tokens", grouped(n)));
                return Err(format!("Not asked: {name} is cold, and a question makes it read its {what} again uncached. Its last words and what is new are in get_session. To ask anyway: cold: yes."));
            }
            cold = true;                                 // it never had a turn, and has nothing to read again: looked at anew, and asked
            continue;
        }
        return match typing::ask(app, &text, &at, &held).await? {
            Ok(()) => Ok(format!("{name} is asked for a report. You are woken once it is given, or will not be: end your turn.")),
            Err(missed) if missed.asks() => waits(),
            Err(missed) if missed.in_use() => in_use(),
            Err(Missed::NoEnter(why)) => Err(format!("Not sent: {why}.")),
            Err(missed) => Err(format!("Not asked: {missed}.")),
        };
    }
}

/// A conversation as the store has it: when its last turn ended, where that is known, or that no end of it was heard; and
/// its transcript.
struct Last {
    ended: Option<i64>,
    runs: bool,
    source: Option<Source>,
}

fn last(tx: &rusqlite::Transaction, conversation: &str) -> Result<Last, String> {
    let named = lives::named(tx)?;
    let found = tx.query_row("SELECT c.id, c.agent, c.session, c.path, t.at, t.conversation IS NOT NULL AND t.how IS NULL FROM conversations c LEFT JOIN last_turns t ON t.conversation = c.id WHERE c.session = ?1 ORDER BY t.at DESC LIMIT 1", [conversation], |r| {
        let source = Source { number: r.get(0)?, agent: r.get(1)?, session: r.get(2)?, path: r.get(3)?, named, ..Source::default() };
        Ok(Last { ended: r.get(4)?, runs: r.get(5)?, source: Some(source) })
    }).optional().map_err(sql)?;
    Ok(found.unwrap_or(Last { ended: None, runs: false, source: None }))
}

/// The tokens its model read for the last message; none where nobody can say.
async fn size(app: &Shared, key: &str, source: Option<Source>) -> Option<i64> {
    match read(app, key, Ask::Size(source?)).await.and_then(|said| if let Answer::Size(size) = said { size.map_err(|e| super::bossasked::why(&e)) } else { Err(OTHER_ANSWER.into()) }) {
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
