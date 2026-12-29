// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A conversation's turns since a place (`terminum-boss.md` AC-330 "The cursor"): its main file from that byte on, its
//! subagents' files where they grew, each item judged by its own time, so a session that moved shows only its time in
//! the project. What is kept of a turn is what a list says of it; a turn is named by the byte its first line begins at.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::lines::{self, Budget, Lines};
use super::{excerpt, place, Item, Kind, Parser, Said};
use crate::files::{self, Opened, Refused};

/// The characters of a prompt and of a turn's last words that a list gives.
const PROMPT: usize = 200;
const WORDS: usize = 300;

/// A conversation to read, as terminumd's store knows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Source {
    /// its number in terminumd's store: what its turns' and items' IDs begin with
    pub number: i64,
    pub agent: String,
    /// the conversation's ID
    pub session: String,
    /// where its hooks said its transcript lies
    pub path: String,
    /// when it was the project's own: [from, to) in unix ms
    pub spans: Vec<(i64, i64)>,
    /// the agents' folders of their own that the pool's commands name (`place::named_in`)
    pub named: Vec<String>,
    /// how far the clock its lines go by is before terminumd's, ms: said where it is read (`ask::Request`)
    #[serde(default)]
    pub clock: i64,
}

impl Source {
    /// Whether what happened `at` is the project's to read; a line with no time only where all is.
    pub fn sees(&self, at: i64) -> bool {
        self.spans.iter().any(|(from, to)| (*from..*to).contains(&at) && (at != 0 || *to == i64::MAX))
    }
}

/// How far each file was read, by its name: "" the main one, else a subagent's.
pub type Places = BTreeMap<String, u64>;

/// Which turns are asked for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Since {
    pub places: Places,
    /// of each subagent's file, the turn its lines before that place are of
    pub within: BTreeMap<String, String>,
    /// the last ended turn read, where the places are a cursor's: the byte it begins at, its ID
    pub turn: Option<(u64, String)>,
    /// give a turn read before once more when it was added to
    pub again: bool,
    /// where each file ends for this reading; none where empty
    pub until: Places,
    /// only turns that begin at this time or later
    pub from: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// the byte its first line begins at
    pub byte: u64,
    /// the ID its agent's hooks give it
    pub own: String,
    pub at: i64,
    pub last_at: i64,
    /// how long it ran, where its agent says
    pub ms: Option<i64>,
    pub prompt: String,
    /// its first prompt was no one's: the agent's program wrote it
    pub by_itself: bool,
    /// its last words: the main agent's last answer
    pub words: String,
    pub calls: u32,
    pub errors: u32,
    /// the names of the subagents that worked in it, by their IDs
    pub subagents: BTreeMap<String, String>,
    pub items: u32,
    pub ended: bool,
    pub cut: bool,
    /// it was read before, and this is what was added since: how many items, whose counts alone it gives
    pub added: u32,
    /// where the turn added to begins was not found: `byte` says nothing
    pub unplaced: bool,
}

impl Turn {
    /// `item` is one of its own, whatever it says.
    fn count(&mut self, item: &Item) {
        if self.items == 0 {
            self.at = item.at;
        }
        self.items += 1;
        self.last_at = self.last_at.max(item.at);
        self.ended = false;
        self.calls += u32::from(item.kind == Kind::ToolCall);
        self.errors += u32::from(item.kind == Kind::ToolResult && item.error);
    }

    /// As `count`, its words kept as they were written: `shown` before they leave.
    pub(super) fn take(&mut self, item: Item) {
        self.count(&item);
        match item.kind {
            Kind::Prompt if self.prompt.is_empty() => (self.prompt, self.by_itself) = (item.text, item.own),
            Kind::Answer => self.words = item.text,
            _ => {}
        }
    }

    /// Its words as a list gives them: redacted, and cut.
    pub(super) fn shown(&mut self) {
        (self.prompt, self.words) = (excerpt(&self.prompt, PROMPT), excerpt(&self.words, WORDS));
    }

    /// What subagent `id` did for it counts as its own.
    pub(super) fn join(&mut self, part: &Turn, id: &str, name: &str) {
        (self.calls, self.errors, self.items) = (self.calls + part.calls, self.errors + part.errors, self.items + part.items);
        self.subagents.insert(id.to_string(), name.to_string());
    }
}

/// The answer to `Since`.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Turns {
    /// the turn the cursor stood at is no longer there: read from the oldest one kept
    pub lost: bool,
    /// the budget ended before the files did: there may be more
    pub partial: bool,
    /// turns read before, each with what was added to it since; the first `again_given` are given
    pub again: Vec<Turn>,
    pub again_given: usize,
    pub turns: Vec<Turn>,
    /// the first of `turns` that are given, the others only counted
    pub given: usize,
    /// the cursor once those are given: before a turn still running
    pub places: Places,
    pub within: BTreeMap<String, String>,
    pub turn: Option<(u64, String)>,
    /// where the files end for a reading that gives the same once more
    pub until: Places,
    /// lines no one could read: broken, or longer than what is read
    pub unread: u32,
    /// it holds more than is the project's to read
    pub hidden: bool,
    /// where turns are only counted (`most` 0): the last words of the last ended turn, read before or not, and when they
    /// were said
    pub words: String,
    pub words_at: i64,
}

/// A conversation's files.
pub struct Conversation<'a> {
    pub source: Source,
    pub main: Opened,
    pub budget: &'a Budget,
    /// Claude Code's subagents' files, once looked for
    subs: OnceCell<BTreeMap<String, PathBuf>>,
}

/// What `each` read of a file.
pub struct Read {
    pub end: u64,
    /// lines no one could read
    pub unread: u32,
    /// false: the budget ended first
    pub whole: bool,
}

/// A part of a subagent's file that worked for one turn of the main agent.
#[derive(Default)]
pub(super) struct Part {
    byte: u64,
    pub turn: Turn,
}

#[derive(Default)]
pub(super) struct Main {
    /// items before the first turn begins: of the turn read last
    pub lead: Turn,
    pub turns: Vec<Turn>,
    pub end: u64,
    whole: bool,
    unread: u32,
    hidden: bool,
    pub children: BTreeMap<String, String>,
}

pub(super) struct Sub {
    pub id: String,
    end: u64,
    /// the turn its lines before those are of
    within: String,
    pub parts: Vec<Part>,
}

/// How much is read back at a time for a turn's beginning.
pub(super) const BACK: u64 = 4 << 20;

impl<'a> Conversation<'a> {
    pub fn open(source: &Source, budget: &'a Budget) -> Result<Conversation<'a>, Refused> {
        let main = place::transcript(&source.agent, &source.path, &source.session, &source.named)?;
        Ok(Conversation { source: source.clone(), main, budget, subs: OnceCell::new() })
    }

    /// Claude Code's subagents' files by their IDs.
    fn files(&self) -> &BTreeMap<String, PathBuf> {
        self.subs.get_or_init(|| place::subagents(&self.main.real).into_iter().collect())
    }

    fn path(&self, id: &str) -> Option<&Path> {
        self.files().get(id).map(PathBuf::as_path)
    }

    /// When a file of its was last written, by terminumd's clock.
    pub(super) fn written_at(&self, file: &Opened) -> i64 {
        files::written_at(&file.meta) - self.source.clock
    }

    pub fn codex(&self) -> bool {
        self.source.agent == "codex"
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

    /// What subagent `id` is called; `known`: as the main agent's lines called it.
    pub fn name(&self, id: &str, known: Option<&String>) -> String {
        let noted = if self.codex() { known.map(|n| excerpt(n, 60)) } else { self.path(id).and_then(|path| place::subagent_name(&self.main.real, path)) };
        noted.unwrap_or_else(|| id.to_string())
    }

    /// What reads `file`'s lines from byte `at` on (`turn`: the turn the lines before belong to).
    pub(super) fn parser(&self, file: &File, sub: bool, turn: &str, at: u64) -> Parser {
        let mut parser = Parser::new(&self.source.agent, self.source.clock, sub, turn);
        if sub && at > 0 && let Some(head) = lines::one_at(file, 0, self.budget) {
            let _ = parser.line(&head);                   // where its parent's copied lines end
        }
        parser
    }

    /// What the line of `file` that begins at `byte` says.
    pub(super) fn says_at(&self, file: &File, sub: bool, byte: u64, budget: &Budget) -> Option<Vec<Said>> {
        self.parser(file, sub, "", byte).line(&lines::one_at(file, byte, budget)?).ok()
    }

    /// Each whole line of a file from `at` on, with what it says, until `take` says stop or the budget ends.
    pub fn each(&self, file: &File, sub: bool, turn: &str, at: u64, until: Option<u64>, mut take: impl FnMut(u64, Vec<Said>) -> bool) -> io::Result<Read> {
        let mut parser = self.parser(file, sub, turn, at);
        let (mut lines, mut unread) = (Lines::new(file, at, until)?, 0);
        while let Some(line) = lines.next(self.budget)? {
            let at = line.at;
            let said = match line.bytes {
                Some(b) if b.iter().all(u8::is_ascii_whitespace) => Ok(Vec::new()),
                Some(b) => parser.line(b).map_err(drop),
                None => Err(()),
            };
            match said {
                Ok(said) => if !take(at, said) { return Ok(Read { end: at, unread, whole: true }) },
                Err(()) => unread += 1,
            }
        }
        Ok(Read { end: lines.at, unread, whole: !lines.cut })
    }

    fn main(&self, from: u64, until: Option<u64>, turn: &str) -> io::Result<Main> {
        let mut m = Main { lead: Turn { own: turn.to_string(), ..Turn::default() }, ..Main::default() };
        // a turn that began and holds nothing yet, as between two writes: the next reading's
        let mut bare = None;
        let read = self.each(&self.main.file, false, turn, from, until, |byte, said| {
            for one in said {
                bare = if matches!(one, Said::Turn(_)) { Some(byte) } else if matches!(one, Said::Child { .. }) { bare } else { None };
                match one {
                    Said::Turn(own) => m.turns.push(Turn { byte, own, ..Turn::default() }),
                    Said::Item(item) if self.source.sees(item.at) => {
                        if m.turns.is_empty() && m.lead.items == 0 {
                            m.lead.byte = byte;
                        }
                        m.turns.last_mut().unwrap_or(&mut m.lead).take(item);
                    }
                    Said::Item(_) => m.hidden = true,
                    Said::End { cut, ms } => {
                        let t = m.turns.last_mut().unwrap_or(&mut m.lead);
                        (t.ended, t.cut, t.ms) = (true, cut, ms.or(t.ms));
                    }
                    Said::NoTurn => {
                        m.turns.pop_if(|t| t.items <= 1);
                    }
                    Said::Child { id, name } => { m.children.insert(id, name); }
                }
            }
            true
        })?;
        m.turns.retain(|t| t.items > 0);
        (m.end, m.unread, m.whole) = (bare.unwrap_or(read.end), read.unread, read.whole);
        Ok(m)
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
    fn subs(&self, since: &Since, children: &mut BTreeMap<String, String>) -> (Vec<Sub>, bool) {
        let (mut subs, mut whole) = (Vec::new(), true);
        let all = self.each_sub(&since.places, children, |id, children| {
            let until = (!since.until.is_empty()).then(|| since.until.get(id).copied().unwrap_or(0));
            let Ok(opened) = self.sub(id) else { return };              // not there yet, or no more
            let len = opened.meta.len();
            // one shorter than what was read of it is another: from its start
            let at = since.places.get(id).copied().filter(|at| *at <= len).unwrap_or(0);
            if len.min(until.unwrap_or(u64::MAX)) <= at || (since.from > 0 && self.written_at(&opened) < since.from) {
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
    fn join(&self, main: &mut Main, subs: &[Sub]) {
        for s in subs {
            let mut name = None;
            for p in s.parts.iter().filter(|p| p.turn.items > 0) {
                if let Some(t) = main.turns.iter_mut().find(|t| t.own == p.turn.own) {
                    t.join(&p.turn, &s.id, name.get_or_insert_with(|| self.name(&s.id, main.children.get(&s.id))));
                }
            }
        }
    }

    /// Whether the turn a cursor stands at is still where it was.
    fn stands(&self, (byte, own): &(u64, String)) -> bool {
        self.says_at(&self.main.file, false, *byte, self.budget).is_some_and(|said| own.is_empty() || said.contains(&Said::Turn(own.clone())))
    }

    /// The turns `since` asks for, the first `most` of them given. `running`: the turn its agent's hooks say is at
    /// work, "" where they do not name it; the last turn alone may be running, whatever its lines say.
    pub fn turns(&self, since: &Since, most: usize, running: Option<&str>) -> io::Result<Turns> {
        // another conversation of the call's took all it may read: this one's is the next call's
        let mut out = Turns { partial: self.budget.spent(), ..Turns::default() };
        let mut since = since.clone();
        let read = |s: &Since| s.places.get("").copied().unwrap_or(0);
        if since.turn.as_ref().is_some_and(|t| !self.stands(t)) || self.main.meta.len() < read(&since) {
            out.lost = true;
            since = Since { from: since.from, again: since.again, ..Since::default() };
        }
        let last_read = since.turn.as_ref().map_or("", |t| t.1.as_str()).to_string();
        // turns from a time on: none of the lines before it is read, but Codex's, which name its subagents
        let start = if since.from > 0 && !self.codex() {
            lines::begin_at(&self.main.file, (0, self.main.meta.len()), since.from.saturating_add(self.source.clock), self.budget)?
        } else {
            read(&since)
        };
        let mut main = self.main(start, since.until.get("").copied(), &last_read)?;
        (out.unread, out.hidden) = (main.unread, main.hidden);
        if since.turn.is_none() && start == read(&since) && main.lead.items > 0 {
            main.turns.insert(0, std::mem::take(&mut main.lead));   // the file begins in the middle of a turn
        }
        // the budget ended in the last turn: with others before it, it is the next reading's; alone, what is read of it
        // is given, and its rest is "added to"
        let half = !main.whole && main.turns.len() > 1;
        if half && let Some(t) = main.turns.pop() {
            main.end = t.byte;
        }
        if let Some((last, before)) = main.turns.split_last_mut() {
            before.iter_mut().for_each(|t| t.ended = true);
            last.ended = half || match running {
                Some("") => last.ended,
                Some(turn) => turn != last.own,
                None => true,
            };
        }
        let (subs, whole) = self.subs(&since, &mut main.children);
        self.join(&mut main, &subs);
        if since.again {
            out.again = self.added_to(&mut main, &subs);
            for t in out.again.iter_mut().take(most) {
                if out.again_given > 0 && self.budget.spent() {
                    break;                                   // the next call's; the first is given as far as it is known
                }
                self.begun(t, since.turn.as_ref())?;
                out.again_given += 1;
            }
        }
        let wait = &out.again[out.again_given..];
        main.turns.retain(|t| t.at >= since.from);
        out.given = if wait.is_empty() { main.turns.len().min(most - out.again_given) } else { 0 };
        let passed = main.turns[..out.given].iter().take_while(|t| t.ended).count();
        (out.places, out.within) = read_to(&since, &main, &subs, passed, wait);
        out.until = read_to(&since, &main, &subs, out.given, wait).0;
        // the same turn still running, longer than a call reads: another call reads no more
        out.partial |= !(main.whole && whole) && (most == 0 || out.places.iter().any(|(id, at)| *at != since.places.get(id).copied().unwrap_or(0)));
        if most == 0 {
            (out.words, out.words_at) = self.last_words(&main, since.turn.as_ref())?;
        }
        out.turn = main.turns[..passed].last().map(|t| (t.byte, t.own.clone())).or(since.turn);
        for (i, t) in main.turns.iter_mut().enumerate() {
            if i < out.given {
                t.shown();
            } else {
                (t.prompt, t.words, t.subagents) = Default::default();
            }
        }
        out.turns = main.turns;
        Ok(out)
    }
}

/// How far each file is read once the first `n` new turns are given and `wait` is not: before what is of a later one. And
/// of each subagent's, the turn its lines before are of.
fn read_to(since: &Since, main: &Main, subs: &[Sub], n: usize, wait: &[Turn]) -> (Places, BTreeMap<String, String>) {
    let (mut places, mut within) = (since.places.clone(), since.within.clone());
    if wait.is_empty() {
        places.insert(String::new(), main.turns.get(n).map_or(main.end, |t| t.byte));
    }
    for id in main.children.keys() {
        places.entry(id.clone()).or_default();                      // known from here on, whoever's turn it grows in
    }
    for s in subs {
        let later = |p: &Part| p.turn.items > 0 && main.turns[n..].iter().chain(wait).any(|t| t.own == p.turn.own);
        let stop = s.parts.iter().position(later);
        places.insert(s.id.clone(), stop.map_or(s.end, |i| s.parts[i].byte));
        let before = s.parts[..stop.unwrap_or(s.parts.len())].last().map_or(&s.within, |p| &p.turn.own);
        within.insert(s.id.clone(), before.clone());
    }
    (places, within)
}
