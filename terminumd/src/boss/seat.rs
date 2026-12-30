// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A project's seat in the store (`terminum-boss.md` AC-318): what the owner's presses and the beat (mod.rs) write,
//! and whom a call from its pane finds there (roles/boss.rs).

use rusqlite::{OptionalExtension, Row, Transaction};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{brief, chapters, journal, looks, measure};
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
pub const STAYS: &str = "That is the project's Boss: it stays in its project.";
pub const NO_AGENT: &str = "The seat's agent: choose one that runs Claude Code. An agent of another program cannot be started with terminum's tools alone.";
const NOT_ON: &str = "The Boss is off: turn it on.";
/// Why the first start after a Turn on is made.
const TURNED_ON: &str = "turned on";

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
    /// why its last start failed, where terminumd stopped trying; none: it tries
    pub cause: Option<String>,
    /// when it last took a digest, or was turned on (AC-324)
    pub digest: i64,
    /// how often `Look.` was typed since, and when last
    pub looked: (i64, i64),
    /// what terminumd did as it took none for two intervals
    pub missed: Option<looks::Missed>,
    /// its look whose answer is not read yet: its row of the journal
    pub look: Option<i64>,
    /// the brief its conversation has not read yet (AC-320)
    pub owed: Option<brief::Owed>,
    /// the conversation that goes on (AC-325)
    pub chapter: Option<chapters::Chapter>,
    /// a new one is on its way
    pub begins: Option<chapters::Begins>,
    /// since when one was that a terminumd's end cut short
    pub cut: Option<i64>,
}

const COLUMNS: &str = "project, state, production, agent, pane_key, mark, words, started_at, heard, again, fails, cause, digest_at, missed, look_tries, look_typed_at, begins_at IS NOT NULL, begins_why IS NOT NULL, cut_at";

fn of_row(r: &Row) -> rusqlite::Result<Seat> {
    let list = |i: usize| r.get::<_, String>(i);
    Ok(Seat {
        project: r.get(0)?,
        state: match r.get::<_, String>(1)?.as_str() { "on" => State::On, "ending" => State::Ending, _ => State::Off },
        production: r.get(2)?, agent: r.get(3)?, pane: r.get(4)?, mark: r.get(5)?,
        words: serde_json::from_str(&list(6)?).unwrap_or_default(),
        started: r.get::<_, Option<i64>>(7)?.unwrap_or(0), heard: r.get(8)?, again: r.get(9)?,
        fails: serde_json::from_str(&list(10)?).unwrap_or_default(), cause: r.get(11)?,
        digest: r.get(12)?, missed: looks::Missed::of(r.get(13)?), looked: (r.get(14)?, r.get(15)?), begins: chapters::Begins::of(r.get(16)?, r.get(17)?), cut: r.get(18)?,
        owed: brief::Owed::of(r.get(19)?), look: r.get(20)?, chapter: chapters::Chapter::of(r.get(21)?),
    })
}

/// The read of the seats `which` names, as of_row takes them.
fn select(which: &str) -> String {
    format!("SELECT {COLUMNS}, {}, {}, {} FROM boss_seats {which}", brief::COLUMN, looks::OPEN, chapters::COLUMN)
}

pub fn all(tx: &Transaction) -> Result<Vec<Seat>, String> {
    ops::rows(tx, &select("ORDER BY project"), [], of_row)
}

pub fn of(tx: &Transaction, project: &str) -> Result<Option<Seat>, String> {
    tx.prepare_cached(&select("WHERE project = ?1")).map_err(sql)?.query_row([project], of_row).optional().map_err(sql)
}

/// The seat whose pane `key` is, on or off.
pub fn in_pane(tx: &Transaction, key: &str) -> Result<Option<Seat>, String> {
    tx.prepare_cached(&select("WHERE pane_key = ?1")).map_err(sql)?.query_row([key], of_row).optional().map_err(sql)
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
#[derive(Default, Deserialize)]
pub struct Change {
    pub production: Option<bool>,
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
            begin(tx, project, (was == State::Off).then_some(TURNED_ON))?;
            super::wakes::turned_on(tx, project, ops::now())?;
            looks::turned_on(tx, project, ops::now())?;
            measure::turned_on(tx, project, ops::now())?;
            journal::seat(tx, project, "Turned on", "by the owner", ops::now())
        }
        (Some(false), State::On) => {
            tx.execute("UPDATE boss_seats SET state = ?2, again = NULL, cause = NULL, fails = '[]' WHERE project = ?1",
                (project, State::Ending.word())).map_err(sql)?;
            super::kept::turned_off(tx, project)?;
            super::reports::turned_off(tx, project)?;
            super::acts::turned_off(tx, project, ops::now())?;
            journal::seat(tx, project, "Turned off", "by the owner", ops::now())
        }
    }
}

/// The owner's Restart: the seat's agent ends and starts again in its pane.
pub fn restart(tx: &Transaction, project: &str) -> Result<(), String> {
    if of(tx, project)?.is_none_or(|s| s.state != State::On) {
        return Err(NOT_ON.into());
    }
    begin(tx, project, Some("restarted by the owner"))?;
    journal::seat(tx, project, "Restart pressed", "by the owner", ops::now())
}

fn begin(tx: &Transaction, project: &str, again: Option<&str>) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET state = 'on', again = ?2, cause = NULL, fails = '[]', missed = NULL WHERE project = ?1", (project, again))
        .map(drop).map_err(sql)
}

/// The seat `was` as it stands, while it is on, its starts not given up, and it is where the look found it: neither
/// started since, nor heard of, by a digest it took among that. A start or a failure judged on another is no more true.
pub(super) fn still(tx: &Transaction, was: &Seat) -> Result<Option<Seat>, String> {
    Ok(of(tx, &was.project)?.filter(|s| s.state == State::On && s.cause.is_none() && (s.started, s.heard, s.digest) == (was.started, was.heard, was.digest)))
}

/// The conversation of `project`'s chapter that goes on.
pub(super) fn talk(tx: &Transaction, project: &str) -> Result<Option<String>, String> {
    tx.query_row("SELECT session FROM boss_chapters WHERE project = ?1 AND ended_at IS NULL", [project], |r| r.get(0)).optional().map_err(sql)
}

/// A start of the seat `was` under way in pane `key`, which carries `mark`, on the command line `words`: whether it may
/// go on: then its row of the journal, which ends once tmux has answered (start.rs). What `was` says of its missed looks is
/// kept with it.
pub fn starting(tx: &Transaction, was: &Seat, key: &str, mark: &str, words: &[String], why: &str, at: i64) -> Result<Option<i64>, String> {
    if still(tx, was)?.is_none() {
        return Ok(None);
    }
    tx.execute("UPDATE boss_seats SET pane_key = ?2, mark = ?3, words = ?4, why = ?5, started_at = ?6, heard = 0, again = NULL, look_tries = 0, missed = ?7, begins_at = ?6 WHERE project = ?1",
        (&was.project, key, mark, json!(words).to_string(), why, at, was.missed.map(looks::Missed::word))).map_err(sql)?;
    ended(tx, &was.project, at)?;
    journal::coming(tx, &was.project, if why == TURNED_ON { "Seat started" } else { "Seat restarted" }, why, at).map(Some)
}

/// The last start of the seat `was` failed: whether it is the third within ten minutes, which stops the restarts. None:
/// it did not, its agent was heard of meanwhile.
pub fn failed(tx: &Transaction, was: &Seat, cause: &str, at: i64) -> Result<Option<bool>, String> {
    let Some(mut seat) = still(tx, was)? else { return Ok(None) };
    seat.fails.retain(|t| *t > at - FAILS_WITHIN);
    seat.fails.push(at);
    let stops = seat.fails.len() >= MOST_FAILS;
    tx.execute("UPDATE boss_seats SET fails = ?2, cause = ?3 WHERE project = ?1", (&seat.project, json!(seat.fails).to_string(), stops.then_some(cause))).map_err(sql)?;
    journal::seat(tx, &seat.project, if stops { "Third start failed, no other follows" } else { "Start failed" }, cause, at)?;
    Ok(Some(stops))
}

/// The seat's agent reported conversation `session`: a chapter begins, unless it is the one going on (a compaction).
/// Whether anything changed.
pub fn heard(tx: &Transaction, key: &str, session: &str, at: i64) -> Result<bool, String> {
    let Some(seat) = in_pane(tx, key)?.filter(|s| s.state == State::On) else { return Ok(false) };
    let project = seat.project.as_str();
    let going = talk(tx, project)?;
    let same = session.is_empty() || going.as_deref() == Some(session);
    if same && seat.heard && seat.cause.is_none() {
        return Ok(false);
    }
    // an agent that reports only after its start was given up runs all the same: it is kept as any
    tx.execute("UPDATE boss_seats SET heard = 1, fails = CASE WHEN cause IS NULL THEN fails ELSE '[]' END, cause = NULL WHERE project = ?1", [project]).map_err(sql)?;
    if same {
        return Ok(true);
    }
    ended(tx, project, at)?;
    super::wakes::begins(tx, project, at)?;
    // the start's first conversation says why the start was made; a later one is terminumd's /clear, which says why, or the
    // owner's, or a resume
    tx.execute("INSERT INTO boss_chapters (project, session, cause, began_at, brief)
        SELECT project, ?2, CASE WHEN ?3 THEN coalesce(begins_why, 'a new conversation') ELSE why END, ?4, 'owed' FROM boss_seats WHERE project = ?1", (project, session, seat.heard, at)).map_err(sql)?;
    Ok(true)
}

/// The chapter going on has ended, with the look it was asked.
fn ended(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    looks::cut(tx, project, at)?;
    tx.execute("UPDATE boss_chapters SET ended_at = ?2 WHERE project = ?1 AND ended_at IS NULL", (project, at)).map(drop).map_err(sql)
}

/// The agent of a seat turned off has ended (`gone`: its pane too).
pub fn off(tx: &Transaction, project: &str, gone: bool, at: i64) -> Result<(), String> {
    let off = tx.execute("UPDATE boss_seats SET state = 'off', pane_key = CASE WHEN ?2 THEN NULL ELSE pane_key END WHERE project = ?1 AND state = 'ending'",
        (project, gone)).map_err(sql)?;
    if off == 1 {
        journal::seat(tx, project, "Seat ended", if gone { "its pane is closed" } else { "its agent ended" }, at)?;
    }
    ended(tx, project, at)
}

/// The seat's agent ended with its tmux server; `key`: the pane made again in place of its own, none where none was. On,
/// it starts again there; turned off, it has ended.
pub fn lost(tx: &Transaction, project: &str, key: Option<&str>, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET pane_key = ?2, again = CASE state WHEN 'on' THEN 'its terminal server restarted' END WHERE project = ?1", (project, key)).map_err(sql)?;
    off(tx, project, key.is_none(), at)
}

/// The tmux server whose keys start with `prefix` was started anew with nothing restored: its old pane IDs name no seat.
pub fn all_lost(tx: &Transaction, prefix: &str, at: i64) -> Result<(), String> {
    all(tx)?.iter().filter(|s| s.pane.as_deref().is_some_and(|key| key.starts_with(prefix))).try_for_each(|s| lost(tx, &s.project, None, at))
}

/// Whether the session in pane `key` may leave its project, for another or none: its Boss may not.
pub fn may_leave(tx: &Transaction, key: &str) -> Result<(), String> {
    if in_pane(tx, key)?.is_some_and(|s| s.state != State::Off) { Err(STAYS.into()) } else { Ok(()) }
}

/// A project goes only after its Boss.
pub fn ended_first(tx: &Transaction, project: &str) -> Result<(), String> {
    if of(tx, project)?.is_some_and(|s| s.state != State::Off) { Err("Its Boss is on: turn it off first.".into()) } else { Ok(()) }
}

/// The seat runs on this machine, in its project's folder: a project whose Boss is on, or whose agent is ending, keeps
/// both (as integration's `stays_here`).
pub fn stays_here(tx: &Transaction, project: &str) -> Result<(), String> {
    if of(tx, project)?.is_some_and(|s| s.state != State::Off) {
        return Err("Its Boss runs here, in this folder: turn it off in the Boss tab, and let its agent end, before choosing another server or no folder.".into());
    }
    Ok(())
}

/// The project's conversations at its seat, newest first, each by its number, the first being 1, with the note it left.
pub fn chapters(tx: &Transaction, project: &str) -> Result<Vec<Value>, String> {
    ops::rows(tx, "SELECT session, cause, began_at, ended_at, note, row_number() OVER (ORDER BY id) FROM boss_chapters WHERE project = ?1 ORDER BY id DESC LIMIT ?2", (project, CHAPTERS),
        |r| Ok(json!({"session": r.get::<_, String>(0)?, "cause": r.get::<_, String>(1)?, "began_at": r.get::<_, i64>(2)?, "ended_at": r.get::<_, Option<i64>>(3)?,
            "note": r.get::<_, Option<String>>(4)?, "number": r.get::<_, i64>(5)?})))
}

/// The number of `project`'s `chapter` among its conversations, the first being 1.
pub(super) fn number(tx: &Transaction, project: &str, chapter: i64) -> Result<i64, String> {
    tx.query_row("SELECT count(*) FROM boss_chapters WHERE project = ?1 AND id <= ?2", (project, chapter), |r| r.get(0)).map_err(sql)
}
