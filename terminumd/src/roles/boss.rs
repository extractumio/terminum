// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A project's Boss as a caller (`terminum-boss.md` AC-319): the agent terminumd started in the project's seat, and
//! nothing else in that pane. It acts for the owner through a named list of tools; a manager's others are shown to it
//! and run in the owner's turn alone.

use rusqlite::Transaction;
use serde_json::Value;

use super::peer::{self, Peer};
use super::bossturn::{self, Word};
use super::{bossact, bossask, bossasked, bossfiles, bossfind, bossknows, bossread, bosssend, reads, Actor, MANAGER_TOOLS, SUBAGENT};
use crate::app::Shared;
use crate::boss::journal::{self, New, Outcome, ACT};
use crate::boss::answers::{self, Answer};
use crate::boss::expected::EXPECT;
use crate::boss::led::Place;
use crate::boss::{acts, brief, cards, chapters, notes};
use crate::boss::seat::{self, Seat, State};
use crate::dispatcher::MAY_STAND;
use crate::tasks::agents;
use crate::tasks::api::store;
use crate::tasks::groom::NO_PARENT;
use crate::tasks::ops;
use crate::tasks::store::DISPATCHER;
use crate::tasks::tools::Who;
use crate::tasks::voice::BOSS;
use crate::tmux::Server;

/// The tools a turn terminumd started runs, of those terminum has, beside its own (`ALONE`).
pub(super) const OWN: [&str; 12] = [SEND, EXPECT, "list_tasks", "get_task", "create_task", "update_task", "add_comment", "run_task", "list_runs", "get_dashboard", "list_sessions", "get_session"];
/// The Boss's alone: its brief and its notes (AC-320), what reads its project's sessions and files, its card of a
/// session (AC-330, AC-331), its request for a report (AC-334), and its question to its owner (AC-326).
pub(crate) const ALONE: [&str; 10] = [BRIEF, "get_history", "get_item", "search_history", STATUS, NOTE, "list_files", "read_file", "search_files", ASK];
const NOTE: &str = "note";
const BRIEF: &str = "get_brief";
/// Of the tools that act, those whose act a person can take back, and the Boss's own memory; every other act's row
/// says it cannot be undone.
const UNDONE: [&str; 6] = ["create_task", "update_task", "add_comment", NOTE, ASK, EXPECT];
/// Its request for a session's report (AC-334).
const STATUS: &str = "ask_status";
/// Its question to its owner (AC-326).
const ASK: &str = "ask_owner";
/// What names an answer in the owner's place, in the two tools that give one (AC-326).
const ANSWERS: [&str; 2] = ["question", "rule"];
/// The two tools whose act is no single transaction.
const RUN: &str = "run_task";
const SEND: &str = "send_to_session";
/// The most a `why` holds, in characters.
pub(crate) const WHY_MOST: usize = 300;
pub(crate) const WHY: &str = "why";
pub(crate) const WHY_ASKS: &str = "Required: one line the owner will read of why you do this.";

pub(crate) const OFF: &str = "The Boss is off.";
const NOT_THE_SEATS: &str = "This session is not the project's Boss: its agent was not started as the seat's.";
const NOT_FROM_PANE: &str = "Not done: this call does not come from the Boss's own pane.";
const NEEDS_WHY: &str = "why is required: one line the owner will read.";

/// Whether the Boss finds `tool`: its own, and a manager's.
pub(crate) fn finds(tool: &str) -> bool {
    OWN.contains(&tool) || ALONE.contains(&tool) || MANAGER_TOOLS.contains(&tool)
}

/// Whether a call of `tool` acts: it is a row of the journal, done or refused (AC-321).
fn acts(tool: &str) -> bool {
    finds(tool) && !reads(tool)
}

/// Whether a call of `tool` says why, for the owner to read.
pub(crate) fn says_why(tool: &str) -> bool {
    acts(tool) && ![NOTE, ASK].contains(&tool)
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
    /// on whose word it runs, as the turn it came in was
    pub word: Word,
    pub tool: String,
    pub args: Value,
    pub why: Option<String>,
}

/// One call of the seat's: its answer. One line of the log a call, with no argument's text.
pub(crate) async fn run(app: &Shared, mut call: Call) -> Result<String, String> {
    call.why = call.why.or_else(|| call.args[WHY].as_str().map(str::to_string));
    let app = app.clone();
    // in a task of its own: a caller that goes away cuts no act off from its row of the journal and its line of the log
    tokio::spawn(async move {
        let (tool, project) = (call.tool.clone(), call.project.clone());
        // a file's lines are masked before they are numbered: a number after "password:" is no value; and a brief's
        // records before they stand under the constitution, which is given as the owner wrote it
        let done = answered(&app, call).await.map(|said| if tool == "read_file" || tool == BRIEF { said } else { masked(&said) }).map_err(|said| masked(&said));
        tracing::info!(event = "boss.tool", tool, project, ok = done.is_ok());
        done
    }).await.unwrap_or_else(|_| Err("terminum could not answer the call.".into()))
}

/// A call judged, and one that acts opened as a row of the journal (AC-321), in one transaction: nothing acts without
/// a row, and one refused here has its row whole. The row's end is written in the act's own transaction where the act
/// is one, else here once it is answered: a terminumd that ends between leaves a row that says no end was recorded.
async fn answered(app: &Shared, call: Call) -> Result<String, String> {
    let _turn = if call.tool == RUN { Some(app.boss.turn(&call.project).await) } else { None };
    // it calls another: what it was answered before arrived, which the store knows before the call is judged
    if !call.other && call.tool != BRIEF && let Some(arrives) = brief::went_on(app, &call.project, None) {
        let _ = arrives.await;
    }
    let (c, session) = (call.clone(), session_named(app, &call).await);
    let (judged, row) = store(app, move |tx| {
        let judged = judge(tx, &c).and_then(|judged| {
            if acts(&c.tool) && c.tool != NOTE { brief::goes_by(tx, &c.project)?; }
            Ok(judged)
        });
        let row = if acts(&c.tool) { Some(opened(tx, &c, session, judged.as_ref().err())?) } else { None };
        Ok((judged, row))
    }).await?;
    acted(app, call, judged?, row, |_| Ok(())).await
}

/// A call that may run: whom it acts for, the arguments its tool takes, and the store's last event and run before it.
pub(crate) struct Judged {
    actor: Actor,
    args: Value,
    before: (i64, i64),
}

pub(crate) fn judge(tx: &Transaction, call: &Call) -> Result<Judged, String> {
    let (actor, args) = may_reach(tx, call)?;
    Ok(Judged { actor, args, before: (super::last_event(tx)?, last_run(tx)?) })
}

/// The act of a call that may run, once, and the end of its `row`: in the act's transaction where it is one, else after it.
/// Judged anew where it writes: what bounds its word, and `check`.
pub(crate) async fn acted(app: &Shared, call: Call, judged: Judged, row: Option<i64>, check: impl Fn(&Transaction) -> Result<(), String> + Send + Sync + 'static) -> Result<String, String> {
    let (before, again, args) = (judged.before, call.clone(), judged.args.clone());
    let check = move |tx: &Transaction| bounded(tx, &again, &args).and_then(|()| check(tx));
    let c = call.clone();
    let end = move |tx: &Transaction, said: &str| match row {
        Some(row) if !ended(tx, row, &c, Ok(said.to_string()), before)? => Err(journal::ENDED.into()),
        _ => Ok(()),
    };
    let done = crate::tasks::recheck::over(check, end, act(app, &call, judged, row)).await;
    if let Some(row) = row {
        let said = done.clone();
        if let Err(error) = store(app, move |tx| ended(tx, row, &call, said, before)).await {
            tracing::error!(event = "boss.journal", row, %error);
        }
    }
    done
}

async fn act(app: &Shared, call: &Call, Judged { actor, args, .. }: Judged, row: Option<i64>) -> Result<String, String> {
    match call.tool.as_str() {
        "get_session" => bossknows::session(app, &actor, &args).await,
        "get_history" => bossread::history(app, &actor, &args).await,
        "get_item" => bossread::item(app, &actor, &args).await,
        "search_history" => bossfind::search(app, &actor, &args).await,
        BRIEF => brief::read(app, &call.project, super::arg(&args, "id")?, !call.other).await,
        NOTE if args["session"].is_string() => bossknows::note(app, &actor, &args, row).await,
        NOTE if args["chapter"].is_string() => chapters::note(app, &call.project, &args, row).await,
        NOTE => notes::note(app, &call.project, &args, row).await,
        ASK => cards::ask(app, call, &args, row).await,
        RUN => super::tasks::run_by(app, &actor, &args, answer(call, &args, row.unwrap_or_default())).await,
        SEND => bosssend::send(app, &actor, &args, answer(call, &args, row.unwrap_or_default()), call.why.as_deref().unwrap_or_default(), row.ok_or("Not typed: its row of the journal was not opened.")?).await,
        STATUS => bossask::ask(app, &actor, &args).await,
        EXPECT => bossknows::expect(app, &actor, &args, row).await,
        "list_files" => bossfiles::list(app, &actor, &args).await,
        "read_file" => bossfiles::file(app, &actor, &args).await,
        "search_files" => bossfiles::search(app, &actor, &args).await,
        "close_session" => bossturn::close(app, &actor, &args).await,
        tool if MANAGER_TOOLS.contains(&tool) => super::run(app, &actor, tool, &args).await,
        tool => {
            let who = Who { conversation: None, key: call.key.clone(), agent: "claude".into(), title: actor.name, project: Some(call.project.clone()), dir: None, supervisor: false };
            crate::agentapi::task_tool_of(app, who, None, call.other, tool.to_string(), args, row).await
        }
    }
}

/// What a call's words answer: a question of the owner's by a rule, in his place (AC-326); on his own word they are his.
fn answer(call: &Call, args: &Value, row: i64) -> Option<Answer> {
    if call.word.owners().is_some() { Some(Answer::his()) } else { Answer::of(args, row) }
}

/// The row of a call that acts, before it does; whole where it is `refused` already. On whom: the task it names, else
/// the project's session (its key and title), each only where its tool takes one.
pub(crate) fn opened(tx: &Transaction, call: &Call, session: Option<(String, String)>, refused: Option<&String>) -> Result<i64, String> {
    let exact = (call.word == Word::Confirm).then(|| bossact::exact(&call.tool, &call.args).to_string());
    let task = super::opt(&call.args, "id").filter(|_| takes(&call.tool)["id"].is_object()).and_then(|id| ops::get(tx, id).ok());
    let session = match session { Some((key, title)) if crate::tasks::projects::has_member(tx, &call.project, &key)? => Some(title), _ => None };
    let typed = super::opt(&call.args, "text").filter(|_| call.tool == SEND && refused.is_none());
    let new = New { kind: ACT, what: &call.tool, task: task.as_ref().map(|t| t.id.as_str()), session: session.as_deref(), why: call.why.as_deref(), typed, lasting: !UNDONE.contains(&call.tool.as_str()),
        look: crate::boss::look_going(tx, &call.project)?, owner: call.word.owners(), call: exact.as_deref() };
    let row = journal::open(tx, &call.project, &new, ops::now())?;
    if let Some(why) = refused {
        journal::end(tx, row, Outcome::Refused, &without_text(tx, call, why)?, None, ops::now())?;
    }
    Ok(row)
}

/// The end of a call's row, where its act has not written it.
fn ended(tx: &Transaction, row: i64, call: &Call, done: Result<String, String>, before: (i64, i64)) -> Result<bool, String> {
    let (refused, said) = match done { Ok(said) => (said.starts_with(super::tasks::NOT_STARTED), said), Err(said) => (true, said) };
    let left = if refused { left(tx, call, &said, before)? } else { String::new() };
    let waits = match call.tool.as_str() { RUN => said.contains(super::tasks::WAITS), SEND => said.starts_with(bosssend::KEPT), _ => false };
    let outcome = match refused { false if waits => Outcome::Waits, false => Outcome::Done, true if left.is_empty() && !said.contains(MAY_STAND) => Outcome::Refused, true => Outcome::Partly };
    if call.word == Word::Confirm { acts::ran(tx, row, &masked(&format!("{left}{said}")))?; }
    journal::end(tx, row, outcome, &format!("{left}{}", without_text(tx, call, &said)?), None, ops::now())
}

/// What a run that was refused left all the same, in words, by the task's events and runs since `before`: its comment is
/// kept before its start is judged (terminum-dispatcher.md AC-122), a conversation that cannot go on fails its task,
/// a run is made before tmux is asked for it, and a paste may have gone in. The other tools' acts are one transaction,
/// and leave nothing when refused.
fn left(tx: &Transaction, call: &Call, said: &str, before: (i64, i64)) -> Result<String, String> {
    let Some(task) = super::opt(&call.args, "id").filter(|_| call.tool == RUN).and_then(|id| ops::key_of(tx, id).ok()) else { return Ok(String::new()) };
    let comment = super::opt(&call.args, "comment").map(crate::plans::rules::clean).unwrap_or_default();
    let comment = answer(call, &call.args, 0).map_or_else(|| comment.trim().to_string(), |answer| answer.said(&comment));
    let (kept, moved, made): (bool, bool, bool) = tx.query_row("SELECT coalesce(max(kind = 'comment' AND author = ?3 AND text = ?4), 0), coalesce(max(author = ?5), 0),
        EXISTS (SELECT 1 FROM run_tasks WHERE rowid > ?6 AND task = ?2) FROM events WHERE rowid > ?1 AND task = ?2",
        (before.0, task, format!("{BOSS}{}", call.project), comment, DISPATCHER, before.1), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(ops::sql)?;
    let left = [(kept, "Its comment stays on the task. "), (moved, "Its start changed the task, as the task's history says. "), (made, "It made a run that failed at its start. "), (said.contains(MAY_STAND), "Its words may be in the session already. ")];
    Ok(left.into_iter().filter(|(is, _)| *is).map(|(_, words)| words).collect())
}

/// The newest row of a task in a run.
fn last_run(tx: &Transaction) -> Result<i64, String> {
    tx.query_row("SELECT coalesce(max(rowid), 0) FROM run_tasks", [], |r| r.get(0)).map_err(ops::sql)
}

/// The arguments `tool` takes, by name.
fn takes(tool: &str) -> &'static Value {
    crate::cli::definition(tool).map_or(&Value::Null, |d| &d["inputSchema"]["properties"])
}

/// A result's words without those the call was given: a row holds no argument's text beyond `why` (AC-321). A task's
/// ID, a pool agent's name and a value its tool lists are terminum's own words, and stay; the session it named is "it".
fn without_text(tx: &Transaction, call: &Call, words: &str) -> Result<String, String> {
    let (takes, mut given) = (takes(&call.tool), Vec::new());
    for (name, value) in call.args.as_object().into_iter().flatten().filter(|(name, _)| *name != WHY) {
        let listed = |text: &str| takes[name]["enum"].as_array().is_some_and(|all| all.iter().any(|v| v == text));
        if takes[name].is_null() && !ANSWERS.contains(&name.as_str()) {
            given.push(name.clone());
        }
        texts(value, &mut |text| if !listed(text) { given.push(text.trim().to_string()) });
    }
    let agents: Vec<String> = ops::rows(tx, "SELECT name FROM agents WHERE project = ?1", [&call.project], |r| r.get(0))?;
    given.retain(|text| !text.is_empty() && !is_id(text) && !agents.contains(text));
    given.sort_unstable_by_key(|text| std::cmp::Reverse(text.len()));
    let session = super::opt(&call.args, "session").filter(|_| takes["session"].is_object());
    let words = session.map_or_else(|| words.to_string(), |name| cut(words, name, "it"));
    // a refusal quotes an argument as it is, or as Rust shows a text
    Ok(given.iter().fold(words, |said, text| {
        let shown = format!("{text:?}");
        cut(&cut(&said, &shown[1..shown.len() - 1], "…"), text, "…")
    }))
}

/// Every text in `value`, lists and objects too, an object's names among them.
pub(super) fn texts(value: &Value, on: &mut impl FnMut(&str)) {
    match value {
        Value::String(text) => on(text),
        Value::Array(all) => all.iter().for_each(|v| texts(v, on)),
        Value::Object(all) => all.iter().for_each(|(name, v)| { on(name); texts(v, on); }),
        _ => {}
    }
}

/// Whether `text` has the shape of a task's ID: "API-12".
fn is_id(text: &str) -> bool {
    text.split_once('-').is_some_and(|(prefix, n)| (1..=crate::tasks::slugs::PREFIX_MOST).contains(&prefix.len()) && prefix.chars().all(|c| c.is_ascii_alphanumeric())
        && (1..=9).contains(&n.len()) && n.chars().all(|c| c.is_ascii_digit()))
}

/// `words` with `to` for each `text` in it that is no part of a longer word.
fn cut(words: &str, text: &str, to: &str) -> String {
    let (mut out, mut from) = (String::new(), 0);
    for (at, found) in words.match_indices(text) {
        let end = at + found.len();
        let joined = |a: Option<char>, b: Option<char>| a.is_some_and(char::is_alphanumeric) && b.is_some_and(char::is_alphanumeric);
        let part = joined(words[..at].chars().next_back(), text.chars().next()) || joined(text.chars().next_back(), words[end..].chars().next());
        out.push_str(&words[from..at]);
        out.push_str(if part { found } else { to });
        from = end;
    }
    out + &words[from..]
}

/// The session a call names, where its tool takes one: its key, and its title: a key names another pane once its
/// server restarts. A card's, a text's, or one to close is named as the Boss reads one: by its pane's number too, or a conversation's.
pub(crate) async fn session_named(app: &Shared, call: &Call) -> Option<(String, String)> {
    let mut key = super::opt(&call.args, "session").filter(|_| takes(&call.tool)["session"].is_object())?.to_string();
    if [NOTE, SEND, STATUS, EXPECT, "close_session"].contains(&call.tool.as_str()) {
        let (project, args) = (call.project.clone(), call.args.clone());
        key = store(app, move |tx| bossasked::asked(tx, &project, &args)).await.ok().filter(|a| a.session.open)?.session.key;
    }
    let title = crate::page::sent::title_of(app, &key);
    Some((key, title)).filter(|(_, title)| !title.is_empty())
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
pub(crate) fn may_reach(tx: &Transaction, call: &Call) -> Result<(Actor, Value), String> {
    let actor = actor(tx, &call.key, &call.project)?;
    // a request is taken in any turn, and its run needs an agent's name
    let args = may_run(call).or_else(|no| Err(if call.tool == "list_agents" { format!("{no} Your project's pool: {}.", agents::names(&agents::of_project(tx, &call.project)?)) } else { no }))?;
    // a brief's id is no task's
    for id in ["id", "parent"].into_iter().filter(|_| call.tool != BRIEF).filter_map(|k| super::opt(&args, k)).filter(|id| *id != NO_PARENT) {
        super::in_project(tx, &actor, id)?;
    }
    bounded(tx, call, &args)?;
    Ok((actor, args))
}

/// What no word lets `call` do, and what its own does not: where the owner decided against it, nothing acts for a day but on
/// their own word (AC-326).
fn bounded(tx: &Transaction, call: &Call, args: &Value) -> Result<(), String> {
    bossturn::never(tx, &call.project, &call.tool, args)?;
    if call.word.owners().is_some() { Ok(()) } else { still_may(tx, &call.tool, args) }
}

fn still_may(tx: &Transaction, tool: &str, args: &Value) -> Result<(), String> {
    if !acts(tool) { return Ok(()) }
    let named = ["id", "parent"].into_iter().filter_map(|k| super::opt(args, k)).filter(|id| *id != NO_PARENT);
    let keys = named.map(|id| ops::key_of(tx, id)).collect::<Result<Vec<_>, _>>()?;
    answers::acts(tx, &keys, Place::default())
}

/// What of a call is judged by its words alone: its arguments as the tool takes them.
fn may_run(call: &Call) -> Result<Value, String> {
    let (tool, args) = (call.tool.as_str(), &call.args);
    if !finds(tool) {
        return Err(no_tool(tool));
    }
    if call.other && (acts(tool) || bossturn::waits(tool, args)) {
        return Err(SUBAGENT.replace("manager's", "Boss's"));
    }
    if says_why(tool) {
        check_why(call.why.as_deref())?;
    }
    bossturn::may(call.word, tool, args)?;
    let (mut rest, mut named) = (args.clone(), Vec::new());
    if [RUN, SEND].contains(&tool) && let Some(given) = rest.as_object_mut() {
        for name in ANSWERS {
            match given.remove(name) {
                None | Some(Value::Null) => {}
                Some(text @ Value::String(_)) => named.push((name, text)),
                Some(_) => return Err(format!("{name} must be a string")),
            }
        }
    }
    let mut taken = crate::cli::checked(tool, &rest)?;
    named.into_iter().for_each(|(name, text)| taken[name] = text);
    Ok(taken)
}

/// The Boss of `project` at its pane `key`, read anew: Turn off takes the role away at the press (AC-318).
fn actor(tx: &Transaction, key: &str, project: &str) -> Result<Actor, String> {
    if seat::in_pane(tx, key)?.is_none_or(|s| s.state != State::On || s.project != project) {
        return Err(OFF.into());
    }
    let (user, name) = seat::user(tx, project)?;
    Ok(Actor { key: key.into(), project: project.into(), user, name })
}

/// A `why` is judged as its row will show it, and none is cut.
fn check_why(why: Option<&str>) -> Result<(), String> {
    let shown = why.filter(|why| why.trim().chars().count() <= WHY_MOST).map(|why| journal::line(why, WHY_MOST)).unwrap_or_default();
    if shown.is_empty() { Err(NEEDS_WHY.into()) } else { Ok(()) }
}

/// As the catalog says of a name that is no tool (cli/mcp_meta.rs).
pub(super) fn no_tool(tool: &str) -> String {
    format!("No tool is named {tool:?}. search_tools finds a tool by what it does.")
}

#[cfg(test)]
#[path = "boss_tests.rs"]
pub(crate) mod tests;
