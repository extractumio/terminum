// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! One turn's items as rows, and one item whole (`terminum-boss.md` AC-330). An item is named by its file, the byte
//! its line begins at and its place among that line's items; what a name points at is judged anew by the item's own time.

use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::lines::{self, Budget};
use super::turns::{Conversation, Places};
use super::{cut, Item, Kind, Said};
use crate::files::{Opened, Refused};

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
    /// its beginning, or the page of it asked for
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

/// What the texts of the rows given may read, past what the call reads to find them.
const TEXTS: (u64, Duration) = (32 << 20, Duration::from_secs(2));

impl Conversation<'_> {
    /// The turn that begins at `byte`, or that an item there is of in a file that begins in the middle of one, and since
    /// when; none where neither stands.
    fn turn_at(&self, byte: u64) -> Option<(String, i64)> {
        let said = self.says_at(&self.main.file, false, byte, self.budget)?;
        let own = said.iter().find_map(|s| if let Said::Turn(own) = s { Some(own.clone()) } else { None });
        let at = said.iter().find_map(|s| if let Said::Item(item) = s { Some(item.at) } else { None });
        (own.is_some() || at.is_some()).then(|| (own.unwrap_or_default(), at.unwrap_or(0)))
    }

    /// The rows `which` asks for, `most` at most; none where no turn begins there, none of its items may be seen, or the
    /// item to go on after is not there.
    pub fn rows(&self, which: &Which, most: usize) -> io::Result<Option<Rows>> {
        let Some((own, began)) = self.turn_at(which.turn) else { return Ok(None) };
        let after = match &which.after {
            // of an earlier turn
            Some(place) if place.sub.is_empty() && place.byte < which.turn => return Ok(None),
            Some(place) => match self.at(place, self.budget) {
                Ok(Some(item)) => Some((item.at, place)),
                _ => return Ok(None),
            },
            None => None,
        };
        // what is given already is not read again, however long the turn; but a subagent's item may be newer than the turn's
        // own lines, and Codex's lines say what they are of in the ones before them
        let from = match &after {
            Some((at, place)) if place.sub.is_empty() && !self.codex() => lines::begin_at(&self.main.file, (which.turn, place.byte), at.saturating_add(self.source.clock), self.budget)?,
            _ => which.turn,
        };
        let mut rows: Vec<Row> = Vec::new();
        let push = |rows: &mut Vec<Row>, sub: &str, byte: u64, who: &str, item: Item| {
            if self.source.sees(item.at) {
                rows.push(Row { place: Place { sub: sub.to_string(), byte, n: item.n }, at: item.at, who: who.to_string(), kind: item.kind, tool: item.tool, error: item.error, text: String::new(), size: 0 });
            }
        };
        let main_only = which.agent.as_deref() == Some("main");
        // one subagent's rows alone need none of the main agent's lines but those that name it
        let sub_only = which.agent.is_some() && !main_only;
        let (mut children, known) = if main_only { Default::default() } else { self.named(if sub_only { self.main.meta.len() } else { from })? };
        let main_whole = sub_only || self.each(&self.main.file, false, &own, from, None, |byte, said| {
            for one in said {
                match one {
                    Said::Turn(_) if byte != which.turn => return false,
                    Said::Item(item) => push(&mut rows, "", byte, "", item),
                    Said::Child { id, name } => { children.insert(id, name); }
                    _ => {}
                }
            }
            true
        })?.whole;
        let (mut whole, mut failed) = (main_whole, Ok(()));
        if !main_only {
            whole &= known;
            // the one asked for alone, where it is known already: others may hold more than a call reads
            if let Some(a) = which.agent.as_ref().filter(|_| self.codex()) {
                let its: Vec<String> = children.iter().filter(|(id, name)| *id == a || self.name(id, Some(name)) == *a).map(|(id, _)| id.clone()).collect();
                children.retain(|id, _| its.is_empty() || its.contains(id));
            }
            whole &= self.each_sub(&Places::new(), &mut children, |id, children| {
                let Ok(opened) = self.sub(id) else { return };
                if !self.codex() && self.written_at(&opened) < began {
                    return;
                }
                let name = self.name(id, children.get(id));
                // Codex's are read all the same: their lines alone name those they started
                if !self.codex() && which.agent.as_ref().is_some_and(|a| *a != name && a != id) {
                    return;
                }
                let mut its = false;
                let read = self.each(&opened.file, true, "", 0, None, |byte, said| {
                    for one in said {
                        match one {
                            Said::Turn(turn) => its = turn == own,
                            Said::Item(item) if its => push(&mut rows, id, byte, &name, item),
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
        let last = if main_whole { None } else { rows.last().map(|r| r.place.clone()) };
        rows.retain(|r| which.kinds.is_empty() || which.kinds.contains(&r.kind));
        let mut given = rows.len().min(most);
        let texts = Budget::new(TEXTS.0, TEXTS.1);
        let mut opened: HashMap<String, Opened> = HashMap::new();
        for (i, r) in rows[..given].iter_mut().enumerate() {
            if i > 0 && texts.spent() {
                given = i;
                break;
            }
            let file = match r.place.sub.as_str() {
                "" => &self.main.file,
                sub => match opened.entry(sub.to_string()) {
                    Entry::Occupied(known) => &known.into_mut().file,
                    Entry::Vacant(new) => match self.sub(sub) {
                        Ok(file) => &new.insert(file).file,
                        Err(_) => continue,                  // removed since its lines were read
                    },
                },
            };
            if let Some(item) = self.item(file, &r.place, &texts) {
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
        if place.sub.is_empty() {
            return Ok(self.item(&self.main.file, place, budget));
        }
        Ok(self.item(&self.sub(&place.sub)?.file, place, budget))
    }

    /// As `at`, of the file it names.
    fn item(&self, file: &File, place: &Place, budget: &Budget) -> Option<Item> {
        let said = self.says_at(file, !place.sub.is_empty(), place.byte, budget)?;
        said.into_iter().find_map(|s| if let Said::Item(i) = s { Some(i).filter(|i| i.n == place.n && self.source.sees(i.at)) } else { None })
    }

    /// The item at `place`, its text `most` characters from character `from` on.
    pub fn whole(&self, place: &Place, from: usize, most: usize) -> Result<Option<Row>, Refused> {
        let Some(item) = self.at(place, self.budget)? else { return Ok(None) };
        let text = item.shown();
        let who = if place.sub.is_empty() { String::new() } else { self.name(&place.sub, None) };
        Ok(Some(Row { place: place.clone(), at: item.at, who, kind: item.kind, size: text.chars().count(), text: text.chars().skip(from).take(most).collect(), tool: item.tool, error: item.error }))
    }
}
