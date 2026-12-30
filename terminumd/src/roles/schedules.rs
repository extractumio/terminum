// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A manager's hand on its project's schedules (`terminum-agents.md` AC-180, `terminum-schedules.md` AC-182): made,
//! changed, deleted by the board's own rules (tasks/schedules.rs), its author shown on the card; and run now.

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::tasks::agent_named;
use super::{arg, number, opt, text, Actor, DATA};
use crate::app::Shared;
use crate::boss::led;
use crate::tasks::api::store;
use crate::tasks::ops;
use crate::tasks::recheck::said;
use crate::tasks::schedules::{self, Given, Schedule};

/// `project`'s schedule `args` name: by its key (SCH-1), else its id.
pub(super) fn named(tx: &Transaction, project: &str, args: &Value) -> Result<Schedule, String> {
    let named = arg(args, "schedule")?;
    schedules::all(tx)?.into_iter().find(|s| s.project == project && (s.key.eq_ignore_ascii_case(named) || s.id == named))
        .ok_or_else(|| format!("Your project has no schedule {named:?}: list_schedules shows them."))
}

pub async fn list(app: &Shared, actor: &Actor) -> Result<String, String> {
    let project = actor.project.clone();
    let listed: Vec<Value> = store(app, move |tx| Ok(schedules::listed(tx, ops::now())?.into_iter().filter(|s| s["project"] == project.as_str()).collect())).await?;
    Ok(format!("{DATA}\n{}", json!(listed)))
}

/// The body the board's own rules judge: `args` over what the schedule `was`, in the manager's project.
fn body(tx: &Transaction, actor: &Actor, args: &Value, was: Option<&Schedule>) -> Result<Value, String> {
    let agent = match opt(args, "agent") {
        Some(named) => Some(agent_named(tx, &actor.project, named)?.id),
        None => was.map(|s| s.agent.clone()),
    };
    // a new cadence takes the place of the old one, whichever kind it was
    let (cron, once) = (opt(args, "cron").map(str::to_string), number(args, "once_at", 0..=i64::MAX)?);
    let (cron, once) = if cron.is_some() || once.is_some() { (cron, once) } else { (was.and_then(|s| s.cron.clone()), was.and_then(|s| s.once_at)) };
    let paused = match args["paused"].as_str() {
        Some(p) => p == "yes",
        None => was.is_some_and(|s| s.paused),
    };
    Ok(json!({
        "title": text(args, "title", was.map(|s| s.title.as_str())), "body": text(args, "text", was.map(|s| s.body.as_str())), "project": actor.project,
        "severity": text(args, "severity", was.map(|s| s.severity.as_str())), "agent": agent, "cron": cron, "once_at": once,
        "budget_minutes": number(args, "budget_minutes", 1..=i64::MAX)?.or(was.map(|s| s.budget_seconds / 60)), "paused": paused,
    }))
}

pub async fn create(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let (b, args, led) = (actor.clone(), args.clone(), led::caller(app, &actor.key).await?);
    let done = store(app, move |tx| {
        let now = ops::now();
        let given = Given::of(tx, &body(tx, &b, &args, None)?, now)?;
        let (id, key) = schedules::add(tx, &b.user, &given, now)?;
        if led { schedules::led(tx, &id)?; }
        said(tx, format!("{key} is made: {}. Its card names you as its author; run_schedule runs it now.", given.as_schedule().words()))
    }).await?;
    crate::tasks::schedulesapi::heard(app);
    Ok(done)
}

pub async fn update(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let (b, args, led) = (actor.clone(), args.clone(), led::caller(app, &actor.key).await?);
    let done = store(app, move |tx| {
        let now = ops::now();
        let was = named(tx, &b.project, &args)?;
        let given = Given::of(tx, &body(tx, &b, &args, Some(&was))?, now)?;
        if schedules::change(tx, &b.user, &was.id, &given, now)? {
            crate::dispatcher::fire::called_off(tx, &was.id, "Its schedule was paused.")?;
        }
        if led { schedules::led(tx, &was.id)?; }
        said(tx, format!("{} is changed: its next firing takes it.", was.key))
    }).await?;
    crate::tasks::api::told(app, "");
    crate::tasks::schedulesapi::heard(app);
    Ok(done)
}

pub async fn delete(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let (b, args) = (actor.clone(), args.clone());
    let done = store(app, move |tx| {
        let was = named(tx, &b.project, &args)?;
        schedules::remove(tx, &was.id, ops::now())?;
        crate::dispatcher::fire::called_off(tx, &was.id, "Its schedule was deleted.")?;
        said(tx, format!("{} is deleted; its tasks and firings stay.", was.key))
    }).await?;
    crate::tasks::api::told(app, "");
    crate::tasks::schedulesapi::heard(app);
    Ok(done)
}

pub async fn run_now(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let (b, args) = (actor.clone(), args.clone());
    let s = store(app, move |tx| named(tx, &b.project, &args)).await?;
    let task = crate::dispatcher::fire::now(app, &s.id, &actor.name, Some((&actor.user, led::caller(app, &actor.key).await?))).await?;
    let wanted = task.clone();
    let status = store(app, move |tx| Ok(ops::get(tx, &wanted)?.status)).await?;
    Ok(format!("{} ran now: its task {task} is {status}. list_runs shows its run; get_task its result.", s.key))
}
