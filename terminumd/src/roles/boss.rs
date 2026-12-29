// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A project's Boss as a caller (`terminum-boss.md` AC-319): the agent terminumd started in the project's seat, and
//! nothing else in that pane. It acts for the owner through a named list of tools; a manager's others are shown to it
//! and run in the owner's turn alone.

use rusqlite::Transaction;
use serde_json::Value;

use super::peer::{self, Peer};
use super::{reads, Actor, MANAGER_TOOLS, SUBAGENT};
use crate::app::Shared;
use crate::boss::journal::{self, New, Outcome, ACT};
use crate::boss::seat::{self, Seat, State};
use crate::tasks::api::store;
use crate::tasks::groom::NO_PARENT;
use crate::tasks::ops;
use crate::tasks::tools::Who;
use crate::tasks::voice::BOSS;
use crate::tmux::Server;

/// The tools a turn terminumd started runs, of those terminum has; reading and typing into sessions come with their own
/// cases (AC-330, AC-322).
const OWN: [&str; 8] = ["list_tasks", "get_task", "create_task", "update_task", "add_comment", "run_task", "list_runs", "get_dashboard"];
/// Of the tools that act, those whose act a person can take back; every other act's row says it cannot be undone.
const UNDONE: [&str; 3] = ["create_task", "update_task", "add_comment"];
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
    OWN.contains(&tool) || MANAGER_TOOLS.contains(&tool)
}

/// Whether a call of `tool` acts: it is a row of the journal, done or refused (AC-321).
fn acts(tool: &str) -> bool {
    finds(tool) && !reads(tool)
}

/// Whether a call of `tool` says why, for the owner to read.
pub(crate) fn says_why(tool: &str) -> bool {
    acts(tool)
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

/// A call of the seat's agent. `other`: it names another session than the main agent's, a subagent's.
#[derive(Clone)]
pub(crate) struct Call {
    pub key: String,
    pub project: String,
    pub other: bool,
    pub tool: String,
    pub args: Value,
    pub why: Option<String>,
}

/// One call of the seat's: its answer. One line of the log a call, with no argument's text.
pub(crate) async fn run(app: &Shared, call: Call) -> Result<String, String> {
    let (tool, project, a) = (call.tool.clone(), call.project.clone(), app.clone());
    // in a task of its own: a caller that goes away does not cut an act off from its row of the journal
    let done = tokio::spawn(async move { answered(&a, call).await }).await.unwrap_or_else(|_| Err("terminum could not answer the call.".into()));
    let done = done.map(|said| masked(&said)).map_err(|said| masked(&said));
    tracing::info!(event = "boss.tool", tool, project, ok = done.is_ok());
    done
}

/// A call judged, and one that acts opened as a row of the journal (AC-321), in one transaction: nothing acts without
/// a row, and one refused here has its row whole. The row's end is written in the act's own transaction where the act
/// is one, else here once it is answered: a terminumd that ends between leaves a row that says no end was recorded.
async fn answered(app: &Shared, call: Call) -> Result<String, String> {
    let (c, may, session) = (call.clone(), may_run(&call), session_named(app, &call.args));
    let (judged, row, before) = store(app, move |tx| {
        let judged = may_reach(tx, &c, may);
        let row = acts(&c.tool).then(|| {
            // on whom: the task it names, or the session; words that name neither are no subject
            let task = super::opt(&c.args, "id").or(super::opt(&c.args, "task")).and_then(|id| ops::get(tx, id).ok()).map(|t| t.id);
            let subject = task.or(session);
            let new = New { kind: ACT, what: &c.tool, subject: subject.as_deref(), why: c.why.as_deref().or(c.args[WHY].as_str()), typed: None, lasting: !UNDONE.contains(&c.tool.as_str()) };
            let row = journal::open(tx, &c.project, &new, ops::now())?;
            if let Err(why) = &judged {
                journal::end(tx, row, Outcome::Refused, &without_text(why, &c.args), None, ops::now())?;
            }
            Ok::<i64, String>(row)
        }).transpose()?;
        Ok((judged, row, super::last_event(tx)?))
    }).await?;
    let (actor, args) = judged?;
    let done = if MANAGER_TOOLS.contains(&call.tool.as_str()) {
        super::run(app, &actor, &call.tool, &args).await
    } else {
        let who = Who { conversation: None, key: call.key.clone(), agent: "claude".into(), title: actor.name, project: Some(call.project.clone()), dir: None, supervisor: false };
        crate::agentapi::task_tool_of(app, who, None, call.other, call.tool.clone(), args, row).await
    };
    if let Some(row) = row {
        let said = done.clone();
        if let Err(error) = store(app, move |tx| ended(tx, row, &call, said, before)).await {
            tracing::error!(event = "boss.journal", row, %error);
        }
    }
    done
}

/// The end of a call's row, where its act has not written it.
fn ended(tx: &Transaction, row: i64, call: &Call, done: Result<String, String>, before: i64) -> Result<bool, String> {
    let (outcome, words) = match done {
        Ok(said) if !said.starts_with(super::tasks::NOT_STARTED) => (Outcome::Done, said),
        Ok(said) | Err(said) => {
            let words = without_text(&said, &call.args);
            // a run's comment is kept before its start is judged (terminum-dispatcher.md AC-122): its refusal hides none
            match left(tx, call, before)?.as_slice() {
                [] => (Outcome::Refused, words),
                kinds if kinds.iter().any(|k| k == "comment") => (Outcome::Partly, format!("Its comment stays on the task. {words}")),
                _ => (Outcome::Partly, format!("What it changed before that stays in the task's history. {words}")),
            }
        }
    };
    journal::end(tx, row, outcome, &words, None, ops::now())
}

/// What the Boss wrote on the task a run names since event `before`: the kinds of its events. The other tools' acts are
/// one transaction, and leave nothing when refused.
fn left(tx: &Transaction, call: &Call, before: i64) -> Result<Vec<String>, String> {
    let Some(task) = super::opt(&call.args, "id").filter(|_| call.tool == "run_task").and_then(|id| ops::number_of(tx, id).ok()) else { return Ok(Vec::new()) };
    ops::rows(tx, "SELECT e.kind FROM events e JOIN tasks t ON t.id = e.task WHERE e.rowid > ?1 AND e.author = ?2 AND t.number = ?3",
        (before, format!("{BOSS}{}", call.project), task), |r| r.get(0))
}

/// A refusal's words without the arguments it quotes, but a word of an ID's or a name's length: a row holds no
/// argument's text beyond `why` (AC-321).
fn without_text(words: &str, args: &Value) -> String {
    let given = args.as_object().into_iter().flatten().flat_map(|(k, v)| [Some(k.as_str()), v.as_str()]).flatten().map(str::trim);
    let mut texts: Vec<&str> = given.filter(|text| text.len() > 40 || text.contains(char::is_whitespace)).collect();
    texts.sort_unstable_by_key(|text| std::cmp::Reverse(text.len()));
    texts.iter().fold(words.to_string(), |said, text| said.replace(text, "…"))
}

/// The session a call names, by its title: a pane's key names another pane once its server restarts.
fn session_named(app: &Shared, args: &Value) -> Option<String> {
    let session = crate::page::marks::find_item(&app.layout.read(), super::opt(args, "session")?)?.clone();
    session["title"].as_str().filter(|t| !t.is_empty()).map(str::to_string)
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

/// Whom the call acts for, and the arguments its tool takes, once its project is the Boss's and holds the tasks it
/// names: the one it acts on, and the one it would put it under.
fn may_reach(tx: &Transaction, call: &Call, may: Result<Value, String>) -> Result<(Actor, Value), String> {
    let actor = actor(tx, &call.key, &call.project)?;
    let args = may?;
    let named = ["id", "parent"].into_iter().filter_map(|k| super::opt(&args, k)).filter(|id| *id != NO_PARENT);
    named.into_iter().try_for_each(|id| super::in_project(tx, &actor, id).map(drop))?;
    Ok((actor, args))
}

/// What of a call is judged by its words alone: its arguments as the tool takes them.
fn may_run(call: &Call) -> Result<Value, String> {
    let (tool, args) = (call.tool.as_str(), &call.args);
    if !finds(tool) {
        return Err(no_tool(tool));
    }
    if says_why(tool) {
        if call.other {
            return Err(SUBAGENT.replace("manager's", "Boss's"));
        }
        check_why(call.why.as_deref().or(args[WHY].as_str()))?;
    }
    // a manager's other tools, and an archive, wait for the owner's turn or his Confirm (AC-333)
    let archives = tool == "update_task" && !args["archive"].is_null();
    if !OWN.contains(&tool) || archives {
        return Err(NOT_HIS_TURN.into());
    }
    crate::cli::checked(tool, args)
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
