// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A firing whose press went through and whose session then does not start (terminum-schedules.md AC-162).
use super::tests::{every_15, made, open, schedule, NOW};
use super::*;
use crate::tasks::store::HUMAN;

/// Task `id` pressed: its run, about to be watched. By its firing `fire`, written as `start` writes it; none: a human's RUN.
fn pressed(tx: &rusqlite::Transaction, id: &str, fire: Option<i64>) -> Result<runs::Run, String> {
    let (key, how) = (ops::key_of(tx, id)?, if fire.is_some() { runs::How::Schedule } else { runs::How::Run });
    let like = runs::Run { agent_id: "a".into(), kind: "claude".into(), command: "claude".into(), folder: "/srv".into(), project: "default".into(), ..Default::default() };
    let run = runs::add(tx, &like, &[key], runs::Started::of(how), NOW)?;
    if let Some(fire) = fire {
        schedules::fire_started(tx, fire, Some("its prompt"))?;
    }
    runs::by_id(tx, &run)
}

/// Its agent takes `run`, as its first hook says it.
fn taken(tx: &rusqlite::Transaction, mut run: runs::Run) -> Result<runs::Run, String> {
    assert!(super::super::hooks::accept(tx, &mut run)?);
    runs::save(tx, &run).map(|()| run)
}

/// `run`'s program ends at once, which the watch of its start hears.
async fn exits(app: &crate::app::Shared, run: &runs::Run) {
    super::super::start::did_not_start(app, run, None, super::super::start::StartMiss::Exit(2)).await;
}

/// A schedule whose firing's window opened, so its press went through, and whose program then ended: with its task's ID.
async fn exited_at_start(app: &crate::app::Shared) -> (Schedule, String) {
    let (s, task, run) = store(app, |tx| {
        let s = schedule(tx, 2, every_15());
        let (task, fire) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        let run = pressed(tx, &task, Some(fire))?;
        Ok((s, task, run))
    }).await.unwrap();
    exits(app, &run).await;
    (s, task)
}

#[tokio::test]
async fn ac162_a_program_that_ends_at_its_start_fails_its_firing_and_leaves_one_card() {
    let (root, app) = crate::testutil::app_with_tasks("fire-exits");
    let (s, id) = exited_at_start(&app).await;
    let sid = s.id.clone();
    let (second, run) = store(&app, move |tx| {
        let why = "Session did not start: the program ended with exit 2";
        assert_eq!(ops::get(tx, &id)?.status, "FAILED");
        let fires = crate::tasks::schedulesapi::fires_of(tx, None, None, 10)?;
        assert_eq!((fires[0]["state"].as_str(), fires[0]["why"].as_str()), (Some("failed"), Some(why)), "the firing says it");
        assert_eq!(fires[0]["prompt"], "its prompt", "what went in stays");
        assert_eq!(schedules::listed(tx, NOW + 11 * 60)?[0]["failed_why"], why, "and its schedule's card");
        let (next, fire) = made(decide(tx, &schedules::by_id(tx, &sid)?, NOW + 25 * 60, false)?);
        assert!(ops::get(tx, &id)?.archived_at.is_some(), "one card: the one before never ran");
        let run = pressed(tx, &next, Some(fire))?;
        assert_eq!(schedules::listed(tx, NOW + 26 * 60)?[0]["failed_why"], serde_json::Value::Null, "the words go once one starts");
        Ok((next, taken(tx, run)?))
    }).await.unwrap();
    // one its agent took fails later, and a human's RUN of it does not start: its firing started all the same
    store(&app, move |tx| super::super::fail_task(tx, &run, Cause::Budget, "Its budget ended.")).await.unwrap();
    let again = second.clone();
    let run = store(&app, move |tx| pressed(tx, &again, None)).await.unwrap();
    exits(&app, &run).await;
    let sid = s.id.clone();
    store(&app, move |tx| {
        assert_eq!(crate::tasks::schedulesapi::fires_of(tx, None, None, 10)?[0]["state"], "started");
        made(decide(tx, &schedules::by_id(tx, &sid)?, NOW + 40 * 60, false)?);
        assert_eq!(ops::get(tx, &second)?.archived_at, None, "it ran: it stays for the human");
        Ok(())
    }).await.unwrap();
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// The human repairs what was wrong and runs the task: from then on it is a task that ran.
#[tokio::test]
async fn ac162_a_task_a_human_ran_after_its_firing_failed_is_never_taken_for_one_that_did_not_start() {
    let (root, app) = crate::testutil::app_with_tasks("fire-exits-ran");
    let (s, id) = exited_at_start(&app).await;
    store(&app, move |tx| {
        ops::move_to(tx, HUMAN, &id, "IN PROGRESS", NOW + 12 * 60)?;
        assert_eq!(schedules::listed(tx, NOW + 12 * 60)?[0]["failed_why"], serde_json::Value::Null);
        let run = pressed(tx, &id, None)?;
        let run = taken(tx, run)?;
        super::super::fail_task(tx, &run, Cause::Interrupted, "The session ended without a result.")?;
        assert_eq!(schedules::listed(tx, NOW + 13 * 60)?[0]["failed_why"], serde_json::Value::Null, "it started, by the human");
        made(decide(tx, &schedules::by_id(tx, &s.id)?, NOW + 25 * 60, false)?);
        assert_eq!(ops::get(tx, &id)?.archived_at, None, "its work stays on the board");
        Ok(())
    }).await.unwrap();
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// A start that stopped at its program's own question (a folder to trust) and ended there never ran either.
#[tokio::test]
async fn ac162_a_program_that_asks_first_and_ends_is_one_that_did_not_start() {
    let (root, app) = crate::testutil::app_with_tasks("fire-exits-asking");
    let (sid, id, run) = store(&app, |tx| {
        let s = schedule(tx, 2, every_15());
        let (task, fire) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        let run = pressed(tx, &task, Some(fire))?;
        super::super::move_task(tx, &run, "WAIT FOR HUMAN", "Answer in its window")?;
        Ok((s.id, task, runs::change(tx, &run.id, |r| r.state = runs::Phase::Asking)?))
    }).await.unwrap();
    exits(&app, &run).await;
    store(&app, move |tx| {
        assert_eq!(schedules::listed(tx, NOW + 11 * 60)?[0]["failed_why"], "Session did not start: the program ended with exit 2");
        made(decide(tx, &schedules::by_id(tx, &sid)?, NOW + 25 * 60, false)?);
        assert!(ops::get(tx, &id)?.archived_at.is_some(), "one card");
        Ok(())
    }).await.unwrap();
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// Its program can end before the press that opened its window is written as started.
#[test]
fn ac162_a_firing_already_failed_is_not_written_started_after_it() {
    open("fire-exits-first").with(|tx| {
        let s = schedule(tx, 1, every_15());
        let (_, fire) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        schedules::fire_is(tx, fire, "failed", Some("Session did not start: the program ended with exit 2"))?;
        schedules::fire_started(tx, fire, Some("its prompt"))?;
        let fires = crate::tasks::schedulesapi::fires_of(tx, None, None, 10)?;
        assert_eq!((fires[0]["state"].as_str(), fires[0]["prompt"].as_str()), (Some("failed"), Some("its prompt")));
        Ok(())
    }).unwrap();
}
