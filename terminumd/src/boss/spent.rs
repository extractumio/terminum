// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The tokens a project's Boss spends (`terminum-boss.md` AC-329): its hooks report what its conversation took so far, as a
//! run's do (`terminum-dispatcher.md` AC-129), and the store keeps what grew, counted once.

use rusqlite::Transaction;
use serde_json::Value;

use crate::app::Shared;
use crate::dispatcher::usage::{self, Totals, TOTALS};
use crate::tasks::api::store;
use crate::tasks::ops::{self, sql};

/// A report of what the conversation in pane `key` took: whether the pane is a Boss's seat, whose tokens are kept here.
pub(crate) fn heard(app: &Shared, key: &str, ev: &Value) -> bool {
    let Some(project) = app.boss.seat_of(key) else { return false };
    let conversation = ev["session"].as_str().filter(|id| !id.is_empty() && id.len() <= 100).map(str::to_string);
    if let (Some(total), Some(conversation)) = (Totals::of(&ev["tokens"]), conversation) {
        let app = app.clone();
        tokio::spawn(async move {
            if let Err(error) = store(&app, move |tx| grew(tx, &project, &conversation, total, ops::now())).await {
                tracing::warn!(event = "boss.spent", %error);
            }
        });
    }
    true
}

/// `conversation` of `project`'s Boss took `total` so far: what is not kept yet is. A total under what is kept is an older
/// reading come late.
pub(super) fn grew(tx: &Transaction, project: &str, conversation: &str, total: Totals, at: i64) -> Result<(), String> {
    let kept = TOTALS.split(", ").map(|c| format!("coalesce(sum({c}), 0)")).collect::<Vec<_>>().join(", ");
    let seen = tx.query_row(&format!("SELECT {kept} FROM boss_usage WHERE conversation = ?1"), [conversation], |r| usage::totals_at(r, 0)).map_err(sql)?;
    if seen == total || usage::fell(seen, total) {
        return Ok(());
    }
    let d = usage::grown(seen, total);
    tx.execute(&format!("INSERT INTO boss_usage (project, conversation, at, {TOTALS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"),
        (project, conversation, at, d.input, d.output, d.cache_write, d.cache_write_1h, d.cache_read)).map(drop).map_err(sql)
}
