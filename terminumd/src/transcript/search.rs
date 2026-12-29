// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A search across conversations (`terminum-boss.md` AC-330), with no index: each file read backwards, a part at a
//! time, always the one whose unread end is the newest, so a search cut short is whole down to a time it can name.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::lines::{self, time_of, Budget, Lines, PART, STEP_BACK};
use super::matcher::Matcher;
use super::place::{self, Opened, Refused};
use super::rows::Place;
use super::turns::{Conversation, Source};
use super::{Kind, Said};

/// What a Codex line that names a subagent says, and how near its beginning.
const CHILD: &[u8] = b"SubAgentActivity";
const HEAD: usize = 600;
/// Within how much of a file's beginning a line says when it began.
const FIRST: u64 = 1 << 16;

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
    /// of each prompt that matches its source and its time: the same may be kept where it was typed
    pub prompts: Vec<(usize, i64)>,
    /// the sources the budget left unread, or half read
    pub unread: BTreeMap<usize, Unread>,
    pub refused: BTreeMap<usize, Refused>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unread {
    /// nothing newer than this is unread
    pub back_to: i64,
    /// the oldest line read, where any was: what is unread is older, but for lines written late
    pub read: Option<i64>,
}

/// A file being read backwards, opened for each part of it: a project's files are more than a process may hold open.
struct Back {
    of: usize,
    sub: String,
    /// where it really lies, judged once
    real: PathBuf,
    /// its subagent's name, once a row needs it
    who: Option<String>,
    /// its lines from this byte on are read, or none of those asked for; 0: done
    end: u64,
    /// no unread line is newer
    newest: i64,
    /// the oldest line read
    read: Option<i64>,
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

/// Whether every line of `file` is newer than `at` (by its own clock), as its first lines say.
fn begins_after(file: &File, at: i64, budget: &Budget) -> io::Result<bool> {
    let mut lines = Lines::new(file.try_clone()?, 0, Some(FIRST))?;
    while let Some(line) = lines.next(budget)? {
        if let Some(t) = line.bytes.and_then(time_of) {
            return Ok(t > at.saturating_add(STEP_BACK));
        }
    }
    Ok(false)
}

impl Search<'_> {
    fn all(&mut self, sources: &[Source]) -> io::Result<()> {
        let mut known: BTreeSet<(usize, String)> = BTreeSet::new();
        for (of, source) in sources.iter().enumerate() {
            match Conversation::open(source, self.budget) {
                Ok(c) => {
                    let (real, codex) = (c.main.real.clone(), c.codex());
                    self.file(source, of, "", c.main)?;
                    for (id, path) in if codex { Vec::new() } else { place::subagents(&real) } {
                        if let Ok(opened) = place::subagent_at(&real, &path) {
                            self.file(source, of, &id, opened)?;
                        }
                    }
                }
                Err(e) => { self.found.refused.insert(of, e); }
            }
        }
        while !self.budget.spent() && let Some(i) = (0..self.files.len()).filter(|i| self.files[*i].end > 0).max_by_key(|i| self.files[*i].newest) {
            let of = self.files[i].of;
            let c = match Conversation::open(&sources[of], self.budget) {
                Ok(c) => c,
                Err(e) => {                                  // gone since it was looked at
                    self.files.retain(|b| b.of != of);
                    self.found.refused.insert(of, e);
                    continue;
                }
            };
            for (id, name) in self.part(&c, i)? {
                if known.insert((of, id.clone())) && let Ok(opened) = c.sub(&id) {
                    self.file(&sources[of], of, &id, opened)?;
                    if let Some(b) = self.files.last_mut().filter(|b| b.sub == id) {
                        b.who = Some(c.name(&id, Some(&name)));
                    }
                }
            }
        }
        for b in self.files.iter().filter(|b| b.end > 0) {
            let u = self.found.unread.entry(b.of).or_insert(Unread { back_to: b.newest, read: b.read });
            (u.back_to, u.read) = (u.back_to.max(b.newest), u.read.max(b.read));
        }
        self.found.hits.sort_by(newest_first);
        self.found.hits.truncate(self.query.most + 1);
        Ok(())
    }

    /// A file of `source`'s, the main one or its subagent `sub`'s, is to be read from what is asked for on.
    fn file(&mut self, source: &Source, of: usize, sub: &str, opened: Opened) -> io::Result<()> {
        let (mut end, mut newest) = (opened.meta.len(), place::written_at(&opened.meta) - source.clock);
        if newest < self.query.since {
            return Ok(());
        }
        if let Some((at, _)) = &self.query.before && *at < newest {
            if begins_after(&opened.file, at + source.clock, self.budget)? {
                return Ok(());
            }
            end = lines::end_at(&opened.file, end, at + source.clock, self.budget)?;
            newest = newest.min(at.saturating_add(STEP_BACK));
        }
        self.files.push(Back { of, sub: sub.into(), real: opened.real, who: sub.is_empty().then(String::new), end, newest, read: None });
        Ok(())
    }

    /// Reads the last unread part of file `i`: its matches are kept, the subagents it names answered.
    fn part(&mut self, c: &Conversation, i: usize) -> io::Result<Vec<(String, String)>> {
        let b = &mut self.files[i];
        let file = if b.sub.is_empty() { Some(c.main.file.try_clone()?) } else { place::open(&b.real, |real| real == b.real).ok().map(|o| o.file) };
        let Some(file) = file else {
            b.end = 0;                                       // a subagent's, removed since
            return Ok(Vec::new());
        };
        let from = lines::before(&file, b.end, PART, self.budget)?;
        let mut parser = c.parser(&file, !b.sub.is_empty(), "", from);
        let mut lines = Lines::new(file, from, Some(b.end))?;
        let (mut oldest, mut children, mut kept, mut prompts) = (None, Vec::new(), Vec::new(), Vec::new());
        while let Some(line) = lines.next(self.budget)? {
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
                        if !asked || !c.source.sees(item.at) {
                            continue;
                        }
                        let Some(lines) = self.matcher.line(&item.shown()) else { continue };
                        if item.kind == Kind::Prompt {
                            prompts.push((b.of, item.at));
                        }
                        if self.query.takes(item.at, &id) {
                            let who = b.who.get_or_insert_with(|| c.name(&b.sub, None)).clone();
                            kept.push(Hit { of: b.of, id, at: item.at, who, kind: item.kind, tool: item.tool, error: item.error, lines });
                        }
                    }
                    Said::Child { id, name } => children.push((id, name)),
                    _ => {}
                }
            }
        }
        if lines.cut {
            return Ok(children);                             // half read is not read: another call reads it whole
        }
        b.end = from;
        b.read = oldest.into_iter().chain(b.read).min();
        b.newest = b.newest.min(oldest.map_or(i64::MAX, |t| t.saturating_add(STEP_BACK)));
        if b.newest < self.query.since {
            b.end = 0;                                       // what is left is older than what is asked for
        }
        self.found.count += kept.len();
        self.found.prompts.append(&mut prompts);
        self.found.hits.append(&mut kept);
        if self.found.hits.len() > self.query.most * 4 {
            self.found.hits.sort_by(newest_first);
            self.found.hits.truncate(self.query.most + 1);   // one more than is given: whether there are more
        }
        Ok(children)
    }
}
