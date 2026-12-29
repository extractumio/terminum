// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! search_history (`terminum-boss.md` AC-330): the transcripts of a project's sessions, each read by the machine that
//! holds it, and the prompts typed in their panes, as one answer, newest first.

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

use rusqlite::{OptionalExtension, Row, Transaction};
use serde_json::{json, Value};

use super::bossasked::{asked, asks, data, host_of, is_seat, kept, kinds, moved, no_history, time, when, when_exact, why, Asked, NO_TRANSCRIPT, OTHER_ANSWER};
use super::bossread::paged;
use super::{arg, opt, Actor};
use crate::app::Shared;
use crate::boss::lives::{self, Session, KEPT_MS};
use crate::inputs::now_ms;
use crate::tasks::api::{snapshot, store};
use crate::tasks::ops::{pane_of, sql};
use crate::transcript::ask::{Answer, Ask, Request, BYTES, TIME};
use crate::transcript::matcher::Matcher;
use crate::transcript::rows::Place;
use crate::transcript::search::{head, newest_first, Found, Hit, Query, Unread};
use crate::transcript::Kind;

const MOST: usize = 50;
/// The prompts typed in a project's panes that a call looks at, and their bytes.
const TYPED: usize = 20_000;
const TYPED_BYTES: usize = 64 << 20;
/// How far apart the times of one prompt may be, as it was typed and as its agent wrote it.
const SAME_MS: i64 = 5000;

/// A prompt or a command typed in one of the project's panes, as the Message history keeps it (DEP-325).
struct Typed {
    id: i64,
    at: i64,
    pane: String,
    agent: bool,
    who: String,
    text: String,
}

const COLUMNS: &str = "SELECT m.id, m.at, m.pane, coalesce(m.agent, '') <> '', u.name, m.text FROM messages m JOIN users u ON u.id = m.sender";

impl Typed {
    fn of(r: &Row) -> rusqlite::Result<Typed> {
        Ok(Typed { id: r.get(0)?, at: r.get(1)?, pane: r.get(2)?, agent: r.get(3)?, who: r.get(4)?, text: r.get(5)? })
    }

    /// Which of `sessions` it was typed in, by the pane's key as it was then.
    fn session<'a>(&self, sessions: impl IntoIterator<Item = &'a Session>) -> Option<usize> {
        sessions.into_iter().position(|s| s.stays.iter().any(|stay| stay.holds(&self.pane, self.at)))
    }
}

/// Those typed in the panes of `all` as `project`'s that `query` asks for by their time, newest first; and the time of the
/// last looked at, where there are more than a call looks at.
fn typed(tx: &Transaction, project: &str, all: &[Asked], query: &Query) -> Result<(Vec<Typed>, Option<i64>), String> {
    let panes: HashSet<&str> = all.iter().flat_map(|a| a.session.stays.iter().map(|stay| stay.key.as_str())).collect();
    let until = query.before.as_ref().map_or(i64::MAX, |b| b.0);
    let mut st = tx.prepare(&format!("{COLUMNS} WHERE m.project = ?1 AND m.pane IN (SELECT value FROM json_each(?2)) AND m.at >= ?3 AND m.at <= ?4 ORDER BY m.at DESC, m.id")).map_err(sql)?;
    let (mut found, mut left) = (Vec::new(), TYPED_BYTES);
    for t in st.query_map((project, json!(panes).to_string(), query.since, until), Typed::of).map_err(sql)? {
        let t = t.map_err(sql)?;
        if found.len() == TYPED || t.text.len() > left {
            return Ok((found, Some(t.at)));
        }
        left -= t.text.len();
        found.push(t);
    }
    Ok((found, None))
}

/// How an answer names a session, so that another call finds it: an open one by its pane, a closed one by the conversation a
/// row is of.
impl Asked {
    fn closed(&self) -> Option<i64> {
        (!self.session.open && !self.seat).then_some(self.session.ended_at)
    }

    fn row(&self, talk: Option<i64>) -> String {
        let talk = talk.or(self.session.talks.last().map(|t| t.number));
        self.closed().and(talk).map_or_else(|| self.name.clone(), |n| format!("c{n}"))
    }

    /// One of its conversations, by its place.
    fn talk(&self, t: usize) -> String {
        match self.session.talks.get(t).map(|t| t.number) {
            Some(n) if self.closed().is_some() => format!("c{n}"),
            Some(n) if self.session.talks.len() > 1 => format!("{} (c{n})", self.name),
            _ => self.name.clone(),
        }
    }
}

/// The sessions a search reads: the one `args` names, else all of the project's but the Boss's own.
fn searched(tx: &Transaction, project: &str, args: &Value) -> Result<Vec<Asked>, String> {
    if opt(args, "session").is_some() {
        return Ok(vec![asked(tx, project, args)?]);
    }
    let chapters = lives::chapters(tx, project)?;
    let mut all = Vec::new();
    for session in lives::sessions(tx, project, now_ms() - KEPT_MS)? {
        // a chapter's beginning is kept to its second: at that second's end it was in its seat, wherever it came from
        // a pane that was the seat's is a session of the project's from its last chapter's end on
        let seat_until = chapters.iter().filter(|(id, from, _)| session.held(id, *from + 999)).map(|(.., to)| *to).max();
        let session = session.after(seat_until.unwrap_or(i64::MIN));
        if !is_seat(tx, &session)? && !session.stays.is_empty() {
            all.push(session);
        }
    }
    let open: Vec<String> = all.iter().filter(|s| s.open).map(|s| pane_of(&s.key).to_string()).collect();
    Ok(all.into_iter().map(|session| {
        let pane = pane_of(&session.key);
        let alone = open.iter().filter(|o| *o == pane).count() == 1;
        Asked { name: if session.open && !alone { session.key.clone() } else { pane.to_string() }, session, seat: false }
    }).collect())
}

/// Where a search goes on: "<ms> <ID>", as an answer gives it, or a time.
fn before(args: &Value) -> Result<Option<(i64, String)>, String> {
    let Some(s) = opt(args, "before") else { return Ok(None) };
    // a time no message is of is no place an answer gave
    let ms = |s: &str| s.parse::<i64>().ok().filter(|ms| (10_000_000_000..100_000_000_000_000).contains(ms));
    let token = match s.split_once(' ') {
        Some((at, id)) => ms(at).map(|at| (at, id.to_string())),
        None => ms(s).map(|at| (at, String::new())),
    };
    token.map_or_else(|| time("before", s).map(|at| Some((at, String::new()))), |t| Ok(Some(t)))
}

/// search_history.
pub(super) async fn search(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let until = Instant::now() + TIME;
    let since = opt(args, "since").map_or(Ok(0), |s| time("since", s))?;
    let query = Query { query: arg(args, "query")?.into(), kinds: kinds(args)?, since, before: before(args)?, most: MOST };
    let matcher = Matcher::new(&query.query)?;
    let _one = one_at_a_time(app).await?;
    let (project, given, asks) = (actor.project.clone(), args.clone(), query.clone());
    let (all, (typed, bound)) = snapshot(app, move |tx| {
        let all = searched(tx, &project, &given)?;
        // a chapter is read by its transcript alone
        let typed = if asks.wants(Kind::Prompt) && !all.iter().any(|a| a.seat) { typed(tx, &project, &all, &asks)? } else { Default::default() };
        Ok((all, typed))
    }).await?;
    let found = transcripts(app, &all, &query, until).await;
    let all = unmoved(app, &actor.project, args, all).await?;
    let named = opt(args, "session").is_some();
    crate::http::off(move || {
        let mut merged = Merged { bound, ..Merged::default() };
        for (part, found) in found {
            merged.add(&part, found);
        }
        let by_hand = typed.iter().filter_map(|t| {
            let id = format!("m{}", t.id);
            let of = t.session(all.iter().map(|a| &a.session)).filter(|_| query.takes(t.at, &id))?;
            let lines = matcher.line(&t.text)?;
            Some((Hit { of, id, at: t.at, who: t.who.clone(), kind: Kind::Prompt, tool: String::new(), error: false, lines }, t.agent.then(|| head(&t.text))))
        }).collect();
        merged.typed(by_hand);
        if named && all[0].session.talks.is_empty() {
            merged.says.push(no_history(&all[0].name, NO_TRANSCRIPT));
        }
        Ok(data(&merged.answer(&all, query.before.as_ref())))
    }).await
}

/// `all`, once read, where all of them are still the project's: one that moved meanwhile was read for another project, and
/// neither its rows nor their count is told.
async fn unmoved(app: &Shared, project: &str, args: &Value, all: Vec<Asked>) -> Result<Vec<Asked>, String> {
    let (project, args) = (project.to_string(), args.clone());
    lives::caught_up(app).await?;
    store(app, move |tx| {
        let now = searched(tx, &project, &args).map_err(|_| moved(all.first().map_or("A session", |a| &a.name)))?;
        match all.iter().find(|was| !now.iter().any(|now| was.session.stands(&now.session))) {
            Some(was) => Err(moved(&was.name)),
            None => Ok(all),
        }
    }).await
}

/// A search's turn: one runs at a time, for all projects, and waits no longer than a call may take.
pub(super) async fn one_at_a_time(app: &Shared) -> Result<tokio::sync::MutexGuard<'_, ()>, String> {
    tokio::time::timeout(TIME / 2, app.boss.searching.lock()).await.map_err(|_| "Another search is running: ask again.".to_string())
}

/// Which of the sessions and of their conversations a machine was asked for, in the order it was asked.
type Part = Vec<(usize, usize)>;

/// Every machine's own answer to `query`, asked side by side, each its share of what the call may read, until one time.
async fn transcripts(app: &Shared, all: &[Asked], query: &Query, until: Instant) -> Vec<(Part, Result<Found, String>)> {
    let mut hosts: BTreeMap<&str, Part> = BTreeMap::new();
    for (s, Asked { session, .. }) in all.iter().enumerate().filter(|(_, a)| !a.session.talks.is_empty()) {
        hosts.entry(host_of(&session.key)).or_default().extend((0..session.talks.len()).map(|t| (s, t)));
    }
    let bytes = BYTES / hosts.len().max(1) as u64;
    let time = until.saturating_duration_since(Instant::now()).max(Duration::from_secs(1));
    let answers = hosts.into_values().map(|part| async move {
        let sources = part.iter().map(|&(s, t)| all[s].session.talks[t].clone()).collect();
        let request = Request { bytes, time, ..Request::new(Ask::Search(sources, query.clone())) };
        let found = match asks(app, &all[part[0].0].session.key, request).await {
            Ok(Answer::Search(found)) => found,
            Ok(_) => Err(OTHER_ANSWER.into()),
            Err(e) => Err(e),
        };
        (part, found)
    });
    futures_util::future::join_all(answers).await
}

/// What all the machines found, as one answer.
#[derive(Default)]
struct Merged {
    /// `of`: the session
    hits: Vec<Hit>,
    count: usize,
    /// the prompts that match in the transcripts: their session, their time, their beginning
    prompts: Vec<(usize, i64, String)>,
    /// conversations not read, or read back to a time alone
    unread: BTreeMap<(usize, usize), Unread>,
    /// conversations whose transcript cannot be read, and why
    refused: BTreeMap<(usize, usize), String>,
    /// nothing typed that is newer than this is unread
    bound: Option<i64>,
    says: Vec<String>,
}

impl Merged {
    fn add(&mut self, part: &Part, found: Result<Found, String>) {
        let found = match found {
            Ok(found) => found,
            Err(e) => return part.iter().for_each(|at| { self.refused.insert(*at, e.clone()); }),
        };
        // a number no one was asked for is a host's own mistake, and nobody's
        self.count += found.count;
        self.hits.extend(found.hits.into_iter().filter_map(|h| Some(Hit { of: part.get(h.of)?.0, ..h })));
        self.prompts.extend(found.prompts.into_iter().filter_map(|(of, at, head)| Some((part.get(of)?.0, at, head))));
        self.unread.extend(found.unread.into_iter().filter_map(|(i, u)| Some((*part.get(i)?, u))));
        self.refused.extend(found.refused.iter().filter_map(|(i, r)| Some((*part.get(*i)?, why(r)))));
    }

    /// The prompts typed in the panes that match, with its beginning each that was typed to an agent, whose transcript holds
    /// the same once more.
    fn typed(&mut self, typed: Vec<(Hit, Option<String>)>) {
        for (hit, head) in typed {
            let same = self.prompts.iter().position(|(s, at, words)| *s == hit.of && head.as_ref() == Some(words) && (at - hit.at).abs() <= SAME_MS);
            if let Some(i) = same {
                self.prompts.swap_remove(i);
                continue;
            }
            self.hits.push(hit);
            self.count += 1;
        }
    }

    /// Down to which time everything was read. A conversation with more of one moment, the one `before` names, than a call
    /// reads goes on past it, or the next call would read the same for ever: that is said, and it is that one's alone.
    fn whole(&mut self, before: Option<&(i64, String)>) -> Option<i64> {
        let older = before.map_or(i64::MAX, |(at, id)| if id.is_empty() { at - 2 } else { at - 1 });
        let mut passed: Option<(i64, i64)> = None;
        let mut bound = self.bound;
        for u in self.unread.values() {
            let to = if u.back_to <= older { u.back_to } else {
                let on = u.read.map_or(older, |read| read.min(older));
                passed = Some(passed.map_or((on, u.back_to), |(from, to)| (from.min(on), to.max(u.back_to))));
                on
            };
            bound = bound.max(Some(to));
        }
        self.says.extend(passed.map(|(from, to)| format!("Between {} and {} there is more than one call reads: rows may be missing there. Name a session to read less.", when_exact(from), when_exact(to))));
        bound
    }

    fn answer(mut self, all: &[Asked], before: Option<&(i64, String)>) -> Value {
        // a search cut short is whole down to a time: what is older comes with the next call, each row once
        let found = self.hits.len();
        let bound = self.whole(before);
        if let Some(bound) = bound {
            self.hits.retain(|h| h.at > bound);
        }
        let held = found - self.hits.len();
        self.hits.sort_by(newest_first);
        let more = self.hits.len() > MOST;
        self.hits.truncate(MOST);
        let next = match (self.hits.last(), bound) {
            (Some(last), _) if more => Some(format!("{} {}", last.at, last.id)),
            (_, Some(bound)) => Some((bound + 1).to_string()),
            _ => None,
        };
        let rows: Vec<Value> = self.hits.iter().map(|h| {
            let talk = Place::of_id(&h.id).map(|(number, _)| number);
            kept(json!({"session": all[h.of].row(talk), "closed": all[h.of].closed().map(when), "item": h.id, "when": when_exact(h.at),
                "who": h.who, "kind": h.kind, "tool": h.tool, "error": h.error, "lines": h.lines}))
        }).collect();
        let mut says = std::mem::take(&mut self.says);
        if bound.is_some() {
            says.push(format!("Partial: a search reads at most 200 MB and 10 s, and {TYPED} typed prompts. Its rows and its count are of what it read{}; before goes on from there.",
                if held > 0 { format!(", {held} older matches held back for the next call") } else { String::new() }));
            let list = |some: bool| self.unread.iter().filter(|(_, u)| u.read.is_some() == some).map(|((s, t), u)| match u.read {
                Some(_) => format!("{} back to {}", all[*s].talk(*t), when(u.back_to)),
                None => all[*s].talk(*t),
            }).collect::<Vec<_>>().join(", ");
            says.extend(Some(list(true)).filter(|l| !l.is_empty()).map(|l| format!("Read in part: {l}.")));
            says.extend(Some(list(false)).filter(|l| !l.is_empty()).map(|l| format!("Not read: {l}.")));
        }
        let mut refused: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for ((s, t), e) in &self.refused {
            refused.entry(e).or_default().push(all[*s].talk(*t));
        }
        says.extend(refused.iter().map(|(e, of)| no_history(&of.join(", "), e)));
        kept(json!({"found": if self.count == 0 { json!("nothing") } else { json!(self.count) }, "rows": rows, "before": next, "says": says}))
    }
}

/// A typed prompt whole, by the ID a search gave it: page `page` of its text, `most` characters.
pub(super) async fn typed_item(app: &Shared, actor: &Actor, id: i64, page: usize, most: usize) -> Result<String, String> {
    let project = actor.project.clone();
    let found = snapshot(app, move |tx| {
        let t = tx.query_row(&format!("{COLUMNS} WHERE m.project = ?1 AND m.id = ?2"), (&project, id), Typed::of).optional().map_err(sql)?;
        let sessions = lives::sessions(tx, &project, now_ms() - KEPT_MS)?;
        Ok(t.filter(|t| t.session(&sessions).is_some()))
    }).await?;
    let t = found.ok_or_else(|| format!("m{id} is not there, or is not of your project's sessions."))?;
    let text: String = t.text.chars().skip(page * most).take(most).collect();
    Ok(data(&paged(json!({"item": format!("m{id}"), "when": when_exact(t.at), "who": t.who, "kind": Kind::Prompt, "size": t.text.chars().count(), "text": text}), page)))
}

#[cfg(test)]
#[path = "bossfind_tests.rs"]
mod tests;
