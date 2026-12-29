// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-240: what the Supervisor decides without its owner, because no answer would change nothing. `put` keeps it at
//! once, in words and keys a newcomer reads once; the Supervisor screen lists it, and a key pressed there makes the
//! other choice. Nothing here waits on the board: only a stuck task handed over (AC-213) and a design's sign-off
//! (AC-251) ask there.

pub(super) mod api;
pub(crate) mod old;
pub(super) mod plain;
pub(super) mod words;

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};

use crate::tasks::{choices, ops::{self, rows, sql}};

use super::{config_changes, decisions, signals};

/// How many entries one reading of the screen lists.
const PAGE: usize = 50;

/// What a decision taken is about: each has its writer in `words`, and its presses, if any, in `press`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    /// A change of the settings only the owner makes, or an engine request with no project chosen for it (AC-253).
    Change,
    /// An action of a rule whose breaker is open (AC-247).
    Paused,
    /// A charter review date that passed.
    Charter,
    /// Sessions over their drift threshold.
    Drift,
    /// A round's choice on a register problem.
    Choice,
}

impl Kind {
    pub const ALL: [Self; 5] = [Self::Change, Self::Paused, Self::Charter, Self::Drift, Self::Choice];

    fn name(self) -> &'static str {
        match self {
            Self::Change => "change", Self::Paused => "paused", Self::Charter => "charter", Self::Drift => "drift", Self::Choice => "choice",
        }
    }

    fn named(name: &str) -> Result<Self, String> {
        Self::ALL.into_iter().find(|kind| kind.name() == name).ok_or_else(|| "A decision of a newer terminum.".into())
    }
}

/// What one key does: terminumd's own press, a place to open, or words to copy.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Act { Press, Open(String), Copy(String) }

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Key {
    pub id: String,
    pub label: String,
    /// What happens after it, in a sentence.
    pub next: String,
    pub act: Act,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recommended: bool,
}

impl Key {
    pub fn new(id: &str, label: &str, next: &str, act: Act) -> Self {
        Self { id: id.into(), label: label.into(), next: next.into(), act, recommended: false }
    }
}

/// The words of a decision taken: Markdown but its title.
#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Card {
    pub title: String,
    pub happened: String,
    /// What was decided, and what that means if the owner does nothing.
    pub decided: String,
    pub keys: Vec<Key>,
}

/// Keeps a decision, once for a `source` of its `kind`.
pub(super) fn put(tx: &Transaction, project: &str, kind: Kind, source: &str, card: &Card, at: i64) -> Result<(), String> {
    tx.execute("INSERT INTO supervisor_taken (project, kind, source, at, card) VALUES (?1, ?2, ?3, ?4, ?5)
        ON CONFLICT (project, kind, source) DO NOTHING", (project, kind.name(), source, at, signals::encode(card)?)).map(drop).map_err(sql)
}

pub(super) fn has(tx: &Transaction, project: &str, kind: Kind, source: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_taken WHERE project = ?1 AND kind = ?2 AND source = ?3)",
        (project, kind.name(), source), |r| r.get(0)).map_err(sql)
}

/// The sources of a kind's entries: every one, or only those the owner chose nothing on.
pub(super) fn sources(tx: &Transaction, project: &str, kind: Kind, open: bool) -> Result<Vec<String>, String> {
    rows(tx, "SELECT source FROM supervisor_taken WHERE project = ?1 AND kind = ?2 AND (chosen_at IS NULL OR NOT ?3) ORDER BY id",
        (project, kind.name(), open), |r| r.get(0))
}

/// Takes an entry nobody chose on off the list: a newer one says the same and more.
pub(super) fn replaced(tx: &Transaction, project: &str, kind: Kind, source: &str) -> Result<(), String> {
    tx.execute("DELETE FROM supervisor_taken WHERE project = ?1 AND kind = ?2 AND source = ?3 AND chosen_at IS NULL",
        (project, kind.name(), source)).map(drop).map_err(sql)
}

#[derive(Debug, Serialize)]
pub(super) struct Entry {
    pub id: i64,
    pub at: i64,
    #[serde(flatten)]
    pub card: Card,
    /// The key the owner pressed, by its words.
    pub chosen: Option<String>,
    pub chosen_at: Option<i64>,
    /// What came of it.
    pub came: Option<String>,
    /// Why its keys that press, or that lead to a paused check, are gone.
    pub gone: Option<String>,
}

#[derive(Debug, Serialize)]
pub(super) struct Page {
    pub entries: Vec<Entry>,
    pub next: Option<i64>,
}

/// The project's decisions taken, newest first, from below `before`.
pub(super) fn page(tx: &Transaction, project: &str, before: Option<i64>, at: i64) -> Result<Page, String> {
    let mut found = rows(tx, "SELECT kind, source, id, at, card, chosen, chosen_at, came FROM supervisor_taken
        WHERE project = ?1 AND id < ?2 ORDER BY id DESC LIMIT ?3", (project, before.unwrap_or(i64::MAX), PAGE as i64 + 1),
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, Entry { id: r.get(2)?, at: r.get(3)?, card: signals::decode(r, 4)?,
            chosen: r.get(5)?, chosen_at: r.get(6)?, came: r.get(7)?, gone: None })))?;
    let more = found.len() > PAGE;
    found.truncate(PAGE);
    let entries = found.into_iter().map(|(kind, source, mut entry)| {
        if entry.chosen_at.is_some() {
            entry.card.keys.clear();
        } else {
            entry.gone = still(tx, project, Kind::named(&kind)?, &source, at)?.err();
            if entry.gone.is_some() { entry.card.keys.retain(|key| key.act != Act::Press && key.id != words::BREAKER); }
        }
        Ok(entry)
    }).collect::<Result<Vec<_>, String>>()?;
    Ok(Page { next: entries.last().filter(|_| more).map(|entry| entry.id), entries })
}

/// Whether a press on this entry still fits; else why not, in the owner's words.
fn still(tx: &Transaction, project: &str, kind: Kind, source: &str, at: i64) -> Result<Result<(), String>, String> {
    let id = || source.parse().map_err(|_| "This decision's record is unreadable.".to_string());
    match kind {
        Kind::Change => config_changes::still(tx, project, id()?, at),
        Kind::Choice => decisions::still(tx, project, id()?, at),
        Kind::Paused => {
            let breaker = source.split(':').next().unwrap_or_default();
            let open: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_breakers WHERE id = ?1 AND closed_at IS NULL)", [breaker], |r| r.get(0)).map_err(sql)?;
            Ok(if open { Ok(()) } else { Err("The check acts by itself again.".into()) })
        }
        Kind::Charter | Kind::Drift => Ok(Ok(())),
    }
}

/// What a press did: words for the entry, and the task it went to with the comment its session hears of.
#[derive(Debug, Default)]
pub(super) struct Done {
    pub came: String,
    pub task: Option<ops::Task>,
    pub comment: Option<String>,
}

/// The owner's press of key `key` on entry `id`: carried out in `tx`, kept on the entry. The same press again does nothing.
pub(super) fn press(tx: &Transaction, project: &str, id: i64, key: &str, at: i64) -> Result<Option<Done>, String> {
    let (kind, source, card, chosen) = tx.query_row("SELECT kind, source, card, chosen FROM supervisor_taken WHERE project = ?1 AND id = ?2",
        (project, id), |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, signals::decode::<Card>(r, 2)?, r.get::<_, Option<String>>(3)?)))
        .optional().map_err(sql)?.ok_or("That decision is no longer listed: a newer one replaced it.")?;
    let key = card.keys.iter().find(|k| k.id == key && k.act == Act::Press).ok_or("That decision has no such key.")?;
    if let Some(chosen) = chosen {
        return if chosen == key.label { Ok(None) } else { Err(format!("You already chose “{chosen}” here.")) };
    }
    let kind = Kind::named(&kind)?;
    still(tx, project, kind, &source, at)??;
    let source: i64 = source.parse().map_err(|_| "This decision's record is unreadable.")?;
    let done = match kind {
        Kind::Change => config_changes::choose(tx, project, source, at)?,
        Kind::Choice => decisions::choose(tx, project, source, &key.id, at)?,
        Kind::Paused | Kind::Charter | Kind::Drift => return Err("That decision has no such key.".into()),
    };
    tx.execute("UPDATE supervisor_taken SET chosen = ?2, chosen_at = ?3, pressed = 1, came = ?4, task = ?5 WHERE id = ?1",
        (id, &key.label, at, &done.came, done.task.as_ref().map(|task| &task.key))).map_err(sql)?;
    Ok(Some(done))
}

#[derive(Debug, Serialize)]
pub(super) struct Waiting { pub task: String, pub title: String }

/// The project's tasks that wait on a question the Supervisor asked: a stuck one handed over, a design's sign-off.
pub(super) fn waiting(tx: &Transaction, project: &str) -> Result<Vec<Waiting>, String> {
    let asked = rows(tx, "SELECT t.slug FROM tasks t WHERE t.project = ?1 AND t.status = 'WAIT FOR HUMAN' AND t.archived_at IS NULL
        AND (SELECT q.author FROM events q WHERE q.task = t.id AND q.kind = 'comment' AND json_extract(q.data, '$.questions') IS NOT NULL
            ORDER BY q.rowid DESC LIMIT 1) = ?2 ORDER BY t.number",
        (project, crate::roles::supervisor::user(project)), |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for id in asked {
        let task = ops::get(tx, &id)?;
        if choices::waiting(tx, &task)?.is_some() { out.push(Waiting { task: task.id, title: task.title }); }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "taken/tests.rs"]
mod tests;
