// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-212: firing and non-firing fixtures for the review-gate, owner-choice and Bug-cluster queries.

use serde_json::json;

use super::engine_tests::{Fixture, NOW, PROJECT};
use super::probe_arch::{Architecture, Changed};
use super::{DAY, Evidence, evaluate, probes};

fn run(f: &Fixture, name: &str) -> (Vec<(String, f64)>, Vec<&'static str>) {
    let evaluation = evaluate(&f.store, PROJECT, NOW, &[Fixture::detector(name)]).unwrap();
    let checked = &evaluation.detectors[0];
    (checked.findings.iter().map(|found| (found.subject_id.clone(), found.measure.value)).collect(), checked.unavailable.clone())
}

fn configured(f: &Fixture, integration: bool) {
    f.write("UPDATE projects SET dir = ?1 WHERE id = ?2", (f.path.parent().unwrap().to_str().unwrap(), PROJECT));
    f.write("INSERT INTO project_supervisor (project, enabled, generation, enabled_at) VALUES (?1, 1, 1, ?2)", (PROJECT, NOW - 9 * DAY));
    let pack = json!({"charter": {"surfaces": {"t2": ["src/store/**"], "t3": ["src/auth/**"]}}});
    f.save_settings(pack).unwrap();
    f.integration(integration);
}

fn gate(f: &Fixture, task: &str, tier: u8, opened: i64) {
    f.task(task, Some("Feature"), "P2", "IN PROGRESS", opened - 10);
    f.write("INSERT INTO supervisor_design_gates (task, project, tier, evidence, scope, existing_review, opened, deadline)
        VALUES (?1, ?2, ?3, 'src/store/kept.rs', '[]', 0, ?4, 0)", (task, PROJECT, tier, opened));
}

#[test]
fn ac212_surface_touches_fire_on_tasks_matching_t2_or_t3_in_the_window() {
    let f = Fixture::new("surface-unmapped");
    assert_eq!(run(&f, "arch.surface_touched").1, ["No T2 or T3 surface is configured."]);

    let f = Fixture::new("surface-touched");
    configured(&f, true);
    assert!(run(&f, "arch.surface_touched").0.is_empty(), "no gate, no touch");
    gate(&f, "old-touch", 3, NOW - 30 * DAY);
    gate(&f, "store-touch", 2, NOW - DAY);
    gate(&f, "auth-touch", 3, NOW - 2 * DAY);
    let (fired, unavailable) = run(&f, "arch.surface_touched");
    assert!(unavailable.is_empty());
    assert_eq!(fired, [("auth-touch".into(), 3.0), ("store-touch".into(), 2.0)], "an older touch is outside the window");
}

#[test]
fn ac212_review_missing_fires_on_verify_and_on_a_task_done_without_its_review() {
    let f = Fixture::new("review-missing-off");
    configured(&f, false);
    f.task("landed", Some("Feature"), "P2", "DONE", NOW - 3 * DAY);
    let supervisor = f.store.with(|tx| crate::roles::supervisor::author(tx, PROJECT)).unwrap();
    f.event("landed", NOW - DAY, &supervisor, "comment", "It is DONE without an approved design review",
        Some(json!({"design_gate": "review_missing", "landed": true})));
    assert_eq!(run(&f, "arch.review_missing").0, [("landed".into(), 1.0)], "with integration off too");

    let f = Fixture::new("review-missing");
    configured(&f, true);
    f.task("reviewed", Some("Feature"), "P2", "INTEGRATION", NOW - 3 * DAY);
    f.event("reviewed", NOW - DAY, "dispatcher", "comment", "design first",
        Some(json!({"notice": true, "design_gate": "design_first"})));
    assert!(run(&f, "arch.review_missing").0.is_empty(), "a design-first notice is not a Verify miss");
    f.task("unreviewed", Some("Feature"), "P2", "INTEGRATION", NOW - 3 * DAY);
    let notice = f.event("unreviewed", NOW - DAY, "dispatcher", "comment", "T3 Verify needs a review",
        Some(json!({"notice": true, "design_gate": "review_missing", "review_condition": "T3: a review"})));
    let evaluation = evaluate(&f.store, PROJECT, NOW, &[Fixture::detector("arch.review_missing")]).unwrap();
    let found = &evaluation.detectors[0].findings;
    assert_eq!((found.len(), found[0].subject_id.as_str()), (1, "unreviewed"));
    assert_eq!(found[0].evidence, [Evidence::Events(notice)]);
}

fn ask(f: &Fixture, task: &str, at: i64, kind: &str, chosen: &str) {
    let question = f.event(task, at, "agent:pool:agent", "comment", "Which way?", Some(json!({"questions": true, "question": {"kind": kind,
        "options": [{"id": "keep", "label": "Keep"}, {"id": "drop", "label": "Drop"}], "recommended": "keep"}})));
    f.event(task, at + 1, "human", "comment", "Selected option.", Some(json!({"choice": {"question": question, "option": chosen}})));
}

#[test]
fn ac212_rubber_stamp_counts_a_kind_s_latest_recommended_choices_in_a_row() {
    let f = Fixture::new("rubber-stamp");
    assert_eq!(run(&f, "owner.rubber_stamp").1, ["No answered question with options is retained."]);
    f.agent("agent");
    f.task("asking", Some("Feature"), "P2", "WAIT FOR HUMAN", NOW - 20 * DAY);
    for i in 0..4 { ask(&f, "asking", NOW - 10 * DAY + i * 10, "operational", "keep"); }
    ask(&f, "asking", NOW - 9 * DAY, "strategic", "keep");
    assert!(run(&f, "owner.rubber_stamp").0.is_empty(), "four in a row is under the streak of five");
    ask(&f, "asking", NOW - 8 * DAY, "operational", "keep");
    assert_eq!(run(&f, "owner.rubber_stamp").0, [("operational".into(), 5.0)], "the other kind keeps its own streak");
    ask(&f, "asking", NOW - 7 * DAY, "operational", "drop");
    assert!(run(&f, "owner.rubber_stamp").0.is_empty(), "choosing another option ends the streak");

    // several questions answered at once count as one choice: the recommended option of each, or not
    let several = |at: i64, followed: bool| {
        let question = f.event("asking", at, "agent:pool:agent", "comment", "Which ways?", Some(json!({"questions": true, "question": {"kind": "strategic",
            "decisions": [{"options": [{"id": "keep", "label": "Keep"}], "recommended": "keep"}, {"options": [{"id": "fri", "label": "Friday"}], "recommended": "fri"}]}})));
        f.event("asking", at + 1, "human", "comment", "Selected options.", Some(json!({"choice": {"question": question, "options": ["keep", "fri"], "recommended": followed}})));
    };
    for i in 0..4 { several(NOW - 6 * DAY + i * 10, true); }
    assert_eq!(run(&f, "owner.rubber_stamp").0, [("strategic".into(), 5.0)], "each question's recommended option, taken together, is one more in the streak");
    several(NOW - 5 * DAY, false);
    assert!(run(&f, "owner.rubber_stamp").0.is_empty(), "another option on any of them ends the streak");

    // a question of one option (Dispatcher's Go on) offers no choice: it counts neither way
    let f = Fixture::new("rubber-stamp-one");
    f.agent("agent");
    f.task("asking", Some("Feature"), "P2", "WAIT FOR HUMAN", NOW - 20 * DAY);
    for i in 0..5 {
        let question = f.event("asking", NOW - 6 * DAY + i * 10, "dispatcher", "comment", "Go on?", Some(json!({"questions": true,
            "question": {"kind": "operational", "options": [{"id": "without-api-9", "label": "Go on without API-9"}], "recommended": "without-api-9"}})));
        f.event("asking", NOW - 6 * DAY + i * 10 + 1, "human", "comment", "Selected option.", Some(json!({"choice": {"question": question, "option": "without-api-9"}})));
    }
    assert_eq!(run(&f, "owner.rubber_stamp").1, ["No answered question with options is retained."], "five presses of the only key are no habit");

    let f = Fixture::new("rubber-stamp-old");
    f.agent("agent");
    f.task("asking", Some("Feature"), "P2", "WAIT FOR HUMAN", NOW - 90 * DAY);
    for i in 0..5 { ask(&f, "asking", NOW - 60 * DAY + i * 10, "operational", "keep"); }
    assert!(run(&f, "owner.rubber_stamp").0.is_empty(), "a streak whose kind was last answered before the window is no habit now");
}

#[test]
fn ac212_bug_cluster_counts_distinct_fix_commits_per_folder() {
    let f = Fixture::new("bug-cluster");
    configured(&f, true);
    assert_eq!(run(&f, "arch.bug_cluster").1, ["Git architecture observations are unavailable."]);
    let change = |at, path: &str, fix| Changed { at, path: path.into(), churn: 4, fix, commit: format!("{at}") };
    let arch = Architecture { since: NOW - 90 * DAY, changes: vec![
        change(NOW - DAY, "src/store/a.rs", true), change(NOW - DAY, "src/store/b.rs", true),
        change(NOW - 2 * DAY, "src/store/a.rs", true), change(NOW - 3 * DAY, "src/store/c.rs", true),
        change(NOW - 30 * DAY, "src/ui/a.js", true), change(NOW - DAY, "src/ui/a.js", true),
        Changed { commit: "same-second".into(), ..change(NOW - DAY, "src/store/d.rs", true) },
        change(NOW - 2 * DAY, "src/ui/b.js", false), change(NOW - 3 * DAY, "src/ui/c.js", false),
        change(NOW - DAY + 1, "docs/specs/a.md", true), change(NOW - DAY + 2, "docs/specs/b.md", true),
        change(NOW - DAY + 3, "docs/specs/a.md", true), change(NOW - DAY + 4, "docs/specs/c.md", true),
        change(NOW - DAY + 5, "docs/specs/a.md", true),
    ], ..Architecture::default() };
    probes::tests::publish_sample(&f, probes::ARCH, NOW - 10, serde_json::to_string(&arch).unwrap());
    let (fired, unavailable) = run(&f, "arch.bug_cluster");
    assert!(unavailable.is_empty(), "{unavailable:?}");
    assert_eq!(fired, [("src/store".into(), 4.0)],
        "a commit's files count once, another commit in its second counts; feature commits, older fixes and specs do not count");
}

// AC-212: the hotspot and Bug-cluster rankings take the line cap's source list by its file endings, so a page
// is no header, a script with no ending is no source, and a spec or guide is never ranked.
#[test]
fn ac212_source_files_are_the_line_caps_list() {
    use super::probe_arch::source_file;
    for path in ["a.rs", "web/a.html", "inc/a.h", "x.sh", "web/test/e2e.mjs", "ui/a.d.ts"] { assert!(source_file(path), "{path}"); }
    for path in ["docs/specs/a.md", "docs/USAGE.md", "Makefile", "Cargo.lock", "a.rs.orig", "A.RS"] { assert!(!source_file(path), "{path}"); }
}

// TERM-1237: one evaluation decodes a retained Architecture sample once, for every rule and window that reads it.
#[test]
fn ac212_an_evaluation_decodes_each_architecture_sample_once() {
    let f = Fixture::new("arch-once");
    configured(&f, true);
    let sample = |since| serde_json::to_string(&Architecture { since, ..Architecture::default() }).unwrap();
    probes::tests::publish_sample(&f, probes::ARCH, NOW - 3 * DAY, sample(1));
    probes::tests::publish_sample(&f, probes::ARCH, NOW - 10, sample(2));
    f.store.snapshot(super::SCHEMA, |tx| {
        let reads = super::evaluation::Reads::default();
        let (id, first) = reads.architecture(tx, PROJECT, NOW)?.unwrap();
        let (again, second) = reads.architecture(tx, PROJECT, NOW - 5)?.unwrap();
        assert_eq!(id, again);
        assert!(std::rc::Rc::ptr_eq(&first, &second), "the same sample is not decoded again");
        let (older, decoded) = reads.architecture(tx, PROJECT, NOW - DAY)?.unwrap();
        assert!(older != id && decoded.since == 1, "another window's own sample is decoded");
        assert!(reads.architecture(tx, PROJECT, NOW - 10 * DAY)?.is_none(), "no fresh sample, none");
        Ok(())
    }).unwrap();
}
