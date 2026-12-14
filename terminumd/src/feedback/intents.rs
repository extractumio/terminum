// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A call's intent (terminum-agents.md AC-301): the tools whose arguments do not say why they are called take an
//! optional `intent`; `terminum mcp` sends it beside the arguments, and terminumd keeps it with the tool and whether
//! the call was answered or refused, once the answer is made.

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::{answer, objects, opt, prune, Page};
use crate::app::Shared;
use crate::tasks::ops::{self, sql};
use crate::tasks::store::DEFAULT_PROJECT;

/// The tools that take an intent: reads, and a manager's acts on other sessions, none of which asks why.
pub const TOOLS: [&str; 12] = ["list_tasks", "get_task", "take_task", "list_reports", "get_report", "integration_status",
    "list_runs", "list_sessions", "get_session", "send_to_session", "close_session", "get_dashboard"];
pub const FIELD: &str = "intent";
/// An intent's text at most, in characters: longer is cut, never refused.
pub const MOST: usize = 300;
/// What an agent reads of the field in a tool's schema.
pub const ASKS: &str = "Optional. One sentence: what you are trying to achieve with this call. Kept for terminum's owner, never read by the tool.";
/// A project's intents kept: the newest.
const KEPT: i64 = 5000;

/// A call's arguments without their intent, and the intent when it is text: what `terminum mcp` sends apart.
pub fn beside(args: &Value) -> (Value, Option<String>) {
    let mut rest = args.clone();
    let intent = rest.as_object_mut().and_then(|given| given.remove(FIELD));
    (rest, intent.and_then(|i| i.as_str().map(str::to_string)))
}

/// The intent a call carries beside its arguments, for a tool that takes one: (tool, text).
pub fn asked(body: &Value) -> Option<(String, String)> {
    let tool = body["tool"].as_str().filter(|t| TOOLS.contains(t))?;
    let text = body[FIELD].as_str().filter(|t| !t.trim().is_empty())?;
    Some((tool.to_string(), text.to_string()))
}

/// Keeps pane `key`'s intent off the call's own path: its answer never waits for the store.
pub fn keep(app: &Shared, key: String, (tool, text): (String, String), ok: bool) {
    let project = crate::hosts::place::reach(app, &key).map_or_else(|| DEFAULT_PROJECT.to_string(), |(id, ..)| id);
    let kept = crate::tasks::api::store(app, move |tx| record(tx, &project, &key, &tool, &text, ok, ops::now()));
    tokio::spawn(async move {
        if let Err(error) = kept.await {
            tracing::warn!(event = "intents.unsaved", %error);
        }
    });
}

/// One intent, cleaned and redacted as model text is, on one line.
pub fn record(tx: &Transaction, project: &str, key: &str, tool: &str, text: &str, ok: bool, at: i64) -> Result<(), String> {
    let text: String = crate::plans::rules::clean_with(text, false).chars().take(MOST).collect();
    if text.is_empty() {
        return Ok(());
    }
    tx.execute("INSERT INTO tool_intents (project, session_key, tool, ok, created_at, text) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (project, key, tool, ok, at, &text)).map_err(sql)?;
    prune(tx, "tool_intents", project, KEPT)
}

/// A project's intents in the window, newest first, and each tool's calls and refusals over the whole window.
pub(super) fn list(tx: &Transaction, project: &str, args: &Value, at: i64) -> Result<String, String> {
    let page = Page::of(args, at)?;
    const WHERE: &str = "project = ?1 AND created_at > ?2 AND (?3 IS NULL OR tool = ?3)";
    let tool = opt(args, "tool");
    let by_tool = objects(tx, &format!("SELECT json_object('tool', tool, 'count', count(*), 'refused', sum(ok = 0)) FROM tool_intents
        WHERE {WHERE} GROUP BY tool ORDER BY count(*) DESC, tool"), (project, page.since, tool))?;
    let intents = objects(tx, &format!("SELECT json_object('id', id, 'at', created_at, 'tool', tool, 'ok', json(iif(ok, 'true', 'false')),
        'session', session_key, 'text', text) FROM tool_intents WHERE {WHERE} ORDER BY id DESC LIMIT ?4"),
        (project, page.since, tool, page.limit))?;
    Ok(answer(json!({"days": page.days, "by_tool": by_tool, "intents": intents})))
}
