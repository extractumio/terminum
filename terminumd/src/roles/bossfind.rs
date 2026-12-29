// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! search_history (`terminum-boss.md` AC-330): the transcripts of a project's sessions, each read by the machine that
//! holds it, and the prompts typed in their panes, as one answer, newest first.

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::bossasked::{asked, asks, data, host_of, kept, kinds, time, when, why};
use super::bossread::paged;
use super::{arg, opt, Actor};
use crate::app::Shared;
use crate::boss::lives::{self, Session, KEPT_MS};
use crate::tasks::api::store;
use crate::tasks::cron::stamp_seconds;
use crate::tasks::ops::rows;
use crate::transcript::ask::{now_ms, Answer, Ask, Request, BYTES, TIME};
use crate::transcript::lines::STEP_BACK;
use crate::transcript::matcher::Matcher;
use crate::transcript::search::{newest_first, Found, Hit, Query};
use crate::transcript::Kind;

const MOST: usize = 50;
/// The prompts typed in a project's panes that a call looks at.
const TYPED: usize = 20_000;

/// A prompt or a command typed in one of the project's panes, as the Message history keeps it (DEP-325).
struct Typed {
    id: i64,
    at: i64,
    pane: String,
    agent: bool,
    who: String,
    text: String,
}

/// Those typed in `panes` as `project`'s that `query` asks for by their time, or the one of ID `only`; newest first.
fn typed(tx: &Transaction, project: &str, panes: &HashSet<&str>, query: &Query, only: Option<i64>) -> Result<Vec<Typed>, String> {
    let until = query.before.as_ref().map_or(i64::MAX, |b| b.0);
    rows(tx, "SELECT m.id, m.at, m.pane, coalesce(m.agent, '') <> '', u.name, m.text FROM messages m JOIN users u ON u.id = m.sender
        WHERE m.project = ?1 AND m.pane IN (SELECT value FROM json_each(?2)) AND m.at >= ?3 AND m.at <= ?4 AND (?5 IS NULL OR m.id = ?5) ORDER BY m.at DESC, m.id LIMIT ?6",
        (project, json!(panes).to_string(), query.since, until, only, TYPED as i64 + 1),
        |r| Ok(Typed { id: r.get(0)?, at: r.get(1)?, pane: r.get(2)?, agent: r.get(3)?, who: r.get(4)?, text: r.get(5)? }))
}

/// Which of `sessions` `t` was typed in, by the pane's key as it was then.
fn of(sessions: &[Session], t: &Typed) -> Option<usize> {
    sessions.iter().position(|s| s.stays.iter().any(|stay| stay.key == t.pane && (stay.from..stay.to).contains(&t.at)))
}

/// Every key the panes of `sessions` had.
fn panes(sessions: &[Session]) -> HashSet<&str> {
    sessions.iter().flat_map(|s| s.stays.iter().map(|stay| stay.key.as_str())).collect()
}

/// How an answer names a session, so that another call finds it: an open one by its pane, a closed one by the
/// conversation a row is of.
struct Named {
    pane: String,
    /// when it closed
    closed: Option<i64>,
    /// its conversations' numbers
    talks: Vec<i64>,
}

impl Named {
    fn row(&self, talk: Option<i64>) -> String {
        self.closed.and(talk.or(self.talks.last().copied())).map_or_else(|| self.pane.clone(), |n| format!("c{n}"))
    }

    /// One of its conversations, by its place.
    fn talk(&self, t: usize) -> String {
        match self.talks.get(t) {
            Some(n) if self.closed.is_some() => format!("c{n}"),
            Some(n) if self.talks.len() > 1 => format!("{} (c{n})", self.pane),
            _ => self.pane.clone(),
        }
    }
}

/// The sessions a search reads: those `args` names, else all of the project's but the Boss's own; whether they are its own.
fn searched(tx: &Transaction, project: &str, args: &Value) -> Result<(Vec<Session>, Vec<Named>, bool), String> {
    let named = |s: &Session, pane: String, seat: bool| Named { pane, closed: (!s.open && !seat).then_some(s.ended_at), talks: s.talks.iter().map(|t| t.number).collect() };
    if opt(args, "session").is_some() {
        let one = asked(tx, project, args)?;
        let name = named(&one.session, one.name, one.seat);
        return Ok((vec![one.session], vec![name], one.seat));
    }
    let mut all = lives::sessions(tx, project, now_ms() - KEPT_MS)?;
    let mut seats = HashSet::new();
    for s in &all {
        if crate::boss::seat::in_pane(tx, &s.key)?.is_some() {
            seats.insert(s.life);
        }
    }
    all.retain(|s| !seats.contains(&s.life));
    let names = all.iter().map(|s| {
        let pane = s.key.rsplit(':').next().unwrap_or(&s.key);
        let alone = all.iter().filter(|o| o.open && o.key.ends_with(&format!(":{pane}"))).count() == 1;
        named(s, if s.open && !alone { s.key.clone() } else { pane.to_string() }, false)
    }).collect();
    Ok((all, names, false))
}

/// Where a search goes on: "<ms> <ID>", as an answer gives it, or a time.
fn before(args: &Value) -> Result<Option<(i64, String)>, String> {
    let Some(s) = opt(args, "before") else { return Ok(None) };
    let token = s.split_once(' ').and_then(|(ms, id)| Some((ms.parse::<i64>().ok()?, id.to_string())));
    let token = token.or_else(|| s.parse::<i64>().ok().filter(|ms| *ms > 10_000_000_000).map(|ms| (ms, String::new())));
    token.map_or_else(|| time("before", s).map(|at| Some((at, String::new()))), |t| Ok(Some(t)))
}

/// search_history.
pub(super) async fn search(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let until = Instant::now() + TIME;
    let since = opt(args, "since").map_or(Ok(0), |s| time("since", s))?;
    let query = Query { query: arg(args, "query")?.into(), kinds: kinds(args)?, since, before: before(args)?, most: MOST };
    let matcher = Matcher::new(&query.query)?;
    let _one = one_at_a_time(app).await?;
    let (project, given, prompts, asks) = (actor.project.clone(), args.clone(), query.kinds.is_empty() || query.kinds.contains(&Kind::Prompt), query.clone());
    let (sessions, names, typed) = store(app, move |tx| {
        let (sessions, names, seat) = searched(tx, &project, &given)?;
        // a chapter is read by its transcript alone
        let typed = if prompts && !seat { typed(tx, &project, &panes(&sessions), &asks, None)? } else { Vec::new() };
        Ok((sessions, names, typed))
    }).await?;
    let mut all = Merged::default();
    if typed.len() > TYPED {
        all.bound = typed.last().map(|t| t.at);                      // the oldest looked at: others of its moment may be older
    }
    let (sessions, by_hand) = {
        let query = query.clone();
        crate::http::off(move || {
            let by_hand = typed.iter().filter_map(|t| {
                let id = format!("m{}", t.id);
                let s = of(&sessions, t).filter(|_| query.takes(t.at, &id))?;
                let lines = matcher.line(&t.text)?;
                Some((Hit { of: s, id, at: t.at, who: t.who.clone(), kind: Kind::Prompt, tool: String::new(), error: false, lines }, t.agent))
            }).collect::<Vec<_>>();
            Ok((sessions, by_hand))
        }).await?
    };
    for (part, found) in transcripts(app, &sessions, &query, until).await {
        all.add(&part, found);
    }
    all.typed(by_hand);
    let mut says = Vec::new();
    if opt(args, "session").is_some() && sessions[0].talks.is_empty() {
        says.push(format!("No history for {}: its agent reports no transcript.", names[0].pane));
    }
    Ok(data(&all.answer(&names, query.before.as_ref(), says)))
}

/// A search's turn: one runs at a time, for all projects, and waits no longer than a call may take.
pub(super) async fn one_at_a_time(app: &Shared) -> Result<tokio::sync::MutexGuard<'_, ()>, String> {
    tokio::time::timeout(TIME / 2, app.boss.searching.lock()).await.map_err(|_| "Another search is running: ask again.".to_string())
}

/// Which of the sessions and of their conversations a machine was asked for, in the order it was asked.
type Part = Vec<(usize, usize)>;

/// Every machine's own answer to `query`, asked side by side, each its share of what the call may read, until one time.
async fn transcripts(app: &Shared, sessions: &[Session], query: &Query, until: Instant) -> Vec<(Part, Result<Found, String>)> {
    let mut hosts: BTreeMap<&str, Part> = BTreeMap::new();
    for (s, session) in sessions.iter().enumerate().filter(|(_, s)| !s.talks.is_empty()) {
        hosts.entry(host_of(&session.key)).or_default().extend((0..session.talks.len()).map(|t| (s, t)));
    }
    let bytes = BYTES / hosts.len().max(1) as u64;
    let time = until.saturating_duration_since(Instant::now()).max(Duration::from_secs(1));
    let all = hosts.into_values().map(|part| async move {
        let sources = part.iter().map(|&(s, t)| sessions[s].talks[t].clone()).collect();
        let request = Request { bytes, time, ..Request::new(Ask::Search(sources, query.clone())) };
        let found = match asks(app, &sessions[part[0].0].key, request).await {
            Ok(Answer::Search(found)) => found,
            Ok(_) => Err("its host answered something else".into()),
            Err(e) => Err(e),
        };
        (part, found)
    });
    futures_util::future::join_all(all).await
}

/// What all the machines found, as one answer.
#[derive(Default)]
struct Merged {
    /// `of`: the session
    hits: Vec<Hit>,
    count: usize,
    /// the prompts that match in the transcripts: their session, their time
    prompts: Vec<(usize, i64)>,
    /// conversations not read, or read back to a time alone
    unread: BTreeMap<(usize, usize), Option<i64>>,
    /// conversations whose transcript cannot be read, and why
    refused: BTreeMap<(usize, usize), String>,
    /// nothing newer than this is unread
    bound: Option<i64>,
    /// the oldest line read of those read in part
    read: Option<i64>,
}

impl Merged {
    fn add(&mut self, part: &Part, found: Result<Found, String>) {
        let found = match found {
            Ok(found) => found,
            Err(e) => return part.iter().for_each(|at| { self.refused.insert(*at, e.clone()); }),
        };
        self.count += found.count;
        // a number no one was asked for is a host's own mistake, and nobody's
        self.hits.extend(found.hits.into_iter().filter_map(|h| Some(Hit { of: part.get(h.of)?.0, ..h })));
        self.prompts.extend(found.prompts.iter().filter_map(|(of, at)| Some((part.get(*of)?.0, *at))));
        for (at, u) in found.unread.iter().filter_map(|(i, u)| Some((part.get(*i)?, u))) {
            self.unread.insert(*at, u.read.map(|_| u.back_to));
            (self.bound, self.read) = (self.bound.max(Some(u.back_to)), self.read.max(u.read));
        }
        for (at, r) in found.refused.iter().filter_map(|(i, r)| Some((part.get(*i)?, r))) {
            self.refused.insert(*at, why(r));
        }
    }

    /// The prompts typed in the panes that match, and whether to an agent, whose transcript holds the same once more.
    fn typed(&mut self, typed: Vec<(Hit, bool)>) {
        for (hit, agent) in typed {
            let same = self.prompts.iter().position(|(s, at)| agent && *s == hit.of && (at - hit.at).abs() <= STEP_BACK);
            if let Some(i) = same {
                self.prompts.swap_remove(i);
                continue;
            }
            self.hits.push(hit);
            self.count += 1;
        }
    }

    fn answer(mut self, names: &[Named], before: Option<&(i64, String)>, mut says: Vec<String>) -> Value {
        // a search cut short is whole down to a time: what is older comes with the next call, each row once
        let found = self.hits.len();
        let mut passed = None;
        if let (Some(bound), Some((at, id))) = (self.bound, before) {
            // more of one moment than a call reads: the next goes on past it, or it would read the same for ever
            let older = if id.is_empty() { at - 2 } else { at - 1 };
            if bound > older {
                let on = self.read.map_or(older, |read| read.min(older));
                (self.bound, passed) = (Some(on), Some((on, bound)));
            }
        }
        if let Some(bound) = self.bound {
            self.hits.retain(|h| h.at > bound);
        }
        let held = found - self.hits.len();
        self.hits.sort_by(newest_first);
        let more = self.hits.len() > MOST;
        self.hits.truncate(MOST);
        let next = match (self.hits.last(), self.bound) {
            (Some(last), _) if more => Some(format!("{} {}", last.at, last.id)),
            (_, Some(bound)) => Some((bound + 1).to_string()),
            _ => None,
        };
        let rows: Vec<Value> = self.hits.iter().map(|h| {
            let talk = crate::transcript::rows::Place::of_id(&h.id).map(|(number, _)| number);
            kept(json!({"session": names[h.of].row(talk), "closed": names[h.of].closed.map(when), "item": h.id, "when": stamp_seconds(h.at.div_euclid(1000)),
                "who": h.who, "kind": h.kind, "tool": h.tool, "error": h.error, "lines": h.lines}))
        }).collect();
        if self.bound.is_some() {
            says.push(format!("Partial: a search reads at most 200 MB and 10 s, and {TYPED} typed prompts. Its rows and its count are of what it read{}; before goes on from there.",
                if held > 0 { format!(", {held} older matches held back for the next call") } else { String::new() }));
            let list = |some: bool| self.unread.iter().filter(|(_, back)| back.is_some() == some).map(|((s, t), back)| match back {
                Some(back) => format!("{} back to {}", names[*s].talk(*t), when(*back)),
                None => names[*s].talk(*t),
            }).collect::<Vec<_>>().join(", ");
            says.extend(Some(list(true)).filter(|l| !l.is_empty()).map(|l| format!("Read in part: {l}.")));
            says.extend(Some(list(false)).filter(|l| !l.is_empty()).map(|l| format!("Not read: {l}.")));
        }
        if let Some((from, to)) = passed {
            says.push(format!("Between {} and {} there is more than one call reads: rows may be missing there. Name a session to read less.", stamp_seconds(from.div_euclid(1000)), stamp_seconds(to.div_euclid(1000))));
        }
        let mut refused: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for ((s, t), e) in &self.refused {
            refused.entry(e).or_default().push(names[*s].talk(*t));
        }
        says.extend(refused.iter().map(|(e, of)| format!("No history for {}: {e}.", of.join(", "))));
        kept(json!({"found": if self.count == 0 { json!("nothing") } else { json!(self.count) }, "rows": rows, "before": next, "says": says}))
    }
}

/// A typed prompt whole, by the ID a search gave it.
pub(super) async fn typed_item(app: &Shared, actor: &Actor, id: i64, from: usize, most: usize) -> Result<String, String> {
    let project = actor.project.clone();
    let found = store(app, move |tx| {
        let sessions = lives::sessions(tx, &project, now_ms() - KEPT_MS)?;
        Ok(typed(tx, &project, &panes(&sessions), &Query::default(), Some(id))?.into_iter().find(|t| of(&sessions, t).is_some()))
    }).await?;
    let t = found.ok_or_else(|| format!("m{id} is not there, or is not of your project's sessions."))?;
    let text: String = t.text.chars().skip(from).take(most).collect();
    Ok(data(&paged(json!({"item": format!("m{id}"), "when": stamp_seconds(t.at.div_euclid(1000)), "who": t.who, "kind": Kind::Prompt}), &text, t.text.chars().count(), from / most)))
}

#[cfg(test)]
#[path = "bossfind_tests.rs"]
mod tests;
