// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Whose a turn of the seat's is (terminum-boss.md AC-333): the owner's, begun by a signed-in page's Enter alone, or
//! terminumd's. Judged by what terminumd itself did and heard: the Enter as it hands it to tmux under the pane's typing
//! queue, tmux's word that it took it, the words terminumd typed there itself, and the main agent's hooks; never by the
//! input log or the agent's word, and a prompt's text only ever makes it terminumd's. In memory alone: after a restart no
//! Enter from before it is known. What is not known for sure is terminumd's.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::Value;
use tokio::sync::watch;

use crate::app::Shared;
use crate::dispatcher::{hand_since, same_prompt};
use crate::page::turns::SETTLE;
use crate::tmux::turnmark::Mark as PaneMark;
use crate::tmux::Server;

/// An Enter whose prompt's hook has not come within this, counted from the end of a turn that ran, submitted nothing.
const LIVES: Duration = Duration::from_secs(10);
/// The longest tmux is asked whether a key came from a terminal attached by hand; a call of a tool waits for it.
const ASKED: Duration = Duration::from_secs(5);
/// The turns heard before the last one that are known by name: a hook of one of them comes late.
const PAST: usize = 16;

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

/// Whether tmux took an Enter: said by its `Enter`; dropped unsaid, it did not.
type Went = watch::Receiver<bool>;

/// A page's Enter on its way to tmux.
pub(crate) struct Enter(watch::Sender<bool>);

impl Enter {
    /// tmux took it.
    pub(crate) fn went(self) {
        self.0.send_replace(true);
    }
}

/// A page's Enter that no prompt's hook has taken.
#[derive(Clone, Debug)]
struct Mark {
    at: Instant,
    /// what its time counts from: itself, or the end of the turn that ran then
    from: Instant,
    went: Went,
}

/// The turns of one seat, as its main agent's hooks and the pages' Enters say.
#[derive(Debug)]
struct Seat {
    /// the turn heard last, "" where none was named, and whether it runs; none: nothing heard since terminumd started
    last: Option<(String, bool)>,
    /// those heard before it
    past: VecDeque<String>,
    whose: Turn,
    /// when its beginning was heard
    began: Option<Instant>,
    /// the Enter that made it the owner's
    entered: Option<Instant>,
    mark: Option<Mark>,
    /// words joined the turn, and no tool of it ran since: they may open the next one, which no prompt's hook then says
    /// (Claude Code sends them on once the answer being written is whole)
    joined: bool,
    /// the words terminumd typed here last that no hook has said
    typed: Option<String>,
    /// whether the prompt heard last was those
    ours: bool,
}

impl Default for Seat {
    fn default() -> Seat {
        Seat { last: None, past: VecDeque::new(), whose: Turn::is(Whose::Terminumd), began: None, entered: None, mark: None, joined: false, typed: None, ours: false }
    }
}

impl Seat {
    fn runs(&self) -> bool {
        self.last.as_ref().is_some_and(|(_, runs)| *runs)
    }

    /// Whether the turn heard last is `turn`, by its name.
    fn is(&self, turn: &str) -> bool {
        !turn.is_empty() && self.last.as_ref().is_some_and(|(last, _)| last == turn)
    }

    /// The mark, taken, where its time has not passed and tmux did not refuse its Enter.
    fn takes(&mut self, now: Instant) -> Option<Mark> {
        let runs = self.runs();
        self.mark.take().filter(|m| (runs || now.saturating_duration_since(m.from) <= LIVES) && (*m.went.borrow() || m.went.has_changed().is_ok()))
    }

    /// The turn `turn` runs now, terminumd's until more is known.
    fn begins(&mut self, turn: &str, now: Instant) {
        if let Some((last, _)) = self.last.replace((turn.to_string(), true)).filter(|(last, _)| !last.is_empty()) {
            self.past.push_back(last);
            if self.past.len() > PAST { self.past.pop_front(); }
        }
        (self.began, self.entered, self.joined, self.whose) = (Some(now), None, false, Turn::is(Whose::Terminumd));
    }

    fn ends(&mut self, now: Instant) {
        if self.runs() {
            self.mark = self.mark.take().map(|m| Mark { from: now, ..m });
        }
        self.last.get_or_insert_default().1 = false;
        self.whose = Turn::is(Whose::Terminumd);
        self.entered = None;
    }
}

/// What it still hangs on whether a turn is the owner's: whether tmux took the Enter, and whether a key came from a
/// terminal attached by hand `since` the turn's first. Dropped without an answer, the turn is terminumd's.
#[derive(Debug)]
pub(crate) struct Judge {
    since: Instant,
    went: Went,
    /// what the turn was before words joined it
    before: Turn,
    says: watch::Sender<Option<Whose>>,
}

impl Judge {
    fn ask(since: Instant, went: Went, before: Turn) -> (Judge, Turn) {
        let (says, is) = watch::channel(None);
        (Judge { since, went, before, says }, Turn(is))
    }

    /// `by_hand`: what tmux said; none: it did not.
    async fn says(mut self, by_hand: Option<bool>) {
        let went = tokio::time::timeout(ASKED, self.went.wait_for(|went| *went)).await.is_ok_and(|w| w.is_ok());
        let whose = match (self.before.whose().await, by_hand) {
            (Whose::Owner, Some(false)) if went => Whose::Owner,
            (Whose::Owner, Some(true)) => Whose::Outside,
            (Whose::Owner, _) => Whose::Terminumd,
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
    #[must_use]
    pub(crate) fn entered(&self, key: &str, now: Instant) -> Enter {
        let (says, went) = watch::channel(false);
        self.of(key, |s| s.mark = Some(Mark { at: now, from: now, went }));
        Enter(says)
    }

    /// terminumd types `words` into pane `key` and presses Enter: an Enter of a page's before submitted nothing, and the
    /// prompt that says these words is terminumd's, whoever's Enter sends them in the end.
    pub(crate) fn types(&self, key: &str, words: &str) {
        self.of(key, |s| (s.mark, s.typed) = (None, Some(words.to_string())));
    }

    /// tmux did not take them.
    pub(crate) fn untyped(&self, key: &str) {
        self.of(key, |s| s.typed = None);
    }

    /// Whether the prompt heard last in pane `key` is what terminumd typed there.
    pub(crate) fn ours(&self, key: &str) -> bool {
        self.of(key, |s| s.ours)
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
        self.of(key, |s| if s.began.is_none_or(|at| now.saturating_duration_since(at) >= SETTLE) { s.ends(now); s.joined = false });
    }

    /// The main agent of pane `key` took the prompt `words` in `turn`; `own`: its own, or another session's. One that joined
    /// a turn never makes it the owner's, nor does one in a turn whose beginning was not heard.
    fn prompt(&self, key: &str, (turn, words, own): (&str, &str, bool), now: Instant) -> Option<Judge> {
        self.of(key, |s| {
            let known = s.last.is_some() && !turn.is_empty();
            s.ours = s.typed.as_ref().is_some_and(|typed| same_prompt(typed, words));
            if s.ours { s.typed = None; }
            let humans = !s.ours && !own;
            let mark = if humans { s.takes(now) } else { None };
            if s.is(turn) {
                return s.joins(humans, mark);
            }
            let unheard = s.joined;                // the words that joined the last turn opened this one
            s.begins(turn, now);
            if unheard { s.joined = true; }
            if !humans || !known || unheard {
                return None;
            }
            let Some(mark) = mark else { s.whose = Turn::is(Whose::Outside); return None };
            s.entered = Some(mark.at);
            let (judge, whose) = Judge::ask(mark.at, mark.went, Turn::is(Whose::Owner));
            s.whose = whose;
            Some(judge)
        })
    }

    /// What `ev`, a hook of pane `key`'s main agent, says of its turns: also one that is late, or of a turn no prompt's hook
    /// said (tmux/hookstate.rs calls both stale).
    pub(super) fn heard(&self, key: &str, ev: &Value, now: Instant) -> Option<Judge> {
        let of = |name: &str| ev[name].as_str().unwrap_or("");
        let turn = of("turn");
        match of("event") {
            "UserPromptSubmit" => return self.prompt(key, (turn, of("prompt"), ev["own"] == true), now),
            "Stop" | "StopFailure" | "Interrupt" => self.of(key, |s| {
                if s.past.iter().any(|past| past == turn) { return; }           // late
                if !turn.is_empty() && !s.is(turn) {
                    s.begins(turn, now);           // unheard, and over
                }
                s.ends(now);
            }),
            "PreToolUse" | "PostToolUse" | "PostToolUseFailure" if !turn.is_empty() => self.of(key, |s| {
                if s.past.iter().any(|past| past == turn) { return; }
                if s.is(turn) {
                    s.joined = false;              // the turn went on, and took them in
                } else {
                    s.begins(turn, now);
                }
            }),
            // a compaction begins no conversation: its turn goes on
            "SessionStart" if of("source") != "compact" => self.of(key, Seat::anew),
            "SessionEnd" => self.of(key, Seat::anew),
            _ => {}
        }
        None
    }
}

impl Seat {
    /// Another conversation: none of its turns was heard yet. What terminumd typed may still come.
    fn anew(&mut self) {
        *self = Seat { last: Some(Default::default()), typed: self.typed.take(), ..Seat::default() };
    }

    /// Words joined the turn heard last: only a page's Enter leaves an owner's turn theirs.
    fn joins(&mut self, humans: bool, mark: Option<Mark>) -> Option<Judge> {
        self.joined = true;
        let (Some(entered), Some(mark)) = (self.entered, mark) else {
            if self.entered.take().is_some() {
                self.whose = Turn::is(if humans { Whose::Outside } else { Whose::Terminumd });
            }
            return None;
        };
        let (judge, whose) = Judge::ask(entered, mark.went, self.whose.clone());
        self.whose = whose;
        Some(judge)
    }
}

/// The turns of `panes` ended, as their screens show.
pub(crate) fn settled(app: &Shared, panes: &[String]) {
    panes.iter().filter(|key| app.boss.holds(key)).for_each(|key| app.boss.turns.settled(key, Instant::now()));
}

/// A hook of a seat's main agent: whose the turn it begins, joins or ends is. Called in the order the hooks came.
pub(crate) fn hook(app: &Shared, server: &Arc<Server>, ev: &Value) {
    let pane = ev["pane"].as_str().unwrap_or("");
    let key = server.key(pane);
    if !app.boss.holds(&key) {
        return;
    }
    let Some(judge) = app.boss.turns.heard(&key, ev, Instant::now()) else { return };
    let (server, pane) = (server.clone(), pane.to_string());
    tokio::spawn(async move {
        let by_hand = tokio::time::timeout(ASKED, hand_since(&server, &pane, judge.since)).await;
        judge.says(by_hand.ok().and_then(Result::ok)).await;
    });
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
