// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a project's Boss reads of what is kept of its sessions (`terminum-boss.md` AC-330): each session with its
//! conversations and their times there, a chapter's own, and who began a turn.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{OptionalExtension, Transaction};

use super::EARLY_MS;
use crate::tasks::ops::{rows, sql};
use crate::transcript::place::named_in;
use crate::transcript::turns::Source;

/// A session of a project, open or closed: its conversations in the order they came to its pane, each with its time there
/// that was the project's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub life: i64,
    pub key: String,
    /// its tmux server is no more: its key names nothing, or another pane
    pub gone: bool,
    pub open: bool,
    /// when it closed, or left; 0 while open
    pub ended_at: i64,
    pub stays: Vec<Stay>,
    pub talks: Vec<Source>,
}

/// A time a session was the project's, [from, to), and its pane's key then.
#[derive(Clone, Debug, PartialEq)]
pub struct Stay {
    pub key: String,
    pub from: i64,
    pub to: i64,
}

impl Stay {
    /// Whether pane `key` was, at `at`, this one.
    pub fn holds(&self, key: &str, at: i64) -> bool {
        self.key == key && (self.from..self.to).contains(&at)
    }
}

impl Session {
    /// Whether what was read of it as it was then is still the project's, and its own: `now` is the same a moment later.
    pub fn stands(&self, now: &Session) -> bool {
        self.life == now.life && self.stays == now.stays
            && self.talks.iter().all(|t| now.talks.iter().any(|n| n.number == t.number && n.spans == t.spans))
    }

    /// What it did from `at` on.
    pub fn after(mut self, at: i64) -> Session {
        self.stays.iter_mut().for_each(|s| s.from = s.from.max(at));
        self.stays.retain(|s| s.from < s.to);
        for t in &mut self.talks {
            t.spans.iter_mut().for_each(|s| s.0 = s.0.max(at));
            t.spans.retain(|s| s.0 < s.1);
        }
        self.talks.retain(|t| !t.spans.is_empty());
        self
    }

    /// Whether conversation `id` was in it at `at`.
    pub fn held(&self, id: &str, at: i64) -> bool {
        self.talks.iter().any(|t| t.session == id && t.spans.iter().any(|(from, to)| (*from..*to).contains(&at)))
    }
}

/// The sessions of `project`, open or closed after `since`, in the order they came.
pub fn sessions(tx: &Transaction, project: &str, since: i64) -> Result<Vec<Session>, String> {
    let mut all: BTreeMap<i64, Session> = BTreeMap::new();
    for (life, key, gone, then, from, to) in rows(tx, "SELECT l.id, l.pane_key, l.gone, s.pane_key, s.began_at, s.ended_at FROM session_stays s JOIN session_lives l ON l.id = s.life WHERE s.project = ?1 ORDER BY s.id", [project],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, Option<i64>>(5)?)))? {
        let s = all.entry(life).or_insert(Session { life, key, gone, ..Session::default() });
        s.stays.push(Stay { key: then, from, to: to.unwrap_or(i64::MAX) });
        (s.open, s.ended_at) = (to.is_none(), to.unwrap_or(0));
    }
    all.retain(|_, s| s.open || s.ended_at >= since);
    let named = named(tx)?;
    let runs: Vec<(Source, Option<i64>, i64)> = rows(tx, "SELECT c.id, c.agent, c.session, c.path, r.life, r.began_at FROM conversation_runs r JOIN conversations c ON c.id = r.conversation
        WHERE c.id IN (SELECT r2.conversation FROM conversation_runs r2 JOIN session_stays s ON s.life = r2.life WHERE s.project = ?1) ORDER BY r.id", [project],
        |r| Ok((Source { number: r.get(0)?, agent: r.get(1)?, session: r.get(2)?, path: r.get(3)?, named: named.clone(), ..Source::default() }, r.get(4)?, r.get(5)?)))?;
    for (i, (talk, life, from)) in runs.iter().enumerate() {
        let Some(session) = life.and_then(|l| all.get_mut(&l)) else { continue };
        let to = runs[i + 1..].iter().find(|next| next.0.number == talk.number).map_or(i64::MAX, |next| next.2);
        let spans = session.stays.iter().map(|s| ((*from).max(s.from), to.min(s.to))).filter(|(a, b)| a < b);
        let i = session.talks.iter().position(|t| t.number == talk.number).unwrap_or_else(|| {
            session.talks.push(talk.clone());
            session.talks.len() - 1
        });
        session.talks[i].spans.extend(spans);
    }
    for s in all.values_mut() {
        s.talks.iter_mut().for_each(|t| joined(&mut t.spans));
        s.talks.retain(|t| !t.spans.is_empty());
    }
    Ok(all.into_values().collect())
}

/// Times in their order, those that meet as one: its pane's key alone changed between.
fn joined(spans: &mut Vec<(i64, i64)>) {
    spans.sort_unstable();
    spans.dedup_by(|next, last| {
        let meets = next.0 <= last.1;
        if meets {
            last.1 = last.1.max(next.1);
        }
        meets
    });
}

/// Of `all`, the session conversation `is` ran in last, with that conversation alone: its time in any of them.
pub fn holding(all: Vec<Session>, is: impl Fn(&Source) -> bool) -> Option<Session> {
    let mut held: Vec<Session> = all.into_iter().filter(|s| s.talks.iter().any(&is)).collect();
    let mut spans: Vec<(i64, i64)> = held.iter().flat_map(|s| s.talks.iter().filter(|t| is(t)).flat_map(|t| t.spans.clone())).collect();
    joined(&mut spans);
    let last = held.iter().enumerate().max_by_key(|(_, s)| s.talks.iter().filter(|t| is(t)).filter_map(|t| t.spans.last()).max().copied()).map(|(i, _)| i)?;
    let mut session = held.swap_remove(last);
    session.talks.retain(is);
    session.talks[0].spans = spans;
    Some(session)
}

/// Claude Code's conversation `session`, all of it.
pub fn talk(tx: &Transaction, session: &str) -> Result<Option<Source>, String> {
    let named = named(tx)?;
    tx.query_row("SELECT id, agent, session, path FROM conversations WHERE agent = 'claude' AND session = ?1", [session],
        |r| Ok(Source { number: r.get(0)?, agent: r.get(1)?, session: r.get(2)?, path: r.get(3)?, named, spans: vec![(0, i64::MAX)], ..Source::default() })).optional().map_err(sql)
}

/// When session `life` came to `project` last, where it was another's before, one deleted since too.
pub fn came_at(tx: &Transaction, project: &str, life: i64) -> Result<Option<i64>, String> {
    tx.query_row("SELECT MIN(began_at) FROM session_stays WHERE life = ?1 AND project = ?2
        AND began_at >= (SELECT MAX(ended_at) FROM session_stays WHERE life = ?1 AND project IS NOT ?2)", (life, project), |r| r.get(0)).map_err(sql)
}

/// The agents' folders of their own that the pool's commands name.
pub fn named(tx: &Transaction) -> Result<Vec<String>, String> {
    let mut all: Vec<String> = rows(tx, "SELECT command FROM agents", [], |r| r.get::<_, String>(0))?.iter().flat_map(|c| named_in(c)).collect();
    all.sort();
    all.dedup();
    Ok(all)
}

/// The Boss's chapters of `project`, the first first: each its conversation, and from when to when it was the chapter.
pub fn chapters(tx: &Transaction, project: &str) -> Result<Vec<(String, i64, i64)>, String> {
    rows(tx, "SELECT session, began_at, ended_at FROM boss_chapters WHERE project = ?1 ORDER BY id", [project],
        |r| Ok((r.get(0)?, r.get::<_, i64>(1)? * 1000, r.get::<_, Option<i64>>(2)?.map_or(i64::MAX, |at| at * 1000 + 999))))
}

/// The Boss's chapter `n` of `project`, the first being 1, and how many there are: its conversation, while it was that and
/// ran in the project.
pub fn chapter(tx: &Transaction, project: &str, n: usize) -> Result<(Option<Session>, usize), String> {
    let all = chapters(tx, project)?;
    let Some((session, from, to)) = n.checked_sub(1).and_then(|i| all.get(i)).cloned() else { return Ok((None, all.len())) };
    let from = from - EARLY_MS;
    // one resumed in the seat, or taken out of it, was elsewhere before or after
    let held = holding(sessions(tx, project, i64::MIN)?, |t| t.session == session).map(|mut held| {
        let spans = &mut held.talks[0].spans;
        spans.iter_mut().for_each(|s| *s = (s.0.max(from), s.1.min(to)));
        spans.retain(|s| s.0 < s.1);
        held
    });
    Ok((held.filter(|h| !h.talks[0].spans.is_empty()), all.len()))
}

/// Who began each of these turns, by their conversation's number, where it was heard.
pub fn senders(tx: &Transaction, asked: &[(i64, Vec<String>)]) -> Result<HashMap<i64, HashMap<String, String>>, String> {
    asked.iter().map(|(number, turns)| {
        let list = serde_json::json!(turns).to_string();
        let of = rows(tx, "SELECT turn, sender FROM conversation_turns WHERE conversation = ?1 AND turn IN (SELECT value FROM json_each(?2))", (number, list), |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok((*number, of.into_iter().collect()))
    }).collect()
}
