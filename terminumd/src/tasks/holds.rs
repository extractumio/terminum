// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a call relies on, judged where it changes something: a call of several steps reads in one transaction and writes
//! in another, and what it was judged by may change between (terminum-boss.md AC-333). The check runs at the start of each
//! of the call's transactions until one of them changed something.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

use rusqlite::Transaction;

use super::ops::sql;

type Check = dyn Fn(&Transaction) -> Result<(), String> + Send + Sync;

/// A call's check, and whether the call changed something.
#[derive(Clone)]
pub(crate) struct Holds(Arc<(Box<Check>, AtomicBool)>);

tokio::task_local! {
    static CALL: Holds;
}
thread_local! {
    static HERE: RefCell<Option<Holds>> = const { RefCell::new(None) };
}

/// Runs `call`, `check` judged in its transactions.
pub(crate) async fn over<T>(check: impl Fn(&Transaction) -> Result<(), String> + Send + Sync + 'static, call: impl Future<Output = T>) -> T {
    CALL.scope(Holds(Arc::new((Box::new(check), AtomicBool::new(false)))), call).await
}

/// `work` for a blocking thread, with the check of the call it is a step of.
pub(crate) fn carried<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let holds = CALL.try_with(Holds::clone).ok();
    move || {
        /// Leaves the thread as it was, though the work panics.
        struct Back(Option<Holds>);
        impl Drop for Back {
            fn drop(&mut self) {
                HERE.set(self.0.take());
            }
        }
        let _back = Back(HERE.replace(holds));
        work()
    }
}

/// `write` in `tx`, after the check of the call this thread works for.
pub(super) fn judged<T>(tx: &Transaction, write: impl FnOnce(&Transaction) -> Result<T, String>) -> Result<T, String> {
    let Some(Holds(holds)) = HERE.with_borrow(Clone::clone).filter(|h| !h.0.1.load(Relaxed)) else { return write(tx) };
    let changes = || tx.query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0)).map_err(sql);
    let before = changes()?;
    (holds.0)(tx)?;
    let done = write(tx)?;
    holds.1.store(changes()? != before, Relaxed);
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::api::store;

    #[tokio::test]
    async fn ac333_a_call_s_check_runs_in_each_transaction_until_it_changed_something() {
        let (_root, app) = crate::testutil::app_with_tasks("holds");
        let rename = |name: &'static str| store(&app, move |tx| tx.execute("UPDATE projects SET name = ?1 WHERE is_default = 1", [name]).map(drop).map_err(sql));
        let named = |tx: &Transaction| tx.query_row("SELECT name FROM projects WHERE is_default = 1", [], |r| r.get::<_, String>(0)).map_err(sql);
        rename("as proposed").await.unwrap();
        let check = move |tx: &Transaction| if named(tx)? == "as proposed" { Ok(()) } else { Err("changed".to_string()) };
        // its first step only reads; another's change comes before its second
        let (read, write) = over(check, async {
            let read = store(&app, named).await;
            let a = app.clone();
            tokio::spawn(async move { store(&a, |tx| tx.execute("UPDATE projects SET name = 'another' WHERE is_default = 1", []).map(drop).map_err(sql)).await }).await.unwrap().unwrap();
            (read, rename("mine").await)
        }).await;
        assert_eq!((read.unwrap().as_str(), write.unwrap_err().as_str()), ("as proposed", "changed"));
        assert_eq!(store(&app, named).await.unwrap(), "another", "nothing written");
        // its own change ends the check
        rename("as proposed").await.unwrap();
        over(check, async { rename("mine").await?; rename("mine still").await }).await.unwrap();
        // and no other call has it
        assert_eq!(store(&app, named).await.unwrap(), "mine still");
    }
}
