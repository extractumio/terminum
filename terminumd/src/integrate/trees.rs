// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The integration queue's worktrees (`terminum-integration.md` §9, AC-317): a candidate's, kept for its caches and
//! moved where settings.json names a place, and any other at a commit.

use std::path::{Path, PathBuf};

use super::engine::Place;
use super::git;
use crate::tasks::integration;

/// The candidate's tree: a worktree of the project's repository, detached, kept for its caches (§9).
pub(super) fn tree_at(p: &Place, project: &str, candidate: &str) -> Result<PathBuf, String> {
    let (tree, before) = (integration::tree_in(&p.home, project), integration::tree_before(&p.home, project));
    if before != tree {
        if before.join(".git").exists() && before.canonicalize().ok() != tree.canonicalize().ok() {
            carry(p, &before, &tree);
        }
        remove_aside(aside(&before));
    }
    worktree(p, tree, candidate).map_err(|e| format!("The candidate's tree could not be made: {e}"))
}

/// Where a tree that could not move waits to be removed, beside where it stood.
fn aside(before: &Path) -> PathBuf {
    before.with_file_name("tree.gone")
}

/// The tree made before settings.json named a place for the trees (AC-317): moved there with its caches where git
/// can (one disk, none standing there yet); else set aside by a rename, for `remove_aside`: none is left behind, and
/// the tree at the named place builds without caches once.
fn carry(p: &Place, before: &Path, tree: &Path) {
    let (from, to) = (before.to_string_lossy(), tree.to_string_lossy());
    if !tree.exists() && std::fs::create_dir_all(tree.parent().unwrap_or(tree)).is_ok() && git::run(&p.repo, &["worktree", "move", &from, &to]).is_ok() {
        return;
    }
    match std::fs::rename(before, aside(before)) {
        Ok(()) => {
            let _ = git::run(&p.repo, &["worktree", "prune"]);
            tracing::info!(event = "integration.tree.left", from = %from, to = %to, "the candidate's tree is made anew where settings.json says; the one before is removed");
        }
        Err(e) => tracing::warn!(event = "integration.tree.left", from = %from, error = %e, "the tree before could not be set aside: it stays"),
    }
}

/// A tree set aside is removed off the integration loop: its builds' caches can be tens of GB. One a terminumd that
/// ended meanwhile left is taken up again at the next batch.
fn remove_aside(gone: PathBuf) {
    static REMOVING: parking_lot::Mutex<Vec<PathBuf>> = parking_lot::Mutex::new(Vec::new());
    if !gone.exists() || REMOVING.lock().contains(&gone) {
        return;
    }
    REMOVING.lock().push(gone.clone());
    std::thread::spawn(move || {
        if let Err(e) = std::fs::remove_dir_all(&gone) {
            tracing::warn!(event = "integration.tree.left", path = %gone.display(), error = %e, "the tree set aside could not be removed");
        }
        REMOVING.lock().retain(|g| *g != gone);
    });
}

/// A detached worktree of the project's repository at `commit`, made or moved there, clean.
pub(super) fn worktree(p: &Place, tree: PathBuf, commit: &str) -> Result<PathBuf, String> {
    let made = if tree.join(".git").exists() {
        git::run(&tree, &["checkout", "--quiet", "--detach", "--force", commit]).and_then(|_| git::run(&tree, &["clean", "-fdq"]))
    } else {
        let _ = git::run(&p.repo, &["worktree", "prune"]);
        std::fs::create_dir_all(tree.parent().unwrap_or(&tree)).map_err(|e| e.to_string())
            .and_then(|()| git::run(&p.repo, &["worktree", "add", "--quiet", "--detach", &tree.to_string_lossy(), commit]))
    };
    made.map(|_| tree)
}

#[cfg(test)]
#[path = "carry_tests.rs"]
mod tests;
