// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What pages show of tasks: open ones by session, for the rows' marks (AC-113); counts by project, for the
//! dialog of Delete Project (AC-110); the tasks that need a human, with the lines no human closed or saw
//! (AC-117). Told to pages only when they change.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;

use super::ops::{self, rows};
use super::store::Store;
use crate::app::Shared;
use crate::page::Page;

#[derive(Default, PartialEq)]
struct Held {
    counts: HashMap<String, i64>,
    sessions: BTreeMap<String, Vec<String>>,
    /// the sessions of tasks IN PROGRESS: whether a closed one may hold one (AC-113)
    working: BTreeSet<String>,
    /// WAIT FOR HUMAN and FAILED (AC-117)
    attention: Vec<Asks>,
    /// the Kanban key's counts, as the board's cards and the Bosses' questions: (waiting for a human, failed) (AC-117)
    cards: (i64, i64),
    /// the Inbox's unread counts and its revision: a page reads its list again when it moves (terminum-reports.md AC-267)
    reports: serde_json::Value,
}

/// A task that stands on its session's row: not archived, not done (AC-113).
const OPEN: &str = "archived_at IS NULL AND status <> 'DONE'";

/// The IDs of the tasks that stand on session `key`'s row, by number.
pub fn of_session(tx: &Transaction, key: &str) -> Result<Vec<String>, String> {
    rows(tx, &format!("SELECT slug FROM tasks WHERE session_key = ?1 AND {OPEN} ORDER BY number"), [key], |r| r.get(0))
}

/// A task that needs a human, as its last move left it (AC-117).
#[derive(PartialEq)]
struct Asks {
    id: String,
    /// its project, so a page shows the line in that project's color and name (AC-117), never guessed from the ID
    project: String,
    failed: bool,
    words: String,
    /// what a close names: the move (back into the column is a new line, whatever its words) and its words, so a
    /// close of an older line leaves a newer one up
    key: String,
    /// an agent or Dispatcher made the move and no human closed or saw its line
    due: bool,
    /// a critical report's line, not a task's (terminum-reports.md AC-271)
    report: bool,
    /// the line of a Boss's question, not a task's: its card (terminum-boss.md AC-326)
    card: Option<i64>,
}

/// SQL: task `t` of WAIT FOR HUMAN or FAILED needs its human: a failed one, or a waiting one not answered yet.
fn needs_human() -> String {
    format!("(t.status = 'FAILED' OR {})", crate::dispatcher::answer::kept::unanswered("t"))
}

/// SQL: task `t` is a card of WAIT FOR HUMAN or FAILED on the board, and needs its human.
pub(crate) fn human_cards() -> String {
    format!("t.status IN ('WAIT FOR HUMAN', 'FAILED') AND t.archived_at IS NULL AND {} AND {} = t.status", needs_human(), super::query::COLUMN)
}

/// `project`'s tasks in WAIT FOR HUMAN, as the Kanban key counts them: ID and title, the one that waits longest first.
pub(crate) fn waiting_in(tx: &Transaction, project: &str) -> Result<Vec<serde_json::Value>, String> {
    rows(tx, &format!("SELECT t.slug, t.title FROM tasks t WHERE +t.project = ?1 AND t.status = 'WAIT FOR HUMAN' AND {} ORDER BY t.updated_at, t.number", human_cards()), [project],
        |r| Ok(serde_json::json!({"id": r.get::<_, String>(0)?, "title": r.get::<_, String>(1)?})))
}

/// WAIT FOR HUMAN and FAILED, or only task `one` (its store key) of them; the reason is the one its mover gave with
/// that move, else the move's own words (who moved it), never a later note (a human's choice of agent).
fn asks(tx: &Transaction, one: Option<&str>) -> Result<Vec<Asks>, String> {
    rows(tx, &format!("SELECT t.slug, t.status = 'FAILED', COALESCE(m.author != 'human', 0),
            COALESCE({why}, m.text, ''),
            COALESCE(m.rowid, 0), t.line_seen, t.project
        FROM tasks t LEFT JOIN events m ON m.rowid = (SELECT e.rowid FROM events e WHERE e.task = t.id AND e.kind = 'move' ORDER BY e.at DESC, e.rowid DESC LIMIT 1)
        WHERE t.status IN ('WAIT FOR HUMAN', 'FAILED') AND {human}
            AND t.archived_at IS NULL AND (?1 IS NULL OR t.id = ?1) ORDER BY t.number DESC", why = super::failure::why_of("text"), human = needs_human()), [one], |r| {
        let (id, failed): (String, bool) = (r.get(0)?, r.get(1)?);
        let why = r.get::<_, String>(3)?;
        let words = match reason(&why) {
            _ if !failed => format!("{id} waits for you"),
            "" => format!("{id} failed"),
            first => format!("{id} failed: {first}"),
        };
        let key = format!("{}|{words}", r.get::<_, i64>(4)?);
        let due = r.get::<_, bool>(2)? && r.get::<_, Option<String>>(5)?.as_deref() != Some(key.as_str());
        Ok(Asks { id, project: r.get(6)?, failed, words, key, due, report: false, card: None })
    })
}

/// The tasks waiting for others a human must RUN first, while their project's Auto-Dispatch is off (terminum-dispatcher.md
/// AC-210), or only task `one` (its store key): each has a line naming those tasks; another set of them, or one of them
/// moved since, is a new line.
fn needs_run(tx: &Transaction, one: Option<&str>) -> Result<Vec<Asks>, String> {
    let one = one.map(|k| [k]);
    Ok(crate::dispatcher::after::needing_run(tx, one.as_ref().map(|k| k.as_slice()), false)?.into_iter().map(|n| {
        let key = format!("run|{}|{}", n.moved, n.tasks.join(","));
        let due = n.seen.as_deref() != Some(key.as_str());
        Asks { words: format!("{} waits for your RUN of {}", n.id, n.tasks.join(", ")), id: n.id, project: n.project, failed: false, key, due, report: false, card: None }
    }).collect())
}

/// Every line of what needs a human but reports': WAIT FOR HUMAN, FAILED, and the waits a human must RUN for; or only
/// task `one`'s (its store key).
fn lines(tx: &Transaction, one: Option<&str>) -> Result<Vec<Asks>, String> {
    let mut all = asks(tx, one)?;
    all.extend(needs_run(tx, one)?);
    Ok(all)
}

/// Critical reports' lines, in FAILED's red until read or closed (terminum-reports.md AC-271).
fn critical_reports(tx: &Transaction) -> Result<Vec<Asks>, String> {
    Ok(crate::reports::record::lines(tx)?.into_iter().map(|(id, project, words)|
        Asks { key: format!("report|{id}"), id, project, words, failed: true, due: true, report: true, card: None }).collect())
}

/// The questions the projects' Bosses wait on, each until it is answered; its line until a human closes it (terminum-boss.md AC-326).
fn boss_cards(tx: &Transaction) -> Result<Vec<Asks>, String> {
    Ok(crate::boss::cards::waiting(tx)?.into_iter().map(|(card, project, name, seen)|
        Asks { key: format!("card|{card}"), id: format!("card {card}"), words: format!("{name}'s Boss asks you"), project, failed: false, due: !seen, report: false, card: Some(card) }).collect())
}

/// A reason's first line that says something: blank and invisible characters round it dropped, a blank line
/// skipped, so a line never ends in a hanging colon (AC-117).
fn reason(why: &str) -> &str {
    why.lines().map(|l| l.trim_matches(|c: char| c.is_whitespace() || crate::termtext::control(c))).find(|l| !l.is_empty()).unwrap_or("")
}

/// The human closed or saw task `id`'s line of `key`, or its line as it stands now (its window opened): whether
/// that changed what the store keeps.
pub fn keep_seen(tx: &Transaction, id: &str, key: Option<&str>) -> Result<bool, String> {
    let task = ops::key_of(tx, id)?;
    let key = match key {
        Some(k) => k.to_string(),
        None => match lines(tx, Some(&task))?.pop() {
            Some(a) => a.key,
            None => return Ok(false),                  // it needs no human: no line to see
        },
    };
    let had: Option<Option<String>> = tx.query_row("SELECT line_seen FROM tasks WHERE id = ?1", [&task], |r| r.get(0)).optional().map_err(ops::sql)?;
    if had.flatten().as_deref() == Some(key.as_str()) {
        return Ok(false);
    }
    tx.execute("UPDATE tasks SET line_seen = ?1 WHERE id = ?2", (key, task)).map(|_| true).map_err(ops::sql)
}

#[derive(Default)]
pub struct Marks {
    held: Mutex<Held>,
    /// one read at a time: a slow one never stands over a newer; `held` stays free meanwhile
    turn: Mutex<()>,
    /// a read is asked for and has not begun: a burst of changes costs one
    asked: AtomicBool,
}

/// A task changed: the marks are read again on a task of their own, and pages told when they
/// changed; a read that fails is tried again with back-off (D16), else they would stand stale
/// until the next change.
pub fn read_later(app: &Shared) {
    if !app.task_marks.ask() {
        return;                                        // a read yet to begin sees this change too
    }
    let a = app.clone();
    tokio::spawn(async move {
        let mut wait = std::time::Duration::from_secs(1);
        loop {
            let b = a.clone();
            match tokio::task::spawn_blocking(move || b.task_marks.refresh(&b.tasks)).await.map_err(|e| e.to_string()).and_then(|r| r) {
                Ok(true) => return tell(&a),
                Ok(false) => return,
                Err(e) => tracing::warn!(event = "tasks.marks", error = %e),
            }
            if !a.task_marks.ask() {
                return;                                // one a newer change asked for reads instead
            }
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(std::time::Duration::from_secs(60));
        }
    });
}

impl Marks {
    /// A change came: whether its caller must start a `refresh`; else one yet to begin will see it.
    pub fn ask(&self) -> bool {
        !self.asked.swap(true, Ordering::AcqRel)
    }

    /// Reads them from the store: whether they changed, or why they could not be read (the last
    /// numbers stand). Off the async workers.
    pub fn refresh(&self, store: &Store) -> Result<bool, String> {
        let _turn = self.turn.lock();
        self.asked.store(false, Ordering::Release);
        let read = store.with(|tx| {
            let counts = rows(tx, "SELECT project, count(*) FROM tasks WHERE archived_at IS NULL GROUP BY project", [], |r| Ok((r.get(0)?, r.get(1)?)))?.into_iter().collect();
            let (mut sessions, mut working): (BTreeMap<String, Vec<String>>, BTreeSet<String>) = Default::default();
            for (key, id, open) in rows(tx, &format!("SELECT session_key, slug, status = 'IN PROGRESS' FROM tasks WHERE session_key IS NOT NULL AND {OPEN} ORDER BY number"), [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))? {
                if open {
                    working.insert(String::clone(&key));
                }
                sessions.entry(key).or_default().push(id);
            }
            // as the board's cards: a subtask there is a card of its own, a main task with one open stands in TODO (AC-112)
            let (waiting, failed): (i64, i64) = tx.query_row(&format!("SELECT COALESCE(SUM(t.status = 'WAIT FOR HUMAN'), 0), COALESCE(SUM(t.status = 'FAILED'), 0) FROM tasks t
                WHERE {}", human_cards()), [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(ops::sql)?;
            let mut attention = critical_reports(tx)?;
            let asked = boss_cards(tx)?;
            let cards = (waiting + asked.len() as i64, failed);
            attention.extend(asked);
            // a wait a human must RUN for is in WAIT FOR HUMAN's yellow, never among its cards: it stands in TODO (AC-210)
            attention.extend(lines(tx, None)?);
            Ok(Held { counts, sessions, working, attention, cards, reports: crate::reports::inbox::marks(tx)? })
        });
        // a passing failure says nothing about the tasks: the last numbers stand
        let read = read?;
        let mut held = self.held.lock();
        let changed = *held != read;
        *held = read;
        Ok(changed)
    }

    /// Whether a task IN PROGRESS may stand linked to a session of the server of `prefix` that `every` lacks: one
    /// whose session closed fails, judged in the store (AC-113).
    pub fn working_gone(&self, prefix: &str, every: &HashSet<String>) -> bool {
        self.held.lock().working.range(prefix.to_string()..).take_while(|k| k.starts_with(prefix)).any(|k| !every.contains(k))
    }

    /// Whether a task not done stands linked to session `key`.
    pub fn has_session(&self, key: &str) -> bool {
        self.held.lock().sessions.contains_key(key)
    }

    pub(crate) fn message(&self) -> String {
        let held = self.held.lock();
        let lines: Vec<_> = held.attention.iter().filter(|a| a.due).map(|a| {
            let mut line = json!({"id": a.id, "project": a.project, "failed": a.failed, "words": a.words, "key": a.key, "report": a.report});
            if let Some(card) = a.card { line["card"] = json!(card); }
            line
        }).collect();
        let asked = held.attention.iter().filter(|a| a.card.is_some()).count();
        let (waiting, failed) = held.cards;
        let mut told = json!({"t": "taskmarks", "marks": held.sessions, "counts": held.counts, "waiting": waiting, "failed": failed, "lines": lines});
        if asked > 0 {
            told["asked"] = json!(asked);                // of `waiting`, a Boss's questions, no tasks
        }
        if !held.reports.is_null() {
            told["reports"] = held.reports.clone();      // the Inbox's, once a report was written (terminum-reports.md AC-267)
        }
        told.to_string()
    }
}

/// A page that connects learns them.
pub fn hello(app: &Shared, page: &Page) {
    page.send(app.task_marks.message());
}

/// Every page learns them (after a change).
pub fn tell(app: &Shared) {
    app.pages.tell(&app.task_marks.message());
}

#[cfg(test)]
#[path = "marks_tests.rs"]
mod tests;
