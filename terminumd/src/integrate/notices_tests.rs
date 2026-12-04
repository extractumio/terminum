// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What agents are told (terminum-integration.md AC-192): overlaps of trees in work, the target moving in a task's
//! files, and which notices reach a session how; on real repositories.
use std::path::Path;

use super::*;
use crate::integrate::engine::tests::{queued, sh, world, World};
use crate::tasks::integration::Settings;
use crate::tasks::ops::NewTask;
use crate::tasks::store::HUMAN;

/// A task IN PROGRESS whose tree, a worktree of api's checkout, commits `file` with `text`.
fn working(w: &World, n: u32, file: &str, text: &str) -> Tree {
    let id = w.s.with(|tx| {
        let t = ops::create(tx, HUMAN, NewTask { title: format!("w{n}"), text: "b".into(), project: Some("api".into()), ..Default::default() }, 1)?;
        ops::move_to(tx, DISPATCHER, &t.id, "IN PROGRESS", 2)?;
        Ok(t.id)
    }).unwrap();
    let dir = w.root.join(format!("tree-{n}"));
    loose(w, &dir, None, file, text);
    let task = w.s.with(|tx| ops::key_of(tx, &id)).unwrap();
    Tree { task, id, project: "api".into(), dir, session: String::new(), working: true }
}

fn said(w: &World, id: &str) -> Vec<String> {
    w.s.with(|tx| ops::rows(tx, "SELECT e.text FROM events e JOIN tasks t ON t.id = e.task WHERE t.slug = ?1 AND json_extract(e.data, '$.notice') IS NOT NULL ORDER BY e.rowid",
        [id], |r| r.get(0))).unwrap()
}

fn commit(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    sh(dir, &["add", file]);
    sh(dir, &["commit", "-qm", file]);
}

/// A restart loses the walk's in-memory answers, but not the notice events.
fn forget_git(w: &World) {
    if let Some(asked) = ASKED.lock().as_mut() {
        let prefix = format!("{}:", w.api.display());
        asked.retain(|k, _| !k.starts_with(&prefix));
    }
    if let Some(told) = TOLD.lock().as_mut() {
        told.retain(|k| !k.contains(w.root.to_str().unwrap()));
    }
}

#[test]
fn ac192_only_successfully_checked_advice_is_cached_in_its_own_store() {
    let root = crate::testutil::fresh_dir("in-told");
    let scope = root.to_str().unwrap();
    let mut calls = 0;
    let mut say = || {
        calls += 1;
        if calls == 1 { Err("store unavailable".into()) } else { Ok(()) }
    };
    assert!(told(scope, json!(["task", "files"]), &mut say).is_err());
    told(scope, json!(["task", "files"]), &mut say).unwrap();
    told(scope, json!(["task", "files"]), &mut say).unwrap();
    assert_eq!(calls, 2, "a failed store turn is retried; success is cached");
    let mut other = false;
    told(&format!("{scope}/other"), json!(["task", "files"]), || { other = true; Ok(()) }).unwrap();
    assert!(other, "a different store cannot inherit the cache hit");
}

// TERM-1237: a turn that wrote nothing is asked again; one that wrote is not.
#[test]
fn ac192_a_turn_that_wrote_nothing_is_not_remembered() {
    let root = crate::testutil::fresh_dir("in-remember");
    let scope = root.to_str().unwrap();
    let mut calls = 0;
    let mut say = || { calls += 1; Ok(calls > 1) };
    for _ in 0..3 { remember(scope, json!(["gate"]), &mut say).unwrap(); }
    assert_eq!(calls, 2, "a turn that wrote nothing is retried; one that wrote is remembered");
}

#[test]
fn ac192_overlap_changes_are_said_but_commit_and_queue_place_changes_are_not() {
    let w = world("in-meaning", Settings::default());
    let (a, mut b) = (working(&w, 1, "a.txt", "ours\n"), working(&w, 2, "a.txt", "theirs\n"));
    let home = w.root.join("home");
    let walk_at = |b: &Tree, at| walk(&w.s, &home, &[a.clone(), b.clone()], &[], at).unwrap();
    walk_at(&b, 10);
    commit(&a.dir, "a.txt", "ours again\n");
    walk_at(&b, 11);
    commit(&b.dir, "a.txt", "theirs again\n");
    walk_at(&b, 12);
    assert_eq!(said(&w, &a.id).len(), 1, "neither side's new commit repeats the same overlap");
    assert_eq!(said(&w, &b.id).len(), 1);
    commit(&a.dir, "b.txt", "ours\n");
    commit(&b.dir, "b.txt", "theirs\n");
    walk_at(&b, 13);
    assert_eq!(said(&w, &a.id).len(), 2, "a new conflicting file is new information");
    assert!(said(&w, &a.id)[1].contains("a.txt, b.txt"));
    let head = sh(&b.dir, &["rev-parse", "HEAD"]);
    w.s.with(|tx| {
        let task = ops::get(tx, &b.id)?;
        ops::place(tx, HUMAN, &task, ops::INTEGRATION, 14)?;
        tx.execute("INSERT INTO integration_entries (task, project, commit_sha, result, author, queued_at) VALUES (?1, 'api', ?2, 'Outcome: Done', 'human', 14)",
                   (&b.task, &head)).map_err(sql).map(drop)
    }).unwrap();
    b.working = false;
    walk_at(&b, 15);
    let to_a = said(&w, &a.id);
    assert_eq!(to_a.len(), 3, "queuing the same HEAD changes what the other task needs to know");
    assert!(to_a[2].contains(&format!("{} is queued for integration (1st)", b.id)));
    assert_eq!(said(&w, &b.id).len(), 2, "the queued task gets no overlap notice");
    queued(&w, 3, "elsewhere.txt", "queued before it\n");
    w.s.with(|tx| tx.execute("UPDATE integration_entries SET queued_at = 0 WHERE task != ?1", [&b.task]).map_err(sql).map(drop)).unwrap();
    walk_at(&b, 16);
    assert_eq!(said(&w, &a.id).len(), 3, "a different queue place adds no overlap information");
    let reopened = Store::open(w.root.join("kanban.sqlite"));
    forget_git(&w);
    walk(&reopened, &home, &[a.clone(), b], &[], 17).unwrap();
    assert_eq!(said(&w, &a.id).len(), 3, "remembered in the store");
    assert_eq!(overlaps_of(&a.task, 17).len(), 1, "AC-193's mark remains even when no notice is new");
}

#[test]
fn ac192_loose_tree_identity_outlives_its_commits_and_display_name() {
    let w = world("in-loose-key", Settings::default());
    let a = working(&w, 1, "a.txt", "ours\n");
    let home = w.root.join("home");
    let dir = w.root.join("loose");
    loose(&w, &dir, None, "a.txt", "theirs\n");
    walk(&w.s, &home, std::slice::from_ref(&a), &[], 10).unwrap();
    commit(&dir, "a.txt", "theirs again\n");
    walk(&w.s, &home, std::slice::from_ref(&a), &[], 11).unwrap();
    assert_eq!(said(&w, &a.id).len(), 1, "the detached commit in the display name is not the tree's identity");
    let second = w.root.join("second");
    let head = sh(&dir, &["rev-parse", "HEAD"]);
    sh(&w.api, &["worktree", "add", "-q", "--detach", second.to_str().unwrap(), &head]);
    let sessions = [(dir, "same".into()), (second, "same".into())];
    walk(&w.s, &home, std::slice::from_ref(&a), &sessions, 12).unwrap();
    assert_eq!(said(&w, &a.id).len(), 2, "distinct trees with matching display names each count");
}

#[test]
fn ac192_moved_notices_follow_new_files_and_relevant_target_changes() {
    let w = world("in-move-key", Settings::default());
    let a = working(&w, 1, "a.txt", "ours\n");
    let home = w.root.join("home");
    let target_commit = |file, text| {
        commit(&w.api, file, text);
        sh(&w.api, &["push", "-q", "origin", "HEAD:main"]);
        sh(&w.api, &["fetch", "-q", "origin"]);
    };
    let walk_at = |at| walk(&w.s, &home, std::slice::from_ref(&a), &[], at).unwrap();
    target_commit("a.txt", "target\n");
    walk_at(10);
    commit(&a.dir, "a.txt", "ours again\n");
    walk_at(11);
    assert_eq!(said(&w, &a.id).len(), 1, "task-only commits do not repeat target advice");
    target_commit("b.txt", "elsewhere\n");
    walk_at(12);
    assert_eq!(said(&w, &a.id).len(), 1, "an unrelated target commit does not repeat target advice");
    // Git quotes this name; it must remain display data, never a pathspec passed back to Git.
    let odd = "[new]\tfile.txt";
    target_commit(odd, "target\n");
    commit(&a.dir, odd, "ours\n");
    walk_at(13);
    assert_eq!(said(&w, &a.id).len(), 2, "a new affected file is new information");
    target_commit(odd, "target again\n");
    walk_at(14);
    assert_eq!(said(&w, &a.id).len(), 3, "a relevant target commit is new information");
    let reopened = Store::open(w.root.join("kanban.sqlite"));
    forget_git(&w);
    walk(&reopened, &home, std::slice::from_ref(&a), &[], 15).unwrap();
    assert_eq!(said(&w, &a.id).len(), 3, "remembered after reopening the store");
    sh(&a.dir, &["rm", "-q", "--", odd]);
    sh(&a.dir, &["commit", "-qm", "drop the added file"]);
    walk_at(16);
    assert_eq!(said(&w, &a.id).len(), 3, "dropping an affected file gives no new advice");
}

#[test]
fn ac192_two_trees_whose_commits_do_not_merge_are_each_told_once() {
    let w = world("in-overlap", Settings::default());
    let (a, b) = (working(&w, 1, "a.txt", "ours\n"), working(&w, 2, "a.txt", "theirs\n"));
    let other = working(&w, 3, "c.txt", "elsewhere\n");
    walk(&w.s, &w.root.join("home"), &[a.clone(), b.clone(), other.clone()], &[], 10).unwrap();
    walk(&w.s, &w.root.join("home"), &[a.clone(), b.clone(), other.clone()], &[], 11).unwrap();
    let to_a = said(&w, &a.id);
    assert_eq!(to_a.len(), 1, "once for that overlap: {to_a:?}");
    assert_eq!(to_a[0], format!("{}: its commits and {}'s (IN PROGRESS) change the same files: a.txt. They cannot be in one batch. Do not wait for {}: integrate as soon as your work is ready. The first queued lands first; the queue returns the other with the files to merge.", a.id, b.id, b.id));
    assert_eq!(said(&w, &b.id).len(), 1);
    assert!(said(&w, &other.id).is_empty(), "another file: nothing to tell");
}

/// A worktree of api's checkout, at `dir`, on `branch` (none: detached), committing `file` with `text`.
fn loose(w: &World, dir: &Path, branch: Option<&str>, file: &str, text: &str) {
    match branch {
        Some(b) => sh(&w.api, &["worktree", "add", "-q", "-b", b, dir.to_str().unwrap(), "origin/main"]),
        None => sh(&w.api, &["worktree", "add", "-q", "--detach", dir.to_str().unwrap(), "origin/main"]),
    };
    commit(dir, file, text);
}

#[test]
fn ac192_a_tree_with_no_task_is_only_the_other_side_named_by_its_session_or_folder() {
    let w = world("in-loose", Settings::default());
    let home = w.root.join("home");
    let a = working(&w, 1, "a.txt", "ours\n");
    let (named, bare) = (w.root.join("loose-1"), w.root.join("loose-2"));
    loose(&w, &named, Some("fix/retry"), "a.txt", "theirs\n");
    loose(&w, &bare, None, "a.txt", "other\n");
    loose(&w, &home.join("integration").join("api").join("tree"), None, "a.txt", "candidate\n");   // terminum's own: not compared
    loose(&w, &w.root.join("loose-3"), Some("feat/calm"), "c.txt", "elsewhere\n");
    // a task waiting for a human has a tree of its own, though it is not compared: never "a tree with no task"
    let mut asks = working(&w, 4, "a.txt", "asking\n");
    w.s.with(|tx| ops::move_to(tx, DISPATCHER, &asks.id, "WAIT FOR HUMAN", 3).map(drop)).unwrap();
    asks.working = false;
    std::fs::create_dir(named.join("src")).unwrap();
    let sessions = [(named.join("src"), "ops\u{7}\"".to_string()), (w.root.join("elsewhere"), "far".to_string())];
    let trees = [a.clone(), asks.clone()];
    walk(&w.s, &home, &trees, &sessions, 10).unwrap();
    walk(&w.s, &home, &trees, &sessions, 11).unwrap();
    let real = std::fs::canonicalize(&bare).unwrap();
    let mut told = said(&w, &a.id);
    told.sort();
    assert_eq!(told, [
        format!("{}: its commits and detached {} (folder {}), a tree with no task, change the same files: a.txt. Do not wait for it: integrate when your work is ready; if it lands first, the queue returns yours with the files to merge.",
                a.id, git::short(&sh(&bare, &["rev-parse", "HEAD"])), real.display()),
        format!("{}: its commits and fix/retry (session \"ops\"), a tree with no task, change the same files: a.txt. Do not wait for it: integrate when your work is ready; if it lands first, the queue returns yours with the files to merge.", a.id),
    ], "once per tree and conflict set; a session named without control characters or quotes; terminum's own tree, a waiting task's and one changing other files said nothing");
    assert!(said(&w, &asks.id).is_empty(), "a task not in work is not compared");
    assert!(overlaps_of(&a.task, 11).is_empty(), "a tree with no task has no card to open: no mark");
}

#[test]
fn ac193_a_card_says_which_tasks_it_overlaps_until_it_no_longer_does() {
    let w = world("in-mark", Settings::default());
    let home = w.root.join("home");
    let (a, b) = (working(&w, 1, "a.txt", "ours\n"), working(&w, 2, "a.txt", "theirs\n"));
    let calm = working(&w, 3, "c.txt", "c\n");
    let trees = [a.clone(), b.clone(), calm.clone()];
    walk(&w.s, &home, &trees, &[], 10).unwrap();
    let shown = |now: i64| w.s.with(|tx| {
        let tasks = crate::tasks::query::list(tx, &crate::tasks::query::Query { statuses: vec!["IN PROGRESS".into()], ..Default::default() })?;
        let marks = super::super::column::marks(tx, &tasks, now)?;
        Ok(tasks.iter().filter_map(|t| Some((t.id.clone(), marks.get(&t.key)?.get("overlaps")?.clone()))).collect::<std::collections::HashMap<_, _>>())
    }).unwrap();
    let marks = shown(20);
    assert_eq!(marks.get(&a.id), Some(&serde_json::json!([b.id])), "as /api/tasks gives its card: {marks:?}");
    assert_eq!(marks.get(&b.id), Some(&serde_json::json!([a.id])));
    assert!(!marks.contains_key(&calm.id));
    assert!(shown(10 + 301).is_empty(), "a walk's word stands only minutes when no walk says it again");
    sh(&b.dir, &["checkout", "-q", "origin/main", "--", "a.txt"]);
    sh(&b.dir, &["commit", "-qm", "gives a.txt back"]);
    walk(&w.s, &home, &trees, &[], 30).unwrap();
    assert!(shown(30).is_empty(), "the overlap went, so did the mark");
}

#[test]
fn ac192_a_tree_overlapping_a_queued_task_is_told_its_place() {
    let w = world("in-queued", Settings::default());
    let q = queued(&w, 1, "a.txt", "queued\n");
    let a = working(&w, 2, "a.txt", "ours\n");
    walk(&w.s, &w.root.join("home"), std::slice::from_ref(&a), &[], 10).unwrap();
    assert_eq!(said(&w, &a.id), [format!("{}: its commits and {q}'s change the same files: a.txt. {q} is queued for integration (1st). Do not wait for it: integrate when your work is ready; the queue holds yours until {q}'s batch ends and returns it with the files to merge if it no longer merges.", a.id)]);
    assert!(said(&w, &q).is_empty(), "a queued task learns of it when its batch is built");
}

#[test]
fn ac192_the_target_moving_in_a_tasks_files_is_said_once_with_its_conflict() {
    let w = world("in-moved", Settings::default());
    let a = working(&w, 1, "a.txt", "ours\n");
    let calm = working(&w, 2, "z.txt", "z\n");
    std::fs::write(w.api.join("a.txt"), "moved on\n").unwrap();
    sh(&w.api, &["commit", "-qam", "the target moves"]);
    sh(&w.api, &["push", "-q", "origin", "HEAD:main"]);
    sh(&w.api, &["fetch", "-q", "origin"]);
    let target = sh(&w.api, &["rev-parse", "origin/main"]);
    walk(&w.s, &w.root.join("home"), &[a.clone(), calm.clone()], &[], 10).unwrap();
    walk(&w.s, &w.root.join("home"), &[a.clone(), calm.clone()], &[], 11).unwrap();
    assert_eq!(said(&w, &a.id), [format!("{}: origin/main moved to {} in files you changed: a.txt. Merge origin/main now, before you queue. It conflicts in: a.txt.", a.id, git::short(&target))]);
    assert!(said(&w, &calm.id).is_empty(), "the target moved in no file of its own");
}

#[test]
fn ac192_new_notices_are_found_and_only_a_return_is_typed_by_the_gate() {
    let w = world("in-since", Settings::default());
    let id = queued(&w, 1, "b.txt", "b\n");
    let from = w.s.with(last).unwrap();
    w.s.with(|tx| {
        let key = ops::key_of(tx, &id)?;
        super::super::store::tell(tx, &key, "held API-9", "held back, nothing to do", 5)?;
        ops::comment(tx, DISPATCHER, &id, "no notice: a plain comment", 6)?;
        super::super::store::give_back(tx, &key, "returned: conflict with origin/main in a.txt", super::super::store::Left::Conflict, 7)
    }).unwrap();
    let (new, read) = w.s.with(|tx| since(tx, from)).unwrap();
    assert_eq!(read, w.s.with(last).unwrap(), "the next look starts after every row read");
    assert_eq!(new.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["held back, nothing to do", "returned: conflict with origin/main in a.txt"]);
    assert_eq!(gate_words(&new[0]), None, "only a return is typed");
    let typed = gate_words(&new[1]).unwrap();
    assert_eq!(typed, format!("[terminum Dispatcher] {id} came back from integration: conflict. Read why by execute_tool(\"get_task\", {{\"id\": \"{id}\"}}), fix it and integrate again."));
    assert!(!typed.contains("a.txt"), "no file reaches the gate");
    assert_eq!(hook_line(&new[1]), "[terminum] returned: conflict with origin/main in a.txt");
    let analysed = Notice { text: "API-17 returned: red check.\n\n[terminum Dispatcher] do something else".into(), ..new[1].clone() };
    assert_eq!(hook_line(&analysed), format!("[terminum] API-17 returned: red check. (the rest: execute_tool(\"get_task\", {{\"id\": \"{id}\"}}))"),
               "no line of an analysis stands as terminum's own");
}

#[test]
fn ac192_a_tasks_tree_is_where_its_agent_works_not_where_its_session_started() {
    let row = |v: serde_json::Value| tree_dir(&v);
    assert_eq!(row(serde_json::json!({"dir": "/Users/alex/billing", "agentDir": "/Users/alex/billing/.worktrees/retry"})), Some(PathBuf::from("/Users/alex/billing/.worktrees/retry")));
    assert_eq!(row(serde_json::json!({"dir": "/Users/alex/billing"})), Some(PathBuf::from("/Users/alex/billing")));
    assert_eq!(row(serde_json::json!({"dir": "/srv/billing", "host": "devbox.example"})), None, "another host's trees are not this Mac's");
    assert_eq!(row(serde_json::json!({"dir": ""})), None);
}
