// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A conversation's subagents (`terminum-boss.md` AC-330): their files, their names, and what each did for which of the
//! main agent's turns.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::lines::{self, Budget, Lines};
use super::turns::{Conversation, Main, Places, Since, Turn};
use super::{codex, excerpt, place, Said};
use crate::files::{Opened, Refused};

/// How long the lines that name Codex's subagents are looked for before those a call reads: past its budget, as they are
/// only looked at.
const NAMED: Duration = Duration::from_secs(2);

/// A part of a subagent's file that worked for one turn of the main agent.
#[derive(Default)]
pub(super) struct Part {
    pub byte: u64,
    pub turn: Turn,
}

#[derive(Default)]
pub(super) struct Sub {
    pub id: String,
    pub end: u64,
    /// the turn its lines before those are of
    pub within: String,
    pub parts: Vec<Part>,
}

impl Conversation<'_> {
    /// Claude Code's subagents' files by their IDs.
    fn files(&self) -> &BTreeMap<String, PathBuf> {
        self.subs.get_or_init(|| place::subagents(&self.main.real).into_iter().collect())
    }

    fn path(&self, id: &str) -> Option<&Path> {
        self.files().get(id).map(PathBuf::as_path)
    }

    /// Subagent `id`'s file; Codex's only when its first line says it is this conversation's.
    pub fn sub(&self, id: &str) -> Result<Opened, Refused> {
        if !self.codex() {
            return place::subagent_at(&self.main.real, self.path(id).ok_or(Refused::Gone)?);
        }
        let opened = place::thread(&self.main.real, id, &self.source.named)?;
        let head = lines::one_at(&opened.file, 0, self.budget).and_then(|l| serde_json::from_slice::<serde_json::Value>(&l).ok()).unwrap_or_default();
        let p = &head["payload"];
        let of = [&p["session_id"], &p["parent_thread_id"], &p["source"]["subagent"]["thread_spawn"]["parent_thread_id"]];
        if of.iter().any(|v| **v == self.source.session) { Ok(opened) } else { Err(Refused::Outside) }
    }

    /// What subagent `id` is called; `known`: as the main agent's lines called it. One begun in another time than the
    /// project's was given its name there, and goes by its ID.
    pub fn name(&self, id: &str, known: Option<&String>) -> String {
        let begun = if self.codex() { place::made_at(id).map(|at| at - self.source.clock) } else {
            self.sub(id).ok().and_then(|o| self.says_when(&o))
        };
        let noted = if !self.source.sees(begun.unwrap_or(0)) { None } else if self.codex() { known.map(|n| excerpt(n, 60)) } else { self.path(id).and_then(|path| place::subagent_name(&self.main.real, path)) };
        noted.unwrap_or_else(|| id.to_string())
    }

    /// When the file's first line was written.
    fn says_when(&self, opened: &Opened) -> Option<i64> {
        lines::one_at(&opened.file, 0, self.budget).and_then(|line| lines::time_of(&line)).map(|at| at - self.source.clock)
    }

    /// The subagents Codex's lines before `until` name, those lines alone read as JSON; and whether all were looked at.
    /// Claude Code's are known by their files.
    pub(super) fn named(&self, until: u64) -> io::Result<(BTreeMap<String, String>, bool)> {
        let mut children = BTreeMap::new();
        if !self.codex() || until == 0 {
            return Ok((children, true));
        }
        let budget = Budget::new(u64::MAX, NAMED);
        let mut parser = self.parser(&self.main.file, false, "", 0);
        let mut lines = Lines::new(&self.main.file, 0, Some(until))?;
        while let Some(line) = lines.next(&budget)? {
            for said in line.bytes.filter(|raw| codex::names_sub(raw)).and_then(|raw| parser.line(raw).ok()).unwrap_or_default() {
                if let Said::Child { id, name } = said {
                    children.insert(id, name);
                }
            }
        }
        Ok((children, !lines.cut))
    }

    /// Subagent `id`'s file from byte `read` on, `within`: the turn its lines before are of; and whether all was read.
    fn of_sub(&self, id: &str, opened: &Opened, read: u64, within: String, until: Option<u64>, children: &mut BTreeMap<String, String>) -> io::Result<(Sub, bool)> {
        let of = |byte, own: &str| Part { byte, turn: Turn { own: own.to_string(), ..Turn::default() } };
        let mut parts: Vec<Part> = Vec::new();
        let done = self.each(&opened.file, true, &within, read, until, |byte, said| {
            for one in said {
                match one {
                    Said::Turn(own) => if parts.last().is_none_or(|p| p.turn.own != own) {
                        parts.push(of(byte, &own));
                    },
                    Said::Item(item) if self.source.sees(item.at) => {
                        if parts.is_empty() {
                            parts.push(of(byte, &within));
                        }
                        if let Some(p) = parts.last_mut() {
                            p.turn.count(&item);
                        }
                    }
                    Said::Child { id, name } => { children.insert(id, name); }
                    _ => {}
                }
            }
            true
        })?;
        Ok((Sub { id: id.to_string(), end: done.end, within, parts }, done.whole))
    }

    /// Every subagent's name: those the main agent's lines named, those of its folder, those already read, and those
    /// they started, each given to `take` once, which may name more; false where the budget ended first.
    pub fn each_sub(&self, read: &Places, children: &mut BTreeMap<String, String>, mut take: impl FnMut(&str, &mut BTreeMap<String, String>)) -> bool {
        let mut wait: BTreeSet<String> = read.keys().filter(|id| !id.is_empty()).cloned().chain(children.keys().cloned()).collect();
        if !self.codex() {
            wait.extend(self.files().keys().cloned());
        }
        let mut seen = wait.clone();
        while !self.budget.spent() && let Some(id) = wait.pop_first() {
            take(&id, children);
            wait.extend(children.keys().filter(|c| seen.insert((*c).clone())).cloned());
        }
        wait.is_empty()
    }

    /// The subagents' files that grew past what was read of them, and whether all of that was read.
    pub(super) fn subs(&self, since: &Since, children: &mut BTreeMap<String, String>) -> (Vec<Sub>, bool) {
        let (mut subs, mut whole) = (Vec::new(), true);
        let all = self.each_sub(&since.places, children, |id, children| {
            let until = (!since.until.is_empty()).then(|| since.until.get(id).copied().unwrap_or(0));
            let Ok(opened) = self.sub(id) else { return };              // not there yet, or no more
            let len = opened.meta.len();
            let known = since.places.get(id).copied().unwrap_or(0);
            // one shorter than what was read of it is another: from its start
            let at = if known <= len { known } else { 0 };
            if len.min(until.unwrap_or(u64::MAX)) <= at || (since.from > 0 && self.written_at(&opened) < since.from) {
                if at < known {
                    subs.push(Sub { id: id.to_string(), ..Sub::default() });
                }
                return;
            }
            let within = since.within.get(id).filter(|_| at > 0).cloned().unwrap_or_default();
            if let Ok((sub, done)) = self.of_sub(id, &opened, at, within, until, children) {
                subs.push(sub);
                whole &= done;
            }
        });
        (subs, whole && all)
    }

    /// What the subagents did for each new turn counts as the turn's.
    pub(super) fn join(&self, main: &mut Main, subs: &[Sub]) {
        for s in subs {
            let mut name = None;
            for p in s.parts.iter().filter(|p| p.turn.items > 0) {
                if let Some(t) = main.turns.iter_mut().find(|t| t.own == p.turn.own) {
                    t.join(&p.turn, &s.id, name.get_or_insert_with(|| self.name(&s.id, main.children.get(&s.id))));
                }
            }
        }
    }
}
