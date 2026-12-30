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
    runs::save(tx, &run)?;
    runs::by_id(tx, &run.id)                           // with its tasks as they stand since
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
    // one its agent took fails later, the human takes it over, and a RUN of it does not start: its firing started all the same
    let again = second.clone();
    let run = store(&app, move |tx| {
        super::super::fail_task(tx, &run, Cause::Budget, "Its budget ended.")?;
        ops::set_owner(tx, &ops::key_of(tx, &again)?, HUMAN, NOW + 30 * 60)?;
        pressed(tx, &again, None)
    }).await.unwrap();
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
        let run = pressed(tx, &id, None)?;
        // FAILED until its agent takes it, also while its program asks: a firing due meanwhile is skipped, the task stays
        for state in [runs::Phase::Starting, runs::Phase::Asking, runs::Phase::Typed] {
            runs::change(tx, &run.id, |r| r.state = state)?;
            assert_eq!(schedules::running_task(tx, &s)?.as_ref(), Some(&id), "{state:?}");
        }
        assert!(matches!(decide(tx, &s, NOW + 25 * 60, false)?, Next::Skipped), "it starts");
        assert_eq!((ops::get(tx, &id)?.status.as_str(), ops::get(tx, &id)?.archived_at), ("FAILED", None));
        let run = taken(tx, run)?;
        assert_eq!(schedules::listed(tx, NOW + 26 * 60)?[0]["failed_why"], serde_json::Value::Null);
        super::super::fail_task(tx, &run, Cause::Interrupted, "The session ended without a result.")?;
        ops::set_owner(tx, &ops::key_of(tx, &id)?, HUMAN, NOW + 27 * 60)?;
        assert_eq!(schedules::listed(tx, NOW + 28 * 60)?[0]["failed_why"], serde_json::Value::Null, "it started, by the human");
        made(decide(tx, &schedules::by_id(tx, &s.id)?, NOW + 40 * 60, false)?);
        assert_eq!(ops::get(tx, &id)?.archived_at, None, "its work stays on the board");
        Ok(())
    }).await.unwrap();
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// Its window stands after its program ended: the human starts the agent there by hand and prompts it.
#[tokio::test]
async fn ac162_a_task_a_human_took_up_in_its_window_is_never_taken_for_one_that_did_not_start() {
    let (root, app) = crate::testutil::app_with_tasks("fire-exits-by-hand");
    let (s, id) = exited_at_start(&app).await;
    store(&app, move |tx| {
        let key = ops::key_of(tx, &id)?;
        let mut run = runs::last_of(tx, &key)?.unwrap();
        super::super::hooks::apply(tx, &mut run, &json!({"agent": "claude", "event": "UserPromptSubmit", "prompt": "Go on with it"}), false)?;
        runs::save(tx, &run)?;
        assert_eq!(ops::get(tx, &id)?.status, "IN PROGRESS", "new work in its session");
        super::super::fail_task(tx, &runs::by_id(tx, &run.id)?, Cause::TurnFailed, "Its turn failed.")?;
        made(decide(tx, &schedules::by_id(tx, &s.id)?, NOW + 25 * 60, false)?);
        assert_eq!(ops::get(tx, &id)?.archived_at, None, "its work stays on the board");
        Ok(())
    }).await.unwrap();
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// A start that stopped at its program's own question (a folder to trust) and ended there never ran either, nor did
/// the one fired while it stood: both cards go.
#[tokio::test]
async fn ac162_a_program_that_asks_first_and_ends_is_one_that_did_not_start() {
    let (root, app) = crate::testutil::app_with_tasks("fire-exits-asking");
    let (sid, id, run) = store(&app, |tx| {
        let s = schedule(tx, 2, every_15());
        let (task, fire) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        let run = pressed(tx, &task, Some(fire))?;
        super::super::move_task(tx, &run, "WAIT FOR HUMAN", "Answer in its window")?;
        let run = runs::change(tx, &run.id, |r| r.state = runs::Phase::Asking)?;
        let (next, fire) = made(decide(tx, &s, NOW + 25 * 60, false)?);
        Ok((s.id, [task, next.clone()], [run, pressed(tx, &next, Some(fire))?]))
    }).await.unwrap();
    for run in &run {
        exits(&app, run).await;
    }
    store(&app, move |tx| {
        assert_eq!(schedules::listed(tx, NOW + 26 * 60)?[0]["failed_why"], "Session did not start: the program ended with exit 2");
        made(decide(tx, &schedules::by_id(tx, &sid)?, NOW + 40 * 60, false)?);
        for id in id {
            assert!(ops::get(tx, &id)?.archived_at.is_some(), "one card, the new one: {id}");
        }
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
        schedules::fire_is(tx, fire, "failed", "Session did not start: the program ended with exit 2")?;
        schedules::fire_started(tx, fire, Some("its prompt"))?;
        let fires = crate::tasks::schedulesapi::fires_of(tx, None, None, 10)?;
        assert_eq!((fires[0]["state"].as_str(), fires[0]["prompt"].as_str()), (Some("failed"), Some("its prompt")));
        Ok(())
    }).unwrap();
}

/// Its window closed by hand under that question, which nobody can answer any more.
#[tokio::test]
async fn ac162_a_window_closed_at_the_program_s_question_is_a_start_that_failed() {
    let tm = crate::testutil::Tmux::start("fire-asks-closed", (120, 24), "/bin/sh").expect("private tmux");
    let tmux = crate::config::find_program("tmux", "TM_TMUX").expect("tmux on PATH");
    let link = crate::tmux::server::Link::Local { tmux, socket: tm.socket.clone(), conf: "/dev/null".into() };
    let (root, mut app) = crate::testutil::app_linked(&tm.socket, link);
    std::sync::Arc::get_mut(&mut app).unwrap().tasks = std::sync::Arc::new(crate::tasks::store::Store::open(root.join("kanban.sqlite")));
    app.tmux.local.sync_clients(&["main".to_string()]).unwrap();
    let pane = tm.read(&["new-window", "-d", "-t", "main", "-P", "-F", "#{pane_id}", "sleep 300"]).trim().to_string();
    let key = app.tmux.local.key(&pane);
    let run = store(&app, move |tx| {
        let s = schedule(tx, 2, every_15());
        let (task, fire) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        let run = pressed(tx, &task, Some(fire))?;
        super::super::move_task(tx, &run, "WAIT FOR HUMAN", "Answer in its window")?;
        Ok(runs::change(tx, &run.id, |r| { r.state = runs::Phase::Asking; r.pane_key = Some(key); })?.id)
    }).await.unwrap();
    super::super::start::watch(&app, &run);
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let state = || app.tasks.with(|tx| Ok((runs::by_id(tx, &run)?.state, schedules::listed(tx, NOW + 11 * 60)?[0]["failed_why"].clone()))).unwrap();
    assert_eq!(state(), (runs::Phase::Asking, serde_json::Value::Null), "it may stand all night");
    tm.read(&["kill-pane", "-t", &pane]);
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while state().0 == runs::Phase::Asking {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }).await.expect("the closed window is seen");
    assert_eq!(state().1, "Session did not start: its window is gone");
    // closed once its prompt was typed: whatever the start waited for went with its window
    let typed = store(&app, move |tx| {
        let s = schedule(tx, 2, every_15());
        let (task, fire) = made(decide(tx, &s, NOW + 10 * 60, false)?);
        let run = pressed(tx, &task, Some(fire))?;
        runs::change(tx, &run.id, |r| r.state = runs::Phase::Typed)
    }).await.unwrap();
    super::super::start::did_not_start(&app, &typed, Some((&app.tmux.local, &pane)), super::super::start::StartMiss::Other("the prompt was not taken in 30 s")).await;
    assert_eq!(app.tasks.with(|tx| schedules::listed(tx, NOW + 11 * 60)).unwrap()[1]["failed_why"], "Session did not start: its window is gone");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// Run now presses its firing off the walk: a walk that comes meanwhile leaves it, and one after it has nothing to press.
#[tokio::test]
async fn ac162_a_walk_does_not_press_a_firing_that_run_now_presses() {
    let (root, app) = crate::testutil::app_with_tasks("fire-pressed-twice");
    let (task, fire) = store(&app, |tx| {
        tx.execute("UPDATE projects SET dir = '' WHERE id = 'default'", []).map_err(ops::sql)?;   // a second press would be refused
        let s = schedule(tx, 1, every_15());
        let now = ops::now();
        let (task, fire, _) = super::made(tx, &s, (now, 0), "Run now.", Some(json!({"run_now_by": HUMAN})), now)?;
        schedules::pause(tx, &s.id, "for the test", now)?;
        Ok((task, fire))
    }).await.unwrap();
    let is = || app.tasks.with(|tx| Ok((ops::get(tx, &task)?.status, crate::tasks::schedulesapi::fires_of(tx, None, None, 1)?[0]["state"].clone()))).unwrap();
    let held = pressing(&app, fire).await.unwrap();
    due(&app).await;
    assert_eq!(is(), ("IN PROGRESS".to_string(), "made".into()), "it is pressed already");
    drop(held);
    due(&app).await;
    assert_eq!(is(), ("FAILED".to_string(), "failed".into()), "left made by a terminumd that ended, the walk presses it");
    assert!(pressing(&app, fire).await.is_none(), "pressed, it is no one's to press again");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// A firing left made by a terminumd that ended, found later than its time: FAILED, but one archived meanwhile stays as it is.
#[tokio::test]
async fn ac162_a_task_archived_before_its_late_press_stays_as_it_is() {
    let (root, app) = crate::testutil::app_with_tasks("fire-late-archived");
    let ids = store(&app, |tx| {
        let (s, then) = (schedule(tx, 1, every_15()), ops::now() - LATE - 60);
        schedules::pause(tx, &s.id, "for the test", then)?;
        let made = [(); 2].map(|()| super::made(tx, &s, (then, 0), "Run now.", Some(json!({"run_now_by": HUMAN})), then).unwrap().0);
        ops::archive(tx, HUMAN, &made[0], true, then)?;
        Ok(made)
    }).await.unwrap();
    due(&app).await;
    let is = app.tasks.with(|tx| ids.iter().map(|id| Ok(ops::get(tx, id)?.status)).collect::<Result<Vec<_>, String>>()).unwrap();
    let fires = app.tasks.with(|tx| crate::tasks::schedulesapi::fires_of(tx, None, None, 2)).unwrap();
    assert_eq!((is[0].as_str(), &fires[1]["state"]), ("IN PROGRESS", &json!("called off")), "a human archived it");
    assert_eq!((is[1].as_str(), &fires[0]["state"]), ("FAILED", &json!("failed")));
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// A task schedule `s` made now, its press still on its way: its ID, its firing.
fn unpressed(tx: &rusqlite::Transaction, s: &Schedule) -> Result<(String, i64), String> {
    super::made(tx, s, (ops::now(), 0), "Alex ran schedule SCH-1 now.", Some(json!({"run_now_by": HUMAN})), ops::now()).map(|(id, fire, _)| (id, fire))
}

/// How task `id` and the firing that made it stand: its status, how many runs it had, the firing's state and why.
fn stands(app: &crate::app::Shared, id: &str) -> (String, i64, String, String) {
    app.tasks.with(|tx| {
        let t = ops::get(tx, id)?;
        let runs = tx.query_row("SELECT count(*) FROM run_tasks WHERE task = ?1", [&t.key], |r| r.get(0)).map_err(ops::sql)?;
        tx.query_row("SELECT state, coalesce(why, '') FROM schedule_fires WHERE task = ?1", [&t.key], |r| Ok((t.status.clone(), runs, r.get(0)?, r.get(1)?))).map_err(ops::sql)
    }).unwrap()
}

/// A routine paused or deleted once its task is made and before its press goes through: called off as a waiting one is,
/// and that press starts nothing, however late it comes, also once a human ran the task.
#[tokio::test]
async fn ac160_a_routine_paused_or_deleted_before_its_press_does_not_run() {
    let (root, app) = crate::testutil::app_with_tasks("fire-called-off");
    let s = store(&app, |tx| Ok(schedule(tx, 2, every_15()))).await.unwrap();
    for words in ["Its schedule was paused.", "Its schedule was deleted."] {
        let (id, fire) = app.tasks.with(|tx| {
            let made = unpressed(tx, &s)?;
            called_off(tx, &s.id, words).map(|()| made)
        }).unwrap();
        let off = ("FAILED".to_string(), 0, "called off".to_string(), words.to_string());
        assert_eq!(stands(&app, &id), off);
        start(&app, &s, &id, fire, (None, None)).await;
        due(&app).await;
        assert_eq!(stands(&app, &id), off, "its press starts nothing");
        // the human runs it all the same, and that program ends at once: the firing says that start's reason (AC-162)
        let run = app.tasks.with(|tx| pressed(tx, &id, None)).unwrap();
        exits(&app, &run).await;
        let failed = ("FAILED".to_string(), 1, "failed".to_string(), "Session did not start: the program ended with exit 2".to_string());
        assert_eq!(stands(&app, &id), failed);
        start(&app, &s, &id, fire, (None, None)).await;
        assert_eq!(stands(&app, &id), failed, "still nothing");
    }
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// What a pause or a delete leaves as it is: a task whose run began, one a human took on or archived. The press on its way
/// to the last two starts nothing all the same.
#[tokio::test]
async fn ac160_a_pause_leaves_what_runs_and_what_a_human_took() {
    let (root, app) = crate::testutil::app_with_tasks("fire-paused-leaves");
    let (s, began, [linked, archived]) = store(&app, |tx| {
        let s = schedule(tx, 2, every_15());
        let [began, linked, archived] = [unpressed(tx, &s)?, unpressed(tx, &s)?, unpressed(tx, &s)?];
        let key = ops::key_of(tx, &began.0)?;
        assert!(schedules::pressed(tx, &key)? && !schedules::pressed(tx, &key)?, "one press takes it");
        pressed(tx, &began.0, None)?;                  // its window opens, the firing's prompt not written yet
        for session in [Some("tmux:local:t:%5"), None] {
            ops::link(tx, HUMAN, &linked.0, session, ops::now())?;
        }
        ops::archive(tx, HUMAN, &archived.0, true, ops::now())?;
        called_off(tx, &s.id, "Its schedule was paused.")?;
        Ok((s, began.0, [linked, archived]))
    }).await.unwrap();
    assert_eq!(stands(&app, &began), ("IN PROGRESS".into(), 1, "started".into(), String::new()));
    for (id, fire) in [linked, archived] {
        start(&app, &s, &id, fire, (None, None)).await;
        assert_eq!(stands(&app, &id), ("IN PROGRESS".into(), 0, "called off".into(), "Its schedule was paused.".into()));
    }
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// A press that came to no slot and no place in the line leaves the firing to its own: one offered the queue and not
/// agreed, and one still being prepared, which a walk waits out. A window that did not open is said by its firing, wherever
/// a human moved its task.
#[tokio::test]
async fn ac160_a_press_that_took_nothing_leaves_the_firing_to_its_own() {
    let (root, app) = crate::testutil::app_with_tasks("fire-left-to-its-own");
    let (s, (id, fire)) = store(&app, |tx| {
        let s = schedule(tx, 1, every_15());
        schedules::pause(tx, &s.id, "by a human", ops::now())?;
        let other = ops::create(tx, HUMAN, NewTask { title: "holds the agent's one slot".into(), ..Default::default() }, NOW)?;
        let run = pressed(tx, &other.id, None)?;
        taken(tx, run)?;
        let made = unpressed(tx, &s)?;
        Ok((s, made))
    }).await.unwrap();
    let still = ("IN PROGRESS".to_string(), 0, "made".to_string(), String::new());
    let offered = super::super::api::pressed(&app, &id, serde_json::from_value(json!({"agent": "a"})).unwrap()).await.unwrap();
    assert!(offered["full"].is_object(), "{offered}");
    assert_eq!(stands(&app, &id), still);
    let key = app.tasks.with(|tx| ops::key_of(tx, &id)).unwrap();
    let preparing = super::super::Held::take(&app, |d| &d.pressing, &format!("task:{key}")).unwrap();
    start(&app, &s, &id, fire, (None, None)).await;
    assert_eq!(stands(&app, &id), still);
    drop(preparing);
    due(&app).await;
    assert_eq!((stands(&app, &id).2.as_str(), app.tasks.with(|tx| Ok(super::super::waits::of_task(tx, &key)?.is_some())).unwrap()), ("started", true), "the walk presses it: it waits");
    app.tasks.with(|tx| {
        ops::move_to(tx, HUMAN, &id, "WAIT FOR HUMAN", ops::now())?;
        not_opened(tx, &id, "No new window")
    }).unwrap();
    assert_eq!(stands(&app, &id), ("WAIT FOR HUMAN".into(), 0, "failed".into(), "It did not start: No new window".into()));
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// A human's RUN that comes before the firing's own press takes its place: that press neither starts a second run nor fails
/// the task. Run now of a routine paused before is no less a firing: it runs.
#[tokio::test]
async fn ac160_a_human_s_run_takes_the_firing_and_a_paused_routine_still_runs_now() {
    let (root, app) = crate::testutil::app_with_tasks("fire-human-first");
    let (s, (id, fire)) = store(&app, |tx| {
        let s = schedule(tx, 1, every_15());
        schedules::pause(tx, &s.id, "by a human", ops::now())?;
        let other = ops::create(tx, HUMAN, NewTask { title: "holds the agent's one slot".into(), ..Default::default() }, NOW)?;
        let run = pressed(tx, &other.id, None)?;
        taken(tx, run)?;
        let made = unpressed(tx, &s)?;
        Ok((s, made))
    }).await.unwrap();
    // one of several waits as its first task's, which alone a pause or the human calls off: this one is its firing's still
    let first = app.tasks.with(|tx| ops::create(tx, HUMAN, NewTask { title: "run with it".into(), ..Default::default() }, NOW)).unwrap().id;
    let press = async |id: &str, also: &[&str]| super::super::api::pressed(&app, id, serde_json::from_value(json!({"agent": "a", "queue": true, "also": also})).unwrap()).await;
    press(&first, &[&id]).await.unwrap();
    assert_eq!(stands(&app, &id).2, "made");
    press(&id, &[]).await.unwrap();
    let waits = || app.tasks.with(|tx| Ok(super::super::waits::of_task(tx, &ops::key_of(tx, &id)?)?.map(|w| w.body["how"].clone()))).unwrap();
    assert_eq!((stands(&app, &id), waits()), (("IN PROGRESS".into(), 0, "started".into(), String::new()), Some(json!("run"))));
    start(&app, &s, &id, fire, (None, None)).await;
    assert_eq!((stands(&app, &id), waits()), (("IN PROGRESS".into(), 0, "started".into(), String::new()), Some(json!("run"))), "the human's wait stands");
    let sid = s.id.clone();
    let (both, _) = store(&app, move |tx| {
        for id in [&first, &id] {
            super::super::waits::remove(tx, &ops::key_of(tx, id)?)?;
        }
        tx.execute("UPDATE agents SET at_once = 9", []).map_err(ops::sql)?;
        unpressed(tx, &s)
    }).await.unwrap();
    // with room, the run is each task's, and so is the firing
    let other = app.tasks.with(|tx| ops::create(tx, HUMAN, NewTask { title: "starts with it".into(), ..Default::default() }, NOW)).unwrap().id;
    let _ = press(&other, &[&both]).await;
    assert_ne!(stands(&app, &both).2, "made");
    let ran = now(&app, &sid, HUMAN, None).await.unwrap();
    assert_eq!(stands(&app, &ran).1, 1, "its press went through");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}
