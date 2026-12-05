// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Conflicts seen before a Verify (terminum-integration.md AC-189), on real repositories; the windows stood in for
//! by `sh`.
use super::*;
use crate::integrate::engine::tests::{go, queued_with, said, sh, status, world, Sh, World};
use crate::tasks::integration::Settings;
use crate::tasks::store::HUMAN;

fn verified(name: &str) -> World {
    world(name, Settings { verify: "true".into(), ..Settings::default() })
}

/// origin/main's a.txt rewritten in its second line, as a landing beside the queue would.
fn target_moves(w: &World) {
    sh(&w.api, &["checkout", "-q", "main"]);
    sh(&w.api, &["merge", "-q", "--ff-only", "origin/main"]);
    std::fs::write(w.api.join("a.txt"), "one\nTWO\n").unwrap();
    sh(&w.api, &["commit", "-qam", "moved"]);
    sh(&w.api, &["push", "-q", "origin", "HEAD:main"]);
}

/// `id`'s entry queued again in its place with a new commit: `file` written on top of `base`.
fn queued_again(w: &World, id: &str, base: &str, file: &str, text: &str) {
    sh(&w.api, &["checkout", "-q", "--detach", base]);
    std::fs::write(w.api.join(file), text).unwrap();
    sh(&w.api, &["add", file]);
    sh(&w.api, &["commit", "-qm", "again"]);
    let commit = sh(&w.api, &["rev-parse", "HEAD"]);
    sh(&w.api, &["checkout", "-q", "main"]);
    w.s.with(|tx| tx.execute("UPDATE integration_entries SET commit_sha = ?2 WHERE task = (SELECT id FROM tasks WHERE slug = ?1)", (id, &commit)).map(drop).map_err(sql)).unwrap();
}

fn commit_of(w: &World, id: &str) -> String {
    w.s.with(|tx| tx.query_row("SELECT e.commit_sha FROM integration_entries e JOIN tasks t ON t.id = e.task WHERE t.slug = ?1", [id], |r| r.get(0)).map_err(sql)).unwrap()
}

fn waits_for(w: &World, id: &str) -> Option<String> {
    w.s.with(|tx| tx.query_row("SELECT e.waits_for FROM integration_entries e JOIN tasks t ON t.id = e.task WHERE t.slug = ?1", [id], |r| r.get(0)).map_err(sql)).unwrap()
}

fn started(r: &Sh, label: &str) -> bool {
    r.lines.lock().unwrap().iter().any(|l| l.starts_with(&format!("{label}: ")))
}

#[test]
fn ac189_a_conflict_with_the_target_returns_before_any_verify_starts() {
    let w = verified("iy-target");
    let a = queued_with(&w, 1, "a.txt", "one\nzwei\n", true);
    target_moves(&w);
    let r = Sh::default();
    go(&w, &r, 1);
    assert_eq!(status(&w, &a), "IN PROGRESS");
    let h = said(&w, &a);
    assert!(h.contains(&format!("{a} returned: conflict with origin/main at")) && h.contains("in a.txt. Merge"), "{h}");
    assert_eq!(w.s.with(|tx| ops::how_left(tx, &ops::key_of(tx, &a)?)).unwrap().as_deref(), Some("conflict"));
    assert!(r.lines.lock().unwrap().is_empty(), "no Verify place taken: {:?}", r.lines.lock().unwrap());
}

#[test]
fn ac189_a_verify_that_runs_is_left_to_end_when_the_target_moves_into_a_conflict() {
    let w = verified("iy-running");
    let a = queued_with(&w, 1, "a.txt", "one\nzwei\n", true);
    let r = Sh { hang: true, ..Default::default() };
    go(&w, &r, 1);
    assert!(started(&r, "verify-1"));
    target_moves(&w);
    go(&w, &r, 2);
    assert_eq!(status(&w, &a), "INTEGRATION", "its pass is what its agent's merge keeps (AC-198)");
    assert!(r.ran.lock().unwrap().values().all(|(st, _)| st.is_none()), "its window was not ended");
}

#[test]
fn ac189_no_verify_starts_behind_a_task_queued_before_it_and_the_place_goes_on() {
    let w = verified("iy-behind");
    let a = queued_with(&w, 1, "a.txt", "one\nzwei\n", true);
    let b = queued_with(&w, 2, "a.txt", "one\ndrei\n", true);
    let c = queued_with(&w, 3, "c.txt", "c\n", true);
    let r = Sh { hang: true, ..Default::default() };
    go(&w, &r, 3);
    assert!(started(&r, "verify-1") && started(&r, "verify-3") && !started(&r, "verify-2"), "{:?}", r.lines.lock().unwrap());
    assert_eq!(waits_for(&w, &b).as_deref(), Some(a.as_str()), "its card says what it waits for");
    assert_eq!(waits_for(&w, &c), None);
    let h = said(&w, &b);
    let words = format!("{b} starts no Verify yet: its commit does not merge with {a}, queued before it, in a.txt.");
    assert_eq!(h.matches(&words).count(), 1, "told once over three looks: {h}");
    assert_eq!(status(&w, &b), "INTEGRATION", "nothing is asked of it");
}

#[test]
fn ac189_its_verify_starts_when_the_task_before_it_leaves_the_queue() {
    let w = verified("iy-leaves");
    let a = queued_with(&w, 1, "a.txt", "one\nzwei\n", true);
    let b = queued_with(&w, 2, "a.txt", "one\ndrei\n", true);
    let r = Sh { hang: true, ..Default::default() };
    go(&w, &r, 1);
    assert!(!started(&r, "verify-2"));
    w.s.with(|tx| { let t = ops::get(tx, &a)?; ops::place(tx, HUMAN, &t, "IN PROGRESS", 150) }).unwrap();
    go(&w, &r, 1);
    assert!(started(&r, "verify-2"), "{:?}", r.lines.lock().unwrap());
    assert_eq!(waits_for(&w, &b), None, "its card no longer says it waits");
}

#[test]
fn ac189_it_returns_for_the_target_when_the_task_before_it_lands() {
    let w = verified("iy-lands");
    let a = queued_with(&w, 1, "a.txt", "one\nzwei\n", true);
    let b = queued_with(&w, 2, "a.txt", "one\ndrei\n", true);
    let r = Sh::default();
    go(&w, &r, 6);
    assert_eq!(status(&w, &a), "DONE");
    assert_eq!(status(&w, &b), "IN PROGRESS");
    let h = said(&w, &b);
    assert!(h.contains(&format!("{b} returned: conflict with origin/main at")) && h.contains("in a.txt. Merge"), "{h}");
    assert!(!started(&r, "verify-2"), "it never took a Verify place: {:?}", r.lines.lock().unwrap());
}

#[test]
fn ac189_a_task_behind_a_red_target_holds_no_verify_back() {
    let w = verified("iy-red-target");
    let a = queued_with(&w, 1, "a.txt", "one\nzwei\n", true);
    let b = queued_with(&w, 2, "a.txt", "one\ndrei\n", true);
    w.s.with(|tx| tx.execute("UPDATE integration_entries SET stage = ?2 WHERE task = (SELECT id FROM tasks WHERE slug = ?1)", (&a, HELD)).map(drop).map_err(sql)).unwrap();
    let r = Sh { hang: true, ..Default::default() };
    go(&w, &r, 1);
    assert!(started(&r, "verify-2"), "{:?}", r.lines.lock().unwrap());
    assert_eq!(waits_for(&w, &b), None);
}

#[test]
fn ac189_an_archived_task_holds_no_verify_back() {
    let w = verified("iy-archived");
    let a = queued_with(&w, 1, "a.txt", "one\nzwei\n", true);
    let b = queued_with(&w, 2, "a.txt", "one\ndrei\n", true);
    w.s.with(|tx| ops::archive(tx, HUMAN, &a, true, 50)).unwrap();
    let r = Sh { hang: true, ..Default::default() };
    go(&w, &r, 1);
    assert!(started(&r, "verify-2"), "no batch takes an archived task: it lands before no one: {:?}", r.lines.lock().unwrap());
    assert_eq!(waits_for(&w, &b), None);
}

#[test]
fn ac189_a_task_that_does_not_merge_with_the_target_holds_no_verify_back() {
    let w = verified("iy-leaving");
    // a and b each add n.txt, their own; a also rewrites the line of a.txt the target then rewrites
    let a = queued_with(&w, 1, "n.txt", "ours\n", true);
    let b = queued_with(&w, 2, "n.txt", "theirs\n", true);
    queued_again(&w, &a, &commit_of(&w, &a), "a.txt", "one\nzwei\n");
    target_moves(&w);
    let r = Sh { hang: true, ..Default::default() };
    go(&w, &r, 1);
    assert_eq!(status(&w, &a), "IN PROGRESS", "returned for the target");
    assert!(started(&r, "verify-2") && !started(&r, "verify-1"), "in the same look: {:?}", r.lines.lock().unwrap());
    assert_eq!(waits_for(&w, &b), None);
}

#[test]
fn ac189_queued_again_in_its_place_with_a_commit_that_merges_it_holds_back_no_longer() {
    let w = verified("iy-again");
    let a = queued_with(&w, 1, "a.txt", "one\nzwei\n", true);
    let b = queued_with(&w, 2, "a.txt", "one\ndrei\n", true);
    let r = Sh { hang: true, ..Default::default() };
    // a's place is taken by a hung Verify of its first commit; b waits behind it
    go(&w, &r, 1);
    assert_eq!(waits_for(&w, &b).as_deref(), Some(a.as_str()));
    queued_again(&w, &a, "origin/main", "z.txt", "z\n");
    go(&w, &r, 1);
    assert!(started(&r, "verify-2"), "{:?}", r.lines.lock().unwrap());
    assert_eq!(waits_for(&w, &b), None);
}
