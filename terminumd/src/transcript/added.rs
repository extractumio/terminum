// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What is said of turns read before (`terminum-boss.md` AC-330): the last words, and what came to one since, as from a subagent that went on when its main agent's
//! turn had ended: the turn is given once more with the counts of what was added alone, so no stretch is read twice. Its
//! beginning, which says when it ran and at whose prompt, is looked for backwards, never by reading the file from its start.

use std::io;

use super::lines;
use super::subs::Sub;
use super::turns::{Conversation, Main, Turn, BACK};
use super::{excerpt, Kind, Said};

/// The characters of the last words of all.
const LAST_WORDS: usize = 2000;

impl Conversation<'_> {
    /// What came since to turns read before, the oldest addition first; the one with lines of the main agent's own at the
    /// end, as the cursor passes those once all are given.
    pub(super) fn added_to(&self, main: &mut Main, subs: &[Sub]) -> Vec<Turn> {
        let lead = std::mem::take(&mut main.lead);
        let own = (lead.items > 0).then(|| lead.own.clone());
        let mut all: Vec<Turn> = own.is_some().then_some(lead).into_iter().collect();
        for s in subs {
            let mut name = None;
            for p in s.parts.iter().map(|p| &p.turn).filter(|p| p.items > 0 && main.turns.iter().all(|t| t.own != p.own)) {
                let i = all.iter().position(|t| t.own == p.own).unwrap_or_else(|| {
                    all.push(Turn { own: p.own.clone(), at: p.at, ..Turn::default() });
                    all.len() - 1
                });
                (all[i].at, all[i].last_at) = (all[i].at.min(p.at), all[i].last_at.max(p.last_at));
                all[i].join(p, &s.id, name.get_or_insert_with(|| self.name(&s.id, main.children.get(&s.id))));
            }
        }
        all.sort_by_key(|t| if own.as_ref() == Some(&t.own) { i64::MAX } else { t.at });
        for t in &mut all {
            (t.ended, t.added) = (true, t.items);
            t.shown();
        }
        all
    }

    /// Says of `t`, to which something was added, where it began, when, and at whose prompt. `last`: the turn read last.
    pub(super) fn begun(&self, t: &mut Turn, last: Option<&(u64, String)>) -> io::Result<()> {
        let byte = match last.filter(|l| l.1 == t.own) {
            Some((byte, _)) => Some(*byte),
            None => self.find_turn(&t.own, t.at)?,
        };
        t.unplaced = byte.is_none();
        let Some(byte) = byte else { return Ok(()) };
        let (mut head, mut begun) = (Turn::default(), false);
        self.each(&self.main.file, false, "", byte, None, |_, said| {
            for one in said {
                match one {
                    Said::Turn(_) if std::mem::replace(&mut begun, true) => return false,
                    Said::Item(item) if self.source.sees(item.at) => head.take(item),
                    _ => {}
                }
            }
            head.prompt.is_empty()
        })?;
        head.shown();
        (t.byte, t.prompt, t.by_itself) = (byte, head.prompt, head.by_itself);
        if head.items > 0 {
            t.at = head.at;
        }
        Ok(())
    }

    /// The byte turn `own`, begun before `at`, begins at: looked for backwards from what was written then.
    pub(super) fn find_turn(&self, own: &str, at: i64) -> io::Result<Option<u64>> {
        let file = &self.main.file;
        let mut end = lines::end_at(file, self.main.meta.len(), at.saturating_add(self.source.clock), self.budget)?;
        let mut found = None;
        while end > 0 && !self.budget.spent() {
            let from = lines::before(file, end, BACK, self.budget)?;
            let mut turns = Vec::new();
            self.each(file, false, "", from, Some(end), |byte, said| {
                turns.extend(said.into_iter().filter_map(|s| if let Said::Turn(own) = s { Some((byte, own)) } else { None }));
                true
            })?;
            // the first of its lines met here may not be its first: another turn's before it says so
            let i = turns.iter().position(|(_, t)| t == own);
            found = i.map(|i| turns[i].0).or(found);
            if i.map_or(found.is_some() && !turns.is_empty(), |i| i > 0) {
                return Ok(found);
            }
            end = from;
        }
        Ok(found.filter(|_| end == 0))
    }

    /// What the main agent said last in its last ended turn, the one read last (`read`) where none is new, and when: looked
    /// for from that turn's end, however long the turn.
    pub(super) fn last_words(&self, main: &Main, read: Option<&(u64, String)>) -> io::Result<(String, i64)> {
        let new = main.turns.iter().rposition(|t| t.ended);
        let Some(from) = new.map(|i| main.turns[i].byte).or(read.map(|t| t.0)) else { return Ok(Default::default()) };
        let mut end = main.turns.get(new.map_or(0, |i| i + 1)).map_or(main.end, |t| t.byte);
        while end > from && !self.budget.spent() {
            let at = lines::before(&self.main.file, end, BACK, self.budget)?.max(from);
            let mut last = None;
            let read = self.each(&self.main.file, false, "", at, Some(end), |_, said| {
                last = said.into_iter().rev().find_map(|s| match s {
                    Said::Item(i) if i.kind == Kind::Answer && self.source.sees(i.at) => Some((i.text, i.at)),
                    _ => None,
                }).or(last.take());
                true
            })?;
            if !read.whole {
                break;                                       // what was said after it was not read
            }
            if let Some((text, at)) = last {
                return Ok((excerpt(&text, LAST_WORDS), at));
            }
            end = at;
        }
        Ok(Default::default())
    }
}
