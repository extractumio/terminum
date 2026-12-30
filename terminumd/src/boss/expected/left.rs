// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a session's agent left running (`terminum-boss.md` AC-332), by one `ps` of its machine: the commands it began in
//! its turns and what runs under them, told apart from the agent, its MCP servers and its other helpers.

use std::collections::{HashMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::dispatcher::procs::{descendants, Proc, Tree};
use crate::tmux::titles::{agent_of, SHELLS};

/// terminum's own programs: an agent keeps one, its MCP server, and starts the others for a moment.
const OURS: &str = "terminum";
/// How far a process's start may be read from where it was, ms: `ps` counts whole seconds, and is waited for 12.
const LATE: i64 = 15_000;
/// And how far from a turn's beginning or end, ms.
const NEAR: i64 = 1_000;
/// What an agent starts within as many seconds of its own start is its helper.
const WITH_IT: u64 = 3;
/// The most characters of a program's name.
const NAME: usize = 40;

/// A turn of a session's, in unix ms; no end: it runs, or nobody heard it end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Turn {
    pub began: i64,
    pub ended: Option<i64>,
}

/// A process as a mark holds it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(in crate::boss) struct Held {
    pub pid: String,
    /// in unix ms, by terminumd's clock
    pub start: i64,
    pub name: String,
}

impl Held {
    pub fn is_shell(&self) -> bool {
        is_shell(&self.name)
    }
}

/// One look at a tmux server's machine, asked for at `at` (unix ms).
#[derive(Debug)]
pub(super) struct Look {
    /// what runs there
    tree: Tree,
    pub at: i64,
    /// the first process of each of its panes, by the pane's number
    pub roots: HashMap<String, String>,
}

/// A command an agent left, with what runs under it.
#[derive(Debug, PartialEq)]
pub(in crate::boss) struct Left {
    /// itself first
    pub all: Vec<Held>,
    /// seconds it has run, and seconds of processor it and those under it used
    pub age: u64,
    pub cpu: f64,
}

/// A program's name as it is shown: what a program calls itself is data.
fn named(name: &str) -> String {
    crate::sent::redact(&crate::termtext::clean(name.trim_start_matches('-'), false)).chars().take(NAME).collect()
}

fn is_shell(name: &str) -> bool {
    SHELLS.contains(&name.trim_start_matches('-'))
}

impl Look {
    pub fn new(mut tree: Tree, at: i64, roots: HashMap<String, String>) -> Look {
        tree.values_mut().for_each(|kids| kids.retain(|p| !p.ended));
        Look { tree, at, roots }
    }

    /// When `p` started, by terminumd's clock: a host's own, and its time zone, say nothing here.
    fn start(&self, p: &Proc) -> i64 {
        self.at - p.age as i64 * 1000
    }

    fn held(&self, p: &Proc) -> Held {
        Held { pid: p.pid.clone(), start: self.start(p), name: named(&p.name) }
    }

    pub fn of_pid(&self, pid: &str) -> Option<&Proc> {
        self.tree.values().flatten().find(|p| p.pid == pid)
    }

    /// Whether `held` still runs, which ran at `then` (unix ms) under its pid: another there now started after that.
    pub fn runs(&self, held: &Held, then: i64) -> bool {
        self.of_pid(&held.pid).is_some_and(|p| self.start(p) <= then + LATE)
    }

    /// The agent of the pane whose first process is `root`: the nearest program of a known agent's name; else the one that
    /// keeps terminum's MCP server; else the nearest that is no shell.
    fn agent(&self, root: &str) -> Option<&Proc> {
        let (mut near, mut next) = (Vec::new(), VecDeque::from([self.of_pid(root)?]));
        while let Some(p) = next.pop_front() {
            near.push(p);
            next.extend(self.tree.get(&p.pid).into_iter().flatten());
        }
        let keeps = |p: &&Proc| self.tree.get(&p.pid).is_some_and(|kids| kids.iter().any(|kid| kid.name.starts_with(OURS)));
        near.iter().find(|p| agent_of(&p.name).is_some()).or_else(|| near.iter().find(|p| keeps(p))).or_else(|| near.iter().find(|p| !is_shell(&p.name))).copied()
    }

    /// What the agent under `root` left of the commands it began in `turns`. A command stands in a process group of its
    /// own; a helper is in the agent's, or, a Codex's MCP server, started with it.
    pub fn left(&self, root: &str, turns: &[Turn]) -> Vec<Left> {
        let Some(agent) = self.agent(root) else { return Vec::new() };
        let commands = self.tree.get(&agent.pid).into_iter().flatten();
        commands.filter(|p| !p.name.starts_with(OURS) && p.group != agent.group && p.age + WITH_IT < agent.age && in_a_turn(self.start(p), turns)).map(|p| {
            let all: Vec<&Proc> = std::iter::once(p).chain(descendants(&self.tree, &p.pid)).collect();
            Left { all: all.iter().map(|p| self.held(p)).collect(), age: p.age, cpu: all.iter().map(|p| p.cpu).sum() }
        }).collect()
    }

    /// The process `pid` a session named for its mark, with what runs under it; or why it can be none: `root` is its pane's
    /// first process.
    pub fn named_by(&self, root: &str, pid: &str) -> Result<Vec<Held>, String> {
        let p = self.of_pid(pid).ok_or_else(|| format!("No process {pid} runs on that machine."))?;
        let first = self.of_pid(root).ok_or("This session's own processes could not be found: ask again.")?;
        if p.user != first.user {
            return Err(format!("Process {pid} is another user's: name one of your own."));
        }
        let all = descendants(&self.tree, pid);
        // the agent, a helper that is terminum's, or one that holds them
        if pid == root || p.name.starts_with(OURS) || self.agent(root).is_some_and(|agent| agent.pid == pid || all.iter().any(|under| under.pid == agent.pid)) {
            return Err(format!("Process {pid} is the agent itself, or terminum's: name what you left running."));
        }
        Ok(std::iter::once(p).chain(all).map(|p| self.held(p)).collect())
    }
}

/// Whether what started at `start` did so in one of `turns`: the last that had begun was not over.
fn in_a_turn(start: i64, turns: &[Turn]) -> bool {
    turns.iter().filter(|t| t.began <= start + NEAR).max_by_key(|t| t.began).is_some_and(|t| t.ended.is_none_or(|end| end >= start - NEAR))
}

impl Left {
    /// The program it runs, not the shell that runs it, where it has one.
    pub fn job(&self) -> &Held {
        self.all.iter().find(|p| !p.is_shell()).unwrap_or(&self.all[0])
    }
}

#[cfg(test)]
#[path = "left_tests.rs"]
mod tests;
