// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What is open as a chapter begins (`terminum-boss.md` AC-325), listed by code from what terminumd holds, never by the
//! Boss's own account of it. A new kind of open thing joins here alone.

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::kept::acts_since;
use crate::boss::{cards, notes, wakes};
use crate::tasks::cron::stamp;
use crate::tasks::ops;

/// The most characters of an owner's prompt that the list quotes: its exchange, by its turn, has more.
const QUOTED: usize = 300;

/// What is open for `project`'s Boss in its `chapter`, `past` its last exchanges with the owner: the owner's prompts whose
/// turn did not end, the notes with a time, the wakes owed, the questions the owner has not answered, the acts whose result
/// is not known.
pub(in crate::boss) fn list(tx: &Transaction, project: &str, chapter: i64, past: &[Value]) -> Result<Vec<Value>, String> {
    let mut all: Vec<Value> = past.iter().filter(|e| e["unfinished"] == true).map(|e| {
        let asked = e["owner"].as_str().unwrap_or_default();
        json!({"owner_asked": crate::inputs::text::cut(asked, QUOTED), "when": e["when"], "turn": e["turn"]})
    }).collect();
    all.extend(notes::list(tx, project)?.into_iter().filter(|n| !n["due"].is_null()).map(|n| json!({"note": n["id"], "text": n["text"], "due": n["due"]})));
    all.extend(wakes::owed(tx, project)?);
    all.extend(cards::of_brief(tx, project, ops::now())?.into_iter().filter(|c| c["answer"].is_null()));
    all.extend(ops::rows(tx, "SELECT what, coalesce(task, session), why, at FROM boss_journal WHERE project = ?1 AND kind = 'act' AND outcome IS NULL AND at >= ?2 ORDER BY id",
        (project, acts_since(tx, project, chapter)?), |r| {
        Ok(json!({"act_with_no_known_result": r.get::<_, String>(0)?, "on": r.get::<_, Option<String>>(1)?, "why": r.get::<_, Option<String>>(2)?, "when": stamp(r.get(3)?)}))
    })?);
    Ok(all)
}
