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
    w.s.with(|tx| queued(tx, &ops::get(tx, id)?, &commit, None, caller, 3)).unwrap();
}

fn queued_as(w: &World, id: &str, commit: &str, before: &str, caller: led::Place) {
    w.s.with(|tx| {
        let t = ops::get(tx, id)?;
        super::queued(tx, &t, commit, Some(before), caller, 4)?;
        tx.execute("UPDATE integration_entries SET commit_sha = ?2, carries = NULL WHERE task = ?1", (&t.key, commit)).map(drop).map_err(sql)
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
    assert_eq!(hold(&w, led).as_deref(), Some("a session the Boss had written to started its run"));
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
    w.s.with(|tx| led::told(tx, "api", SEVEN, Some(3), 100)).unwrap();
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
    queued_as(&w, &ours, &second, &first, NOBODY);
    assert!(hold(&w, &ours).is_some(), "it replaced the Boss's: held, though nothing else says so now");
    let refused = release(&w.s, &ours, &first, 9).unwrap_err();
    assert!(refused.contains("has another commit in the queue now") && refused.contains(short(&second)), "{refused}");
    go(&w, &r, 3);
    assert_eq!((status(&w, &ours).as_str(), wakes().len()), ("INTEGRATION", 2), "its own wake, by its own checks");

    release(&w.s, &ours, &second, 9).unwrap();
    assert_eq!(hold(&w, &ours), None);
    assert!(release(&w.s, &ours, &second, 9).unwrap_err().contains("is not held"));
    queued_as(&w, &ours, &second, &second, SEVEN);
    assert_eq!(hold(&w, &ours), None, "the same commit queued again stays released");
    go(&w, &r, 6);
    assert_eq!(status(&w, &ours), "DONE");
    sh(&w.origin, &["merge-base", "--is-ancestor", &second, "main"]);
}

/// A commit that carries a held one waits with it, naming the task, and is released by its own name; another project is not
/// kept waiting by it.
#[test]
fn ac327_a_commit_that_carries_the_boss_s_waits_too() {
    let w = world("held-carries", Settings { check: "true".into(), ..Settings::default() });
    seat(&w, None);
    let ours = queued_file(&w, 1);
    ran(&w, &ours, "boss:api", false);
    judged(&w, &ours, NOBODY);
    let first = head(&w, &ours);
    let on_it = queued_file(&w, 2);
    sh(&w.api, &["checkout", "-q", "--detach", &first]);
    std::fs::write(w.api.join("more.txt"), "more\n").unwrap();
    sh(&w.api, &["add", "more.txt"]);
    sh(&w.api, &["commit", "-qm", "on top"]);
    let carrying = sh(&w.api, &["rev-parse", "HEAD"]);
    sh(&w.api, &["checkout", "-q", "main"]);
    w.s.with(|tx| tx.execute("UPDATE integration_entries SET commit_sha = ?2 WHERE task = ?1", (ops::get(tx, &on_it)?.key, &carrying)).map(drop).map_err(sql)).unwrap();
    // its own entry goes: what it queued is the Boss's work still
    w.s.with(|tx| { let t = ops::get(tx, &ours)?; ops::place(tx, HUMAN, &t, "IN PROGRESS", 8) }).unwrap();
    let r = Sh::default();
    go(&w, &r, 4);
    assert_eq!(status(&w, &on_it), "INTEGRATION");
    assert_eq!(hold(&w, &on_it), Some(format!("it carries {ours}'s commit, and the Boss started its run")));
    assert_eq!(w.s.with(|tx| bs::next_project(tx)).unwrap(), None, "a queue of held commits takes no turn from another project's");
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
    let first = head(&w, &id);
    let r = Sh { hang_on: vec!["verify-1"], ..Sh::default() };
    go(&w, &r, 1);
    let second = head(&w, &queued_file(&w, 2));
    let window = r.ran.lock().unwrap().keys().next().cloned().unwrap();
    r.end(&window, 78);
    queued_as(&w, &id, &second, &first, NOBODY);
    go(&w, &r, 1);
    let checked = |commit: &str| w.s.with(|tx| checks(tx, "api", &ops::get(tx, &id)?.key, commit)).unwrap();
    assert_eq!(checked(&second), "No Prepare or Verify of its own ran on it.");
    let stage: Option<String> = w.s.with(|tx| tx.query_row("SELECT stage FROM integration_entries WHERE task = ?1", [ops::get(tx, &id)?.key], |r| r.get(0)).map_err(sql)).unwrap();
    assert_eq!(stage.as_deref(), Some("verifying"));
}
