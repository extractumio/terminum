// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The project's sessions as a look sees them (`terminum-boss.md` AC-324): whether anything in them is active, which sets
//! the look's rhythm, and which of them are off their plan, each a line of the digest.

use std::time::Instant;

use rusqlite::Transaction;
use serde_json::Value;

use super::digest::span;
use crate::app::Shared;
use crate::boss::seat::Seat;
use crate::boss::wakes::{tasks_of, unanswered, IN_FRONT, UNANSWERED};
use crate::boss::{journal, lives};
use crate::dispatcher::scale;
use crate::page::{marks::find_item, turns::busy};
use crate::plans::Details;
use crate::tasks::api::snapshot;
use crate::tasks::ops;

/// An agent at work with no tool call and no answer for this many seconds is off its plan.
const SILENT: i64 = 15 * 60;
/// The most characters of a session's title.
const TITLE: usize = 80;

/// An open session of the project's.
#[derive(Debug, PartialEq)]
pub(super) struct Open {
    pub key: String,
    /// when it came to the project from another (unix ms), whose plan it may show
    pub came: Option<i64>,
    /// the task it holds, the first of them
    pub task: Option<String>,
    /// its last turn, once over: how it ended, and when
    pub over: Option<(String, i64)>,
}

/// The open sessions of `project`, but the seat's own in `pane`.
pub(super) fn open(tx: &Transaction, project: &str, pane: &str) -> Result<Vec<Open>, String> {
    let over: Vec<(String, String, i64)> = ops::rows(tx, &format!("SELECT f.key, t.how, t.at / 1000 FROM (SELECT c.id AS conversation, l.pane_key AS key, s.began_at AS came {IN_FRONT}) f
        JOIN last_turns t ON t.conversation = f.conversation AND t.how IS NOT NULL AND t.at >= f.came"), [project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let all: Vec<(String, i64)> = ops::rows(tx, "SELECT l.pane_key, l.id FROM session_stays s JOIN session_lives l ON l.id = s.life AND l.gone = 0
        WHERE s.project = ?1 AND s.ended_at IS NULL AND l.pane_key <> ?2 ORDER BY s.id", (project, pane), |r| Ok((r.get(0)?, r.get(1)?)))?;
    all.into_iter().map(|(key, life)| Ok(Open {
        came: lives::came_at(tx, project, life)?,
        task: tasks_of(tx, project, &key)?.into_iter().next().map(|t| t.id),
        over: over.iter().find(|(of, ..)| *of == key).map(|(_, how, at)| (how.clone(), *at)),
        key,
    })).collect()
}

/// The list's row of session `key`, with a coding agent in front; none without one.
fn listed(app: &Shared, key: &str) -> Option<Value> {
    find_item(&app.layout.read(), key).filter(|it| it["agent"].is_string()).cloned()
}

fn plan(app: &Shared, s: &Open) -> Option<Details> {
    app.plans.details_since(&s.key, app.hooks.working(&s.key), ops::now() as u64, s.came)
}

fn unfinished(plan: &Details) -> bool {
    plan.row.done < plan.row.total
}

/// Whether anything in the seat's project is active: an agent at work, a plan under 100%, or work an agent left running in
/// the background as its turn ended.
pub(super) async fn active(app: &Shared, seat: &Seat) -> Result<bool, String> {
    let (project, pane) = (seat.project.clone(), seat.pane.clone().unwrap_or_default());
    let all = snapshot(app, move |tx| open(tx, &project, &pane)).await?;
    Ok(all.iter().any(|s| listed(app, &s.key).is_some_and(|it| busy(&it) || app.hooks.working(&s.key) || it["background"] == true || plan(app, s).is_some_and(|p| unfinished(&p)))))
}

/// A session off its plan: since when, and its line.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Off {
    pub since: i64,
    pub line: String,
}

/// Those of `all` that are off their plan, the longest first.
pub(super) async fn off(app: &Shared, all: Vec<Open>) -> Vec<Off> {
    let mut off: Vec<Off> = futures_util::future::join_all(all.iter().map(|s| one(app, s))).await.into_iter().flatten().collect();
    off.sort_by_key(|o| o.since);
    off
}

/// What is known of a session now, beside the store's `Open`.
struct Seen {
    title: String,
    /// its agent is at work, or asks something in the middle of its turn
    busy: bool,
    asks: bool,
    /// how long its agent and subagents have said nothing, in seconds, and whether a tool of theirs is under way
    quiet: Option<(i64, bool)>,
    /// its plan, while under 100%
    plan: Option<Details>,
    /// its turn ended, and no human has been at its keys for 5 minutes
    nobodys: bool,
}

async fn one(app: &Shared, s: &Open) -> Option<Off> {
    let item = listed(app, &s.key)?;
    judged(s, &Seen {
        title: journal::line(item["title"].as_str().unwrap_or_default(), TITLE),
        busy: busy(&item), asks: item["state"] == "waiting",
        quiet: app.hooks.silent(&s.key, Instant::now()).map(|(quiet, tool)| (quiet.as_secs() as i64, tool)),
        plan: plan(app, s).filter(unfinished),
        nobodys: s.over.is_some() && unanswered(app, &s.key).await,
    }, ops::now())
}

/// The line of session `s`, by what is `seen` of it at `now`; none: it goes by its plan.
fn judged(s: &Open, seen: &Seen, now: i64) -> Option<Off> {
    let mut why: Vec<(i64, String)> = Vec::new();
    let over = s.over.as_ref().filter(|(how, at)| seen.nobodys && (how != "ended" || seen.plan.is_some()) && now - at >= UNANSWERED / scale());
    if let Some((how, at)) = over {
        let how = match how.as_str() { "asks" => "ended asking something", "failed" => "failed", _ => "ended before its plan did" };
        why.push((*at, format!("its turn {how} {} ago and nobody has answered", span(now - at))));
    }
    // a question in the middle of a turn is a tool under way for as long as nobody answers
    if let Some((quiet, _)) = seen.quiet.filter(|(quiet, tool)| over.is_none() && seen.busy && *quiet >= SILENT / scale() && (seen.asks || !tool)) {
        why.push((now - quiet, format!("{}, with no tool call and no answer for {}", if seen.asks { "it waits for a human in its turn" } else { "it is at work" }, span(quiet))));
    }
    if let Some(((since, estimate), row)) = seen.plan.as_ref().and_then(|p| Some((late(p, now)?, &p.row))) {
        why.push((since, format!("its plan, {} of {} steps done, is past twice its estimate of {}", row.done, row.total, span(estimate))));
    }
    let since = why.iter().map(|w| w.0).min()?;
    let task = s.task.as_ref().map_or(String::new(), |t| format!(", {t}"));
    Some(Off { since, line: format!("Session {} “{}”{task}: {}.", s.key, seen.title, why.into_iter().map(|w| w.1).collect::<Vec<_>>().join("; ")) })
}

/// Since when `plan` is past twice the time its agent gave it, and that time in seconds; none: it is not.
fn late(plan: &Details, now: i64) -> Option<(i64, i64)> {
    let (given, estimate) = (plan.eta_given? as i64, plan.row.eta? as i64 - plan.eta_given? as i64);
    let since = given + 2 * estimate / scale();
    (now > since).then_some((since, estimate))
}

#[cfg(test)]
#[path = "sessions_tests.rs"]
mod tests;
