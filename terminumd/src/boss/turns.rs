// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Whose a turn of the seat's is (terminum-boss.md AC-333): the owner's, begun by a signed-in page's Enter alone, or
//! terminumd's. Judged by what terminumd itself did and heard: the Enter as it hands it to tmux under the pane's typing
//! queue, and the main agent's hooks; never by a prompt's text, the input log or the agent's word. In memory alone: after
//! a restart no Enter from before it is known. What is not known for sure is terminumd's.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::Value;
use tokio::sync::watch;

use crate::app::Shared;
use crate::dispatcher::by_hand_since;
use crate::page::turns::SETTLE;
use crate::tasks::store::HUMAN;
use crate::tmux::turnmark::Mark as PaneMark;
use crate::tmux::Server;

/// An Enter whose prompt's hook has not come within this, counted from the end of a turn that ran, submitted nothing.
const LIVES: Duration = Duration::from_secs(10);
/// The longest tmux is asked whether a key came from a terminal attached by hand; a call of a tool waits for it.
const ASKED: Duration = Duration::from_secs(5);

/// Whose a turn is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Whose {
    /// a signed-in page's Enter began it
    Owner,
    /// a human's words that no page's Enter is known to have sent
    Outside,
    Terminumd,
}

/// Whose a turn is, once that is known.
#[derive(Clone, Debug)]
pub(crate) struct Turn(watch::Receiver<Option<Whose>>);

impl Turn {
    fn is(whose: Whose) -> Turn {
        Turn(watch::channel(Some(whose)).1)
    }

    /// Whose it is; not known in time: terminumd's.
    pub(crate) async fn whose(mut self) -> Whose {
        let known = tokio::time::timeout(ASKED + Duration::from_secs(1), self.0.wait_for(Option::is_some)).await;
        known.ok().and_then(Result::ok).and_then(|w| *w).unwrap_or(Whose::Terminumd)
    }
}

/// A page's Enter that no prompt's hook has taken.
#[derive(Clone, Copy, Debug)]
struct Mark {
    at: Instant,
    /// what its time counts from: itself, or the end of the turn that ran then
    from: Instant,
}

/// What else joined the turn before: its words may open the next one, which no prompt's hook then says (Claude Code sends
/// them on once the answer being written is whole), and the owner's joining that one would make it theirs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Joined {
    #[default]
    None,
    /// a human's, whose Enter came then
    Human(Instant),
    /// another's: terminumd's, or another session's
    Other,
}

/// The turns of one seat, as its main agent's hooks and the pages' Enters say.
#[derive(Debug)]
struct Seat {
    /// the turn heard last, "" where none was named, and whether it runs; none: nothing heard since terminumd started
    last: Option<(String, bool)>,
    whose: Turn,
    /// when its beginning was heard
    began: Option<Instant>,
    /// the Enter that made it the owner's
    entered: Option<Instant>,
    mark: Option<Mark>,
    joined: Joined,
}

impl Default for Seat {
    fn default() -> Seat {
        Seat { last: None, whose: Turn::is(Whose::Terminumd), began: None, entered: None, mark: None, joined: Joined::None }
    }
}

impl Seat {
    fn runs(&self) -> bool {
        self.last.as_ref().is_some_and(|(_, runs)| *runs)
    }

    /// The mark, where its time has not passed.
    fn live(&mut self, now: Instant) -> Option<Mark> {
        let runs = self.runs();
        self.mark = self.mark.filter(|m| runs || now.saturating_duration_since(m.from) <= LIVES);
        self.mark
    }

    fn ends(&mut self, now: Instant) {
        if self.runs() {
            self.mark = self.mark.map(|m| Mark { from: now, ..m });
        }
        self.last.get_or_insert_default().1 = false;
        self.whose = Turn::is(Whose::Terminumd);
        self.entered = None;
    }
}

/// A question to tmux on which it hangs whether a turn is the owner's: whether a key came from a terminal attached by
/// hand `since` an Enter. Dropped without an answer, the turn is terminumd's.
#[derive(Debug)]
pub(crate) struct Judge {
    since: Instant,
    /// what the turn was before words joined it
    before: Turn,
    says: watch::Sender<Option<Whose>>,
}

impl Judge {
    fn ask(since: Instant, before: Turn) -> (Judge, Turn) {
        let (says, is) = watch::channel(None);
        (Judge { since, before, says }, Turn(is))
    }

    /// `by_hand`: what tmux said; none: it did not.
    async fn says(self, by_hand: Option<bool>) {
        let whose = match (self.before.whose().await, by_hand) {
            (Whose::Owner, Some(false)) => Whose::Owner,
            (Whose::Owner, Some(true)) => Whose::Outside,
            (Whose::Owner, None) => Whose::Terminumd,
            (other, _) => other,
        };
        self.says.send_replace(Some(whose));
    }
}

/// The seats' turns, by pane.
#[derive(Default)]
pub(crate) struct Turns(Mutex<HashMap<String, Seat>>);

impl Turns {
    fn of<R>(&self, key: &str, act: impl FnOnce(&mut Seat) -> R) -> R {
        act(self.0.lock().entry(key.to_string()).or_default())
    }

    /// A signed-in page's Enter goes to pane `key` now, its typing queue held: before tmux has it, as its prompt's hook may
    /// come first. An earlier one that no prompt took is over.
    pub(crate) fn entered(&self, key: &str, now: Instant) {
        self.of(key, |s| s.mark = Some(Mark { at: now, from: now }));
    }

    /// The Enter did not go, or terminumd presses one of its own, which another prompt's hook follows.
    pub(crate) fn drops(&self, key: &str) {
        self.of(key, |s| s.mark = None);
    }

    /// The turn that runs in pane `key`, as a call of its agent comes.
    pub(crate) fn now(&self, key: &str) -> Turn {
        self.of(key, |s| if s.runs() { s.whose.clone() } else { Turn::is(Whose::Terminumd) })
    }

    /// The turn `mark` names on pane `key`, where no hook has spoken since terminumd started: it began before.
    pub(super) fn read(&self, key: &str, mark: &PaneMark) {
        self.of(key, |s| if s.last.is_none() { s.last = Some((mark.turn.clone(), !mark.over)) });
    }

    /// The screen of pane `key` has shown no turn for SETTLE: an interrupted turn fires no hook. One that began since then
    /// is not the one it showed the end of.
    fn settled(&self, key: &str, now: Instant) {
        self.of(key, |s| if s.began.is_none_or(|at| now.saturating_duration_since(at) >= SETTLE) { s.ends(now) });
    }

    /// The main agent of pane `key` took a prompt in `turn`; `humans`: not terminumd's, not another session's, not its own.
    /// One of a turn already heard of joined it, and never makes it the owner's.
    fn prompt(&self, key: &str, turn: &str, humans: bool, now: Instant) -> Option<Judge> {
        self.of(key, |s| {
            let known = s.last.is_some();
            let mark = s.live(now);
            if humans {
                s.mark = None;
            }
            if s.last.as_ref().is_some_and(|(last, _)| !turn.is_empty() && last == turn) {
                return s.joins(humans, mark, now);
            }
            s.last = Some((turn.to_string(), true));
            s.began = Some(now);
            s.entered = None;
            let joined = std::mem::take(&mut s.joined);
            s.whose = Turn::is(if humans && known && !turn.is_empty() && mark.is_none() { Whose::Outside } else { Whose::Terminumd });
            let at = mark.filter(|_| humans && known && !turn.is_empty() && joined != Joined::Other)?.at;
            let since = if let Joined::Human(before) = joined { before.min(at) } else { at };
            s.entered = Some(at);
            let (judge, whose) = Judge::ask(since, Turn::is(Whose::Owner));
            s.whose = whose;
            Some(judge)
        })
    }

    /// What `ev`, a hook of pane `key`'s main agent, says of its turns; `sender`: whose its prompt is.
    fn heard(&self, key: &str, ev: &Value, sender: &str, now: Instant) -> Option<Judge> {
        let of = |name: &str| ev[name].as_str().unwrap_or("");
        match of("event") {
            "UserPromptSubmit" => return self.prompt(key, of("turn"), sender == HUMAN && ev["own"] != true, now),
            // one that comes late is of a turn before the one that runs
            "Stop" | "StopFailure" | "Interrupt" => self.of(key, |s| {
                let turn = of("turn");
                if turn.is_empty() || s.last.as_ref().is_none_or(|(last, runs)| last == turn || !runs) {
                    s.ends(now);
                    if s.last.as_ref().is_some_and(|(last, _)| last != turn) {
                        s.joined = Joined::None;       // the turn that the joined words opened
                    }
                }
            }),
            // a compaction begins no conversation: its turn goes on
            "SessionStart" if of("source") != "compact" => self.of(key, |s| *s = Seat { last: Some(Default::default()), ..Seat::default() }),
            "SessionEnd" => self.of(key, |s| *s = Seat { last: Some(Default::default()), ..Seat::default() }),
            _ => {}
        }
        None
    }
}

impl Seat {
    /// Words joined the turn heard last.
    fn joins(&mut self, humans: bool, mark: Option<Mark>, now: Instant) -> Option<Judge> {
        if !humans {
            self.joined = Joined::Other;
            self.whose = Turn::is(Whose::Terminumd);
            self.entered = None;
            return None;
        }
        // no Enter of a page's is known for them: one by hand came shortly before
        let at = mark.map_or_else(|| now.checked_sub(LIVES).unwrap_or(now), |m| m.at);
        self.joined = match self.joined {
            Joined::Other => Joined::Other,
            Joined::Human(before) => Joined::Human(before.min(at)),
            Joined::None => Joined::Human(at),
        };
        let (judge, whose) = Judge::ask(self.entered?, self.whose.clone());
        self.whose = whose;
        Some(judge)
    }
}

/// The turns of `panes` ended, as their screens show.
pub(crate) fn settled(app: &Shared, panes: &[String]) {
    panes.iter().filter(|key| app.boss.holds(key)).for_each(|key| app.boss.turns.settled(key, Instant::now()));
}

/// A hook of a seat's main agent: whose the turn it begins, joins or ends is. Called in the order the hooks came.
pub(crate) fn hook(app: &Shared, server: &Arc<Server>, ev: &Value, sender: &str) {
    let pane = ev["pane"].as_str().unwrap_or("");
    let key = server.key(pane);
    if !app.boss.holds(&key) {
        return;
    }
    let Some(judge) = app.boss.turns.heard(&key, ev, sender, Instant::now()) else { return };
    let (server, pane) = (server.clone(), pane.to_string());
    tokio::spawn(async move {
        let by_hand = tokio::time::timeout(ASKED, by_hand_since(&server, &pane, judge.since)).await;
        judge.says(by_hand.ok().and_then(Result::ok)).await;
    });
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
