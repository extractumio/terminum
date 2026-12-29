// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A search across conversations (`terminum-boss.md` AC-330), with no index: each file read backwards, a part at a
//! time, always the one whose unread end is the newest, so a search cut short is whole down to a time it can name.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;

use serde::{Deserialize, Serialize};

use super::lines::{self, Budget, Lines};
use super::matcher::Matcher;
use super::place::{self, Refused};
use super::rows::Place;
use super::turns::{Conversation, Source};
use super::{Kind, Said};

/// How much of a file is read at a time.
const PART: u64 = 1 << 20;
/// How far a line's time may lie behind an earlier line's: tools that end side by side.
const STEP_BACK: i64 = 5000;
/// What a Codex line that names a subagent says, and how near its beginning.
const CHILD: &[u8] = b"SubAgentActivity";
const HEAD: usize = 600;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Query {
    pub query: String,
    /// all where empty
    pub kinds: Vec<Kind>,
    pub since: i64,
    /// only what is older: before a time, or also at it, past the row of this name
    pub before: Option<(i64, String)>,
    pub most: usize,
}

impl Query {
    /// Whether a row at `at` named `id` lies before the place asked to go on from.
    pub fn takes(&self, at: i64, id: &str) -> bool {
        at >= self.since && self.before.as_ref().is_none_or(|(t, past)| at < *t || (at == *t && !past.is_empty() && id > past.as_str()))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    /// which of the sources
    pub of: usize,
    /// its item's (`Place::id`)
    pub id: String,
    pub at: i64,
    pub who: String,
    pub kind: Kind,
    pub tool: String,
    pub error: bool,
    pub lines: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Found {
    pub hits: Vec<Hit>,
    pub count: usize,
    /// the sources the budget left unread, or half read
    pub unread: BTreeMap<usize, Unread>,
    pub refused: BTreeMap<usize, Refused>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unread {
    /// nothing newer than this is unread
    pub back_to: i64,
    pub any_read: bool,
}

/// A file being read backwards.
struct Back {
    of: usize,
    sub: String,
    who: String,
    file: File,
    /// its lines from this byte on are read, or none of those asked for; 0: done
    end: u64,
    /// no unread line is newer
    newest: i64,
    read: bool,
}

/// A line's own time, read without its other fields.
fn time_of(line: &[u8]) -> Option<i64> {
    #[derive(Deserialize)]
    struct Stamp {
        timestamp: serde_json::Value,
    }
    serde_json::from_slice::<Stamp>(line).ok().map(|s| super::millis(&s.timestamp)).filter(|t| *t > 0)
}

/// The byte past which every line of `file` is newer than `at` (by its own clock), found by halves.
fn end_at(file: &File, len: u64, at: i64, budget: &Budget) -> io::Result<u64> {
    let (mut low, mut high) = (0, len);
    while high - low > PART {
        let from = lines::before(file, low + (high - low) / 2, PART / 16)?;
        let (mut lines, mut time) = (Lines::new(file.try_clone()?, from, Some(high))?, None);
        while time.is_none() && !budget.spent() && let Some(line) = lines.next()? {
            time = line.bytes.and_then(time_of);
        }
        budget.read(lines.at - from);
        match time {
            Some(t) if t > at.saturating_add(STEP_BACK) && from > low => high = from,
            Some(t) if t <= at.saturating_add(STEP_BACK) && lines.at > low && lines.at < high => low = lines.at,
            _ => break,
        }
    }
    Ok(high)
}

struct Search<'a> {
    query: &'a Query,
    matcher: Matcher,
    budget: &'a Budget,
    found: Found,
    files: Vec<Back>,
}

/// The rows of `sources` that match, newest first, `query.most` at most, and how many there are.
pub fn search(sources: &[Source], query: &Query, budget: &Budget) -> Result<Found, String> {
    let mut s = Search { query, matcher: Matcher::new(&query.query)?, budget, found: Found::default(), files: Vec::new() };
    s.all(sources).map_err(|e| format!("A transcript could not be read: {e}"))?;
    Ok(s.found)
}

pub fn newest_first(a: &Hit, b: &Hit) -> std::cmp::Ordering {
    b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id))
}

impl Search<'_> {
    fn all(&mut self, sources: &[Source]) -> io::Result<()> {
        let mut open = BTreeMap::new();
        let mut known: BTreeSet<(usize, String)> = BTreeSet::new();
        for (of, source) in sources.iter().enumerate() {
            match Conversation::open(source, self.budget) {
                Ok(c) => {
                    self.file(&c, of, "", None)?;
                    for (id, _) in if c.codex() { Vec::new() } else { place::subagents(&c.main.real) } {
                        self.file(&c, of, &id, None)?;
                    }
                    open.insert(of, c);
                }
                Err(e) => { self.found.refused.insert(of, e); }
            }
        }
        while !self.budget.spent() && let Some(i) = (0..self.files.len()).filter(|i| self.files[*i].end > 0).max_by_key(|i| self.files[*i].newest) {
            let of = self.files[i].of;
            for (id, name) in self.part(&open[&of], i)? {
                if known.insert((of, id.clone())) {
                    self.file(&open[&of], of, &id, Some(&name))?;
                }
            }
        }
        for b in self.files.iter().filter(|b| b.end > 0) {
            let u = self.found.unread.entry(b.of).or_insert(Unread { back_to: b.newest, any_read: false });
            (u.back_to, u.any_read) = (u.back_to.max(b.newest), u.any_read || b.read);
        }
        self.found.hits.sort_by(newest_first);
        self.found.hits.truncate(self.query.most + 1);
        Ok(())
    }

    /// Conversation `c`'s main file, or its subagent `sub`'s, to be read from what is asked for on; one gone is none.
    fn file(&mut self, c: &Conversation, of: usize, sub: &str, name: Option<&String>) -> io::Result<()> {
        let (file, meta) = if sub.is_empty() {
            (c.main.file.try_clone()?, c.main.meta.clone())
        } else {
            let Ok(opened) = c.sub(sub) else { return Ok(()) };
            (opened.file, opened.meta)
        };
        let clock = c.source.clock;
        let (mut end, mut newest) = (meta.len(), place::written_at(&meta) - clock);
        if newest < self.query.since {
            return Ok(());
        }
        if let Some((at, _)) = &self.query.before && *at < newest {
            end = end_at(&file, end, at + clock, self.budget)?;
            newest = newest.min(at.saturating_add(STEP_BACK));
        }
        let who = if sub.is_empty() { String::new() } else { c.name(sub, name) };
        self.files.push(Back { of, sub: sub.into(), who, file, end, newest, read: false });
        Ok(())
    }

    /// Reads the last unread part of file `i`: its matches are kept, the subagents it names answered.
    fn part(&mut self, c: &Conversation, i: usize) -> io::Result<Vec<(String, String)>> {
        let b = &mut self.files[i];
        let from = lines::before(&b.file, b.end, PART)?;
        let mut parser = c.parser(&b.file, !b.sub.is_empty(), "", from);
        let mut lines = Lines::new(b.file.try_clone()?, from, Some(b.end))?;
        let (mut oldest, mut children, mut kept) = (None, Vec::new(), Vec::new());
        while let Some(line) = lines.next()? {
            let (byte, Some(raw)) = (line.at, line.bytes) else { continue };
            if oldest.is_none() {
                oldest = time_of(raw).map(|t| t - c.source.clock);   // the first line's: lines are written as time goes
            }
            // a subagent of Codex's is named by its parent's lines alone, whatever they match
            let names = c.codex() && raw[..raw.len().min(HEAD)].windows(CHILD.len()).any(|w| w == CHILD);
            if !names && !self.matcher.may(raw) {
                continue;
            }
            let mut n = 0;
            for said in parser.line(raw).unwrap_or_default() {
                match said {
                    Said::Item(item) => {
                        let id = Place { sub: b.sub.clone(), byte, n }.id(c.source.number);
                        n += 1;
                        let asked = self.query.kinds.is_empty() || self.query.kinds.contains(&item.kind);
                        if asked && c.source.sees(item.at) && self.query.takes(item.at, &id) && let Some(lines) = self.matcher.line(&item.shown()) {
                            kept.push(Hit { of: b.of, id, at: item.at, who: b.who.clone(), kind: item.kind, tool: item.tool, error: item.error, lines });
                        }
                    }
                    Said::Child { id, name } => children.push((id, name)),
                    _ => {}
                }
            }
        }
        self.budget.read(b.end - from);
        (b.end, b.read) = (from, true);
        b.newest = b.newest.min(oldest.map_or(i64::MAX, |t| t.saturating_add(STEP_BACK)));
        if b.newest < self.query.since {
            b.end = 0;                                       // what is left is older than what is asked for
        }
        self.found.count += kept.len();
        self.found.hits.append(&mut kept);
        if self.found.hits.len() > self.query.most * 4 {
            self.found.hits.sort_by(newest_first);
            self.found.hits.truncate(self.query.most + 1);   // one more than is given: whether there are more
        }
        Ok(children)
    }
}
