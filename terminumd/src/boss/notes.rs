// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A Boss's working state (`terminum-boss.md` AC-320): what it notes for its later chapters, in every brief until it
//! removes it. At most 2,000 words stand; the oldest leave first, and the call that pushed them out says which.

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::{constitution::words, journal};
use crate::app::Shared;
use crate::roles::opt;
use crate::tasks::api::store;
use crate::tasks::cron::{stamp, unix};
use crate::tasks::ops::{self, sql};

const WORDS_MOST: usize = 2000;
const DUE_IS: &str = "is a time to come, \"18:00\" or \"2026-12-30 09:00\", by terminum's clock";

/// `due`, the argument `field`, as unix seconds: a day and a time, or a time alone, the next one there is.
pub(super) fn due_at(field: &str, due: &str, now: i64) -> Result<i64, String> {
    let refused = || format!("{field} {DUE_IS}, now {}.", stamp(now));
    let due = due.trim();
    // a day or a time this clock does not have ("2026-02-31", the hour summer time skips) reads as another
    let read = |day: &str, time: &str| unix(&format!("{day} {time}")).filter(|at| stamp(*at) == format!("{day} {time:0>5}") && *at > now);
    let day = |at: i64| stamp(at).chars().take(10).collect::<String>();
    match due.split_once(' ') {
        Some((day, time)) => read(day, time.trim()),
        // a day of summer time's change has 23 or 25 hours: tomorrow is counted from noon
        None => read(&day(now), due).or_else(|| read(&day(unix(&format!("{} 12:00", day(now)))? + 86400), due)),
    }.ok_or_else(refused)
}

struct Note {
    id: i64,
    text: String,
    due: Option<i64>,
    at: i64,
}

fn all(tx: &Transaction, project: &str) -> Result<Vec<Note>, String> {
    ops::rows(tx, "SELECT id, text, due, at FROM boss_notes WHERE project = ?1 ORDER BY id", [project], |r| Ok(Note { id: r.get(0)?, text: r.get(1)?, due: r.get(2)?, at: r.get(3)? }))
}

/// The working state for a brief, the oldest note first.
pub(super) fn list(tx: &Transaction, project: &str) -> Result<Vec<Value>, String> {
    Ok(all(tx, project)?.into_iter().map(|n| {
        let mut note = json!({"id": n.id.to_string(), "text": n.text, "at": stamp(n.at)});
        if let Some(due) = n.due { note["due"] = json!(stamp(due)); }
        note
    }).collect())
}

/// The notes past their `due` at `now`, the longest first: each its ID, its words, its `due`.
pub(super) fn due(tx: &Transaction, project: &str, now: i64) -> Result<Vec<(i64, String, i64)>, String> {
    let mut past: Vec<(i64, String, i64)> = all(tx, project)?.into_iter().filter_map(|n| Some((n.id, n.text, n.due.filter(|due| *due <= now)?))).collect();
    past.sort_by_key(|n| n.2);
    Ok(past)
}

/// Keeps a note: what the call answers, which is what its row of the journal says.
fn keep(tx: &Transaction, project: &str, text: &str, due: Option<&str>, now: i64) -> Result<String, String> {
    let text = crate::plans::rules::clean(text);
    if text.is_empty() {
        return Err("text is required: the note's words.".into());
    }
    if words(&text) > WORDS_MOST {
        return Err(format!("A note of {} words: your working state holds {WORDS_MOST} in all.", words(&text)));
    }
    let due = due.map(|d| due_at("due", d, now)).transpose()?;
    tx.execute("INSERT INTO boss_notes (project, text, due, at) VALUES (?1, ?2, ?3, ?4)", (project, &text, due, now)).map_err(sql)?;
    let id = tx.last_insert_rowid();
    let (mut stands, mut gone) = (0, Vec::new());
    for old in all(tx, project)?.into_iter().rev() {
        stands += words(&old.text);
        if stands > WORDS_MOST {
            tx.execute("DELETE FROM boss_notes WHERE id = ?1", [old.id]).map_err(sql)?;
            gone.push(old.id.to_string());
        }
    }
    gone.reverse();
    let due = due.map_or_else(String::new, |at| format!(", due {}", stamp(at)));
    let left = if gone.is_empty() { String::new() } else {
        format!(" Your working state holds {WORDS_MOST} words: the oldest left it, {} in all: {}.", gone.len(), gone.join(", "))
    };
    Ok(format!("Kept as note {id}{due}.{left}"))
}

/// Removes the note `id` (as `list` names it).
fn remove(tx: &Transaction, project: &str, id: &str) -> Result<String, String> {
    let n: i64 = id.trim().parse().map_err(|_| "remove is a note's ID, a number: your brief gives it.")?;
    match tx.execute("DELETE FROM boss_notes WHERE id = ?1 AND project = ?2", (n, project)).map_err(sql)? {
        0 => Err(format!("No note {n} stands in your working state.")),
        _ => Ok(format!("Note {n} removed.")),
    }
}

/// note {text, due} and note {remove}: a change of the working state, and the end of its `row` of the journal (AC-321).
pub(crate) async fn note(app: &Shared, project: &str, args: &Value, row: Option<i64>) -> Result<String, String> {
    let (project, args) = (project.to_string(), args.clone());
    store(app, move |tx| {
        let now = ops::now();
        let said = match opt(&args, "remove") {
            Some(id) => remove(tx, &project, id)?,
            None => keep(tx, &project, &crate::sent::redact(opt(&args, "text").unwrap_or("")), opt(&args, "due"), now)?,
        };
        if let Some(row) = row {
            journal::done(tx, row, &said, None, now)?;
        }
        Ok(said)
    }).await
}

#[cfg(test)]
#[path = "notes_tests.rs"]
mod tests;
