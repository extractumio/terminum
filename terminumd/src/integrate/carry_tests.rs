// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum-integration.md AC-317: the trees are made where settings.json says, and the candidate's tree follows.

use crate::integrate::engine::tests::{go, queued, queued_with, sh, status, world, Sh};
use super::*;
use crate::integrate::engine::place;
use crate::tasks::integration;
use crate::tasks::integration::Settings;

fn trees(repo: &Path) -> String {
    sh(repo, &["worktree", "list", "--porcelain"])
}

/// AC-317: with a place named, the candidate's and a task's trees are made there and the logs stay in terminum's folder.
#[test]
fn ac317_a_batch_is_built_in_the_named_place() {
    let w = world("trees-named", Settings { verify: "true".into(), check: "true".into(), ..Settings::default() });
    integration::set_trees(Some(w.root.join("build")));
    let a = queued_with(&w, 1, "b.txt", "b\n", true);
    let r = Sh::default();
    go(&w, &r, 1);
    assert!(w.root.join("build/api/verify-1/.git").exists(), "its Verify's tree");
    go(&w, &r, 6);
    assert_eq!(status(&w, &a), "DONE");
    assert!(w.root.join("build/api/tree/.git").exists() && !w.root.join("build/api/verify-1").exists());
    let home = w.root.join("home/integration/api");
    let logs: Vec<String> = std::fs::read_dir(&home).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert!(logs.iter().any(|l| l.starts_with("batch-1.1.check")) && logs.iter().any(|l| l.starts_with("verify-1.")) && !home.join("tree").exists(), "{logs:?}");
}

/// AC-317: a Verify keeps the tree it was started in when terminumd starts again with another place: judged and removed there.
#[test]
fn ac317_a_verify_keeps_the_tree_it_was_started_in() {
    let w = world("trees-kept", Settings { verify: "true".into(), ..Settings::default() });
    integration::set_trees(Some(w.root.join("build")));
    let a = queued_with(&w, 1, "b.txt", "b\n", true);
    let r = Sh::default();
    go(&w, &r, 1);
    integration::set_trees(None);
    go(&w, &r, 5);
    assert_eq!(status(&w, &a), "DONE");
    assert!(!w.root.join("build/api/verify-1").exists(), "removed where it was made");
    assert!(!trees(&w.api).contains("verify-1"));
}

/// AC-317: on one disk the tree made before moves with what its builds left; git knows it at its new place alone.
#[test]
fn ac317_the_tree_moves_with_its_caches_where_git_can() {
    let w = world("trees-move", Settings { check: "true".into(), ..Settings::default() });
    let a = queued(&w, 1, "b.txt", "b\n");
    go(&w, &Sh::default(), 4);
    let before = w.root.join("home/integration/api/tree");
    std::fs::write(w.api.join(".git/info/exclude"), "target\n").unwrap();   // a build's output is ignored, so a batch's clean keeps it
    std::fs::create_dir(before.join("target")).unwrap();
    std::fs::write(before.join("target/built"), b"cache").unwrap();
    integration::set_trees(Some(w.root.join("build")));
    let b = queued(&w, 2, "c.txt", "c\n");
    go(&w, &Sh::default(), 4);
    assert_eq!((status(&w, &a), status(&w, &b)), ("DONE".into(), "DONE".into()));
    assert!(!before.exists() && std::fs::read(w.root.join("build/api/tree/target/built")).unwrap() == b"cache");
    let listed = trees(&w.api);
    assert!(listed.contains("build/api/tree") && !listed.contains("home/integration/api/tree"), "{listed}");
}

/// AC-317: where a tree already stands at the named place (as when git cannot move one to another disk), the tree
/// before is set aside and removed off the loop; one a terminumd that ended left set aside is removed too.
#[test]
fn ac317_a_tree_that_cannot_move_is_removed() {
    let w = world("trees-left", Settings::default());
    let p = place(&w.s, &w.root.join("home"), "api").unwrap();
    let head = sh(&w.api, &["rev-parse", "HEAD"]);
    let (before, tree) = (w.root.join("home/integration/api/tree"), w.root.join("build/api/tree"));
    worktree(&p, before.clone(), &head).unwrap();
    worktree(&p, tree.clone(), &head).unwrap();
    std::fs::write(w.api.join(".git/info/exclude"), "kept\n").unwrap();   // ignored, as a build's output is
    std::fs::write(tree.join("kept"), b"cache").unwrap();
    integration::set_trees(Some(w.root.join("build")));
    let gone = |path: &Path| (0..300).any(|_| { std::thread::sleep(std::time::Duration::from_millis(50)); !path.exists() });
    assert_eq!(tree_at(&p, "api", &head).unwrap(), tree);
    assert!(gone(&before) && gone(&aside(&before)));
    assert!(tree.join("kept").is_file());
    assert!(!trees(&w.api).contains("home/integration/api/tree"));
    std::fs::create_dir_all(aside(&before).join("left")).unwrap();
    tree_at(&p, "api", &head).unwrap();
    assert!(gone(&aside(&before)), "a leftover set aside goes at the next batch");
}

/// AC-317: with no place named the trees are beside their logs, and nothing is carried.
#[test]
fn ac317_no_place_named_keeps_the_trees_in_terminum_s_folder() {
    let home = Path::new("/h");
    assert_eq!(integration::tree_in(home, "api"), integration::tree_before(home, "api"));
    assert_eq!(integration::verify_tree_in(home, "api", 12), Path::new("/h/integration/api/verify-12"));
    assert_eq!(integration::log_in(home, "api", 7, 1, "check"), Path::new("/h/integration/api/batch-7.1.check.log"));
    integration::set_trees(Some("/b".into()));
    assert_eq!(integration::agent_tree_in(home, "api", 8), Path::new("/b/api/agent-8"));
    assert_eq!(integration::verify_log_in(home, "api", 12, "ab"), Path::new("/h/integration/api/verify-12.ab.log"));
}
