// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The board's cards under its filters (AC-105, AC-111).

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::ops::{rows, sql, task_of, Task, COLUMNS, TASK};

/// Display order (AC-105); tools and Dispatcher keep the saved rank when none is requested.
#[derive(Default, Clone, Copy)]
pub enum Sort {
    #[default]
    Ranked,
    Recent,
    Priority,
}

impl Sort {
    pub fn parse(value: Option<&str>) -> Result<Self, String> {
        match value {
            None => Ok(Self::Ranked),
            Some("recent") => Ok(Self::Recent),
            Some("priority") => Ok(Self::Priority),
            _ => Err("Sort: one of recent, priority".into()),
        }
    }
}

/// A page of the board's cards.
#[derive(Default, Clone)]
pub struct Query {
    pub projects: Vec<String>,
    pub severities: Vec<String>,
    pub statuses: Vec<String>,
    pub owner: Option<String>,
    /// one task: whether the board's filters show it
    pub number: Option<i64>,
    /// an agent's reach: tasks of this pane (linked or made), or of this project
    pub reach: Option<(String, Option<String>)>,
    pub text: Option<String>,
    /// an agent's search (list_tasks' query): each word found in the title, the text or the ID, in any order
    pub words: Vec<String>,
    /// the tasks made in this pane: by its agent, or of its records (AC-150)
    pub made_in: Option<String>,
    /// TODO's subtasks too, as cards of their own; every other column's always are (AC-112)
    pub todo_subtasks: bool,
    /// the board's columns: `statuses` name where a card stands (COLUMN), not its status
    pub board: bool,
    /// the archived ones instead of the board's (AC-118)
    pub archived: bool,
    /// only those touched (edited, commented, moved, finished) after this time, or with `since_made` those made after
    /// it; the newest first
    pub since: Option<i64>,
    pub since_made: bool,
    pub sort: Sort,
    pub after: i64,
    pub limit: i64,
}

impl Query {
    /// The time `since` is compared with, and sorted by.
    fn since_column(&self) -> &'static str {
        if self.since_made { "t.created_at" } else { "t.updated_at" }
    }
}

/// `text` for a LIKE with `ESCAPE '\\'`: found as it is.
pub(crate) fn like_escaped(text: &str) -> String {
    text.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// An agent's reach, over `tasks t`: tasks of this pane, linked or made there, and of its project;
/// never by a session's title, which two sessions can share (AC-110, AC-115).
fn reach_sql(pane: &str, project: Option<&str>, args: &mut Vec<String>) -> String {
    let n = bind(args, pane);
    let mut any = format!("t.session_key = {n} OR t.made_in = {n}");
    if let Some(p) = project {
        any.push_str(&format!(" OR t.project = {}", bind(args, p)));
    }
    any
}

/// Whether task number `number` is within that reach.
pub fn within_reach(tx: &Transaction, number: i64, pane: &str, project: Option<&str>) -> Result<bool, String> {
    let mut args = vec![number.to_string()];
    let reach = reach_sql(pane, project, &mut args);
    tx.query_row(&format!("SELECT count(*) FROM tasks t WHERE t.number = ?1 AND ({reach})"), rusqlite::params_from_iter(args.iter()), |r| r.get::<_, i64>(0)).map(|n| n > 0).map_err(sql)
}

/// The board's column a task's card stands in (AC-112): a main task FAILED or WAIT FOR HUMAN with a subtask still open
/// stands in TODO, as the group its subtasks' cards stand apart from; any other in its status's.
pub(crate) const COLUMN: &str = "(CASE WHEN t.status IN ('FAILED', 'WAIT FOR HUMAN') AND EXISTS (SELECT 1 FROM tasks k
    WHERE k.parent = t.id AND k.status <> 'DONE' AND k.archived_at IS NULL) THEN 'TODO' ELSE t.status END)";

/// `v` as the next argument: its mark in the statement.
fn bind(args: &mut Vec<String>, v: impl Into<String>) -> String {
    args.push(v.into());
    format!("?{}", args.len())
}

/// `WHERE …` of what `q` asks, over `tasks t JOIN users u`, and its arguments.
fn filter_of(q: &Query) -> (String, Vec<String>) {
    let mut text = String::from(if q.archived { " WHERE t.archived_at IS NOT NULL" } else { " WHERE t.archived_at IS NULL" });
    let mut args: Vec<String> = Vec::new();
    // a board's column holds its status's tasks, TODO also the main tasks COLUMN puts there: the status keeps its index
    let (mut stored, shown) = (q.statuses.clone(), q.board.then_some(&q.statuses).filter(|s| !s.is_empty()));
    if shown.is_some_and(|s| s.iter().any(|c| c == "TODO")) {
        stored.extend(["FAILED".to_string(), "WAIT FOR HUMAN".to_string()]);
    }
    for (column, values) in [("t.project", &q.projects), ("t.severity", &q.severities), ("t.status", &stored)] {
        if !values.is_empty() {
            let marks = values.iter().map(|v| bind(&mut args, v)).collect::<Vec<_>>().join(", ");
            text.push_str(&format!(" AND {column} IN ({marks})"));
        }
    }
    if let Some(columns) = shown {
        let marks = columns.iter().map(|v| bind(&mut args, v)).collect::<Vec<_>>().join(", ");
        text.push_str(&format!(" AND {COLUMN} IN ({marks})"));
    }
    if let Some(n) = q.number {
        text.push_str(&format!(" AND t.number = {}", bind(&mut args, n.to_string())));
    }
    if let Some((pane, project)) = &q.reach {
        let any = reach_sql(pane, project.as_deref(), &mut args);
        text.push_str(&format!(" AND ({any})"));
    }
    match q.owner.as_deref() {
        Some("agents") => text.push_str(" AND u.kind = 'agent'"),
        Some("humans") => text.push_str(" AND u.kind = 'human'"),
        Some(o) => text.push_str(&format!(" AND t.owner = {}", bind(&mut args, o))),
        None => {}
    }
    for found in q.text.iter().chain(&q.words).filter(|t| !t.is_empty()) {
        let n = bind(&mut args, format!("%{}%", like_escaped(found)));
        text.push_str(&format!(" AND (t.shown LIKE {n} ESCAPE '\\' OR t.body LIKE {n} ESCAPE '\\' OR t.slug LIKE {n} ESCAPE '\\')"));
    }
    if let Some(pane) = &q.made_in {
        text.push_str(&format!(" AND t.made_in = {}", bind(&mut args, pane.as_str())));
    }
    if let Some(at) = q.since {
        text.push_str(&format!(" AND {} > {}", q.since_column(), bind(&mut args, at.to_string())));
    }
    if !q.todo_subtasks {
        text.push_str(" AND (t.parent IS NULL OR t.status <> 'TODO')");
    }
    (text, args)
}

/// INTEGRATION's order is the queue's (terminum-integration.md AC-193): a batch's integration task, then its tasks, by
/// batch, then the queued in the order they were queued.
const QUEUE_ORDER: &str = "(SELECT coalesce(min(b.number), 1e18) FROM integration_batches b WHERE b.state NOT IN ('ended', 'given up') AND (b.task = t.id OR EXISTS (SELECT 1 FROM json_each(b.tasks) WHERE value = t.id))),
    EXISTS (SELECT 1 FROM integration_batches b WHERE b.task = t.id) DESC, (SELECT e.queued_at FROM integration_entries e WHERE e.task = t.id), t.number";

/// The most a list holds.
pub(crate) const LIST_MOST: i64 = 200;

/// In the requested display order, before pagination. `limit` at most LIST_MOST.
pub fn list(tx: &Transaction, q: &Query) -> Result<Vec<Task>, String> {
    let (filter, args) = filter_of(q);
    let limit = if q.limit <= 0 { LIST_MOST } else { q.limit.min(LIST_MOST) };
    let recent = format!("{} DESC, t.number DESC", q.since_column());
    let order = if q.archived { "t.archived_at DESC" } else if q.since.is_some() { &recent }
        else if q.statuses == [super::ops::INTEGRATION] { QUEUE_ORDER } else { match q.sort {
        Sort::Ranked => "t.severity, t.rank",
        Sort::Recent => "t.updated_at DESC, t.number DESC",
        Sort::Priority => "t.severity, t.updated_at DESC, t.number DESC",
    } };   // Archived: newest first (AC-118)
    rows(tx, &format!("{TASK}{filter} ORDER BY {order} LIMIT {limit} OFFSET {}", q.after.max(0)), rusqlite::params_from_iter(args.iter()), task_of)
}

/// How many tasks `q` finds, its `after` and `limit` aside: what a page is a part of.
pub fn count(tx: &Transaction, q: &Query) -> Result<i64, String> {
    let (filter, args) = filter_of(q);
    tx.query_row(&format!("SELECT count(*) FROM tasks t JOIN users u ON u.id = t.owner{filter}"), rusqlite::params_from_iter(args.iter()), |r| r.get(0)).map_err(sql)
}

/// Those of a parent, in the order they were made (AC-112).
pub fn subtasks(tx: &Transaction, parent: &str) -> Result<Vec<Task>, String> {
    rows(tx, &format!("{TASK} WHERE t.parent = ?1 ORDER BY t.number"), [parent], task_of)
}

/// The count of each column's cards under the filter (`q`'s `statuses` ignored), so a head says it.
pub fn counts(tx: &Transaction, q: &Query) -> Result<Value, String> {
    let (filter, args) = filter_of(&Query { statuses: Vec::new(), ..q.clone() });
    let queued = crate::dispatcher::waits::queued_task("t");
    let found: Vec<(String, i64, i64)> = rows(tx, &format!("SELECT col, count(*), SUM(col = 'WAIT FOR HUMAN' AND queued)
        FROM (SELECT {COLUMN} AS col, {queued} AS queued FROM tasks t JOIN users u ON u.id = t.owner{filter}) GROUP BY col"), rusqlite::params_from_iter(args.iter()), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let mut out: serde_json::Map<String, Value> = COLUMNS.iter().map(|c| (c.to_string(), json!(0))).collect();
    // Totals remain pagination's bounds; only the human-wait header separates its queued cards (AC-169).
    out.insert("queued_waiting".into(), json!(found.iter().map(|(_, _, queued)| queued).sum::<i64>()));
    out.extend(found.into_iter().map(|(status, n, _)| (status, json!(n))));
    Ok(Value::Object(out))
}

/// A title equal to an open task's in `project`, case, runs of spaces and end punctuation aside
/// (AC-115): that task.
pub fn repeat_of(tx: &Transaction, project: &str, title: &str) -> Result<Option<String>, String> {
    let wanted = plain(title);
    let open: Vec<(String, String)> = rows(tx, "SELECT slug, shown FROM tasks WHERE project = ?1 AND status <> 'DONE' AND archived_at IS NULL", [project], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(open.into_iter().find(|(_, title)| plain(title) == wanted).map(|(number, _)| number))
}

fn plain(title: &str) -> String {
    title.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches(['.', '!', '?', ':', ';', ',']).to_lowercase()
}

#[cfg(test)]
#[path = "query_tests.rs"]
mod tests;
