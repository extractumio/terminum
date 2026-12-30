// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The hold on the Boss's work in the queue (`terminum-boss.md` AC-327): a commit queued by a run the Boss started, a
//! session it wrote to, or of a task it made, lands only once the owner released that very commit on the page, where
//! their landings reach production. Kept by commit (`boss_commits`), whoever queues it and whatever becomes of its entry:
//! one that replaces it, carries it, or changes the same lines (`copied`) is held too. Judged as a batch is chosen, and
//! again just before it is published.

use std::collections::HashSet;
use std::path::Path;

use axum::extract::{Path as Of, State};
use axum::response::Response;
use axum::Json;
use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use super::batch::Queued;
use super::copied::{self, Changes};
use super::engine::{again, not_published, Place};
use super::git::{output as git, run, short};
use super::store as bs;
use crate::app::Shared;
use crate::boss::{led, wakes};
use crate::tasks::integration::{local_dir, target_of};
use crate::tasks::ops::{self, sql, Task};
use crate::tasks::store::{Store, HUMAN, SCHEMA_VERSION};

/// What a held entry's card, its agent and the Boss are told.
pub(crate) const HELD: &str = "Held: the Boss's work; the owner releases it";

/// Whether entry `e` of `integration_entries` is held: its commit, or one it carries, is the Boss's work and not released,
/// and the owner did not say that a landing does not reach production.
pub(crate) const IS_HELD: &str = concat!("(", led::reaches!("e.project"), "
    AND NOT EXISTS (SELECT 1 FROM boss_commits bc WHERE bc.project = e.project AND bc.commit_sha = e.commit_sha AND bc.released_at IS NOT NULL)
    AND EXISTS (SELECT 1 FROM boss_commits bc WHERE bc.project = e.project AND bc.commit_sha IN (e.commit_sha, e.carries) AND bc.released_at IS NULL))");

/// Task `t`'s `commit` is queued from `caller`, before it takes the place of the one its entry has, if any: kept as the
/// Boss's work where it is, or where the one it replaces was, or carried it. One that changed the same lines only leaves
/// nothing behind: the new one is judged by its own. A commit already kept stays as it is, released or not.
pub(crate) fn queued(tx: &Transaction, t: &Task, commit: &str, caller: led::Place) -> Result<(), String> {
    let was = || tx.query_row("SELECT c.why FROM integration_entries e JOIN boss_commits c ON c.project = e.project AND c.commit_sha IN (e.commit_sha, iif(e.same_in IS NULL, e.carries, NULL))
        WHERE e.task = ?1 ORDER BY c.commit_sha = e.commit_sha DESC LIMIT 1", [&t.key], |r| r.get(0)).optional().map_err(sql);
    let why: Option<String> = match led::work(tx, t, caller)? { Some(why) => Some(why), None => was()? };
    let Some(why) = why else { return Ok(()) };
    tx.execute("INSERT INTO boss_commits (project, commit_sha, task, why) VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING", (&t.project, commit, &t.key, why)).map(drop).map_err(sql)
}

/// What is held of a queued entry.
pub(crate) struct Held {
    pub commit: String,
    /// why, in words, naming the task whose commit it carries, or changes the same lines as
    pub why: String,
}

/// Task `key`'s hold in the queue, if it is held.
pub(crate) fn of(tx: &Transaction, key: &str) -> Result<Option<Held>, String> {
    tx.query_row(&format!("SELECT e.commit_sha, c.why, c.commit_sha <> e.commit_sha, t.slug, e.same_in FROM integration_entries e
        JOIN boss_commits c ON c.project = e.project AND c.commit_sha IN (e.commit_sha, e.carries) AND c.released_at IS NULL
        LEFT JOIN tasks t ON t.id = c.task WHERE e.task = ?1 AND {IS_HELD} ORDER BY c.commit_sha = e.commit_sha DESC LIMIT 1"), [key], |r| {
        let (commit, why, by_another, of, same): (String, String, bool, Option<String>, Option<String>) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?);
        let of = of.as_deref().unwrap_or("another task");
        let why = match same {
            _ if !by_another => why,
            Some(file) => format!("it changes the same lines of {file} as {of}'s commit, and {why}"),
            None => format!("it carries {of}'s commit, and {why}"),
        };
        Ok(Held { commit, why })
    }).optional().map_err(sql)
}

/// Refused while task `t` is held: no agent's call takes it out of the queue, nor makes it go on.
pub(crate) fn keeps(tx: &Transaction, t: &Task) -> Result<(), String> {
    match of(tx, &t.key)? {
        Some(_) => Err(format!("{} is in the integration queue. {HELD}: only they release it or take it out, on the board.", t.id)),
        None => Ok(()),
    }
}

/// The Boss's work that is not released, and the commits the owner released, in one project; nothing where a landing does
/// not reach production.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Work {
    held: Vec<String>,
    released: HashSet<String>,
}

pub(super) fn work(tx: &Transaction, project: &str) -> Result<Work, String> {
    if !led::reaches_production(tx, project)? {
        return Ok(Work::default());
    }
    let all = ops::rows(tx, "SELECT commit_sha, released_at IS NOT NULL FROM boss_commits WHERE project = ?1 ORDER BY commit_sha", [project], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))?;
    let (released, held): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, released)| *released);
    Ok(Work { held: held.into_iter().map(|(sha, _)| sha).collect(), released: released.into_iter().map(|(sha, _)| sha).collect() })
}

/// The held commit another waits with, and the file where they change the same lines; none: its history has it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct By {
    pub commit: String,
    pub same_in: Option<String>,
}

/// A queue parted by the hold: what may land, and what may not, each with the commit that holds it.
#[derive(Default)]
pub(super) struct Parted {
    pub free: Vec<Queued>,
    pub held: Vec<(Queued, By)>,
}

/// Parts `queue` by what each commit would bring onto `target`: one whose history holds a commit of `work`, or that changes
/// what one would, waits with it, unless the owner released it as it is.
pub(super) fn part(repo: &Path, target: &str, queue: Vec<Queued>, work: &Work) -> Result<Parted, String> {
    let (mut parted, mut look) = (Parted::default(), Look::new(repo, target, work));
    for q in queue {
        // one that is not there merges into nothing, and stops no other's landing: whatever is built is judged again
        let free = work.held.is_empty() || work.released.contains(&q.commit) || !there(repo, &q.commit)?;
        match if free { None } else { look.by(&q.commit)? } {
            Some(by) => parted.held.push((q, by)),
            None => parted.free.push(q),
        }
    }
    Ok(parted)
}

/// `work` as it stands beside `target`.
struct Look<'a> {
    repo: &'a Path,
    target: &'a str,
    work: &'a Work,
    /// what each held commit would change there, read once it is asked for
    held: Option<Vec<(&'a str, Changes)>>,
}

impl<'a> Look<'a> {
    fn new(repo: &'a Path, target: &'a str, work: &'a Work) -> Look<'a> {
        Look { repo, target, work, held: None }
    }

    /// What holds `commit`, if anything does.
    fn by(&mut self, commit: &str) -> Result<Option<By>, String> {
        match brought(self.repo, self.target, self.work, commit)?.into_iter().next() {
            Some(commit) => Ok(Some(By { commit, same_in: None })),
            None => self.same(&copied::onto(self.repo, self.target, commit)?),
        }
    }

    /// The held commit that changes what `changes` do, if any.
    fn same(&mut self, changes: &Changes) -> Result<Option<By>, String> {
        if self.held.is_none() {
            self.held = Some(self.unlanded()?);
        }
        Ok(self.held.iter().flatten().find_map(|(sha, theirs)| Some(By { commit: sha.to_string(), same_in: Some(theirs.shared_with(changes)?.to_string()) })))
    }

    /// The held commits that the target does not have, and what each would change: one git has no more changes nothing.
    fn unlanded(&self) -> Result<Vec<(&'a str, Changes)>, String> {
        let mut revs = vec!["--ignore-missing"];
        revs.extend(self.work.held.iter().map(String::as_str));
        revs.extend(["--not", self.target]);
        let new = listed(self.repo, &revs, "what is held", self.target)?;
        self.work.held.iter().filter(|sha| new.contains(sha.as_str())).map(|sha| Ok((sha.as_str(), copied::onto(self.repo, self.target, sha)?))).collect()
    }
}

fn there(repo: &Path, commit: &str) -> Result<bool, String> {
    Ok(git(repo, &["cat-file", "-e", &format!("{commit}^{{commit}}")])?.status.success())
}

/// Those of `work` that are held and that `commit` would bring onto `target` by its history: what the target has landed,
/// whoever brought it.
fn brought(repo: &Path, target: &str, work: &Work, commit: &str) -> Result<Vec<String>, String> {
    let new = listed(repo, &[&format!("{target}..{commit}")], short(commit), target)?;
    Ok(work.held.iter().filter(|sha| new.contains(sha.as_str())).cloned().collect())
}

/// The commits `git rev-list` names by `revs`, `what` beside `target`. What git could not say is an error, never a none.
fn listed(repo: &Path, revs: &[&str], what: &str, target: &str) -> Result<HashSet<String>, String> {
    let said = run(repo, &[&["rev-list"], revs].concat()).map_err(|e| format!("git could not compare {what} with {}: {e}", target.trim_start_matches("refs/remotes/")))?;
    Ok(said.lines().map(str::to_string).collect())
}

/// What stands between a green `candidate` and its publish.
#[derive(Debug, PartialEq)]
pub(super) enum Stop {
    /// of its tasks some are held now: it is built anew without them
    Tasks,
    /// it holds a held commit no task of it brought: a fix is one, carries it, or changes the same lines
    Fix(By),
    /// the batch, or what is held, changed while git ran: the next beat judges anew
    Changed,
}

/// Judged just before a publish, from the store as it is then: a commit of the batch may be held since it was chosen, as
/// the owner said what production is, or its history's was queued.
pub(super) fn stop(store: &Store, repo: &Path, b: &bs::Batch, target: &str) -> Result<Option<Stop>, String> {
    let seen = |tx: &Transaction| Ok((bs::by_id(tx, b.id)?.state, bs::queued_of(tx, b)?, work(tx, &b.project)?));
    let was = store.snapshot(SCHEMA_VERSION, seen)?;
    let stop = judged(repo, b, target, &was.1, &was.2)?;
    Ok(stop.or(if was.0 == b.state && store.snapshot(SCHEMA_VERSION, seen)? == was { None } else { Some(Stop::Changed) }))
}

fn judged(repo: &Path, b: &bs::Batch, target: &str, queue: &[Queued], work: &Work) -> Result<Option<Stop>, String> {
    if work.held.is_empty() {
        return Ok(None);
    }
    let mut look = Look::new(repo, target, work);
    for fix in &b.fixes {
        // picked anew onto each target, by another name: what it is stands on the commit its agent gave, and its own
        // change alone is picked
        let by = if work.held.contains(fix) { Some(By { commit: fix.clone(), same_in: None }) } else { look.same(&copied::between(repo, &format!("{fix}^"), fix)?)? };
        if let Some(by) = by {
            return Ok(Some(Stop::Fix(by)));
        }
    }
    // what its tasks bring by commits the owner released as they are
    let mut released = HashSet::new();
    for q in queue {
        if work.released.contains(&q.commit) {
            released.extend(brought(repo, target, work, &q.commit)?);
        } else if look.by(&q.commit)?.is_some() {
            return Ok(Some(Stop::Tasks));
        }
    }
    let candidate = b.candidate.as_deref().unwrap_or_default();
    Ok(brought(repo, target, work, candidate)?.into_iter().find(|sha| !released.contains(sha)).map(|commit| Stop::Fix(By { commit, same_in: None })))
}

/// A green candidate that holds the Boss's work, not released, is not published: it is built anew without the tasks that
/// bring it; where a fix does, a human decides.
pub(super) fn stopped(store: &Store, p: &Place, b: &bs::Batch, stop: Stop, target: &str, now: i64) -> Result<(), String> {
    match stop {
        Stop::Changed => Ok(()),
        Stop::Tasks => again(store, p, b, target, now),
        Stop::Fix(By { commit, same_in }) => {
            let does = same_in.map_or_else(|| "is, or carries,".to_string(), |file| format!("changes the same lines of {file} as"));
            not_published(store, b, &format!("a fix of it {does} {}. {HELD}", short(&commit)), now)
        }
    }
}

/// The entries of `held` wait, each saying by which commit.
pub(super) fn wait(tx: &Transaction, held: &[(Queued, By)]) -> Result<(), String> {
    held.iter().try_for_each(|(q, by)| tx.execute("UPDATE integration_entries SET carries = ?3, same_in = ?4 WHERE task = ?1 AND commit_sha = ?2", (&q.task, &q.commit, &by.commit, &by.same_in)).map(drop).map_err(sql))
}

/// One held by another commit is judged anew once that has nothing more to do with what the target has now: it landed,
/// whoever brought it, or no line of it is changed by both any more.
pub(super) fn carried(store: &Store) -> Result<(), String> {
    let all = store.snapshot(SCHEMA_VERSION, |tx| ops::rows(tx, "SELECT e.task, e.commit_sha, e.carries, p.dir, i.target FROM integration_entries e JOIN project_integration i ON i.project = e.project
        JOIN projects p ON p.id = e.project WHERE i.is_on = 1 AND p.host IS NULL AND e.batch IS NULL AND e.carries IS NOT NULL", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?))))?;
    for (task, commit, carries, dir, target) in all {
        let (remote, branch) = target_of(&target)?;
        let (repo, target) = (local_dir(&dir), format!("refs/remotes/{remote}/{branch}"));
        let work = Work { held: vec![carries], ..Work::default() };
        // what git cannot say of one keeps that one held, and stops no other
        let free = || Ok::<_, String>(there(&repo, &commit)? && Look::new(&repo, &target, &work).by(&commit)?.is_none());
        match free() {
            Ok(true) => store.with(|tx| tx.execute("UPDATE integration_entries SET carries = NULL, same_in = NULL WHERE task = ?1 AND carries = ?2", (&task, &work.held[0])).map(drop).map_err(sql))?,
            Ok(false) => {}
            Err(error) => tracing::warn!(event = "integration.held", %error),
        }
    }
    Ok(())
}

/// git keeps every commit that is held, whatever becomes of its branch: by it alone a copy of it is known. Released, it is let
/// go of.
pub(super) fn kept(store: &Store) -> Result<(), String> {
    let all = store.snapshot(SCHEMA_VERSION, |tx| ops::rows(tx, "SELECT p.id, p.dir, (SELECT json_group_array(c.commit_sha) FROM boss_commits c WHERE c.project = p.id AND c.released_at IS NULL) FROM projects p
        JOIN project_integration i ON i.project = p.id WHERE i.is_on = 1 AND p.host IS NULL AND EXISTS (SELECT 1 FROM boss_commits c WHERE c.project = p.id)", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))))?;
    for (project, dir, held) in all {
        let held: HashSet<String> = serde_json::from_str(&held).map_err(|e| e.to_string())?;
        // a project whose folder is gone stops no other's
        if let Err(error) = refs(&local_dir(&dir), &format!("refs/terminum/held/{project}"), &held) {
            tracing::warn!(event = "integration.held", project, %error);
        }
    }
    Ok(())
}

/// The names in `under` are those of `held`; a commit git has no more has nothing left to keep.
fn refs(repo: &Path, under: &str, held: &HashSet<String>) -> Result<(), String> {
    let has: HashSet<String> = run(repo, &["for-each-ref", "--format=%(refname:lstrip=4)", under])?.lines().map(str::to_string).collect();
    let new: Vec<&str> = held.difference(&has).map(String::as_str).collect();
    if !new.is_empty() {
        for sha in listed(repo, &[&["--ignore-missing", "--no-walk"], &new[..]].concat(), "what is held", under)? { run(repo, &["update-ref", &format!("{under}/{sha}"), &sha])?; }
    }
    has.difference(held).try_for_each(|sha| run(repo, &["update-ref", "-d", &format!("{under}/{sha}")]).map(drop))
}

/// Each held entry whose own checks ended, or that has none, is said once a commit: to its agent, and to the Boss, which asks the
/// owner.
pub(super) fn say(store: &Store, now: i64) -> Result<(), String> {
    let ready = |tx: &Transaction| ops::rows(tx, &format!("SELECT e.task, e.project, e.commit_sha, e.told FROM integration_entries e JOIN project_integration i ON i.project = e.project
        WHERE i.is_on = 1 AND e.batch IS NULL AND e.stage IS NULL AND {IS_HELD}"), [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))
        .map(|all| all.into_iter().filter(|(_, _, commit, told)| !told.lines().any(|kind| kind == said(commit))).collect::<Vec<_>>());
    if store.snapshot(SCHEMA_VERSION, ready)?.is_empty() {
        return Ok(());
    }
    store.with(|tx| {
        for (task, project, commit, _) in ready(tx)? {
            let Some(held) = of(tx, &task)? else { continue };
            let checks = checks(tx, &project, &task, &commit)?;
            bs::tell(tx, &task, &said(&commit), &format!("{HELD}. Commit {} ({}). {checks} Nothing to do until then: end your turn.", short(&commit), held.why), now)?;
            wakes::held(tx, &project, &task, &commit, now)?;
        }
        Ok(())
    })
}

fn said(commit: &str) -> String {
    format!("the boss's {commit}")
}

/// How `commit`'s own Prepare and Verify ended.
pub(crate) fn checks(tx: &Transaction, project: &str, task: &str, commit: &str) -> Result<String, String> {
    let passed: Option<bool> = tx.query_row("SELECT passed FROM integration_verify_results WHERE project = ?1 AND task = ?2 AND commit_sha = ?3 ORDER BY at DESC, rowid DESC LIMIT 1", (project, task, commit), |r| r.get(0)).optional().map_err(sql)?;
    // a Prepare with no Verify beside it has no result of its own, but its entry's line
    let prepared = || tx.query_row("SELECT EXISTS (SELECT 1 FROM integration_entries WHERE task = ?1 AND instr(char(10) || told, char(10) || ?2 || char(10)))", (task, ran(commit)), |r| r.get(0)).map_err(sql);
    Ok(match passed {
        Some(true) => "Its Prepare and Verify passed on it.",
        Some(false) => "Its Verify is red.",
        None if prepared()? => "Its Prepare passed on it, and no Verify stood beside it.",
        None => "No Prepare or Verify of its own ran on it.",
    }.to_string())
}

fn ran(commit: &str) -> String {
    format!("prepared {commit}")
}

/// Its project's Prepare and Verify ended green on `commit`, task `key`'s in the queue.
pub(super) fn passed(tx: &Transaction, key: &str, commit: &str) -> Result<(), String> {
    tx.execute("UPDATE integration_entries SET told = told || ?3 || char(10) WHERE task = ?1 AND commit_sha = ?2", (key, commit, ran(commit))).map(drop).map_err(sql)
}

/// The owner's Release of `commit`, the one their page showed, on task `id`: it lands as any other, and what it carries
/// with it.
pub(crate) fn release(store: &Store, id: &str, commit: &str, at: i64) -> Result<String, String> {
    let shown = |tx: &Transaction, key: &str| {
        let held = of(tx, key)?.ok_or_else(|| format!("{id} is not held in the queue."))?;
        if held.commit != commit { return Err(format!("{id} has another commit in the queue now, {}: look at it again.", short(&held.commit))); }
        Ok(())
    };
    let (task, dir, target, work) = store.snapshot(SCHEMA_VERSION, |tx| {
        let t = ops::get(tx, id)?;
        shown(tx, &t.key)?;                           // before git is asked of a commit it may not have
        Ok((t.clone(), ops::project_place(tx, &t.project)?.2, crate::tasks::integration::read(tx, &t.project)?.target, work(tx, &t.project)?))
    })?;
    let repo = local_dir(&dir);
    let (remote, branch) = target_of(&target)?;
    let with = brought(&repo, &format!("refs/remotes/{remote}/{branch}"), &work, commit)?;
    store.with(|tx| {
        shown(tx, &task.key)?;
        for sha in &with {
            tx.execute("UPDATE boss_commits SET released_at = ?3 WHERE project = ?1 AND commit_sha = ?2 AND released_at IS NULL", (&task.project, sha, at)).map_err(sql)?;
        }
        // one that only carried the Boss's work is released by its own name too: nothing it holds is asked of again
        tx.execute("INSERT INTO boss_commits (project, commit_sha, task, why, released_at) VALUES (?1, ?2, ?3, 'it carried the Boss''s work', ?4)
            ON CONFLICT DO UPDATE SET released_at = ?4", (&task.project, commit, &task.key, at)).map_err(sql)?;
        ops::log(tx, &task.key, HUMAN, "queue", &format!("{} released {} to land.", ops::user_name(tx, HUMAN)?, short(commit)), None, at)?;
        Ok(format!("{id} is released at {}: it lands with the next batch.", short(commit)))
    })
}

#[derive(serde::Deserialize)]
pub(super) struct Shown {
    commit: String,
}

pub(super) async fn pressed(State(app): State<Shared>, Of(id): Of<String>, Json(shown): Json<Shown>) -> Response {
    let (tasks, task) = (app.tasks.clone(), id.clone());
    let done = tokio::task::spawn_blocking(move || release(&tasks, &task, &shown.commit, ops::now())).await.map_err(|e| e.to_string()).and_then(|r| r);
    super::column::told(&app, Some(&id), done.map(|said| json!({"ok": true, "said": said})))
}

/// What the card of a held entry says, and the commit its Release names.
pub(crate) fn mark(held: &Held) -> Value {
    json!({"mark": "held: the Boss's work", "held": {"commit": held.commit, "short": short(&held.commit), "words": format!("{HELD} ({}).", held.why)}})
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
