// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! POST /agent on the private socket (AC-97, AC-98): `terminum mcp`'s tool calls for the pane
//! tmux named in the agent's environment, validated as /hook validates its pane. Always 200
//! {"text", "error"}: the text is the tool's answer to the agent.

use axum::extract::State;
use axum::Json;
use serde_json::{json, Value};


use crate::app::Shared;
use crate::boss::expected;
use crate::plans::{Details, Plans, Update};

use crate::plans::rules::{self, NOT_IN_PANE, STATUSES};
use crate::roles::{self, peer::Peer};

/// The caller: its pane key, agent and session; whether terminumd has a hook
/// event of the pane, and whether the call's own session (Codex's _meta.sessionId) is another
/// than the hooked one (a subagent's).
pub struct Caller {
    pub key: String,
    pub agent: String,
    pub session: Option<String>,
    pub hooks: bool,
    pub other: bool,
}

/// The plan answers' last line when no hook event came from the pane (F8).
pub const HOOKS_OFF: &str = "terminum's hooks are not running in this session (Codex: trust them in /hooks); send the whole plan with update_session_plan.";
/// The answer to a plan update from another session than the pane's hooked one.
pub const OTHER_SESSION: &str = "Not applied: this call comes from another session than the pane's main agent (a subagent's). Only the main agent calls update_session_plan; report to it instead.";

/// The answer to dispatch_task from another session than the pane's main agent (terminum-dispatcher.md AC-170).
pub const OTHER_SESSION_DISPATCH: &str = "Not started: only the round's main agent starts tasks, not a subagent. Report to it instead.";

/// The answer to a note tool of an agent started before the upgrade (AC-98).
pub const NOTES_GONE: &str = "This tool is gone. Use create_task for what must not get lost. If your tools do not list it, this session started before the upgrade: say so and put the text in your report; the user's /mcp reconnect or a new session brings it.";

pub async fn agent(State(app): State<Shared>, seen: axum::http::Extensions, Json(body): Json<Value>) -> Json<Value> {
    let peer = seen.get::<axum::extract::ConnectInfo<Peer>>().map_or(Peer(None), |c| c.0);
    // a program outside a pane names itself by a token (AC-181): on this Mac's socket alone, never a host's link
    if body["token"].is_string() {
        if let Err(why) = roles::check_token_peer(&app, peer).await { return answer(&why, true); }
        // a session of terminum is its pane's session, whatever token its environment holds
        if roles::peer::in_any_pane(&app, peer).await {
            tracing::warn!(event = "tokens.used_in_pane");
            return answer(roles::tokens::IN_PANE, true);
        }
        return said(roles::by_token(&app, &body).await);
    }
    let server = crate::links::resolve(&app, crate::links::Via::Local, &body).await;
    agent_on(app, server, body, Some(peer)).await
}

/// A tool call for the server it was resolved to (None: no server of the call's). `local`: the calling process,
/// when it came on this Mac's socket (a host's link names none).
pub async fn agent_on(app: Shared, server: Option<std::sync::Arc<crate::tmux::server::Server>>, body: Value, local: Option<Peer>) -> Json<Value> {
    // a call's intent is kept once its answer is made, for a caller terminumd took as the pane's own session
    // (terminum-agents.md AC-301)
    let mut taken = false;
    let Some(intent) = crate::feedback::intents::asked(&body) else { return answer_on(app, server, body, local, &mut taken).await };
    let key = server.as_ref().zip(body["pane"].as_str()).map(|(s, pane)| s.key(pane));
    let reply = answer_on(app.clone(), server, body, local, &mut taken).await;
    if let Some(key) = key.filter(|_| taken) {
        crate::feedback::intents::keep(&app, key, intent, reply.0["error"] != true);
    }
    reply
}

/// The call's answer; `taken`: the caller was taken as its pane's session, no Supervisor's (whose project is its
/// mark's, never its pane's).
async fn answer_on(app: Shared, server: Option<std::sync::Arc<crate::tmux::server::Server>>, body: Value, local: Option<Peer>, taken: &mut bool) -> Json<Value> {
    let pane = body["pane"].as_str().unwrap_or("");
    let Some(server) = server.filter(|s| s.session_of(pane).is_some()) else { return answer(NOT_IN_PANE, true) };
    let key = server.key(pane);
    let turn = app.boss.turns.now(&key);                // as the call came: what follows may outlast the turn (terminum-boss.md AC-333)
    let probe = body["tool"] == "probe";
    let (role, held) = match roles::pane_caller(&app, &server, pane, local, probe).await {
        Ok(caller) => caller,
        Err(why) => return answer(&why, true),
    };
    if probe {
        return Json(json!({"text": "terminum knows this pane.", "error": false, "role": role.name(), "level": role.level(), "project": roles::seat_project(&app, &held)}));
    }
    let hooked = app.hooks.session(&key);
    let asked: Option<String> = body["session"].as_str().map(|s| crate::termtext::clean(s, false).chars().take(100).collect());
    let main = hooked.as_ref().map(|(_, s)| s.clone()).filter(|s| !s.is_empty());
    let other = matches!((&main, &asked), (Some(m), Some(a)) if !a.is_empty() && m != a);
    let (hooks, session) = (hooked.is_some(), main.or(asked));
    let caller = Caller { agent: hooked.map_or(crate::plans::UNKNOWN, |(a, _)| a).to_string(), session, key, hooks, other };
    let (tool, args) = (body["tool"].as_str().unwrap_or("").to_string(), body["args"].clone());
    if let roles::Held::Seat(project) = &held {
        let why = body[roles::boss::WHY].as_str().map(str::to_string);
        let word = turn.whose().await.into();
        let mut reply = said(roles::boss::run(&app, roles::boss::Call { key: caller.key, project: project.clone(), other: caller.other, word, tool, args, why }).await);
        reply.0["role"] = json!(role.name());
        return reply;
    }
    if let roles::Held::Supervisor(mark) = held {
        let role = mark.role.name();
        let mut reply = said(roles::supervisor::run(&app, &caller.key, caller.other, mark, tool, args).await);
        reply.0["role"] = json!(role);
        return reply;
    }
    if roles::MANAGER_TOOLS.contains(&tool.as_str()) {
        // a manager's tool (AC-174, AC-178): its pane's own record decides, and the call comes from under that pane
        let from_pane = match local {
            Some(peer) => roles::peer::in_pane(peer, &server, pane).await,
            None => true,
        };
        *taken = from_pane;
        return said(roles::in_pane(&app, &caller.key, from_pane, caller.other, &tool, &args).await);
    }
    *taken = true;
    if matches!(tool.as_str(), crate::supervisor::design_gates::BRIEF | crate::supervisor::design_gates::RECORD)
        && (caller.other || local.is_none_or(|peer| peer.0.is_none()) || !roles::peer::in_pane(local.unwrap(), &server, pane).await)
    {
        return answer("Design evidence must come from this local session's main agent.", true);
    }
    if tool == expected::EXPECT {
        return said(expect(&app, &server, pane, caller, local, args).await);
    }
    if crate::tasks::tools::NAMES.contains(&tool.as_str()) {
        return task_tool(&app, &caller, tool, args).await;
    }
    let (a, key) = (app.clone(), caller.key.clone());
    let done = tokio::task::spawn_blocking(move || {
        let working = a.hooks.working(&caller.key);
        run(&a.plans, &caller, &tool, &args, working, crate::auth::store::unix_now())
    }).await;
    let Ok((text, error, plan_changed)) = done else { return answer("terminum could not answer the call.", true) };
    if plan_changed {
        crate::plans::save(&app);
        crate::page::plans::tell(&app.pages, std::slice::from_ref(&key));
        crate::lists::pane_changed(&app, &key);
    }
    answer(&text, error)
}

/// expect of a session's own agent (terminum-boss.md AC-332): it marks what itself left running, no other session's.
async fn expect(app: &Shared, server: &crate::tmux::server::Server, pane: &str, caller: Caller, local: Option<Peer>, args: Value) -> Result<String, String> {
    if caller.other {
        return Err("Not kept: only the session's main agent marks what it leaves running, not a subagent. Report to it instead.".into());
    }
    if let Some(peer) = local && !roles::peer::in_pane(peer, server, pane).await {
        return Err("Not kept: this call does not come from the pane it names. Call it from the session that leaves the process.".into());
    }
    if !args["session"].is_null() {
        return Err("session is no argument of yours: you mark what this session leaves running.".into());
    }
    let title = crate::page::sent::title_of(app, &caller.key);
    expected::expect(app, expected::By::Session, None, Some(expected::Of { key: caller.key, title, life: None }), &args, None).await
}

/// A task tool (AC-115): every page hears of what it changed.
async fn task_tool(app: &Shared, caller: &Caller, tool: String, args: Value) -> Json<Value> {
    let row = crate::page::marks::find_item(&app.layout.read(), &caller.key).cloned().unwrap_or_default();
    let (host, dir) = crate::page::marks::project_of(&row);
    let reach = crate::hosts::place::reach(app, &caller.key);
    // a pane that reaches its project by its host alone is a worker that never queues integration (terminum-remote.md AC-290)
    if matches!(tool.as_str(), "integrate" | "withdraw_integration") && reach.as_ref().is_some_and(|(.., by_host)| *by_host) {
        return answer("Integration is queued only from a session in the project: add this session to it, or integrate from this Mac.", true);
    }
    let who = crate::tasks::tools::Who {
        key: caller.key.clone(),
        agent: caller.agent.clone(),
        title: row["title"].as_str().filter(|t| !t.is_empty()).unwrap_or("session").to_string(),
        project: reach.map(|(id, ..)| id),
        dir: if host.is_none() { dir } else { None },
        supervisor: false,
        // the pane's own conversation, never a subagent's (terminum-dispatcher.md AC-285)
        conversation: caller.session.clone().filter(|_| !caller.other),
    };
    said(task_tool_of(app, who, host, caller.other, tool, args, None).await)
}

/// A task tool for `who`: a pane's session, or a token's caller (`host`: the pane's, when it is on one). `row`: the
/// Boss's journal's, which the act ends.
pub async fn task_tool_of(app: &Shared, who: crate::tasks::tools::Who, host: Option<String>, other: bool, tool: String, args: Value, row: Option<i64>) -> Result<String, String> {
    if let Some(id) = args["id"].as_str().or(args["task"].as_str()) {
        let (pane, id) = (who.key.clone(), id.to_string());
        crate::tasks::api::store(app, move |tx| crate::dispatcher::giveup::check_tool(tx, &pane, &id)).await?;
    }
    if tool == "dispatch_task" && other {
        return Err(OTHER_SESSION_DISPATCH.into());
    }
    if tool == "dispatch_task" {
        // Auto-Dispatcher's round starts a task (terminum-dispatcher.md AC-170): a press, not a store's write
        return crate::dispatcher::auto::dispatch(app, &who.key, &args).await;
    }
    if tool == "get_file" && let Some(host) = host {
        return host_file(app, &host, who, args).await;
    }
    let open_most = app.looks.settings.read().agent_open_tasks;
    let a = app.clone();
    let from = who.key.clone();
    // a report made or changed, a routine's result among them: every Inbox reads again (terminum-reports.md AC-267)
    let reports = crate::reports::tools::NAMES.contains(&tool.as_str()) && !crate::reports::tools::READS.contains(&tool.as_str());
    let reported = reports || tool == "finish_task";
    let (text, changed, noted) = crate::http::off(crate::tasks::recheck::carried(move || crate::tasks::tools::run_with(&a.tasks, &a.cfg.dir, &who, &tool, &args, open_most, row))).await?;
    for task in &changed {
        crate::tasks::api::told(app, task);
    }
    if reported {
        crate::reports::changed(app);
    }
    // a comment's task's session hears of it, unless its own agent wrote it (terminum-dispatcher.md AC-209)
    if let Some((task, event)) = noted {
        crate::tasks::notify::comment_added(app, &task, &event, Some(&from));
    }
    Ok(text)
}

/// A task's file for an agent on `host`: put in its ~/.terminum/tmp as a paste's file is, its path said
/// (terminum-kanban.md AC-120).
async fn host_file(app: &Shared, host: &str, who: crate::tasks::tools::Who, args: Value) -> Result<String, String> {
    if !crate::remote::files_on(app, host) {
        return Err("Files are off for this host".into());
    }
    let a = app.clone();
    let (name, data) = tokio::task::spawn_blocking(move || {
        let (name, path) = a.tasks.with(|tx| crate::tasks::tools::task_file(tx, &a.cfg.dir, &who, &args))?;
        std::fs::read(&path).map(|d| (name, d)).map_err(|e| format!("The file could not be read: {e}"))
    }).await.map_err(|_| "terminum could not answer the call.".to_string())??;
    let stored = crate::page::upload::upload_name(&name, &data)?;      // a paste's name: its time, then its own
    let there = crate::remote::paste(app, host, &stored, data.into()).await?;
    Ok(format!("{}\n{there}", crate::tasks::tools::DATA))
}

fn answer(text: &str, error: bool) -> Json<Value> {
    Json(json!({"text": text, "error": error}))
}

/// A tool's answer, or why it was refused.
fn said(done: Result<String, String>) -> Json<Value> {
    match done {
        Ok(text) => answer(&text, false),
        Err(why) => answer(&why, true),
    }
}

/// One tool call: (answer, is an error, whether the plan changed: the list is read again, the plans saved).
pub fn run(plans: &Plans, c: &Caller, tool: &str, args: &Value, working: bool, now: u64) -> (String, bool, bool) {
    let r = match tool {
        "update_session_plan" if c.other => Err(OTHER_SESSION.to_string()),
        "update_session_plan" => update_plan(plans, c, args, now).map(|t| (t, true)),
        "get_session_plan" => Ok((plan_text(plans, &c.key, working, now), false)),
        // an agent started before the upgrade still holds the old list (AC-98)
        "add_notes_for_user" | "update_notes_for_user" | "get_notes_for_user" | "delete_notes_for_user" => Err(NOTES_GONE.to_string()),
        other => Err(format!("unknown tool {other}: update_session_plan, get_session_plan, {}", crate::tasks::tools::NAMES.join(", "))),
    };
    let r = r.map(|(t, ch)| match tool {
        "update_session_plan" | "get_session_plan" if !c.hooks => (format!("{t}\n{HOOKS_OFF}"), ch),
        _ => (t, ch),
    });
    match r {
        Ok((t, ch)) => (t, false, ch),
        Err(e) => (e, true, false),
    }
}

fn text_of(v: &Value, k: &str, max: usize) -> Result<Option<String>, String> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let s = rules::clean(s);
            if s.chars().count() > max { Err(format!("{k} is over {max} characters")) } else { Ok(Some(s)) }
        }
        Some(_) => Err(format!("{k} must be a string")),
    }
}

fn update_plan(plans: &Plans, c: &Caller, args: &Value, now: u64) -> Result<String, String> {
    // no items: the stored plan keeps its own, and doing, ETA and title change; with no plan there is nothing to keep
    let list = match args["items"].as_array() {
        None if plans.has_items(&c.key, &c.agent, c.session.as_deref(), now) => None,
        None => return Err("items is required: this session has no plan yet. Send the whole plan, every item with its status: {\"items\": [{\"text\": \"Read the code\", \"status\": \"in_progress\"}], \"doing\": \"Read the code\", \"eta_minutes\": 20}".into()),
        Some(items) => {
            if items.is_empty() || items.len() > rules::ITEMS_MOST {
                return Err(format!("items has {} entries: send the whole plan, 1–{} items", items.len(), rules::ITEMS_MOST));
            }
            let mut list = Vec::new();
            for (i, it) in items.iter().enumerate() {
                let text = text_of(it, "text", rules::ITEM_TEXT).map_err(|e| format!("items[{i}].{e}"))?.filter(|t| !t.is_empty())
                    .ok_or_else(|| format!("items[{i}].text is required"))?;
                let status = it["status"].as_str().filter(|s| STATUSES.contains(s))
                    .ok_or_else(|| format!("items[{i}].status {} is not one of {}", it["status"], STATUSES.join(", ")))?;
                list.push((text, status.to_string()));
            }
            Some(list)
        }
    };
    let eta_minutes = match &args["eta_minutes"] {
        Value::Null => None,
        v => Some(rules::eta_minutes(v).ok_or_else(|| format!("eta_minutes {v} is not a whole number of minutes from 1 to {}", rules::ETA_MOST))?),
    };
    let sent = list.is_some();
    let u = Update { items: list, doing: text_of(args, "doing", rules::DOING)?, eta_minutes, title: text_of(args, "title", rules::TITLE)? };
    let took = plans.mcp(&c.key, &c.agent, c.session.as_deref(), u, now);
    let d = plans.details(&c.key, false, now).ok_or("The plan was not stored.")?;
    let eta = d.row.eta.map(|at| format!(", ETA ~{}", clock(at))).unwrap_or_default();
    let (done, total) = (d.row.done, d.row.total);
    Ok(if !sent {
        format!("Stored; the plan's items stay as they were ({done} of {total} completed){eta}.")
    } else if took {
        format!("Plan stored: {done} of {total} completed ({}%){eta}.", d.row.pct)
    } else {
        format!("Doing and ETA stored; items follow your own plan tool ({done} of {total} completed), so the items sent were not taken{eta}.")
    })
}

/// `at` (unix s) as local HH:MM.
#[allow(deprecated)] // the libc crate marks musl's time_t deprecated ahead of its move to 64 bits
fn clock(at: u64) -> String {
    let t = at as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r writes into a valid tm
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

/// The stored plan as lines: "[x] / [>] / [ ] / [!]" items, then doing, ETA and updated.
pub fn plan_text(plans: &Plans, key: &str, working: bool, now: u64) -> String {
    plans.details(key, working, now).filter(|d| !d.items.is_empty() || d.row.doing.is_some()).map_or_else(|| "No plan yet.".into(), |d| plan_lines(&d, now))
}

pub fn plan_lines(d: &Details, now: u64) -> String {
    let mut out: Vec<String> = d.title.iter().cloned().collect();
    for it in &d.items {
        let mark = match it.status.as_str() { "completed" => "[x]", "in_progress" => "[>]", "blocked" => "[!]", _ => "[ ]" };
        out.push(format!("{mark} {}", it.text));
    }
    if let Some(doing) = &d.row.doing {
        out.push(format!("Doing: {doing}"));
    }
    if let Some(eta) = d.row.eta {
        out.push(format!("ETA: ~{}", clock(eta)));
    }
    out.push(format!("Updated {} min ago; {} of {} completed.", now.saturating_sub(d.row.updated) / 60, d.row.done, d.row.total));
    out.join("\n")
}

#[cfg(test)]
#[path = "agentapi_tests.rs"]
mod tests;
