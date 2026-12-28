// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A project's Boss as a caller (`terminum-boss.md` AC-319): the agent terminumd started in the project's seat, and
//! nothing else in that pane. It acts for the owner through a named list of tools; a manager's others are shown to it
//! and run in the owner's turn alone.

use rusqlite::Transaction;
use serde_json::Value;

use super::peer::{self, Peer};
use super::{reads, Actor, MANAGER_TOOLS, SUBAGENT};
use crate::app::Shared;
use crate::boss::seat::{self, Seat, State};
use crate::tasks::api::store;
use crate::tasks::ops;
use crate::tasks::tools::Who;
use crate::tmux::Server;

/// The tools a turn terminumd started runs, of those terminum has; reading and typing into sessions come with their own
/// cases (AC-330, AC-322).
const OWN: [&str; 8] = ["list_tasks", "get_task", "create_task", "update_task", "add_comment", "run_task", "list_runs", "get_dashboard"];
/// The most a `why` holds, in characters.
pub(crate) const WHY_MOST: usize = 300;
pub(crate) const WHY: &str = "why";
pub(crate) const WHY_ASKS: &str = "Required: one line the owner will read of why you do this.";

const OFF: &str = "The Boss is off.";
const NOT_THE_SEATS: &str = "This session is not the project's Boss: its agent was not started as the seat's.";
const NOT_FROM_PANE: &str = "Not done: this call does not come from the Boss's own pane.";
const NEEDS_WHY: &str = "why is required: one line the owner will read.";
const NOT_HIS_TO_ANSWER: &str = "This question is the owner's: prepare it with add_comment.";
const NOT_HIS_TURN: &str = "Not run: this turn is not the owner's.";

/// Whether the Boss finds `tool`: its own, and a manager's.
pub(crate) fn finds(tool: &str) -> bool {
    OWN.contains(&tool) || MANAGER_TOOLS.contains(&tool)
}

/// Whether a call of `tool` says why, for the owner to read.
pub(crate) fn says_why(tool: &str) -> bool {
    finds(tool) && !reads(tool)
}

/// Whether the call comes from the seat's own agent: a process under its pane whose program terminumd started, by
/// the command line it recorded. A peer the system does not name is not.
pub(super) async fn from_seat(seat: &Seat, server: &Server, pane: &str, peer: Option<Peer>) -> Result<(), String> {
    if !server.is_local() {
        return Err(NOT_THE_SEATS.into());
    }
    let above = peer::above(peer.unwrap_or_default(), server, pane).await.ok_or(NOT_FROM_PANE)?;
    if above.iter().any(|argv| crate::boss::start::is_that(argv, &seat.words)) { Ok(()) } else { Err(NOT_THE_SEATS.into()) }
}

/// One call of the seat's: its answer. One line of the log a call, with no argument's text. `other`: it names another
/// session than the main agent's, a subagent's.
pub(crate) async fn run(app: &Shared, key: &str, project: &str, other: bool, tool: &str, args: Value, why: Option<&str>) -> Result<String, String> {
    let done = answered(app, key, project, other, tool, args, why).await.map(|said| masked(&said));
    tracing::info!(event = "boss.tool", tool, project, ok = done.is_ok());
    done
}

/// An answer with secrets left out by their shape, as the message history keeps a prompt: each text of a JSON one by
/// itself, so its shape holds.
fn masked(said: &str) -> String {
    fn each(v: &mut Value) {
        match v {
            Value::String(s) => *s = crate::sent::redact(s),
            Value::Array(all) => all.iter_mut().for_each(each),
            Value::Object(all) => all.values_mut().for_each(each),
            _ => {}
        }
    }
    match serde_json::from_str::<Value>(said) {
        Ok(mut v) if v.is_object() || v.is_array() => {
            each(&mut v);
            v.to_string()
        }
        _ => crate::sent::redact(said),
    }
}

async fn answered(app: &Shared, key: &str, project: &str, other: bool, tool: &str, args: Value, why: Option<&str>) -> Result<String, String> {
    let (pane, of) = (key.to_string(), project.to_string());
    let actor = store(app, move |tx| actor(tx, &pane, &of)).await?;
    if !finds(tool) {
        return Err(no_tool(tool));
    }
    if says_why(tool) {
        if other {
            return Err(SUBAGENT.replace("manager's", "Boss's"));
        }
        check_why(why.or(args[WHY].as_str()))?;
    }
    // a manager's other tools, and an archive, wait for the owner's turn or his Confirm (AC-333)
    let archives = tool == "update_task" && !args["archive"].is_null();
    if !OWN.contains(&tool) || archives {
        return Err(NOT_HIS_TURN.into());
    }
    if let Some(id) = super::opt(&args, "id").map(str::to_string) {
        let (reach, runs) = (actor.clone(), tool == "run_task");
        store(app, move |tx| {
            super::in_project(tx, &reach, &id)?;
            if runs && asks_the_owner(tx, &id)? { Err(NOT_HIS_TO_ANSWER.into()) } else { Ok(()) }
        }).await?;
    }
    if MANAGER_TOOLS.contains(&tool) {
        return super::run(app, &actor, tool, &args).await;
    }
    let who = Who { conversation: None, key: key.into(), agent: "claude".into(), title: actor.name, project: Some(project.into()), dir: None, supervisor: false };
    crate::agentapi::task_tool_of(app, who, None, other, tool.into(), args).await
}

/// Whether task `id`, or a subtask its run would bring, waits or failed on a question no human answered: until the Boss
/// answers by a rule (AC-326), none of its runs goes on over one.
fn asks_the_owner(tx: &Transaction, id: &str) -> Result<bool, String> {
    let main = ops::get(tx, id)?;
    for t in std::iter::once(main.clone()).chain(crate::tasks::family::to_do(tx, &main.key)?) {
        if matches!(t.status.as_str(), "WAIT FOR HUMAN" | "FAILED") && ops::answers(tx, &t.id)?.is_some_and(|said| said.is_empty()) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The Boss of `project` at its pane `key`, read anew: Turn off takes the role away at the press (AC-318).
fn actor(tx: &Transaction, key: &str, project: &str) -> Result<Actor, String> {
    if seat::in_pane(tx, key)?.is_none_or(|s| s.state != State::On || s.project != project) {
        return Err(OFF.into());
    }
    let (user, name) = seat::user(tx, project)?;
    Ok(Actor { key: key.into(), project: project.into(), user, name })
}

fn check_why(why: Option<&str>) -> Result<(), String> {
    match why.map(str::trim) {
        Some(why) if !why.is_empty() && why.chars().count() <= WHY_MOST => Ok(()),
        _ => Err(NEEDS_WHY.into()),
    }
}

/// As the catalog says of a name that is no tool (cli/mcp_meta.rs).
fn no_tool(tool: &str) -> String {
    format!("No tool is named {tool:?}. search_tools finds a tool by what it does.")
}

/// What a call finds at a seat before its tool is looked at: a Boss turned off answers every call the same.
pub(super) fn on(seat: &Seat) -> Result<(), String> {
    if seat.state == State::On { Ok(()) } else { Err(OFF.into()) }
}

#[cfg(test)]
#[path = "boss_tests.rs"]
mod tests;
