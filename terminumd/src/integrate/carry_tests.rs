// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum-integration.md AC-317: the candidate's tree follows the place settings.json names for the trees.

use super::tests::{sh, world};
use super::*;

fn trees(repo: &Path) -> String {
    sh(repo, &["worktree", "list", "--porcelain"])
}

/// AC-317: on one disk the tree moves with what its builds left; git knows it at its new place alone.
#[test]
fn ac317_the_tree_moves_with_its_caches_where_git_can() {
    let w = world("carry-move", Default::default());
    let p = place(&w.s, &w.root.join("home"), "api").unwrap();
    let head = sh(&w.api, &["rev-parse", "HEAD"]);
    let (before, tree) = (w.root.join("home/integration/api/tree"), w.root.join("build/api/tree"));
    worktree(&p, before.clone(), &head).unwrap();
    std::fs::write(w.api.join(".git/info/exclude"), "target\n").unwrap();   // a build's output is ignored, so a batch's clean keeps it
    std::fs::create_dir(before.join("target")).unwrap();
    std::fs::write(before.join("target/built"), b"cache").unwrap();
    carry(&p, &before, &tree);
    assert!(!before.exists() && std::fs::read(tree.join("target/built")).unwrap() == b"cache");
    let listed = trees(&w.api);
    assert!(listed.contains("build/api/tree") && !listed.contains("home/integration/api/tree"), "{listed}");
    assert_eq!(worktree(&p, tree.clone(), &head).unwrap(), tree, "and is used as it stands");
    assert!(tree.join("target/built").is_file(), "its ignored caches stay");
}

/// AC-317: where a tree already stands at the new place (or git cannot move it), the old one is removed, none left behind.
#[test]
fn ac317_a_tree_that_cannot_move_is_removed() {
    let w = world("carry-left", Default::default());
    let p = place(&w.s, &w.root.join("home"), "api").unwrap();
    let head = sh(&w.api, &["rev-parse", "HEAD"]);
    let (before, tree) = (w.root.join("home/integration/api/tree"), w.root.join("build/api/tree"));
    worktree(&p, before.clone(), &head).unwrap();
    worktree(&p, tree.clone(), &head).unwrap();
    std::fs::write(before.join("left"), b"untracked").unwrap();
    std::fs::write(tree.join("kept"), b"cache").unwrap();
    carry(&p, &before, &tree);
    assert!(!before.exists() && tree.join("kept").is_file());
    assert!(!trees(&w.api).contains("home/integration/api/tree"));
}

/// AC-317: the logs stay in terminum's folder, wherever the trees are; with no place named, the trees are beside them.
#[test]
fn ac317_logs_stay_in_terminum_s_folder() {
    let home = Path::new("/h");
    assert_eq!(integration::log_in(home, "api", 7, 1, "check"), Path::new("/h/integration/api/batch-7.1.check.log"));
    assert_eq!(integration::verify_log_in(home, "api", 12, "ab"), Path::new("/h/integration/api/verify-12.ab.log"));
    assert_eq!(integration::tree_before(home, "api"), None, "none named: nothing to carry");
}
