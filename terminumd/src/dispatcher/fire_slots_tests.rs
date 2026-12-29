// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A schedule's task among the slots and the queue (terminum-schedules.md AC-161, AC-162, AC-182): where it starts, and
//! a newer run superseding a waiting one.
use super::tests::{every_15, made, open, schedule, working, NOW};
use super::*;
use crate::dispatcher::waits;
use crate::tasks::store::{Store, HUMAN};

fn agent_a(tx: &rusqlite::Transaction) -> crate::tasks::agents::Agent {
    agents::in_project(tx, "a", "default").unwrap().unwrap()
}

/// Task `id` waits for agent `a`, pressed with `press`; its firing, just made, started: only the wait stands behind it.
fn waiting(tx: &rusqlite::Transaction, id: &str, press: serde_json::Value) -> i64 {
    let t = ops::get(tx, id).unwrap();
    waits::add(tx, &t, "a", "default", &press, NOW).unwrap();
    tx.execute("UPDATE schedule_fires SET state = 'started' WHERE task = ?1 AND state = 'made'", [&t.key]).unwrap();
    waits::of_task(tx, &t.key).unwrap().unwrap().pos
}

#[test]
fn ac161_a_task_of_a_schedule_starts_in_a_kept_slot_then_an_ordinary_one() {
    open("fire-ordinary").with(|tx| {
        let one = schedule(tx, 3, every_15());
        let two = schedule(tx, 3, every_15());
        let a = agent_a(tx);
        let (first, _) = made(decide(tx, &one, NOW + 10 * 60, false)?);
        working(tx, &ops::get(tx, &first)?);
        let (second, _) = made(decide(tx, &two, NOW + 10 * 60, false)?);
        let key = ops::key_of(tx, &second)?;
        assert_eq!(pool::check_for(tx, &a, "default", Some(&key), None)?, None, "the one kept slot is taken: an ordinary one is free");
        let run = working(tx, &ops::get(tx, &second)?);
        let slots = pool::Slots::read(tx)?;
        assert_eq!((slots.slot_of(&run), slots.free_of(&a)), (None, 1), "counted as an ordinary run: 2 of 3 used");
        let other = ops::create(tx, HUMAN, NewTask { title: "API-12".into(), ..Default::default() }, NOW)?;
        working(tx, &other);
        let full = pool::check_for(tx, &a, "default", Some(&other.key), None)?.expect("full");
        assert_eq!(full.words, format!("Opus reviewer is at its limit of 3: {second} is working; {} is working; 1 kept for 2 schedules.", other.id));
        Ok(())
    }).unwrap();
}

#[test]
fn ac161_another_schedule_s_idle_session_is_never_closed_for_it() {
    open("fire-not-another").with(|tx| {
        let one = schedule(tx, 1, every_15());
        let two = schedule(tx, 1, every_15());   // two schedules keep one slot of its one
        let (first, _) = made(decide(tx, &one, NOW + 10 * 60, false)?);
        let run = working(tx, &ops::get(tx, &first)?);
        ops::move_to(tx, DISPATCHER, &first, "DONE", NOW + 11 * 60)?;
        runs::change(tx, &run, |r| { r.turn_ended = true; r.closing_for = 60; })?;
        assert!(pool::closable(tx, &runs::by_id(tx, &run)?)?);
        assert!(matches!(decide(tx, &two, NOW + 25 * 60, false)?, Next::Run(..)), "SCH-2's task is made and waits: SCH-1's idle session stays");
        assert!(matches!(decide(tx, &one, NOW + 25 * 60, false)?, Next::Close(r) if r == run), "SCH-1's own is closed for it");
        Ok(())
    }).unwrap();
}

#[test]
fn ac162_a_newer_firing_supersedes_a_waiting_task_and_takes_its_place() {
    open("fire-supersede").with(|tx| {
        let s = schedule(tx, 1, every_15());
        let (old, _) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        let pos = waiting(tx, &old, json!({"agent": "a", "how": "schedule"}));
        let Next::Run(new, _, place) = decide(tx, &s, NOW + 25 * 60, false)? else { panic!("no task made") };
        assert_eq!(place, Some(pos), "its wait's place goes to the newer task");
        let t = ops::get(tx, &old)?;
        assert_eq!(t.status, "FAILED");
        assert!(waits::of_task(tx, &t.key)?.is_none());
        let words = format!("Superseded by {new}, a newer run of SCH-1, while it waited for room.");
        assert!(ops::history(tx, &old)?.as_array().unwrap().iter().any(|e| e["text"] == words), "{words}");
        assert!(t.archived_at.is_some(), "no agent took it: the one that waits now stands in its place");
        let fires = crate::tasks::schedulesapi::fires_of(tx, Some("SCH-1"), None, 10)?;
        assert_eq!((fires[1]["state"].as_str(), fires[1]["why"].as_str()), (Some("called off"), Some(words.as_str())), "the Scheduled page says why");
        // a manager's run_task of a task of it: superseded the same way; one waiting in WAIT FOR HUMAN stays there
        ops::move_to(tx, DISPATCHER, &new, "WAIT FOR HUMAN", NOW + 26 * 60)?;
        waiting(tx, &new, json!({"agent": "a", "how": "run", "manager": "m"}));
        let (newer, _) = made(decide(tx, &s, NOW + 40 * 60, false)?);
        let t = ops::get(tx, &new)?;
        assert_eq!((t.status.as_str(), t.archived_at), ("WAIT FOR HUMAN", None));
        assert!(waits::of_task(tx, &ops::key_of(tx, &new)?)?.is_none(), "{newer} took its place");
        assert_eq!(crate::tasks::schedulesapi::fires_of(tx, Some("SCH-1"), None, 10)?[1]["state"], "called off", "it ran nothing, in whatever column");
        Ok(())
    }).unwrap();
}

/// An agent full for three firings, then free: one card all the while, the routine's card counting those that ran nothing.
#[test]
fn ac162_an_agent_that_stays_full_leaves_one_card_and_a_count() {
    open("fire-full").with(|tx| {
        let s = schedule(tx, 1, every_15());
        let card = |tx: &rusqlite::Transaction, at: i64| schedules::listed(tx, NOW + at * 60).map(|l| (l[0]["skipped"].clone(), l[0]["failed_why"].clone()));
        let on_board = |tx: &rusqlite::Transaction| ops::rows(tx, "SELECT slug FROM tasks WHERE archived_at IS NULL", [], |r| r.get::<_, String>(0));
        let mut last = String::new();
        for (n, at) in [10, 25, 40].into_iter().enumerate() {
            last = made(decide(tx, &s, NOW + at * 60, false)?).0;
            waiting(tx, &last, json!({"agent": "a", "how": "schedule"}));
            assert_eq!(on_board(tx)?, [last.clone()], "one card, the one that waits");
            assert_eq!(card(tx, at)?, (json!(n), serde_json::Value::Null), "those superseded before it ran nothing");
        }
        // the human calls off the one that waits: nothing of the four ran, and the next firing takes its card too
        let key = ops::key_of(tx, &last)?;
        waits::call_off(tx, &key, "The human called off its wait for Opus reviewer.")?;
        assert_eq!((on_board(tx)?, card(tx, 41)?), (vec![last], (json!(3), json!("The human called off its wait for Opus reviewer."))));
        let next = made(decide(tx, &s, NOW + 55 * 60, false)?).0;
        assert_eq!((on_board(tx)?, card(tx, 55)?), (vec![next.clone()], (json!(3), serde_json::Value::Null)));
        // four due times pass while the Mac sleeps, and the next is in time: each is counted, before and after its supersession
        waiting(tx, &next, json!({"agent": "a", "how": "schedule"}));
        let late = made(decide(tx, &s, NOW + 130 * 60, false)?).0;
        waiting(tx, &late, json!({"agent": "a", "how": "schedule"}));
        assert_eq!(card(tx, 130)?.0, 8, "one more superseded and four missed");
        let last = made(decide(tx, &s, NOW + 145 * 60, false)?).0;
        assert_eq!(card(tx, 145)?.0, 9);
        // room: its agent takes it
        schedules::taken(tx, &ops::key_of(tx, &last)?)?;
        assert_eq!(card(tx, 146)?.0, 0, "it ran");
        Ok(())
    }).unwrap();
}

/// A start that failed is a try: what ran nothing before it is not counted again when a manager's press of it waits.
#[test]
fn ac162_a_failed_start_that_waits_again_keeps_its_reason_and_the_count() {
    open("fire-tried").with(|tx| {
        let s = schedule(tx, 1, every_15());
        let skipped = |tx: &rusqlite::Transaction| schedules::listed(tx, NOW).map(|l| l[0]["skipped"].clone());
        let (first, _) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        waiting(tx, &first, json!({"agent": "a", "how": "schedule"}));
        let Next::Run(tried, fire, _) = decide(tx, &s, NOW + 25 * 60, false)? else { panic!("no task made") };
        not_started(tx, &tried, fire, "Billing has no folder: set it in its window.")?;
        assert_eq!(skipped(tx)?, 0);
        waiting(tx, &tried, json!({"agent": "a", "how": "run", "manager": "m"}));
        assert_eq!(skipped(tx)?, 0, "it was tried");
        made(decide(tx, &s, NOW + 40 * 60, false)?);
        let fires = crate::tasks::schedulesapi::fires_of(tx, Some("SCH-1"), None, 10)?;
        assert_eq!((fires[1]["state"].as_str(), fires[1]["why"].as_str()), (Some("failed"), Some("It did not start: Billing has no folder: set it in its window.")));
        assert!(ops::get(tx, &tried)?.archived_at.is_some(), "it never ran");
        Ok(())
    }).unwrap();
}

/// A session of the human's or an agent's linked to a task that waits: work began there, and its card stays.
#[test]
fn ac162_a_waiting_task_somebody_linked_a_session_to_keeps_its_card() {
    open("fire-linked").with(|tx| {
        let s = schedule(tx, 1, every_15());
        let (old, _) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        waiting(tx, &old, json!({"agent": "a", "how": "schedule"}));
        ops::link(tx, HUMAN, &old, Some("tmux:local:t:%7"), NOW + 11 * 60)?;
        made(decide(tx, &s, NOW + 25 * 60, false)?);
        assert_eq!(ops::get(tx, &old)?.archived_at, None, "a session works on it");
        Ok(())
    }).unwrap();
}

/// A task that ran, by its agent or by a human's RUN, and waits again by the manager's press: superseded, its card stays.
#[test]
fn ac162_a_superseded_task_that_ran_before_keeps_its_card() {
    open("fire-ran").with(|tx| {
        let s = schedule(tx, 1, every_15());
        let (old, _) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        ops::move_to(tx, DISPATCHER, &old, "FAILED", NOW + 11 * 60)?;
        ops::move_to(tx, HUMAN, &old, "IN PROGRESS", NOW + 12 * 60)?;
        waiting(tx, &old, json!({"agent": "a", "how": "run", "manager": "m"}));
        made(decide(tx, &s, NOW + 25 * 60, false)?);
        let t = ops::get(tx, &old)?;
        assert_eq!((t.status.as_str(), t.archived_at), ("FAILED", None), "work was done on it");
        let fires = crate::tasks::schedulesapi::fires_of(tx, Some("SCH-1"), None, 10)?;
        assert_eq!(fires[1]["state"], "started", "its firing ran");
        Ok(())
    }).unwrap();
}

#[test]
fn ac162_a_human_s_run_waiting_is_not_superseded() {
    open("fire-human-wait").with(|tx| {
        let s = schedule(tx, 1, every_15());
        let (old, _) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        ops::move_to(tx, DISPATCHER, &old, "WAIT FOR HUMAN", NOW + 11 * 60)?;
        waiting(tx, &old, json!({"agent": "a", "how": "run"}));
        assert!(matches!(decide(tx, &s, NOW + 25 * 60, false)?, Next::Skipped));
        let fires = crate::tasks::schedulesapi::fires_of(tx, Some("SCH-1"), None, 10)?;
        assert_eq!(fires[0]["why"].as_str(), Some(format!("Skipped: {old} waits for room, run by a human.").as_str()));
        assert!(waits::of_task(tx, &ops::key_of(tx, &old)?)?.is_some(), "it waits on");
        Ok(())
    }).unwrap();
}

/// Run now (AC-182): refused behind a human's RUN waiting; a wait of its own presses superseded.
#[tokio::test]
async fn ac182_run_now_supersedes_a_waiting_task_but_not_a_human_s() {
    let (root, mut app) = crate::testutil::app("fire-now-wait");
    std::sync::Arc::get_mut(&mut app).unwrap().tasks = std::sync::Arc::new(Store::open(root.join("kanban.sqlite")));
    let (sid, old) = store(&app, |tx| {
        let s = schedule(tx, 1, every_15());
        let (old, _) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        ops::move_to(tx, DISPATCHER, &old, "WAIT FOR HUMAN", NOW + 11 * 60)?;
        waiting(tx, &old, json!({"agent": "a", "how": "run"}));
        Ok((s.id, old))
    }).await.unwrap();
    assert_eq!(now(&app, &sid, HUMAN, None).await.unwrap_err(), format!("Not run: {old} waits for room, run by a human."));
    let task = old.clone();
    store(&app, move |tx| {
        ops::move_to(tx, DISPATCHER, &task, "IN PROGRESS", NOW + 12 * 60)?;
        waiting(tx, &task, json!({"agent": "a", "how": "schedule"}));
        Ok(())
    }).await.unwrap();
    let new = now(&app, &sid, HUMAN, None).await.unwrap();
    let (status, history) = store(&app, move |tx| Ok((ops::get(tx, &old)?.status, ops::history(tx, &old)?))).await.unwrap();
    assert_eq!(status, "FAILED");
    let words = format!("Superseded by {new}, a newer run of SCH-1, while it waited for room.");
    assert!(history.as_array().unwrap().iter().any(|e| e["text"] == words), "{history}");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// Its firing's press went through as a wait, and with room does not start: RUN's route refuses it, its window does not
/// open once its run took the wait's place, or its agent has gone.
#[tokio::test]
async fn ac162_a_start_that_fails_after_its_wait_fails_its_firing_and_leaves_one_card() {
    for (name, broken, words) in [
        ("refused", "UPDATE projects SET dir = '' WHERE id = 'default'", "Did not start after its wait: Default has no folder"),
        ("no-window", "", "It did not start: No new window"),
        ("no-agent", "UPDATE schedules SET agent_id = 'b'; DELETE FROM agents WHERE id = 'a'", "Its wait was called off: its agent is no longer in the pool."),
    ] {
        does_not_start_after_its_wait(name, broken, words).await;
    }
}

async fn does_not_start_after_its_wait(name: &str, broken: &'static str, words: &'static str) {
    let (root, app) = crate::testutil::app_with_tasks(&format!("fire-wait-{name}"));
    let (s, old) = store(&app, move |tx| {
        tx.execute("INSERT INTO agents (id, project, name, kind, command, color, at_once) VALUES ('b', 'default', 'Fixer', 'claude', 'claude', 1, 1)", []).map_err(ops::sql)?;
        let s = schedule(tx, 1, every_15());
        let (old, fire) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        waiting(tx, &old, json!({"agent": "a", "how": "schedule"}));
        schedules::fire_started(tx, fire, Some("its prompt"))?;
        tx.execute_batch(broken).map_err(ops::sql)?;
        Ok((s, old))
    }).await.unwrap();
    waits::start_due(&app).await;
    store(&app, move |tx| {
        assert_eq!(ops::get(tx, &old)?.status, "FAILED", "{broken}: {}", ops::history(tx, &old)?);
        let fires = crate::tasks::schedulesapi::fires_of(tx, None, None, 10)?;
        let why = fires[0]["why"].as_str().unwrap_or_default();
        assert!(fires[0]["state"] == "failed" && why.starts_with(words), "{broken}: {fires:?}");
        assert_eq!(schedules::listed(tx, NOW + 11 * 60)?[0]["failed_why"], why);
        made(decide(tx, &schedules::by_id(tx, &s.id)?, NOW + 25 * 60, false)?);
        assert!(ops::get(tx, &old)?.archived_at.is_some(), "one card");
        Ok(())
    }).await.unwrap();
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn ac162_a_human_s_run_waiting_behind_a_firing_s_wait_still_skips_the_next() {
    open("fire-two-waits").with(|tx| {
        let s = schedule(tx, 1, every_15());
        let (older, _) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        ops::move_to(tx, DISPATCHER, &older, "WAIT FOR HUMAN", NOW + 11 * 60)?;
        let (firing, _) = made(decide(tx, &s, NOW + 25 * 60, false)?);
        waiting(tx, &firing, json!({"agent": "a", "how": "schedule"}));
        waiting(tx, &older, json!({"agent": "a", "how": "run"}));   // the human answered the older one and ran it
        assert!(matches!(decide(tx, &s, NOW + 40 * 60, false)?, Next::Skipped), "the human's wait is never superseded, wherever it stands");
        assert_eq!(waits::of_schedule(tx, &s.id)?.len(), 2, "both wait on");
        Ok(())
    }).unwrap();
}

#[test]
fn ac161_a_session_carrying_an_ordinary_task_too_is_never_closed_for_it() {
    open("fire-not-several").with(|tx| {
        let s = schedule(tx, 1, every_15());
        let (first, _) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        let run = working(tx, &ops::get(tx, &first)?);
        let other = ops::create(tx, HUMAN, NewTask { title: "API-12".into(), ..Default::default() }, NOW)?;
        tx.execute("INSERT INTO run_tasks (run, task) VALUES (?1, ?2)", (&run, &other.key)).map_err(ops::sql)?;   // pressed with it
        for id in [&first, &other.id] {
            ops::move_to(tx, DISPATCHER, id, "DONE", NOW + 11 * 60)?;
        }
        runs::change(tx, &run, |r| { r.turn_ended = true; r.closing_for = 60; })?;
        assert!(pool::closable(tx, &runs::by_id(tx, &run)?)?);
        assert!(matches!(decide(tx, &s, NOW + 25 * 60, false)?, Next::Run(..)), "a run of several tasks is an ordinary run's: its task waits instead");
        Ok(())
    }).unwrap();
}

#[test]
fn ac161_k_raised_over_ordinary_runs_never_runs_the_agent_past_its_at_once() {
    open("fire-k-raised").with(|tx| {
        let one = schedule(tx, 2, every_15());
        schedule(tx, 2, every_15());   // two keep one slot of its two
        let (first, _) = made(decide(tx, &one, NOW + 10 * 60, false)?);
        working(tx, &ops::get(tx, &first)?);
        working(tx, &ops::create(tx, HUMAN, NewTask { title: "API-12".into(), ..Default::default() }, NOW)?);
        let third = schedule(tx, 2, every_15());   // K = 2 of its 2, one of them held by the ordinary run
        let a = agent_a(tx);
        let full = pool::Slots::read(tx)?.check_in(tx, &a, "default", Some(pool::Slot::Schedule), None)?.expect("no room: the agent runs 2 of its 2");
        assert!(full.words.starts_with("Opus reviewer is at its limit of 2:"), "{}", full.words);
        assert!(matches!(decide(tx, &third, NOW + 10 * 60, false)?, Next::Run(..)), "its task is made, and waits");
        Ok(())
    }).unwrap();
}

#[test]
fn ac161_a_waiting_task_of_a_schedule_closes_its_own_idle_session_once_it_is_idle() {
    open("fire-wait-closes").with(|tx| {
        let s = schedule(tx, 1, every_15());
        let (old, _) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        let run = working(tx, &ops::get(tx, &old)?);
        ops::move_to(tx, DISPATCHER, &old, "DONE", NOW + 11 * 60)?;   // its agent still in its turn: not idle
        let (new, _) = made(decide(tx, &s, NOW + 25 * 60, false)?);
        waiting(tx, &new, json!({"agent": "a", "how": "schedule"}));
        let w = waits::of_task(tx, &ops::key_of(tx, &new)?)?.unwrap();
        assert_eq!(own_idle(tx, &s)?, None, "busy: it waits");
        runs::change(tx, &run, |r| { r.turn_ended = true; r.closing_for = 60; })?;
        assert_eq!(own_idle(tx, &s)?.map(|r| r.id), Some(run), "idle now: its wait closes it at the next walk");
        assert_eq!(w.task, ops::key_of(tx, &new)?);
        Ok(())
    }).unwrap();
}
