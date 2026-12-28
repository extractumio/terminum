// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! One try of typing AC-285's fixed words into a live session the human opened (`terminum-dispatcher.md` AC-285,
//! CLAUDE.md §2): at the press, or later for an answer kept (`answer_later.rs`). The same gate either way; what a
//! try that typed nothing wrote is taken back.

use std::time::Instant;

use super::{choose, keep, kept, Answered, Choice};
use crate::app::Shared;
use crate::dispatcher::gate::{self, Miss, NotHeld, Undelivered};
use crate::dispatcher::{runs, store};
use crate::tasks::ops;
use crate::tasks::store::{DISPATCHER, HUMAN};
use crate::tasks::{choices, comments};

pub(super) const NOT_READ: &str = "Its session's server is not read now: answer in its window, or once that server answers.";
/// Its session is a run of Dispatcher's other than a + Session's: another task's, or a Supervisor round's.
pub(super) const OTHER_RUN: &str = "Its session is Dispatcher's run of other work: answer in its window, or once that run ends.";
/// Its pane holds another conversation than the one that asked, or none its hooks said: a pane number tmux gave
/// again after a restart may hold another agent (CLAUDE.md §2).
pub(super) const NOT_THE_ASKER: &str = "Its session no longer holds the conversation that asked: answer in its window, or unlink the session and answer again.";
/// Neither terminumd's record of its hooks nor the pane's own mark says which conversation the pane holds: its agent
/// took no prompt since the mark is kept.
pub(super) const NOT_HEARD: &str = "Its session's agent has not been heard from since terminumd restarted or its host's link dropped: answer in its window, or here after its next turn there.";
/// With no record of its hooks, the pane's mark says its turn is at work: so it is, or its end was not marked.
pub(super) const NO_END: &str = "Its session's agent is at work, or its last turn's end was not heard (an interrupt, work in the background): answer in its window, or here after its next turn there.";
/// Why a kept answer has not gone, in a card's words: the pane holds another conversation.
pub(super) const ANOTHER: &str = "its session holds another conversation than the one that asked";
pub(super) const UNREAD: &str = "its session's server is not read now";

/// A task linked to a session the human opened, the conversation that asked it there, and the mark of its + Session's
/// run, if one.
pub(super) struct Theirs {
    pub task: ops::Task,
    pub key: String,
    pub asker: Option<String>,
    pub mark: Option<String>,
}

/// The session the human opened that `t` is linked to, for an answer to `question`; none: no session is linked, or
/// the linked one is its own run's (the answer goes as RUN).
pub(super) fn theirs(tx: &rusqlite::Transaction, t: ops::Task, question: &str) -> Result<Option<Theirs>, String> {
    let last = runs::last_of(tx, &t.key)?;
    // a session linked to it that no run of its holds is one the human opened
    let Some(key) = t.session.clone().filter(|s| last.is_none_or(|r| r.pane_key.as_ref() != Some(s))) else { return Ok(None) };
    // a + Session's pane is the human's, marked by its run with no task (AC-142, AC-204)
    let mark = match runs::in_pane(tx, &key)? {
        Some(r) if r.ad_hoc() && runs::started(tx, &r.id)?.0 == runs::How::Session => Some(r.id),
        Some(_) => return Err(OTHER_RUN.to_string()),
        None => None,
    };
    Ok(Some(Theirs { asker: choices::asked_in(tx, question)?, task: t, key, mark }))
}

/// What a try came to.
pub(super) enum Tried {
    Went,
    /// Nothing was typed, and nothing is kept of the try: what a press says of it, the reason in a card's words, and
    /// whether it is one that does not pass by itself.
    Missed { said: String, why: String, lasting: bool },
    /// tmux took the paste and the Enter is not known to have gone: the answer stays, as the words may still be
    /// sent and the agent then reads what it was told of.
    Pasted(String),
}

fn missed(said: &str, why: &str, lasting: bool) -> Tried {
    Tried::Missed { said: said.to_string(), why: why.to_string(), lasting }
}

fn not_held(why: NotHeld) -> Tried {
    match why {
        NotHeld::Other => missed(NOT_THE_ASKER, ANOTHER, true),
        NotHeld::NotHeard => missed(NOT_HEARD, "its agent has not been heard from since terminum restarted or its host's link dropped: it goes in after its agent's next turn in its window", false),
        NotHeld::NoEnd => missed(NO_END, "its agent is at work, or its last turn's end was not heard", false),
        NotHeld::NotRead => missed(NOT_READ, UNREAD, false),
    }
}

/// What a press says of a miss.
fn said(miss: &Miss) -> String {
    match miss {
        Miss::NotEmpty(_) => "The session is not at an empty input box: answer there first".to_string(),
        Miss::Other(why) => format!("Not delivered: {why}"),
    }
}

/// Tries to type the fixed words of answer `a` into `theirs`' pane, only while it holds the conversation that asked,
/// on terminumd's record of its hooks or the pane's own mark (`gate::holds`). The answer's comment `text` (Answer's
/// text, or the other presses' words, as RUN keeps them) and its option are kept first, as the agent reads them by
/// get_task once the words go in; a try tmux took no paste of keeps nothing. `later`: a kept answer's try, which
/// claims its row before tmux is touched and ends it once tmux took the paste, so it is typed once whatever follows.
pub(super) async fn try_typing(app: &Shared, theirs: &Theirs, a: &Answered, text: &str, attached: &[String], later: bool) -> Result<Tried, String> {
    let since = Instant::now();
    let Theirs { task, key, asker, mark } = theirs;
    let (server, pane) = app.tmux.resolve(key).ok_or("Its session is gone.")?;
    let turn = match gate::holds(app, &server, &pane, asker.as_deref()).await {
        Ok(turn) => turn,
        Err(why) => return Ok(not_held(why)),
    };
    // the task's own ID, never the route's spelling of it
    let (id, session, pressed, words, files) = (task.id.clone(), key.clone(), a.clone(), text.to_string(), attached.to_vec());
    let (comment, chosen) = store(app, move |tx| {
        let t = ops::get(tx, &id)?;
        choices::still_waits(tx, &t, &pressed.question)?;
        ops::check_free(tx, &session, &t.key)?;
        if later {
            kept::claim(tx, &t.key)?;
        }
        // the choice first, so a press again after a miss finds its comment the latest and keeps no second one
        let chosen = choose(tx, &t, &pressed)?;
        // only Answer's files go: the other presses leave the field and its files unsent
        let files = if pressed.choice == Choice::Answer { &files[..] } else { &[] };
        let (comment, new) = comments::keep_human_comment(tx, &id, &words, files, ops::now())?;
        Ok((new.then_some(comment), chosen))
    }).await?;
    let typed = if later { Choice::later(&task.id) } else { a.choice.typed(&task.id) };
    let by = gate::Admitted { mark: mark.as_deref(), turn: turn.as_deref() };
    let (id, row) = (task.id.clone(), task.key.clone());
    match gate::deliver_theirs(app, &server, &pane, by, &task.id, &typed, since).await {
        Err(Undelivered { miss, pasted: false, lasting }) => {
            let events: Vec<String> = comment.into_iter().chain(chosen).collect();
            store(app, move |tx| {
                events.iter().try_for_each(|event| comments::retract(tx, event))?;
                if later { kept::release(tx, &row) } else { Ok(()) }
            }).await?;
            Ok(Tried::Missed { said: said(&miss), why: miss.to_string(), lasting })
        }
        // pasted, it may still be sent: the agent then reads the answer it was told of
        Err(Undelivered { miss, pasted: true, .. }) => {
            if later {
                let words = format!("The kept answer was pasted into its session and not sent: {miss}. It stands in its input box: look in its window.");
                store(app, move |tx| kept::call_off(tx, &row, DISPATCHER, &words)).await?;
            }
            Ok(Tried::Pasted(said(&miss)))
        }
        Ok(()) => {
            let pressed = a.clone();
            store(app, move |tx| {
                keep(tx, &id, &pressed, "typed")?;
                ops::move_marked(tx, HUMAN, &id, "IN PROGRESS", Some(("answered", "the human answered on the board")), ops::now())?;
                kept::remove(tx, &row).map(drop)
            }).await?;
            // one notice a press: the choice's tells its session, as RUN's does
            match (chosen, comment) {
                (Some(event), _) => choices::announce(app, &task.id, &event),
                (None, Some(event)) => crate::tasks::notify::comment_added(app, &task.id, &event, None),
                (None, None) => {}
            }
            Ok(Tried::Went)
        }
    }
}
