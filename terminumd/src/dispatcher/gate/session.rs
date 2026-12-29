// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What terminumd types into a project's session for its Boss (`terminum-boss.md` AC-322, CLAUDE.md §2): by the gate and
//! the checks of a kept answer's try (`terminum-dispatcher.md` AC-285), a run's mark not needed: a session the human
//! opened takes it as a worker's does. Who asks, what is said and what is kept are boss/typing.rs's.

use std::time::{Duration, Instant};

use super::{holds, human_at, open_theirs, Admitted, NotHeld, Undelivered, MAY_STAND};
use crate::app::Shared;
use crate::dispatcher::answer::later::{quiet, READS};
use crate::dispatcher::{runs, Typed};
use crate::inputs::Who;
use crate::tmux::turnmark;

pub(crate) const ANOTHER: &str = "it holds another conversation than the one the text was sent to";
const UNREAD: &str = "its tmux server does not answer";
const HUMAN_THERE: &str = "a human was at its keys within the last minute";

/// Why the words did not go.
#[derive(Debug, PartialEq)]
pub(crate) enum Missed {
    /// no known coding agent is in front: in a shell the words would be a command
    NoAgent,
    /// nothing was typed; it passes by itself
    NotNow(String),
    /// the caller's last word before the paste was no: nothing was typed
    CalledOff(String),
    /// tmux took the words, and their Enter is not known to have gone
    NoEnter(String),
}

fn not_now(why: impl Into<String>) -> Missed {
    Missed::NotNow(why.into())
}

/// A coding agent in front of a pane, as tmux, its hooks and its own mark say.
#[derive(Clone, Debug, Default)]
pub(crate) struct Front {
    /// the mark of the run that holds the pane, "" where none does
    run: String,
    pub conversation: Option<String>,
    /// its last turn, where it is named; whether its hooks say it ended leaving a question to the user
    pub turn: Option<String>,
    pub asks: bool,
}

/// The coding agent in front of pane `key`; none in front is `NoAgent`.
pub(crate) async fn front(app: &Shared, key: &str) -> Result<Front, Missed> {
    let (server, pane) = app.tmux.resolve(key).ok_or_else(|| not_now(UNREAD))?;
    let asked = format!("display -p -t {pane} '#{{@terminum-run}}\t#{{{}}}\t#{{pane_current_command}}'", turnmark::OPTION);
    let said = tokio::time::timeout(READS, server.run(asked)).await.ok().and_then(Result::ok).ok_or_else(|| not_now(UNREAD))?;
    let fields: Vec<&str> = said.first().map_or(Vec::new(), |l| l.split('\t').collect());
    let [run, mark, command] = fields[..] else { return Err(not_now(UNREAD)) };
    if app.hooks.agent_in_front(key, command).is_none() {
        return Err(Missed::NoAgent);
    }
    // a pane's option is any program's in it to write, and this one's value goes into tmux's formats
    if !run.is_empty() && !crate::termtext::good_id(run) {
        return Err(not_now("its pane carries a mark that is not terminum's"));
    }
    let mark = turnmark::parse(mark);
    let heard = app.hooks.heard(key).map(|(session, _)| session).filter(|s| !s.is_empty());
    let (turn, asks) = app.hooks.last_turn(key).unwrap_or_default();
    let named = |turn: String| Some(turn).filter(|t| !t.is_empty());
    // the mark's turn is this conversation's alone
    let marked = mark.as_ref().filter(|m| heard.as_ref().is_none_or(|s| *s == m.session)).and_then(|m| named(m.turn.clone()));
    Ok(Front { run: run.to_string(), turn: named(turn).or(marked), asks, conversation: heard.or(mark.map(|m| m.session)) })
}

/// Whether run `id`'s session takes no words but its own prompt's: a batch's integration task's, a Supervisor round's
/// (terminum-boss.md AC-322).
pub(crate) fn takes_only_its_prompt(tx: &rusqlite::Transaction, id: &str) -> Result<bool, String> {
    Ok(matches!(runs::started(tx, id)?.0, runs::How::Integration | runs::How::Supervisor))
}

impl<const SECS: u64> Typed<SECS> {
    /// Whether words typed into pane `key` within `last` wait for its agent's hook to say them.
    pub(crate) fn awaited(&self, key: &str, last: Duration) -> bool {
        self.0.lock().iter().any(|(k, _, at)| k == key && at.elapsed() < last)
    }
}

/// Pastes `text` into pane `key` as `who`'s and sends it, only while the pane holds `conversation`, its turn over, its
/// box empty, in no mode, and nobody was at its keys for a minute, by a page or a terminal attached by hand; read once
/// more before the paste and before the Enter. `go` is asked last before the paste, the pane's typing queue held: a
/// human's keys wait behind it no longer than the words take.
pub(crate) async fn type_into(app: &Shared, key: &str, at: &Front, conversation: &str, text: &str, who: Who, go: impl Future<Output = Result<(), String>> + Send) -> Result<(), Missed> {
    let (server, pane) = app.tmux.resolve(key).ok_or_else(|| not_now(UNREAD))?;
    let (server, pane) = (&*server, pane.as_str());
    let later = &app.dispatcher.later;
    if !later.settled() {
        return Err(not_now("terminumd started less than a minute ago and does not know who typed before"));
    }
    if later.just_typed(key) || app.dispatcher.typed.awaited(key, quiet()) || app.sent.managers.awaited(key, quiet()) {
        return Err(not_now("other words were typed into it within the last minute"));
    }
    let nobody = || async move {
        match tokio::time::timeout(READS, human_at(app, server, pane, quiet())).await {
            Ok(Ok(false)) => Ok(()),
            Ok(Ok(true)) => Err(HUMAN_THERE.to_string()),
            Ok(Err(_)) | Err(_) => Err(UNREAD.to_string()),
        }
    };
    nobody().await.map_err(Missed::NotNow)?;
    let turn = match tokio::time::timeout(READS, holds(app, server, pane, Some(conversation))).await.unwrap_or(Err(NotHeld::NotRead)) {
        Ok(turn) => turn,
        Err(NotHeld::Other) => return Err(not_now(ANOTHER)),
        Err(NotHeld::NotHeard) => return Err(not_now("its agent has not been heard from: it takes words after its next turn")),
        Err(NotHeld::NoEnd) => return Err(not_now("its agent is at work, or its last turn's end was not heard")),
        Err(NotHeld::NotRead) => return Err(not_now(UNREAD)),
    };
    let since = Instant::now().checked_sub(quiet()).unwrap_or_else(Instant::now);
    let by = Admitted { mark: Some(at.run.as_str()).filter(|run| !run.is_empty()), turn: turn.as_deref() };
    let open = match open_theirs(app, server, pane, by, text, since).await {
        Ok(open) => open,
        // its program or its run changed since `front` looked
        Err(Undelivered { lasting: true, .. }) => return Err(not_now("its program changed meanwhile")),
        Err(Undelivered { miss, .. }) => return Err(not_now(miss.to_string())),
    };
    go.await.map_err(Missed::CalledOff)?;
    let went = open.deliver(who, nobody).await;
    if !matches!(went, Err(Undelivered { pasted: false, .. })) {
        later.typed(key);                          // tmux took words there: no other's for a minute
    }
    went.map_err(|Undelivered { miss, pasted, .. }| if pasted { Missed::NoEnter(format!("{miss}{MAY_STAND}")) } else { not_now(miss.to_string()) })
}
