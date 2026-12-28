// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! list_tasks (terminum-kanban.md AC-115): a page of short rows that fits an agent's client, with the count of all
//! the tasks found; get_task gives one task's rest.

use serde_json::{json, Value};

use super::{check_supervisor, data, ops, query, Query, Store, Task, Who, NO_PROJECT};

/// A page's tasks: the default, and the most (`limit`).
const PAGE: i64 = 50;
const PAGE_MOST: i64 = 100;
/// The words of a query at most, each found on its own.
const WORDS_MOST: usize = 8;

/// What tells a task from the others: its ID, title (its type's word first), column, severity, owner, last touch;
/// its parent, its subtasks, its session only where it has them.
fn row(t: &Task) -> Value {
    let mut r = json!({"id": t.id, "title": t.title, "status": t.status, "severity": t.severity, "owner": t.owner_name, "updated_at": t.updated_at});
    if let Some(parent) = &t.parent {
        r["parent"] = json!(parent);
    }
    if t.subtasks > 0 {
        r["subtasks"] = json!(format!("{} of {} done", t.subtasks_done, t.subtasks));
    }
    if let Some(session) = &t.session {
        r["session"] = json!(session);
    }
    r
}

/// The rows under the store's lock, their text off it: the walk and hooks wait on that lock.
pub(super) fn list_tasks(store: &Store, who: &Who, args: &Value) -> Result<String, String> {
    // the last hours' tasks (a year's at most): those touched since, or with hours_of "created" those made since
    let since = crate::roles::number(args, "hours", 1..=8760)?.map(|hours| ops::now() - hours * 3600);
    let limit = crate::roles::number(args, "limit", 1..=PAGE_MOST)?.unwrap_or(PAGE);
    let page = crate::roles::number(args, "page", 1..=1_000_000)?.unwrap_or(1);
    let q = Query {
        reach: (!who.supervisor).then(|| (who.key.clone(), who.project.clone())),
        projects: who.project.iter().filter(|_| who.supervisor).cloned().collect(),
        statuses: args["status"].as_str().map(|s| vec![s.to_string()]).unwrap_or_default(),
        severities: args["severity"].as_str().map(|s| vec![s.to_string()]).unwrap_or_default(),
        words: args["query"].as_str().unwrap_or_default().split_whitespace().take(WORDS_MOST).map(str::to_string).collect(),
        todo_subtasks: true,
        since,
        since_made: args["hours_of"] == "created",
        after: (page - 1) * limit,
        limit,
        ..Default::default()
    };
    let (tasks, all) = store.with(|tx| {
        check_supervisor(tx, who, "list_tasks")?;
        let tasks = query::list(tx, &q)?;
        let n = tasks.len() as i64;
        // a page not full is the last one: its place tells the count, with no second reading of every task
        let all = if n < limit && (n > 0 || page == 1) { q.after + n } else { query::count(tx, &q)? };
        Ok((tasks, all))
    })?;
    let more = if tasks.is_empty() && all > 0 {
        format!("\nNo page {page}: {all} tasks in pages of {limit}.")
    } else if (tasks.len() as i64) < all {
        let last = q.after + tasks.len() as i64;
        let next = if last < all { format!("page \"{}\" for the next, or ", page + 1) } else { String::new() };
        format!("\nTasks {}–{last} of {all}: {next}narrow them by query, status, severity or hours. execute_tool(\"get_task\", {{id}}) reads one.", q.after + 1)
    } else {
        String::new()
    };
    // an empty list there is no empty board: said, so a run in Default does not report one (AC-115)
    let own = if who.project.is_none() { NO_PROJECT } else { "" };
    let rows: Vec<Value> = tasks.iter().map(row).collect();
    Ok(format!("{}{own}\n{}{more}", data(who), json!(rows)))
}
