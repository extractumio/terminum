// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Conflicts seen before a Verify (`terminum-integration.md` AC-189): at each beat every entry whose Prepare and
//! Verify has not started is tried by `git merge-tree`, no checkout, on the target as last fetched and on each entry
//! queued before it. One that does not merge with the target returns at once and takes no Verify place; one that
//! does not merge with an entry before it starts no Verify while that entry may still land before it, told once. A
//! Verify that runs is left to end: its pass is what its agent's merge keeps (AC-198). git is asked once for the same
//! commits, outside the store's turn; what it could not say holds nothing back.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::Transaction;

use super::batch::{merge, Conflict, Queued};
use super::engine::{place, target_last, Place};
use super::git::short;
use super::held::IS_HELD;
use super::notices::{asked, changed, conflict};
use super::red_target::HELD;
use super::store::{self as bs, Left};
use crate::tasks::integration_queue::{and_list, queue_of};
use crate::tasks::ops::{self, sql};
use crate::tasks::store::{Store, SCHEMA_VERSION};

/// A queued entry, as the look reads it.
struct Entry {
    project: String,
    q: Queued,
    stage: Option<String>,
    waits: Option<String>,
    told: String,
    /// its Prepare and Verify runs, or ran
    started: bool,
    /// no batch takes it: its task is archived, or it is held as the Boss's work (terminum-boss.md AC-327)
    stays: bool,
}

impl Entry {
    fn judged(&self) -> bool {
        !self.started && self.stage.as_deref() == Some("verifying")
    }
    /// What its entry says it waits for; none says ""
    fn waits(&self) -> &str {
        self.waits.as_deref().unwrap_or_default()
    }
}

/// What a look found for one entry not yet started.
enum Found {
    /// it does not merge with the target, in these files
    Target(Vec<String>),
    /// it does not merge with these entries queued before it (their IDs), in these files
    Behind(Vec<String>, Vec<String>),
    /// nothing stands before it
    Free,
}

/// How an entry's told list names the notice of no Verify yet: again for another commit of its own, which its agent
/// queued anew and which still waits.
fn told_kind(ids: &str, commit: &str) -> String {
    format!("behind {ids} {}", short(commit))
}

impl Found {
    /// Whether the store already says this of `e`: then the look takes no turn of it.
    fn kept(&self, e: &Entry) -> bool {
        match self {
            Found::Target(_) => false,
            Found::Behind(ids, _) => e.waits() == ids.join(" ") && e.told.lines().any(|k| k == told_kind(&ids.join(" "), &e.q.commit)),
            Found::Free => e.waits().is_empty(),
        }
    }
}

/// One look over the projects with integration on: the returned given back, those behind another told, and the
/// entries that may start a Verify at this beat, each task's key with its commit: one queued or queued again
/// since the look read the queue is judged at the next.
pub(super) fn look(store: &Store, home: &Path, now: i64) -> Result<HashMap<String, String>, String> {
    // read without the writer's turn: a queue with nothing new to say costs no write (as the engine's idle beats)
    let rows = store.snapshot(SCHEMA_VERSION, |tx| ops::rows(tx, &format!("SELECT e.project, e.task, t.slug, e.commit_sha, e.stage, e.waits_for, e.told,
            EXISTS (SELECT 1 FROM integration_verifies v WHERE v.task = e.task), t.archived_at IS NOT NULL OR {IS_HELD}
        FROM integration_entries e JOIN tasks t ON t.id = e.task JOIN project_integration i ON i.project = e.project
        WHERE i.is_on = 1 ORDER BY e.project, e.queued_at, t.number"), [],
        |r| Ok(Entry { project: r.get(0)?, q: Queued { task: r.get(1)?, id: r.get(2)?, commit: r.get(3)? }, stage: r.get(4)?, waits: r.get(5)?, told: r.get(6)?,
                       started: r.get(7)?, stays: r.get(8)? })))?;
    let mut free = HashMap::new();
    for queue in rows.chunk_by(|a, b| a.project == b.project).filter(|q| q.iter().any(Entry::judged)) {
        let p = place(store, home, &queue[0].project)?;
        free.extend(look_at(store, &p, queue, now)?.into_iter().map(|e| (e.q.task.clone(), e.q.commit.clone())));
    }
    Ok(free)
}

/// One project's queue, in its order: the entries that may start.
fn look_at<'a>(store: &Store, p: &Place, queue: &'a [Entry], now: i64) -> Result<Vec<&'a Entry>, String> {
    let Some(target) = target_last(p) else { return Ok(queue.iter().filter(|e| e.judged()).collect()) };
    // the files a commit does not merge onto the target in; none: it merges, or git could not say
    let onto = |commit: &str| asked(format!("{}:onto {target} {commit}", p.repo.display()), || merge(&p.repo, &target, commit).map(|r| r.err().unwrap_or_default())).unwrap_or_default();
    let files_of: Vec<Option<HashSet<String>>> = queue.iter().map(|e| changed(&p.repo, &target, &e.q.commit)).collect();
    let mut found: Vec<(&Entry, Found)> = Vec::new();
    for (i, e) in queue.iter().enumerate().filter(|(_, e)| e.judged()) {
        let files = onto(&e.q.commit);
        if !files.is_empty() {
            found.push((e, Found::Target(files)));
            continue;
        }
        let (mut ids, mut files) = (Vec::new(), Vec::new());
        // only an entry that may land before it holds it: not one behind a red target, whose fix is not its own,
        // not one no batch takes, not one that does not merge with the target itself
        for (b, theirs) in queue[..i].iter().zip(&files_of).filter(|(b, _)| b.stage.as_deref() != Some(HELD) && !b.stays) {
            let (Some(mine), Some(theirs)) = (&files_of[i], theirs) else { continue };
            if let Some(both) = conflict(&p.repo, (&b.q.commit, theirs), (&e.q.commit, mine)).filter(|_| onto(&b.q.commit).is_empty()) {
                ids.push(b.q.id.clone());
                files.extend(both);
            }
        }
        files.sort();
        files.dedup();
        found.push((e, if ids.is_empty() { Found::Free } else { Found::Behind(ids, files) }));
    }
    if found.iter().any(|(e, what)| !what.kept(e)) {
        store.with(|tx| found.iter().filter(|(e, what)| !what.kept(e)).try_for_each(|(e, what)| keep(tx, p, &target, e, what, now)))?;
    }
    Ok(found.into_iter().filter(|(_, what)| matches!(what, Found::Free)).map(|(e, _)| e).collect())
}

/// What was found for `e` kept in the store, unless it was queued again, started or gone while git ran: then it is
/// judged at the next look as it is then.
fn keep(tx: &Transaction, p: &Place, target: &str, e: &Entry, what: &Found, now: i64) -> Result<(), String> {
    let still = tx.query_row("SELECT count(*) FROM integration_entries e WHERE e.task = ?1 AND e.commit_sha = ?2 AND e.stage = 'verifying'
        AND NOT EXISTS (SELECT 1 FROM integration_verifies v WHERE v.task = e.task)", (&e.q.task, &e.q.commit), |r| r.get::<_, i64>(0)).map_err(sql)?;
    if still == 0 {
        return Ok(());
    }
    match what {
        Found::Target(files) => bs::give_back(tx, &e.q.task, &bs::conflict_words(&e.q, &Conflict::Target(files.clone()), &p.s, target), Left::Conflict, now),
        Found::Behind(ids, files) => {
            // one that left while git ran is not named: none left, the next look frees it
            let queued = queue_of(tx, &e.project)?;
            let ids: Vec<&str> = ids.iter().map(String::as_str).filter(|id| queued.iter().any(|q| q.id == *id)).collect();
            if ids.is_empty() {
                return Ok(());
            }
            let waits = ids.join(" ");
            bs::waits_for(tx, &e.q.task, Some(&waits))?;
            bs::tell(tx, &e.q.task, &told_kind(&waits, &e.q.commit), &format!("{0} starts no Verify yet: its commit does not merge with {1}, queued before it, in {2}. When one of them lands, {0} returns with the files to merge; when none of them stands before it any more, its Verify starts. Nothing to do until then.", e.q.id, and_list(&ids), files.join(", ")), now)
        }
        Found::Free => bs::waits_for(tx, &e.q.task, None),
    }
}

#[cfg(test)]
#[path = "early_tests.rs"]
mod tests;
