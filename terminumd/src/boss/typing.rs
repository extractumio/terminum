// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A Boss's text on its way into a session (`terminum-boss.md` AC-322): kept first, then tried, at once by the call that
//! sent it and, while the session cannot take it, at each beat of Dispatcher's walk after the humans' kept answers. A try
//! types it once or leaves it waiting; whatever ends it is a row of the journal.

use std::sync::{Arc, OnceLock};

use super::journal::{self, Outcome};
use super::kept::{self, Kept};
use super::{lives, read, seat};
use crate::app::Shared;
use crate::dispatcher::{front, type_into_session, Front, Missed, ANOTHER};
use crate::inputs::{Who, BOSS};
use crate::tasks::api::store;
use crate::tasks::ops;

/// What every text of the Boss begins with, alone on its line: what a session's own text imitates of it gives nothing, as
/// the journal alone says what the Boss typed.
pub(crate) const FIRST_LINE: &str = "From the project's Boss, not the human.";

/// The words that go into the pane for a text of the Boss's: terminumd's own lines, then the text.
fn worded(text: &str) -> String {
    format!("{FIRST_LINE}\n{text}")
}

/// What a try came to.
#[derive(Debug, PartialEq)]
pub(crate) enum Tried {
    Went,
    /// nothing typed, and it stays kept: why
    Waits(String),
    /// nothing typed, and it is kept no more: why
    Ended(String),
    /// no known coding agent is in front, which a text just sent is refused for
    NoAgent,
    /// tmux took it, and its Enter is not known to have gone: why
    NoEnter(String),
}

/// One try of the kept text `id`, by the call whose row of the journal is `sent`, or by the walk. `app.boss.sending` is
/// held. `at`: what `front` said a moment ago, where the caller asked.
pub(crate) async fn try_one(app: &Shared, id: i64, sent: Option<i64>, at: Option<Front>) -> Result<Tried, String> {
    lives::caught_up(app).await?;
    let a = app.clone();
    let stands = store(app, move |tx| {
        let Some(text) = kept::get(tx, id)? else { return Ok(Err(Tried::Ended("it was cancelled".into()))) };
        if let Some(row) = text.typing {
            // terminumd ended while it typed it: it may have gone, and is never typed twice
            let why = format!("terminumd stopped while typing it{}", crate::dispatcher::MAY_STAND);
            kept::went(tx, id, row, Outcome::Partly, &format!("Not known to be sent: {why}."))?;
            return Ok(Err(Tried::Ended(why)));
        }
        Ok(match kept::ends(&a, tx, &text, ops::now())? {
            Some(why) => { kept::drop_it(tx, &text, &why)?; Err(Tried::Ended(why)) }
            None => Ok(text),
        })
    }).await?;
    let text = match stands { Ok(text) => text, Err(over) => return Ok(over) };
    let at = match at { Some(at) => Ok(at), None => front(app, &text.key).await };
    let missed = match at {
        Err(missed) => missed,
        Ok(at) => match typed(app, &text, &at, sent).await? {
            Ok(tried) => return Ok(tried),
            Err(missed) => missed,
        },
    };
    match missed {
        Missed::NoAgent if sent.is_some() => { store(app, move |tx| kept::remove(tx, id)).await?; Ok(Tried::NoAgent) }
        Missed::NoAgent => waits(app, &text, "no coding agent is in front in it".into()).await,
        // another conversation at two tries in a row: a program started in the pane may speak for it a moment
        Missed::NotNow(why) if why == ANOTHER && text.why == ANOTHER => ended(app, text, why).await,
        Missed::NotNow(why) => waits(app, &text, why).await,
        Missed::CalledOff(why) => ended(app, text, why).await,
        Missed::NoEnter(why) => Ok(Tried::NoEnter(why)),
    }
}

/// Types `text` where its session still stands as it was sent to; the end of its row of the journal where tmux took it.
async fn typed(app: &Shared, text: &Kept, at: &Front, sent: Option<i64>) -> Result<Result<Tried, Missed>, String> {
    let (was, now) = (text.clone(), at.clone());
    match store(app, move |tx| kept::turned(tx, &was, &now)).await? {
        Some(kept::Held::Over(why)) => return ended(app, text.clone(), why.into()).await.map(Ok),
        Some(kept::Held::Now(why)) => return Ok(Err(Missed::NotNow(why.into()))),
        None => {}
    }
    let project = text.project.clone();
    let (_, name) = store(app, move |tx| { ops::agent_named(tx, BOSS.into(), "Boss")?; seat::user(tx, &project) }).await?;
    let (id, row) = (text.id, Arc::new(OnceLock::new()));
    let go = {
        let (a, row) = (app.clone(), row.clone());
        async move {
            let at = store(&a.clone(), move |tx| kept::claim(&a, tx, id, sent)).await?;
            let _ = row.set(at);
            Ok(())
        }
    };
    let went = type_into_session(app, &text.key, at, &text.facts.conversation, &worded(&text.text), Who::boss(&name, &text.facts.tasks), go).await;
    let Some(row) = row.get().copied() else { return Ok(went.map(|()| Tried::Went)) };
    let end = |outcome, words: String| store(app, move |tx| kept::went(tx, id, row, outcome, &words));
    match went {
        Ok(()) => {
            end(Outcome::Done, "Typed into the session, with Enter.".into()).await?;
            tracing::info!(event = "boss.typed", project = %text.project, session = %text.key);
            Ok(Ok(Tried::Went))
        }
        Err(Missed::NoEnter(why)) => {
            end(Outcome::Partly, format!("Not sent: {why}.")).await?;
            Ok(Ok(Tried::NoEnter(why)))
        }
        Err(missed) => {
            if let (Missed::NotNow(why), None) = (&missed, sent) {
                let words = format!("Not typed: {why}. It stays kept.");
                store(app, move |tx| journal::end(tx, row, Outcome::Refused, &words, None, ops::now())).await?;
            }
            Ok(Err(missed))
        }
    }
}

async fn waits(app: &Shared, text: &Kept, why: String) -> Result<Tried, String> {
    let (id, words) = (text.id, why.clone());
    store(app, move |tx| kept::waits(tx, id, &words)).await?;
    Ok(Tried::Waits(why))
}

async fn ended(app: &Shared, text: Kept, why: String) -> Result<Tried, String> {
    let words = why.clone();
    store(app, move |tx| kept::drop_it(tx, &text, &words)).await?;
    Ok(Tried::Ended(why))
}

/// Keeps `text` and tries it at once, as the call whose row of the journal is `sent`: what came of it, and whether it took
/// the place of one kept before.
pub(crate) async fn send(app: &Shared, text: Kept, sent: i64, at: Front) -> Result<(Tried, bool), String> {
    let _held = app.boss.sending.lock().await;
    app.boss.waits.lock().insert(text.key.clone());
    let (id, replaced) = store(app, move |tx| kept::keep(tx, &text)).await?;
    let tried = try_one(app, id, Some(sent), Some(at)).await;
    let _ = read(app).await;
    Ok((tried?, replaced))
}

/// Each kept text in turn, the oldest first (dispatcher/walk.rs); none while one is being sent.
pub(crate) async fn due(app: &Shared) {
    let Ok(_held) = app.boss.sending.try_lock() else { return };
    let texts = match store(app, kept::all).await {
        Ok(texts) => texts,
        Err(error) => return tracing::warn!(event = "boss.kept", %error),
    };
    for (id, key) in &texts {
        if let Err(error) = try_one(app, *id, None, None).await {
            tracing::warn!(event = "boss.kept", session = %key, %error);
        }
    }
    if !texts.is_empty() {
        let _ = read(app).await;
    }
}
