// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A manager's runs (`terminum-agents.md` AC-179): it starts its project's tasks on the pool's agents as a human's
//! RUN does, through Dispatcher, answers and goes on, stops; and reads what runs and the project's numbers.

use serde_json::{json, Value};

use super::{arg, in_project, opt, supervisor, yes, Actor, DATA};
use crate::app::Shared;
use crate::boss::{answers::Answer, led};
use crate::dispatcher::api::Asked;
use crate::dispatcher::{runs, waits};
use crate::tasks::api::store;
use crate::tasks::{agents, ops};
use crate::tasks::voice::Voice;

pub async fn list_runs(app: &Shared, actor: &Actor) -> Result<String, String> {
    let project = actor.project.clone();
    let listed = store(app, move |tx| {
        let waits: Vec<Value> = ops::rows(tx, &format!("SELECT t.slug, a.name FROM run_waits w JOIN tasks t ON t.id = w.task LEFT JOIN agents a ON a.id = w.agent_id WHERE w.project = ?1 AND w.after IS NULL ORDER BY {}", waits::ORDER),
                                          [&project], |r| Ok(json!({"task": r.get::<_, String>(0)?, "waits_for": r.get::<_, Option<String>>(1)?})))?;
        // a wait for other tasks holds no slot: it names them, and those a human must RUN first (terminum-dispatcher.md AC-210)
        let after: Vec<(String, String, String)> = ops::rows(tx, &format!("SELECT w.task, t.slug, {} FROM run_waits w JOIN tasks t ON t.id = w.task
            WHERE w.project = ?1 AND w.after IS NOT NULL ORDER BY w.at, w.rowid", waits::AFTER_IDS), [&project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let keys: Vec<&str> = after.iter().map(|(k, _, _)| k.as_str()).collect();
        let mut needs: std::collections::HashMap<String, Vec<String>> = crate::dispatcher::after::needing_run(tx, Some(&keys), false)?.into_iter().map(|n| (n.key, n.tasks)).collect();
        let for_tasks: Vec<Value> = after.into_iter().map(|(key, task, on)| json!({"task": task, "waits_for": serde_json::from_str::<Value>(&on).unwrap_or_default(),
            "needs_a_run": needs.remove(&key).unwrap_or_default()})).collect();
        let live: Vec<Value> = runs::live(tx)?.into_iter().filter(|r| r.project == project && r.holds_slot()).map(|r| json!({
            "run": r.id, "kind": if r.ad_hoc() { "session" } else { "task" }, "tasks": r.ids, "open": r.open, "status": r.status, "agent": r.agent_name,
            "state": r.state.label(), "session": r.pane_key, "working": !r.turn_ended, "asked_a_human": r.asked,
        })).collect();
        Ok(json!({"runs": live, "waiting_for_a_slot": waits, "waiting_for_tasks": for_tasks}))
    }).await?;
    Ok(format!("{DATA}\n{listed}"))
}

/// The agent of `project`'s pool named `named`: by its name, else its id.
pub fn agent_named(tx: &rusqlite::Transaction, project: &str, named: &str) -> Result<agents::Agent, String> {
    let mut all = agents::of_project(tx, project)?;
    match all.iter().position(|a| a.name == named).or_else(|| all.iter().position(|a| a.id == named)) {
        Some(i) => Ok(all.swap_remove(i)),
        None => Err(format!("Your project's pool has no agent {named:?}: {}.", agents::names(&all))),
    }
}

/// How run_task's answer begins where nothing was started.
pub(super) const NOT_STARTED: &str = "Not started:";
/// What run_task's answer says after the task's ID where the start waits for a slot.
pub(super) const WAITS: &str = " waits for a slot: ";

pub async fn run_task(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    run_by(app, actor, args, None).await
}

/// `run_task`; `by_rule`: the Boss's answer to the owner's question the task waits with (terminum-boss.md AC-326).
pub(super) async fn run_by(app: &Shared, actor: &Actor, args: &Value, by_rule: Option<Answer>) -> Result<String, String> {
    let id = arg(args, "id")?.to_string();
    let (b, wanted, named) = (actor.clone(), id.clone(), opt(args, "agent").map(str::to_string));
    let agent = store(app, move |tx| {
        in_project(tx, &b, &wanted)?;
        named.map(|n| agent_named(tx, &b.project, &n)).transpose()
    }).await?;
    let comment = args["comment"].as_str().map(crate::plans::rules::clean).filter(|c| !c.trim().is_empty());
    let comment = match &by_rule {
        Some(answer) => Some(answer.said(&comment.ok_or("comment is required with question: the answer its agent reads.")?)),
        None => comment,
    };
    let (name, conversation) = (agent.as_ref().map(|a| a.name.clone()), app.hooks.session(&actor.key).map(|(_, session)| session));
    // what a session that took the Boss's words starts is the Boss's work (terminum-boss.md AC-327)
    let key = actor.key.clone();
    let led = store(app, move |tx| led::took(tx, led::Place { conversation: conversation.as_deref(), pane: Some(&key) })).await?;
    let asked = Asked { fresh: yes(args, "fresh"), queue: yes(args, "queue"), reopen: yes(args, "reopen"), led, by_rule };
    let done = crate::dispatcher::api::press_by_manager(app, &id, &actor.user, agent.map(|a| a.id), comment, asked).await?;
    let on = name.map(|n| format!(" on {n}")).unwrap_or_default();
    Ok(if let Some(words) = done["waits"].as_str() {
        format!("{id}{WAITS}{words}")
    } else if let Some(words) = done["full"]["words"].as_str() {
        format!("{NOT_STARTED} {words} Nothing waits: call run_task again with queue \"yes\" to wait for a slot, or choose another agent.")
    } else {
        format!("{id} runs{on}: a worker's session has it. list_runs shows its state; get_task its result or its questions, which run_task answers with comment.")
    })
}

/// Moves an existing press, never starts one: scope, order and history share admission's store transaction (AC-169).
pub async fn promote_queued_task(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    promote_queued(app, actor, args, false).await
}

pub(super) async fn promote_queued(app: &Shared, actor: &Actor, args: &Value, supervised: bool) -> Result<String, String> {
    let (b, id) = (actor.clone(), arg(args, "id")?.to_string());
    let result = store(app, move |tx| {
        let t = in_project(tx, &b, &id)?;
        let gone = || format!("{} waits no more: it started, or its wait was called off.", t.id);
        let w = waits::of_task(tx, &t.key)?.ok_or_else(|| format!("{} has no waiting run of its own: use a queued primary task from list_runs.", t.id))?;
        if supervised {
            supervisor::require(tx, &b.key, &b.project, "promote_queued_task")?;
            crate::supervisor::task_policy::check(tx, &t, ops::now())?;
            if w.scheduled {
                return Err("The Supervisor cannot promote a schedule's task.".into());
            }
            supervisor::author(tx, &b.project)?;
        }
        if w.project != b.project {
            return Err(format!("{}'s wait is outside your project.", t.id));
        }
        if t.archived_at.is_some() || t.status != w.status { return Err(gone()); }
        let a = agents::in_project(tx, &w.agent, &b.project)?.ok_or_else(gone)?;
        let line = waits::of_agent(tx, &w.agent)?;
        // the front of its own kind: a wait that is no schedule's task stops behind those that are (terminum-schedules.md AC-161)
        let front = if w.scheduled { 0 } else { line.iter().filter(|x| x.scheduled).count() };
        let mut order: Vec<String> = line.into_iter().map(|x| x.task).collect();
        let moved = order.get(front) != Some(&t.key);
        if moved && supervised
            && crate::supervisor::action_tasks::divert(tx, &t.project, &t.key, Some(&b.key), crate::supervisor::breakers::Wanted::Promote, ops::now())?
        {
            return Ok(None);
        }
        if moved {
            order.retain(|key| key != &t.key);
            order.insert(front, t.key.clone());
            waits::reorder(tx, &w.agent, &order)?;
            let at = ops::now();
            let event = ops::log(tx, &t.key, &b.user, "why", &format!("{} moved it to the front of {}'s queue.", b.name, a.name), None, at)?;
            if supervised { crate::supervisor::action_tasks::record_run(tx, &t, Some(&b.key), &event, "", at)?; }
        }
        Ok(Some((t.id, a.name, moved, front > 0)))
    }).await?;
    let (id, name, moved, behind) = result.ok_or(crate::supervisor::breakers::NOT_DONE)?;
    if moved { crate::tasks::api::told(app, &id); }
    Ok(format!("{id} {} at the front of {name}'s queue{}. It starts when there is room.", if moved { "is now" } else { "is already" }, if behind { ", behind its schedules' tasks" } else { "" }))
}

pub async fn stop_task(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let id = arg(args, "id")?.to_string();
    let why = reason(args, "why")?;
    let (scope, actor) = (actor.clone(), actor.clone());
    let stopped = crate::dispatcher::letgo::gave_up_checked(app, &id, crate::dispatcher::letgo::Giver::Manager, move |tx, wanted| {
        in_project(tx, &scope, wanted)?;
        // stopped, its run's tasks would leave the queue: one held there is the owner's to take out (terminum-boss.md AC-327)
        let run = runs::last_of(tx, &ops::key_of(tx, wanted)?)?.map(|r| r.open).unwrap_or_default();
        run.iter().try_for_each(|id| crate::integrate::held::keeps(tx, &ops::get(tx, id)?))
    }, move |tx, ids| {
        for id in ids {
            let (key, at) = (ops::key_of(tx, id)?, ops::now());
            ops::log(tx, &key, &actor.user, "why", &format!("{} stopped it.", actor.name), None, at)?;
            crate::tasks::comments::comment_as(tx, &actor.user, Some(Voice::of(&actor.user)), id, &why, at)?;
        }
        Ok(())
    }).await?;
    Ok(format!("Stopped: {}. It waits in TODO; its slot is free. Its window stays, and an agent still working there goes on: close_session ends it.", stopped.join(", ")))
}

pub async fn dashboard(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let (tab, period, project) = (args["tab"].as_str().unwrap_or("system").to_string(), crate::dashboard::Period::of(args["period"].as_str().unwrap_or("")), actor.project.clone());
    let colors = crate::messages::api::colors(app);
    let numbers = store(app, move |tx| crate::dashboard::numbers(tx, crate::inputs::now_ms(), &tab, period, Some(&project), &colors)).await?;
    Ok(numbers.to_string())
}

/// A required reason, cleaned, at most `REASON_MOST` characters.
fn reason(args: &Value, key: &str) -> Result<String, String> {
    let said = crate::plans::rules::clean(arg(args, key)?);
    if said.chars().count() > crate::tasks::attrs::REASON_MOST {
        return Err(format!("{key}: at most {} characters.", crate::tasks::attrs::REASON_MOST));
    }
    Ok(said)
}

/// The project `named` names: its ID letters, its name, or its key; Default is no project to move to.
fn project_named(tx: &rusqlite::Transaction, named: &str) -> Result<(String, String), String> {
    let all = ops::rows(tx, "SELECT id, name, prefix FROM projects WHERE is_default = 0 ORDER BY place", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<String>>(2)?)))?;
    all.iter().find(|(id, name, prefix)| id == named || prefix.as_deref().is_some_and(|p| p.eq_ignore_ascii_case(named)) || name.eq_ignore_ascii_case(named))
        .map(|(id, name, _)| (id.clone(), name.clone()))
        .ok_or_else(|| format!("No project {named:?}: name one by its ID letters or its name: {}.",
            all.iter().map(|(_, name, prefix)| format!("{} ({name})", prefix.as_deref().unwrap_or("?"))).collect::<Vec<_>>().join(", ")))
}

/// A task of the manager's project, its subtasks with it, to another project (AC-295): each takes that project's
/// next free ID, the ID it had still finds it; its session unlinked; the reason the manager's comment on it.
pub async fn move_task_to_project(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let (id, named) = (arg(args, "id")?.to_string(), arg(args, "project")?.to_string());
    let reason = reason(args, "reason")?;
    let b = actor.clone();
    let (was, moved, kids, name) = store(app, move |tx| {
        let t = in_project(tx, &b, &id)?;
        let (to, name) = project_named(tx, &named)?;
        if to == t.project {
            return Err(format!("{} is in {name} already.", t.id));
        }
        if let Some(up) = &t.parent {
            return Err(format!("{} is a subtask of {up}: move {up}, or take it out with update_task parent \"none\" first.", t.id));
        }
        let kids = crate::tasks::query::subtasks(tx, &t.key)?;
        for m in std::iter::once(&t).chain(&kids) {
            // what runs, waits for a slot or is queued to integrate stays in its project's queues: called off first
            if runs::holding(tx, &m.key)?.is_some() || waits::of_task(tx, &m.key)?.is_some() {
                return Err(format!("{} runs or waits to run: stop_task first, then move it.", m.id));
            }
            if crate::tasks::integration_queue::entry_of(tx, &m.key)?.is_some() {
                return Err(format!("{} is queued to integrate: let it land or withdraw it first.", m.id));
            }
        }
        let at = ops::now();
        // a session stands in one project (terminum-kanban.md AC-113): every one the family held stays here, unlinked;
        // the board's move unlinks the task's own, a subtask's first
        for kid in kids.iter().filter(|k| k.session.is_some()) {
            ops::link(tx, &b.user, &kid.key, None, at)?;
        }
        ops::change_project(tx, &b.user, &t.id, &to, Some("unlink"), at)?;
        let moved: String = tx.query_row("SELECT slug FROM tasks WHERE id = ?1", [&t.key], |r| r.get(0)).map_err(ops::sql)?;
        // the reason is not the manager's word to the new project's workers: never carried into a run's prompt (AC-209)
        crate::tasks::comments::comment_as(tx, &b.user, None, &moved, &format!("Moved from {} by its manager: {reason}", t.id), at)?;
        let kids: Vec<String> = crate::tasks::query::subtasks(tx, &t.key)?.into_iter().map(|k| k.id).collect();
        Ok((t.id, moved, kids, name))
    }).await?;
    for card in std::iter::once(&moved).chain(&kids) {
        crate::tasks::api::told(app, card);
    }
    let with = if kids.is_empty() { String::new() } else { format!(", with its subtasks {}", kids.join(", ")) };
    Ok(format!("{was} is {moved} in {name} now{with}; {was} still finds it. It is outside your project from now on: its new project's manager or a human runs it."))
}
