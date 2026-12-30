// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! One try of typing AC-285's fixed words into a live session the human opened (`terminum-dispatcher.md` AC-285,
//! CLAUDE.md §2): at the press, or later for an answer kept (`answer_later.rs`). The same gate either way; what a
//! try that typed nothing wrote is taken back.

use std::time::Instant;

use super::{choose, keep, kept, Choice, Press};
use crate::app::Shared;
use crate::boss::{answers, led};
use crate::dispatcher::gate::{self, NotHeld, Undelivered};
use crate::dispatcher::{runs, store};
use crate::inputs::now_ms;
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
pub(in crate::dispatcher) const UNREAD: &str = "its session's server is not read now";
/// The task was linked to another session, or to none, while its answer was on its way.
pub(super) const UNLINKED: &str = "The task is no longer linked to that session.";
/// How long a kept answer's try waits for a tmux read before its paste: a host that hangs holds up no walk.
pub(in crate::dispatcher) const READS: std::time::Duration = std::time::Duration::from_secs(2);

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

fn undelivered(miss: &gate::Miss, lasting: bool) -> Tried {
    missed(&miss.said(), &miss.to_string(), lasting)
}

/// Of `NotHeld::NoEnd`.
pub(in crate::dispatcher) const AT_WORK: &str = "its agent is at work, or its last turn's end was not heard";

impl NotHeld {
    /// It in a few words, `other` where the pane holds another conversation.
    pub(in crate::dispatcher) fn why(&self, other: &'static str) -> &'static str {
        match self {
            NotHeld::Other => other,
            NotHeld::NotHeard => "its agent has not been heard from since terminum restarted or its host's link dropped: it goes in after its agent's next turn in its window",
            NotHeld::NoEnd => AT_WORK,
            NotHeld::NotRead => UNREAD,
        }
    }
}

fn not_held(why: NotHeld) -> Tried {
    let said = match why {
        NotHeld::Other => NOT_THE_ASKER,
        NotHeld::NotHeard => NOT_HEARD,
        NotHeld::NoEnd => NO_END,
        NotHeld::NotRead => NOT_READ,
    };
    missed(said, why.why(ANOTHER), matches!(why, NotHeld::Other))
}

/// Tries to type the fixed words of `press` into `theirs`' pane, only while it holds the conversation that asked, on
/// terminumd's record of its hooks or the pane's own mark (`gate::holds`), and is ready for them (`gate::open_theirs`):
/// a pane that is not has nothing written of the answer. Then the answer's comment (Answer's text, or the other
/// presses' words, as RUN keeps them) and its option are kept, as the agent reads them by get_task once the words go
/// in; a try tmux took no paste of takes them back. `later`: a kept answer's try, which claims its row before tmux is
/// touched and ends it once tmux took the paste, so it is typed once whatever follows; no human's key in the pane for
/// `later::quiet()` before it, and its reads of a host that does not answer are given up after `READS`.
pub(super) async fn try_typing(app: &Shared, theirs: &Theirs, press: &Press, later: bool) -> Result<Tried, String> {
    let now = Instant::now();
    let since = if later { now.checked_sub(super::later::quiet()).unwrap_or(now) } else { now };
    let Theirs { task, key, asker, mark } = theirs;
    let (server, pane) = app.tmux.resolve(key).ok_or("Its session is gone.")?;
    let held = gate::holds(app, &server, &pane, asker.as_deref());
    let turn = match if later { tokio::time::timeout(READS, held).await.unwrap_or(Err(NotHeld::NotRead)) } else { held.await } {
        Ok(turn) => turn,
        Err(why) => return Ok(not_held(why)),
    };
    let typed = if later { Choice::later(&task.id) } else { press.answered.choice.typed(&task.id) };
    let by = gate::Admitted { mark: mark.as_deref(), turn: turn.as_deref(), asker: asker.as_deref(), ..Default::default() };
    let open = match gate::open_theirs(app, &server, &pane, by, &typed, since).await {
        Ok(open) => open,
        Err(Undelivered { miss, lasting, .. }) => return Ok(undelivered(&miss, lasting)),
    };
    // the task's own ID, never the route's spelling of it
    let (id, session, pressed) = (task.id.clone(), key.clone(), press.clone());
    let (comment, chosen) = store(app, move |tx| {
        let t = ops::get(tx, &id)?;
        choices::still_waits(tx, &t, &pressed.answered.question)?;
        if t.session.as_deref() != Some(session.as_str()) {
            return Err(UNLINKED.to_string());
        }
        ops::check_free(tx, &session, &t.key)?;
        if later {
            kept::claim(tx, &t.key)?;
        }
        // the choice first, so a press again after a miss finds its comment the latest and keeps no second one
        let chosen = choose(tx, &t, &pressed.answered)?;
        // only Answer's files go: the other presses leave the field and its files unsent
        let files = if pressed.answered.choice == Choice::Answer { &pressed.files[..] } else { &[] };
        let (comment, new) = comments::keep_human_comment(tx, &id, &pressed.words(), files, ops::now())?;
        Ok((new.then_some(comment), chosen))
    }).await?;
    let (id, row) = (task.id.clone(), task.key.clone());
    let went = open.deliver(crate::inputs::Who::press("dispatcher.answer", &task.id), || async { Ok(()) }).await;
    match went {
        Err(Undelivered { miss, pasted: false, lasting }) => {
            let events: Vec<String> = comment.into_iter().chain(chosen).collect();
            store(app, move |tx| {
                events.iter().try_for_each(|event| comments::retract(tx, event))?;
                if later { kept::release(tx, &row) } else { Ok(()) }
            }).await?;
            Ok(undelivered(&miss, lasting))
        }
        // pasted, it may still be sent: the agent then reads the answer it was told of
        Err(Undelivered { miss, pasted: true, .. }) => {
            if later {
                let words = format!("The kept answer was not sent, and may stand in its session's input box ({miss}): look in its window.");
                store(app, move |tx| kept::call_off(tx, &row, DISPATCHER, &words)).await?;
            }
            Ok(Tried::Pasted(miss.said()))
        }
        Ok(()) => {
            let (pressed, words, asked_in, pane) = (press.answered.clone(), press.words(), asker.clone(), key.clone());
            store(app, move |tx| {
                keep(tx, &id, &pressed, "typed")?;
                ops::move_marked(tx, HUMAN, &id, "IN PROGRESS", Some(("answered", "the human answered on the board")), ops::now())?;
                answers::commented(tx, &row, &words, ops::now())?;
                led::prompted(tx, led::Place { conversation: asked_in.as_deref(), pane: Some(&pane) }, now_ms())?;       // a human's is the last word there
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
