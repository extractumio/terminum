// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A search across conversations (`terminum-boss.md` AC-330), with no index: each file read backwards, a part at a
//! time, always the one whose unread end is the newest, so a search cut short is whole down to a time it can name.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::codex::names_sub;
use super::lines::{self, time_of, Budget, Lines, PART, STEP_BACK};
use super::matcher::Matcher;
use super::place;
use super::rows::Place;
use super::turns::{Conversation, Source};
use super::{Kind, Said};
use crate::files::{open_judged, written_at, Opened, Refused};

/// How long a subagent of Codex's, which its parent's lines alone name, may go on after they did.
const OUTLIVES: i64 = 86_400_000;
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
    /// Whether rows of this kind are asked for.
    pub fn wants(&self, kind: Kind) -> bool {
        self.kinds.is_empty() || self.kinds.contains(&kind)
    }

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
    /// of each prompt that matches its source, its time and its beginning: the same may be kept where it was typed
    pub prompts: Vec<(usize, i64, String)>,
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
    /// where it really lies, judged once, and which file that was
    real: PathBuf,
    ino: (u64, u64),
    /// its subagent's name, once a row needs it
    who: Option<String>,
    /// its lines from this byte on are read, or none of those asked for; 0: done
    end: u64,
    /// no unread line is newer
    newest: i64,
    /// the oldest line read
    read: Option<i64>,
    /// how far back its lines are asked for
    since: i64,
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

/// The beginning of a prompt, redacted already, that says whether two are one: its words, whatever is between them.
pub fn head(text: &str) -> String {
    let mut out = String::new();
    for word in text.split_whitespace() {
        out.push_str(word);
        if out.len() > 400 {
            break;                                           // a hundred characters, whatever they are
        }
        out.push(' ');
    }
    super::cut(&out, 100)
}

pub fn newest_first(a: &Hit, b: &Hit) -> std::cmp::Ordering {
    b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id))
}

/// Whether every line of `file` is newer than `at` (by its own clock), as its first lines say.
fn begins_after(file: &File, at: i64, budget: &Budget) -> io::Result<bool> {
    Ok(Lines::new(file, 0, Some(FIRST))?.time(budget)?.is_some_and(|t| t > at.saturating_add(STEP_BACK)))
}

impl Search<'_> {
    fn all(&mut self, sources: &[Source]) -> io::Result<()> {
        let mut known: BTreeSet<(usize, String)> = BTreeSet::new();
        for (of, source) in sources.iter().enumerate() {
            match Conversation::open(source, self.budget) {
                Ok(c) => {
                    let (real, codex) = (c.main.real.clone(), c.codex());
                    let since = self.query.since.saturating_sub(if codex { OUTLIVES } else { 0 });
                    self.file(source, of, "", Some(String::new()), since, c.main)?;
                    for (id, path) in if codex { Vec::new() } else { place::subagents(&real) } {
                        if let Ok(opened) = place::subagent_at(&real, &path) {
                            self.file(source, of, &id, None, self.query.since, opened)?;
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
                    self.file(&sources[of], of, &id, Some(c.name(&id, Some(&name))), self.query.since, opened)?;
                }
            }
        }
        for b in std::mem::take(&mut self.files).into_iter().filter(|b| b.end > 0) {
            self.unread(b.of, Unread { back_to: b.newest, read: b.read });
        }
        self.found.hits.sort_by(newest_first);
        self.found.hits.truncate(self.query.most + 1);
        Ok(())
    }

    /// Of source `of` some is left unread: with what is of its other files.
    fn unread(&mut self, of: usize, left: Unread) {
        let u = self.found.unread.entry(of).or_insert(left.clone());
        (u.back_to, u.read) = (u.back_to.max(left.back_to), u.read.max(left.read));
    }

    /// A file of `source`'s, the main one or its subagent `sub`'s, called `who`, is to be read back to `since`.
    fn file(&mut self, source: &Source, of: usize, sub: &str, who: Option<String>, since: i64, opened: Opened) -> io::Result<()> {
        let (mut end, mut newest) = (opened.meta.len(), written_at(&opened.meta) - source.clock);
        if newest < since {
            return Ok(());
        }
        if let Some((at, _)) = &self.query.before && *at < newest {
            if begins_after(&opened.file, at.saturating_add(source.clock), self.budget)? {
                return Ok(());
            }
            end = lines::end_at(&opened.file, end, at.saturating_add(source.clock), self.budget)?;
            newest = newest.min(at.saturating_add(STEP_BACK));
        }
        self.files.push(Back { of, sub: sub.into(), real: opened.real, ino: (opened.meta.dev(), opened.meta.ino()), who, end, newest, read: None, since });
        Ok(())
    }

    /// Reads the last unread part of file `i`: its matches are kept, the subagents it names answered.
    fn part(&mut self, c: &Conversation, i: usize) -> io::Result<Vec<(String, String)>> {
        let b = &mut self.files[i];
        let its_own;
        let opened = if b.sub.is_empty() { Some(&c.main) } else {
            its_own = open_judged(&b.real, |real| real == b.real).ok();
            its_own.as_ref()
        };
        // removed since it was looked at, or another in its place: what is left of it is not read by this call
        let Some(Opened { file, .. }) = opened.filter(|o| (o.meta.dev(), o.meta.ino()) == b.ino && o.meta.len() >= b.end) else {
            b.end = 0;
            let (of, left) = (b.of, Unread { back_to: b.newest, read: b.read });
            self.unread(of, left);
            return Ok(Vec::new());
        };
        let from = lines::before(file, b.end, PART, self.budget)?;
        let mut parser = c.parser(file, !b.sub.is_empty(), "", from);
        let mut lines = Lines::new(file, from, Some(b.end))?;
        let (mut oldest, mut children, mut kept, mut prompts) = (None, Vec::new(), Vec::new(), Vec::new());
        while let Some(line) = lines.next(self.budget)? {
            let (byte, Some(raw)) = (line.at, line.bytes) else { continue };
            if oldest.is_none() {
                oldest = time_of(raw).map(|t| t - c.source.clock);   // the first line's: lines are written as time goes
            }
            // read whatever they match: a line that names a subagent, and a subagent's first, which says what it copied
            let needed = c.codex() && (names_sub(raw) || (byte == 0 && !b.sub.is_empty()));
            if !needed && !self.matcher.may(raw) {
                continue;
            }
            for said in parser.line(raw).unwrap_or_default() {
                match said {
                    Said::Item(item) => {
                        if !self.query.wants(item.kind) || !c.source.sees(item.at) || !self.matcher.holds(&item.raw()) {
                            continue;
                        }
                        let text = item.shown();
                        let Some(lines) = self.matcher.line(&text) else { continue };
                        if item.kind == Kind::Prompt {
                            prompts.push((b.of, item.at, head(&text)));
                        }
                        let id = Place { sub: b.sub.clone(), byte, n: item.n }.id(c.source.number);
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
        if b.newest < b.since {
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
