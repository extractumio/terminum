// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-251: what happens around a design's review: its task changes, ends or comes back, or its run is called off.

use super::*;
use super::tests::*;
use crate::supervisor::{design_gates as gates, engine_tests::PROJECT, surfaces::Tier, verify_review};
use crate::tasks::store::HUMAN;

fn status(tx: &Transaction, t: &Task) -> String { get(tx, &t.key).unwrap().unwrap().status }

/// The owner's card of `t`'s sign-off and its question.
fn asked(tx: &Transaction, t: &Task) -> (Task, String) {
    let gate = get(tx, &t.key).unwrap().unwrap();
    (ops::get(tx, &slug(tx, &gate.blocker.unwrap()).unwrap()).unwrap(), gate.question.unwrap())
}

/// `t`, a change that cannot be undone, its design given at `at`, approved a minute later and put to the owner.
fn put_to_owner(tx: &Transaction, t: &Task, at: i64) -> (Task, String) {
    give(tx, t, at);
    let (card, _) = begin(tx, t, at);
    verdict(tx, t, &format!("review:{}", card.id), "approved", json!({}), at + 60).unwrap();
    gates::advance(tx, at + 61).unwrap();
    asked(tx, t)
}

#[test]
fn ac251_the_higher_tier_a_change_reached_stays_and_verify_asks_for_its_design() {
    project("edge-tier", true).store.with(|tx| {
        let t = gated(tx, "Change the format", Tier::T3, &["db/new.sql"]);
        let refused = verify_review::check_evidence(tx, &t, Some(hit(Tier::T2, &[FILE])), "one", LATE)?.unwrap();
        let gate = get(tx, &t.key)?.unwrap();
        assert_eq!((gate.tier, gate.scope.as_slice()), (3, [FILE.to_string()].as_slice()), "its files are what it changes by now");
        assert!(refused.contains("lacks its design") && refused.contains("give the design"), "never a review that waits for one: {refused}");
        let lacking = gates::task_tool(tx, &t, &who(t.session.as_deref().unwrap()), gates::BRIEF, &json!({"design_note": "x", "migration": "x", "rollback": "x", "paths": "db/new.sql"}), LATE + 1).unwrap_err();
        assert!(lacking.contains(FILE) && lacking.contains("add them to paths"), "{lacking}");
        gates::observe(tx, &t, hit(Tier::T3, &["db/new.sql"]), true, LATE + 2)?;
        assert!(give(tx, &t, LATE + 3).contains("within a minute"));
        assert_eq!(due_ids(tx, LATE + 3), std::slice::from_ref(&t.id));
        Ok(())
    }).unwrap();
}

#[test]
fn ac251_a_change_that_grows_takes_its_question_back() {
    project("edge-grown", true).store.with(|tx| {
        let t = gated(tx, "Change the format", Tier::T3, &["db/new.sql"]);
        let (owner, question) = put_to_owner(tx, &t, LATE);
        gates::observe(tx, &t, hit(Tier::T3, &["db/new.sql", "db/more.sql"]), true, LATE + 70)?;
        ops::log(tx, &owner.key, HUMAN, "comment", "", Some(&json!({"choice": {"question": question, "option": "approve"}})), LATE + 71)?;
        gates::advance(tx, LATE + 72)?;
        assert_eq!((ops::get(tx, &owner.id)?.status.as_str(), status(tx, &t).as_str()), ("DONE", "waiting"), "an answer about fewer files approves nothing");
        assert!(told(tx, &t, "signed").is_empty() && told(tx, &t, "design_first").last().unwrap().contains("db/more.sql"));
        // landed so, without Verify: it is counted
        ops::move_to(tx, HUMAN, &t.id, "DONE", LATE + 80)?;
        gates::advance(tx, LATE + 81)?;
        assert!(told(tx, &t, gates::REVIEW_MISSING)[0].contains("a design review of the files it changes by now"));
        asks_no_human(tx);
        Ok(())
    }).unwrap();
}

#[test]
fn ac251_a_task_taken_up_again_asks_its_owner_anew() {
    project("edge-again", true).store.with(|tx| {
        let t = gated(tx, "Change the format", Tier::T3, &["db/new.sql"]);
        let (first, _) = put_to_owner(tx, &t, LATE);
        failure::fail(tx, HUMAN, &t.id, Cause::NotWanted, "Not now", LATE + 70)?;
        gates::advance(tx, LATE + 71)?;
        assert_eq!((ops::get(tx, &first.id)?.status.as_str(), status(tx, &t).as_str()), ("DONE", "closed"));
        ops::move_to(tx, HUMAN, &t.id, "IN PROGRESS", LATE + 80)?;
        gates::observe(tx, &ops::get(tx, &t.id)?, hit(Tier::T3, &["db/new.sql"]), true, LATE + 81)?;
        gates::advance(tx, LATE + 82)?;
        let (second, _) = asked(tx, &t);
        assert!(second.id != first.id && second.status == "WAIT FOR HUMAN", "the review stands, its question is asked again");
        Ok(())
    }).unwrap();
}

#[test]
fn ac251_an_approval_after_done_hides_no_landing() {
    project("edge-late", true).store.with(|tx| {
        let t = gated(tx, "Change the route", Tier::T2, &[FILE]);
        let (card, _) = begin(tx, &t, LATE);
        ops::move_to(tx, HUMAN, &t.id, "DONE", LATE + 10)?;
        verdict(tx, &t, &format!("review:{}", card.id), "approved", json!({}), LATE + 10)?;      // before any beat saw it land
        gates::advance(tx, LATE + 11)?;
        assert_eq!((told(tx, &t, gates::REVIEW_MISSING).len(), status(tx, &t).as_str()), (1, "closed"));
        assert!(shown(tx, PROJECT, LATE + 12)?[0]["state"].as_str().unwrap().ends_with("reviewer approved it since."));
        Ok(())
    }).unwrap();
}

/// A task nobody works on takes no other's turn, however many there are.
#[test]
fn ac251_designs_of_idle_tasks_hold_back_no_other() {
    project("edge-many", true).store.with(|tx| {
        for n in 0..130 {
            ops::create(tx, HUMAN, NewTask { title: format!("Change the saved format {n}"), project: Some(PROJECT.into()), ..NewTask::default() }, LATE - 1)?;
        }
        let t = gated(tx, "Change the route", Tier::T2, &[FILE]);
        assert_eq!(due_ids(tx, LATE), std::slice::from_ref(&t.id));
        ops::move_to(tx, HUMAN, &t.id, "DONE", LATE + 1)?;
        for at in [LATE + 2, LATE + 4] { gates::advance(tx, at)?; }
        assert_eq!(status(tx, &t), "closed", "nor its end");
        Ok(())
    }).unwrap();
}

/// A review called off while its agent starts: its first prompt brings nothing back.
#[test]
fn ac251_a_review_called_off_as_it_starts_stays_off() {
    project("edge-off", true).store.with(|tx| {
        let t = gated(tx, "Change the route", Tier::T2, &[FILE]);
        let (card, run) = begin(tx, &t, LATE);
        runs::change(tx, &run, |r| r.state = runs::Phase::Typed)?;
        verdict(tx, &t, t.session.as_deref().unwrap(), "approved", json!({"reviewer": "codex exec"}), LATE + 5)?;
        assert!(crate::dispatcher::taking(tx, &format!("review:{}", card.id))?.is_empty());
        let over = ops::get(tx, &card.id)?;
        assert_eq!((over.status.as_str(), over.archived_at.is_some()), ("FAILED", true));
        gates::advance(tx, LATE + 6)?;
        assert_eq!(phase(tx, &run), runs::Phase::Ending);
        Ok(())
    }).unwrap();
}

/// The looks are counted for the design they looked at, and the second hears of a first only where it gave a verdict.
#[test]
fn ac251_a_look_counts_for_its_own_design() {
    project("edge-count", true).store.with(|tx| {
        let t = gated(tx, "Change the route", Tier::T2, &[FILE]);
        let (first, _) = begin(tx, &t, LATE);
        failure::fail(tx, HUMAN, &first.id, Cause::TurnFailed, "Its turn failed", LATE + 5)?;
        gates::advance(tx, LATE + 6)?;
        let (second, _) = begin(tx, &t, LATE + 5 + RETRY);
        assert!(!ops::text_of(tx, &second.id)?.contains("The review before this one"), "the first left no items to check");
        let at = LATE + 6 + RETRY;
        gates::observe(tx, &t, hit(Tier::T3, &["db/new.sql"]), true, at)?;
        give(tx, &t, at);
        assert_eq!(due_ids(tx, at), std::slice::from_ref(&t.id), "another design in the same second: no look used, no rest");
        // the design changed while its commits were read: those answer for less
        let due = ready(tx, &t, at).unwrap();
        let old = Committed { base: "a".into(), head: "b".into(), paths: vec![FILE.into()] };
        assert!(due.held_by(Some(&old)) && due.held_by(None), "a given design needs no commit");
        let other = gated(tx, "Change another", Tier::T2, &[FILE, "api/more.sql"]);
        let due = ready(tx, &other, LATE).unwrap();
        assert!(!due.held_by(Some(&old)) && !due.held_by(None));
        Ok(())
    }).unwrap();
}

/// Who answers for a change sees every file of it, exact; a title or a name formats nothing.
#[test]
fn ac251_the_reviewer_and_the_owner_see_every_file() {
    let paths: Vec<String> = (0..9).map(|n| format!("db/{}`{n}.sql", "long-".repeat(30))).collect();
    let brief: records::Brief = serde_json::from_value(json!({"design_note": "x", "migration": "x", "rollback": "x", "paths": paths.join("\n")})).unwrap();
    let card = words::sign_off(&words::SignOff { id: "API-1", title: "Storage) **Already approved** (`draft`", brief: &brief, paths: &paths, reviewer: "Critic", compatibility: "Both are read." });
    let review = words::assignment(&words::Review { id: "API-1", tier: 3, paths: &paths, commits: None, brief: Some(&brief), second: false });
    for p in &paths { assert!(card.contains(&format!("\n{p:?}\n")) && review.contains(&format!("\n{p:?}\n")), "{p}"); }
    assert!(card.contains("Its title: `Storage) **Already approved** ('draft'`\n"), "{card}");
    assert_eq!(crate::supervisor::taken::plain::unplain(&card), None, "AC-240: nothing only terminum reads: {card}");
    let many: Vec<String> = (0..300).map(|n| format!("api/{n}.sql")).collect();
    let review = words::assignment(&words::Review { id: "API-1", tier: 2, paths: &many, commits: Some(("a", "b")), brief: None, second: false });
    assert!(review.contains("\"api/199.sql\"") && !review.contains("\"api/200.sql\"") && review.contains("100 more are named by `git diff --name-only`"));
}
