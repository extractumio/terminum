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
    /// the Kanban key's counts, as the board's cards: (waiting for a human, failed) (AC-117)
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
}

/// SQL: task `t` of WAIT FOR HUMAN or FAILED needs its human: a waiting one neither with its answer queued for an agent
/// (AC-169) nor with one kept for its session (terminum-dispatcher.md AC-285).
fn needs_human() -> String {
    format!("(t.status = 'FAILED' OR (NOT {} AND {}))", crate::dispatcher::waits::queued_task("t"), crate::dispatcher::answer::kept::none_kept("t"))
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
        Ok(Asks { id, project: r.get(6)?, failed, words, key, due, report: false })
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
        Asks { words: format!("{} waits for your RUN of {}", n.id, n.tasks.join(", ")), id: n.id, project: n.project, failed: false, key, due, report: false }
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
        Asks { key: format!("report|{id}"), id, project, words, failed: true, due: true, report: true }).collect())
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
            let (human, column) = (needs_human(), super::query::COLUMN);
            let cards = tx.query_row(&format!("SELECT COALESCE(SUM(t.status = 'WAIT FOR HUMAN'), 0), COALESCE(SUM(t.status = 'FAILED'), 0) FROM tasks t
                WHERE t.status IN ('WAIT FOR HUMAN', 'FAILED') AND t.archived_at IS NULL
                    AND {human} AND {column} = t.status"), [], |r| Ok((r.get(0)?, r.get(1)?))).map_err(ops::sql)?;
            let mut attention = critical_reports(tx)?;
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
        let lines: Vec<_> = held.attention.iter().filter(|a| a.due).map(|a| json!({"id": a.id, "project": a.project, "failed": a.failed, "words": a.words, "key": a.key, "report": a.report})).collect();
        let (waiting, failed) = held.cards;
        let mut told = json!({"t": "taskmarks", "marks": held.sessions, "counts": held.counts, "waiting": waiting, "failed": failed, "lines": lines});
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
mod tests {
    use super::*;
    use crate::tasks::ops::{create, move_to, NewTask};
    use crate::tasks::store::{DISPATCHER, HUMAN};
    use serde_json::Value;

    fn lines(marks: &Marks) -> (Value, Value) {
        let told: Value = serde_json::from_str(&marks.message()).unwrap();
        (json!(told["waiting"].as_u64().unwrap() + told["failed"].as_u64().unwrap()), told["lines"].clone())
    }

    #[test]
    fn ac113_marks_know_which_closed_session_may_hold_a_task_in_progress() {
        let store = Store::open(crate::testutil::fresh_dir("marks-working").join("kanban.sqlite"));
        let marks = Marks::default();
        let prefix = "tmux:local:terminum:";
        store.with(|tx| {
            for (title, pane, status) in [("works", "%1", "IN PROGRESS"), ("failed", "%2", "FAILED"), ("far", "%3", "IN PROGRESS")] {
                let t = create(tx, HUMAN, NewTask { title: title.into(), ..Default::default() }, 1)?;
                let server = if title == "far" { "tmux:devbox:default:" } else { prefix };
                ops::link(tx, HUMAN, &t.id, Some(&format!("{server}{pane}")), 1)?;
                move_to(tx, HUMAN, &t.id, status, 2)?;
            }
            Ok(())
        }).unwrap();
        marks.refresh(&store).unwrap();
        let every = |panes: &[&str]| panes.iter().map(|p| format!("{prefix}{p}")).collect::<HashSet<String>>();
        assert!(marks.working_gone(prefix, &every(&[])), "its task in progress lost its session");
        assert!(!marks.working_gone(prefix, &every(&["%1"])), "a FAILED task's closed session and another server's are no matter");
    }

    #[test]
    fn ac169_queued_answers_and_their_members_need_no_human_but_an_unanswered_child_does() {
        let store = Store::open(crate::testutil::fresh_dir("marks-queued").join("kanban.sqlite"));
        let marks = Marks::default();
        let (parent, child, member) = store.with(|tx| {
            let make = |title: &str| create(tx, HUMAN, NewTask { title: title.into(), ..Default::default() }, 1);
            let (parent, child, member) = (make("parent")?, make("child")?, make("member")?);
            super::super::family::set_parent(tx, HUMAN, &child.id, Some(&parent.id), 2)?;
            // A schedule's task runs alone (AC-185); its unanswered child is not carried by its queued press.
            tx.execute("INSERT INTO schedules (id, number, project, title, body, severity, agent_id, once_at, budget_seconds, last_due, author, created_at, updated_at)
                VALUES ('s', 1, 'default', 's', 's', 'P2', 'unknown', 99999, 60, 0, 'human', 1, 1)", []).map_err(ops::sql)?;
            tx.execute("INSERT INTO schedule_fires (schedule, due_at, at, task, state) VALUES ('s', 1, 1, ?1, 'made')", [&parent.key]).map_err(ops::sql)?;
            for t in [&parent, &child, &member] { move_to(tx, DISPATCHER, &t.id, "WAIT FOR HUMAN", 3)?; }
            crate::dispatcher::waits::add(tx, &parent, "unknown", "default", &json!({"also": [member.id]}), 4)?;
            Ok((parent, child, member))
        }).unwrap();
        marks.refresh(&store).unwrap();
        let (need, told) = lines(&marks);
        assert_eq!(need, 1, "the unanswered child counts, its parent queued");
        assert_eq!(told.as_array().unwrap().iter().map(|l| l["id"].as_str().unwrap()).collect::<Vec<_>>(), [child.id.as_str()]);
        store.with(|tx| {
            let kids = super::super::family::boxes(tx, &[&parent.key])?;
            assert_eq!(kids[&parent.key][0]["queued"], false, "an unanswered subtask's badge stays");
            crate::dispatcher::waits::add(tx, &child, "unknown", "default", &json!({}), 5)?;
            assert_eq!(super::super::family::boxes(tx, &[&parent.key])?[&parent.key][0]["queued"], true);
            crate::dispatcher::waits::remove(tx, &child.key)?;
            crate::dispatcher::waits::remove(tx, &parent.key)?;
            Ok(())
        }).unwrap();
        marks.refresh(&store).unwrap();
        let (need, told) = lines(&marks);
        assert_eq!(need, 2, "the child and the member are cards of their own again; the parent, its child open, stands in TODO (AC-112)");
        assert_eq!(told.as_array().unwrap().len(), 3, "all unanswered lines return");
        assert!(told.as_array().unwrap().iter().any(|l| l["id"] == member.id));
    }

    #[test]
    fn ac117_a_line_closed_in_one_browser_is_closed_in_all_until_its_task_moves_back() {
        let store = Store::open(crate::testutil::fresh_dir("marks-seen").join("kanban.sqlite"));
        let marks = Marks::default();
        let t = store.with(|tx| create(tx, HUMAN, NewTask { title: "a".into(), ..Default::default() }, 1)).unwrap();
        store.with(|tx| move_to(tx, DISPATCHER, &t.id, "WAIT FOR HUMAN", 2)).unwrap();
        marks.refresh(&store).unwrap();
        let (need, told) = lines(&marks);
        let key = told[0]["key"].as_str().unwrap().to_string();
        assert_eq!((need, told[0]["words"].clone()), (json!(1), json!(format!("{} waits for you", t.id))));
        assert_eq!(told[0]["project"], json!("default"), "the line names its task's project; the page never guesses it");
        store.with(|tx| keep_seen(tx, &t.id, Some("1|an older line"))).unwrap();
        marks.refresh(&store).unwrap();
        assert_eq!(lines(&marks).1[0]["key"], json!(key), "a close of another line leaves this one up");
        assert!(store.with(|tx| keep_seen(tx, &t.id, Some(&key))).unwrap(), "a close is kept");
        assert!(!store.with(|tx| keep_seen(tx, &t.id, Some(&key))).unwrap(), "the same close from another browser changes nothing");
        assert!(marks.refresh(&store).unwrap(), "a close is news for every page");
        assert_eq!(lines(&marks), (json!(1), json!([])), "the line goes; the task still needs a human");
        store.with(|tx| { move_to(tx, HUMAN, &t.id, "IN PROGRESS", 3)?; move_to(tx, DISPATCHER, &t.id, "WAIT FOR HUMAN", 4) }).unwrap();
        marks.refresh(&store).unwrap();
        let (_, told) = lines(&marks);
        assert_eq!(told[0]["words"], json!(format!("{} waits for you", t.id)), "back in the column: its line again, same words");
        assert_ne!(told[0]["key"], json!(key));
        assert!(store.with(|tx| keep_seen(tx, &t.id, None)).unwrap(), "its window opened: the line it has now is seen");
        marks.refresh(&store).unwrap();
        assert_eq!(lines(&marks), (json!(1), json!([])));
        store.with(|tx| move_to(tx, HUMAN, &t.id, "DONE", 5)).unwrap();
        assert!(!store.with(|tx| keep_seen(tx, &t.id, None)).unwrap(), "a task that needs no human has no line to see");
    }

    #[test]
    fn ac210_a_wait_for_a_task_nobody_runs_has_a_line_never_a_card_count_and_comes_back_after_a_move() {
        let store = Store::open(crate::testutil::fresh_dir("marks-needs-run").join("kanban.sqlite"));
        let marks = Marks::default();
        let (waiter, idle) = store.with(|tx| {
            tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('api', 'api', 0, '/srv', 0)", []).map_err(ops::sql)?;
            let make = || create(tx, HUMAN, NewTask { title: "t".into(), project: Some("api".into()), ..Default::default() }, 1);
            let (waiter, idle) = (make()?, make()?);
            crate::dispatcher::waits::add_after(tx, &waiter, "a", "api", &json!({}), std::slice::from_ref(&idle.key), 2)?;
            Ok((waiter, idle))
        }).unwrap();
        marks.refresh(&store).unwrap();
        let (need, told) = lines(&marks);
        assert_eq!(need, 0, "its card stands in TODO: WAIT FOR HUMAN's count of cards leaves it out");
        assert_eq!((told[0]["words"].clone(), told[0]["failed"].clone(), told[0]["project"].clone()), (json!(format!("{} waits for your RUN of {}", waiter.id, idle.id)), json!(false), json!("api")));
        assert!(store.with(|tx| keep_seen(tx, &waiter.id, None)).unwrap(), "its window opened: the line is seen");
        marks.refresh(&store).unwrap();
        assert_eq!(lines(&marks).1, json!([]));
        store.with(|tx| move_to(tx, HUMAN, &idle.id, "IN PROGRESS", 3)).unwrap();
        marks.refresh(&store).unwrap();
        assert_eq!(lines(&marks).1, json!([]), "it runs");
        store.with(|tx| move_to(tx, HUMAN, &idle.id, "TODO", 4)).unwrap();
        marks.refresh(&store).unwrap();
        assert_eq!(lines(&marks).1.as_array().unwrap().len(), 1, "back in TODO with nobody running it: the line comes again");
        store.with(|tx| tx.execute("UPDATE projects SET auto_on = 1 WHERE id = 'api'", []).map_err(ops::sql)).unwrap();
        marks.refresh(&store).unwrap();
        assert_eq!(lines(&marks).1, json!([]), "Auto-Dispatch on starts it: no line");
    }

    #[test]
    fn ac117_a_failed_line_says_the_reason_its_move_gave_never_a_later_note() {
        let store = Store::open(crate::testutil::fresh_dir("marks-why").join("kanban.sqlite"));
        let marks = Marks::default();
        let t = store.with(|tx| create(tx, HUMAN, NewTask { title: "a".into(), ..Default::default() }, 1)).unwrap();
        store.with(|tx| {
            move_to(tx, DISPATCHER, &t.id, "FAILED", 2)?;
            ops::log(tx, &t.key, DISPATCHER, "why", "No result.\nmore", None, 2).map(drop)
        }).unwrap();
        marks.refresh(&store).unwrap();
        let (_, told) = lines(&marks);
        assert_eq!(told[0]["words"], json!(format!("{} failed: No result.", t.id)));
        let key = told[0]["key"].as_str().unwrap().to_string();
        store.with(|tx| keep_seen(tx, &t.id, Some(&key))).unwrap();
        store.with(|tx| ops::log(tx, &t.key, HUMAN, "why", "Its agent: codex", None, 3).map(drop)).unwrap();
        marks.refresh(&store).unwrap();
        assert_eq!(lines(&marks), (json!(1), json!([])), "a human's note neither reopens the line nor rewords it");
        store.with(|tx| move_to(tx, HUMAN, &t.id, "WAIT FOR HUMAN", 4)).unwrap();
        marks.refresh(&store).unwrap();
        assert_eq!(lines(&marks), (json!(1), json!([])), "a human's move has no line");
        assert!(store.with(|tx| keep_seen(tx, "TASK-404", None)).is_err(), "an unknown task is refused");
    }

    #[test]
    fn ac117_a_failed_line_without_a_reason_has_no_hanging_colon() {
        for (why, says) in [("   ", ""), ("\u{200b}\n", ""), ("\u{202e}", ""), ("\n  \nNo result.  \nmore", ": No result."), ("\tThe agent ended.\r", ": The agent ended.")] {
            let store = Store::open(crate::testutil::fresh_dir("marks-blank").join("kanban.sqlite"));
            let marks = Marks::default();
            let t = store.with(|tx| create(tx, HUMAN, NewTask { title: "a".into(), ..Default::default() }, 1)).unwrap();
            store.with(|tx| { move_to(tx, DISPATCHER, &t.id, "FAILED", 2)?; ops::log(tx, &t.key, DISPATCHER, "why", why, None, 2).map(drop) }).unwrap();
            marks.refresh(&store).unwrap();
            let (_, told) = lines(&marks);
            assert_eq!(told[0]["words"], json!(format!("{} failed{says}", t.id)), "reason {why:?}");
        }
    }

    #[test]
    fn ac113_a_burst_of_changes_asks_for_one_read_and_one_that_began_asks_anew() {
        let store = Store::open(crate::testutil::fresh_dir("marks-ask").join("kanban.sqlite"));
        let marks = Marks::default();
        assert!(marks.ask(), "the first starts a read");
        assert!(!marks.ask(), "a read yet to begin sees this one too");
        marks.refresh(&store).unwrap();
        assert!(marks.ask(), "what comes after a read began needs another");
    }

    #[test]
    fn ac113_marks_hold_open_tasks_and_say_when_they_changed() {
        let store = Store::open(crate::testutil::fresh_dir("marks").join("kanban.sqlite"));
        let marks = Marks::default();
        assert!(!marks.refresh(&store).unwrap(), "nothing yet");
        let key = "tmux:local:terminum:%7";
        let t = store.with(|tx| create(tx, HUMAN, NewTask { title: "a".into(), session: Some(key.into()), ..Default::default() }, 1)).unwrap();
        assert!(marks.refresh(&store).unwrap());
        assert!(!marks.refresh(&store).unwrap(), "the same again is no change");
        let told: serde_json::Value = serde_json::from_str(&marks.message()).unwrap();
        assert_eq!(told, json!({"t": "taskmarks", "marks": {key: [t.id]}, "counts": {"default": 1}, "waiting": 0, "failed": 0, "lines": []}));
        store.with(|tx| move_to(tx, HUMAN, &t.id, "DONE", 2)).unwrap();
        assert!(marks.refresh(&store).unwrap());
        let told: serde_json::Value = serde_json::from_str(&marks.message()).unwrap();
        assert_eq!(told, json!({"t": "taskmarks", "marks": {}, "counts": {"default": 1}, "waiting": 0, "failed": 0, "lines": []}), "DONE leaves its row, and still counts in its project");
    }

    #[test]
    fn ac39_a_failed_task_says_why_it_failed_never_an_older_moves_why() {
        let store = Store::open(crate::testutil::fresh_dir("marks-older-why").join("kanban.sqlite"));
        let marks = Marks::default();
        let t = store.with(|tx| create(tx, HUMAN, NewTask { title: "a".into(), ..Default::default() }, 1)).unwrap();
        store.with(|tx| { move_to(tx, DISPATCHER, &t.id, "IN PROGRESS", 2)?; ops::log(tx, &t.key, DISPATCHER, "why", "The agent took it.", None, 2).map(drop) }).unwrap();
        store.with(|tx| move_to(tx, DISPATCHER, &t.id, "FAILED", 3)).unwrap();
        marks.refresh(&store).unwrap();
        let line = |m: &Marks| serde_json::from_str::<serde_json::Value>(&m.message()).unwrap()["lines"][0]["words"].clone();
        assert_eq!(line(&marks), json!(format!("{} failed: Dispatcher moved it from IN PROGRESS to FAILED", t.id)), "who moved it, not the start's why");
        store.with(|tx| ops::log(tx, &t.key, DISPATCHER, "why", "No result from the agent within an hour.", None, 3).map(drop)).unwrap();
        marks.refresh(&store).unwrap();
        assert_eq!(line(&marks), json!(format!("{} failed: No result from the agent within an hour.", t.id)), "what was said with its move there");
    }

    #[test]
    fn ac117_kanban_counts_cards_waiting_and_failed_apart_a_subtask_on_its_own() {
        let store = Store::open(crate::testutil::fresh_dir("marks-cards").join("kanban.sqlite"));
        let marks = Marks::default();
        let task = |tx: &Transaction, title: &str| create(tx, HUMAN, NewTask { title: title.into(), ..Default::default() }, 1);
        let counts = |m: &Marks| {
            let told: Value = serde_json::from_str(&m.message()).unwrap();
            (told["waiting"].clone(), told["failed"].clone())
        };
        let kids = store.with(|tx| {
            let (main, sub, other, alone) = (task(tx, "main")?, task(tx, "sub")?, task(tx, "other sub")?, task(tx, "alone")?);
            crate::tasks::family::set_parent(tx, HUMAN, &sub.id, Some(&main.id), 1)?;
            crate::tasks::family::set_parent(tx, HUMAN, &other.id, Some(&main.id), 1)?;
            for (t, to) in [(&main, "FAILED"), (&sub, "FAILED"), (&other, "WAIT FOR HUMAN"), (&alone, "WAIT FOR HUMAN")] {
                move_to(tx, DISPATCHER, &t.id, to, 2)?;
            }
            Ok([sub.id, other.id])
        }).unwrap();
        marks.refresh(&store).unwrap();
        assert_eq!(counts(&marks), (json!(2), json!(1)), "a subtask is a card of its own; its main task, with it open, stands in TODO");
        assert_eq!(lines(&marks).1.as_array().unwrap().len(), 4, "every one of them still has its line");
        store.with(|tx| kids.iter().try_for_each(|id| move_to(tx, DISPATCHER, id, "DONE", 3).map(drop))).unwrap();
        marks.refresh(&store).unwrap();
        assert_eq!(counts(&marks), (json!(1), json!(1)), "none open, the main task is a FAILED card again");
    }

    #[test]
    fn ac294_a_task_failed_unanswered_says_so_in_its_line() {
        let store = Store::open(crate::testutil::fresh_dir("marks-unanswered").join("kanban.sqlite"));
        let marks = Marks::default();
        let t = store.with(|tx| {
            let t = create(tx, HUMAN, NewTask { title: "asked".into(), ..Default::default() }, 1)?;
            move_to(tx, DISPATCHER, &t.id, "WAIT FOR HUMAN", 2)?;
            crate::dispatcher::unanswered::due(tx, 2 + crate::dispatcher::unanswered::AFTER)?;
            Ok(t)
        }).unwrap();
        marks.refresh(&store).unwrap();
        assert_eq!(lines(&marks).1[0]["words"], format!("{} failed: No answer in 24 hours.", t.id));
    }

    #[test]
    fn ac113_a_store_that_fails_keeps_the_last_numbers() {
        let marks = Marks::default();
        marks.held.lock().counts.insert("api".into(), 3);
        assert!(marks.refresh(&Store::absent()).is_err(), "said, so its caller tries again (D16)");
        assert_eq!(marks.held.lock().counts["api"], 3);
    }
}
