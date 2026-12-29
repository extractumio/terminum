// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's search over its project's sessions (`terminum-boss.md` AC-330): their transcripts, each read on the machine
//! that holds it, and the prompts typed in their panes that no transcript read there holds.

use std::collections::BTreeMap;

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::bossread::{asked, data, host_of, kept, kinds, paged, read, time, when, why};
use super::{arg, opt, Actor};
use crate::app::Shared;
use crate::boss::lives::{self, Session, KEPT_MS};
use crate::tasks::api::store;
use crate::tasks::cron::stamp_seconds;
use crate::tasks::ops::rows;
use crate::transcript::ask::{now_ms, Answer, Ask};
use crate::transcript::matcher::Matcher;
use crate::transcript::search::{newest_first, Found, Hit, Query};
use crate::transcript::turns::Source;
use crate::transcript::Kind;

/// The rows of a call.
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

/// Those typed in `project` from `since` on, or the one of ID `only`; newest first.
fn typed(tx: &Transaction, project: &str, since: i64, only: Option<i64>) -> Result<Vec<Typed>, String> {
    rows(tx, "SELECT m.id, m.at, m.pane, coalesce(m.agent, '') <> '', u.name, m.text FROM messages m JOIN users u ON u.id = m.sender
        WHERE m.project = ?1 AND m.at >= ?2 AND (?3 IS NULL OR m.id = ?3) ORDER BY m.at DESC LIMIT ?4", (project, since, only, TYPED as i64),
        |r| Ok(Typed { id: r.get(0)?, at: r.get(1)?, pane: r.get(2)?, agent: r.get(3)?, who: r.get(4)?, text: r.get(5)? }))
}

/// Which of `sessions` `t` was typed in.
fn of(sessions: &[Session], t: &Typed) -> Option<usize> {
    sessions.iter().position(|s| s.key == t.pane && s.stays.iter().any(|(from, to)| (*from..*to).contains(&t.at)))
}

/// The sessions a search reads: those `args` names, else all of the project's but the Boss's own.
fn searched(tx: &Transaction, project: &str, args: &Value) -> Result<(Vec<Session>, Vec<String>, bool), String> {
    if opt(args, "session").is_some() {
        let one = asked(tx, project, args)?;
        return Ok((vec![one.session], vec![one.name], one.seat));
    }
    let mut all = lives::sessions(tx, project, now_ms() - KEPT_MS)?;
    let mut seats = std::collections::HashSet::new();
    for s in &all {
        if crate::boss::seat::in_pane(tx, &s.key)?.is_some() {
            seats.insert(s.life);
        }
    }
    all.retain(|s| !seats.contains(&s.life));
    let names = all.iter().map(|s| {
        let pane = s.key.rsplit(':').next().unwrap_or(&s.key);
        let alone = all.iter().filter(|o| o.open && o.key.ends_with(&format!(":{pane}"))).count() == 1;
        match s.talks.last() {
            _ if s.open && alone => pane.to_string(),
            _ if s.open => s.key.clone(),
            Some(t) => format!("c{} (closed {})", t.number, when(s.ended_at)),
            None => format!("{pane} (closed {})", when(s.ended_at)),
        }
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
    let since = opt(args, "since").map_or(Ok(0), |s| time("since", s))?;
    let query = Query { query: arg(args, "query")?.into(), kinds: kinds(args)?, since, before: before(args)?, most: MOST };
    let matcher = Matcher::new(&query.query)?;
    let _one = app.boss.reading.lock().await;
    let (project, given, prompts) = (actor.project.clone(), args.clone(), query.kinds.is_empty() || query.kinds.contains(&Kind::Prompt));
    let (sessions, names, typed) = store(app, move |tx| {
        let (sessions, names, seat) = searched(tx, &project, &given)?;
        // a chapter is read by its transcript alone
        let typed = if prompts && !seat { typed(tx, &project, since, None)? } else { Vec::new() };
        Ok((sessions, names, typed))
    }).await?;
    let mut all = Merged::default();
    for (part, found) in transcripts(app, &sessions, &query).await {
        all.add(part, found);
    }
    let read: Vec<(usize, &Source)> = all.read.iter().map(|&(s, t)| (s, &sessions[s].talks[t])).collect();
    for t in &typed {
        let id = format!("m{}", t.id);
        let Some(s) = of(&sessions, t).filter(|_| query.takes(t.at, &id)) else { continue };
        // an agent's prompt stands in its transcript too, from when it was first heard of
        if t.agent && read.iter().any(|(of, talk)| *of == s && talk.sees(t.at) && talk.heard.is_none_or(|h| t.at >= h)) {
            continue;
        }
        if let Some(lines) = matcher.line(&t.text) {
            all.hits.push(Hit { of: s, id, at: t.at, who: t.who.clone(), kind: Kind::Prompt, tool: String::new(), error: false, lines });
            all.count += 1;
        }
    }
    Ok(data(&all.answer(&names, typed.len() == TYPED)))
}

/// Which of `sessions` and of their conversations a machine was asked for, in the order it was asked.
type Part = Vec<(usize, usize)>;

/// Every machine's own answer to `query`, asked side by side.
async fn transcripts(app: &Shared, sessions: &[Session], query: &Query) -> Vec<(Part, Result<Found, String>)> {
    let mut hosts: BTreeMap<&str, Part> = BTreeMap::new();
    for (s, session) in sessions.iter().enumerate() {
        let part = hosts.entry(host_of(&session.key)).or_default();
        part.extend((0..session.talks.len()).map(|t| (s, t)));
    }
    let asks = hosts.into_values().filter(|part| !part.is_empty()).map(|part| async move {
        let sources = part.iter().map(|&(s, t)| sessions[s].talks[t].clone()).collect();
        let found = match read(app, &sessions[part[0].0].key, Ask::Search(sources, query.clone())).await {
            Ok(Answer::Search(found)) => found,
            Ok(_) => Err("its host answered something else".into()),
            Err(e) => Err(e),
        };
        (part, found)
    });
    futures_util::future::join_all(asks).await
}

/// What all the machines found, as one answer.
#[derive(Default)]
struct Merged {
    /// `of`: the session
    hits: Vec<Hit>,
    count: usize,
    /// the conversations that were read, whole or in part
    read: Vec<(usize, usize)>,
    /// sessions not read, or read back to a time alone
    unread: BTreeMap<usize, Option<i64>>,
    /// sessions with a transcript that cannot be read, and why
    refused: BTreeMap<usize, String>,
    /// nothing newer than this is unread
    bound: Option<i64>,
}

impl Merged {
    fn add(&mut self, part: Part, found: Result<Found, String>) {
        let found = match found {
            Ok(found) => found,
            Err(e) => return part.iter().for_each(|(s, _)| { self.refused.insert(*s, e.clone()); }),
        };
        self.count += found.count;
        self.hits.extend(found.hits.into_iter().map(|h| Hit { of: part[h.of].0, ..h }));
        for (i, u) in &found.unread {
            let back = self.unread.entry(part[*i].0).or_insert(Some(i64::MIN));
            *back = if u.any_read { back.map(|b| b.max(u.back_to)) } else { None };
            self.bound = self.bound.max(Some(u.back_to));
        }
        for (i, why_not) in &found.refused {
            self.refused.insert(part[*i].0, why(why_not));
        }
        self.read.extend(part.iter().enumerate().filter(|(i, _)| !found.refused.contains_key(i)).map(|(_, at)| *at));
    }

    fn answer(mut self, names: &[String], typed_cut: bool) -> Value {
        // a search cut short is whole down to a time: what is older comes with the next call, each row once
        let found = self.hits.len();
        if let Some(bound) = self.bound {
            self.hits.retain(|h| h.at > bound);
        }
        let held = found - self.hits.len();
        self.hits.sort_by(newest_first);
        let more = self.hits.len() > MOST;
        self.hits.truncate(MOST);
        let before = match (self.hits.last(), self.bound) {
            (Some(last), _) if more => Some(format!("{} {}", last.at, last.id)),
            (_, Some(bound)) => Some((bound + 1).to_string()),
            _ => None,
        };
        let rows: Vec<Value> = self.hits.iter().map(|h| kept(json!({"session": names[h.of], "item": h.id, "when": stamp_seconds(h.at.div_euclid(1000)),
            "who": h.who, "kind": h.kind, "tool": h.tool, "error": h.error, "lines": h.lines}))).collect();
        let mut says = Vec::new();
        if self.bound.is_some() {
            says.push(format!("Partial: the search reads at most 200 MB and 10 s a call. Its rows and its count are of what it read{}; before goes on from there.",
                if held > 0 { format!(", {held} older matches held back for the next call") } else { String::new() }));
            let list = |some: bool| self.unread.iter().filter(|(_, back)| back.is_some() == some).map(|(s, back)| match back {
                Some(back) => format!("{} back to {}", names[*s], when(*back)),
                None => names[*s].clone(),
            }).collect::<Vec<_>>().join(", ");
            says.extend(Some(list(true)).filter(|l| !l.is_empty()).map(|l| format!("Read in part: {l}.")));
            says.extend(Some(list(false)).filter(|l| !l.is_empty()).map(|l| format!("Not read: {l}.")));
        }
        says.extend(self.refused.iter().map(|(s, e)| format!("No history for {}: {e}.", names[*s])));
        if typed_cut {
            says.push(format!("Of the prompts typed in the panes the newest {TYPED} were searched."));
        }
        kept(json!({"found": if self.count == 0 { json!("nothing") } else { json!(self.count) }, "rows": rows, "before": before, "says": says}))
    }
}

/// A typed prompt whole, by the ID a search gave it.
pub(super) async fn typed_item(app: &Shared, actor: &Actor, id: i64, from: usize, most: usize) -> Result<String, String> {
    let project = actor.project.clone();
    let found = store(app, move |tx| {
        let sessions = lives::sessions(tx, &project, now_ms() - KEPT_MS)?;
        Ok(typed(tx, &project, 0, Some(id))?.into_iter().find(|t| of(&sessions, t).is_some()))
    }).await?;
    let t = found.ok_or_else(|| format!("m{id} is not there, or is not of your project's sessions."))?;
    let text: String = t.text.chars().skip(from).take(most).collect();
    Ok(data(&paged(json!({"item": format!("m{id}"), "when": stamp_seconds(t.at.div_euclid(1000)), "who": t.who, "kind": Kind::Prompt}), &text, t.text.chars().count(), from / most)))
}

#[cfg(test)]
#[path = "bossfind_tests.rs"]
mod tests;
