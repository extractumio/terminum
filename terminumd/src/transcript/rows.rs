// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! One turn's items as rows, and one item whole (`terminum-boss.md` AC-330). An item is named by its file, the byte
//! its line begins at and its place among that line's items; what a name points at is judged anew by the item's own time.

use std::collections::BTreeMap;
use std::io;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::lines::{self, Budget};
use super::place::{self, Refused};
use super::turns::{Conversation, Places, Read};
use super::{cut, Item, Kind, Said};

/// The characters of a row.
const ROW: usize = 200;

/// Where an item stands: a subagent's file ("" the main one), its line's first byte, its place among the line's items.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Place {
    pub sub: String,
    pub byte: u64,
    pub n: usize,
}

impl Place {
    /// Its item's ID: the conversation's number, the subagent, the byte, the place in the line where not the first.
    pub fn id(&self, number: i64) -> String {
        let sub = if self.sub.is_empty() { String::new() } else { format!("/{}", self.sub) };
        let n = if self.n == 0 { String::new() } else { format!(".{}", self.n) };
        format!("c{number}{sub}@{}{n}", self.byte)
    }

    /// The conversation's number and the place an ID names; a turn's ID is its first item's.
    pub fn of_id(id: &str) -> Option<(i64, Place)> {
        let (whose, at) = id.trim().strip_prefix('c')?.split_once('@')?;
        let (number, sub) = whose.split_once('/').unwrap_or((whose, ""));
        let (byte, n) = at.split_once('.').unwrap_or((at, "0"));
        let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        ([number, byte, n].into_iter().all(plain) && (sub.is_empty() || super::place::is_word(sub)))
            .then_some(())?;
        Some((number.parse().ok()?, Place { sub: sub.into(), byte: byte.parse().ok()?, n: n.parse().ok()? }))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub place: Place,
    pub at: i64,
    /// a subagent's name; "" the main agent
    pub who: String,
    pub kind: Kind,
    pub tool: String,
    pub error: bool,
    pub text: String,
    /// the characters of the whole item
    pub size: usize,
}

/// Which rows of a turn are asked for.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Which {
    /// the byte the turn begins at
    pub turn: u64,
    /// all where empty
    pub kinds: Vec<Kind>,
    /// "main", or a subagent's name or ID
    pub agent: Option<String>,
    pub after: Option<Place>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Rows {
    pub rows: Vec<Row>,
    /// rows after those
    pub more: usize,
    /// what to go on after, where there is more
    pub next: Option<Place>,
    /// the budget ended first: the main agent's rows go on after `next`, some of its subagents' may be left out
    pub partial: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Whole {
    pub at: i64,
    pub who: String,
    pub kind: Kind,
    pub tool: String,
    pub error: bool,
    /// the page asked for
    pub text: String,
    pub size: usize,
}

/// What the texts of the rows given may read, past what the call reads to find them.
const TEXTS: (u64, Duration) = (32 << 20, Duration::from_secs(2));

impl Conversation<'_> {
    /// The turn that begins at `byte`, or that an item there is of in a file that begins in the middle of one, and since
    /// when; none where neither stands.
    fn turn_at(&self, byte: u64) -> Option<(String, i64)> {
        let line = lines::one_at(&self.main.file, byte, self.budget)?;
        let said = self.parser(&self.main.file, false, "", byte).line(&line).ok()?;
        let own = said.iter().find_map(|s| if let Said::Turn(own) = s { Some(own.clone()) } else { None });
        let at = said.iter().find_map(|s| if let Said::Item(item) = s { Some(item.at) } else { None });
        (own.is_some() || at.is_some()).then(|| (own.unwrap_or_default(), at.unwrap_or(0)))
    }

    /// The rows `which` asks for, `most` at most; none where no turn begins there, none of its items may be seen, or the
    /// item to go on after is not there.
    pub fn rows(&self, which: &Which, most: usize) -> io::Result<Option<Rows>> {
        let Some((own, began)) = self.turn_at(which.turn) else { return Ok(None) };
        let after = match &which.after {
            Some(place) => match self.at(place, self.budget) {
                Ok(Some(item)) => Some((item.at, place)),
                _ => return Ok(None),
            },
            None => None,
        };
        // what is given already is not read again, however long the turn; Codex's lines there may name a subagent
        let from = match &after {
            Some((at, _)) if !self.codex() => lines::begin_at(&self.main.file, (which.turn, self.main.meta.len()), *at + self.source.clock, self.budget)?,
            _ => which.turn,
        };
        let mut rows: Vec<Row> = Vec::new();
        let mut children = BTreeMap::new();
        let push = |rows: &mut Vec<Row>, place: Place, who: &str, item: Item| {
            if self.source.sees(item.at) {
                rows.push(Row { place, at: item.at, who: who.to_string(), kind: item.kind, tool: item.tool, error: item.error, text: String::new(), size: 0 });
            }
        };
        let main_only = which.agent.as_deref() == Some("main");
        // one subagent's rows alone need none of the main agent's lines, but Codex's to know it by
        let sub_only = which.agent.is_some() && !main_only && !self.codex();
        let read = if sub_only { Read { end: from, unread: 0, whole: true } } else { self.each(&self.main.file, false, if self.codex() { "" } else { &own }, from, None, |byte, said| {
            let mut n = 0;
            for one in said {
                match one {
                    Said::Turn(_) if byte != which.turn => return false,
                    Said::Item(item) => {
                        push(&mut rows, Place { sub: String::new(), byte, n }, "", item);
                        n += 1;
                    }
                    Said::Child { id, name } => { children.insert(id, name); }
                    _ => {}
                }
            }
            true
        })? };
        let (mut whole, mut failed) = (read.whole, Ok(()));
        if !main_only {
            whole &= self.each_sub(&Places::new(), &mut children, |id, children| {
                let Ok(opened) = self.sub(id) else { return };
                let name = self.name(id, children.get(id));
                // Codex's are read all the same: their lines alone name those they started
                if !self.codex() && (which.agent.as_ref().is_some_and(|a| *a != name && a != id) || place::written_at(&opened.meta) - self.source.clock < began) {
                    return;
                }
                let mut its = false;
                let read = self.each(&opened.file, true, "", 0, None, |byte, said| {
                    let mut n = 0;
                    for one in said {
                        match one {
                            Said::Turn(turn) => its = turn == own,
                            Said::Item(item) => {
                                if its {
                                    push(&mut rows, Place { sub: id.to_string(), byte, n }, &name, item);
                                }
                                n += 1;
                            }
                            Said::Child { id, name } => { children.insert(id, name); }
                            _ => {}
                        }
                    }
                    true
                });
                match read {
                    Ok(read) => whole &= read.whole,
                    Err(e) => failed = Err(e),
                }
            });
        }
        failed?;
        if rows.is_empty() && !sub_only {
            return Ok(None);
        }
        // as time goes; of one moment the main agent's first, each file's in its own order
        rows.sort_by(|a, b| (a.at, &a.place).cmp(&(b.at, &b.place)));
        if let Some(after) = after {
            rows.retain(|r| (r.at, &r.place) > after);
        }
        if let Some(agent) = &which.agent {
            rows.retain(|r| if main_only { r.who.is_empty() } else { r.who == *agent || r.place.sub == *agent });
        }
        let last = rows.iter().rfind(|_| !read.whole).map(|r| r.place.clone());
        rows.retain(|r| which.kinds.is_empty() || which.kinds.contains(&r.kind));
        let mut given = rows.len().min(most);
        let texts = Budget::new(TEXTS.0, TEXTS.1);
        for (i, r) in rows[..given].iter_mut().enumerate() {
            if i > 0 && texts.spent() {
                given = i;
                break;
            }
            if let Ok(Some(item)) = self.at(&r.place, &texts) {
                let whole = item.shown();
                (r.text, r.size) = (cut(&whole, ROW), whole.chars().count());
            }
        }
        let more = rows.len() - given;
        rows.truncate(given);
        let next = if more > 0 { rows.last().map(|r| r.place.clone()) } else { last };
        Ok(Some(Rows { rows, more, next, partial: !whole }))
    }

    /// The item at `place`, where one stands that may be seen.
    fn at(&self, place: &Place, budget: &Budget) -> Result<Option<Item>, Refused> {
        let sub = !place.sub.is_empty();
        let opened = if sub { Some(self.sub(&place.sub)?) } else { None };
        let file = opened.as_ref().map_or(&self.main.file, |o| &o.file);
        let mut parser = self.parser(file, sub, "", place.byte);
        let said = lines::one_at(file, place.byte, budget).and_then(|line| parser.line(&line).ok()).unwrap_or_default();
        let item = said.into_iter().filter_map(|s| if let Said::Item(item) = s { Some(item) } else { None }).nth(place.n);
        Ok(item.filter(|i| self.source.sees(i.at)))
    }

    /// `most` characters of the item at `place`, from character `from` on.
    pub fn whole(&self, place: &Place, from: usize, most: usize) -> Result<Option<Whole>, Refused> {
        let Some(item) = self.at(place, self.budget)? else { return Ok(None) };
        let text = item.shown();
        let who = if place.sub.is_empty() { String::new() } else { self.name(&place.sub, None) };
        Ok(Some(Whole { at: item.at, who, kind: item.kind, size: text.chars().count(), text: text.chars().skip(from).take(most).collect(), tool: item.tool, error: item.error }))
    }
}
