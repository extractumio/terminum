// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The message history (terminum.md AC-147, terminum-terminal.md AC-90): each message sent in a pane,
//! a shell's command at Enter or a coding agent's prompt, a row of the tasks' store's `messages`
//! table beside the input log, its words in `messages_fts` (FTS5) for the Message history's
//! search (AC-151) and its rows for the Dashboard (AC-152, `crate::dashboard`). What is kept out and how a text is
//! redacted: `crate::sent`. Called off the async workers, in the store's transactions.

pub mod api;
pub mod own;
pub mod search;
#[cfg(test)]
mod tests;

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

/// A message to keep.
#[derive(Clone, Debug, Default)]
pub struct Message {
    /// unix ms
    pub at: i64,
    /// `users.id`: `human`, `dispatcher`
    pub sender: String,
    /// `hook` (the agent's own prompt) or `page` (what stood at the cursor)
    pub via: String,
    pub agent: Option<String>,
    /// the pane's state key
    pub pane: String,
    /// the history line its text began on, a hint (AC-90)
    pub line: Option<i64>,
    /// the pane's server ("local" for every server of this Mac) and folder: the old per-folder history's project
    pub host: String,
    pub cwd: String,
    /// the session list's title of the pane, and its project there
    pub title: Option<String>,
    pub project: Option<String>,
    pub project_name: Option<String>,
    /// the IDs of the tasks not done whose session the pane was (`tasks::marks::of_session`), comma-separated
    pub tasks: Option<String>,
    pub text: String,
}

/// How a turn a coding agent writes into its own conversation begins, which its hook speaks as
/// a prompt though no one typed it: Claude Code's notice that a background task ended, another
/// session's or agent's message, a delivery notice, a status check the agent scheduled itself
/// (AC-90), terminum's question about the plan at a turn's end, which Codex takes as a prompt (AC-97). Never kept.
const INJECTED: [&str; 6] = ["<task-notification>", "<cross-session-message", "<agent-message", "[Cross-session ", "[status timer]",
                             crate::plans::QUESTION];

/// Whether a coding agent's prompt is one of its own turns (`INJECTED`), not a human's or Dispatcher's.
pub fn injected(text: &str) -> bool {
    let t = text.trim_start();
    INJECTED.iter().any(|p| t.starts_with(p))
}

pub(crate) fn sql(e: rusqlite::Error) -> String {
    format!("The message history: {e}")
}

/// The columns `item` reads, in its order, of the messages as `m` (`m.` or ""); the last, the local day it
/// was sent (as the day strip counts).
pub fn columns(m: &str) -> String {
    let cols = ["id", "at", "sender", "via", "agent", "pane", "line", "host", "cwd", "title", "project", "project_name", "text", "tasks"];
    format!("{}, date({m}at / 1000, 'unixepoch', 'localtime')", cols.map(|c| format!("{m}{c}")).join(", "))
}
/// How many `columns` are.
pub const N_COLUMNS: usize = 15;

/// A row of `columns` as the page reads a message: `at` in unix seconds (AC-90's shape), `key` its pane.
pub fn item(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let at: i64 = r.get(1)?;
    let mut v = json!({"id": r.get::<_, i64>(0)?, "at": at / 1000, "ms": at, "sender": r.get::<_, String>(2)?, "via": r.get::<_, String>(3)?,
                       "key": r.get::<_, String>(5)?, "host": r.get::<_, String>(7)?, "path": r.get::<_, String>(8)?, "text": r.get::<_, String>(12)?,
                       "day": r.get::<_, String>(14)?});
    for (i, k) in [(4, "agent"), (9, "title"), (10, "project"), (11, "project_name")] {
        if let Some(s) = r.get::<_, Option<String>>(i)?.filter(|s| !s.is_empty()) {
            v[k] = json!(s);
        }
    }
    if let Some(line) = r.get::<_, Option<i64>>(6)? {
        v["line"] = json!(line);
    }
    if let Some(tasks) = r.get::<_, Option<String>>(13)?.filter(|t| !t.is_empty()) {
        v["tasks"] = json!(tasks.split(',').collect::<Vec<_>>());
    }
    Ok(v)
}

/// Keeps `m`; its id.
pub fn insert(tx: &Transaction, m: &Message) -> Result<i64, String> {
    tx.prepare_cached("INSERT INTO messages (at, sender, via, agent, pane, line, host, cwd, title, project, project_name, text, tasks) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)")
        .and_then(|mut st| st.execute(rusqlite::params![m.at, m.sender, m.via, m.agent, m.pane, m.line, m.host, m.cwd, m.title, m.project, m.project_name, m.text, m.tasks]))
        .map_err(sql)?;
    Ok(tx.last_insert_rowid())
}

/// The `n`-th newest message of folder (`host`, `cwd`) (0: the last) and how many it has.
pub fn nth_of_folder(tx: &Transaction, host: &str, cwd: &str, n: usize) -> Result<(usize, Option<Value>), String> {
    let total: i64 = tx.query_row("SELECT count(*) FROM messages WHERE host = ?1 AND cwd = ?2", (host, cwd), |r| r.get(0)).map_err(sql)?;
    let n = i64::try_from(n).unwrap_or(i64::MAX);
    let item = tx.query_row(&format!("SELECT {} FROM messages WHERE host = ?1 AND cwd = ?2 ORDER BY at DESC, id DESC LIMIT 1 OFFSET ?3", columns("")), (host, cwd, n), item)
        .optional().map_err(sql)?;
    Ok((total as usize, item))
}

/// The message `id`, if kept.
pub fn by_id(tx: &Transaction, id: i64) -> Result<Option<Value>, String> {
    tx.query_row(&format!("SELECT {} FROM messages WHERE id = ?1", columns("")), [id], item).optional().map_err(sql)
}

/// The `most` newest messages sent in pane `pane` that can be placed: (text, line, an agent's prompt), newest
/// first; one without a line (no page saw it typed: Ask's, Dispatcher's, another device's) only an agent's
/// prompt, which its transcript's prompt rows place.
pub fn of_pane(tx: &Transaction, pane: &str, most: usize) -> Result<Vec<(String, Option<i64>, bool)>, String> {
    let mut st = tx.prepare_cached("SELECT text, line, agent IS NOT NULL AND agent != '' FROM messages WHERE pane = ?1 AND (line IS NOT NULL OR (agent IS NOT NULL AND agent != '')) ORDER BY at DESC, id DESC LIMIT ?2").map_err(sql)?;
    let rows = st.query_map((pane, most as i64), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

/// The highest N of a "Quote #N" pane `pane` sent (AC-37), 0 when none.
pub fn highest_quote(tx: &Transaction, pane: &str) -> Result<u64, String> {
    let mut st = tx.prepare_cached("SELECT text FROM messages WHERE pane = ?1 AND text LIKE '%Quote #%'").map_err(sql)?;
    let texts = st.query_map([pane], |r| r.get::<_, String>(0)).map_err(sql)?;
    let mut most = 0;
    for t in texts {
        most = most.max(crate::sent::quote_numbers(&t.map_err(sql)?).into_iter().max().unwrap_or(0));
    }
    Ok(most)
}

/// Messages older than the input log's days, then the oldest beyond `rows`, go (its writer's hourly
/// trim), and an agent's own turns its hooks gave (`injected`), kept before they were told apart.
/// Newest is by time, never by id: rows kept before this store had them came in later.
pub fn trim(tx: &Transaction, now_ms: i64, days: i64, rows: i64) -> Result<(), String> {
    let head = "ltrim(substr(text, 1, 64), ' ' || char(9, 10, 13))";
    let any = INJECTED.map(|p| format!("substr({head}, 1, {}) = '{p}'", p.len())).join(" OR ");
    tx.execute(&format!("DELETE FROM messages WHERE via = 'hook' AND ({any})"), []).map_err(sql)?;
    tx.execute("DELETE FROM messages WHERE at < ?1", [now_ms - days * 86_400_000]).map_err(sql)?;
    tx.execute("DELETE FROM messages WHERE id IN (SELECT id FROM messages ORDER BY at DESC, id DESC LIMIT -1 OFFSET ?1)", [rows]).map_err(sql)?;
    Ok(())
}
