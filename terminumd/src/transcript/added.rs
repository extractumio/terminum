// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What came to a turn after it was read (`terminum-boss.md` AC-330), as from a subagent that went on when its main agent's
//! turn had ended: the turn is given once more with the counts of what was added alone, so no stretch is read twice. Its
//! beginning, which says when it ran and at whose prompt, is looked for backwards, never by reading the file from its start.

use std::io;

use super::lines;
use super::turns::{Conversation, Main, Sub, Turn, BACK, WORDS};
use super::{cut, Said};

impl Conversation<'_> {
    /// What came since to turns read before, the oldest addition first, the turn read last at the end.
    pub(super) fn added_to(&self, main: &Main, subs: &[Sub]) -> Vec<Turn> {
        let mut all: Vec<Turn> = Some(&main.lead).filter(|t| t.items > 0).cloned().into_iter().collect();
        for s in subs {
            let mut name = None;
            for f in s.parts.iter().map(|p| &p.fresh).filter(|f| f.items > 0 && main.turns.iter().all(|t| t.own != f.own)) {
                let i = all.iter().position(|t| t.own == f.own).unwrap_or_else(|| {
                    all.push(Turn { own: f.own.clone(), at: f.at, ..Turn::default() });
                    all.len() - 1
                });
                (all[i].at, all[i].last_at) = (all[i].at.min(f.at), all[i].last_at.max(f.last_at));
                all[i].join(f, name.get_or_insert_with(|| self.name(&s.id, main.children.get(&s.id))));
            }
        }
        all.sort_by_key(|t| if t.own == main.lead.own { i64::MAX } else { t.at });
        for t in &mut all {
            (t.ended, t.added, t.words) = (true, t.items, cut(&t.words, WORDS));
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
                    Said::Item(item) if self.source.sees(item.at) => head.take(&item),
                    _ => {}
                }
            }
            head.prompt.is_empty()
        })?;
        (t.byte, t.prompt, t.by_itself) = (byte, head.prompt, head.by_itself);
        if head.items > 0 {
            t.at = head.at;
        }
        Ok(())
    }

    /// The byte turn `own`, begun before `at`, begins at: looked for backwards from what was written then.
    fn find_turn(&self, own: &str, at: i64) -> io::Result<Option<u64>> {
        let file = &self.main.file;
        let mut end = lines::end_at(file, self.main.meta.len(), at + self.source.clock, self.budget)?;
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
}
