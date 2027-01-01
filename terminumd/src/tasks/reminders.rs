// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A manual check (AC-285, AC-294) has no deadline. The human can keep an earlier timed-out
//! question as a check. Only an explicit closes mark permits automatic recovery.

use rusqlite::{OptionalExtension, Transaction};
use serde_json::json;

use super::{choices, comments, ops::{self, sql, Task}, store::DISPATCHER};

pub(crate) const CHECK: &str = "This is a manual check. Check the result and use Accept and close.";

pub(crate) fn runnable(tx: &Transaction, tasks: &[Task]) -> Result<(), String> {
    for t in tasks {
        if let Some(q) = choices::waiting(tx, t)? && choices::closes(tx, &q)? {
            return Err(format!("{}: {CHECK}", t.id));
        }
    }
    Ok(())
}

/// Only the timeout of this question, with no later move, project change or answer. An answer
/// kept for a session that did not take it in a day has a different reason and must stay put.
fn timed_out() -> String {
    format!("FROM tasks t
    JOIN events m ON m.rowid = (SELECT max(rowid) FROM events WHERE task = t.id AND kind = 'move')
    JOIN events q ON q.rowid = ({latest})
    WHERE t.status = 'FAILED' AND t.archived_at IS NULL AND m.author = ?1
    AND json_extract(m.data, '$.from') = 'WAIT FOR HUMAN' AND json_extract(m.data, '$.cause') = 'unanswered'
    AND q.text IS NOT NULL AND {free} AND q.rowid < m.rowid AND NOT EXISTS (SELECT 1 FROM events n WHERE n.task = t.id AND n.rowid > q.rowid AND n.rowid <> m.rowid
        AND ({ends} OR {kept}))", latest = comments::latest_question("t.id"), ends = choices::ENDS,
        kept = crate::dispatcher::answer::kept::ended("n"), free = crate::dispatcher::answer::kept::unanswered("t"))
}

pub(crate) fn expired(tx: &Transaction, t: &Task) -> Result<Option<String>, String> {
    tx.query_row(&format!("SELECT q.id {} AND t.id = ?2 AND EXISTS (SELECT 1 FROM users WHERE id = q.author AND kind = 'agent')", timed_out()),
        (DISPATCHER, &t.key), |r| r.get(0)).optional().map_err(sql)
}

/// Give the reminder its own question ID so a stale press on the old question cannot answer it.
/// Dispatcher quotes the old question as data, never as a human comment.
pub(crate) fn restore(tx: &Transaction, t: &Task, text: &str) -> Result<(), String> {
    comments::wait_for_owner(tx, DISPATCHER, t, text, &json!({"closes": "yes"}), ops::now()).map(drop)
}

pub(crate) fn original(tx: &Transaction, t: &Task, question: &str) -> Result<String, String> {
    if expired(tx, t)?.as_deref() != Some(question) {
        return Err("That question can no longer become a reminder.".into());
    }
    if crate::dispatcher::runs::holding(tx, &t.key)?.is_some() {
        return Err("This task already has a run.".into());
    }
    tx.query_row("SELECT text FROM events WHERE id = ?1", [question], |r| r.get(0)).map_err(sql)
}

/// A check that timed out on an older board returns once, in the store's opening transaction.
pub(super) fn restore_checks(tx: &Transaction) -> Result<(), String> {
    let checks: Vec<(String, String)> = ops::rows(tx, &format!("SELECT t.slug, q.text {} AND json_extract(q.data, '$.question.closes') = 1", timed_out()),
        [DISPATCHER], |r| Ok((r.get(0)?, r.get(1)?)))?;
    for (id, text) in checks {
        let t = ops::get(tx, &id)?;
        if crate::dispatcher::runs::holding(tx, &t.key)?.is_none() {
            restore(tx, &t, &text)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::{closeout::ASKED, failure::{self, Cause}, ops::NewTask, store::{HUMAN, Store}, users};

    #[test]
    fn ac294_only_a_timed_out_check_returns_at_open_once_with_the_same_steps() {
        let path = crate::testutil::fresh_dir("reminder-upgrade").join("kanban.sqlite");
        let (check, plain, archived, other, queued) = Store::open(path.clone()).with(|tx| {
            let agent = users::pool_user(tx, "test", "Agent")?;
            let make = |title: &str, args, cause| -> Result<String, String> {
                let t = ops::create(tx, HUMAN, NewTask { title: title.into(), ..Default::default() }, 1)?;
                comments::wait_for_owner(tx, &agent, &t, ASKED, &args, 2)?;
                failure::fail(tx, DISPATCHER, &t.id, cause, "Timed out", 3)?;
                Ok(t.id)
            };
            let marked = json!({"closes": "yes"});
            let queued = make("queued", marked.clone(), Cause::Unanswered)?;
            tx.execute("INSERT INTO agents (id, project, name, kind, command, color, at_once) VALUES ('a', 'default', 'Agent', 'claude', 'claude', 0, 1)", []).map_err(sql)?;
            crate::dispatcher::waits::add(tx, &ops::get(tx, &queued)?, "a", "default", &json!({}), 4)?;
            let archived = make("archived", marked.clone(), Cause::Unanswered)?;
            ops::archive(tx, HUMAN, &archived, true, 4)?;
            Ok((make("check", marked.clone(), Cause::Unanswered)?, make("plain", json!({}), Cause::Unanswered)?,
                archived, make("other", marked, Cause::Interrupted)?, queued))
        }).unwrap();
        for _ in 0..2 {
            Store::open(path.clone()).with(|tx| {
                let t = ops::get(tx, &check)?;
                let q = choices::waiting(tx, &t)?.expect("check restored");
                assert!(choices::closes(tx, &q)?);
                let h = ops::history(tx, &check)?;
                assert_eq!(h.as_array().unwrap().iter().filter(|e| e["text"] == ASKED).count(), 2, "original plus one reminder");
                assert!(crate::dispatcher::waits::of_task(tx, &ops::get(tx, &queued)?.key)?.is_some());
                for id in [&plain, &archived, &other, &queued] {
                    assert_eq!(ops::get(tx, id)?.status, "FAILED");
                }
                let t = ops::get(tx, &plain)?;
                assert!(expired(tx, &t)?.is_some());
                assert!(runnable(tx, &[t, ops::get(tx, &check)?]).is_err());
                Ok(())
            }).unwrap();
        }
    }
}
