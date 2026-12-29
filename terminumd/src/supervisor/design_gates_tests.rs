// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial

use std::path::Path;

use rusqlite::Transaction;
use serde_json::{Value, json};

use crate::integrate::git;
use crate::tasks::{ops::{self, NewTask, Task, sql}, store::HUMAN};

use super::{
    DAY, design_gates as gates, engine_tests::{Fixture, NOW, PROJECT},
    settings, surfaces::{self, Match, Surfaces, Tier}, verify_review,
};

fn config(f: &Fixture, extra: Value) {
    f.write("INSERT INTO project_supervisor (project,enabled,generation,enabled_at) VALUES (?1,1,1,?2)",
        (PROJECT, NOW - DAY));
    f.store.with(|tx| {
        settings::write(tx, PROJECT, 0, serde_json::from_value(extra).unwrap(), false)?;
        Ok(())
    }).unwrap();
}

fn task(tx: &Transaction, title: &str, at: i64) -> Result<Task, String> {
    ops::create(tx, HUMAN, NewTask { title: title.into(), project: Some(PROJECT.into()), ..NewTask::default() }, at)
}

fn run(repo: &Path, args: &[&str]) -> String { git::run(repo, args).unwrap() }

#[test]
fn ac250_surface_map_preview_and_diff() {
    let f = Fixture::new("surface-preview");
    config(&f, json!({"charter":{"surfaces":{"t3":["db/**/schema?.sql"]}}}));
    let root = f.path.parent().unwrap();
    run(root, &["init", "-q", "-b", "main"]);
    run(root, &["config", "user.name", "Fixture"]);
    run(root, &["config", "user.email", "fixture@example.test"]);
    let migrations = root.join("db/migrations");
    std::fs::create_dir_all(&migrations).unwrap();
    std::fs::write(migrations.join("schema1.sql"), "CREATE TABLE data (id int);\n").unwrap();
    run(root, &["add", "db"]);
    run(root, &["commit", "-qm", "Initial data"]);
    let base = run(root, &["rev-parse", "HEAD"]);
    let (addition, incompatible) = f.store.with(|tx| {
        let a = task(tx, "Add a migration", NOW - DAY)?;
        let b = task(tx, "Change a migration", NOW - DAY)?;
        let absent = task(tx, "Fix a label", NOW - DAY)?;
        let outside = task(tx, "Retired work", NOW - 45 * DAY)?;
        for t in [&a, &b, &absent] {
            ops::place(tx, HUMAN, t, "DONE", NOW - DAY / 2)?;
        }
        ops::place(tx, HUMAN, &outside, "DONE", NOW - 40 * DAY)?;
        Ok((a, b))
    }).unwrap();
    run(root, &["switch", "-qc", "new-migration"]);
    std::fs::write(migrations.join("schema2.sql"), "CREATE TABLE log (id int);\n").unwrap();
    run(root, &["add", "db"]);
    run(root, &["commit", "-qm", "Add migration"]);
    run(root, &["switch", "-q", "main"]);
    run(root, &["merge", "-q", "--no-ff", "new-migration", "-m", &format!("Integrate {}", addition.id)]);
    let first = run(root, &["rev-parse", "HEAD"]);
    run(root, &["switch", "-qc", "changed-migration", &base]);
    std::fs::write(migrations.join("schema1.sql"), "CREATE TABLE data (key text);\n").unwrap();
    run(root, &["commit", "-qam", "Rename a saved field"]);
    run(root, &["switch", "-q", "main"]);
    run(root, &["merge", "-q", "--no-ff", "changed-migration", "-m", &format!("Integrate {}", incompatible.id)]);
    let last = run(root, &["rev-parse", "HEAD"]);
    f.write("INSERT INTO integration_batches (project, number, tasks, base_sha, candidate_sha, state, created_at, ended_at)
        VALUES (?1, 1, ?2, ?3, ?4, 'ended', ?5, ?5)",
        (PROJECT, json!([addition.key, incompatible.key]).to_string(), &base, &last, NOW - DAY / 2));
    let candidate = Surfaces { t3: vec!["db/**/schema?.sql".into()], ..Default::default() };
    assert_eq!(candidate.classify(&surfaces::changes(root, &base, &first).unwrap()).unwrap().tier, Tier::T2);
    assert_eq!(candidate.classify(&surfaces::changes(root, &first, &last).unwrap()).unwrap().tier, Tier::T3);
    let history = || f.store.with(|tx| surfaces::history(tx, PROJECT, NOW, &candidate)).unwrap();
    let result = surfaces::preview(&candidate, root, history());
    assert_eq!((result.sampled, result.without_diff, result.t2, result.t3), (3, 1, 1, 1));
    assert!(surfaces::preview(&Surfaces::default(), root, history()).empty);

    // AC-251: the active task's dirty worktree has T3 evidence before its first commit.
    run(root, &["update-ref", "refs/remotes/origin/main", &last]);
    let work = root.join("review-first");
    run(root, &["worktree", "add", "-q", "--detach", work.to_str().unwrap(), &last]);
    std::fs::write(work.join("db/migrations/schema1.sql"), "CREATE TABLE data (key blob);\n").unwrap();
    f.write("UPDATE projects SET dir = ?2 WHERE id = ?1", (PROJECT, root.to_str().unwrap()));
    let t = f.store.with(|tx| task(tx, "Adjust stored data", NOW)).unwrap();
    let session = "tmux:local:fixture:%8";
    f.write("UPDATE tasks SET status = 'IN PROGRESS', session_key = ?2 WHERE id = ?1", (&t.key, session));
    let mut tree = crate::integrate::notices::Tree {
        task: t.key.clone(), id: t.id.clone(), project: PROJECT.into(), dir: work, session: "wrong".into(), working: true,
    };
    surfaces::observe_trees(&f.store, std::slice::from_ref(&tree), NOW).unwrap();
    assert!(f.store.with(|tx| gates::get(tx, &t.key)).unwrap().is_none());
    tree.session = session.into();
    surfaces::observe_trees(&f.store, &[tree], NOW).unwrap();
    assert!(f.store.with(|tx| ops::history(tx, &t.id)).unwrap().to_string().contains("Design first:"));

}

/// AC-251: a review reads a design its agent committed whole, never a half-written file.
#[test]
fn ac251_a_design_is_reviewed_once_its_files_are_committed() {
    let f = Fixture::new("design-of");
    config(&f, json!({"charter":{"surfaces":{"t2":["api/**"]}}}));
    let root = f.path.parent().unwrap();
    f.write("UPDATE projects SET dir = ?2 WHERE id = ?1", (PROJECT, root.to_str().unwrap()));
    run(root, &["init", "-q", "-b", "main"]);
    run(root, &["config", "user.name", "Fixture"]);
    run(root, &["config", "user.email", "fixture@example.test"]);
    run(root, &["commit", "-q", "--allow-empty", "-m", "Start"]);
    let base = run(root, &["rev-parse", "HEAD"]);
    run(root, &["update-ref", "refs/remotes/origin/main", &base]);
    let tree = root.join("work");
    run(root, &["worktree", "add", "-q", "--detach", tree.to_str().unwrap(), &base]);
    let of = |scope: &[&str], queued: Option<&str>, tree: Option<&Path>, submitted: Option<&str>| {
        let scope: Vec<String> = scope.iter().map(|p| p.to_string()).collect();
        surfaces::design_of(&f.store, PROJECT, &scope, queued, tree, submitted).unwrap().map(|c| (c.base, c.head, c.paths))
    };
    const ROUTE: &[&str] = &["api/route.txt"];
    std::fs::create_dir_all(tree.join("api")).unwrap();
    std::fs::write(tree.join("api/route.txt"), "half").unwrap();
    assert_eq!(of(ROUTE, None, Some(&tree), None), None, "a file being written");
    run(&tree, &["add", "api"]);
    run(&tree, &["commit", "-qm", "The route"]);
    let head = run(&tree, &["rev-parse", "HEAD"]);
    let design = Some((base.clone(), head.clone(), vec!["api/route.txt".to_string()]));
    assert_eq!(of(ROUTE, None, Some(&tree), None), design);
    assert_eq!(of(&["api/other.txt"], None, Some(&tree), Some(&head)), None, "a commit without a file the task was seen to change is not its design");
    std::fs::write(tree.join("notes.txt"), "loose").unwrap();
    assert_eq!(of(ROUTE, None, Some(&tree), None), design, "a loose file no other part relies on");
    std::fs::write(tree.join("api/more.txt"), "half").unwrap();
    assert_eq!(of(ROUTE, None, Some(&tree), Some(&head)), None, "its agent writes on");
    assert_eq!(of(ROUTE, Some(&head), Some(&tree), None), design, "what is queued is whole");
    assert_eq!(of(ROUTE, None, Some(root), Some(&head)), design, "its session shows no tree: what Verify refused");
    assert_eq!((of(ROUTE, None, Some(root), None), of(ROUTE, None, None, None)), (None, None));

    // the walk: what the diff holds by now, a file taken back included, and a commit queued before any walk saw its tree
    let at_work = |title: &str, status: &str| {
        let t = f.store.with(|tx| task(tx, title, NOW)).unwrap();
        f.write("UPDATE tasks SET status = ?2, session_key = ?1 WHERE id = ?1", (&t.key, status));
        t
    };
    let t = at_work("Change the route", "IN PROGRESS");
    let walked = crate::integrate::notices::Tree { task: t.key.clone(), id: t.id.clone(), project: PROJECT.into(), dir: tree.clone(), session: t.key.clone(), working: true };
    let gate = |t: &Task| f.store.with(|tx| gates::get(tx, &t.key)).unwrap().unwrap();
    let walk = || { surfaces::observe_trees(&f.store, std::slice::from_ref(&walked), NOW).unwrap(); gate(&t).scope };
    for _ in 0..2 {
        std::fs::write(tree.join("api/more.txt"), "half").unwrap();
        run(&tree, &["add", "api"]);
        assert_eq!(walk(), ["api/more.txt", "api/route.txt"]);
        run(&tree, &["rm", "-qf", "api/more.txt"]);
        assert_eq!(walk(), ["api/route.txt"], "taken back");
    }
    f.write("UPDATE supervisor_design_gates SET status = 'closed' WHERE task = ?1", [&t.key]);
    walk();
    assert_eq!(gate(&t).status, "waiting", "taken up again after its gate closed");
    let quick = at_work("Change it quickly", "INTEGRATION");
    f.write("INSERT INTO integration_entries (task, project, commit_sha, result, author, queued_at) VALUES (?1, ?2, ?3, '', 'human', ?4)", (&quick.key, PROJECT, &head, NOW));
    surfaces::observe_trees(&f.store, &[], NOW).unwrap();
    assert_eq!((gate(&quick).scope, gate(&quick).tier), (vec!["api/route.txt".to_string()], 2));
}

fn hit(tier: Tier, existing_review: bool) -> Match {
    Match { tier, existing_review, paths: vec!["api/revisions.sql".into()] }
}

fn review() -> gates::Record {
    serde_json::from_value(json!({"verdict":"approved","compatibility":"Previous clients work.",
        "rejected_advice":"Remove the old route | Existing clients still use it."})).unwrap()
}

fn brief() -> gates::Brief {
    serde_json::from_value(json!({"design_note":"Version the document.", "migration":"Read both versions.",
        "rollback":"Write the older version during rollout.", "paths":"api/revisions.sql"})).unwrap()
}

#[test]
fn ac251_design_first_and_verify_requires_review_record() {
    let f = Fixture::new("review-record");
    config(&f, json!({"charter":{"surfaces":{"t3":["api/**"],"t3_terms":["saved format"]}}}));
    f.agent("architect");
    f.store.with(|tx| {
        let early = task(tx, "Revise the saved format", NOW)?;
        let clear = task(tx, "Revise the unsaved format", NOW)?;
        assert!(gates::get(tx, &early.key)?.is_some());
        assert!(gates::get(tx, &clear.key)?.is_none());
        assert!(ops::history(tx, &early.id)?.to_string().contains("Design first:"));
        gates::brief(tx, &early, HUMAN, &brief(), NOW)?;
        assert!(crate::tasks::attrs::lists_of(tx, &early.key)?["blocked_by"].as_array().unwrap().is_empty());

        let contract = task(tx, "Change the route contract", NOW)?;
        assert!(verify_review::check_evidence(tx, &contract, None, "empty", NOW)?.is_none());
        for attempt in ["one", "two"] {
            let error = verify_review::check_evidence(tx, &contract, Some(hit(Tier::T2, true)), attempt, NOW)?.unwrap();
            assert!(error.contains("an approved design review") && error.contains("Integrate again once it is approved"), "{error}");
            assert!(verify_review::missed(tx, &contract.key, attempt)?);
        }
        assert_eq!(gates::get(tx, &contract.key)?.unwrap().deadline, NOW, "what was submitted is reviewed now");
        let history = ops::history(tx, &contract.id)?.to_string();
        assert_eq!(history.matches("did not pass Verify").count(), 1);
        let reviewer = ops::pool_user_id("architect");
        assert!(gates::record(tx, &contract, HUMAN, "its own", &review(), NOW).is_err(), "its owner names who reviewed it");
        gates::record(tx, &contract, &reviewer, "another", &review(), NOW)?;
        for attempt in ["three", "four"] {
            assert!(verify_review::check_evidence(tx, &contract, Some(hit(Tier::T2, true)), attempt, NOW + 1)?.is_none());
            assert!(!verify_review::missed(tx, &contract.key, attempt)?);
        }
        assert!(ops::history(tx, &contract.id)?.to_string().contains("Existing clients still use it."));
        Ok(())
    }).unwrap();
}

/// AC-251: a T3 design completes on an approved review and the owner's own approval.
#[test]
fn ac251_t3_needs_a_review_and_the_owners_choice() {
    let f = Fixture::new("review-owner");
    f.agent("architect");
    config(&f, json!({"charter":{"surfaces":{"t3":["api/**"]}}}));
    f.store.with(|tx| {
        let t = task(tx, "Evolve the data format", NOW)?;
        gates::observe(tx, &t, hit(Tier::T3, true), true, NOW)?;
        gates::brief(tx, &t, HUMAN, &brief(), NOW)?;
        let (reviewer, paths) = (ops::pool_user_id("architect"), vec!["api/revisions.sql".to_string()]);
        gates::record(tx, &t, &reviewer, "another", &review(), NOW)?;
        gates::advance(tx, NOW + 1)?;
        let gate = gates::get(tx, &t.key)?.unwrap();
        assert_eq!(gates::missing(tx, &gate, &paths)?, Some(gates::Missing::Owner));
        let card = gate.blocker.as_ref().unwrap();
        let answer = json!({"choice":{"question":gate.question, "option":"approve"}});
        let forged = ops::log(tx, card, &reviewer, "comment", "A forged choice.", Some(&answer), NOW + 2)?;
        assert!(gates::missing(tx, &gate, &paths)?.is_some());
        tx.execute("DELETE FROM events WHERE id = ?1", [forged]).map_err(sql)?;
        ops::log(tx, card, HUMAN, "comment", "Selected option: approve.", Some(&answer), NOW + 2)?;
        assert!(gates::missing(tx, &gate, &paths)?.is_none());
        gates::advance(tx, NOW + 3)?;
        let changed = Match { paths: vec!["api/other.sql".into()], ..hit(Tier::T3, true) };
        let refused = verify_review::check_evidence(tx, &t, Some(changed), "scope", NOW + 4)?.unwrap();
        assert!(refused.contains("a design review of the files it changes by now") && refused.contains("give the design"), "{refused}");
        gates::advance(tx, NOW + 5)?;
        let gate = gates::get(tx, &t.key)?.unwrap();
        assert_eq!((gate.status.as_str(), gate.question.is_some()), ("waiting", true), "it waits for its new design; what the owner signed stays theirs");
        // the file taken back, the signature holds: nobody is asked again
        gates::observe(tx, &t, hit(Tier::T3, true), true, NOW + 6)?;
        gates::advance(tx, NOW + 7)?;
        assert_eq!((gates::get(tx, &t.key)?.unwrap().status.as_str(), gates::missing(tx, &gate, &paths)?), ("closed", None));
        Ok(())
    }).unwrap();
}
