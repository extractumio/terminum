// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! send_feedback, list_feedback and list_intents (terminum-agents.md AC-300, AC-301): any session or token sends;
//! a project's manager and its Supervisor read. Roles are terminumd's word at each call (AC-174).

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::{answer, objects, opt, prune, Page};
use crate::plans::rules;
use crate::reports::record::role;
use crate::tasks::ops::{self, rows, sql};
use crate::tasks::store::{Store, DEFAULT_PROJECT};
use crate::tasks::tools::{arg, visible, Who};

pub const NAMES: [&str; 3] = ["send_feedback", "list_feedback", "list_intents"];
/// A manager's and, at every level, the Supervisor's.
pub const READS: [&str; 2] = ["list_feedback", "list_intents"];
pub const CATEGORIES: [&str; 2] = ["issue", "suggestion"];
/// A feedback's text at most, in characters after cleaning.
pub const TEXT_MOST: usize = 2000;
/// What one session sends in an hour at most.
pub const SESSION_HOURLY: i64 = 10;
/// A project's feedback kept: the newest.
const KEPT: i64 = 1000;
/// finish_task's last words (AC-300): where an agent learns of the tool, at the end of its task.
pub const AT_FINISH: &str = "What in terminum, its tools or this project's rules got in your way or could be better: execute_tool(\"send_feedback\", {category, text}).";

/// Runs one of the three in one transaction.
pub fn run(store: &Store, who: &Who, tool: &str, args: &Value) -> Result<(String, Vec<String>), String> {
    let at = ops::now();
    store.with(|tx| {
        let manager = who.supervisor || crate::roles::task_write_start(tx, &who.key)?.is_some();
        match tool {
            "send_feedback" if who.supervisor => Err("The Supervisor reports by its findings, not by send_feedback.".into()),
            "send_feedback" => send(tx, who, if manager { role::MANAGER } else { role::WORKER }, args, at),
            _ if !manager => Err(crate::roles::not_yours(tool)),
            "list_feedback" => list(tx, &project_of(who), args, at),
            "list_intents" => super::intents::list(tx, &project_of(who), args, at),
            other => Err(format!("No feedback tool {other}")),
        }
    }).map(|text| (text, Vec::new()))
}

fn project_of(who: &Who) -> String {
    who.project.clone().unwrap_or_else(|| DEFAULT_PROJECT.to_string())
}

/// Whether `name` is a tool of terminum's an agent may have called.
fn known_tool(name: &str) -> bool {
    crate::tasks::tools::NAMES.contains(&name) || crate::roles::MANAGER_TOOLS.contains(&name)
        || ["update_session_plan", "get_session_plan", "search_tools", "get_tool_info", "execute_tool"].contains(&name)
}

/// The task a feedback is of: the one named, a worker's own alone; else the one task the session runs, if one.
fn task_of(tx: &Transaction, who: &Who, rank: &str, args: &Value) -> Result<Option<ops::Task>, String> {
    if let Some(id) = opt(args, "task") {
        let t = visible(tx, who, id)?;
        if rank == role::WORKER && t.session.as_deref() != Some(who.key.as_str()) {
            return Err(format!("{} is not a task of this session: name your own task, or none and say it in the text.", t.id));
        }
        return Ok(Some(t));
    }
    let running: Vec<String> = rows(tx, "SELECT slug FROM tasks WHERE session_key = ?1 AND status = 'IN PROGRESS' AND archived_at IS NULL ORDER BY number LIMIT 2",
        [&who.key], |r| r.get(0))?;
    match running.as_slice() {
        [one] => ops::get(tx, one).map(Some),
        _ => Ok(None),
    }
}

fn send(tx: &Transaction, who: &Who, rank: &str, args: &Value, at: i64) -> Result<String, String> {
    let category = arg(args, "category")?;
    if !CATEGORIES.contains(&category) {
        return Err(format!("category: one of {}", CATEGORIES.join(", ")));
    }
    let text = rules::clean(arg(args, "text")?);
    if text.is_empty() {
        return Err("text is required".into());
    }
    if text.chars().count() > TEXT_MOST {
        return Err(format!("text is over {TEXT_MOST} characters: say the one thing, shorter."));
    }
    let tool = opt(args, "tool");
    if let Some(name) = tool.filter(|name| !known_tool(name)) {
        return Err(format!("tool: {name:?} is no tool of terminum's. Leave it out, or give a name search_tools finds."));
    }
    let task = task_of(tx, who, rank, args)?;
    let sent: i64 = tx.query_row("SELECT count(*) FROM agent_feedback WHERE session_key = ?1 AND created_at > ?2", (&who.key, at - 3600), |r| r.get(0)).map_err(sql)?;
    if sent >= SESSION_HOURLY {
        return Err(format!("This session sent {SESSION_HOURLY} feedback notes in the last hour: keep what is left for one later note."));
    }
    let project = task.as_ref().map_or_else(|| project_of(who), |t| t.project.clone());
    tx.execute("INSERT INTO agent_feedback (project, session_key, agent, role, task, category, tool, created_at, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        (&project, &who.key, &who.agent, rank, task.as_ref().map(|t| &t.key), category, tool, at, &text)).map_err(sql)?;
    let id = tx.last_insert_rowid();
    prune(tx, "agent_feedback", &project, KEPT)?;
    Ok(format!("Kept as feedback {id}: the project's manager and its owner read it, and nothing answers it. Go on with your work."))
}

/// A project's feedback in the window, newest first, and its counts by tool and category over the whole window.
fn list(tx: &Transaction, project: &str, args: &Value, at: i64) -> Result<String, String> {
    let page = Page::of(args, at)?;
    let category = opt(args, "category");
    if let Some(c) = category.filter(|c| !CATEGORIES.contains(c)) {
        return Err(format!("category: one of {}, not {c:?}", CATEGORIES.join(", ")));
    }
    const WHERE: &str = "f.project = ?1 AND f.created_at > ?2 AND (?3 IS NULL OR f.category = ?3) AND (?4 IS NULL OR f.tool = ?4)";
    let filter = (project, page.since, category, opt(args, "tool"));
    let by_tool = objects(tx, &format!("SELECT json_object('tool', f.tool, 'category', f.category, 'count', count(*)) FROM agent_feedback f
        WHERE {WHERE} GROUP BY f.tool, f.category ORDER BY count(*) DESC, f.tool, f.category"), filter)?;
    let feedback = objects(tx, &format!("SELECT json_object('id', f.id, 'at', f.created_at, 'category', f.category, 'tool', f.tool, 'task', t.slug,
        'agent', f.agent, 'role', f.role, 'session', f.session_key, 'text', f.text)
        FROM agent_feedback f LEFT JOIN tasks t ON t.id = f.task WHERE {WHERE} ORDER BY f.id DESC LIMIT ?5"),
        (filter.0, filter.1, filter.2, filter.3, page.limit))?;
    Ok(answer(json!({"days": page.days, "by_tool": by_tool, "feedback": feedback})))
}
