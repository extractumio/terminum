// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-251: the reviews the project's Design reviewer makes, each a run of Dispatcher's on a card of its own. A card is a
//! review's by its run (`started_how`), whatever becomes of it: it waits for no human, and one that fails leaves the
//! board (tasks/columns.rs).

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{Value, json};

use crate::dispatcher::runs;
use crate::tasks::{agents::{self, Agent}, failure::{self, Cause}, ops::{self, INTEGRATION, NewTask, Task, rows, sql}};
use crate::integrate::store::slug;
use crate::supervisor::{settings, talk::LIVE};
use super::{Gate, author, get, records::{self, standing}, words};

/// The tools of a review's session: it reads and records its verdict; a tool added later is not its until named here.
const ITS_TOOLS: [&str; 4] = ["list_tasks", "get_task", "get_file", super::RECORD];
/// The runs the project's reviewer has for one design: its look, and one more after a failure or asked changes.
const MOST_LOOKS: i64 = 2;
/// How long after a review that ended without a verdict the next may start.
const RETRY: i64 = 10 * 60;
/// A review's time, in minutes.
const MINUTES: i64 = 30;
/// How long the Supervisor screen names a task that is DONE without its review.
const SHOWN: i64 = 7 * 24 * 3600;

/// Whether task `t` is a review's card, in SQL.
pub(super) const IS_CARD: &str = "EXISTS (SELECT 1 FROM run_tasks m JOIN runs r ON r.id = m.run WHERE m.task = t.id AND r.started_how = 'review')";

pub(crate) fn is_card(tx: &Transaction, key: &str) -> Result<bool, String> {
    tx.query_row(&format!("SELECT {IS_CARD} FROM tasks t WHERE t.id = ?1"), [key], |r| r.get(0)).map_err(sql)
}

/// The review card whose run holds pane `key`, over or not.
pub(super) fn of_session(tx: &Transaction, key: &str) -> Result<Option<Task>, String> {
    let Some(run) = runs::in_pane(tx, key)?.filter(|r| r.review) else { return Ok(None) };
    run.ids.first().map(|id| ops::get(tx, id)).transpose()
}

/// Why a review's session `key` may not call `tool`; none: it may, or it is no review's.
pub(crate) fn refused(tx: &Transaction, key: &str, tool: &str, args: &Value) -> Result<Option<String>, String> {
    let Some(card) = of_session(tx, key)? else { return Ok(None) };
    let gives_up = tool == "move_task" && args["id"].as_str() == Some(&card.id) && args["to"].as_str() == Some("FAILED");
    Ok((!gives_up && !ITS_TOOLS.contains(&tool)).then(|| words::not_its(&card.id, tool)))
}

/// The gate's review at work.
pub(super) fn live(tx: &Transaction, gate: &Gate) -> Result<Option<Task>, String> {
    let id: Option<String> = tx.query_row(&format!("SELECT slug FROM tasks t WHERE id = ?1 AND status NOT IN ('DONE', 'FAILED') AND archived_at IS NULL AND {IS_CARD}"),
        [&gate.blocker], |r| r.get(0)).optional().map_err(sql)?;
    id.map(|id| ops::get(tx, &id)).transpose()
}

/// Whether Dispatcher still holds a run of card `key`.
pub(super) fn runs(tx: &Transaction, key: &str) -> Result<bool, String> {
    Ok(runs::last_of(tx, key)?.is_some_and(|r| !r.is_over()))
}

/// What a review began with: a verdict answers for this, whatever its task changed since.
pub(super) struct Look { pub card: Task, pub tier: u8, pub paths: Vec<String> }

/// `card`'s look, while it is `gate`'s review at work.
pub(super) fn look(tx: &Transaction, gate: &Gate, card: &Task) -> Result<Option<Look>, String> {
    let Some(card) = live(tx, gate)?.filter(|now| now.key == card.key) else { return Ok(None) };
    let (tier, paths): (u8, String) = tx.query_row("SELECT json_extract(data, '$.tier'), json_extract(data, '$.paths') FROM events
        WHERE task = ?1 AND kind = 'told' AND json_extract(data, '$.card') = ?2", (&gate.key, &card.key), |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)?;
    Ok(Some(Look { card, tier, paths: serde_json::from_str(&paths).map_err(|e| e.to_string())? }))
}

/// The cards of this design's looks by ID, newest first, and when each left the board.
fn looks(tx: &Transaction, gate: &Gate) -> Result<Vec<(String, Option<i64>)>, String> {
    rows(tx, "SELECT t.slug, t.archived_at FROM events e JOIN tasks t ON t.id = json_extract(e.data, '$.card')
        WHERE e.task = ?1 AND e.kind = 'told' AND e.at >= ?2 AND json_extract(e.data, '$.design_gate') = 'review' ORDER BY e.rowid DESC",
        (&gate.key, gate.opened), |r| Ok((r.get(0)?, r.get(1)?)))
}

/// Whether the project's reviewer has a look left for this design.
pub(super) fn left(tx: &Transaction, gate: &Gate) -> Result<bool, String> {
    Ok((looks(tx, gate)?.len() as i64) < MOST_LOOKS)
}

/// Its verdict is recorded: the card is DONE with it, its session closes as any that finished.
pub(super) fn done(tx: &Transaction, by: &str, card: &Task, at: i64) -> Result<(), String> {
    ops::move_to(tx, by, &card.id, "DONE", at)?;
    runs::finished(tx, &card.key)
}

/// Ends the gate's review at work, no longer needed: its card leaves the board and Dispatcher ends its run.
pub(super) fn end(tx: &Transaction, gate: &Gate, why: &str, at: i64) -> Result<(), String> {
    let Some(card) = live(tx, gate)? else { return Ok(()) };
    failure::fail(tx, &author(tx, &gate.project)?, &card.id, Cause::NotWanted, why, at)
}

/// The reviews whose card is over while their agent goes on, but for one that gave its verdict: over `runs r`.
const TO_END: &str = "FROM runs r JOIN run_tasks m ON m.run = r.id JOIN tasks t ON t.id = m.task
    WHERE r.started_how = 'review' AND t.status = 'FAILED' AND";

pub(super) fn to_end(tx: &Transaction) -> Result<bool, String> {
    tx.query_row(&format!("SELECT EXISTS (SELECT 1 {TO_END} {LIVE})"), [], |r| r.get(0)).map_err(sql)
}

/// Has Dispatcher end them: here, never where their card fails, whose caller may still save the run as it read it.
pub(super) fn ending(tx: &Transaction) -> Result<Vec<String>, String> {
    rows(tx, &format!("SELECT r.id, t.slug {TO_END} {LIVE}"), [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .into_iter().map(|(run, card)| runs::change(tx, &run, |r| r.state = runs::Phase::Ending).map(|_| card)).collect()
}

/// The project's Design reviewer; none: not chosen.
pub(crate) fn reviewer(tx: &Transaction, project: &str) -> Result<Option<Agent>, String> {
    settings::read(tx, project)?.settings.tiers.design().map(|id| agents::in_project(tx, id, project)).transpose().map(Option::flatten)
}

/// A gate whose review may start now, but for what git and the reviewer's place say.
pub(crate) struct Due { pub task: Task, gate: Gate }

impl Due {
    /// Whether its design is given before a line of it is written.
    pub fn design_first(&self) -> bool { self.gate.tier == 3 }

    /// The commit Verify refused last.
    pub fn submitted(&self) -> Option<&str> { self.gate.submitted.as_deref() }
}

/// The due gates, by their tasks' IDs, but those whose agent heard already why no review starts.
pub(crate) fn due(tx: &Transaction, at: i64) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (gate, task) in super::open(tx, None)? {
        if !wants(tx, &gate, &task, at)? { continue; }
        let quiet = match free(tx, &gate, &task, at)? {
            Ok(_) => false,
            Err((kind, _)) => ops::noticed(tx, &author(tx, &gate.project)?, &task.key, "unavailable", &once(kind, &gate))?,
        };
        if !quiet { out.push(task.id); }
    }
    Ok(out)
}

/// The project's reviewer when it can look at `gate`'s design now; else the kind of what keeps it, and its words.
fn free(tx: &Transaction, gate: &Gate, task: &Task, at: i64) -> Result<Result<Agent, (&'static str, String)>, String> {
    let Some(agent) = reviewer(tx, &gate.project)? else { return Ok(Err(("none", NONE.into()))) };
    if !left(tx, gate)? { return Ok(Err(("used", used(tx, gate)?))); }
    Ok(match crate::dispatcher::no_review_room(tx, &agent, task, at)? {
        Some(full) => Err(full),
        None => Ok(agent),
    })
}

fn wants(tx: &Transaction, gate: &Gate, task: &Task, at: i64) -> Result<bool, String> {
    let at_work = matches!(task.status.as_str(), "IN PROGRESS" | INTEGRATION) && task.archived_at.is_none() && task.project == gate.project;
    // a design that is about to land is final; one still written has its time first
    let ready = if gate.tier == 3 { gate.brief.is_some() && gate.uncovered().is_empty() } else { task.status == INTEGRATION || at >= gate.deadline };
    Ok(at_work && ready && gate.status == "waiting" && live(tx, gate)?.is_none() && standing(tx, gate)?.is_none() && !rests(tx, gate, at)?
        && super::on(tx, &gate.project)?)
}

/// The commits a review reads: the one its change left the target at, and its newest.
pub(crate) type Commits = Option<(String, String)>;

/// What a look at task `id` comes to.
pub(crate) enum Found {
    /// no review is due by now
    Nothing,
    /// none starts, which its agent just heard
    Told,
    Ready(Box<Due>, Agent),
}

/// The gate of task `id` when its review may still start; what keeps it is said once.
pub(crate) fn still_due(tx: &Transaction, id: &str, at: i64) -> Result<Found, String> {
    let task = ops::get(tx, id)?;
    let Some(gate) = get(tx, &task.key)? else { return Ok(Found::Nothing) };
    if !wants(tx, &gate, &task, at)? { return Ok(Found::Nothing); }
    match free(tx, &gate, &task, at)? {
        Ok(agent) => Ok(Found::Ready(Box::new(Due { task, gate }), agent)),
        Err((kind, why)) => unavailable(tx, &Due { task, gate }, kind, &why, at),
    }
}

/// Whether the last look ended without a verdict a moment ago.
fn rests(tx: &Transaction, gate: &Gate, at: i64) -> Result<bool, String> {
    Ok(looks(tx, gate)?.first().and_then(|(_, gone)| *gone).is_some_and(|gone| at < gone + RETRY))
}

/// Why no third look starts.
fn used(tx: &Transaction, gate: &Gate) -> Result<String, String> {
    let last = last_why(tx, gate)?.map_or(String::new(), |why| format!(" The last ended without a verdict: {why}"));
    Ok(format!("the project's reviewer has had its two looks at this design.{last}"))
}

/// Why the last look ended without a verdict, if it did.
fn last_why(tx: &Transaction, gate: &Gate) -> Result<Option<String>, String> {
    let Some((card, Some(_))) = looks(tx, gate)?.into_iter().next() else { return Ok(None) };
    let failure = failure::of(tx, &ops::get(tx, &card)?)?;
    Ok(failure.and_then(|f| Some(f["why"].as_str()?.lines().next().unwrap_or_default().to_string())))
}

/// Whether what keeps a review passes by itself.
fn passes(kind: &str) -> bool { matches!(kind, "slot" | "limit") }

/// The mark of a reason said once for one design.
pub(super) fn once(kind: &str, gate: &Gate) -> String { format!("{kind}@{}", gate.opened) }

/// No review starts for `due`, for `why`: its agent hears each kind of reason once.
pub(crate) fn unavailable(tx: &Transaction, due: &Due, kind: &str, why: &str, at: i64) -> Result<Found, String> {
    let (by, mark) = (author(tx, &due.gate.project)?, once(kind, &due.gate));
    if ops::noticed(tx, &by, &due.task.key, "unavailable", &mark)? { return Ok(Found::Nothing); }
    let text = words::unavailable(&due.task.id, due.gate.tier, passes(kind), why);
    ops::notice(tx, &by, &due.task.id, &text, json!({"design_gate": "unavailable", "unavailable": mark, "why": why}), at).map(|_| Found::Told)
}

const NONE: &str = "no Design reviewer is chosen for this project, in its window's Supervisor tab.";

/// The card of a review of `due` by agent `agent`, its run `like` with its first words: the run and the card's ID.
/// Card and run are one write, so no card stands without a run and no slot is counted free twice.
pub(crate) fn start(tx: &Transaction, due: &Due, agent: &Agent, mut like: runs::Run, commits: &Commits, at: i64) -> Result<(String, String), String> {
    let (gate, task) = (&due.gate, &due.task);
    let by = author(tx, &gate.project)?;
    let paths = if gate.tier == 3 { gate.brief.as_ref().map(records::Brief::files).unwrap_or_default() } else { gate.scope.clone() };
    let text = words::assignment(&words::Review { id: &task.id, tier: gate.tier, paths: &paths, brief: gate.brief.as_ref(),
        commits: commits.as_ref().map(|(base, head)| (base.as_str(), head.as_str())), second: !looks(tx, gate)?.is_empty() });
    let card = ops::create(tx, &by, NewTask { title: format!("Review the design for {}", task.id), text,
        project: Some(gate.project.clone()), severity: Some(task.severity.clone()), ..NewTask::default() }, at)?;
    crate::supervisor::task_policy::mark_card(tx, &card)?;
    ops::set_budget(tx, &by, &card.id, Some(MINUTES), at)?;
    // never in TODO: Auto-Dispatcher takes its tasks there
    ops::move_to(tx, &by, &card.id, "IN PROGRESS", at)?;
    like.prompt = Some(words::first_words(&card.id, &task.id));
    let run = runs::add(tx, &like, std::slice::from_ref(&card.key), runs::Started::of(runs::How::Review), at)?;
    ops::log(tx, &task.key, &by, "told", &format!("{} reviews its design in {}.", agent.name, card.id), Some(&json!({"design_gate": "review",
        "card": card.key, "tier": gate.tier, "paths": paths})), at)?;
    tx.execute("UPDATE supervisor_design_gates SET blocker = ?2, owner_question = NULL WHERE task = ?1", (&gate.key, &card.key)).map_err(sql)?;
    Ok((card.id, run))
}

/// Whether the task's end without its review was said since it ended.
pub(super) fn landed_said(tx: &Transaction, key: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM events WHERE task = ?1 AND kind = 'comment' AND json_extract(data, '$.landed') = 1
        AND rowid > (SELECT coalesce(max(rowid), 0) FROM events WHERE task = ?1 AND kind = 'move'))", [key], |r| r.get(0)).map_err(sql)
}

/// What the task's agent hears once its design is given: who looks and when, or why none does.
pub(super) fn next(tx: &Transaction, gate: &Gate, task: &Task, at: i64) -> Result<String, String> {
    Ok(match free(tx, gate, task, at)? {
        Ok(agent) => format!("{} reviews it {}; the verdict comes as a comment on {}.", agent.name,
            if gate.tier == 3 { "within a minute" } else { "within a minute of its commit" }, task.id),
        Err((kind, why)) => words::unavailable(&task.id, gate.tier, passes(kind), &why),
    })
}

/// Where a design's review stands, for the owner's eyes; of one that does not start, why.
pub(super) fn state(tx: &Transaction, gate: &Gate, task: &Task, at: i64) -> Result<String, String> {
    if let Some(card) = live(tx, gate)? {
        let name = runs::last_of(tx, &card.key)?.map_or(card.owner_name, |r| r.agent_name);
        let then = if task.status == "DONE" { " What it still asks for becomes a task." } else { "" };
        return Ok(format!("{name} reviews it in {}.{then}", card.id));
    }
    if gate.status == "escalated" {
        return Ok(format!("It was reviewed and approved; its sign-off is yours, in {}.", slug(tx, gate.blocker.as_deref().unwrap_or_default())?));
    }
    if let Some(v) = standing(tx, gate)?.filter(|v| !v.approved) {
        return Ok(format!("{} asked for changes; its agent has not had them looked at again.", v.reviewer));
    }
    if gate.tier == 3 && (gate.brief.is_none() || !gate.uncovered().is_empty()) {
        return Ok("Its agent has not given the design yet.".into());
    }
    let agent = match (free(tx, gate, task, at)?, last_why(tx, gate)?) {
        (Err((_, why)), None) | (Err(("none" | "used", why)), _) => return Ok(format!("No review starts: {why}")),
        (_, Some(why)) => return Ok(format!("The last review ended without a verdict: {why} The reviewer looks once more.")),
        (Ok(agent), None) => agent,
    };
    // what only the start itself found: its folder, its hooks
    let place: Option<String> = tx.query_row("SELECT json_extract(data, '$.why') FROM events WHERE task = ?1 AND kind = 'comment' AND json_extract(data, '$.unavailable') = ?2",
        (&gate.key, once("place", gate)), |r| r.get(0)).optional().map_err(sql)?;
    if let Some(why) = place { return Ok(format!("No review starts: {why}")); }
    if task.status == "DONE" { return Ok("It was DONE before a review began.".into()); }
    let wait = (gate.deadline - at + 59) / 60;
    Ok(if gate.tier == 2 && wait > 0 && task.status != INTEGRATION { format!("Its agent has {wait} more minutes to have it reviewed; then {} looks.", agent.name) }
        else { format!("{} looks once the task is at work and its design is committed.", agent.name) })
}

/// The project's designs under review, and the tasks lately DONE without one, for the Supervisor screen.
pub(in crate::supervisor) fn shown(tx: &Transaction, project: &str, at: i64) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    for (gate, task) in super::open(tx, Some(project))? {
        out.push(json!({"task": task.id, "title": task.title, "state": state(tx, &gate, &task, at)?}));
    }
    out.extend(rows(tx, "SELECT t.slug, t.shown, e.text FROM events e JOIN tasks t ON t.id = e.task
        WHERE e.author = 'supervisor:' || ?1 AND e.author GLOB 'supervisor:*' AND e.at > ?2 AND json_extract(e.data, '$.landed') = 1
        ORDER BY e.at DESC LIMIT 20", (project, at - SHOWN), |r| Ok(json!({"task": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?, "state": r.get::<_, String>(2)?, "landed": true})))?
        .into_iter().filter(|l| !out.iter().any(|o| o["task"] == l["task"])).collect::<Vec<_>>());
    Ok(out)
}

#[cfg(test)]
#[path = "reviews_tests.rs"]
mod tests;
