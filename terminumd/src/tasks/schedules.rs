// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Schedules (`terminum-schedules.md`): a human's task run on a cadence on one agent of the pool, each firing a
//! new task. Only a signed-in page writes one (schedulesapi.rs); `terminum mcp` has no tool for them. A schedule
//! agent keeps one slot for every two of its schedules not paused (AC-161); its firings are Dispatcher's
//! (`dispatcher/fire.rs`).

use rusqlite::{OptionalExtension, Row, Transaction};
use serde::Serialize;
use serde_json::{json, Value};

use super::agents;
use super::cron::{self, Cron};
use super::ops::{self, rows, sql};

/// The most schedules a store keeps (§9 Limits).
const MOST: i64 = 200;
/// A schedule's window with no project chosen (AC-160).
pub const SCHEDULE_NEEDS_PROJECT: &str = "Choose the project it runs in.";
/// The most minutes of a scheduled run's budget.
const BUDGET_MOST: i64 = 24 * 60;

/// A schedule as the board and Dispatcher see it.
#[derive(Clone, Debug, Serialize)]
pub struct Schedule {
    pub id: String,
    /// "SCH-3"
    pub key: String,
    pub project: String,
    pub title: String,
    pub body: String,
    pub severity: String,
    pub agent: String,
    pub cron: Option<String>,
    pub once_at: Option<i64>,
    pub budget_seconds: i64,
    pub paused: bool,
    pub paused_why: Option<String>,
    /// the due time of its last firing, or its last save (§9)
    pub last_due: i64,
    pub author_name: String,
    /// its author is an agent: the project's manager, by its tools (terminum-agents.md AC-180); a worker has none.
    /// Its prompt's own fact, the card says the author by name
    #[serde(skip)]
    pub by_manager: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub deleted_at: Option<i64>,
}

const SELECT: &str = "SELECT s.id, s.number, s.project, s.title, s.body, s.severity, s.agent_id, s.cron, s.once_at, s.budget_seconds, s.paused, s.paused_why,
    s.last_due, u.name, s.created_at, s.updated_at, s.deleted_at, u.kind = 'agent'
    FROM schedules s JOIN users u ON u.id = s.author";

fn of_row(r: &Row) -> rusqlite::Result<Schedule> {
    Ok(Schedule {
        id: r.get(0)?, key: format!("SCH-{}", r.get::<_, i64>(1)?), project: r.get(2)?, title: r.get(3)?, body: r.get(4)?, severity: r.get(5)?,
        agent: r.get(6)?, cron: r.get(7)?, once_at: r.get(8)?, budget_seconds: r.get(9)?, paused: r.get::<_, i64>(10)? != 0, paused_why: r.get(11)?,
        last_due: r.get(12)?, author_name: r.get(13)?, created_at: r.get(14)?, updated_at: r.get(15)?, deleted_at: r.get(16)?, by_manager: r.get(17)?,
    })
}

/// Its cadence: five cron fields, or one moment.
pub enum When {
    Cron(Cron),
    Once(i64),
}

impl When {
    fn of(cron: Option<&str>, once_at: Option<i64>) -> Result<When, String> {
        match (cron, once_at) {
            (Some(c), None) => Cron::parse(c).map(When::Cron),
            (None, Some(at)) => Ok(When::Once(at)),
            _ => Err("When: choose how often it runs.".into()),
        }
    }

    /// The first run after `after`.
    pub fn next_after(&self, after: i64) -> Option<i64> {
        match self {
            When::Cron(c) => c.next_after(after),
            When::Once(at) => (*at > after).then_some(*at),
        }
    }

    /// Its next `n` runs after `from`, as its window and card show them.
    pub fn upcoming(&self, from: i64, n: usize) -> Vec<i64> {
        std::iter::successors(self.next_after(from), |at| self.next_after(*at)).take(n).collect()
    }
}

impl Schedule {
    pub fn when(&self) -> Result<When, String> {
        When::of(self.cron.as_deref(), self.once_at)
    }

    /// Its cadence in words.
    pub fn words(&self) -> String {
        match (&self.cron, self.once_at) {
            (Some(c), _) => cron::words(c),
            (None, Some(at)) => format!("Once at {}", cron::when_words(at)),
            _ => String::new(),
        }
    }

    /// Whether it may fire, and counts among its agent's schedules that keep slots (AC-161).
    pub fn active(&self) -> bool {
        !self.paused && self.deleted_at.is_none()
    }

    /// What is due by `now`: the last due time not after it, and how many due times before it passed unseen (AC-162).
    pub fn due(&self, now: i64) -> Option<(i64, i64)> {
        if !self.active() {
            return None;
        }
        let when = self.when().ok()?;
        let mut due = when.next_after(self.last_due).filter(|d| *d <= now)?;
        let mut missed = 0;
        while let Some(next) = when.next_after(due).filter(|d| *d <= now) {
            (due, missed) = (next, missed + 1);
        }
        Some((due, missed))
    }
}

/// What a page sends for a schedule, trimmed and checked.
pub struct Given {
    title: String,
    body: String,
    project: String,
    severity: String,
    agent: String,
    cron: Option<String>,
    once_at: Option<i64>,
    budget_seconds: i64,
    paused: bool,
}

impl Given {
    /// The body's fields, each refused in the words of AC-160.
    pub fn of(tx: &Transaction, body: &Value, now: i64) -> Result<Given, String> {
        let text = |k: &str| body[k].as_str().unwrap_or("").to_string();
        let title = ops::check_title(&text("title"))?;
        let words = text("body");
        ops::check_text(&words)?;
        let or = |k: &str, default: &str| Some(text(k)).filter(|v| !v.is_empty()).unwrap_or_else(|| default.into());
        let severity = or("severity", "P2");
        ops::check_severity(&severity)?;
        let project = ops::chosen_project(body["project"].as_str(), SCHEDULE_NEEDS_PROJECT)?;
        ops::check_project(tx, &project)?;
        let agent = text("agent");
        if agent.is_empty() {
            return Err("Choose the agent that runs it.".into());
        }
        let minutes = body["budget_minutes"].as_i64().ok_or("A scheduled run needs a time budget: no human watches it.")?;
        if !(1..=BUDGET_MOST).contains(&minutes) {
            return Err(format!("Time budget: 1 to {BUDGET_MOST} minutes."));
        }
        let cron = body["cron"].as_str().map(|c| c.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|c| !c.is_empty());
        let once_at = if cron.is_some() { None } else { body["once_at"].as_i64() };
        let when = When::of(cron.as_deref(), once_at)?;
        check_when(&when, now)?;
        Ok(Given { title, body: words, project, severity, agent, cron, once_at, budget_seconds: minutes * 60, paused: body["paused"].as_bool().unwrap_or(false) })
    }

    /// The schedule it would be, before it is kept: what its window shows (AC-160).
    pub fn as_schedule(&self) -> Schedule {
        Schedule {
            id: String::new(), key: "SCH-?".into(), project: self.project.clone(), title: self.title.clone(), body: self.body.clone(), severity: self.severity.clone(),
            agent: self.agent.clone(), cron: self.cron.clone(), once_at: self.once_at, budget_seconds: self.budget_seconds, paused: self.paused, paused_why: None,
            last_due: 0, author_name: String::new(), by_manager: false, created_at: 0, updated_at: 0, deleted_at: None,
        }
    }
}

/// A cadence that comes (AC-160): its runs are a minute apart at the least, as cron's fields are.
fn check_when(when: &When, now: i64) -> Result<(), String> {
    match (when.next_after(now), when) {
        (Some(_), _) => Ok(()),
        (None, When::Once(_)) => Err("Once: a time still to come.".into()),
        (None, When::Cron(_)) => Err("This cadence never comes.".into()),
    }
}

/// The keys of the schedules keeping a slot of `agent`, `but` one not counted.
pub fn kept_on(tx: &Transaction, agent: &str, but: Option<&str>) -> Result<Vec<String>, String> {
    rows(tx, "SELECT 'SCH-' || number FROM schedules WHERE agent_id = ?1 AND paused = 0 AND deleted_at IS NULL AND id IS NOT ?2
        ORDER BY number",
         (agent, but), |r| r.get(0))
}

/// The slots an agent keeps (AC-161): `slots` shared by its `schedules` not paused, and one for integration when a
/// project names it its integration agent (terminum-integration.md AC-194).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Kept {
    pub slots: i64,
    pub schedules: usize,
    pub integration: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub supervisor: bool,
}

impl Kept {
    fn of(schedules: usize, integration: bool) -> Kept {
        Kept { slots: slots_for(schedules), schedules, integration, supervisor: false }
    }

    /// Every slot it keeps.
    pub fn total(&self) -> i64 {
        self.slots + i64::from(self.integration) + i64::from(self.supervisor)
    }

    /// How they stand among the holders of a full agent: "2 kept for 3 schedules; 1 kept for integration".
    pub fn held(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.slots > 0 {
            out.push(format!("{} kept for {} schedule{}", self.slots, self.schedules, plural(self.schedules as i64)));
        }
        if self.integration {
            out.push("1 kept for integration".to_string());
        }
        if self.supervisor { out.push("1 kept for Supervisor work".into()); }
        out
    }
}

/// The slots `n` schedules not paused keep: one for every two (AC-161).
pub fn slots_for(n: usize) -> i64 {
    (n as i64 + 1) / 2
}

fn plural(n: impl Into<i64>) -> &'static str {
    if n.into() == 1 { "" } else { "s" }
}

/// The slots each agent keeps, by agent.
pub fn kept_by_agent(tx: &Transaction) -> Result<std::collections::BTreeMap<String, Kept>, String> {
    let mut by = std::collections::BTreeMap::<String, Kept>::new();
    for (agent, n) in rows(tx, "SELECT agent_id, count(*) FROM schedules WHERE paused = 0 AND deleted_at IS NULL
        GROUP BY agent_id", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        by.insert(agent, Kept::of(n as usize, false));
    }
    // a project's integration agent keeps one slot for a red batch, however many projects name it (terminum-integration.md AC-194)
    for agent in rows(tx, "SELECT DISTINCT agent FROM project_integration WHERE is_on = 1 AND agent IS NOT NULL", [], |r| r.get::<_, String>(0))? {
        by.entry(agent).or_default().integration = true;
    }
    for (agent, at_once) in rows(tx, "SELECT DISTINCT a.id, a.at_once FROM project_supervisor p
        JOIN projects j ON j.id = p.project AND j.host IS NULL
        JOIN supervisor_settings s USING (project) JOIN agents a ON a.project = p.project
        WHERE p.enabled = 1 AND a.id IN (json_extract(s.pack, '$.tiers.small'),
            json_extract(s.pack, '$.tiers.medium'), json_extract(s.pack, '$.tiers.strong'))
        UNION SELECT r.agent_id, NULL FROM supervisor_rounds q JOIN runs r ON r.id = q.run WHERE q.ended_at IS NULL",
        [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)))? {
        let kept = by.entry(agent).or_default();
        kept.supervisor |= at_once.is_none_or(|at_once| kept.total() < at_once);
    }
    by.retain(|_, kept| kept.total() > 0);
    Ok(by)
}

/// Whether a project names `agent` its integration agent: it keeps a slot for integration (AC-194).
pub(super) fn integrates(tx: &Transaction, agent: &str) -> Result<bool, String> {
    Ok(tx.query_row("SELECT 1 FROM project_integration WHERE is_on = 1 AND agent = ?1", [agent], |_| Ok(())).optional().map_err(sql)?.is_some())
}

/// Whether this agent has a slot kept for Supervisor investigations.
pub(super) fn supervises(tx: &Transaction, agent: &str) -> Result<bool, String> {
    Ok(kept_by_agent(tx)?.get(agent).is_some_and(|kept| kept.supervisor))
}

/// Where the agent keeps its slots, and their total.
pub(super) fn kept_words(name: &str, keys: &[String], integration: bool, supervisor: bool) -> (String, i64) {
    let k = Kept { supervisor, ..Kept::of(keys.len(), integration) };
    let mut parts = Vec::new();
    if k.slots > 0 {
        parts.push(format!("{} slot{} for {} schedule{}: {}", k.slots, plural(k.slots), keys.len(), plural(keys.len() as i64), keys.join(", ")));
    }
    if k.integration {
        parts.push(if parts.is_empty() { "1 slot for integration" } else { "1 for integration" }.to_string());
    }
    if k.supervisor {
        parts.push(if parts.is_empty() { "1 slot for Supervisor work" } else { "1 for Supervisor work" }.into());
    }
    (format!("{name} keeps {}", parts.join(", and ")), k.total())
}

/// The slots it would keep fit its agent's at once, unless it is paused (AC-161): ceil(N / 2) with it among N, and
/// integration's.
fn check_slot(tx: &Transaction, given: &Given, id: Option<&str>) -> Result<(), String> {
    let a = agents::chosen(tx, &given.agent, &given.project)?;
    let kept = kept_on(tx, &a.id, id)?;
    let integration = integrates(tx, &a.id)?;
    let supervisor = supervises(tx, &a.id)?;
    let with = Kept { supervisor, ..Kept::of(kept.len() + 1, integration) }.total();
    if !given.paused && with > a.at_once {
        let (words, _) = kept_words(&a.name, &kept, integration, supervisor);
        let this = match id {
            Some(id) => by_id(tx, id)?.key,
            None => "this one".to_string(),
        };
        return Err(format!("{words}; with {this} it would keep {with} of its {} at once: raise its at once, or choose another agent.", a.at_once));
    }
    Ok(())
}

/// Where a schedule of `project` runs and what its agent reaches there, for its window (AC-160): `place` makes the
/// project's (host, folder) its agent's own, or says why it cannot start (terminum-dispatcher.md AC-291).
pub fn place_words(tx: &Transaction, project: &str, place: impl FnOnce((Option<String>, String)) -> Result<(Option<String>, String), String>) -> Result<String, String> {
    let (name, host, dir) = ops::project_place(tx, project)?;
    // what its firing would be refused with (terminum-dispatcher.md AC-140)
    let (host, dir) = match ops::no_folder(&name, &dir).and_then(|()| place((host, dir))) {
        Ok(p) => p,
        Err(none) => return Ok(none),
    };
    let at = match host {
        Some(h) => format!("{h}: {dir}"),
        None => dir,
    };
    Ok(if project == super::store::DEFAULT_PROJECT {
        format!("{at}, in no project: the agent reaches only this run's own task, no board. Choose a project for work on its board or folder.")
    } else {
        format!("{at}, with the board of {name}")
    })
}

pub fn by_id(tx: &Transaction, id: &str) -> Result<Schedule, String> {
    tx.query_row(&format!("{SELECT} WHERE s.id = ?1 AND s.deleted_at IS NULL"), [id], of_row).optional().map_err(sql)?.ok_or_else(|| "That schedule is gone.".into())
}

/// Every schedule not deleted, oldest first.
pub fn all(tx: &Transaction) -> Result<Vec<Schedule>, String> {
    rows(tx, &format!("{SELECT} WHERE s.deleted_at IS NULL ORDER BY s.number"), [], of_row)
}

/// Every schedule that may fire: not paused, not deleted.
pub fn active(tx: &Transaction) -> Result<Vec<Schedule>, String> {
    rows(tx, &format!("{SELECT} WHERE s.paused = 0 AND s.deleted_at IS NULL ORDER BY s.number"), [], of_row)
}

/// The schedule a task was made by, if one was (AC-163).
pub fn of_task(tx: &Transaction, task_key: &str) -> Result<Option<Schedule>, String> {
    tx.query_row(&format!("{SELECT} JOIN schedule_fires f ON f.schedule = s.id WHERE f.task = ?1"), [task_key], of_row).optional().map_err(sql)
}

/// The schedule each of `keys` (tasks' keys) was made by, "SCH-1", for its card (AC-163).
pub fn on_cards(tx: &Transaction, keys: &[&str]) -> Result<std::collections::HashMap<String, String>, String> {
    Ok(rows(tx, "SELECT f.task, 'SCH-' || s.number FROM schedule_fires f JOIN schedules s ON s.id = f.schedule WHERE f.task IN (SELECT value FROM json_each(?1))",
            [crate::dispatcher::runs::listed_keys(keys)], |r| Ok((r.get(0)?, r.get(1)?)))?.into_iter().collect())
}

/// Keeps a new one by `author`. Its id and key.
pub fn add(tx: &Transaction, author: &str, given: &Given, now: i64) -> Result<(String, String), String> {
    let count: i64 = tx.query_row("SELECT count(*) FROM schedules WHERE deleted_at IS NULL", [], |r| r.get(0)).map_err(sql)?;
    if count >= MOST {
        return Err(format!("A store keeps {MOST} schedules: delete one first."));
    }
    check_slot(tx, given, None)?;
    let id = crate::auth::crypto::random_hex::<8>();
    let number: i64 = tx.query_row("SELECT coalesce(max(number), 0) + 1 FROM schedules", [], |r| r.get(0)).map_err(sql)?;
    tx.execute("INSERT INTO schedules (id, number, project, title, body, severity, agent_id, cron, once_at, budget_seconds, paused, last_due, author, created_at, updated_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?12, ?12)",
               rusqlite::params![id, number, given.project, given.title, given.body, given.severity, given.agent, given.cron, given.once_at, given.budget_seconds, given.paused as i64, now, author]).map_err(sql)?;
    Ok((id, format!("SCH-{number}")))
}

/// Changes one: the next firing takes it as it is then (AC-160); a save fires nothing it passed. Whether it was
/// paused by this save, so a task of it waiting for room is called off.
pub fn change(tx: &Transaction, author: &str, id: &str, given: &Given, now: i64) -> Result<bool, String> {
    let was = by_id(tx, id)?;
    check_slot(tx, given, Some(id))?;
    tx.execute("UPDATE schedules SET project = ?2, title = ?3, body = ?4, severity = ?5, agent_id = ?6, cron = ?7, once_at = ?8, budget_seconds = ?9, paused = ?10,
                paused_why = CASE WHEN ?10 = 0 THEN NULL ELSE paused_why END, last_due = ?11, author = ?12, updated_at = ?11 WHERE id = ?1",
               rusqlite::params![id, given.project, given.title, given.body, given.severity, given.agent, given.cron, given.once_at, given.budget_seconds, given.paused as i64, now, author]).map_err(sql)?;
    Ok(given.paused && !was.paused)
}

/// Deletes one: its tasks and firings stay under its name (AC-160).
pub fn remove(tx: &Transaction, id: &str, now: i64) -> Result<(), String> {
    by_id(tx, id)?;
    tx.execute("UPDATE schedules SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1", (id, now)).map(drop).map_err(sql)
}

/// Pauses one, saying why on its card: a Once that fired or missed its time (AC-162).
pub fn pause(tx: &Transaction, id: &str, why: &str, now: i64) -> Result<(), String> {
    tx.execute("UPDATE schedules SET paused = 1, paused_why = ?2, updated_at = ?3 WHERE id = ?1", (id, why, now)).map(drop).map_err(sql)
}

/// What the board shows of each schedule (AC-163): its next runs, its cadence in words, its last task, why that
/// one did not start, and the firings skipped since it.
pub fn listed(tx: &Transaction, now: i64) -> Result<Vec<Value>, String> {
    let (mut out, reports) = (Vec::new(), crate::reports::inbox::by_schedule(tx)?);
    for s in all(tx)? {
        let next = match (s.when(), s.paused) {
            (Ok(when), false) => when.upcoming(now, 3),
            _ => Vec::new(),
        };
        let last = last_task(tx, &s)?;
        let skipped: i64 = tx.query_row("SELECT coalesce(sum(missed + 1), 0) FROM schedule_fires WHERE schedule = ?1 AND state = 'skipped'
                                         AND id > coalesce((SELECT max(id) FROM schedule_fires WHERE schedule = ?1 AND task IS NOT NULL), 0)", [&s.id], |r| r.get(0)).map_err(sql)?;
        let mut v = json!(s);
        v["words"] = json!(s.words());
        v["next_words"] = json!(next.iter().map(|at| cron::when_words(*at)).collect::<Vec<_>>());   // the Mac's clock, whatever the browser's
        v["next"] = json!(next);
        v["last"] = json!(last.map(|t| json!({"task": t.id, "status": t.status})));
        v["skipped"] = json!(skipped);
        // its last report and how many of its reports are unread, in place of a waiting report (terminum-reports.md AC-272)
        let report = reports.get(&s.id);
        v["report"] = json!(report.map(|(id, at, _)| json!({"id": id, "at": at})));
        v["unread"] = json!(report.map_or(0, |r| r.2));
        v["failed_why"] = json!(failed_why(tx, &s)?);
        out.push(v);
    }
    Ok(out)
}

/// A firing skipped, `why`; `missed`: the due times that passed before it. One after another for the same reason
/// are one row counting them all, so a long run under a short cadence writes one (AC-164).
pub fn skipped(tx: &Transaction, s: &Schedule, (due, missed): (i64, i64), why: &str, now: i64) -> Result<(), String> {
    let merged = tx.execute("UPDATE schedule_fires SET missed = missed + ?2 + 1, due_at = ?3, at = ?4
                             WHERE id = (SELECT max(id) FROM schedule_fires WHERE schedule = ?1) AND state = 'skipped' AND why = ?5", rusqlite::params![s.id, missed, due, now, why]).map_err(sql)?;
    if merged == 0 {
        fired(tx, s, (due, missed), None, "skipped", Some(why), now)?;
    }
    Ok(())
}

/// One firing written; its id.
pub fn fired(tx: &Transaction, s: &Schedule, (due, missed): (i64, i64), task: Option<&str>, state: &str, why: Option<&str>, now: i64) -> Result<i64, String> {
    tx.execute("INSERT INTO schedule_fires (schedule, due_at, at, task, state, missed, why) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
               rusqlite::params![s.id, due, now, task, state, missed, why]).map_err(sql)?;
    Ok(tx.last_insert_rowid())
}

/// A firing's task started, or waits for room, with what it was sent (none: not known), kept for the Scheduled page, as
/// a run's own prompt goes once it is taken (AC-164). One whose program ended before this was written stays failed.
pub fn fire_started(tx: &Transaction, fire: i64, prompt: Option<&str>) -> Result<(), String> {
    tx.execute("UPDATE schedule_fires SET state = CASE state WHEN 'made' THEN 'started' ELSE state END, prompt = coalesce(?2, prompt) WHERE id = ?1", (fire, prompt)).map(drop).map_err(sql)
}

/// Work on `task` (its key) began: its agent took it, or it went to IN PROGRESS again. It is a task that ran from then on (AC-162).
pub fn taken(tx: &Transaction, task: &str) -> Result<(), String> {
    tx.execute("UPDATE schedule_fires SET taken = 1 WHERE task = ?1", [task]).map(drop).map_err(sql)
}

/// A start of `task` (its key) failed after its press went through, or its press from its wait was refused: the firing that
/// made it did not start, by the first line of `words`, unless it ran before (AC-162). Whether one was written.
pub fn start_failed(tx: &Transaction, task: &str, words: &str) -> Result<bool, String> {
    tx.execute("UPDATE schedule_fires SET state = 'failed', why = ?2 WHERE task = ?1 AND NOT taken", (task, words.lines().next())).map(|n| n > 0).map_err(sql)
}

pub fn fire_is(tx: &Transaction, fire: i64, state: &str, why: Option<&str>) -> Result<(), String> {
    tx.execute("UPDATE schedule_fires SET state = ?2, why = coalesce(?3, why) WHERE id = ?1", rusqlite::params![fire, state, why]).map(drop).map_err(sql)
}

/// Firings whose task was made and whose run was never asked for: terminumd ended between the two (AC-162). Its
/// id, its task, when it was made.
pub fn unstarted(tx: &Transaction) -> Result<Vec<(i64, String, i64)>, String> {
    rows(tx, "SELECT f.id, t.slug, f.at FROM schedule_fires f JOIN tasks t ON t.id = f.task WHERE f.state = 'made' ORDER BY f.id", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
}

/// Over a firing `f` and its task `t`: it did not start, nor ran since, and it stands FAILED on the board.
const NEVER_RAN: &str = "f.state = 'failed' AND NOT f.taken AND t.status = 'FAILED' AND t.archived_at IS NULL";

/// The tasks of `s` that never ran, by their IDs: its next task takes their place on the board (AC-162).
pub fn never_ran(tx: &Transaction, s: &Schedule) -> Result<Vec<String>, String> {
    rows(tx, &format!("SELECT t.slug FROM schedule_fires f JOIN tasks t ON t.id = f.task WHERE f.schedule = ?1 AND {NEVER_RAN}"), [&s.id], |r| r.get(0))
}

/// Why the task of `s`'s last firing never ran, for its card (AC-163); none when it did.
fn failed_why(tx: &Transaction, s: &Schedule) -> Result<Option<String>, String> {
    let last: Option<(bool, Option<String>)> = tx.query_row(&format!("SELECT {NEVER_RAN}, f.why FROM schedule_fires f JOIN tasks t ON t.id = f.task WHERE f.schedule = ?1 ORDER BY f.id DESC LIMIT 1"),
        [&s.id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
    Ok(last.filter(|(never, _)| *never).and_then(|(_, why)| why))
}

/// A task of `s` that runs, the newest, by its ID (AC-162): one IN PROGRESS whose run is about to be asked for or not over,
/// or one a human runs again whose session starts. A wait for room is no run (`waits::of_schedule`); one left IN PROGRESS
/// with neither stops no firing.
pub fn running_task(tx: &Transaction, s: &Schedule) -> Result<Option<String>, String> {
    // a question before its box leaves a FAILED task there, where a firing's own moves to WAIT FOR HUMAN
    let starts = "SELECT t.slug FROM runs r JOIN run_tasks m ON m.run = r.id JOIN schedule_fires f ON f.task = m.task JOIN tasks t ON t.id = f.task
                  WHERE f.schedule = ?1 AND (r.state IN ('starting', 'typed') OR (r.state = 'asking' AND t.status = 'FAILED')) ORDER BY f.id DESC LIMIT 1";
    if let Some(id) = tx.query_row(starts, [&s.id], |r| r.get(0)).optional().map_err(sql)? {
        return Ok(Some(id));
    }
    // from the few tasks IN PROGRESS to their firings, never through a schedule's whole history
    tx.query_row(&format!("SELECT t.slug FROM tasks t CROSS JOIN schedule_fires f ON f.task = t.id WHERE f.schedule = ?1 AND t.status = 'IN PROGRESS' AND t.archived_at IS NULL
                  AND (f.state = 'made' OR EXISTS (SELECT 1 FROM run_tasks m JOIN runs r ON r.id = m.run WHERE m.task = t.id AND {}))
                  ORDER BY f.id DESC LIMIT 1", crate::dispatcher::runs::STILL), [&s.id], |r| r.get(0)).optional().map_err(sql)
}

/// The task of `s`'s last firing, if it made one, with its status.
pub fn last_task(tx: &Transaction, s: &Schedule) -> Result<Option<ops::Task>, String> {
    let key: Option<String> = tx.query_row("SELECT t.slug FROM schedule_fires f JOIN tasks t ON t.id = f.task WHERE f.schedule = ?1 ORDER BY f.id DESC LIMIT 1", [&s.id], |r| r.get(0))
        .optional().map_err(sql)?;
    key.map(|k| ops::get(tx, &k)).transpose()
}

#[cfg(test)]
#[path = "schedules_tests.rs"]
mod tests;
