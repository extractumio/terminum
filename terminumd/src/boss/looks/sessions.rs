// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The project's sessions as a look sees them (`terminum-boss.md` AC-324): whether anything in them is active, which sets
//! the look's rhythm, and which of them are off their plan, each a line of the digest.

use std::time::Instant;

use rusqlite::Transaction;
use serde_json::Value;

use super::digest::span;
use crate::app::Shared;
use crate::boss::seat::Seat;
use crate::boss::{expected, journal, lives, wakes};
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
    /// it expects a process (AC-332), and that turn left it: neither the turn's end nor its plan is off
    pub marked: bool,
    pub expects: bool,
}

/// The keys of the open sessions of `project`, but the seat's own in `pane`, when each came from another project, and which
/// they are.
fn stays(tx: &Transaction, project: &str, pane: &str) -> Result<Vec<(String, Option<i64>, i64)>, String> {
    let all: Vec<(String, i64)> = ops::rows(tx, "SELECT l.pane_key, l.id FROM session_stays s JOIN session_lives l ON l.id = s.life AND l.gone = 0
        WHERE s.project = ?1 AND s.ended_at IS NULL AND l.pane_key <> ?2 ORDER BY s.id", (project, pane), |r| Ok((r.get(0)?, r.get(1)?)))?;
    all.into_iter().map(|(key, life)| Ok((key, lives::came_at(tx, project, life)?, life))).collect()
}

/// The open sessions of `project`, but the seat's own in `pane`.
pub(super) fn open(tx: &Transaction, project: &str, pane: &str) -> Result<Vec<Open>, String> {
    let over = wakes::over(tx, project, pane)?;
    let marks = expected::standing(tx, project)?;
    stays(tx, project, pane)?.into_iter().map(|(key, came, life)| Ok(Open {
        came,
        marked: marks.iter().any(|m| m.life == life),
        expects: over.iter().any(|e| e.key == key && e.expects),
        task: wakes::tasks_of(tx, project, &key)?.into_iter().next().map(|t| t.id),
        over: over.iter().find(|e| e.key == key).map(|e| (e.how.clone(), e.at)),
        key,
    })).collect()
}

/// The list's row of session `key`, with a coding agent in front; none without one.
fn listed(app: &Shared, key: &str) -> Option<Value> {
    find_item(&app.layout.read(), key).filter(|it| it["agent"].is_string()).cloned()
}

/// The plan of session `key`, begun after it `came`, while under 100%.
fn plan(app: &Shared, key: &str, came: Option<i64>) -> Option<Details> {
    app.plans.details_since(key, app.hooks.working(key), ops::now() as u64, came).filter(|p| p.row.done < p.row.total)
}

/// Whether anything in the seat's project is active: an agent at work, a plan under 100%, or work an agent left running as
/// its turn ended that is not expected.
pub(super) async fn active(app: &Shared, seat: &Seat) -> Result<bool, String> {
    let (project, pane) = (seat.project.clone(), seat.pane.clone().unwrap_or_default());
    let all = snapshot(app, move |tx| open(tx, &project, &pane)).await?;
    if all.iter().any(|s| works(app, s)) {
        return Ok(true);
    }
    let left = expected::of_sessions(app, &seat.project, all.into_iter().map(|s| s.key).collect()).await?;
    Ok(left.values().any(|its| its.left.as_ref().is_some_and(|left| !left.is_empty())))
}

fn works(app: &Shared, s: &Open) -> bool {
    let Some(it) = listed(app, &s.key) else { return false };
    // of a turn that is over the row tells what it left running as work of its agent's
    let row = if s.marked && s.over.is_some() { it["subagents"].as_u64().is_some_and(|n| n > 0) } else { busy(&it) || it["background"] == true };
    row || app.hooks.working(&s.key) || (!s.expects && plan(app, &s.key, s.came).is_some())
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
    /// its turn that `waits`, and no human has been at its keys for 5 minutes
    nobodys: bool,
}

async fn one(app: &Shared, s: &Open) -> Option<Off> {
    let item = listed(app, &s.key)?;
    let (plan, now) = (plan(app, &s.key, s.came), ops::now());
    judged(s, &Seen {
        title: journal::line(item["title"].as_str().unwrap_or_default(), TITLE),
        busy: busy(&item), asks: item["state"] == "waiting",
        quiet: app.hooks.silent(&s.key, Instant::now()).map(|(quiet, tool)| (quiet.as_secs() as i64, tool)),
        nobodys: waits(s, plan.is_some(), now).is_some() && wakes::unanswered(app, &s.key).await,
        plan,
    }, now)
}

/// The end of a turn of `s` that leaves something to answer: it asked, failed, or left its plan `unfinished` and nothing it
/// expects, 5 minutes ago.
fn waits(s: &Open, unfinished: bool, now: i64) -> Option<&(String, i64)> {
    s.over.as_ref().filter(|(how, at)| (how != "ended" || (unfinished && !s.expects)) && now - at >= wakes::UNANSWERED / scale())
}

/// The line of session `s`, by what is `seen` of it at `now`; none: it goes by its plan.
fn judged(s: &Open, seen: &Seen, now: i64) -> Option<Off> {
    let mut why: Vec<(i64, String)> = Vec::new();
    let over = waits(s, seen.plan.is_some(), now).filter(|_| seen.nobodys);
    if let Some((how, at)) = over {
        let how = match how.as_str() { "asks" => "ended asking something", "failed" => "failed", _ => "ended before its plan did" };
        why.push((*at, format!("its turn {how} {} ago and nobody has answered", span(now - at))));
    }
    // a question in the middle of a turn is a tool under way for as long as nobody answers
    if let Some((quiet, _)) = seen.quiet.filter(|(quiet, tool)| over.is_none() && seen.busy && *quiet >= SILENT / scale() && (seen.asks || !tool)) {
        why.push((now - quiet, format!("{}, with no tool call and no answer for {}", if seen.asks { "it waits for a human in its turn" } else { "it is at work" }, span(quiet))));
    }
    if let Some(((since, estimate), row)) = seen.plan.as_ref().filter(|_| !s.expects).and_then(|p| Some((late(p, now)?, &p.row))) {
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
