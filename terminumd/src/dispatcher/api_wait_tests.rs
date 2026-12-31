// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A press from a wait goes only while its wait stands (terminum-schedules.md AC-162): a newer run of its schedule that
//! called the wait off between the walk's read and the press never lets the older one start too.
use super::*;
use crate::tasks::ops::NewTask;
use crate::tasks::store::Store;

#[test]
fn ac162_a_press_from_a_wait_called_off_meanwhile_is_refused() {
    Store::open(crate::testutil::fresh_dir("api-waited").join("kanban.sqlite")).with(|tx| {
        let t = ops::create(tx, HUMAN, NewTask { title: "S_TERM-41".into(), ..Default::default() }, 1)?;
        let mut press: Press = serde_json::from_value(json!({"agent": "a", "how": "schedule", "waited": true})).unwrap();
        assert!(!press.waited, "never read from a request or a kept wait");
        press.waited = true;
        super::super::waits::add(tx, &t, "a", "default", &json!({"agent": "a"}), 1)?;
        press.still_waits(tx, &t.key)?;
        super::super::waits::call_off(tx, &t.key, "Superseded by S_TERM-42, a newer run of SCH-1, while it waited for room.")?;
        assert_eq!(press.still_waits(tx, &t.key).unwrap_err(), WAIT_GONE);
        press.waited = false;
        press.still_waits(tx, &t.key)?;   // a schedule's own new press has no wait to stand on
        Ok(())
    }).unwrap();
}

#[test]
fn ac170_order_press_rechecks_the_selected_project_at_run_admission() {
    use crate::tasks::auto;
    Store::open(crate::testutil::fresh_dir("api-order").join("kanban.sqlite")).with(|tx| {
        let press: Press = serde_json::from_value(json!({"pick": {"Order": "default"}})).unwrap();
        assert!(press.pick.is_none(), "a page or kept press cannot supply a pick");
        let pick = crate::dispatcher::auto::Pick::Order("default".into());
        let task = ops::create(tx, HUMAN, NewTask { title: "candidate".into(), ..Default::default() }, 1)?;

        tx.execute("UPDATE projects SET dir = '/srv' WHERE id = 'default'", []).map_err(ops::sql)?;
        let before = auto::setting(tx, "default")?.with(&json!({"on": true, "mode": "order"}))?;
        auto::set(tx, "default", &before, 1)?;
        assert!(pick.admits(tx, &task)?);
        let mut moved = task.clone();
        moved.project = "other".into();
        assert!(!pick.admits(tx, &moved)?, "a pick cannot run after moving projects");

        let off = before.with(&json!({"on": false}))?;
        auto::set(tx, "default", &off, 2)?;
        assert!(!pick.admits(tx, &task)?);
        assert!(Press::default().pick.is_none(), "a human's start is independent of the switch");
        assert!(Press::resumed(How::Auto, crate::tasks::store::DISPATCHER).pick.is_none(), "a recorded run can resume");
        Ok(())
    }).unwrap();
}

#[test]
fn ac122_a_group_run_retry_excludes_the_draft_copy_on_each_task() {
    Store::open(crate::testutil::fresh_dir("run-group-draft").join("kanban.sqlite")).with(|tx| {
        let main = ops::create(tx, HUMAN, NewTask { title: "Main task".into(), ..Default::default() }, 1)?;
        let sub = ops::create(tx, HUMAN, NewTask { title: "Subtask".into(), ..Default::default() }, 1)?;
        let tasks = [main, sub];
        let press = Press::default();
        let first = press.keep_on(tx, &tasks, "A grouped draft", &[])?;
        let retried = press.keep_on(tx, &tasks, "A grouped draft", &[])?;
        assert_eq!(first.len(), 2);
        assert_eq!(retried, first);
        let saved = recent::saved(tx, &tasks, &retried, false)?;
        let words = saved.words(&tasks[0].id, "Human", Some("A grouped draft"))?;
        assert_eq!(words.matches("A grouped draft").count(), 1, "{words}");
        Ok(())
    }).unwrap();
}
