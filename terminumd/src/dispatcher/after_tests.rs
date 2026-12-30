// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a run that waits for other tasks hears (AC-210): fixed words with IDs only.

use super::*;
use crate::dispatcher::runs::How;
use crate::tasks::store::HUMAN;

#[test]
fn ac210_the_words_going_on_are_fixed_and_name_only_ids() {
    assert_eq!(go_on("API-12", &["API-9".into()]), "[terminum Dispatcher] API-12: API-9, which it waited for, is DONE, and Dispatcher resumed this conversation. \
        Go on with API-12: bring in their work (merge the project's branch where they landed), run your checks again, then finish it as you were asked.");
    assert!(go_on("API-12", &["API-9".into(), "API-10".into()]).contains("API-9, API-10, which it waited for, are DONE"));
    let press = serde_json::to_value(Press::after(How::Drop, HUMAN, false, &["API-9".into()])).unwrap();
    assert_eq!((press["after"].clone(), press["queue"].clone(), press["how"].clone(), press["comment"].clone()), (serde_json::json!(["API-9"]), serde_json::json!(true), serde_json::json!("drop"), serde_json::Value::Null),
               "who started it and how stay its own; it waits for room; no one's comment rides it");
}

mod needing_run {
    use super::super::*;
    use crate::dispatcher::waits;
    use crate::tasks::ops::{sql, NewTask};
    use crate::tasks::store::{Store, HUMAN};
    use serde_json::json;

    fn store(name: &str) -> Store {
        let s = Store::open(crate::testutil::fresh_dir(name).join("kanban.sqlite"));
        s.with(|tx| tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('api', 'api', 0, '/srv', 0)", []).map(drop).map_err(sql)).unwrap();
        s
    }

    fn task(tx: &Transaction) -> Task {
        ops::create(tx, HUMAN, NewTask { title: "t".into(), project: Some("api".into()), ..Default::default() }, 1).unwrap()
    }

    /// `waiter` waits for `on`, as wait_for_task leaves it: in TODO, its press kept.
    fn wait(tx: &Transaction, waiter: &Task, on: &[&Task]) {
        let keys: Vec<String> = on.iter().map(|t| t.key.clone()).collect();
        waits::add_after(tx, waiter, "a", "api", &json!({}), &keys, 2).unwrap();
    }

    fn named(tx: &Transaction) -> Vec<(String, Vec<String>)> {
        needing_run(tx, None, false).unwrap().into_iter().map(|n| (n.id, n.tasks)).collect()
    }

    #[test]
    fn ac210_with_auto_dispatch_off_it_names_the_prerequisites_nobody_runs_or_queues() {
        store("after-needs-run").with(|tx| {
            let (waiter, idle, working, queued, done) = (task(tx), task(tx), task(tx), task(tx), task(tx));
            ops::move_to(tx, HUMAN, &working.id, "IN PROGRESS", 2)?;
            ops::move_to(tx, HUMAN, &done.id, "DONE", 2)?;
            waits::add(tx, &queued, "a", "api", &json!({}), 2)?;
            wait(tx, &waiter, &[&working, &idle, &queued, &done]);
            assert_eq!(named(tx), [(waiter.id.clone(), vec![idle.id.clone()])], "running, queued and DONE tasks need no RUN");
            tx.execute("UPDATE tasks SET session_key = 'tmux:local:t:%1' WHERE id = ?1", [&idle.key]).map_err(sql)?;
            assert!(named(tx).is_empty(), "a session holds it");
            tx.execute("UPDATE tasks SET session_key = NULL WHERE id = ?1", [&idle.key]).map_err(sql)?;
            tx.execute("UPDATE projects SET auto_on = 1 WHERE id = 'api'", []).map_err(sql)?;
            assert!(named(tx).is_empty(), "Auto-Dispatch on starts it, so nobody is told");
            assert_eq!(needing_run(tx, Some(&[waiter.key.as_str()]), true)?.pop().map(|n| n.tasks), Some(vec![idle.id.clone()]), "wait_for_task's answer names the same, whatever the switch");
            tx.execute("UPDATE projects SET auto_on = 0 WHERE id = 'api'", []).map_err(sql)?;
            let before = needing_run(tx, None, false)?.pop().unwrap().moved;
            ops::move_to(tx, HUMAN, &idle.id, "IN PROGRESS", 3)?;
            assert!(named(tx).is_empty(), "it runs");
            ops::move_to(tx, HUMAN, &idle.id, "TODO", 4)?;
            assert!(needing_run(tx, None, false)?.pop().unwrap().moved > before, "back in TODO: a newer move, so a new line");
            ops::move_to(tx, HUMAN, &waiter.id, "IN PROGRESS", 5)?;
            assert!(named(tx).is_empty(), "a wait its task moved away from is no wait");
            Ok(())
        }).unwrap();
    }

    #[test]
    fn ac210_a_chain_names_only_the_last_unstarted_task() {
        store("after-needs-run-chain").with(|tx| {
            let (a, b, c) = (task(tx), task(tx), task(tx));
            wait(tx, &a, &[&b]);
            wait(tx, &b, &[&c]);
            assert_eq!(named(tx), [(b.id.clone(), vec![c.id.clone()])], "B carries a press; C is the one a human must RUN");
            Ok(())
        }).unwrap();
    }
}
