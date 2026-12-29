// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a pane's hooks last heard of each subagent they count (terminum-boss.md AC-323), whoever started its session. In
//! memory alone: the clock of a silence is the store's (boss/wakes/quiet.rs).

use std::time::{Duration, Instant};

use super::{Hooks, Rec};

/// The most characters of a subagent's type kept: a hook's field is data.
const KIND_MOST: usize = 60;

/// A counted subagent, as its own events say.
#[derive(Clone, Debug)]
pub(super) struct Sub {
    kind: String,
    last: Instant,
    /// its tools begun and not ended
    tools: u32,
}

impl Sub {
    pub(super) fn new(kind: &str, now: Instant) -> Sub {
        Sub { kind: crate::plans::rules::clean(kind).chars().take(KIND_MOST).collect(), last: now, tools: 0 }
    }
}

/// A subagent as its hooks left it.
#[derive(Clone, Debug, PartialEq)]
pub struct SubSeen {
    pub id: String,
    pub kind: String,
    /// since its last event
    pub silent: Duration,
    /// a tool of its is under way
    pub tool: bool,
}

/// The subagents of a pane's conversation, and since when its main agent waits for them.
#[derive(Clone, Debug, PartialEq)]
pub struct SubsSeen {
    pub session: String,
    /// its turn stopped, else the time since its own last event
    pub main: Option<Duration>,
    pub all: Vec<SubSeen>,
}

impl Rec {
    /// An event `name` of subagent `sub`, or of the main agent ("").
    pub(super) fn spoke(&mut self, sub: &str, name: &str, now: Instant) {
        let it = if sub.is_empty() { Some(&mut self.main) } else { self.subs.get_mut(sub) };
        let Some(it) = it else { return };
        it.last = now;
        match name {
            "PreToolUse" => it.tools += 1,
            "PostToolUse" | "PostToolUseFailure" => it.tools = it.tools.saturating_sub(1),
            // a tool cut off by a human's Esc says no end: none outlives its turn
            "UserPromptSubmit" | "Stop" | "StopFailure" | "Interrupt" => it.tools = 0,
            _ => {}
        }
    }
}

impl Hooks {
    /// The subagents counted in pane `key`; none where its hooks have said nothing since terminumd's start.
    pub fn subs(&self, key: &str, now: Instant) -> Option<SubsSeen> {
        self.recs.lock().get(key).map(|r| SubsSeen {
            session: r.session.clone(),
            main: r.stopped.is_none().then(|| now.saturating_duration_since(r.main.last)),
            all: r.subs.iter().map(|(id, s)| SubSeen { id: id.clone(), kind: s.kind.clone(), silent: now.saturating_duration_since(s.last), tool: s.tools > 0 }).collect(),
        })
    }

    /// How long the agent in pane `key` and its subagents have said nothing, and whether a tool of theirs is under way
    /// (terminum-boss.md AC-324); none where its hooks have said nothing since terminumd's start.
    pub fn silent(&self, key: &str, now: Instant) -> Option<(Duration, bool)> {
        self.recs.lock().get(key).map(|r| {
            let all = || r.subs.values().chain([&r.main]);
            let last = all().map(|s| s.last).max().unwrap_or(r.at);
            (now.saturating_duration_since(last), all().any(|s| s.tools > 0))
        })
    }
}
