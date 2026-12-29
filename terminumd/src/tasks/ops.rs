// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a task can do, each in the caller's transaction, its history in the same one (AC-106,
//! AC-107, AC-108, AC-113). The rules are here for humans and agents alike; who may ask is the
//! caller's (`tools.rs` for agents).

use rusqlite::{OptionalExtension, Params, Row, Transaction};
use serde::Serialize;
use serde_json::{json, Value};

use super::store::{DEFAULT_PROJECT, HUMAN};

pub const COLUMNS: [&str; 6] = ["TODO", "IN PROGRESS", "WAIT FOR HUMAN", "INTEGRATION", "FAILED", "DONE"];
/// Queued for integration (terminum-integration.md AC-187): only integrate puts a task there.
pub const INTEGRATION: &str = "INTEGRATION";
pub const SEVERITIES: [&str; 4] = ["P0", "P1", "P2", "P3"];
pub(crate) const TITLE_MOST: usize = 200;
pub const TEXT_MOST: usize = 1 << 20;
pub const COMMENT_MOST: usize = 256 << 10;

pub fn sql(e: rusqlite::Error) -> String {
    super::store::message(&e)
}

/// For event alias `e` and task alias `t`: ignore history before the task joined its current project.
pub(crate) const CURRENT_PROJECT_HISTORY: &str = "AND e.rowid > coalesce(
    (SELECT max(m.rowid) FROM events m WHERE m.task = t.id AND m.kind = 'project'), 0)";

/// Every row `query` finds.
pub(crate) fn rows<T>(tx: &Transaction, query: &str, params: impl Params, f: impl FnMut(&Row) -> rusqlite::Result<T>) -> Result<Vec<T>, String> {
    tx.prepare_cached(query).map_err(sql)?.query_map(params, f).map_err(sql)?.collect::<Result<_, _>>().map_err(sql)
}

pub use super::users::{agent_named, agent_user, pool_user, pool_user_id};
pub use super::columns::{move_marked, move_to};
pub(crate) use super::columns::{check_free, place};
pub use super::comments::{answers, carried, change_comment, comment, comment_as, history, how_left, keep_human_comment, left_queue, newest_by, notice, noticed, questions, Carried};
pub(crate) use super::users::user_name;

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// A task as the board and the tools see it, without its text.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Task {
    pub id: String,
    pub project: String,
    pub parent: Option<String>,
    /// as shown: its type's word, then its title (AC-199)
    pub title: String,
    /// its title as kept, without its type's word
    pub name: String,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_link: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub status: String,
    pub severity: String,
    pub owner: String,
    pub owner_name: String,
    pub owner_kind: String,
    pub by_agent: bool,
    pub supervisor_marked: bool,
    pub session: Option<String>,
    pub files: i64,
    pub subtasks_done: i64,
    pub subtasks: i64,
    /// the time a RUN's agent has for it (terminum-dispatcher.md AC-126)
    pub budget_seconds: Option<i64>,
    /// off the board since then (AC-118)
    pub archived_at: Option<i64>,
    /// its key's start: what names it whatever its ID becomes (AC-148)
    pub uid: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// the row's key and place in its column: the rules', never shown
    #[serde(skip)]
    pub(crate) key: String,
    #[serde(skip)]
    rank: f64,
}

pub(super) const TASK: &str = "SELECT t.slug, t.project, (SELECT p.slug FROM tasks p WHERE p.id = t.parent), t.shown, t.status, t.severity,
    t.owner, u.name, u.kind, t.by_agent, t.session_key,
    (SELECT count(*) FROM files f WHERE f.task = t.id),
    (SELECT count(*) FROM tasks s WHERE s.parent = t.id AND s.status = 'DONE' AND s.archived_at IS NULL),
    (SELECT count(*) FROM tasks s WHERE s.parent = t.id AND s.archived_at IS NULL), t.id, t.rank, t.budget_seconds, t.archived_at, t.created_at, t.updated_at,
    t.title, t.type, t.external_link, t.target,
    EXISTS (SELECT 1 FROM supervisor_task_marks m WHERE m.task = t.id)
    FROM tasks t JOIN users u ON u.id = t.owner";

pub(super) fn task_of(r: &Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: r.get(0)?,
        project: r.get(1)?,
        parent: r.get(2)?,
        title: r.get(3)?,
        name: r.get(20)?,
        kind: r.get(21)?,
        external_link: r.get(22)?,
        target: r.get(23)?,
        status: r.get(4)?,
        severity: r.get(5)?,
        owner: r.get(6)?,
        owner_name: r.get(7)?,
        owner_kind: r.get(8)?,
        by_agent: r.get::<_, i64>(9)? != 0,
        supervisor_marked: r.get(24)?,
        session: r.get(10)?,
        files: r.get(11)?,
        subtasks_done: r.get(12)?,
        subtasks: r.get(13)?,
        budget_seconds: r.get(16)?, archived_at: r.get(17)?,
        uid: r.get::<_, String>(14)?.chars().take(super::slugs::UID_LEN).collect(),
        created_at: r.get(18)?,
        updated_at: r.get(19)?,
        key: r.get(14)?,
        rank: r.get(15)?,
    })
}

/// A task's number, the store's order, from its ID, one it had or its key's start (AC-148).
pub fn number_of(tx: &Transaction, id: &str) -> Result<i64, String> {
    super::slugs::resolve(tx, id)?.ok_or_else(|| super::slugs::not_found(id))
}

fn of_task<T>(tx: &Transaction, id: &str, query: &str, f: impl FnOnce(&Row) -> rusqlite::Result<T>) -> Result<T, String> {
    tx.query_row(query, [number_of(tx, id)?], f).optional().map_err(sql)?.ok_or_else(|| super::slugs::not_found(id))
}

/// The row's key of task `id`.
pub(crate) fn key_of(tx: &Transaction, id: &str) -> Result<String, String> {
    of_task(tx, id, "SELECT id FROM tasks WHERE number = ?1", |r| r.get(0))
}

pub fn get(tx: &Transaction, id: &str) -> Result<Task, String> {
    of_task(tx, id, &format!("{TASK} WHERE t.number = ?1"), task_of)
}

pub fn text_of(tx: &Transaction, id: &str) -> Result<String, String> {
    of_task(tx, id, "SELECT body FROM tasks WHERE number = ?1", |r| r.get(0))
}

/// One line of a task's history; a comment is one too. Its id.
pub fn log(tx: &Transaction, task_key: &str, author: &str, kind: &str, text: &str, data: Option<&Value>, at: i64) -> Result<String, String> {
    let id = crate::auth::crypto::random_hex::<16>();
    tx.execute("INSERT INTO events (id, task, at, author, kind, text, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
               (&id, task_key, at, author, kind, text, data.map(Value::to_string))).map_err(sql)?;
    Ok(id)
}

pub(super) fn touch(tx: &Transaction, key: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE tasks SET updated_at = ?1 WHERE id = ?2", (at, key)).map(|_| ()).map_err(sql)
}

/// The rank that stands above every card of a column's severity: new tasks and moves go on top.
pub(super) fn top_rank(tx: &Transaction, status: &str, severity: &str) -> Result<f64, String> {
    let min: Option<f64> = tx.query_row("SELECT min(rank) FROM tasks WHERE status = ?1 AND severity = ?2 AND archived_at IS NULL", (status, severity), |r| r.get(0)).map_err(sql)?;
    Ok(min.map_or(0.0, |m| m - 1.0))
}

/// A title as kept: nothing that hides or reorders it, whoever writes it.
pub(crate) fn check_title(title: &str) -> Result<String, String> {
    let cleaned = crate::termtext::clean(title, false);
    let t = cleaned.trim();
    if t.is_empty() || t.chars().count() > TITLE_MOST {
        return Err(format!("Title: 1–{TITLE_MOST} characters"));
    }
    Ok(t.to_string())
}

pub(super) fn check_text(text: &str) -> Result<(), String> {
    if text.len() > TEXT_MOST { Err("Text: at most 1 MiB".into()) } else { Ok(()) }
}

pub(crate) fn check_comment(text: &str) -> Result<(), String> {
    if text.len() > COMMENT_MOST { Err("Comment: at most 256 KiB".into()) } else { Ok(()) }
}

pub(super) fn check_severity(s: &str) -> Result<(), String> {
    if SEVERITIES.contains(&s) { Ok(()) } else { Err(format!("Severity: one of {}", SEVERITIES.join(", "))) }
}

/// A project's own text setting, a column of `projects` (none: the caller's default).
pub(super) fn project_text(tx: &Transaction, project: &str, column: ProjectText) -> Result<Option<String>, String> {
    let own: Option<Option<String>> = tx.query_row(&format!("SELECT {} FROM projects WHERE id = ?1", column.0), [project], |r| r.get(0)).optional().map_err(sql)?;
    Ok(own.flatten())
}

/// Keeps a project's text setting; `None` keeps none (the default).
pub(super) fn set_project_text(tx: &Transaction, project: &str, column: ProjectText, kept: Option<&str>) -> Result<(), String> {
    tx.execute(&format!("UPDATE projects SET {} = ?1 WHERE id = ?2", column.0), (kept, project)).map_err(sql)?;
    Ok(())
}

/// A text column of `projects` a setting is kept in: only these, never a name from outside.
#[derive(Clone, Copy)]
pub(super) struct ProjectText(&'static str);
pub(super) const TEMPLATE_COLUMN: ProjectText = ProjectText("task_template");
pub(super) const LANGUAGE_COLUMN: ProjectText = ProjectText("language");
pub(crate) fn check_project(tx: &Transaction, project: &str) -> Result<(), String> {
    let found: Option<i64> = tx.query_row("SELECT 1 FROM projects WHERE id = ?1", [project], |r| r.get(0)).optional().map_err(sql)?;
    found.map(|_| ()).ok_or_else(|| "That project is gone.".to_string())
}

/// What makes a task.
#[derive(Default, Clone)]
pub struct NewTask {
    /// a type's word before it sets the type (AC-199)
    pub title: String,
    /// its type by name; empty: none
    pub kind: Option<String>,
    pub attrs: super::attrs::Attrs,
    pub text: String,
    pub project: Option<String>,
    pub parent: Option<String>,
    pub severity: Option<String>,
    pub owner: Option<String>,
    pub session: Option<String>,
    /// made by an agent: the most open tasks by agents its project may hold (settings.json's agentOpenTasks, AC-115)
    pub by_agent: Option<i64>,
    pub made_in: Option<String>,
    /// a schedule's firing made it: IN PROGRESS from its first moment, its ID saying so (terminum-schedules.md AC-162)
    pub scheduled: bool,
    /// a batch's integration task: INTEGRATION from its first moment, I_ before its ID (terminum-integration.md AC-194)
    pub integration: bool,
}

/// A new task's window with no project chosen (terminum-kanban.md AC-106).
const TASK_NEEDS_PROJECT: &str = "Choose the project to make it in.";

/// The project a request names: none named, Default; named empty, a window's choice not made, refused in
/// `refusal`'s words, never Default (AC-106, terminum-schedules.md AC-160).
pub fn chosen_project(named: Option<&str>, refusal: &str) -> Result<String, String> {
    match named {
        None => Ok(DEFAULT_PROJECT.to_string()),
        Some("") => Err(refusal.to_string()),
        Some(p) => Ok(p.to_string()),
    }
}
pub fn create(tx: &Transaction, author: &str, new: NewTask, at: i64) -> Result<Task, String> {
    let (title, kind) = super::attrs::titled(new.title.trim(), new.kind.as_deref())?;
    let title = check_title(&title)?;
    check_text(&new.text)?;
    let severity = new.severity.unwrap_or_else(|| "P2".into());
    check_severity(&severity)?;
    let parent = match &new.parent {
        Some(p) => {
            let up = get(tx, p)?;
            if up.parent.is_some() {
                return Err("A subtask cannot have subtasks".into());
            }
            Some((up.key, up.project))
        }
        None => None,
    };
    let project = match parent.as_ref() {
        Some((_, p)) => p.clone(),
        None => chosen_project(new.project.as_deref(), TASK_NEEDS_PROJECT)?,
    };
    check_project(tx, &project)?;
    if let Some(most) = new.by_agent {
        crate::supervisor::experiment_review::check_duplicate(tx, &project, &title)?;
        let open: i64 = tx.query_row("SELECT count(*) FROM (SELECT 1 FROM tasks WHERE project = ?1 AND by_agent = 1 AND archived_at IS NULL AND status <> 'DONE'
            AND id NOT IN (SELECT task FROM supervisor_task_marks) LIMIT ?2)", rusqlite::params![project, most], |r| r.get(0)).map_err(sql)?;
        if open >= most {
            return Err(format!("This project holds {most} open tasks by agents, the most settings.json's \"agentOpenTasks\" allows. Ask the user to close some, or to raise that limit."));
        }
    }
    let owner = new.owner.unwrap_or_else(|| HUMAN.to_string());
    let status = if new.scheduled { "IN PROGRESS" } else if new.integration { INTEGRATION } else { "TODO" };
    let rank = top_rank(tx, status, &severity)?;
    let number: i64 = tx.query_row("SELECT coalesce(max(number), 0) + 1 FROM tasks", [], |r| r.get(0)).map_err(sql)?;
    let key = crate::auth::crypto::random_hex::<16>();
    tx.execute("INSERT INTO tasks (id, number, project, parent, title, body, status, severity, rank, owner, by_agent, session_key, made_in, updated_at, created_at, type)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?14, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13, ?15)",
               rusqlite::params![key, number, project, parent.as_ref().map(|(k, _)| k), title, new.text, severity, rank, owner,
                   new.by_agent.is_some() || author.strip_prefix("supervisor:") == Some(project.as_str()), new.session, new.made_in, at, status, kind.flatten()]).map_err(sql)?;
    let slug = super::slugs::assign(tx, &key, &project, if new.scheduled { "S_" } else if new.integration { "I_" } else { "" })?;
    log(tx, &key, author, "made", &format!("{} made it", user_name(tx, author)?), None, at)?;
    super::attrs::apply(tx, author, &key, &new.attrs, at)?;
    let task = get(tx, &slug)?;
    crate::supervisor::task_created(tx, author, &task, &new.text, at)?;
    Ok(task)
}

pub(super) fn pane_of(key: &str) -> &str {
    key.rsplit(':').next().unwrap_or(key)
}
/// A card dragged within its column: above `before`, last with none. A card dropped among another
/// severity's stays its severity, on top of its own (AC-105).
pub fn reorder(tx: &Transaction, id: &str, before: Option<&str>, at: i64) -> Result<(), String> {
    let task = get(tx, id)?;
    let key = &task.key;
    let neighbour = before.map(|b| get(tx, b)).transpose()?;
    let rank = match neighbour {
        Some(n) if n.severity == task.severity && n.status == task.status => {
            let above: Option<f64> = tx.query_row("SELECT max(rank) FROM tasks WHERE status = ?1 AND severity = ?2 AND archived_at IS NULL AND rank < ?3 AND id <> ?4 AND id <> ?5",
                                                  (&task.status, &task.severity, n.rank, &n.key, key), |r| r.get(0)).map_err(sql)?;
            above.map_or(n.rank - 1.0, |a| (a + n.rank) / 2.0)
        }
        Some(_) => top_rank(tx, &task.status, &task.severity)?,
        None => {
            let max: Option<f64> = tx.query_row("SELECT max(rank) FROM tasks WHERE status = ?1 AND severity = ?2 AND archived_at IS NULL AND id <> ?3", (&task.status, &task.severity, key), |r| r.get(0)).map_err(sql)?;
            max.map_or(0.0, |m| m + 1.0)
        }
    };
    tx.execute("UPDATE tasks SET rank = ?1, updated_at = ?2 WHERE id = ?3", (rank, at, key)).map(|_| ()).map_err(sql)
}

/// A task's time budget (AC-126): 5 minutes to 7 days; none takes it off.
pub fn set_budget(tx: &Transaction, author: &str, id: &str, minutes: Option<i64>, at: i64) -> Result<(), String> {
    if minutes.is_some_and(|m| !(5..=7 * 24 * 60).contains(&m)) {
        return Err("Budget: 5 minutes to 7 days".to_string());
    }
    let key = key_of(tx, id)?;
    tx.execute("UPDATE tasks SET budget_seconds = ?1, updated_at = ?2 WHERE id = ?3", (minutes.map(|m| m * 60), at, &key)).map_err(sql)?;
    let who = user_name(tx, author)?;
    let said = minutes.map_or(format!("{who} took its budget off"), |m| format!("{who} set its budget to {m} minutes"));
    log(tx, &key, author, "edit", &said, None, at).map(|_| ())
}

/// Where a project's agents start: its name, server and folder (terminum-dispatcher.md AC-140).
pub(crate) fn project_place(tx: &Transaction, project: &str) -> Result<(String, Option<String>, String), String> {
    tx.query_row("SELECT name, host, dir FROM projects WHERE id = ?1", [project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(sql)
}

/// A project with no folder starts nothing: no one knows where (terminum-dispatcher.md AC-140).
pub(crate) fn no_folder(project: &str, dir: &str) -> Result<(), String> {
    if dir.is_empty() { Err(format!("{project} has no folder: set it in its window.")) } else { Ok(()) }
}

/// Its owner, with no line in its history: Dispatcher's run says who took it.
pub(crate) fn set_owner(tx: &Transaction, key: &str, owner: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE tasks SET owner = ?1, updated_at = ?2 WHERE id = ?3", (owner, at, key)).map(|_| ()).map_err(sql)
}

/// What a human may change in a task's window; absent keeps.
#[derive(Default)]
pub struct Edit {
    /// a type's word before it sets the type too (AC-199)
    pub title: Option<String>,
    /// its type by name; empty: none
    pub kind: Option<String>,
    pub attrs: super::attrs::Attrs,
    pub text: Option<String>,
    pub severity: Option<String>,
    pub owner: Option<String>,
}

/// A human has reworded the task, renamed it, changed or purged its text: its title and text are
/// theirs since (AC-154): such an event says `data.words`; one written before that, its text.
pub fn worded_by_human(tx: &Transaction, key: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM events e JOIN users u ON u.id = e.author WHERE e.task = ?1 AND e.kind = 'edit' AND u.kind = 'human'
                  AND (json_extract(e.data, '$.words') OR (e.data IS NULL AND (e.text LIKE '% renamed it' OR e.text LIKE '% changed its text' OR e.text LIKE '% purged its text'))))",
                 [key], |r| r.get(0)).map_err(sql)
}

pub fn edit(tx: &Transaction, author: &str, id: &str, change: Edit, at: i64) -> Result<(), String> {
    if change.title.is_none() && change.text.is_none() && change.severity.is_none() && change.owner.is_none() && change.kind.is_none() && change.attrs.is_empty() {
        return Ok(());
    }
    let key = key_of(tx, id)?;
    let who = user_name(tx, author)?;
    let kind = match change.title {
        Some(t) => {
            let (t, kind) = super::attrs::titled(t.trim(), change.kind.as_deref())?;
            let t = check_title(&t)?;
            let was: String = tx.query_row("SELECT title FROM tasks WHERE id = ?1", [&key], |r| r.get(0)).map_err(sql)?;
            if was != t {
                tx.execute("UPDATE tasks SET title = ?1 WHERE id = ?2", (&t, &key)).map_err(sql)?;
                log(tx, &key, author, "edit", &format!("{who} renamed it"), Some(&json!({"words": true})), at)?;
            }
            kind
        }
        None => change.kind.as_deref().map(super::attrs::check_type).transpose()?,
    };
    if let Some(k) = kind {
        super::attrs::set_type(tx, author, &key, k, at)?;
    }
    super::attrs::apply(tx, author, &key, &change.attrs, at)?;
    if let Some(text) = change.text {
        check_text(&text)?;
        tx.execute("UPDATE tasks SET body = ?1 WHERE id = ?2", (&text, &key)).map_err(sql)?;
        log(tx, &key, author, "edit", &format!("{who} changed its text"), Some(&json!({"words": true})), at)?;
    }
    if let Some(s) = change.severity {
        check_severity(&s)?;
        let task = get(tx, id)?;
        if task.severity != s {
            let rank = top_rank(tx, &task.status, &s)?;
            tx.execute("UPDATE tasks SET severity = ?1, rank = ?2 WHERE id = ?3", (&s, rank, &key)).map_err(sql)?;
            log(tx, &key, author, "edit", &format!("{who} set severity {s}"), None, at)?;
        }
    }
    if let Some(o) = change.owner {
        let name = user_name(tx, &o)?;
        tx.execute("UPDATE tasks SET owner = ?1 WHERE id = ?2", (&o, &key)).map_err(sql)?;
        log(tx, &key, author, "edit", &format!("{who} gave it to {name}"), None, at)?;
    }
    touch(tx, &key, at)
}

/// Links a session (AC-113), or unlinks with none.
pub fn link(tx: &Transaction, author: &str, id: &str, session: Option<&str>, at: i64) -> Result<(), String> {
    let task = get(tx, id)?;
    let key = &task.key;
    if let (Some(s), "IN PROGRESS") = (session, task.status.as_str()) {
        check_free(tx, s, key)?;
    }
    tx.execute("UPDATE tasks SET session_key = ?1, updated_at = ?2 WHERE id = ?3", (session, at, key)).map_err(sql)?;
    let who = user_name(tx, author)?;
    if session.is_some() && author != super::store::DISPATCHER { super::schedules::taken(tx, key)?; }   // work began there (AC-162)
    let said = if session.is_some() { format!("{who} linked a session") } else { format!("{who} unlinked its session") };
    log(tx, key, author, "session", &said, None, at).map(|_| ())
}

/// What became of a move to another project.
#[derive(Debug, PartialEq)]
pub enum ProjectMove {
    Done,
    /// the task moved, and this session goes where it went
    SessionFollows(String),
    /// it has a session: nothing moved until the human says what becomes of that
    Ask,
}

/// Takes a task off the board, or brings it back to where it stood (AC-118).
pub fn archive(tx: &Transaction, author: &str, id: &str, on: bool, at: i64) -> Result<(), String> {
    let key = key_of(tx, id)?;
    tx.execute("UPDATE tasks SET archived_at = CASE WHEN ?1 THEN ?2 END, updated_at = ?2 WHERE id = ?3", (on, at, &key)).map_err(sql)?;
    let who = user_name(tx, author)?;
    log(tx, &key, author, "archive", &if on { format!("Archived by {who}") } else { format!("{who} brought it back") }, None, at).map(|_| ())
}

/// A human moves a task to `project` (AC-113): a session goes with it (`choice` "move") unless it
/// holds another open task, or is unlinked (any other choice); with no choice, that is asked first.
pub fn change_project(tx: &Transaction, author: &str, id: &str, project: &str, choice: Option<&str>, at: i64) -> Result<ProjectMove, String> {
    let task = get(tx, id)?;
    if task.project == project {
        return Ok(ProjectMove::Done);
    }
    let Some(session) = task.session else {
        set_project(tx, author, id, project, at)?;
        return Ok(ProjectMove::Done);
    };
    match choice {
        None => Ok(ProjectMove::Ask),
        Some("move") => {
            crate::boss::seat::may_leave(tx, &session)?;
            let other: Option<String> = tx.query_row("SELECT slug FROM tasks WHERE session_key = ?1 AND id <> ?2 AND status <> 'DONE' AND archived_at IS NULL", (&session, &task.key), |r| r.get(0))
                .optional().map_err(sql)?;
            if let Some(other) = other {
                return Err(format!("This session also holds {other}: unlink it, or move {other} first."));
            }
            set_project(tx, author, id, project, at)?;
            Ok(ProjectMove::SessionFollows(session))
        }
        Some(_) => {
            link(tx, author, id, None, at)?;
            set_project(tx, author, id, project, at)?;
            Ok(ProjectMove::Done)
        }
    }
}

/// Another project, its subtasks with it, in one transaction (AC-112).
fn set_project(tx: &Transaction, author: &str, id: &str, project: &str, at: i64) -> Result<(), String> {
    check_project(tx, project)?;
    let key = key_of(tx, id)?;
    let who = user_name(tx, author)?;
    let (name, _, _) = project_place(tx, project)?;
    let kids: Vec<String> = rows(tx, "SELECT id FROM tasks WHERE parent = ?1", [&key], |r| r.get(0))?;
    let held: Option<String> = tx.query_row("SELECT slug FROM tasks WHERE parent = ?1 AND session_key IS NOT NULL", [&key], |r| r.get(0)).optional().map_err(sql)?;
    if let Some(kid) = held {
        return Err(format!("{kid} has a session of its own: unlink it first."));
    }
    for k in std::iter::once(&key).chain(kids.iter()) {
        // the agent a human chose for it is its old project's (terminum-dispatcher.md AC-137): none is named now
        tx.execute("UPDATE tasks SET project = ?1, agent = NULL, updated_at = ?2 WHERE id = ?3", (project, at, k)).map_err(sql)?;
        // it takes the project's next ID; the one it had still finds it (AC-148)
        let slug = super::slugs::assign(tx, k, project, "")?;
        log(tx, k, author, "project", &format!("{who} moved it to {name}, as {slug}"), None, at)?;
        super::attrs::moved(tx, author, k, at)?;
    }
    Ok(())
}

/// A human wipes the task's text for good, a secret pasted by mistake (AC-109).
pub fn purge_text(tx: &Transaction, author: &str, id: &str, at: i64) -> Result<(), String> {
    let key = key_of(tx, id)?;
    tx.execute("UPDATE tasks SET body = '', updated_at = ?1 WHERE id = ?2", (at, &key)).map_err(sql)?;
    let who = user_name(tx, author)?;
    log(tx, &key, author, "edit", &format!("{who} purged its text"), Some(&json!({"words": true})), at).map(|_| ())
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod tests;
