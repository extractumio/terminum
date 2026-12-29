// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A project's pool of agents (`terminum-dispatcher.md` AC-137): what RUN can start there, each agent one
//! project's; where it starts is the project's too (AC-140). A signed-in page changes them, and a project's
//! manager its own by its tools (terminum-agents.md AC-180), never a worker; a command is kept as written.

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::{patch, post};
use axum::{Json, Router};
use rusqlite::Transaction;
use serde::Serialize;
use serde_json::{json, Value};

use super::api::{answer, store, told_projects};
use super::ops::{rows, sql};
use super::store::DEFAULT_PROJECT;
use crate::app::Shared;
use crate::termtext::{has_control, stray};
use crate::cli::agentsetup::label;
use crate::tmux::hookstate::AGENTS;

const MOST_NAME: usize = 40;
/// The most of one agent, or of a project's agents, at once (terminum-dispatcher.md AC-141).
pub const MOST_AT_ONCE: i64 = 100;
const MOST_LINE: usize = 1000;

#[derive(Clone, Serialize)]
pub struct Agent {
    pub id: String,
    /// the one project whose pool it is in (AC-137)
    pub project: String,
    pub name: String,
    pub kind: String,
    pub command: String,
    pub effort: String,
    /// its place in the palette (listparts.js): none of two share one while another is free
    pub color: i64,
    /// how many of it may run at once (terminum-dispatcher.md AC-141)
    pub at_once: i64,
    /// what it may spend in 7 and in 30 days, in million tokens; shown, never enforced (AC-143)
    pub week_limit: Option<f64>,
    pub month_limit: Option<f64>,
    /// what starts it: its command with its effort
    pub line: String,
    /// the host it starts on, in that host's folder, when its project is that host's (AC-291); none: its project's place
    pub host: Option<String>,
}

/// The effort a kind takes, as its command line names it; empty goes by the agent's own setting.
pub const EFFORTS: [(&str, &[&str]); 2] = [("claude", &["low", "medium", "high", "xhigh", "max"]), ("codex", &["low", "medium", "high", "xhigh"])];

/// How a kind's command line names an effort.
fn effort_flag(kind: &str) -> &'static str {
    if kind == "codex" { "model_reasoning_effort" } else { "--effort" }
}

/// What ends one program's command and starts another's: an effort after it would go to the last program.
const SEPARATORS: [char; 4] = [';', '|', '&', '#'];

/// What a run's agent takes after its command (terminum-dispatcher.md AC-156, §9 "Inline and in its pane"): its
/// inline TUI, which the gate reads, and, for Codex, its own process. A Codex attached to its shared app-server runs
/// its MCP servers and hooks there, without the pane's `TMUX_PANE`: no terminum tools, no hook; any `-c` keeps it in
/// its own process, and Codex takes `-c` again after an alias's. Codex's startup menu of a new version stands
/// before its box, where no one answers it: off; its animations too (a starfield over its box at start). Claude Code keeps only its last `--settings`: a command that
/// names one keeps it whole, and its settings choose the TUI.
pub(crate) fn inline_words(kind: &str, command: &str) -> &'static str {
    match kind {
        "codex" => " -c tui.alternate_screen=never -c check_for_update_on_startup=false -c tui.animations=false",
        _ if names_settings(command) => "",
        _ => r#" --settings '{"tui":"default","env":{"CLAUDE_CODE_NO_FLICKER":"0"}}'"#,
    }
}

/// Whether a Claude Code command line names a `--settings` of its own, which one more would replace.
pub(crate) fn names_settings(command: &str) -> bool {
    command.contains("--settings")
}

fn command_line(kind: &str, command: &str, effort: &str) -> String {
    // after a `;` the words would go to another program: the operator's line alone
    if command.contains(SEPARATORS) {
        return command.to_string();
    }
    let effort = match (kind, effort) {
        (_, "") => String::new(),
        ("codex", e) => format!(" -c {}={e}", effort_flag(kind)),
        (_, e) => format!(" {} {e}", effort_flag(kind)),
    };
    format!("{command}{}{effort}", inline_words(kind, command))
}

/// The other kind's program when `command` plainly starts it, by its file's name: `codex` under Claude Code. Its first
/// word after variables, `env` and `exec`; a shell function's or a script's own name, a command that begins with
/// another program, or one after a variable whose value is quoted, is not judged (AC-137).
pub fn other_program(kind: &str, command: &str) -> Option<&'static str> {
    let sets = |w: &str| w.split('/').next().is_some_and(|w| w.contains('='));
    let quoted = |w: &str| w.contains(['\'', '"', '\\']);
    let first = command.split_whitespace().find(|w| !matches!(*w, "env" | "exec" | "command") && (!sets(w) || quoted(w))).filter(|w| !sets(w))?;
    let program = crate::termtext::shell_name(first);
    AGENTS.into_iter().find(|a| *a == program && *a != kind)
}

/// Why an agent of `kind` does not run by `command`: its window says it, and keeps no such pair.
fn wrong_kind(kind: &str, command: &str) -> Option<String> {
    other_program(kind, command).map(|other| format!("This command starts {}, and Kind is {}: change one of them.", label(other), label(kind)))
}

/// What a page keeps, trimmed.
pub(crate) struct Given {
    /// a new one's project; a change never moves one
    project: String,
    name: String,
    kind: String,
    command: String,
    effort: String,
    at_once: i64,
    week_limit: Option<f64>,
    month_limit: Option<f64>,
    /// the host it starts on (AC-291); none: its project's place
    host: Option<String>,
}

/// A limit as a page sends it: none, or a number; anything else is -1, refused by `check`.
fn limit_of(v: &Value) -> Option<f64> {
    if v.is_null() { None } else { Some(v.as_f64().unwrap_or(-1.0)) }
}

impl Given {
    fn of(body: &Value) -> Given {
        let text = |k: &str| body[k].as_str().unwrap_or_default().trim().to_string();
        Given { project: text("project"), name: text("name"), kind: text("kind"), command: text("command"), effort: text("effort"), at_once: if body["at_once"].is_null() { 1 } else { body["at_once"].as_i64().unwrap_or(-1) },
                week_limit: limit_of(&body["week_limit"]), month_limit: limit_of(&body["month_limit"]), host: Some(text("host")).filter(|h| !h.is_empty()) }
    }

    /// What needs no store: refused with the words the window shows.
    fn check(&self) -> Result<(), String> {
        if self.name.is_empty() {
            return Err("An agent needs a name.".into());
        }
        if !(1..=MOST_AT_ONCE).contains(&self.at_once) {
            return Err("At once is 1 to 100.".into());
        }
        if [self.week_limit, self.month_limit].iter().flatten().any(|l| !(l.is_finite() && *l > 0.0)) {
            return Err("A limit is a positive number of million tokens, or empty.".into());
        }
        if self.name.chars().count() > MOST_NAME {
            return Err(format!("An agent's name is {MOST_NAME} characters at most."));
        }
        if self.name.chars().any(stray) {
            return Err("An agent's name is one line, with no control or invisible characters.".into());
        }
        if !AGENTS.contains(&self.kind.as_str()) {
            return Err("An agent is Claude Code or Codex.".into());
        }
        if self.command.is_empty() {
            return Err("An agent needs a command.".into());
        }
        if self.command.chars().count() > MOST_LINE {
            return Err(format!("An agent's command is {MOST_LINE} characters at most."));
        }
        if has_control(&self.command) {
            return Err("An agent's command is one line, with no control or invisible characters.".into());
        }
        if let Some(words) = wrong_kind(&self.kind, &self.command) {
            return Err(words);
        }
        if !self.effort.is_empty() {
            if !EFFORTS.iter().any(|(kind, levels)| *kind == self.kind && levels.contains(&self.effort.as_str())) {
                return Err(format!("{} has no effort {}.", self.kind, self.effort));
            }
            // the flag goes after the command: after a `;` it would go to another program
            if self.command.contains(SEPARATORS) {
                return Err("An effort goes on one program's command: this one has ; | & or #. Write it in the command.".into());
            }
            // twice on one line, which one the program takes is its own affair
            if self.command.contains(effort_flag(&self.kind)) {
                return Err("The command names an effort already: choose Its own setting, or take it out of the command.".into());
            }
        }
        Ok(())
    }

    /// Its host is one mapped to `project` (`mapped`: each host's project, as their records say), or none (AC-291).
    pub(crate) fn host_fits(&self, project: &str, mapped: &std::collections::HashMap<String, String>) -> Result<(), String> {
        match self.host.as_deref() {
            Some(h) if mapped.get(h).map(String::as_str) != Some(project) => Err(format!("{h} is not this project's host: set its project in the host's menu first.")),
            _ => Ok(()),
        }
    }

    /// A name stands once in `project`'s pool.
    fn fits(&self, tx: &Transaction, project: &str, but: &str) -> Result<(), String> {
        if name_taken(tx, project, &self.name, but)? {
            return Err(format!("The pool already has an agent named {}.", self.name));
        }
        Ok(())
    }
}

/// Whether `project`'s pool has an agent named `name`, `but` one not counted.
fn name_taken(tx: &Transaction, project: &str, name: &str, but: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM agents WHERE project = ?1 AND name = ?2 AND id != ?3)", (project, name, but), |r| r.get(0)).map_err(sql)
}

/// What an agent wrote stays under its name, the new one (AC-137).
fn rename_user(tx: &Transaction, id: &str, name: &str) -> Result<(), String> {
    tx.execute("UPDATE users SET name = ?2 WHERE id = ?1", (super::ops::pool_user_id(id), name)).map(drop).map_err(sql)
}

/// Every project's pool, as they were added.
const SELECT: &str = "SELECT id, name, kind, command, effort, color, at_once, week_limit, month_limit, project, host FROM agents";

fn of_row(r: &rusqlite::Row) -> rusqlite::Result<Agent> {
    let (kind, command, effort): (String, String, String) = (r.get(2)?, r.get(3)?, r.get(4)?);
    Ok(Agent { id: r.get(0)?, project: r.get(9)?, name: r.get(1)?, line: command_line(&kind, &command, &effort), kind, command, effort, color: r.get(5)?, at_once: r.get(6)?, week_limit: r.get(7)?, month_limit: r.get(8)?, host: r.get(10)? })
}

pub fn list(tx: &Transaction) -> Result<Vec<Agent>, String> {
    rows(tx, &format!("{SELECT} ORDER BY rowid"), [], of_row)
}

/// `project`'s pool, as they were added.
pub fn of_project(tx: &Transaction, project: &str) -> Result<Vec<Agent>, String> {
    rows(tx, &format!("{SELECT} WHERE project = ?1 ORDER BY rowid"), [project], of_row)
}

/// Their names, for the words that tell a caller which there are.
pub fn names(tx: &Transaction, project: &str) -> Result<String, String> {
    let all = of_project(tx, project)?;
    Ok(if all.is_empty() { "it is empty".into() } else { all.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ") })
}

/// One of `project`'s pool. Another project's is none here, as one deleted is: nothing of a project starts,
/// queues, schedules or names it (AC-137).
pub fn in_project(tx: &Transaction, id: &str, project: &str) -> Result<Option<Agent>, String> {
    Ok(by_id(tx, id)?.filter(|a| a.project == project))
}

/// `id` for a human's or a manager's choice in `project`: one of its pool, or why not, another project's said so.
pub fn chosen(tx: &Transaction, id: &str, project: &str) -> Result<Agent, String> {
    let a = by_id(tx, id)?.ok_or("That agent is gone.")?;
    if a.project == project {
        return Ok(a);
    }
    let name = |p: &str| super::ops::project_place(tx, p).map(|(name, _, _)| name);
    Err(format!("{} is {}'s agent, not {}'s: choose one of its own.", a.name, name(&a.project)?, name(project)?))
}

/// A deleted project's agents stand in Default with its tasks and runs; a name Default has takes a number.
pub fn move_to_default(tx: &Transaction, project: &str) -> Result<(), String> {
    for a in of_project(tx, project)? {
        let (mut name, mut n) = (a.name.clone(), 1);
        while name_taken(tx, DEFAULT_PROJECT, &name, "")? {
            n += 1;
            let tail = format!(" ({n})");
            name = format!("{}{tail}", a.name.chars().take(MOST_NAME - tail.chars().count()).collect::<String>());
        }
        rename_user(tx, &a.id, &name)?;
        tx.execute("UPDATE agents SET project = ?2, name = ?3 WHERE id = ?1", (&a.id, DEFAULT_PROJECT, &name)).map_err(sql)?;
    }
    Ok(())
}

/// `project`'s pool, or every pool, as they were added.
pub fn of(tx: &Transaction, project: Option<&str>) -> Result<Vec<Agent>, String> {
    project.map_or_else(|| list(tx), |p| of_project(tx, p))
}

/// `last` ended with no conversation, and its agent is of another kind now: nothing of it goes on, a new session starts
/// with that kind's checks (terminum-dispatcher.md AC-156).
pub fn another_kind(tx: &Transaction, last: Option<&crate::dispatcher::runs::Run>) -> Result<bool, String> {
    let Some(r) = last.filter(|r| !r.holds_slot() && r.agent_session.is_none()) else { return Ok(false) };
    Ok(in_project(tx, &r.agent_id, &r.project)?.is_some_and(|a| a.kind != r.kind))
}

/// The agent a Run of `t` starts on at once (terminum-dispatcher.md AC-122): the one chosen for it, the last its project
/// used, or the pool's only one. None: RUN's window asks for one, Run goes on where the task's last run is, or a
/// session a human linked stands in its way.
pub fn starts_on(tx: &Transaction, t: &super::ops::Task) -> Result<Option<Agent>, String> {
    use crate::dispatcher::runs;
    let last = runs::last_of(tx, &t.key)?;
    let goes_on = last.as_ref().is_some_and(|r| r.agent_session.is_some() || r.holds_slot());
    if goes_on || (t.session.is_some() && last.is_none_or(|r| r.pane_key != t.session)) {
        return Ok(None);
    }
    let mut pool = of_project(tx, &t.project)?;
    for id in [super::auto::agent_of(tx, &t.key)?, runs::last_agent(tx, &t.project)?].into_iter().flatten() {
        if let Some(i) = pool.iter().position(|a| a.id == id) {
            return Ok(Some(pool.swap_remove(i)));
        }
    }
    Ok(if pool.len() == 1 { pool.pop() } else { None })
}

/// `project`'s pool, or every pool, as a page shows it: each with what it spent in the last 7 and 30 days (AC-143), and
/// what is wrong with one kept before its command was judged (AC-137).
pub fn listed(tx: &Transaction, now: i64, project: Option<&str>) -> Result<Vec<Value>, String> {
    let spent = crate::dispatcher::usage::of_agents(tx, now)?;
    Ok(of(tx, project)?.iter().map(|a| {
        let (week, month) = spent.get(&a.id).copied().unwrap_or((0, 0));
        let mut v = json!(a);
        v["spent"] = json!({"week": week, "month": month});
        v["wrong"] = json!(wrong_kind(&a.kind, &a.command));
        v
    }).collect())
}

/// An agent's name for a line that only says it, whichever project's; its id when it is gone.
pub fn name_of(tx: &Transaction, id: &str) -> Result<String, String> {
    Ok(by_id(tx, id)?.map_or_else(|| id.to_string(), |a| a.name))
}

/// An agent, whichever project's, if it is still there: what decides for a project asks `in_project` or `chosen`.
fn by_id(tx: &Transaction, id: &str) -> Result<Option<Agent>, String> {
    Ok(rows(tx, &format!("{SELECT} WHERE id = ?1"), [id], of_row)?.pop())
}

/// Keeps a new one. Its id.
pub(crate) fn add(tx: &Transaction, given: &Given) -> Result<String, String> {
    if given.project.is_empty() {
        return Err("An agent needs a project.".into());
    }
    super::ops::check_project(tx, &given.project)?;
    given.fits(tx, &given.project, "")?;
    let id = crate::auth::crypto::random_hex::<8>();
    // the next color after its project's last: agents far apart, and no two alike for a palette's length
    let color: i64 = tx.query_row("SELECT COALESCE(MAX(color) + 1, 0) FROM agents WHERE project = ?1", [&given.project], |r| r.get(0)).map_err(sql)?;
    tx.execute("INSERT INTO agents (id, project, name, kind, command, effort, color, at_once, week_limit, month_limit, host) VALUES (?1, ?10, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?11)",
               rusqlite::params![id, given.name, given.kind, given.command, given.effort, color, given.at_once, given.week_limit, given.month_limit, given.project, given.host]).map_err(sql)?;
    Ok(id)
}

pub(crate) fn change(tx: &Transaction, id: &str, given: &Given) -> Result<(), String> {
    let Some(was) = by_id(tx, id)? else { return Err("That agent is gone.".into()) };
    given.fits(tx, &was.project, id)?;
    // its schedules and integration keep their slots (terminum-schedules.md AC-161)
    let kept = super::schedules::kept_on(tx, id, None)?;
    let (words, total) = super::schedules::kept_words(&given.name, &kept, super::schedules::integrates(tx, id)?, super::schedules::supervises(tx, id)?);
    if total > given.at_once {
        return Err(format!("{words}: at once is at least {total}."));
    }
    rename_user(tx, id, &given.name)?;
    tx.execute("UPDATE agents SET name = ?2, kind = ?3, command = ?4, effort = ?5, at_once = ?6, week_limit = ?7, month_limit = ?8, host = ?9 WHERE id = ?1",
               rusqlite::params![id, given.name, given.kind, given.command, given.effort, given.at_once, given.week_limit, given.month_limit, given.host]).map(drop).map_err(sql)
}

pub(crate) fn remove(tx: &Transaction, id: &str) -> Result<(), String> {
    let runs_them: Vec<String> = rows(tx, "SELECT 'SCH-' || number FROM schedules WHERE agent_id = ?1 AND deleted_at IS NULL ORDER BY number", [id], |r| r.get(0))?;
    if !runs_them.is_empty() {
        let name = name_of(tx, id)?;
        return Err(format!("{name} runs schedules {}: give them another agent first.", runs_them.join(", ")));
    }
    if let Some(run) = crate::dispatcher::runs::holding_agent(tx, id)? {
        return Err(format!("{} has a session open: {}. Close it, or Give up, first.", run.agent_name, run.names()));
    }
    match tx.execute("DELETE FROM agents WHERE id = ?1", [id]).map_err(sql)? {
        0 => Err("That agent is gone.".into()),
        _ => Ok(()),
    }
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/task-agents", post(new_agent))
        .route("/api/task-agents/{id}", patch(change_agent).delete(drop_agent))
}

/// The body as kept, or what is wrong with it.
pub(crate) fn checked(body: &Value) -> Result<Given, String> {
    let given = Given::of(body);
    given.check()?;
    Ok(given)
}

async fn new_agent(State(app): State<Shared>, Json(body): Json<Value>) -> Response {
    let given = match checked(&body) {
        Ok(g) => g,
        Err(e) => return answer::<()>(Err(e)),
    };
    let mapped = if given.host.is_some() { crate::hosts::place::mapped(&app) } else { Default::default() };
    if let Err(e) = given.host_fits(&given.project, &mapped) {
        return answer::<()>(Err(e));
    }
    let done = store(&app, move |tx| add(tx, &given).map(|id| json!({"id": id}))).await;
    told_projects(&app, done)
}

async fn change_agent(State(app): State<Shared>, Path(id): Path<String>, Json(body): Json<Value>) -> Response {
    let given = match checked(&body) {
        Ok(g) => g,
        Err(e) => return answer::<()>(Err(e)),
    };
    let mapped = if given.host.is_some() { crate::hosts::place::mapped(&app) } else { Default::default() };
    let done = store(&app, move |tx| {
        // a host is judged as it is chosen; one kept as it was is judged at a start (AC-291)
        if let Some(was) = by_id(tx, &id)?.filter(|was| was.host != given.host) {
            given.host_fits(&was.project, &mapped)?;
        }
        change(tx, &id, &given).map(|()| json!({"ok": true}))
    }).await;
    told_projects(&app, done)
}

async fn drop_agent(State(app): State<Shared>, Path(id): Path<String>) -> Response {
    let done = store(&app, move |tx| remove(tx, &id).map(|()| json!({"ok": true}))).await;
    told_projects(&app, done)
}

#[cfg(test)]
#[path = "agents_tests.rs"]
mod tests;
