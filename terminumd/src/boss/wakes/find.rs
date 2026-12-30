// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What wakes a project's Boss (`terminum-boss.md` AC-323), looked for at each beat of its seat: the turns that ended with
//! nobody's answer, the tasks that wait for a human, the silent subagents (quiet.rs). A remark raises its own.

use std::time::Duration;

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use super::{known, quiet, raise, sorted, standing, tasks_of, there, Event, Kind, Wake, LATEST, turn_of};
use crate::app::Shared;
use crate::boss::{acts, expected, lives, reports};
use crate::boss::seat::Seat;
use crate::dispatcher::scale;
use crate::tasks::api::{snapshot, store};
use crate::tasks::ops::{self, sql};
use crate::tasks::store::HUMAN;
use crate::inputs::BOSS;

/// A turn's end is nobody's once no human typed in its session for this many seconds.
pub(in crate::boss) const UNANSWERED: i64 = 5 * 60;
/// A session's answers to a Boss's texts wake it at once as many times, until a human prompts there (AC-334).
const REPLIES: i64 = 3;

/// The conversations in front of the open sessions of project ?1: `c`, of session `l`, in its stay `s`.
pub(super) const IN_FRONT: &str = "FROM session_stays s JOIN session_lives l ON l.id = s.life AND l.gone = 0
    JOIN conversation_runs r ON r.id = (SELECT max(id) FROM conversation_runs WHERE life = l.id) JOIN conversations c ON c.id = r.conversation
    WHERE s.project = ?1 AND s.ended_at IS NULL AND NOT EXISTS (SELECT 1 FROM conversation_runs o WHERE o.conversation = c.id AND o.id > r.id)";

/// The agent's conversation in front of the project's session `key`.
pub(crate) fn in_front(tx: &Transaction, project: &str, key: &str) -> Result<Option<String>, String> {
    tx.query_row(&format!("SELECT c.session {IN_FRONT} AND l.pane_key = ?2"), (project, key), |r| r.get(0)).optional().map_err(sql)
}

/// A turn that ended, in a session of the project's.
pub(in crate::boss) struct Ended {
    conversation: i64,
    pub turn: String,
    pub key: String,
    stay: i64,
    /// how: ended, asks or failed
    pub how: String,
    pub at: i64,
    /// a Boss's text began it; and its end waits for no human first
    pub by_boss: bool,
    pub at_once: bool,
    /// what it left running is or was expected (AC-332): it wakes nobody by itself; and is yet
    pub(super) quiet: bool,
    pub expects: bool,
}

/// The project's wakes that wait, the new ones among them, the oldest first.
pub(in crate::boss) async fn find(app: &Shared, seat: &Seat) -> Result<Vec<Wake>, String> {
    lives::caught_up(app).await?;
    if let Err(error) = quiet::look(app, seat).await {
        tracing::warn!(event = "boss.subagents", project = %seat.project, %error);
    }
    if let Err(error) = expected::look(app, &seat.project).await {
        tracing::warn!(event = "boss.expected", project = %seat.project, %error);
    }
    let (project, pane) = (seat.project.clone(), seat.pane.clone().unwrap_or_default());
    // most beats find nothing new, and leave the store's writer to others
    let (from, asking, ended, waiting, passed, late) = snapshot(app, move |tx| {
        let from = tx.query_row("SELECT wakes_from FROM boss_seats WHERE project = ?1", [&project], |r| r.get(0)).map_err(sql)?;
        let (waiting, gone) = sorted(tx, &project)?;
        Ok((from, !asked(tx, &project, from)?.is_empty(), ended(tx, &project, &pane, from, ops::now())?, waiting, !gone.is_empty(), acts::is_late(tx, &project, ops::now())?))
    }).await?;
    let nobodys = futures_util::future::join_all(ended.into_iter().map(|turn| async move { (turn.at_once || unanswered(app, &turn.key).await).then_some(turn) })).await;
    let nobodys: Vec<(Ended, String)> = nobodys.into_iter().flatten().map(|turn| { let title = crate::page::sent::title_of(app, &turn.key); (turn, title) }).collect();
    if !asking && nobodys.is_empty() && !passed && !late {
        return Ok(waiting);
    }
    let project = seat.project.clone();
    let found = store(app, move |tx| {
        let now = ops::now();
        acts::pass(tx, &project, now)?;
        for event in asked(tx, &project, from)? {
            raise(tx, &project, &event, now)?;
        }
        let mut answers = Vec::new();
        for (turn, title) in nobodys {
            let task = tasks_of(tx, &project, &turn.key)?.into_iter().next().map(|t| t.id);
            if raise(tx, &project, &turn.event(title, task), now)? && turn.at_once {
                answers.push(turn);
            }
        }
        let standing = standing(tx, &project, now)?;
        // one that a prompt came after meanwhile counts for none
        for turn in answers.iter().filter(|a| standing.iter().any(|w| w.kind == Kind::Turn && w.data["conversation"] == a.conversation && w.data["turn"] == a.turn.as_str())) {
            reports::answered(tx, &project, turn.stay)?;
        }
        Ok(standing)
    }).await;
    if late { crate::tasks::marks::read_later(app); }              // the banner and the count hold them no more
    found
}

impl Ended {
    /// What tells it from every other turn.
    fn of(&self) -> String {
        turn_of(self.conversation, &self.turn)
    }

    /// When it is nobody's, unless a human came, or, one that answers the Boss, as it ends: its wake's time.
    fn due(&self) -> i64 {
        if self.at_once { self.at } else { self.at + UNANSWERED / scale() }
    }

    /// Its event, in the session called `title`.
    pub(super) fn event(&self, title: String, task: Option<String>) -> Event {
        Event { kind: Kind::Turn, of: self.of(), stay: Some(self.stay), session: Some(title), task, data: json!({"conversation": self.conversation, "turn": self.turn, "by_boss": self.by_boss, "at_once": self.at_once}), at: self.due() }
    }
}

/// Whether turn `t` of session `f` ended and a mark of that session in project ?1 names it as the one that left what it holds:
/// the beginning of that question. One that asked, or failed, waits for somebody all the same.
const MARKED: &str = "t.how = 'ended' AND EXISTS (SELECT 1 FROM expected e WHERE e.project = ?1 AND e.life = f.life AND e.conversation = t.conversation AND e.turn = t.turn";

/// Whether the turn that a wake of `project`'s Boss for its `stay` names in its `data` left what is expected, no text of the
/// Boss's having begun it.
pub(super) fn quiet(tx: &Transaction, project: &str, stay: Option<i64>, data: &Value) -> Result<bool, String> {
    let marked = format!("SELECT EXISTS (SELECT 1 FROM last_turns t JOIN session_stays f ON f.id = ?2 WHERE t.conversation = ?3 AND t.turn = ?4 AND {MARKED}))");
    Ok(data["by_boss"] != true && there(tx, &marked, (project, stay, data["conversation"].as_i64(), data["turn"].as_str()))?)
}

/// The last turns of `project`'s open sessions that are over, in the stay each session is in now; none of the seat's own,
/// `pane`.
pub(in crate::boss) fn over(tx: &Transaction, project: &str, pane: &str) -> Result<Vec<Ended>, String> {
    ops::rows(tx, &format!("SELECT f.conversation, t.turn, f.key, f.stay, t.how, t.at / 1000,
            coalesce((SELECT sender FROM conversation_turns b WHERE b.conversation = f.conversation AND b.turn = t.turn), '') = ?3,
            coalesce((SELECT replies FROM boss_sessions r WHERE r.project = ?1 AND r.life = f.life), 0), {MARKED}), {MARKED} AND e.over_at IS NULL)
        FROM (SELECT c.id AS conversation, l.id AS life, l.pane_key AS key, s.id AS stay, s.began_at AS came {IN_FRONT}) f
        JOIN last_turns t ON t.conversation = f.conversation AND t.how IS NOT NULL AND t.at >= f.came
        WHERE f.key <> ?2"),
        (project, pane, BOSS), |r| {
            let by_boss: bool = r.get(6)?;
            Ok(Ended { conversation: r.get(0)?, turn: r.get(1)?, key: r.get(2)?, stay: r.get(3)?, how: r.get(4)?, at: r.get(5)?, by_boss, at_once: by_boss && r.get::<_, i64>(7)? < REPLIES,
                quiet: !by_boss && r.get(8)?, expects: !by_boss && r.get(9)? })
        })
}

/// Those that ended 5 minutes ago or more, or answer the Boss, and no wake told of. Its wake would have come 5 minutes after
/// the end, or at it: none before `from`.
pub(super) fn ended(tx: &Transaction, project: &str, pane: &str, from: i64, now: i64) -> Result<Vec<Ended>, String> {
    let mut all = over(tx, project, pane)?;
    all.retain(|e| !e.quiet && (from..=now).contains(&e.due()));
    let told = all.iter().map(|e: &Ended| Ok(known(tx, project, Kind::Turn, &e.of())? || reports::holds(tx, project, e.conversation, &e.turn)?)).collect::<Result<Vec<bool>, String>>()?;
    let mut told = told.into_iter();
    all.retain(|_| !told.next().unwrap_or(false));
    Ok(all)
}

/// Whether the turn that ended in session `key` is nobody's: none runs there, and no human has been at its keys.
pub(in crate::boss) async fn unanswered(app: &Shared, key: &str) -> bool {
    !app.hooks.working(key) && !at_hand(app, key).await
}

/// Whether a human was at the keys of session `key` within 5 minutes, or nobody can say: before terminumd's start too.
async fn at_hand(app: &Shared, key: &str) -> bool {
    let Some((server, pane)) = app.tmux.resolve(key) else { return true };
    let quiet = Duration::from_secs((UNANSWERED / scale()) as u64);
    if crate::dispatcher::human_at(app, &server, &pane, quiet).await.unwrap_or(true) {
        return true;
    }
    if app.files.started.elapsed() > quiet {
        return false;
    }
    let (key, since) = (key.to_string(), crate::inputs::now_ms() - quiet.as_millis() as i64);
    store(app, move |tx| typed(tx, &key, since)).await.unwrap_or(true)
}

/// Whether a human typed in pane `key` after `since` (unix ms): what is kept of it began at most an hour before it ended.
pub(super) fn typed(tx: &Transaction, key: &str, since: i64) -> Result<bool, String> {
    there(tx, "SELECT EXISTS (SELECT 1 FROM inputs WHERE at > ?2 - 3600000 AND ended > ?2 AND pane = ?1 AND sender = ?3)", (key, since, HUMAN))
}

/// How a task that waits for a human came to: its last move.
pub(super) struct Entered {
    pub event: String,
    pub at: i64,
    /// who moved it, from where
    pub words: String,
}

/// The entry of `project`'s task `id` (its key or name) into WAIT FOR HUMAN; none where it waits there no more.
pub(super) fn entered(tx: &Transaction, project: &str, id: &str) -> Result<Option<Entered>, String> {
    tx.query_row("SELECT e.id, e.at, coalesce(e.text, '') FROM tasks t JOIN events e ON e.task = t.id AND e.kind = 'move'
        WHERE t.id = ?1 AND t.project = ?2 AND t.status = 'WAIT FOR HUMAN' AND t.archived_at IS NULL ORDER BY e.at DESC, e.rowid DESC LIMIT 1", (id, project),
        |r| Ok(Entered { event: r.get(0)?, at: r.get(1)?, words: r.get(2)? })).optional().map_err(sql)
}

/// The tasks that entered WAIT FOR HUMAN since `from` and wait there, told of by no wake.
pub(super) fn asked(tx: &Transaction, project: &str, from: i64) -> Result<Vec<Event>, String> {
    let there: Vec<(String, String)> = ops::rows(tx, "SELECT id, slug FROM tasks WHERE project = ?1 AND status = 'WAIT FOR HUMAN' AND archived_at IS NULL", [project], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut all = Vec::new();
    for (key, slug) in there {
        let Some(entry) = entered(tx, project, &key)?.filter(|e| e.at >= from) else { continue };
        if !known(tx, project, Kind::Asks, &entry.event)? {
            all.push(Event { kind: Kind::Asks, of: entry.event.clone(), stay: None, session: None, task: Some(slug), data: json!({"task": key, "event": entry.event}), at: entry.at });
        }
    }
    Ok(all)
}

/// `project`'s Boss is turned on at `at`: what came earlier than 15 minutes before wakes it no more.
pub(in crate::boss) fn turned_on(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_seats SET wakes_from = ?2 WHERE project = ?1", (project, at - LATEST / scale())).map(drop).map_err(sql)
}
