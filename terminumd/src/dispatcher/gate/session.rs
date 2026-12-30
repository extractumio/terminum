// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What terminumd types into a project's session for its Boss (`terminum-boss.md` AC-322, CLAUDE.md §2): by the gate and
//! the checks of a kept answer's try (`terminum-dispatcher.md` AC-285), a run's mark not needed: a session the human
//! opened takes it as a worker's does. Who asks, what is said and what is kept are boss/typing.rs's.

use std::time::Instant;

use super::{holds, human_at, open_theirs, Admitted, Undelivered, ASKS, DRAFT, HUMAN_TYPED, MAY_STAND, WORKING};
use crate::app::Shared;
use crate::boss::{lives, typing};
use crate::dispatcher::answer::later::{quiet, READS, UNREAD};
use crate::dispatcher::answer::AT_WORK;
use crate::dispatcher::runs;
use crate::inputs::Who;
use crate::tasks::api::snapshot;
use crate::tmux::{turnmark, Server};

pub(crate) const ANOTHER: &str = "it holds another conversation than the one the text was sent to";
const HUMAN_THERE: &str = "a human was at its keys within the last minute";

const MOVED: &str = "its agent's turn changed meanwhile";

/// Why the words did not go.
#[derive(Clone, Debug, PartialEq)]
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

impl Missed {
    /// Whether the pane is in use: its agent works, or a human is at its keys.
    pub(crate) fn in_use(&self) -> bool {
        matches!(self, Missed::NotNow(why) if [WORKING, AT_WORK, MOVED, HUMAN_THERE, HUMAN_TYPED, DRAFT].contains(&why.as_str()))
    }

    /// A question stands there, which a prompt would clear.
    pub(crate) fn question() -> Missed {
        not_now(ASKS)
    }

    /// Whether a question stands there.
    pub(crate) fn asks(&self) -> bool {
        matches!(self, Missed::NotNow(why) if why == ASKS)
    }
}

impl std::fmt::Display for Missed {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Missed::NoAgent => f.write_str("no coding agent is in front in it"),
            Missed::NotNow(why) | Missed::CalledOff(why) | Missed::NoEnter(why) => f.write_str(why),
        }
    }
}

fn not_now(why: impl Into<String>) -> Missed {
    Missed::NotNow(why.into())
}

/// A coding agent in front of a pane, as tmux, its hooks and its own mark say.
#[derive(Clone, Debug, Default)]
pub(crate) struct Front {
    /// the mark of the run that holds the pane, or held it last, "" where none did
    pub run: String,
    pub conversation: Option<String>,
    /// its last turn, where it is named; whether a question it put to the user stands, by its hooks of any time
    pub turn: Option<String>,
    pub asks: bool,
    /// its mark says that the question stands beside a turn whose end it does not have: another may follow
    pub beside: bool,
    /// its mark says another turn runs than the last its hooks' record knows, or that another conversation is at work there
    /// or asks
    pub works: bool,
    /// what its hooks' record said of all three, and the pane's own mark as it stood
    heard: Option<(String, String, bool)>,
    mark: String,
}

/// The coding agent in front of pane `key`; none in front is `NoAgent`. The store then has what its hooks said until now.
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
    let (said, mark) = (mark, turnmark::parse(mark));
    if mark.is_none() && !said.is_empty() {
        return Err(not_now("its pane carries a turn's mark that is not terminum's"));
    }
    let named = |said: &str| Some(said.to_string()).filter(|s| !s.is_empty());
    let heard = app.hooks.last_turn(key);
    let (session, turn, asks) = heard.as_ref().map_or((None, None, false), |(session, turn, asks)| (named(session), named(turn), *asks));
    // the mark's turn is this conversation's alone
    let marked = mark.as_ref().filter(|m| session.as_ref().is_none_or(|s| *s == m.session));
    // a turn terminumd heard nothing of (its hooks did not reach it) speaks by the mark alone
    let works = match (&mark, marked) {
        (_, Some(m)) => !m.over && turn.as_deref().unwrap_or_default() != m.turn,
        // one that is over is left there by an agent this one ran in its pane
        (Some(m), None) => !m.over || m.asks,
        (None, _) => false,
    };
    let (heard_at, marked_at) = ((turn, asks), marked.map_or((None, false), |m| (named(&m.turn), m.asks)));
    let beside = marked.is_some_and(|m| m.asks && !m.over);
    let conversation = session.or(mark.map(|m| m.session));
    // the store's word outlives terminumd, as the record of the hooks does not, and holds what an older mark left out
    let (turn, asks) = async {
        lives::caught_up(app).await?;
        let Some(of) = conversation.clone() else { return Ok((None, false)) };
        snapshot(app, move |tx| lives::stands_at(tx, &of, heard_at, marked_at)).await
    }.await.map_err(|error: String| not_now(typing::failed(&error)))?;
    Ok(Front { run: run.to_string(), turn, asks, beside, works, heard, mark: said.to_string(), conversation })
}

/// That nobody was at the keys of `pane` for a minute, by a page or a terminal attached by hand.
async fn nobody_at(app: &Shared, server: &Server, pane: &str) -> Result<(), Missed> {
    match tokio::time::timeout(READS, human_at(app, server, pane, quiet())).await {
        Ok(Ok(false)) => Ok(()),
        Ok(Ok(true)) => Err(not_now(HUMAN_THERE)),
        Ok(Err(_)) | Err(_) => Err(not_now(UNREAD)),
    }
}

/// Whether a human was at the keys of pane `key` within a minute.
pub(crate) async fn human_there(app: &Shared, key: &str) -> bool {
    let Some((server, pane)) = app.tmux.resolve(key) else { return false };
    matches!(tokio::time::timeout(READS, human_at(app, &server, &pane, quiet())).await, Ok(Ok(true)))
}

/// Whether run `id`'s session takes no words but its own prompt's: a Supervisor round's, a batch's integration task's,
/// whoever ran it (terminum-boss.md AC-322).
pub(crate) fn takes_only_its_prompt(tx: &rusqlite::Transaction, id: &str) -> Result<bool, String> {
    Ok(matches!(runs::started(tx, id)?.0, runs::How::Integration | runs::How::Supervisor) || crate::integrate::store::decided_in(tx, id)?)
}

/// Pastes `text` into pane `key` as `who`'s and sends it, only while the pane holds `conversation`, its turn over, its
/// box empty, in no mode, and nobody was at its keys for a minute, by a page or a terminal attached by hand; read once
/// more before the paste and before the Enter, its last turn still the one `at` found. `stands` is the caller's own word
/// each of these two times, the pane's typing queue held: its no before the paste is what this answers.
pub(crate) async fn type_into<F, Fut>(app: &Shared, key: &str, at: &Front, conversation: &str, text: &str, who: Who, stands: F) -> Result<(), Missed>
where F: Fn() -> Fut + Sync, Fut: Future<Output = Result<(), Missed>> + Send {
    let (server, pane) = app.tmux.resolve(key).ok_or_else(|| not_now(UNREAD))?;
    let (server, pane) = (&*server, pane.as_str());
    let later = &app.dispatcher.later;
    if at.works {
        return Err(not_now(WORKING));
    }
    if !later.settled() {
        return Err(not_now("terminumd started less than a minute ago and does not know who typed before"));
    }
    if later.just_typed(key) || app.dispatcher.typed.awaited(key, quiet()) || app.sent.managers.awaited(key, quiet()) {
        return Err(not_now("other words were typed into it within the last minute"));
    }
    nobody_at(app, server, pane).await?;
    let turn = match tokio::time::timeout(READS, holds(app, server, pane, Some(conversation))).await.unwrap_or(Err(super::NotHeld::NotRead)) {
        Ok(turn) => turn,
        Err(why) => return Err(not_now(why.why(ANOTHER))),
    };
    if turn.as_ref().is_some_and(|turn| *turn != at.mark) {
        return Err(not_now(MOVED));
    }
    let since = Instant::now().checked_sub(quiet()).unwrap_or_else(Instant::now);
    let by = Admitted { mark: Some(at.run.as_str()).filter(|run| !run.is_empty()), turn: turn.as_deref(), stood: Some(&at.mark), asker: Some(conversation) };
    let open = match open_theirs(app, server, pane, by, text, since).await {
        Ok(open) => open,
        // its program or its run changed since `front` looked
        Err(Undelivered { lasting: true, .. }) => return Err(not_now("its program changed meanwhile")),
        Err(Undelivered { miss, .. }) => return Err(not_now(miss.to_string())),
    };
    let no = std::sync::OnceLock::<Missed>::new();
    let (no, stands) = (&no, &stands);
    let went = open.deliver(who, || async move {
        nobody_at(app, server, pane).await.map_err(|missed| missed.to_string())?;
        if app.hooks.last_turn(key) != at.heard {
            return Err(MOVED.to_string());
        }
        stands().await.map_err(|missed| {
            let why = missed.to_string();
            let _ = no.set(missed);
            why
        })
    }).await;
    went.map_err(|Undelivered { miss, pasted, .. }| match no.get() {
        _ if pasted => Missed::NoEnter(format!("{miss}{MAY_STAND}")),
        Some(missed) => missed.clone(),
        None => not_now(miss.to_string()),
    })
}
