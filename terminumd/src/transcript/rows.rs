// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! One turn's items as rows, and one item whole (`terminum-boss.md` AC-330). An item is named by its file, the byte
//! its line begins at and its place among that line's items; what a name points at is judged anew by the item's own time.

use std::collections::BTreeMap;
use std::io;

use serde::{Deserialize, Serialize};

use super::place::Refused;
use super::turns::{Conversation, Places};
use super::{cut, lines, Item, Kind, Said};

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

impl Conversation<'_> {
    /// The rows `which` asks for, `most` at most; none where no turn begins there, or none of its items may be seen.
    pub fn rows(&self, which: &Which, most: usize) -> io::Result<Option<Rows>> {
        let mut own = None;
        let mut children = BTreeMap::new();
        let mut rows: Vec<Row> = Vec::new();
        let push = |rows: &mut Vec<Row>, place: Place, who: &str, item: Item| {
            if self.source.sees(item.at) {
                rows.push(Row { place, at: item.at, who: who.to_string(), kind: item.kind, tool: item.tool, error: item.error, text: String::new(), size: 0 });
            }
        };
        self.each(&self.main.file, false, "", which.turn, None, |byte, said| {
            let mut n = 0;
            for one in said {
                match one {
                    Said::Turn(turn) if own.is_none() && byte == which.turn => own = Some(turn),
                    Said::Turn(_) => return false,
                    // a file that begins in the middle of a turn
                    Said::Item(item) => {
                        own.get_or_insert_default();
                        push(&mut rows, Place { sub: String::new(), byte, n }, "", item);
                        n += 1;
                    }
                    Said::Child { id, name } => { children.insert(id, name); }
                    _ => {}
                }
            }
            true
        })?;
        let Some(own) = own.filter(|_| lines::one_at(&self.main.file, which.turn).is_some()) else { return Ok(None) };
        let main_only = which.agent.as_deref() == Some("main");
        let mut failed = Ok(());
        if !main_only {
            self.each_sub(&Places::new(), &mut children, |id, children| {
                let Ok(opened) = self.sub(id) else { return };
                let name = self.name(id, children.get(id));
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
                if let Err(e) = read { failed = Err(e) }
            });
        }
        failed?;
        if rows.is_empty() {
            return Ok(None);
        }
        rows.sort_by_key(|r| r.at);                          // stable: a file's own order holds within a moment
        if let Some(agent) = &which.agent {
            rows.retain(|r| if main_only { r.who.is_empty() } else { r.who == *agent || r.place.sub == *agent });
        }
        if let Some(after) = &which.after {
            let past = rows.iter().position(|r| r.place == *after).map_or(0, |i| i + 1);
            rows.drain(..past);
        }
        rows.retain(|r| which.kinds.is_empty() || which.kinds.contains(&r.kind));
        let more = rows.len().saturating_sub(most);
        rows.truncate(most);
        for r in &mut rows {
            if let Ok(Some(item)) = self.at(&r.place) {
                let whole = item.shown();
                (r.text, r.size) = (cut(&whole, ROW), whole.chars().count());
            }
        }
        Ok(Some(Rows { rows, more, partial: self.budget.spent() }))
    }

    /// The item at `place`, where one stands that may be seen.
    fn at(&self, place: &Place) -> Result<Option<Item>, Refused> {
        let sub = !place.sub.is_empty();
        let opened = if sub { Some(self.sub(&place.sub)?) } else { None };
        let file = opened.as_ref().map_or(&self.main.file, |o| &o.file);
        let mut parser = self.parser(file, sub, "", place.byte);
        let said = lines::one_at(file, place.byte).and_then(|line| parser.line(&line).ok()).unwrap_or_default();
        let item = said.into_iter().filter_map(|s| if let Said::Item(item) = s { Some(item) } else { None }).nth(place.n);
        Ok(item.filter(|i| self.source.sees(i.at)))
    }

    /// `most` characters of the item at `place`, from character `from` on.
    pub fn whole(&self, place: &Place, from: usize, most: usize) -> Result<Option<Whole>, Refused> {
        let Some(item) = self.at(place)? else { return Ok(None) };
        let text = item.shown();
        let who = if place.sub.is_empty() { String::new() } else { self.name(&place.sub, None) };
        Ok(Some(Whole { at: item.at, who, kind: item.kind, size: text.chars().count(), text: text.chars().skip(from).take(most).collect(), tool: item.tool, error: item.error }))
    }
}
