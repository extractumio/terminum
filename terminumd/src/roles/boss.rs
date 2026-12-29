// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A project's Boss as a caller (`terminum-boss.md` AC-319): the agent terminumd started in the project's seat, and
//! nothing else in that pane. It acts for the owner through a named list of tools; a manager's others are shown to it
//! and run in the owner's turn alone.

use rusqlite::Transaction;
use serde_json::Value;

use super::peer::{self, Peer};
use super::{bossfiles, bossfind, bossknows, bossread, reads, Actor, MANAGER_TOOLS, SUBAGENT};
use crate::app::Shared;
use crate::boss::seat::{self, Seat, State};
use crate::tasks::api::store;
use crate::tasks::groom::NO_PARENT;
use crate::tasks::tools::Who;
use crate::tmux::Server;

/// The tools a turn terminumd started runs, of those terminum has, beside its own (`READING`); typing into sessions comes
/// with its own case (AC-322).
const OWN: [&str; 10] = ["list_tasks", "get_task", "create_task", "update_task", "add_comment", "run_task", "list_runs", "get_dashboard", "list_sessions", "get_session"];
/// What reads its project's sessions and files, and its card of a session: the Boss's alone (AC-330, AC-331).
pub(crate) const READING: [&str; 7] = ["get_history", "get_item", "search_history", NOTE, "list_files", "read_file", "search_files"];
const NOTE: &str = "note";
/// The most a `why` holds, in characters.
pub(crate) const WHY_MOST: usize = 300;
pub(crate) const WHY: &str = "why";
pub(crate) const WHY_ASKS: &str = "Required: one line the owner will read of why you do this.";

const OFF: &str = "The Boss is off.";
const NOT_THE_SEATS: &str = "This session is not the project's Boss: its agent was not started as the seat's.";
const NOT_FROM_PANE: &str = "Not done: this call does not come from the Boss's own pane.";
const NEEDS_WHY: &str = "why is required: one line the owner will read.";
const NOT_HIS_TURN: &str = "Not run: this turn is not the owner's.";

/// Whether the Boss finds `tool`: its own, and a manager's.
pub(crate) fn finds(tool: &str) -> bool {
    OWN.contains(&tool) || READING.contains(&tool) || MANAGER_TOOLS.contains(&tool)
}

/// Whether a call of `tool` says why, for the owner to read.
pub(crate) fn says_why(tool: &str) -> bool {
    finds(tool) && !reads(tool) && !READING.contains(&tool)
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
    // a file's lines are masked before they are numbered: a number after "password:" is no value
    let done = answered(app, key, project, other, tool, args, why).await.map(|said| if tool == "read_file" { said } else { masked(&said) }).map_err(|said| masked(&said));
    tracing::info!(event = "boss.tool", tool, project, ok = done.is_ok());
    done
}

/// An answer with secrets left out by their shape, as the message history keeps a prompt: text by text where it is
/// JSON, under a line of words or none.
fn masked(said: &str) -> String {
    let json = |text: &str| {
        let mut v = serde_json::from_str::<Value>(text).ok().filter(|v| v.is_object() || v.is_array())?;
        crate::sent::redact_json(&mut v);
        Some(v.to_string())
    };
    let under = || said.split_once('\n').and_then(|(words, rest)| Some(format!("{}\n{}", crate::sent::redact(words), json(rest)?)));
    json(said).or_else(under).unwrap_or_else(|| crate::sent::redact(said))
}

async fn answered(app: &Shared, key: &str, project: &str, other: bool, tool: &str, args: Value, why: Option<&str>) -> Result<String, String> {
    let may = may_run(other, tool, &args, why);
    // the task it names, and the one it would put it under
    let named: Vec<String> = ["id", "parent"].into_iter().filter_map(|k| super::opt(&args, k)).filter(|id| *id != NO_PARENT).map(str::to_string).collect();
    let (pane, of) = (key.to_string(), project.to_string());
    let actor = store(app, move |tx| {
        let actor = actor(tx, &pane, &of)?;
        may?;
        named.iter().try_for_each(|id| super::in_project(tx, &actor, id).map(drop))?;
        Ok(actor)
    }).await?;
    match tool {
        "get_session" => return bossknows::session(app, &actor, &args).await,
        "get_history" => return bossread::history(app, &actor, &args).await,
        "get_item" => return bossread::item(app, &actor, &args).await,
        "search_history" => return bossfind::search(app, &actor, &args).await,
        NOTE => return bossknows::note(app, &actor, &args).await,
        "list_files" => return bossfiles::list(app, &actor, &args).await,
        "read_file" => return bossfiles::file(app, &actor, &args).await,
        "search_files" => return bossfiles::search(app, &actor, &args).await,
        _ => {}
    }
    if MANAGER_TOOLS.contains(&tool) {
        return super::run(app, &actor, tool, &args).await;
    }
    let who = Who { conversation: None, key: key.into(), agent: "claude".into(), title: actor.name, project: Some(project.into()), dir: None, supervisor: false };
    crate::agentapi::task_tool_of(app, who, None, other, tool.into(), args).await
}

/// What of a call is judged by its words alone.
fn may_run(other: bool, tool: &str, args: &Value, why: Option<&str>) -> Result<(), String> {
    if !finds(tool) {
        return Err(no_tool(tool));
    }
    if other && (says_why(tool) || tool == NOTE) {
        return Err(SUBAGENT.replace("manager's", "Boss's"));
    }
    if says_why(tool) {
        check_why(why.or(args[WHY].as_str()))?;
    }
    // a manager's other tools, and an archive, wait for the owner's turn or his Confirm (AC-333)
    let archives = tool == "update_task" && !args["archive"].is_null();
    if (OWN.contains(&tool) || READING.contains(&tool)) && !archives { Ok(()) } else { Err(NOT_HIS_TURN.into()) }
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
