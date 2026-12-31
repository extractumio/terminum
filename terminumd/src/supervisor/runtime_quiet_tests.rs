// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-217, AC-219, AC-213: a quiet beat takes no write turn, the watchdog still sees it, and an aged rule runs when
//! its reading crosses a limit rather than every beat.

use std::path::Path;

use super::*;
use super::tests::ready;
use crate::supervisor::{self, engine_tests::{Fixture, NOW, PROJECT}};
use crate::dispatcher::{subscriptions::{Via, Window}, usageask};

/// Moves with every commit of another connection to the store.
fn commits(root: &Path) -> impl Fn() -> i64 {
    let other = rusqlite::Connection::open(root.join("state/kanban.sqlite")).unwrap();
    move || other.query_row("PRAGMA data_version", [], |r| r.get(0)).unwrap()
}

#[tokio::test]
async fn ac217_a_quiet_beat_writes_nothing_and_the_watchdog_still_sees_it() {
    let (root, app) = crate::testutil::app_with_tasks("supervisor-quiet");
    let s = &app.tasks;
    set_enabled(s, PROJECT, true, NOW).unwrap();
    // The first pass scans and samples; the next reads those samples.
    for at in [NOW, NOW + BEAT] { collect_project(&app, &ready(s), || at).unwrap(); }
    let version = commits(&root);
    let before = version();
    for at in [NOW + 2 * BEAT, NOW + 3 * BEAT, NOW + 4 * BEAT] { collect_project(&app, &ready(s), || at).unwrap(); }
    assert_eq!(version(), before, "three quiet beats committed nothing");
    assert_eq!(ready(s).last_ok, Some(NOW + BEAT), "the stored heartbeat waits for the chores");

    let mut watchdog = Watchdog::default();
    assert!(!watchdog.check(s, &app.supervisor.beats, NOW + 5 * BEAT).unwrap(), "the pass in memory is the heartbeat");
    assert!(supervisor::signals(s, PROJECT).unwrap().iter().all(|x| x.detector != "self.collector_dead"));
    assert_eq!(app.supervisor.beats.last_ok(PROJECT, ready(s).generation, ready(s).last_ok), Some(NOW + 4 * BEAT),
        "the Supervisor screen's last run");

    let chores = NOW + BEAT + beat::CHORES_EVERY;
    collect_project(&app, &ready(s), || chores).unwrap();
    assert_eq!(ready(s).last_ok, Some(chores), "the chores store the heartbeat");
    assert!(version() > before);
}

#[tokio::test]
async fn ac219_a_silent_collector_is_dead_by_its_last_pass_in_memory() {
    let (_, app) = crate::testutil::app_with_tasks("supervisor-quiet-dead");
    let s = &app.tasks;
    set_enabled(s, PROJECT, true, NOW).unwrap();
    for at in [NOW, NOW + BEAT, NOW + 2 * BEAT] { collect_project(&app, &ready(s), || at).unwrap(); }
    let mut watchdog = Watchdog::default();
    watchdog.check(s, &app.supervisor.beats, NOW + 4 * BEAT).unwrap();
    assert!(supervisor::signals(s, PROJECT).unwrap().is_empty(), "two missed beats since the last pass in memory");
    watchdog.check(s, &app.supervisor.beats, NOW + 5 * BEAT).unwrap();
    let fault = supervisor::signals(s, PROJECT).unwrap().into_iter().find(|x| x.detector == "self.collector_dead").unwrap();
    let heartbeat = Evidence::SupervisorHeartbeat { project: PROJECT.into(), last_ok: Some(NOW + 2 * BEAT) };
    assert_eq!(fault.evidence, [heartbeat], "the evidence names the last pass, stored with it");
    assert_eq!(ready(s).last_ok, Some(NOW + 2 * BEAT));
    collect_project(&app, &ready(s), || NOW + 6 * BEAT).unwrap();
    assert!(!ready(s).reported_dead, "a dead collector's next pass writes, whatever it found");
}

#[tokio::test]
async fn ac213_an_aged_rule_runs_when_its_age_crosses_the_limit_not_every_beat() {
    let (root, app) = crate::testutil::app_with_tasks("supervisor-aged");
    let f = Fixture::in_path(root.join("state/kanban.sqlite"));
    let crosses = NOW + 6 * BEAT;
    f.task("bug", Some("Bug"), "P1", "TODO", crosses - DAY);   // its 1440 minutes are up at `crosses`
    let s = &app.tasks;
    set_enabled(s, PROJECT, true, NOW).unwrap();
    for at in [NOW, NOW + BEAT] { collect_project(&app, &ready(s), || at).unwrap(); }
    assert_eq!(app.supervisor.beats.get(PROJECT, ready(s).generation).unwrap().aged_due, Some(crosses + 1));
    let aged = || supervisor::signals(s, PROJECT).unwrap().iter().any(|x| x.detector == Rule::UserBugAge.id());
    let version = commits(&root);
    let before = version();
    for at in [NOW + 2 * BEAT, NOW + 4 * BEAT, crosses] { collect_project(&app, &ready(s), || at).unwrap(); }
    assert_eq!(version(), before, "an age short of its limit runs nothing");
    assert!(!aged());
    collect_project(&app, &ready(s), || crosses + 1).unwrap();
    assert!(aged(), "the bug's age crossed its limit with no change on the board");
    assert_eq!(app.supervisor.beats.get(PROJECT, ready(s).generation).unwrap().aged_due, None,
        "a P1 bug past its limit has no P0 level hours ahead");
}

/// An owner's ruling, an incident press or a round's finding writes no journal row: its wake runs the chores at once.
#[tokio::test]
async fn ac217_a_wake_runs_the_chores_on_the_next_beat() {
    let (root, app) = crate::testutil::app_with_tasks("supervisor-wake");
    let s = &app.tasks;
    set_enabled(s, PROJECT, true, NOW).unwrap();
    for at in [NOW, NOW + BEAT, NOW + 2 * BEAT] { collect_project(&app, &ready(s), || at).unwrap(); }
    let version = commits(&root);
    let before = version();
    app.supervisor.wake();
    collect_project(&app, &ready(s), || NOW + 3 * BEAT).unwrap();
    assert!(version() > before, "the woken beat wrote");
    assert_eq!(ready(s).last_ok, Some(NOW + 3 * BEAT));
    let quiet = version();
    collect_project(&app, &ready(s), || NOW + 4 * BEAT).unwrap();
    assert_eq!(version(), quiet, "the next beat is quiet again");
}

#[tokio::test]
async fn ac213_a_pass_measured_before_an_account_was_read_writes_nothing() {
    let (_, app) = crate::testutil::app_with_tasks("supervisor-account-read");
    let (store, live) = (&app.tasks, &app.dispatcher.subscriptions);
    set_enabled(store, PROJECT, true, NOW).unwrap();
    let count = |table: &str| store.with(|tx| tx.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap();
    let news = || count("supervisor_changes WHERE source = 'subscriptions'");
    let read = |host: &str, used| assert!(live.heard(host, "claude", vec![Window { minutes: 10080, used, resets_at: None }], NOW, Via::Usage));
    let save = || store.with(|tx| usageask::save(tx, live)).unwrap();
    // Heard, and its save still waits for the store's turn: it counts already.
    read("", 5.0);
    collect_project(&app, &ready(store), || NOW).unwrap();
    assert_eq!((count("supervisor_evaluations"), news()), (0, 0), "the next beat measures anew");
    save();
    assert_eq!(news(), 1, "an account read makes a pass due");

    // Read and saved between a pass's measurement and its commit.
    let project = ready(store);
    let batch = || store.snapshot(SCHEMA, |tx| read_batch(tx, &app, &project, NOW, &Default::default(), true)).unwrap();
    let pending = app.supervisor.sensors.take(PROJECT, project.generation);
    let measured = batch();
    read("devbox", 5.0);
    save();
    assert!(!commit(store, &project, measured, &pending, || NOW).unwrap().0);
    assert_eq!((count("supervisor_evaluations"), news()), (0, 2));
    let measured = batch();
    read("", 6.0);
    save();
    assert_eq!(news(), 2, "more used is the same account");
    assert!(commit(store, &project, measured, &pending, || NOW).unwrap().0);
}
