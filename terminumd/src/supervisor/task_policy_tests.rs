// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-217, AC-239: the chores' search for tasks a human acted on after the Supervisor touched them.

use serde_json::json;

use crate::tasks::{ops::{self, NewTask, Task, rows}, store::HUMAN};

use super::{DAY, engine_tests::{Fixture, NOW, OTHER, PROJECT}, register, register_tests::{draft, enabled, signal}, task_policy};

fn task(f: &Fixture, project: &str, title: &str) -> Task {
    f.store.with(|tx| ops::create(tx, HUMAN, NewTask { title: title.into(), project: Some(project.into()),
        ..Default::default() }, NOW - 2 * DAY)).unwrap()
}

fn mark(f: &Fixture, t: &Task) {
    f.write("INSERT INTO supervisor_task_marks (task, project) VALUES (?1, ?2)", (&t.key, &t.project));
}

fn fights(f: &Fixture) -> Vec<String> {
    let mut ids = f.store.with(|tx| rows(tx, "SELECT subject_id FROM supervisor_signals
        WHERE detector = 'self.fights' AND state = 'raised'", [], |r| r.get::<_, String>(0))).unwrap();
    ids.sort();
    ids
}

#[test]
fn ac217_ac239_recent_overrides_start_from_the_supervisors_tasks() {
    let f = Fixture::new("recent-overrides");
    enabled(&f, json!({}));
    f.write("INSERT INTO users (id, name, kind, role) VALUES ('supervisor:default', 'Supervisor', 'agent', 'agent'),
        ('supervisor:other', 'Supervisor', 'agent', 'agent')", []);
    let marked = task(&f, PROJECT, "Marked");
    let ranked = task(&f, PROJECT, "Ranked");
    let written = task(&f, PROJECT, "Written on");
    let untouched = task(&f, PROJECT, "Not the Supervisor's");
    let stale = task(&f, PROJECT, "Acted on two days ago");
    let elsewhere = task(&f, OTHER, "Another project's");
    let other_author = task(&f, PROJECT, "Written on by another project's Supervisor");
    mark(&f, &marked);
    mark(&f, &stale);
    mark(&f, &elsewhere);
    signal(&f, "evidence", &ranked.key, 2, 0.2, false);
    f.store.with(|tx| {
        let p = register::open(tx, PROJECT, draft("Ranked problem", &["evidence"]), NOW - 2 * DAY)?;
        task_policy::propose(tx, PROJECT, p, &ranked, None, NOW - 2 * DAY)
    }).unwrap();
    f.event(&written.key, NOW - 2 * DAY, "supervisor:default", "edit", "", None);
    f.event(&other_author.key, NOW - 2 * DAY, "supervisor:other", "edit", "", None);
    for t in [&marked, &ranked, &written, &untouched, &elsewhere, &other_author] {
        f.event(&t.key, NOW - 60, HUMAN, "comment", "A human's word", None);
    }
    f.event(&stale.key, NOW - DAY - 60, HUMAN, "comment", "Too old", None);

    f.store.with(|tx| task_policy::record_recent(tx, PROJECT, NOW)).unwrap();
    let mut want = vec![marked.id.clone(), ranked.id.clone(), written.id.clone()];
    want.sort();
    assert_eq!(fights(&f), want, "a human's action of the last day on a task the Supervisor marked, ranked or wrote on");

    f.store.with(|tx| task_policy::record_recent(tx, PROJECT, NOW + 1)).unwrap();
    assert_eq!(fights(&f), want, "a second pass records the same overrides once");
    f.store.with(|tx| task_policy::record_recent(tx, PROJECT, NOW + DAY)).unwrap();
    assert!(fights(&f).is_empty(), "a day later the overrides resolve");
}

#[test]
fn ac217_the_recent_overrides_never_walk_the_projects_tasks() {
    let f = Fixture::new("recent-overrides-plan");
    let plan = f.store.with(|tx| rows(tx, &format!("EXPLAIN QUERY PLAN {}", task_policy::TOUCHED),
        (PROJECT, NOW), |r| r.get::<_, String>(3))).unwrap();
    assert!(plan.iter().any(|step| step.contains("events USING COVERING INDEX events_author")), "{plan:#?}");
    assert!(!plan.iter().any(|step| step.starts_with("SCAN t") || step.contains("tasks_project")), "{plan:#?}");
}
