// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A conversation's turns since a place (`terminum-boss.md` AC-330 "The cursor"): its main file from that byte on, its
//! subagents' files where they grew, each item judged by its own time, so a session that moved shows only its time in
//! the project. What is kept of a turn is what a list says of it; a turn is named by the byte its first line begins at.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;

use serde::{Deserialize, Serialize};

use super::lines::{self, Budget, Lines};
use super::place::{self, Opened, Refused};
use super::{cut, excerpt, Item, Kind, Parser, Said};

/// The characters of a prompt and of a turn's last words that a list gives, and of the last words of all.
const PROMPT: usize = 200;
const WORDS: usize = 300;
const LAST_WORDS: usize = 2000;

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
    /// when it was first heard of, where it ran already then: nobody said whether its file began with a copy of
    /// another's lines, so what is older than that file is not shown, nor, where no one knows its age, than this
    pub heard: Option<i64>,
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
    /// the last ended turn read, where the places are a cursor's: the byte it begins at, its ID
    pub turn: Option<(u64, String)>,
    /// give a turn read before once more when it was added to
    pub again: bool,
    /// nothing of the main file from this byte on
    pub until: Option<u64>,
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
    /// the subagents that worked in it
    pub subagents: BTreeSet<String>,
    pub items: u32,
    pub ended: bool,
    pub cut: bool,
    /// items added since it was read
    pub added: u32,
}

impl Turn {
    fn take(&mut self, item: &Item) {
        if self.items == 0 {
            self.at = item.at;
        }
        self.items += 1;
        self.last_at = self.last_at.max(item.at);
        self.ended = false;
        self.calls += u32::from(item.kind == Kind::ToolCall);
        self.errors += u32::from(item.kind == Kind::ToolResult && item.error);
        match item.kind {
            Kind::Prompt if self.prompt.is_empty() => {
                self.prompt = excerpt(&item.text, PROMPT);
                self.by_itself = item.own;
            }
            Kind::Answer => self.words.clone_from(&item.text),      // redacted and cut once it is known to be the last
            _ => {}
        }
    }
}

/// The answer to `Since`.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Turns {
    /// the turn the cursor stood at is no longer there: read from the oldest one kept
    pub lost: bool,
    /// the budget ended before the files did: there may be more
    pub partial: bool,
    /// turns read before and added to since
    pub again: Vec<Turn>,
    pub turns: Vec<Turn>,
    /// the first of `turns` that are given, the others only counted
    pub given: usize,
    /// the cursor once those are given: before a turn still running
    pub places: Places,
    pub turn: Option<(u64, String)>,
    /// lines no one could read: broken, or longer than what is read
    pub unread: u32,
    /// it holds more than is the project's to read
    pub hidden: bool,
    /// the last words of the last ended turn, new or not, and when they were said
    pub words: String,
    pub words_at: i64,
}

/// A conversation's files.
pub struct Conversation<'a> {
    pub source: Source,
    pub main: Opened,
    pub budget: &'a Budget,
}

/// A part of a subagent's file that worked for one turn of the main agent.
#[derive(Default)]
struct Part {
    byte: u64,
    turn: Turn,
    /// items past the place read to
    fresh: u32,
}

#[derive(Default)]
struct Main {
    /// items before the first turn begins: of the turn read last
    lead: Turn,
    turns: Vec<Turn>,
    end: u64,
    unread: u32,
    hidden: bool,
    children: BTreeMap<String, String>,
}

struct Sub {
    id: String,
    end: u64,
    parts: Vec<Part>,
}

impl<'a> Conversation<'a> {
    pub fn open(source: &Source, budget: &'a Budget) -> Result<Conversation<'a>, Refused> {
        let main = place::transcript(&source.agent, &source.path, &source.session, &source.named)?;
        let mut source = source.clone();
        if let Some(heard) = source.heard {
            let made = place::made_at(&main.meta).map_or(heard, |at| at - source.clock);
            source.spans.iter_mut().for_each(|(from, _)| *from = (*from).max(made));
        }
        Ok(Conversation { source, main, budget })
    }

    pub fn codex(&self) -> bool {
        self.source.agent == "codex"
    }

    /// Subagent `id`'s file; Codex's only when its first line says it is this conversation's.
    pub fn sub(&self, id: &str) -> Result<Opened, Refused> {
        if !self.codex() {
            return place::subagent(&self.main.real, id);
        }
        let opened = place::thread(&self.main.real, id, &self.source.named)?;
        let head = lines::one_at(&opened.file, 0).and_then(|l| serde_json::from_slice::<serde_json::Value>(&l).ok()).unwrap_or_default();
        let p = &head["payload"];
        let of = [&p["session_id"], &p["parent_thread_id"], &p["source"]["subagent"]["thread_spawn"]["parent_thread_id"]];
        if of.iter().any(|v| **v == self.source.session) { Ok(opened) } else { Err(Refused::Outside) }
    }

    /// What subagent `id` is called; `known`: as the main agent's lines called it.
    pub fn name(&self, id: &str, known: Option<&String>) -> String {
        let noted = if self.codex() { known.map(|n| excerpt(n, 60)) } else { place::subagent_name(&self.main.real, id) };
        noted.unwrap_or_else(|| id.to_string())
    }

    /// What reads `file`'s lines from byte `at` on (`turn`: the turn the lines before belong to).
    pub(super) fn parser(&self, file: &File, sub: bool, turn: &str, at: u64) -> Parser {
        let mut parser = Parser::new(&self.source.agent, self.source.clock, sub, turn);
        if sub && at > 0 && let Some(head) = lines::one_at(file, 0) {
            let _ = parser.line(&head);                   // where its parent's copied lines end
        }
        parser
    }

    /// Each whole line of a file from `at` on, with what it says, until `take` says stop or the budget ends; where it
    /// ended, and the lines no one could read.
    pub fn each(&self, file: &File, sub: bool, turn: &str, at: u64, until: Option<u64>, mut take: impl FnMut(u64, Vec<Said>) -> bool) -> io::Result<(u64, u32)> {
        let mut parser = self.parser(file, sub, turn, at);
        let (mut lines, mut unread) = (Lines::new(file.try_clone()?, at, until)?, 0);
        let mut end = at;
        while !self.budget.spent() && let Some(line) = lines.next()? {
            let at = line.at;
            let said = match line.bytes {
                Some(b) if b.iter().all(u8::is_ascii_whitespace) => Ok(Vec::new()),
                Some(b) => parser.line(b).map_err(drop),
                None => Err(()),
            };
            self.budget.read(lines.at - at);
            match said {
                Ok(said) => if !take(at, said) { break },
                Err(()) => unread += 1,
            }
            end = lines.at;
        }
        Ok((end, unread))
    }

    fn main(&self, from: u64, until: Option<u64>, turn: &str) -> io::Result<Main> {
        let mut m = Main { lead: Turn { own: turn.to_string(), ..Turn::default() }, ..Main::default() };
        let (end, unread) = self.each(&self.main.file, false, turn, from, until, |byte, said| {
            for one in said {
                match one {
                    Said::Turn(own) => m.turns.push(Turn { byte, own, ..Turn::default() }),
                    Said::Item(item) if self.source.sees(item.at) => {
                        if m.turns.is_empty() && m.lead.items == 0 {
                            m.lead.byte = byte;
                        }
                        m.turns.last_mut().unwrap_or(&mut m.lead).take(&item);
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
        for t in m.turns.iter_mut().chain([&mut m.lead]) {
            t.words = excerpt(&t.words, LAST_WORDS);
        }
        (m.end, m.unread) = (end, unread);
        Ok(m)
    }

    /// Subagent `id`'s file, all of it: whose turn a line is stands lines before it.
    fn of_sub(&self, id: &str, read: u64, children: &mut BTreeMap<String, String>) -> Option<Sub> {
        let opened = self.sub(id).ok()?;
        let mut parts: Vec<Part> = Vec::new();
        let (end, _) = self.each(&opened.file, true, "", 0, None, |byte, said| {
            for one in said {
                match one {
                    Said::Turn(own) => if parts.last().is_none_or(|p| p.turn.own != own) {
                        parts.push(Part { byte, turn: Turn { own, ..Turn::default() }, ..Part::default() });
                    },
                    Said::Item(item) if self.source.sees(item.at) => {
                        if parts.is_empty() {
                            parts.push(Part { byte, ..Part::default() });
                        }
                        if let Some(p) = parts.last_mut() {
                            p.turn.take(&item);
                            p.fresh += u32::from(byte >= read);
                        }
                    }
                    Said::Child { id, name } => { children.insert(id, name); }
                    _ => {}
                }
            }
            true
        }).ok()?;
        Some(Sub { id: id.to_string(), end, parts })
    }

    /// Every subagent's name: those the main agent's lines named, those of its folder, those already read, and those
    /// they started, each given to `take` once, which may name more.
    pub fn each_sub(&self, read: &Places, children: &mut BTreeMap<String, String>, mut take: impl FnMut(&str, &mut BTreeMap<String, String>)) {
        let mut wait: BTreeSet<String> = read.keys().filter(|id| !id.is_empty()).cloned().chain(children.keys().cloned()).collect();
        if !self.codex() {
            wait.extend(place::subagents(&self.main.real).into_iter().map(|(id, _)| id));
        }
        let mut seen = wait.clone();
        while !self.budget.spent() && let Some(id) = wait.pop_first() {
            take(&id, children);
            wait.extend(children.keys().filter(|c| seen.insert((*c).clone())).cloned());
        }
    }

    /// The subagents' files that grew past what was read of them (`all`: every one).
    fn subs(&self, read: &Places, children: &mut BTreeMap<String, String>, all: bool) -> Vec<Sub> {
        let mut subs = Vec::new();
        self.each_sub(read, children, |id, children| {
            let at = read.get(id).copied().unwrap_or(0);
            if all || at == 0 || self.sub(id).is_ok_and(|f| f.meta.len() > at) {
                subs.extend(self.of_sub(id, at, children));
            }
        });
        subs
    }

    /// What the subagents did for each turn counts as the turn's.
    fn join(&self, turns: &mut [Turn], subs: &[Sub], children: &BTreeMap<String, String>) {
        for s in subs {
            let mut name = None;
            for p in s.parts.iter().filter(|p| p.turn.items > 0) {
                if let Some(t) = turns.iter_mut().find(|t| t.own == p.turn.own) {
                    (t.calls, t.errors, t.items) = (t.calls + p.turn.calls, t.errors + p.turn.errors, t.items + p.turn.items);
                    t.subagents.insert(name.get_or_insert_with(|| self.name(&s.id, children.get(&s.id))).clone());
                }
            }
        }
    }

    /// Whether the turn a cursor stands at is still where it was.
    fn stands(&self, (byte, own): &(u64, String)) -> bool {
        let said = lines::one_at(&self.main.file, *byte).and_then(|l| self.parser(&self.main.file, false, "", *byte).line(&l).ok());
        said.is_some_and(|said| own.is_empty() || said.contains(&Said::Turn(own.clone())))
    }

    /// The turns `since` asks for, the first `most` of them given. `running`: the turn its agent's hooks say is at
    /// work, "" where they do not name it; the last turn alone may be running, whatever its lines say.
    pub fn turns(&self, since: &Since, most: usize, running: Option<&str>) -> io::Result<Turns> {
        let mut out = Turns::default();
        let mut since = since.clone();
        let read = |s: &Since| s.places.get("").copied().unwrap_or(0);
        if since.turn.as_ref().is_some_and(|t| !self.stands(t)) || self.main.meta.len() < read(&since) {
            out.lost = true;
            since = Since { from: since.from, ..Since::default() };
        }
        let last_read = since.turn.as_ref().map_or("", |t| t.1.as_str()).to_string();
        let mut main = self.main(read(&since), since.until, &last_read)?;
        (out.unread, out.hidden) = (main.unread, main.hidden);
        out.partial = self.budget.spent();
        if since.turn.is_none() && main.lead.items > 0 {
            main.turns.insert(0, std::mem::take(&mut main.lead));   // the file begins in the middle of a turn
        }
        if let Some((last, before)) = main.turns.split_last_mut() {
            before.iter_mut().for_each(|t| t.ended = true);
            last.ended = !out.partial && match running {
                Some("") => last.ended,
                Some(turn) => turn != last.own,
                None => true,
            };
        }
        let subs = self.subs(&since.places, &mut main.children, false);
        self.join(&mut main.turns, &subs, &main.children);
        if since.again {
            out.again = self.added_to(&main, &subs, &last_read)?;
        }
        out.partial |= self.budget.spent();
        self.last_words(&mut out, &main, &since)?;
        main.turns.retain(|t| t.at >= since.from);
        out.given = main.turns.len().min(most.saturating_sub(out.again.len()));
        let mut passed = main.turns[..out.given].iter().take_while(|t| t.ended).count();
        if passed == 0 && out.partial && main.turns.len() == 1 && out.given == 1 {
            passed = 1;                                  // a turn longer than one call reads: its rest is "added to"
        }
        let later: BTreeSet<&str> = main.turns[passed..].iter().map(|t| t.own.as_str()).collect();
        out.places = since.places;
        out.places.insert(String::new(), main.turns.get(passed).map_or(main.end, |t| t.byte));
        for id in main.children.keys() {
            out.places.entry(id.clone()).or_default();              // known from here on, whoever's turn it grows in
        }
        for s in &subs {
            out.places.insert(s.id.clone(), s.parts.iter().find(|p| later.contains(p.turn.own.as_str())).map_or(s.end, |p| p.byte));
        }
        out.turn = main.turns[..passed].last().map(|t| (t.byte, t.own.clone())).or(since.turn);
        for (i, t) in main.turns.iter_mut().enumerate() {
            if i < out.given {
                t.words = cut(&t.words, WORDS);
            } else {
                (t.prompt, t.words, t.subagents) = Default::default();
            }
        }
        out.turns = main.turns;
        Ok(out)
    }

    fn last_words(&self, out: &mut Turns, main: &Main, since: &Since) -> io::Result<()> {
        let mut again = Vec::new();
        if !main.turns.iter().any(|t| t.ended) && let Some((byte, own)) = &since.turn {
            again = self.main(*byte, since.places.get("").copied(), "")?.turns;      // nothing new: the one read last
            again.retain(|t| t.own == *own);
        }
        if let Some(t) = main.turns.iter().chain(&again).rfind(|t| t.ended || again.contains(t)) {
            (out.words, out.words_at) = (t.words.clone(), t.last_at);
        }
        Ok(())
    }

    /// The turns read before that got items since, whole, each saying how many.
    fn added_to(&self, main: &Main, subs: &[Sub], last_read: &str) -> io::Result<Vec<Turn>> {
        let mut old: BTreeMap<&str, u32> = BTreeMap::new();
        if main.lead.items > 0 {
            old.insert(last_read, main.lead.items);
        }
        for p in subs.iter().flat_map(|s| &s.parts).filter(|p| p.fresh > 0 && main.turns.iter().all(|t| t.own != p.turn.own)) {
            *old.entry(&p.turn.own).or_default() += p.fresh;
        }
        if old.is_empty() {
            return Ok(Vec::new());
        }
        let mut all = self.main(0, Some(main.turns.first().map_or(main.end, |t| t.byte)), "")?;
        let subs = self.subs(&Places::new(), &mut all.children, true);
        all.turns.retain(|t| old.contains_key(t.own.as_str()));
        self.join(&mut all.turns, &subs, &all.children);
        for t in &mut all.turns {
            (t.ended, t.added, t.words) = (true, old[t.own.as_str()], cut(&t.words, WORDS));
        }
        Ok(all.turns)
    }
}
