// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Conflicts seen before a Verify (`terminum-integration.md` AC-189): at each beat every entry whose Prepare and
//! Verify has not started is tried by `git merge-tree`, no checkout, on the target as last fetched and on each entry
//! queued before it. One that does not merge with the target returns at once and takes no Verify place; one that
//! does not merge with an entry before it starts no Verify while that entry may still land before it, told once. A
//! Verify that runs is left to end: its pass is what its agent's merge keeps (AC-198). git is asked once for the same
//! commits, outside the store's turn; what it could not say holds nothing back.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::batch::{merge, Conflict, Queued};
use super::engine::place;
use super::git::{self, short};
use super::notices::{asked, changed, conflict};
use super::red_target::HELD;
use super::store::{self as bs, Left};
use crate::tasks::integration;
use crate::tasks::integration_queue::and_list;
use crate::tasks::ops::{self, sql};
use crate::tasks::store::{Store, SCHEMA_VERSION};

/// The stage of an entry that waits for its Prepare and Verify.
const VERIFYING: &str = "verifying";

/// A queued entry, as the look reads it.
struct Entry {
    q: Queued,
    stage: Option<String>,
    waits: Option<String>,
    /// its Prepare and Verify runs, or ran
    started: bool,
    /// its task archived: no batch takes it
    archived: bool,
}

impl Entry {
    fn judged(&self) -> bool {
        !self.started && self.stage.as_deref() == Some(VERIFYING)
    }
}

/// What a look found for one entry not yet started.
enum Found {
    /// it does not merge with the target at this commit, in these files
    Target(String, Vec<String>),
    /// it does not merge with these entries queued before it (their IDs), in these files
    Behind(Vec<String>, Vec<String>),
    /// nothing stands before it; `true`: its entry still says it waits
    Free(bool),
}

/// One look over the projects with integration on: the returned given back, those behind another told, and the
/// entries that may start a Verify at this beat, each a task's key and its commit: one queued or queued again
/// since the look read the queue is judged at the next.
pub(super) fn look(store: &Store, home: &Path, now: i64) -> Result<HashSet<(String, String)>, String> {
    // read without the writer's turn: a queue with nothing to judge costs no write (as the engine's idle beats)
    let rows = store.snapshot(SCHEMA_VERSION, |tx| ops::rows(tx, "SELECT e.project, e.task, t.slug, e.commit_sha, e.stage, e.waits_for,
            EXISTS (SELECT 1 FROM integration_verifies v WHERE v.task = e.task), t.archived_at IS NOT NULL
        FROM integration_entries e JOIN tasks t ON t.id = e.task JOIN project_integration i ON i.project = e.project
        WHERE i.is_on = 1 ORDER BY e.project, e.queued_at, t.number", [],
        |r| Ok((r.get::<_, String>(0)?, Entry { q: Queued { task: r.get(1)?, id: r.get(2)?, commit: r.get(3)? }, stage: r.get(4)?, waits: r.get(5)?, started: r.get(6)?, archived: r.get(7)? }))))?;
    let mut free = HashSet::new();
    let mut rows = rows.into_iter().peekable();
    while let Some((project, first)) = rows.next() {
        let mut queue = vec![first];
        while let Some((_, e)) = rows.next_if(|(p, _)| *p == project) {
            queue.push(e);
        }
        if queue.iter().any(Entry::judged) {
            free.extend(look_at(store, home, &project, &queue, now)?);
        }
    }
    Ok(free)
}

/// One project's queue, in its order: the entries that may start.
fn look_at(store: &Store, home: &Path, project: &str, queue: &[Entry], now: i64) -> Result<Vec<(String, String)>, String> {
    let all = || queue.iter().filter(|e| e.judged()).map(|e| (e.q.task.clone(), e.q.commit.clone())).collect();
    let p = place(store, home, project)?;
    let Some((remote, branch)) = integration::target_parts(&p.s.target) else { return Ok(all()) };
    let Ok(target) = git::run(&p.repo, &["rev-parse", &format!("refs/remotes/{remote}/{branch}")]) else { return Ok(all()) };
    // the files a commit does not merge onto the target in; none: it merges, or git could not say
    let onto = |commit: &str| asked(format!("{}:onto {target} {commit}", p.repo.display()), || merge(&p.repo, &target, commit).map(|r| r.err().unwrap_or_default())).unwrap_or_default();
    let mut files_of: HashMap<&str, Option<HashSet<String>>> = HashMap::new();
    let mut found: Vec<(&Entry, Found)> = Vec::new();
    for (i, e) in queue.iter().enumerate().filter(|(_, e)| e.judged()) {
        let files = onto(&e.q.commit);
        if !files.is_empty() {
            found.push((e, Found::Target(target.clone(), files)));
            continue;
        }
        let (mut ids, mut files) = (Vec::new(), Vec::new());
        // only an entry that may land before it holds it: not one behind a red target, whose fix is not its own,
        // not an archived one, which no batch takes, not one that does not merge with the target itself
        for b in queue[..i].iter().filter(|b| b.stage.as_deref() != Some(HELD) && !b.archived) {
            for commit in [&e.q.commit, &b.q.commit] {
                files_of.entry(commit).or_insert_with(|| changed(&p.repo, &target, commit));
            }
            let (Some(mine), Some(theirs)) = (&files_of[e.q.commit.as_str()], &files_of[b.q.commit.as_str()]) else { continue };
            if let Some(both) = conflict(&p.repo, (&b.q.commit, theirs), (&e.q.commit, mine), &target).filter(|_| onto(&b.q.commit).is_empty()) {
                ids.push(b.q.id.clone());
                files.extend(both);
            }
        }
        files.sort();
        files.dedup();
        found.push((e, if ids.is_empty() { Found::Free(e.waits.as_deref().is_some_and(|w| !w.is_empty())) } else { Found::Behind(ids, files) }));
    }
    if found.iter().any(|(_, what)| !matches!(what, Found::Free(false))) {
        store.with(|tx| found.iter().try_for_each(|(e, what)| keep(tx, &p.s, e, what, now)))?;
    }
    Ok(found.iter().filter(|(_, what)| matches!(what, Found::Free(_))).map(|(e, _)| (e.q.task.clone(), e.q.commit.clone())).collect())
}

/// What was found for `e` kept in the store, unless it was queued again, started or gone while git ran: then it is
/// judged at the next look as it is then.
fn keep(tx: &rusqlite::Transaction, s: &integration::Settings, e: &Entry, what: &Found, now: i64) -> Result<(), String> {
    let still = tx.query_row("SELECT count(*) FROM integration_entries e WHERE e.task = ?1 AND e.commit_sha = ?2 AND e.stage = ?3
        AND NOT EXISTS (SELECT 1 FROM integration_verifies v WHERE v.task = e.task)", (&e.q.task, &e.q.commit, VERIFYING), |r| r.get::<_, i64>(0)).map_err(sql)?;
    if still == 0 {
        return Ok(());
    }
    let waits = |waits: Option<&str>| tx.execute("UPDATE integration_entries SET waits_for = ?2 WHERE task = ?1", (&e.q.task, waits)).map(drop).map_err(sql);
    match what {
        Found::Target(at, files) => bs::give_back(tx, &e.q.task, &bs::conflict_words(&e.q, &Conflict::Target(files.clone()), s, at), Left::Conflict, now),
        Found::Behind(ids, files) => {
            // one that left while git ran is not named: none left, the next look frees it
            let queued: Vec<String> = ops::rows(tx, "SELECT t.slug FROM integration_entries e JOIN tasks t ON t.id = e.task WHERE e.project = (SELECT project FROM integration_entries WHERE task = ?1)", [&e.q.task], |r| r.get(0))?;
            let ids: Vec<&str> = ids.iter().map(String::as_str).filter(|id| queued.iter().any(|q| q == id)).collect();
            if ids.is_empty() {
                return Ok(());
            }
            waits(Some(&ids.join(" ")))?;
            // told again for another commit of its own: its agent queued it anew and it still waits
            bs::tell(tx, &e.q.task, &format!("behind {} {}", ids.join(" "), short(&e.q.commit)), &format!("{0} starts no Verify yet: its commit does not merge with {1}, queued before it, in {2}. When one of them lands, {0} returns with the files to merge; when none of them stands before it any more, its Verify starts. Nothing to do until then.", e.q.id, and_list(&ids), files.join(", ")), now)
        }
        Found::Free(true) => waits(None),
        Found::Free(false) => Ok(()),
    }
}

#[cfg(test)]
#[path = "early_tests.rs"]
mod tests;
