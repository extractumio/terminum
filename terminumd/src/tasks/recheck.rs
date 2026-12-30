// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a call relies on, judged where it changes something: a call of several steps reads in one transaction and writes
//! in another, and what it was judged by may change between (terminum-boss.md AC-333). The check runs at the start of each
//! of the call's transactions until one of them changed something. And the call's end, kept in the transaction that is its
//! whole act: neither stands without the other (AC-321).

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

use rusqlite::Transaction;

use super::ops::sql;

type Check = dyn Fn(&Transaction) -> Result<(), String> + Send + Sync;

type End = dyn Fn(&Transaction, &str) -> Result<(), String> + Send + Sync;

struct Step {
    check: Box<Check>,
    /// keeps what the call says of its act
    end: Box<End>,
    /// the call changed something
    changed: AtomicBool,
}

#[derive(Clone)]
struct Recheck(Arc<Step>);

tokio::task_local! {
    static CALL: Recheck;
}

/// Runs `call`, `check` judged in its transactions, `end` written in the one that is its whole act.
pub(crate) async fn over<T>(check: impl Fn(&Transaction) -> Result<(), String> + Send + Sync + 'static,
                            end: impl Fn(&Transaction, &str) -> Result<(), String> + Send + Sync + 'static, call: impl Future<Output = T>) -> T {
    CALL.scope(Recheck(Arc::new(Step { check: Box::new(check), end: Box::new(end), changed: AtomicBool::new(false) })), call).await
}

/// What an act that is one transaction says once done, kept in it as the end of the call it is.
pub(crate) fn said(tx: &Transaction, words: String) -> Result<String, String> {
    if let Ok(Recheck(call)) = CALL.try_with(Recheck::clone) { (call.end)(tx, &words)?; }
    Ok(words)
}

/// `work` for a blocking thread, with the check of the call it is a step of.
pub(crate) fn carried<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let call = CALL.try_with(Recheck::clone).ok();
    move || match call { Some(call) => CALL.sync_scope(call, work), None => work() }
}

/// `write` in `tx`, after the check of the call it is a step of.
pub(super) fn judged<T>(tx: &Transaction, write: impl FnOnce(&Transaction) -> Result<T, String>) -> Result<T, String> {
    let Some(Recheck(call)) = CALL.try_with(Recheck::clone).ok().filter(|c| !c.0.changed.load(Relaxed)) else { return write(tx) };
    let changes = || tx.query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0)).map_err(sql);
    let before = changes()?;
    (call.check)(tx)?;
    let done = write(tx)?;
    call.changed.store(changes()? != before, Relaxed);
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::api::store;

    #[tokio::test]
    async fn ac333_a_call_s_check_runs_in_each_transaction_until_it_changed_something() {
        let (_root, app) = crate::testutil::app_with_tasks("recheck");
        let rename = |name: &'static str| store(&app, move |tx| tx.execute("UPDATE projects SET name = ?1 WHERE is_default = 1", [name]).map(drop).map_err(sql));
        let named = |tx: &Transaction| tx.query_row("SELECT name FROM projects WHERE is_default = 1", [], |r| r.get::<_, String>(0)).map_err(sql);
        rename("as proposed").await.unwrap();
        let check = move |tx: &Transaction| if named(tx)? == "as proposed" { Ok(()) } else { Err("changed".to_string()) };
        // its first step only reads; another's change comes before its second
        let (read, write) = over(check, |_, _| Ok(()), async {
            let read = store(&app, named).await;
            let a = app.clone();
            tokio::spawn(async move { store(&a, |tx| tx.execute("UPDATE projects SET name = 'another' WHERE is_default = 1", []).map(drop).map_err(sql)).await }).await.unwrap().unwrap();
            (read, rename("mine").await)
        }).await;
        assert_eq!((read.unwrap().as_str(), write.unwrap_err().as_str()), ("as proposed", "changed"));
        assert_eq!(store(&app, named).await.unwrap(), "another", "nothing written");
        // its own change ends the check
        rename("as proposed").await.unwrap();
        over(check, |_, _| Ok(()), async { rename("mine").await?; rename("mine still").await }).await.unwrap();
        // and no other call has it
        assert_eq!(store(&app, named).await.unwrap(), "mine still");
    }
}
