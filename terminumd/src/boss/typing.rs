// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A Boss's text on its way into a session (`terminum-boss.md` AC-322): kept first, then tried, at once by the call that
//! sent it and, while the session cannot take it, at each beat of Dispatcher's walk after the humans' kept answers. A try
//! types it once or leaves it waiting; whatever ends it is a row of the journal.

use std::sync::{Arc, OnceLock};

use super::journal::Outcome;
use super::kept::{self, Kept};
use super::{led, lives, read, reports, seat};
use crate::app::Shared;
use crate::dispatcher::{front, type_into_session, Front, Missed, ANOTHER};
use crate::inputs::{Who, BOSS};
use crate::tasks::api::store;
use crate::tasks::ops;

/// What every text of the Boss begins with, alone on its line: what a session's own text imitates of it gives nothing, as
/// the journal alone says what the Boss typed.
pub(crate) const FIRST_LINE: &str = "From the project's Boss, not the human.";

/// What types: a text of the Boss's, and its request for a report, as the input log names them.
const SENDS: &str = "boss.send";
pub(crate) const ASKS: &str = "boss.ask";

/// The words that go into the pane for a text of the Boss's: terminumd's own lines, the second where a landing `reaches`
/// production (AC-327), then the text.
pub(crate) fn worded(text: &str, reaches: bool) -> String {
    let second = if reaches { format!("{}\n", led::SECOND_LINE) } else { String::new() };
    format!("{FIRST_LINE}\n{second}{text}")
}

/// What a try came to.
#[derive(Debug, PartialEq)]
pub(crate) enum Tried {
    Went,
    /// nothing typed, and it stays kept: why
    Waits(String),
    /// nothing typed, and it is kept no more: why
    Ended(String),
    /// tmux took it, and its Enter is not known to have gone: why
    NoEnter(String),
}

/// One try of the kept text `id`, by the call whose row of the journal is `sent`, or by the walk. `app.boss.sending` is
/// held.
pub(crate) async fn try_one(app: &Shared, id: i64, sent: Option<i64>) -> Result<Tried, String> {
    lives::caught_up(app).await?;
    let a = app.clone();
    let stands = store(app, move |tx| {
        let Some(text) = kept::get(tx, id)? else { return Ok(Err(Tried::Ended("it was cancelled".into()))) };
        // one a try was typing may have gone, and is never typed twice
        let over = if text.typing.is_some() { Some(kept::STOPPED.to_string()) } else { kept::ends(&a, tx, &text, ops::now())? };
        Ok(match over {
            Some(why) => { kept::drop_it(tx, &text, &why)?; Err(Tried::Ended(why)) }
            None => Ok(text),
        })
    }).await?;
    let text = match stands { Ok(text) => text, Err(over) => return Ok(over) };
    let missed = match front(app, &text.key).await {
        Err(missed) => missed,
        Ok(at) => match typed(app, &text, &at, sent).await? {
            Ok(tried) => return Ok(tried),
            Err(missed) => missed,
        },
    };
    match missed {
        Missed::NoAgent => waits(app, &text, missed.to_string(), None).await,
        // another conversation at two tries in a row: a program started in the pane may speak for it a moment
        Missed::NotNow(why) if why == ANOTHER && text.why == ANOTHER => ended(app, text, why).await,
        Missed::NotNow(why) => waits(app, &text, why, None).await,
        Missed::CalledOff(why) => ended(app, text, why).await,
        Missed::NoEnter(why) => Ok(Tried::NoEnter(why)),
    }
}

/// The Boss's name as it types `text` into the session `at` found, and whether a landing there reaches production.
async fn judged(app: &Shared, text: &Kept, at: &Front) -> Result<Result<(String, bool), Missed>, String> {
    let (text, at) = (text.clone(), at.clone());
    store(app, move |tx| {
        if let Some(missed) = kept::turned(tx, &text, &at)? {
            return Ok(Err(missed));
        }
        ops::agent_named(tx, BOSS.into(), "Boss")?;
        Ok(Ok((seat::user(tx, &text.project)?.1, led::reaches_production(tx, &text.project)?)))
    }).await
}

/// What the store learnt since `at` was read and `text`'s words were made: the owner said what a landing there reaches
/// (`reaches`), and they are made anew; the conversation, which goes on in another pane too, asked a question.
fn changed(tx: &rusqlite::Transaction, text: &Kept, at: &Front, reaches: bool) -> Result<Option<Missed>, String> {
    if led::reaches_production(tx, &text.project)? != reaches {
        return Ok(Some(Missed::NotNow("what a landing there reaches changed as it was typed".into())));
    }
    Ok((!at.asks && lives::asks(tx, &text.facts.conversation, at.turn.as_deref())?).then(Missed::question))
}

/// Asks the session `text` names, as `at` found it, for a report (AC-334): `text`'s words are terminumd's own, typed as a
/// Boss's are, once or not at all: nothing is kept, and the session's work is no more the Boss's than before (AC-327).
pub(crate) async fn ask(app: &Shared, text: &Kept, at: &Front, _held: &Still<'_>) -> Result<Result<(), Missed>, String> {
    let (name, reaches) = match judged(app, text, at).await? { Ok(judged) => judged, Err(missed) => return Ok(Err(missed)) };
    let begun = Arc::new(OnceLock::new());
    let stands = || {
        let (a, text, at, begun) = (app.clone(), text.clone(), at.clone(), begun.clone());
        async move {
            let began = begun.get().is_some();
            let stands = store(&a.clone(), move |tx| {
                if let Some(missed) = changed(tx, &text, &at, reaches)? {
                    return Ok(Err(missed));
                }
                match kept::ends(&a, tx, &text, ops::now())? {
                    Some(why) => Ok(Err(Missed::CalledOff(why))),
                    None => reports::stands(tx, &text, began),
                }
            }).await;
            stands.unwrap_or_else(|error| Err(Missed::NotNow(failed(&error)))).map(|()| { let _ = begun.set(()); })
        }
    };
    let went = type_into_session(app, &text.key, at, &text.facts.conversation, &worded(&text.text, reaches), Who::boss(ASKS, &name, &text.facts.tasks), stands).await;
    // words whose Enter is not known to have gone may be sent yet: the request stays open, and closes by its time
    if begun.get().is_some() && !matches!(went, Ok(()) | Err(Missed::NoEnter(_))) {
        let text = text.clone();
        store(app, move |tx| reports::untyped(tx, &text)).await?;
    }
    if went.is_ok() {
        tracing::info!(event = "boss.asked", project = %text.project, session = %text.key);
    }
    Ok(went)
}

/// Types `text` where its session still stands as it was sent to; the end of its row of the journal where tmux took it.
async fn typed(app: &Shared, text: &Kept, at: &Front, sent: Option<i64>) -> Result<Result<Tried, Missed>, String> {
    let (name, reaches) = match judged(app, text, at).await? { Ok(judged) => judged, Err(missed) => return Ok(Err(missed)) };
    let (id, row) = (text.id, Arc::new(OnceLock::new()));
    let stands = || {
        let (a, row, text, at) = (app.clone(), row.clone(), text.clone(), at.clone());
        async move {
            let claimed = store(&a.clone(), move |tx| {
                if let Some(missed) = changed(tx, &text, &at, reaches)? {
                    return Ok(Err(missed));
                }
                Ok(kept::claim(&a, tx, id, sent)?.map_err(Missed::CalledOff))
            }).await;
            claimed.unwrap_or_else(|error| Err(Missed::NotNow(failed(&error)))).map(|typing| { let _ = row.set(typing); })
        }
    };
    let went = type_into_session(app, &text.key, at, &text.facts.conversation, &worded(&text.text, reaches), Who::boss(SENDS, &name, &text.facts.tasks), stands).await;
    let Some(row) = row.get().copied() else { return Ok(went.map(|()| Tried::Went)) };
    // tmux has the words, whatever the store does: a row it could not end is ended by the next beat, as not known to be sent
    let end = async |outcome, words: String| {
        if let Err(error) = store(app, move |tx| kept::went(tx, id, row, outcome, &words)).await {
            tracing::error!(event = "boss.typed", row, %error);
        }
    };
    match went {
        Ok(()) => {
            end(Outcome::Done, "Typed into the session, with Enter.".into()).await;
            tracing::info!(event = "boss.typed", project = %text.project, session = %text.key);
            Ok(Ok(Tried::Went))
        }
        Err(Missed::NoEnter(why)) => {
            end(Outcome::Partly, format!("Not sent: {why}.")).await;
            Ok(Ok(Tried::NoEnter(why)))
        }
        // the call's own row says that it waits: its answer ends it
        Err(Missed::NotNow(why)) => {
            store(app, move |tx| led::untold(tx, row)).await?;
            waits(app, text, why, sent.is_none().then_some(row)).await.map(Ok)
        }
        Err(missed) => Ok(Err(missed)),
    }
}

async fn waits(app: &Shared, text: &Kept, why: String, row: Option<i64>) -> Result<Tried, String> {
    let (id, words) = (text.id, why.clone());
    let stays = store(app, move |tx| kept::waits(tx, id, &words, row)).await?;
    Ok(if stays { Tried::Waits(why) } else { Tried::Ended(format!("{why}, and it was called off meanwhile")) })
}

async fn ended(app: &Shared, text: Kept, why: String) -> Result<Tried, String> {
    let words = why.clone();
    store(app, move |tx| kept::drop_it(tx, &text, &words)).await?;
    Ok(Tried::Ended(why))
}

/// Why nothing is typed where the store fails.
pub(crate) fn failed(error: &str) -> String {
    format!("terminum's store failed: {error}")
}

/// Keeps `text` and tries it at once, as the call whose row of the journal is `sent`: what came of it, and whether it took
/// the place of one kept before. `_held`: `still`'s, from before the call looked at its session.
pub(crate) async fn send(app: &Shared, text: Kept, sent: i64, _held: &Still<'_>) -> Result<(Tried, bool), String> {
    let key = text.key.clone();
    let (id, replaced) = store(app, move |tx| kept::keep(tx, &text)).await?;
    app.boss.waits.lock().insert(key, id);
    // from here on it is kept, and the walk tries it whatever fails
    let tried = try_one(app, id, Some(sent)).await.unwrap_or_else(|error| {
        tracing::error!(event = "boss.kept", id, %error);
        Tried::Waits(failed(&error))
    });
    let _ = read(app).await;
    Ok((tried, replaced))
}

pub(crate) type Still<'a> = tokio::sync::MutexGuard<'a, ()>;

/// No text is being typed while what this answers is held, and none is begun: a press that turns a Boss off waits for the
/// one under way, so nothing is typed after it.
pub(crate) async fn still(app: &Shared) -> Still<'_> {
    app.boss.sending.lock().await
}

/// Each kept text in turn, the oldest first (dispatcher/walk.rs), a call's text between two of them; none while one is
/// being sent.
pub(crate) async fn due(app: &Shared) {
    if app.boss.waits.lock().is_empty() {
        return;
    }
    let texts = match store(app, kept::all).await {
        Ok(texts) => texts,
        Err(error) => return tracing::warn!(event = "boss.kept", %error),
    };
    for (id, key) in &texts {
        let Ok(_held) = app.boss.sending.try_lock() else { break };
        if let Err(error) = try_one(app, *id, None).await {
            tracing::warn!(event = "boss.kept", session = %key, %error);
        }
    }
    let _ = read(app).await;
}
