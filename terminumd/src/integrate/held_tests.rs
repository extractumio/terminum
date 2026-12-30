// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum-boss.md AC-327: the Boss's work waits in the queue for the owner's Release, whatever queued it.

use super::*;
use crate::dispatcher::runs::{self, How, Run, Started};
use crate::integrate::engine::tests::{batch, go, on_origin, queued_with, said, sh, status, world, Sh, World};
use crate::tasks::integration::Settings;

/// api's Boss was turned on, its owner having said `production` of its landings; none: nothing.
fn seat(w: &World, production: Option<bool>) {
    w.s.with(|tx| {
        tx.execute("INSERT INTO boss_seats (project, state, production, started_at) VALUES ('api', 'on', ?1, 5) ON CONFLICT DO UPDATE SET production = ?1", [production]).map_err(sql)?;
        tx.execute("INSERT INTO boss_chapters (project, session, cause, began_at) VALUES ('api', 's', 'turned on', 5)", []).map(drop).map_err(sql)
    }).unwrap();
}

fn head(w: &World, id: &str) -> String {
    w.s.with(|tx| tx.query_row("SELECT e.commit_sha FROM integration_entries e JOIN tasks t ON t.id = e.task WHERE t.slug = ?1", [id], |r| r.get(0)).map_err(sql)).unwrap()
}

/// Task `id`'s queued commit judged as `enter` judges it, from the session at `caller`.
fn judged(w: &World, id: &str, caller: led::Place) {
    let commit = head(w, id);
    w.s.with(|tx| queued(tx, &ops::get(tx, id)?, &commit, caller)).unwrap();
}

fn queued_as(w: &World, id: &str, commit: &str, caller: led::Place) {
    w.s.with(|tx| {
        let t = ops::get(tx, id)?;
        super::queued(tx, &t, commit, caller)?;
        tx.execute("UPDATE integration_entries SET commit_sha = ?2, carries = NULL, same_in = NULL WHERE task = ?1", (&t.key, commit)).map(drop).map_err(sql)
    }).unwrap();
}

fn hold(w: &World, id: &str) -> Option<String> {
    w.s.with(|tx| Ok(of(tx, &ops::get(tx, id)?.key)?.map(|h| h.why))).unwrap()
}

/// A run of task `id`, started by `by`.
fn ran(w: &World, id: &str, by: &str, led: bool) -> String {
    w.s.with(|tx| {
        ops::agent_named(tx, by.into(), by)?;
        let like = Run { agent_id: "a1".into(), agent_name: "Opus".into(), kind: "claude".into(), project: "api".into(), agent_session: Some("conv-run".into()), ..Default::default() };
        runs::add(tx, &like, &[ops::get(tx, id)?.key], Started { by, how: How::Run, led }, 6)
    }).unwrap()
}

const NOBODY: led::Place = led::Place { conversation: None, pane: None };
const SEVEN: led::Place = led::Place { conversation: Some("conv-7"), pane: Some("tmux:local:t:%7") };

/// Each kind of commit AC-327 names is held, by what the store keeps of it alone, and a human's own work beside a Boss is not.
#[test]
fn ac327_each_kind_of_the_boss_s_work_is_held() {
    let w = world("held-kinds", Settings::default());
    seat(&w, None);
    let ids: Vec<String> = (1..=7).map(|n| queued_file(&w, n)).collect();
    let [run, told, made, led, unknown, own, human] = &ids[..] else { unreachable!() };
    ran(&w, run, "boss:api", false);
    w.s.with(|tx| led::told(tx, "api", SEVEN, None, 10)).unwrap();
    w.s.with(|tx| {
        ops::agent_named(tx, "boss:api".into(), "api · Boss")?;
        tx.execute("UPDATE events SET author = 'boss:api' WHERE kind = 'made' AND task = ?1", [ops::get(tx, made)?.key]).map(drop).map_err(sql)
    }).unwrap();
    ran(&w, made, "human", false);
    ran(&w, led, "manager:api:t", true);
    let r = ran(&w, unknown, "human", false);
    w.s.with(|tx| tx.execute("UPDATE runs SET led = NULL WHERE id = ?1", [&r]).map(drop).map_err(sql)).unwrap();
    ran(&w, own, "manager:api:t", false);
    for id in &ids {
        judged(&w, id, if id == told { SEVEN } else { NOBODY });
    }
    assert_eq!(hold(&w, run).as_deref(), Some("the Boss started its run"));
    assert_eq!(hold(&w, told).as_deref(), Some("its session took the Boss's words, and no human prompted there since"));
    assert_eq!(hold(&w, made), Some(format!("the Boss made {made}")), "whoever started it");
    assert_eq!(hold(&w, led).as_deref(), Some("the Boss's words set its run going"));
    assert_eq!(hold(&w, unknown).as_deref(), Some("who set its run going was not kept"), "what is not known is held");
    assert_eq!((hold(&w, own), hold(&w, human)), (None, None), "a manager's own, and a human's, land as before");
    let held_in = |production| { seat_says(&w, production); ids.iter().filter(|id| hold(&w, id).is_some()).count() };
    assert_eq!((held_in(Some(true)), held_in(Some(false)), held_in(None)), (5, 0, 5), "only the owner's No lets them land");
}

fn seat_says(w: &World, production: Option<bool>) {
    w.s.with(|tx| tx.execute("UPDATE boss_seats SET production = ?1", [production]).map(drop).map_err(sql)).unwrap();
}

fn queued_file(w: &World, n: u32) -> String {
    crate::integrate::engine::tests::queued(w, n, &format!("f{n}.txt"), "x\n")
}

/// The mark is the conversation's: a human's prompt there ends it, one in another conversation of that pane leaves it with
/// the first, which is known again in the pane it goes on in.
#[test]
fn ac327_a_human_s_prompt_ends_what_the_boss_said_in_its_conversation_alone() {
    let w = world("held-marks", Settings::default());
    seat(&w, None);
    let took = |place| w.s.with(|tx| led::took(tx, place)).unwrap();
    let place = |conversation, pane| led::Place { conversation: Some(conversation), pane: Some(pane) };
    w.s.with(|tx| led::told(tx, "api", SEVEN, Some((3, "")), 100)).unwrap();
    assert!(took(SEVEN) && took(led::Place { conversation: None, ..SEVEN }) && !took(place("other", "tmux:local:t:%8")));
    w.s.with(|tx| led::prompted(tx, SEVEN, 99)).unwrap();
    assert!(took(SEVEN), "a prompt from before the text ends nothing");
    w.s.with(|tx| led::prompted(tx, place("conv-new", "tmux:local:t:%7"), 200)).unwrap();
    assert!(!took(place("conv-new", "tmux:local:t:%7")) && took(place("conv-7", "tmux:local:t:%9")), "resumed in another pane, it is the Boss's still");
    w.s.with(|tx| led::prompted(tx, place("conv-7", "tmux:local:t:%9"), 300)).unwrap();
    assert!(!took(place("conv-7", "tmux:local:t:%9")));
}

/// Held, a ready commit joins no batch while others land; the task and the Boss are told once; Release names the commit the
/// page showed, and one that took its place is held anew though a human prompted there since.
#[test]
fn ac327_release_lands_the_very_commit_the_page_showed() {
    let w = world("held-release", Settings { check: "true".into(), ..Settings::default() });
    seat(&w, Some(true));
    let (ours, theirs) = (queued_file(&w, 1), queued_file(&w, 2));
    ran(&w, &ours, "boss:api", false);
    judged(&w, &ours, NOBODY);
    let r = Sh::default();
    go(&w, &r, 6);
    assert_eq!((status(&w, &ours).as_str(), status(&w, &theirs).as_str()), ("INTEGRATION", "DONE"));
    assert_eq!(said(&w, &ours).matches("Held: the Boss's work; the owner releases it").count(), 1);
    let wakes = || w.s.with(|tx| ops::rows(tx, "SELECT kind, data FROM boss_wakes", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))).unwrap();
    let first = head(&w, &ours);
    assert!(wakes().len() == 1 && wakes()[0].0 == "held" && wakes()[0].1.contains(&first), "{:?}", wakes());

    sh(&w.api, &["checkout", "-q", "--detach", "origin/main"]);
    std::fs::write(w.api.join("new.txt"), "again\n").unwrap();
    sh(&w.api, &["add", "new.txt"]);
    sh(&w.api, &["commit", "-qm", "rebased, nothing of the first in it"]);
    let second = sh(&w.api, &["rev-parse", "HEAD"]);
    sh(&w.api, &["checkout", "-q", "main"]);
    w.s.with(|tx| { tx.execute("DELETE FROM run_tasks", []).map_err(sql)?; tx.execute("DELETE FROM runs", []).map(drop).map_err(sql) }).unwrap();
    queued_as(&w, &ours, &second, NOBODY);
    assert!(hold(&w, &ours).is_some(), "it replaced the Boss's: held, though nothing else says so now");
    let refused = release(&w.s, &ours, &first, 9).unwrap_err();
    assert!(refused.contains("has another commit in the queue now") && refused.contains(short(&second)), "{refused}");
    assert_eq!(release(&w.s, &ours, &"0".repeat(40), 9).unwrap_err(), refused, "nor is git asked of a commit it does not have");
    go(&w, &r, 3);
    assert_eq!((status(&w, &ours).as_str(), wakes().len()), ("INTEGRATION", 2), "its own wake, by its own checks");

    release(&w.s, &ours, &second, 9).unwrap();
    assert_eq!(hold(&w, &ours), None);
    assert!(release(&w.s, &ours, &second, 9).unwrap_err().contains("is not held"));
    queued_as(&w, &ours, &second, SEVEN);
    assert_eq!(hold(&w, &ours), None, "the same commit queued again stays released");
    go(&w, &r, 6);
    assert_eq!(status(&w, &ours), "DONE");
    sh(&w.origin, &["merge-base", "--is-ancestor", &second, "main"]);
}

/// A commit of `file` on top of `base`.
fn commit_on(w: &World, base: &str, file: &str) -> String {
    sh(&w.api, &["checkout", "-q", "--detach", base]);
    std::fs::write(w.api.join(file), "more\n").unwrap();
    sh(&w.api, &["add", file]);
    sh(&w.api, &["commit", "-qm", file]);
    let made = sh(&w.api, &["rev-parse", "HEAD"]);
    sh(&w.api, &["checkout", "-q", "main"]);
    made
}

/// Two queued tasks: the Boss's, and another's whose commit stands on the Boss's. Their IDs, and the two commits.
fn carried_by_another(name: &str) -> (World, [String; 4]) {
    let w = world(name, Settings { check: "true".into(), ..Settings::default() });
    seat(&w, None);
    let ours = queued_file(&w, 1);
    ran(&w, &ours, "boss:api", false);
    judged(&w, &ours, NOBODY);
    let first = head(&w, &ours);
    let on_it = queued_file(&w, 2);
    let carrying = commit_on(&w, &first, "more.txt");
    w.s.with(|tx| tx.execute("UPDATE integration_entries SET commit_sha = ?2 WHERE task = ?1", (ops::get(tx, &on_it)?.key, &carrying)).map(drop).map_err(sql)).unwrap();
    (w, [ours, on_it, first, carrying])
}

/// A commit that carries a held one waits with it, naming the task, and is released by its own name; another project is not
/// kept waiting by it.
#[test]
fn ac327_a_commit_that_carries_the_boss_s_waits_too() {
    let (w, [ours, on_it, _, carrying]) = carried_by_another("held-carries");
    // its own entry goes: what it queued is the Boss's work still
    w.s.with(|tx| { let t = ops::get(tx, &ours)?; ops::place(tx, HUMAN, &t, "IN PROGRESS", 8) }).unwrap();
    let r = Sh::default();
    go(&w, &r, 4);
    assert_eq!(status(&w, &on_it), "INTEGRATION");
    assert_eq!(hold(&w, &on_it), Some(format!("it carries {ours}'s commit, and the Boss started its run")));
    assert_eq!(w.s.with(bs::next_project).unwrap(), None, "a queue of held commits takes no turn from another project's");
    release(&w.s, &on_it, &carrying, 9).unwrap();
    go(&w, &r, 6);
    assert_eq!(status(&w, &on_it), "DONE");
}

/// Judged again just before the publish: the owner said meanwhile that landings reach production, or the history of a
/// batch's commit was queued as the Boss's.
#[test]
fn ac327_a_batch_already_built_publishes_nothing_held() {
    for publish in ["", "git push -q origin \"$TM_INTEGRATION_SHA:refs/heads/main\""] {
        let w = world("held-publish", Settings { check: "true".into(), publish: publish.into(), ..Settings::default() });
        seat(&w, Some(false));
        let (ours, theirs) = (queued_file(&w, 1), queued_file(&w, 2));
        ran(&w, &ours, "boss:api", false);
        judged(&w, &ours, NOBODY);
        let (r, before) = (Sh::default(), on_origin(&w));
        go(&w, &r, 2);
        assert_eq!(batch(&w).tasks.len(), 2, "a landing that stays inside is held by nothing");
        seat_says(&w, None);
        go(&w, &r, 9);
        assert_eq!((status(&w, &ours).as_str(), status(&w, &theirs).as_str()), ("INTEGRATION", "DONE"), "publish {publish:?}");
        assert_ne!(on_origin(&w), before);
        let landed = std::process::Command::new("git").arg("-C").arg(&w.origin).args(["merge-base", "--is-ancestor", &head(&w, &ours), "main"]).status().unwrap();
        assert!(!landed.success(), "built anew without it");
    }
}

/// No agent takes a held entry out, moves it or goes on over it; the owner's Take out stays.
#[test]
fn ac327_only_the_owner_takes_a_held_one_out() {
    let w = world("held-out", Settings::default());
    seat(&w, None);
    let id = queued_file(&w, 1);
    judged(&w, &id, NOBODY);
    w.s.with(|tx| crate::tasks::integration_queue::stays_queued(tx, &ops::get(tx, &id)?)).unwrap_err();
    w.s.with(|tx| keeps(tx, &ops::get(tx, &id)?)).unwrap();
    ran(&w, &id, "boss:api", false);
    judged(&w, &id, NOBODY);
    let said = w.s.with(|tx| crate::tasks::integration_queue::stays_queued(tx, &ops::get(tx, &id)?)).unwrap_err();
    assert_eq!(said, format!("{id} is in the integration queue. Held: the Boss's work; the owner releases it: only they release it or take it out, on the board."));
    let marks = w.s.with(|tx| { let t = ops::get(tx, &id)?; Ok(super::super::column::marks(tx, std::slice::from_ref(&t), 9)?.remove(&t.key).unwrap()) }).unwrap();
    assert_eq!((marks["mark"].as_str(), &marks["keys"], marks["held"]["commit"].as_str()), (Some("held: the Boss's work"), &json!(["release", "take-out"]), Some(head(&w, &id).as_str())));
    w.s.with(|tx| super::super::column::out(tx, &id, 9)).unwrap();
    assert_eq!(status(&w, &id), "IN PROGRESS");
}

/// A Verify's result counts for the commit it ran on alone: one that took its place meanwhile waits for its own.
#[test]
fn ac327_a_commit_that_took_its_place_has_its_own_checks() {
    let w = world("held-verify", Settings { verify: "true".into(), check: "true".into(), ..Settings::default() });
    seat(&w, None);
    let id = queued_with(&w, 1, "f1.txt", "x\n", true);
    ran(&w, &id, "boss:api", false);
    judged(&w, &id, NOBODY);
    let r = Sh { hang_on: vec!["verify-1"], ..Sh::default() };
    go(&w, &r, 1);
    let second = head(&w, &queued_file(&w, 2));
    let window = r.ran.lock().unwrap().keys().next().cloned().unwrap();
    r.end(&window, 78);
    queued_as(&w, &id, &second, NOBODY);
    go(&w, &r, 1);
    let checked = |commit: &str| w.s.with(|tx| checks(tx, "api", &ops::get(tx, &id)?.key, commit)).unwrap();
    assert_eq!(checked(&second), "No Prepare or Verify of its own ran on it.");
    let stage: Option<String> = w.s.with(|tx| tx.query_row("SELECT stage FROM integration_entries WHERE task = ?1", [ops::get(tx, &id)?.key], |r| r.get(0)).map_err(sql)).unwrap();
    assert_eq!(stage.as_deref(), Some("verifying"));
}

/// What takes the place of a commit that carried the Boss's may hold the same work under one name of its own, squashed: held,
/// though nothing of its history or its session says so.
#[test]
fn ac327_what_replaces_a_commit_that_carried_the_boss_s_is_held() {
    let (w, [_, on_it, ..]) = carried_by_another("held-squash");
    go(&w, &Sh::default(), 2);
    assert!(hold(&w, &on_it).unwrap().starts_with("it carries "));
    let squash = commit_on(&w, "origin/main", "more.txt");
    sh(&w.api, &["checkout", "-q", "--detach", &squash]);
    crate::tasks::integration_queue::integrate_by_human(&w.s, &on_it, None, w.api.to_str()).unwrap();
    sh(&w.api, &["checkout", "-q", "main"]);
    assert_eq!((head(&w, &on_it), hold(&w, &on_it).as_deref()), (squash, Some("the Boss started its run")));
}

/// Once the target has the commit it carried, by whoever's push, nothing holds the one on top of it.
#[test]
fn ac327_a_commit_goes_on_once_the_target_has_what_it_carried() {
    let (w, [ours, on_it, first, _]) = carried_by_another("held-landed");
    let r = Sh::default();
    go(&w, &r, 2);
    assert!(hold(&w, &on_it).is_some());
    w.s.with(|tx| { let t = ops::get(tx, &ours)?; ops::place(tx, HUMAN, &t, "IN PROGRESS", 8) }).unwrap();
    sh(&w.api, &["push", "-q", "origin", &format!("{first}:refs/heads/main")]);
    go(&w, &r, 6);
    assert_eq!((hold(&w, &on_it), status(&w, &on_it).as_str()), (None, "DONE"));
}

/// A batch's fix lands under another name each round: it is judged by the one its agent gave. What git cannot say stops the
/// publish, and is never a "nothing is held".
#[test]
fn ac327_a_held_fix_and_a_git_that_does_not_answer_publish_nothing() {
    let w = world("held-fix", Settings { check: "true".into(), ..Settings::default() });
    seat(&w, None);
    let (ours, _theirs) = (queued_file(&w, 1), queued_file(&w, 2));
    ran(&w, &ours, "boss:api", false);
    judged(&w, &ours, NOBODY);
    let r = Sh { hang: true, ..Sh::default() };
    go(&w, &r, 2);
    let (b, held) = (batch(&w), head(&w, &ours));
    assert_eq!(stop(&w.s, &w.api, &b, &b.base), Ok(None), "nothing of it is the Boss's");
    assert_eq!(stop(&w.s, &w.api, &bs::Batch { fixes: vec![held.clone()], ..b.clone() }, &b.base), Ok(Some(Stop::Fix(By { commit: held, same_in: None }))));
    let missing = "0".repeat(40);
    assert!(stop(&w.s, &w.api, &b, &missing).unwrap_err().starts_with("git could not compare "), "no such target");
    assert!(stop(&w.s, &w.api, &bs::Batch { candidate: Some(missing.clone()), ..b.clone() }, &b.base).is_err(), "no such candidate");
    let work = w.s.with(|tx| work(tx, "api")).unwrap();
    let one = |commit: String| vec![Queued { task: "t".into(), id: "API-9".into(), commit }];
    assert_eq!(part(&w.api, &b.base, one(missing.clone()), &work).unwrap().free.len(), 1, "a queued commit that is gone holds up no other's");
    assert!(part(&w.api, &missing, one(head(&w, &ours)), &work).is_err());
    // nor does the batch, and its column's head says why, until git answers again
    let why = || w.s.with(|tx| tx.query_row("SELECT waits_why FROM project_integration WHERE project = 'api'", [], |r| r.get::<_, Option<String>>(0)).map_err(sql)).unwrap();
    let candidate = |sha: &str| w.s.with(|tx| tx.execute("UPDATE integration_batches SET state = 'green', pane = NULL, candidate_sha = ?1", [sha]).map(drop).map_err(sql)).unwrap();
    candidate(&missing);
    crate::integrate::engine::step(&w.s, &r, &w.root.join("home"), 9).unwrap_err();
    assert!(batch(&w).state == "green" && why().unwrap().starts_with("git could not compare "), "{:?}", why());
    candidate(b.candidate.as_deref().unwrap());
    go(&w, &r, 1);
    assert_eq!((batch(&w).state.as_str(), why()), ("ended", None));
}

/// What a batch is, and what is held, is read again once git compared them: a task that left since, or a commit held since,
/// is never published by what was true before.
#[test]
fn ac327_a_batch_that_changed_while_it_was_judged_publishes_nothing() {
    let (w, [ours, copy]) = copied_by_another("held-left");
    seat_says(&w, Some(false));
    let r = Sh { hang: true, ..Sh::default() };
    go(&w, &r, 2);
    let b = batch(&w);
    assert_eq!(stop(&w.s, &w.api, &b, &b.base), Ok(None));
    seat_says(&w, None);
    let key = w.s.with(|tx| Ok(ops::get(tx, &copy)?.key)).unwrap();
    w.s.with(|tx| bs::left(tx, &key, b.id, 9)).unwrap();
    w.s.with(|tx| tx.execute("DELETE FROM integration_entries WHERE task = ?1", [&key]).map(drop).map_err(sql)).unwrap();
    let ours = w.s.with(|tx| Ok(ops::get(tx, &ours)?.key)).unwrap();
    w.s.with(|tx| tx.execute("DELETE FROM integration_entries WHERE task = ?1", [&ours]).map(drop).map_err(sql)).unwrap();
    let left = bs::Batch { candidate: Some(b.base.clone()), ..b.clone() };
    assert_eq!(stop(&w.s, &w.api, &left, &b.base), Ok(Some(Stop::Changed)), "read green before its task was taken out");
}

/// Held work taken over by another task's session, before anything took its place: `ours` is the Boss's, the second's commit
/// has its change under a name of its own beside other work.
fn copied_by_another(name: &str) -> (World, [String; 2]) {
    let w = world(name, Settings { check: "true".into(), ..Settings::default() });
    seat(&w, None);
    let (ours, copy) = (queued_file(&w, 1), queued_file(&w, 2));
    ran(&w, &ours, "boss:api", false);
    judged(&w, &ours, NOBODY);
    sh(&w.api, &["checkout", "-q", "--detach", &head(&w, &copy)]);
    sh(&w.api, &["cherry-pick", &head(&w, &ours)]);
    sh(&w.api, &["reset", "-q", "--soft", "origin/main"]);
    sh(&w.api, &["commit", "-qm", "squashed"]);
    let squash = sh(&w.api, &["rev-parse", "HEAD"]);
    sh(&w.api, &["checkout", "-q", "main"]);
    w.s.with(|tx| tx.execute("UPDATE integration_entries SET commit_sha = ?2 WHERE task = ?1", (ops::get(tx, &copy)?.key, &squash)).map(drop).map_err(sql)).unwrap();
    (w, [ours, copy])
}

/// A copy waits, naming the file and the task, though the held one left the queue and its branch is gone; Release lands the
/// copy alone, and what it was copied from waits still.
#[test]
fn ac327_a_copy_of_the_boss_s_commit_waits_too() {
    let (w, [ours, copy]) = copied_by_another("held-copied");
    let (r, first) = (Sh::default(), head(&w, &ours));
    sh(&w.api, &["branch", "the-copy", &head(&w, &copy)]);
    go(&w, &r, 1);
    w.s.with(|tx| { let t = ops::get(tx, &ours)?; ops::place(tx, HUMAN, &t, "IN PROGRESS", 8) }).unwrap();
    sh(&w.api, &["reflog", "expire", "--expire=now", "--expire-unreachable=now", "--all"]);
    sh(&w.api, &["gc", "-q", "--prune=now"]);
    go(&w, &r, 3);
    assert_eq!(hold(&w, &copy), Some(format!("it changes the same lines of f1.txt as {ours}'s commit, and the Boss started its run")));
    assert_eq!(status(&w, &copy), "INTEGRATION");
    let free = queued_file(&w, 3);
    go(&w, &r, 6);
    assert_eq!((status(&w, &free).as_str(), status(&w, &copy).as_str()), ("DONE", "INTEGRATION"), "another's own work goes on");
    release(&w.s, &copy, &head(&w, &copy), 9).unwrap();
    go(&w, &r, 6);
    assert_eq!(status(&w, &copy), "DONE");
    assert_eq!(w.s.with(|tx| work(tx, "api")).unwrap().held, [first], "the owner released what they were shown");
}

/// Judged anew each beat, by what the target has: once it has the Boss's change, by whoever's push, the copy goes on.
#[test]
fn ac327_a_copy_goes_on_once_the_target_has_the_change() {
    let (w, [ours, copy]) = copied_by_another("held-copy-landed");
    let r = Sh::default();
    go(&w, &r, 2);
    assert!(hold(&w, &copy).is_some());
    sh(&w.api, &["push", "-q", "origin", &format!("{}:refs/heads/main", head(&w, &ours))]);
    w.s.with(|tx| { let t = ops::get(tx, &ours)?; ops::place(tx, HUMAN, &t, "IN PROGRESS", 8) }).unwrap();
    go(&w, &r, 6);
    assert_eq!((hold(&w, &copy), status(&w, &copy).as_str()), (None, "DONE"));
}

/// Neither a batch chosen before its commit was known as a copy is published, nor one whose fix copies held work; git
/// lets go of what the owner released.
#[test]
fn ac327_a_copy_in_a_batch_and_a_fix_that_copies_publish_nothing() {
    let (w, [ours, copy]) = copied_by_another("held-copy-fix");
    seat_says(&w, Some(false));
    let r = Sh { hang: true, ..Sh::default() };
    go(&w, &r, 2);
    let (mut b, first, squash) = (batch(&w), head(&w, &ours), head(&w, &copy));
    seat_says(&w, None);
    b.tasks.retain(|task| w.s.with(|tx| ops::get(tx, &copy)).unwrap().key == *task);
    w.s.with(|tx| tx.execute("UPDATE integration_entries SET batch = NULL WHERE commit_sha = ?1", [&first]).map(drop).map_err(sql)).unwrap();
    assert_eq!(stop(&w.s, &w.api, &b, &b.base), Ok(Some(Stop::Tasks)));
    w.s.with(|tx| tx.execute("UPDATE integration_entries SET batch = NULL", []).map(drop).map_err(sql)).unwrap();
    let by_a_fix = bs::Batch { fixes: vec![squash], candidate: Some(b.base.clone()), ..b.clone() };
    assert_eq!(stop(&w.s, &w.api, &by_a_fix, &b.base), Ok(Some(Stop::Fix(By { commit: first.clone(), same_in: Some("f1.txt".into()) }))));
    let refs = || sh(&w.api, &["for-each-ref", "--format=%(refname)", "refs/terminum"]);
    kept(&w.s).unwrap();
    assert_eq!(refs(), format!("refs/terminum/held/api/{first}"));
    release(&w.s, &ours, &first, 9).unwrap();
    kept(&w.s).unwrap();
    assert_eq!(refs(), "");
}

/// A project with a Prepare alone has its result told too.
#[test]
fn ac327_a_prepare_with_no_verify_is_told_as_what_ran() {
    let w = world("held-prepare", Settings { prepare: "true".into(), ..Settings::default() });
    seat(&w, None);
    let id = queued_with(&w, 1, "f1.txt", "x\n", true);
    ran(&w, &id, "boss:api", false);
    judged(&w, &id, NOBODY);
    go(&w, &Sh::default(), 3);
    assert!(said(&w, &id).contains("Its Prepare passed on it, and no Verify stood beside it."), "{}", said(&w, &id));
}
