// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A Boss's constitution (`terminum-boss.md` AC-320): five parts of the owner's text, kept in the store and changed by a
//! signed-in page alone; no tool writes it. A part the owner has not written reads as terminum's own text (texts.rs),
//! the goals as the project's charter where the owner saved one.

use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use rusqlite::{OptionalExtension, Transaction};
use serde::Deserialize;
use serde_json::{json, Value};

use super::texts;
use crate::app::Shared;
use crate::tasks::api::{answer, store};
use crate::tasks::ops::{self, sql};

/// The most the five parts hold together.
const WORDS_MOST: usize = 6000;
/// This many characters count as a word at least: a text with no spaces is bounded too.
const WORD: usize = 12;

const GOALS: &str = "goals";
const RULES: &str = "rules";
/// The parts in their order: the key each is kept by, its heading, terminum's own text.
const PARTS: [(&str, &str, &str); 5] = [
    ("persona", "Persona and tone", texts::PERSONA),
    (GOALS, "Goals and nevers", texts::GOALS),
    ("owners", "What stays the owner's", texts::OWNERS),
    (RULES, "Standing rules", texts::RULES),
    ("works", "How the owner works", texts::WORKS),
];

pub(super) fn routes() -> Router<Shared> {
    Router::new().route("/api/task-projects/{id}/boss/constitution", get(shown).put(set))
}

/// How many words `text` counts for a limit.
pub(super) fn words(text: &str) -> usize {
    text.split_whitespace().count().max(text.chars().count().div_ceil(WORD))
}

struct Kept {
    /// the parts the owner wrote, by key
    parts: BTreeMap<String, String>,
    rev: i64,
}

fn kept(tx: &Transaction, project: &str) -> Result<Kept, String> {
    let row: Option<(String, i64)> = tx.query_row("SELECT parts, rev FROM boss_constitutions WHERE project = ?1", [project], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
    let Some((parts, rev)) = row else { return Ok(Kept { parts: BTreeMap::new(), rev: 0 }) };
    let parts = serde_json::from_str(&parts).map_err(|e| format!("The constitution's row cannot be read: {e}"))?;
    Ok(Kept { parts, rev })
}

/// Terminum's text of part `key` in `project`.
fn own(tx: &Transaction, project: &str, key: &str, text: &str) -> Result<String, String> {
    let charter = if key == GOALS { crate::supervisor::owners_charter(tx, project)? } else { None };
    let Some(charter) = charter else { return Ok(text.into()) };
    let mut said = Vec::new();
    if !charter.mission.trim().is_empty() {
        said.push(format!("Mission: {}", charter.mission.trim()));
    }
    if !charter.priorities.is_empty() {
        said.push(format!("Priorities, the first before the next:\n{}", charter.priorities.iter().zip(1..).map(|(p, n)| format!("{n}. {p}")).collect::<Vec<_>>().join("\n")));
    }
    if !charter.never.is_empty() {
        said.push(format!("Never:\n{}", charter.never.iter().map(|n| format!("- {n}")).collect::<Vec<_>>().join("\n")));
    }
    // as the tab shows it and the brief gives it: the same words, no secret of the charter's among them
    Ok(crate::sent::redact(&said.join("\n\n")))
}

/// The five parts as they stand: key, heading, text, and whether the owner wrote it.
fn parts(tx: &Transaction, project: &str, kept: &Kept) -> Result<Vec<(&'static str, &'static str, String, bool)>, String> {
    PARTS.iter().map(|(key, title, text)| match kept.parts.get(*key) {
        Some(written) => Ok((*key, *title, written.clone(), true)),
        None => Ok((*key, *title, own(tx, project, key, text)?, false)),
    }).collect()
}

/// The whole of it for a brief: each part under its heading, as it was written.
pub(super) fn whole(tx: &Transaction, project: &str) -> Result<String, String> {
    Ok(parts(tx, project, &kept(tx, project)?)?.iter().map(|(_, title, text, _)| format!("# {title}\n\n{text}")).collect::<Vec<_>>().join("\n\n"))
}

/// The Standing rules as they stand, which an answer in the owner's place names a line of (AC-326).
pub(super) fn rules(tx: &Transaction, project: &str) -> Result<String, String> {
    Ok(parts(tx, project, &kept(tx, project)?)?.into_iter().find(|part| part.0 == RULES).map(|part| part.2).unwrap_or_default())
}

fn view(tx: &Transaction, project: &str) -> Result<Value, String> {
    ops::check_project(tx, project)?;
    let kept = kept(tx, project)?;
    let parts = parts(tx, project, &kept)?;
    Ok(json!({
        "rev": kept.rev, "words": parts.iter().map(|p| words(&p.2)).sum::<usize>(), "most": WORDS_MOST,
        "parts": parts.iter().map(|(key, title, text, written)| json!({"key": key, "title": title, "text": text, "written": written})).collect::<Vec<_>>(),
    }))
}

/// What the tab saves: the parts the owner changed in it, made on `rev`; one left empty goes back to terminum's text.
#[derive(Deserialize)]
struct Change {
    rev: i64,
    parts: BTreeMap<String, String>,
}

/// What of `text` reads as a secret, its value left out: the first such line.
fn secret(text: &str) -> Option<String> {
    let safe = crate::sent::redact(text);
    (safe != text).then(|| safe.lines().zip(text.lines()).find(|(safe, line)| safe != line).map_or("", |(safe, _)| safe.trim()).chars().take(80).collect())
}

/// The owner's save. The Boss's model reads every word as it is written: a text with a secret in it is not taken.
fn save(tx: &Transaction, project: &str, to: Change) -> Result<(), String> {
    super::seat::refused(tx, project)?;
    let was = kept(tx, project)?;
    if was.rev != to.rev {
        return Err("The constitution was saved in another window meanwhile. What you typed is still here: read the other parts, then save again.".into());
    }
    let mut now = was;
    for (key, text) in to.parts {
        let (key, title, _) = PARTS.iter().find(|p| p.0 == key).ok_or_else(|| format!("The constitution has no part {key:?}."))?;
        if let Some(line) = secret(&text) {
            return Err(format!("{title} seems to hold a secret, which the Boss's model would read: \"{line}\". Leave it out, or put it in other words."));
        }
        if text.trim().is_empty() {
            now.parts.remove(*key);
        } else {
            now.parts.insert(key.to_string(), text);
        }
    }
    let count: usize = parts(tx, project, &now)?.iter().map(|p| words(&p.2)).sum();
    if count > WORDS_MOST {
        return Err(format!("The constitution holds {count} words: at most {WORDS_MOST} are kept."));
    }
    tx.execute("INSERT INTO boss_constitutions (project, parts, rev) VALUES (?1, ?2, 1)
        ON CONFLICT (project) DO UPDATE SET parts = excluded.parts, rev = rev + 1", (project, json!(now.parts).to_string())).map(drop).map_err(sql)
}

async fn shown(State(app): State<Shared>, Path(project): Path<String>) -> Response {
    answer(store(&app, move |tx| view(tx, &project)).await)
}

async fn set(State(app): State<Shared>, Path(project): Path<String>, Json(change): Json<Change>) -> Response {
    answer(store(&app, move |tx| { save(tx, &project, change)?; view(tx, &project) }).await)
}

#[cfg(test)]
#[path = "constitution_tests.rs"]
mod tests;
