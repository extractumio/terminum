// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-240: the questions an older terminum kept, most as cards that waited for the owner. The store's change lists
//! each without words (schema85.sql); this, in the opening transaction, writes them, keeps what the owner answered,
//! closes a card that was only a question, and drops the tables they came from, whose standing says it is still to do.
//! What of one card cannot be read costs that card alone: it stays as it is.

use rusqlite::{OptionalExtension, Transaction};

use crate::supervisor::{breakers, config_changes, decisions, problem_text::task_link, signals};
use crate::tasks::{choices, ops::{self, Task, rows, sql}, store::{DISPATCHER, HUMAN}};

use super::{Card, Kind, plain::literally, words::{self, Drifting}};

pub(crate) fn cards(tx: &Transaction) -> Result<(), String> {
    let due: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'supervisor_drift_questions')", [], |r| r.get(0)).map_err(sql)?;
    if !due { return Ok(()); }
    let found = rows(tx, "SELECT id, project, kind, source, at FROM supervisor_taken ORDER BY id", [], |r| Ok((r.get::<_, i64>(0)?,
        r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?)))?;
    for (id, project, kind, source, at) in found {
        // what it was about may be gone: the start goes on, the entry saying so
        let card = words(tx, &project, Kind::named(&kind)?, &source, at).unwrap_or_else(|_| Card {
            title: "An older question of the Supervisor".into(),
            happened: "terminum no longer keeps what this question was about.".into(),
            decided: "Nothing was changed.".into(), keys: Vec::new() });
        tx.execute("UPDATE supervisor_taken SET card = ?2 WHERE id = ?1", (id, signals::encode(&card)?)).map_err(sql)?;
    }
    let cards = rows(tx, "SELECT c.task, t.slug, k.id, k.project FROM supervisor_question_cards c JOIN tasks t ON t.id = c.task JOIN supervisor_taken k ON k.id = c.entry", [],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, String>(3)?)))?;
    for (key, slug, entry, project) in cards {
        tx.execute_batch("SAVEPOINT one_card").map_err(sql)?;
        let only = one(tx, &slug, entry, &project);
        tx.execute_batch(if only.is_ok() { "RELEASE one_card" } else { "ROLLBACK TO one_card; RELEASE one_card" }).map_err(sql)?;
        if let Err(error) = &only { tracing::warn!(event = "supervisor.old_card", entry, %error); }
        if only != Ok(true) { tx.execute("DELETE FROM supervisor_question_cards WHERE task = ?1", [&key]).map_err(sql)?; }
    }
    for project in rows(tx, "SELECT DISTINCT project FROM supervisor_taken WHERE kind = 'change'", [], |r| r.get::<_, String>(0))? {
        config_changes::once(tx, &project)?;
    }
    // each of their rows is listed by now
    tx.execute_batch("DROP TABLE supervisor_breaker_cards; DROP TABLE supervisor_charter_questions; DROP TABLE supervisor_drift_questions;").map_err(sql)
}

/// One card's answer kept on its entry, the card closed when nothing but its question holds it; whether it was only
/// ever a question. One that went to another project is that project's.
fn one(tx: &Transaction, id: &str, entry: i64, project: &str) -> Result<bool, String> {
    let task = ops::get(tx, id)?;
    if task.project != project { return Ok(false); }
    let key = task.key.as_str();
    let asker = crate::roles::supervisor::user(project);
    let Some(question) = asked(tx, key, &asker)? else { return Ok(false) };
    let over = task.status != "WAIT FOR HUMAN" || task.archived_at.is_some();
    match said(tx, key, &question)? {
        Some(Said { chosen: true, words, at }) => answered(tx, entry, &task, &words, at)?,
        Some(Said { words, at, .. }) if over => answered(tx, entry, &task, &words, at)?,
        // words that name none of its options leave the keys to press
        Some(Said { words, .. }) => {
            let note = format!("On its card, {}, you wrote: “{}”.", task_link(&task.id), literally(&crate::plans::rules::clean_with(&words, false)));
            tx.execute("UPDATE supervisor_taken SET came = ?2 WHERE id = ?1", (entry, note)).map_err(sql)?;
        }
        None if over => answered(tx, entry, &task, "Put away without an answer", task.updated_at)?,
        None => {}
    }
    let only: bool = tx.query_row("SELECT NOT EXISTS (SELECT 1 FROM run_tasks WHERE task = ?1)
        AND NOT EXISTS (SELECT 1 FROM events WHERE task = ?1 AND (kind IN ('session', 'project') OR kind = 'edit' AND author <> ?2))", (key, &asker), |r| r.get(0)).map_err(sql)?;
    let only = only && question.last && task.session.is_none();
    if only && choices::waiting(tx, &task)?.as_ref() == Some(&question.event) {
        let why = "nothing waits for an answer to it; it stands on the Supervisor screen, under Decided without you";
        ops::move_marked(tx, DISPATCHER, &task.id, "DONE", Some(("listed", why)), ops::now())?;
    }
    Ok(only)
}

fn answered(tx: &Transaction, entry: i64, task: &Task, words: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE supervisor_taken SET chosen = ?2, chosen_at = ?3, came = ?4 WHERE id = ?1",
        (entry, words, at, format!("Said on its card, {}.", task_link(&task.id)))).map(drop).map_err(sql)
}

fn words(tx: &Transaction, project: &str, kind: Kind, source: &str, at: i64) -> Result<Card, String> {
    const UNREADABLE: &str = "This question's record is unreadable.";
    match kind {
        Kind::Change => config_changes::card(tx, project, source.parse().map_err(|_| UNREADABLE)?)?.ok_or(UNREADABLE.into()),
        Kind::Choice => decisions::card(tx, project, source, at)?.ok_or(UNREADABLE.into()),
        Kind::Charter => {
            let (field, due) = source.split_once(':').ok_or(UNREADABLE)?;
            Ok(words::charter(project, field, due.parse().map_err(|_| UNREADABLE)?))
        }
        Kind::Paused => {
            let (breaker, wanted, fingerprint, target) = breakers::parts(source)?;
            breakers::card(tx, &signals::get(tx, project, fingerprint)?, breaker, wanted, target, "", at)
        }
        Kind::Drift => {
            let said: String = tx.query_row("SELECT question FROM supervisor_drift_questions WHERE project = ?1 AND subjects = ?2",
                (project, source), |r| r.get(0)).map_err(sql)?;
            let measured = said.lines().filter_map(|line| {
                let (session, rest) = line.strip_prefix("- `")?.split_once("` measured ")?;
                let (value, limit) = rest.trim_end_matches('.').split_once(" against a drift threshold of ")?;
                Some(Drifting { session: session.into(), task: None, metric: String::new(), value: value.parse().ok()?, limit: limit.parse().ok()? })
            }).collect::<Vec<_>>();
            if measured.is_empty() { return Err(UNREADABLE.into()); }
            Ok(words::drift(&measured, &[]))
        }
    }
}

/// The Supervisor's newest question on a card; `last`: nobody asked there after it.
struct Question { row: i64, event: String, last: bool }

/// The questions on task ?1. Only a comment's fields are read: an old row of another kind may hold what is no JSON.
const ASKED: &str = "asked AS (SELECT rowid AS n, id, author, data FROM events WHERE task = ?1 AND kind = 'comment' AND json_extract(data, '$.questions') = 1)";

fn asked(tx: &Transaction, key: &str, asker: &str) -> Result<Option<Question>, String> {
    tx.query_row(&format!("WITH {ASKED} SELECT n, id, n = (SELECT max(n) FROM asked) FROM asked WHERE author = ?2 ORDER BY n DESC LIMIT 1"), (key, asker),
        |r| Ok(Question { row: r.get(0)?, event: r.get(1)?, last: r.get(2)? })).optional().map_err(sql)
}

struct Said { chosen: bool, words: String, at: i64 }

/// What the owner said to `question`, before the card's next one: the option chosen for it, by its words, else their own.
fn said(tx: &Transaction, key: &str, question: &Question) -> Result<Option<Said>, String> {
    tx.query_row(&format!("WITH {ASKED} SELECT e.label IS NOT NULL, coalesce(e.label, e.text, ''), e.at FROM (
        SELECT rowid AS n, at, text, CASE WHEN json_extract(data, '$.choice.question') = ?3 THEN
            (SELECT json_extract(o.value, '$.label') FROM asked q, json_each(q.data, '$.question.options') o
             WHERE q.n = ?4 AND json_extract(o.value, '$.id') = json_extract(events.data, '$.choice.option')) END AS label
        FROM events WHERE task = ?1 AND kind = 'comment' AND author = ?2 AND rowid > ?4
            AND rowid < coalesce((SELECT min(n) FROM asked WHERE n > ?4), 9223372036854775807)) e
        ORDER BY e.label IS NULL, e.n DESC LIMIT 1"), (key, HUMAN, &question.event, question.row),
        |r| Ok(Said { chosen: r.get(0)?, words: crate::inputs::text::cut(&r.get::<_, String>(1)?, 240).to_string(), at: r.get(2)? })).optional().map_err(sql)
}
