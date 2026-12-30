// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The call a card of the Boss's holds for its owner's Confirm (`terminum-boss.md` AC-333): which calls it may be, what it
//! says in plain words, and what it relies on: each thing it names by its own ID, with the fields the call goes by.

use rusqlite::Transaction;
use serde_json::{json, Map, Value};

use super::boss::{may_reach, Call, WHY, WHY_MOST};
use super::bossturn::{self, Word};
use super::tasks::{agent_named, project_named};
use super::{arg, bossasked, opt, reads, schedules, setup};
use crate::boss::journal;
use crate::boss::led::Place;
use crate::dispatcher::{runs, waits};
use crate::tasks::{comments, ops, query};

/// The most characters of a call a card shows: the owner reads it whole before they press.
const MOST: usize = 12_000;
/// An argument's words within the card's sentence; the exact call stands below it.
const SHORT: usize = 120;
const TAKES: &str = "act: {tool, arguments}, one call of a tool that waits for the owner.";
pub(crate) const STALE: &str = "Changed since it was proposed.";

/// A call as a card keeps it.
pub(crate) struct Proposed {
    pub act: Value,
    pub says: String,
    pub relies: Value,
}

/// The call as it runs, exactly.
pub(super) fn exact(tool: &str, args: &Value) -> Value {
    json!({"tool": tool, "arguments": args})
}

/// The call that `act` holds, of the Boss of `project` in pane `key`, on the owner's Confirm; its `why`: its own, else the
/// card's `why`.
pub(crate) fn of(key: &str, project: &str, act: &Value, why: &str) -> Result<Call, String> {
    let fields = act.as_object().ok_or(TAKES)?;
    let tool = fields.get("tool").and_then(Value::as_str).ok_or(TAKES)?;
    let args = fields.get("arguments").cloned().unwrap_or_else(|| json!({}));
    if !args.is_object() || fields.keys().any(|name| !["tool", "arguments"].contains(&name.as_str())) {
        return Err(TAKES.into());
    }
    let why = args[WHY].as_str().map_or_else(|| journal::line(why, WHY_MOST), str::to_string);
    Ok(Call { key: key.into(), project: project.into(), other: false, word: Word::Confirm, tool: tool.into(), args, why: Some(why) })
}

/// `call` as a card may hold it: judged as at its run, and refused where the owner could not read all it does.
/// `session`: the title of the session it names.
pub(crate) fn proposed(tx: &Transaction, call: &Call, session: Option<&str>) -> Result<Proposed, String> {
    let (tool, act) = (call.tool.as_str(), exact(&call.tool, &call.args));
    if reads(tool) || !bossturn::waits(tool, &call.args) {
        return Err(format!("act: {tool} is no call for a card: {}", if reads(tool) { "it only reads." } else { "you may call it in any turn." }));
    }
    let mut unreadable = None;
    super::boss::texts(&act, &mut |text| {
        if crate::dispatcher::has_stray(text) { unreadable = Some("act has control or invisible characters."); }
        if crate::sent::redact(text) != text { unreadable = Some("act holds what looks like a secret: no card shows one, and the owner enters it on terminum's page."); }
    });
    if let Some(why) = unreadable {
        return Err(why.into());
    }
    let long = act.to_string().chars().count();
    if long > MOST {
        return Err(format!("act is {long} characters: a card shows at most {MOST}."));
    }
    let (actor, args) = may_reach(tx, call)?;
    let relies = relies(tx, &actor.project, tool, &args)?;
    Ok(Proposed { says: says(tx, &actor.project, tool, &args, session)?, act, relies })
}

/// Whether what `call` relies on is still `as_kept`. A thing that is gone is no change of it: its tool says so itself.
pub(crate) fn stands(tx: &Transaction, call: &Call, as_kept: &Value) -> Result<(), String> {
    match may_reach(tx, call).and_then(|(actor, args)| relies(tx, &actor.project, &call.tool, &args)) {
        Ok(now) if now != *as_kept => Err(STALE.into()),
        _ => Ok(()),
    }
}

/// What a task is to a call: which it is, what it asks, and how far it came.
fn task(tx: &Transaction, t: &ops::Task) -> Result<Value, String> {
    Ok(json!({"key": t.key, "project": t.project, "parent": t.parent, "status": t.status, "title": t.title, "text": ops::text_of(tx, &t.id)?, "archived": t.archived_at,
        "run": runs::last_of(tx, &t.key)?.map(|r| r.id), "asks": comments::last_question(tx, &t.key)?,
        "waits": waits::of_task(tx, &t.key)?.map(|w| (w.agent, w.at))}))
}

/// What the call goes by, each found as its tool finds it.
fn relies(tx: &Transaction, project: &str, tool: &str, args: &Value) -> Result<Value, String> {
    let mut on = Map::new();
    if ["update_task", "promote_queued_task", "stop_task", "move_task_to_project"].contains(&tool) {
        let t = ops::get(tx, arg(args, "id")?)?;
        let with = if ["promote_queued_task", "stop_task"].contains(&tool) { together(tx, &t)?.1 } else { query::subtasks(tx, &t.key)? };
        on.insert("tasks".into(), [&t].into_iter().chain(&with).map(|t| task(tx, t)).collect::<Result<Vec<_>, _>>()?.into());
    }
    if tool == "move_task_to_project" {
        on.insert("to".into(), project_named(tx, arg(args, "project")?)?.0.into());
    }
    if ["update_schedule", "delete_schedule", "run_schedule"].contains(&tool) {
        let s = schedules::named(tx, project, args)?;
        let mut kept = json!(s);
        if let Some(fields) = kept.as_object_mut() {
            fields.remove("last_due");                     // it fires by itself: that changes none of it
        }
        if tool == "run_schedule" {
            on.insert("agent".into(), json!(agent_named(tx, project, &s.agent)?));
            on.insert("ran".into(), json!(crate::tasks::schedules::last_run(tx, &s.id)?));    // run anew since, by anyone or by its clock
        }
        on.insert("schedule".into(), kept);
    }
    if let Some(named) = opt(args, "agent") {
        on.insert("agent".into(), json!(agent_named(tx, project, named)?));
    }
    if tool == "close_session" {
        let session = bossasked::asked(tx, project, args)?.session;
        let (tasks, run) = crate::boss::kept::work(tx, &session.key)?;
        on.insert("session".into(), json!({"key": session.key, "stay": crate::boss::lives::stay(tx, &session.key)?, "conversation": crate::boss::wakes::in_front(tx, project, &session.key)?, "tasks": tasks, "run": run.map(|r| r.id)}));
    }
    if tool == "update_project_setup" {
        let shown = setup::setup(tx, project)?;
        for name in args.as_object().into_iter().flatten().map(|(name, _)| if name.starts_with("memory") { "memory_limits" } else { name }) {
            on.insert(name.into(), shown["project"][name].clone());
        }
    }
    if tool == "set_supervisor_charter" {
        on.insert("charter".into(), json!(crate::supervisor::charter::revision(tx, project)?));
    }
    Ok(on.into())
}

/// The others a stop or a promotion of `t` reaches, and whether they wait for a slot: its press's tasks while it waits,
/// else its run's open ones.
fn together(tx: &Transaction, t: &ops::Task) -> Result<(bool, Vec<ops::Task>), String> {
    let waits = waits::of_task(tx, &t.key)?.is_some();
    let ids = if waits { waits::carried(tx, &t.key)? } else { runs::last_of(tx, &t.key)?.map(|r| r.open).unwrap_or_default() };
    Ok((waits, ids.iter().filter(|id| **id != t.id).map(|id| ops::get(tx, id)).collect::<Result<_, _>>()?))
}

/// Whether a card's call is about one of the tasks `keys`, or the session at `place` (AC-326's reversal).
pub(crate) fn is_about(relies: &Value, keys: &[String], place: Place) -> bool {
    let is = |value: &Value, name: Option<&str>| name.is_some() && value.as_str() == name;
    relies["tasks"].as_array().into_iter().flatten().any(|t| keys.iter().any(|key| is(&t["key"], Some(key))))
        || is(&relies["session"]["key"], place.pane) || is(&relies["session"]["conversation"], place.conversation)
}

/// The call in plain words, from what it names as it stands now.
fn says(tx: &Transaction, project: &str, tool: &str, args: &Value, session: Option<&str>) -> Result<String, String> {
    let given = |name: &str| journal::line(opt(args, name).unwrap_or_default(), SHORT);
    // what a change sets, each field by its name
    let sets = |but: &str| args.as_object().into_iter().flatten().filter(|(name, _)| *name != but && *name != WHY)
        .map(|(name, value)| format!("{} → {}", name.replace('_', " "), match value.as_str().map(|text| journal::line(text, SHORT)).as_deref() { Some("") => "none".into(), Some(text) => format!("“{text}”"), None => value.to_string() }))
        .collect::<Vec<_>>().join("; ");
    let of_task = || { let t = ops::get(tx, arg(args, "id")?)?; let n = query::subtasks(tx, &t.key)?.len();
        Ok::<_, String>((format!("{} “{}”", t.id, journal::line(&t.title, SHORT)), match n { 0 => String::new(), 1 => ", with its subtask,".into(), n => format!(", with its {n} subtasks,") })) };
    // each task that a stop or a promotion reaches: whether they wait, whether there are several, their names
    let of_all = || { let t = ops::get(tx, arg(args, "id")?)?; let (waits, others) = together(tx, &t)?;
        Ok::<_, String>(((waits, !others.is_empty()), [&t].into_iter().chain(&others).map(|t| format!("{} “{}”", t.id, journal::line(&t.title, SHORT))).collect::<Vec<_>>().join(", "))) };
    let of_schedule = || schedules::named(tx, project, args).map(|s| format!("{} “{}” ({})", s.key, journal::line(&s.title, SHORT), s.words()));
    Ok(match tool {
        "update_task" => { let (t, _) = of_task()?; format!("Archive {t}: {}. Its DONE subtasks go with it; Bring back returns it.", given("reason").trim_end_matches('.')) }
        "promote_queued_task" => format!("Move {} to the front of its agent's queue.", of_all()?.1),
        "stop_task" => { let ((waits, more), all) = of_all()?; let why = given(WHY);
            format!("{} {all}: {}. {}", if waits { "Call off the waiting run of" } else { "Stop the run of" }, why.trim_end_matches('.'), if waits { "Nothing starts." } else if more { "They go back to TODO." } else { "It goes back to TODO." }) }
        "move_task_to_project" => { let (t, with) = of_task()?; format!("Move {t}{with} to the project {}.", project_named(tx, arg(args, "project")?)?.1) }
        "create_agent" => format!("Add an agent to the pool: {}. Its command runs in your login shell at each start.", sets("")),
        "update_agent" => format!("Change the pool's agent {}: {}.{}", given("agent"), sets("agent"), if args["command"].is_null() { "" } else { " Its command runs in your login shell at each start." }),
        "delete_agent" => format!("Take the agent {} out of the pool.", given("agent")),
        "create_schedule" => format!("Add a routine: {}. Its runs say its words are the Boss's.", sets("")),
        "update_schedule" => format!("Change the routine {}: {}.", of_schedule()?, sets("schedule")),
        "delete_schedule" => format!("Delete the routine {}. Its tasks stay.", of_schedule()?),
        "run_schedule" => format!("Run the routine {} now.", of_schedule()?),
        "close_session" => format!("Close the session {}{}: its terminal ends, with what runs in it.", given("session"), session.map(|title| format!(" “{}”", journal::line(title, SHORT))).unwrap_or_default()),
        "update_project_setup" => format!("Change the project's setup: {}.", sets("")),
        "set_supervisor_charter" => "Write the charter of the project's Supervisor, which is off.".into(),
        // what no arm names has no words here, nor in `relies`
        other => return Err(format!("act: no card holds a call of {other}.")),
    })
}
