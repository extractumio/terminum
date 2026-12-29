// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-240: the questions an older terminum kept, most as cards that waited for the owner. The store's change lists
//! each without words (schema85.sql); this, in the opening transaction, writes them, keeps what the owner answered,
//! closes a card nobody worked on, and drops the tables they came from. Done once: a listed question has its words
//! afterwards.

use rusqlite::{OptionalExtension, Transaction};

use crate::supervisor::{breakers, config_changes, decisions, problem_text::task_link, signals};
use crate::tasks::{ops::{self, Task, rows, sql}, store::{DISPATCHER, HUMAN}};

use super::{Card, Kind, words::{self, Drifting}};

pub(crate) fn cards(tx: &Transaction) -> Result<(), String> {
    let found = rows(tx, "SELECT k.id, k.project, k.kind, k.source, k.at, t.slug FROM supervisor_taken k LEFT JOIN tasks t ON t.id = k.task
        WHERE k.card IS NULL ORDER BY k.id", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?,
            r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, Option<String>>(5)?)))?;
    for (id, project, kind, source, at, slug) in found {
        // what it was about may be gone: the start goes on, the entry saying so
        let card = words(tx, &project, Kind::named(&kind)?, &source, at).unwrap_or_else(|_| Card {
            title: "An older question of the Supervisor".into(),
            happened: "terminum no longer keeps what this question was about.".into(),
            decided: "Nothing was changed.".into(), keys: Vec::new() });
        tx.execute("UPDATE supervisor_taken SET card = ?2 WHERE id = ?1", (id, signals::encode(&card)?)).map_err(sql)?;
        let Some(task) = slug.map(|slug| ops::get(tx, &slug)).transpose()? else { continue };
        if let Some((chosen, at)) = answered(tx, &task)? {
            tx.execute("UPDATE supervisor_taken SET chosen = ?2, chosen_at = ?3, came = ?4 WHERE id = ?1",
                (id, chosen, at, format!("Said on its card, {}.", task_link(&task.id)))).map_err(sql)?;
        }
        close(tx, &project, &task)?;
    }
    // each of their rows is listed by now
    tx.execute_batch("DROP TABLE IF EXISTS supervisor_breaker_cards; DROP TABLE IF EXISTS supervisor_charter_questions;
        DROP TABLE IF EXISTS supervisor_drift_questions;").map_err(sql)
}

fn words(tx: &Transaction, project: &str, kind: Kind, source: &str, at: i64) -> Result<Card, String> {
    const UNREADABLE: &str = "This question's record is unreadable.";
    let id = || source.parse::<i64>().map_err(|_| UNREADABLE.to_string());
    match kind {
        Kind::Change => config_changes::card(tx, project, id()?),
        Kind::Choice => decisions::card(tx, project, id()?, at),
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

/// What the owner said to the card's newest question, and when: an option by its words, their own words, or the card
/// put away without any.
fn answered(tx: &Transaction, task: &Task) -> Result<Option<(String, i64)>, String> {
    let said = tx.query_row("WITH q AS (SELECT rowid AS n, data FROM events WHERE task = ?1 AND json_extract(data, '$.questions') = 1 ORDER BY rowid DESC LIMIT 1)
        SELECT e.text, e.at, (SELECT json_extract(o.value, '$.label') FROM q, json_each(q.data, '$.question.options') o
            WHERE json_extract(o.value, '$.id') = json_extract(e.data, '$.choice.option'))
        FROM events e, q WHERE e.task = ?1 AND e.author = ?2 AND e.kind = 'comment' AND e.rowid > q.n ORDER BY e.rowid DESC LIMIT 1", (&task.key, HUMAN),
        |r| Ok((r.get::<_, Option<String>>(2)?.or(r.get::<_, Option<String>>(0)?).unwrap_or_default(), r.get(1)?))).optional().map_err(sql)?;
    Ok(match said {
        Some((words, at)) => Some((crate::inputs::text::cut(&words, 240).to_string(), at)),
        None if task.status != "WAIT FOR HUMAN" || task.archived_at.is_some() => Some(("Put away without an answer".into(), task.updated_at)),
        None => None,
    })
}

/// DONE for a card that only asks: it waits, on the Supervisor's own newest question, was never run and has no session.
fn close(tx: &Transaction, project: &str, task: &Task) -> Result<(), String> {
    if task.status != "WAIT FOR HUMAN" || task.archived_at.is_some() || task.session.is_some() { return Ok(()); }
    let only: bool = tx.query_row("SELECT NOT EXISTS (SELECT 1 FROM run_tasks WHERE task = ?1)
        AND (SELECT author FROM events WHERE task = ?1 AND json_extract(data, '$.questions') = 1 ORDER BY rowid DESC LIMIT 1) = ?2",
        (&task.key, crate::roles::supervisor::user(project)), |r| r.get::<_, Option<bool>>(0)).map_err(sql)?.unwrap_or(false);
    if !only { return Ok(()); }
    let why = "nothing waits for an answer to it; it stands on the Supervisor screen, under Decided without you";
    ops::move_marked(tx, DISPATCHER, &task.id, "DONE", Some(("listed", why)), ops::now())
}
