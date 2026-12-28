// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A project's seat in the store (`terminum-boss.md` AC-318): what the owner's presses and the beat (mod.rs) write,
//! and whom a call from its pane finds there (roles/boss.rs).

use rusqlite::{OptionalExtension, Row, Transaction};
use serde_json::{json, Value};

use crate::tasks::agents::{self, Agent};
use crate::tasks::ops::{self, sql};
use crate::tasks::store::DEFAULT_PROJECT;
use crate::tasks::voice::BOSS;

/// Failed starts within `FAILS_WITHIN` seconds that stop the restarts.
const MOST_FAILS: usize = 3;
const FAILS_WITHIN: i64 = 600;
/// The chapters Past chapters lists.
const CHAPTERS: i64 = 50;

pub const NO_SEAT_HERE: &str = "A Boss runs for a project on this machine: this one is on another server.";
pub const NO_AGENT: &str = "The seat's agent: choose one that runs Claude Code. An agent of another program cannot be started with terminum's tools alone.";
const NOT_ON: &str = "The Boss is off: turn it on.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    On,
    /// turned off, its agent not ended yet
    Ending,
    Off,
}

impl State {
    fn word(self) -> &'static str {
        match self {
            State::On => "on",
            State::Ending => "ending",
            State::Off => "off",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Seat {
    pub project: String,
    pub state: State,
    /// whether a landing on the target reaches production; none: not answered, which counts as yes (AC-327)
    pub production: Option<bool>,
    /// the pool agent whose model it runs
    pub agent: Option<String>,
    pub pane: Option<String>,
    /// the mark that pane carries (start.rs `MARK`)
    pub mark: Option<String>,
    /// its last start's command line
    pub words: Vec<String>,
    pub started: i64,
    /// whether that start's agent reported its session
    pub heard: bool,
    /// why terminumd is to start it anew
    pub again: Option<String>,
    /// when its last starts failed
    fails: Vec<i64>,
    /// why the last start failed
    pub cause: Option<String>,
    /// terminumd stopped trying
    pub stopped: bool,
}

const COLUMNS: &str = "project, state, production, agent, pane_key, mark, words, started_at, heard_at, again, fails, cause, stopped";

fn of_row(r: &Row) -> rusqlite::Result<Seat> {
    let list = |i: usize| r.get::<_, String>(i);
    Ok(Seat {
        project: r.get(0)?,
        state: match r.get::<_, String>(1)?.as_str() { "on" => State::On, "ending" => State::Ending, _ => State::Off },
        production: r.get(2)?, agent: r.get(3)?, pane: r.get(4)?, mark: r.get(5)?,
        words: serde_json::from_str(&list(6)?).unwrap_or_default(),
        started: r.get::<_, Option<i64>>(7)?.unwrap_or(0), heard: r.get::<_, Option<i64>>(8)?.is_some(), again: r.get(9)?,
        fails: serde_json::from_str(&list(10)?).unwrap_or_default(), cause: r.get(11)?, stopped: r.get(12)?,
    })
}

pub fn all(tx: &Transaction) -> Result<Vec<Seat>, String> {
    ops::rows(tx, &format!("SELECT {COLUMNS} FROM boss_seats ORDER BY project"), [], of_row)
}

pub fn of(tx: &Transaction, project: &str) -> Result<Option<Seat>, String> {
    tx.query_row(&format!("SELECT {COLUMNS} FROM boss_seats WHERE project = ?1"), [project], of_row).optional().map_err(sql)
}

/// The seat whose pane `key` is, on or off.
pub fn in_pane(tx: &Transaction, key: &str) -> Result<Option<Seat>, String> {
    tx.query_row(&format!("SELECT {COLUMNS} FROM boss_seats WHERE pane_key = ?1"), [key], of_row).optional().map_err(sql)
}

/// The Boss as the store's user who writes, under its project's name.
pub fn user(tx: &Transaction, project: &str) -> Result<(String, String), String> {
    let name = named(&ops::project_place(tx, project)?.0);
    let id = ops::agent_named(tx, format!("{BOSS}{project}"), &name)?;
    tx.execute("UPDATE users SET name = ?2 WHERE id = ?1 AND name <> ?2", (&id, &name)).map_err(sql)?;
    Ok((id, name))
}

/// What the seat of project `name` is called.
pub fn named(name: &str) -> String {
    format!("{name} · Boss")
}

/// Whether `agent` can hold a seat (AS-321): Claude Code, on this machine.
pub fn fits(agent: &Agent) -> bool {
    agent.kind == "claude" && agent.host.is_none()
}

/// The project's agent for the seat: the one chosen, else the strong tier's (OQ-318); none where neither can hold it.
pub fn agent_of(tx: &Transaction, project: &str, chosen: Option<&str>) -> Result<Option<Agent>, String> {
    let id = match chosen {
        Some(id) => Some(id.to_string()),
        None => crate::supervisor::strong_agent(tx, project)?,
    };
    let Some(id) = id else { return Ok(None) };
    Ok(agents::in_project(tx, &id, project)?.filter(fits))
}

/// Why `project` can have no Boss, whatever the owner presses.
pub fn refused(tx: &Transaction, project: &str) -> Result<(), String> {
    ops::check_project(tx, project)?;
    if project == DEFAULT_PROJECT {
        return Err("Default is no project: it has no Boss.".into());
    }
    let (name, host, dir) = ops::project_place(tx, project)?;
    if host.is_some() {
        return Err(NO_SEAT_HERE.into());
    }
    ops::no_folder(&name, &dir)
}

/// What the Boss tab keeps; a field left out stays as it is.
#[derive(Default)]
pub struct Change {
    pub production: Option<Option<bool>>,
    pub agent: Option<String>,
    pub on: Option<bool>,
}

/// The owner's press in the Boss tab. Turn off takes the role away here, before the press is answered (AC-318).
pub fn change(tx: &Transaction, project: &str, to: &Change) -> Result<(), String> {
    ops::check_project(tx, project)?;
    tx.execute("INSERT OR IGNORE INTO boss_seats (project, state) VALUES (?1, 'off')", [project]).map_err(sql)?;
    if let Some(answer) = to.production {
        tx.execute("UPDATE boss_seats SET production = ?2 WHERE project = ?1", (project, answer)).map_err(sql)?;
    }
    if let Some(agent) = &to.agent {
        if agent_of(tx, project, Some(agent))?.is_none() {
            return Err(NO_AGENT.into());
        }
        tx.execute("UPDATE boss_seats SET agent = ?2 WHERE project = ?1", (project, agent)).map_err(sql)?;
    }
    let seat = of(tx, project)?.ok_or("That project is gone.")?;
    match (to.on, seat.state) {
        (None, _) | (Some(false), State::Ending | State::Off) => Ok(()),
        (Some(true), State::On) => Err(format!("{} has its Boss.", ops::project_place(tx, project)?.0)),
        (Some(true), was) => {
            refused(tx, project)?;
            if agent_of(tx, project, seat.agent.as_deref())?.is_none() {
                return Err(NO_AGENT.into());
            }
            // its agent still ending keeps the seat: nothing starts anew
            let again = (was == State::Off).then_some("turned on");
            begin(tx, project, again)
        }
        (Some(false), State::On) => {
            tx.execute("UPDATE boss_seats SET state = ?2, again = NULL, cause = NULL, stopped = 0, fails = '[]' WHERE project = ?1",
                (project, State::Ending.word())).map(drop).map_err(sql)
        }
    }
}

/// The owner's Restart: the seat's agent ends and starts again in its pane.
pub fn restart(tx: &Transaction, project: &str) -> Result<(), String> {
    if of(tx, project)?.is_none_or(|s| s.state != State::On) {
        return Err(NOT_ON.into());
    }
    begin(tx, project, Some("restarted by the owner"))
}

fn begin(tx: &Transaction, project: &str, again: Option<&str>) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET state = 'on', again = ?2, cause = NULL, stopped = 0, fails = '[]' WHERE project = ?1", (project, again))
        .map(drop).map_err(sql)
}

/// A start under way in pane `key`, which carries `mark`, on the command line `words`: whether it may go on, the seat
/// still on and its starts not stopped.
pub fn starting(tx: &Transaction, project: &str, key: &str, mark: &str, words: &[String], why: &str, at: i64) -> Result<bool, String> {
    let n = tx.execute("UPDATE boss_seats SET pane_key = ?2, mark = ?3, words = ?4, why = ?5, started_at = ?6, heard_at = NULL, again = NULL
        WHERE project = ?1 AND state = 'on' AND stopped = 0", (project, key, mark, json!(words).to_string(), why, at)).map_err(sql)?;
    if n > 0 {
        ended(tx, project, at)?;
    }
    Ok(n > 0)
}

/// The last start failed: the third within ten minutes stops the restarts. Whether this one did.
pub fn failed(tx: &Transaction, project: &str, cause: &str, at: i64) -> Result<bool, String> {
    let Some(mut seat) = of(tx, project)?.filter(|s| s.state == State::On && !s.stopped) else { return Ok(false) };
    seat.fails.retain(|t| *t > at - FAILS_WITHIN);
    seat.fails.push(at);
    let stops = seat.fails.len() >= MOST_FAILS;
    tx.execute("UPDATE boss_seats SET fails = ?2, cause = ?3, stopped = ?4 WHERE project = ?1", (project, json!(seat.fails).to_string(), cause, stops)).map_err(sql)?;
    Ok(stops)
}

/// The seat's agent reported conversation `session`: a chapter begins, unless it is the one going on (a compaction).
/// Whether anything changed.
pub fn heard(tx: &Transaction, key: &str, session: &str, at: i64) -> Result<bool, String> {
    let Some(seat) = in_pane(tx, key)?.filter(|s| s.state == State::On) else { return Ok(false) };
    let project = seat.project.as_str();
    tx.execute("UPDATE boss_seats SET heard_at = coalesce(heard_at, ?2), cause = NULL WHERE project = ?1", (project, at)).map_err(sql)?;
    let going: Option<String> = tx.query_row("SELECT session FROM boss_chapters WHERE project = ?1 AND ended_at IS NULL", [project], |r| r.get(0)).optional().map_err(sql)?;
    if session.is_empty() || going.as_deref() == Some(session) {
        return Ok(!seat.heard);
    }
    ended(tx, project, at)?;
    // the start's first conversation says why the start was made; a later one is the owner's /clear or resume
    tx.execute("INSERT INTO boss_chapters (project, session, cause, began_at)
        SELECT project, ?2, CASE WHEN ?3 THEN 'a new conversation' ELSE why END, ?4 FROM boss_seats WHERE project = ?1", (project, session, seat.heard, at)).map_err(sql)?;
    Ok(true)
}

/// The chapter going on has ended.
fn ended(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_chapters SET ended_at = ?2 WHERE project = ?1 AND ended_at IS NULL", (project, at)).map(drop).map_err(sql)
}

/// The agent of a seat turned off has ended (`gone`: its pane too).
pub fn off(tx: &Transaction, project: &str, gone: bool, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET state = 'off', pane_key = CASE WHEN ?2 THEN NULL ELSE pane_key END WHERE project = ?1 AND state = 'ending'",
        (project, gone)).map_err(sql)?;
    ended(tx, project, at)
}

/// Panes of the tmux server whose keys start with `prefix` have new IDs (`panes`: old, new; none: started anew, so an
/// old ID names no seat). Their agents ended with the old server: a seat that is on starts again in its restored pane.
pub fn moved(tx: &Transaction, prefix: &str, panes: &[(String, String)]) -> Result<(), String> {
    for seat in all(tx)? {
        let Some(old) = seat.pane.as_deref().and_then(|key| key.strip_prefix(prefix)) else { continue };
        let new = panes.iter().find(|(from, _)| from == old).map(|(_, to)| format!("{prefix}{to}"));
        tx.execute("UPDATE boss_seats SET pane_key = ?2, state = CASE state WHEN 'on' THEN 'on' ELSE 'off' END,
            again = CASE state WHEN 'on' THEN 'its terminal server restarted' END WHERE project = ?1", (&seat.project, new)).map_err(sql)?;
    }
    Ok(())
}

/// The project's conversations at its seat, newest first.
pub fn chapters(tx: &Transaction, project: &str) -> Result<Vec<Value>, String> {
    ops::rows(tx, "SELECT session, cause, began_at, ended_at FROM boss_chapters WHERE project = ?1 ORDER BY id DESC LIMIT ?2", (project, CHAPTERS),
        |r| Ok(json!({"session": r.get::<_, String>(0)?, "cause": r.get::<_, String>(1)?, "began_at": r.get::<_, i64>(2)?, "ended_at": r.get::<_, Option<i64>>(3)?})))
}
