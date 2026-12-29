// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-240: an entry as things stand by the time it is read or pressed: what it was about moved, closed, came again in
//! other words, or is gone.

use serde_json::json;

use super::{Act, page, tests::{choosing, count, entries, held, press}, words};
use crate::supervisor::{DAY, Rule, communications_tests::choice, config_tests::{engine, filed, fixture, tune, with_failures}, decisions, engine_tests::{NOW, OTHER, PROJECT, Fixture},
    outcomes, people, register, settings};
use crate::tasks::{ops::{self, sql}, store::DISPATCHER};

#[test]
fn ac240_a_key_that_would_do_something_else_by_now_is_refused_until_read_again() {
    let (f, problem) = choosing("stands-moved");
    f.store.with(|tx| {
        let shown = page(tx, PROJECT, None, NOW)?.entries.remove(0);
        let next = shown.card.keys[0].next.clone();
        assert!(next.starts_with("A task to do it goes to TODO."), "{next}");
        // a fix task is opened after the page was drawn
        let p = register::get(tx, PROJECT, problem, NOW)?;
        let fix = crate::supervisor::fix_tasks::make(tx, PROJECT, &p, NOW + 1)?;
        let refused = super::press(tx, PROJECT, shown.id, "first", &next, NOW + 2).unwrap_err();
        assert!(refused.contains("changed since this page was drawn") && refused.contains("Refresh"), "{refused}");
        assert!(page(tx, PROJECT, None, NOW + 2)?.entries[0].chosen.is_none(), "nothing is chosen");
        let done = press(tx, PROJECT, shown.id, "first", NOW + 3)?.unwrap();
        assert_eq!(done.task.unwrap().id, fix);
        let kept = page(tx, PROJECT, None, NOW + 3)?.entries.remove(0);
        assert!(kept.card.decided.contains(&fix), "it keeps its words as they stood at the press: {}", kept.card.decided);
        Ok(())
    }).unwrap();
}

#[test]
fn ac240_a_choice_dropped_with_its_round_keeps_its_words_and_the_list_goes_on() {
    let (f, problem) = choosing("stands-dropped");
    f.store.with(|tx| filed(tx, "round-1", &tune(2.5), NOW).map(drop)).unwrap();
    let before = entries(&f);
    f.write("DELETE FROM supervisor_rounds WHERE run = 'round-high'", []);
    assert_eq!(count(&f, "SELECT count(*) FROM supervisor_decisions"), 0, "the choice went with its round");
    let after = entries(&f);
    assert_eq!(after.len(), before.len());
    let lost = after.last().unwrap();
    assert_eq!(lost.card.happened, before.last().unwrap().card.happened);
    assert!(lost.gone.as_deref().is_some_and(|why| why.contains("no longer keeps")) && lost.card.keys.iter().all(|key| key.act != Act::Press));
    held(lost);
    // the store gives its number again to the next choice, which is another
    super::tests::round(&f, "high", "round-again");
    f.store.with(|tx| {
        assert!(press(tx, PROJECT, lost.id, "first", NOW + 1).unwrap_err().contains("no longer keeps"));
        decisions::propose(tx, PROJECT, Some("round-again"), choice(problem, "budget", None), NOW + 1)?;
        decisions::advance(tx, PROJECT, NOW + 1)?;
        let listed = page(tx, PROJECT, None, NOW + 1)?.entries;
        assert_eq!(listed.len(), before.len() + 1);
        assert!(listed[0].gone.is_none() && listed.last().unwrap().gone.is_some());
        Ok(())
    }).unwrap();
}

#[test]
fn ac240_a_choice_whose_problem_closed_before_it_was_listed_is_listed_all_the_same() {
    let (f, problem) = choosing("stands-closed");
    f.store.with(|tx| {
        decisions::propose(tx, PROJECT, Some("round-high"), choice(problem, "budget", None), NOW)?;
        tx.execute("UPDATE supervisor_problems SET state = 'accepted' WHERE id = ?1", [problem]).map_err(sql)?;
        decisions::advance(tx, PROJECT, NOW + 1)?;
        let listed = page(tx, PROJECT, None, NOW + 1)?.entries;
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].gone.as_deref(), Some("The problem it was about is closed."));
        listed.iter().for_each(held);
        Ok(())
    }).unwrap();
}

#[test]
fn ac240_an_option_kept_without_saying_whether_it_leaves_work_claims_neither() {
    let (f, _) = choosing("stands-older");
    f.write("UPDATE supervisor_decisions SET choices = json_remove(choices, '$.options[0].work')", []);
    f.store.with(|tx| {
        let entry = page(tx, PROJECT, None, NOW)?.entries.remove(0);
        assert_eq!(entry.card.keys[0].next, "Your choice is kept with the problem. Nothing starts by itself.");
        let done = press(tx, PROJECT, entry.id, "first", NOW + 1)?.unwrap();
        assert_eq!(done.came, "Kept with the problem. No task was made for it.");
        Ok(())
    }).unwrap();
}

/// The owner's choice lands on a fix task that itself waits for their answer to something else.
#[test]
fn ac240_a_choice_is_no_answer_to_a_question_its_fix_task_waits_on() {
    let (f, problem) = choosing("stands-asks");
    f.store.with(|tx| {
        let p = register::get(tx, PROJECT, problem, NOW)?;
        let fix = crate::supervisor::fix_tasks::make(tx, PROJECT, &p, NOW)?;
        ops::questions(tx, DISPATCHER, &fix, "Which port?", NOW + 1)?;
        ops::move_to(tx, DISPATCHER, &fix, "WAIT FOR HUMAN", NOW + 1)?;
        let entry = page(tx, PROJECT, None, NOW + 1)?.entries.remove(0);
        press(tx, PROJECT, entry.id, "first", NOW + 2)?.unwrap();
        assert_eq!(ops::answers(tx, &fix)?, Some(Vec::new()), "the port is still asked");
        let carried = crate::tasks::comments::carried(tx, &fix, None, true)?;
        assert!(carried.theirs.iter().any(|(_, _, text)| text.contains("First fix")), "a fresh start carries it beside the answers: {carried:?}");
        let acts = people::owner_actions(tx, PROJECT, NOW + 2, NOW + DAY)?;
        assert_eq!(acts.len(), 1, "one press, one act of the owner's");
        ops::comment(tx, crate::tasks::store::HUMAN, &fix, "8080", NOW + 3)?;
        assert_eq!(ops::answers(tx, &fix)?, Some(vec!["8080".to_string()]));
        Ok(())
    }).unwrap();
}

#[test]
fn ac253_a_change_written_in_another_way_is_listed_once() {
    let f = with_failures("stands-same", 2);
    let mute = |reason: &str, until: i64| json!({"detector":"flow.failed_repeat","action":{"operation":"mute","mode":"off","reason":reason,"until":until}});
    let window = settings::Settings::default().detector(Rule::FailedRepeat).window_days;
    let mut whole = tune(2.5);
    whole["action"]["window_days"] = json!(window);
    f.store.with(|tx| {
        for (round, change, listed) in [("round-1", tune(2.5), 1), ("round-2", whole, 1), ("round-3", tune(2.6), 2),
            ("round-4", mute("The move", NOW + 20 * DAY), 3), ("round-5", mute("Too noisy", NOW + 20 * DAY + 60), 3), ("round-6", mute("The move", NOW + 30 * DAY), 4),
            ("round-7", json!({"detector":"flow.failed_repeat","action":{"operation":"owner_review","target":"page"}}), 5),
            ("round-8", json!({"detector":"flow.failed_repeat","action":{"operation":"owner_review","target":"charter"}}), 6)]
        {
            filed(tx, round, &change, NOW)?;
            assert_eq!(page(tx, PROJECT, None, NOW)?.entries.len(), listed, "{round}: {change}");
        }
        Ok(())
    }).unwrap();
}

#[test]
fn ac240_ac253_a_listed_change_that_cannot_be_read_stops_neither_the_page_nor_a_proposal() {
    let f = with_failures("stands-unreadable", 2);
    f.store.with(|tx| filed(tx, "round-1", &tune(2.5), NOW).map(drop)).unwrap();
    f.write("UPDATE supervisor_config_changes SET detector = 'gone.check', proposal = replace(proposal, 'flow.failed_repeat', 'gone.check')", []);
    f.store.with(|tx| {
        filed(tx, "round-2", &tune(2.5), NOW + 1)?;
        let listed = page(tx, PROJECT, None, NOW + 1)?.entries;
        assert_eq!(listed.len(), 2);
        assert!(listed[0].gone.is_none() && listed[1].gone.as_deref().is_some_and(|why| why.contains("no longer keeps")));
        Ok(())
    }).unwrap();
}

#[test]
fn ac240_ac253_a_listed_engine_request_follows_where_requests_go_and_the_switch() {
    let f = fixture("stands-engine");
    f.store.with(|tx| {
        filed(tx, "round-1", &engine("query"), NOW)?;
        let shown = page(tx, PROJECT, None, NOW)?.entries.remove(0);
        assert!(shown.card.happened.contains("No project is chosen") && shown.card.keys[0].next.contains("in this project"));
        let mut saved = settings::read(tx, PROJECT)?;
        saved.settings.engine_board = Some(OTHER.into());
        settings::write_at(tx, PROJECT, saved.revision, saved.settings, NOW + 1)?;
        let entry = page(tx, PROJECT, None, NOW + 1)?.entries.remove(0);
        assert!(entry.card.happened.contains("receives such requests") && !entry.card.happened.contains("No project is chosen"), "{}", entry.card.happened);
        held(&entry);
        assert!(super::press(tx, PROJECT, entry.id, "do", &shown.card.keys[0].next, NOW + 2).unwrap_err().contains("changed since"));
        let task = press(tx, PROJECT, entry.id, "do", NOW + 2)?.unwrap().task.unwrap();
        assert_eq!(task.project, OTHER);
        assert!(!ops::text_of(tx, &task.id)?.contains("How long each review took"), "another project's board reads none of the round's words");
        filed(tx, "round-2", &engine("tool"), NOW + 3).map(drop)
    }).unwrap();
    f.write("UPDATE supervisor_taken SET chosen = NULL, chosen_at = NULL", []);
    f.write("UPDATE supervisor_config_changes SET task = NULL, decision = NULL", []);
    f.write("UPDATE project_supervisor SET enabled = 0 WHERE project = ?1", [PROJECT]);
    let entry = entries(&f).remove(0);
    assert!(entry.gone.as_deref().is_some_and(|why| why.contains("switched off since")) && entry.card.keys.iter().all(|key| key.act != Act::Press), "{entry:?}");
}

#[test]
fn ac240_agents_words_stand_as_written_and_a_label_or_question_with_terminums_own_is_kept_out() {
    let (f, problem) = choosing("stands-literal");
    f.store.with(|tx| {
        let mut asked = json!({"problem":problem,"kind":"budget","why":"See [the plan](https://evil.example/x) first","recommend_why":"It is *safe*.","waiting":"A week.",
            "recommended":"a","options":[{"id":"a","label":"Wait [here](flow.failed_repeat)","work":false},{"id":"b","label":"Act","work":true}]});
        let refused = decisions::propose(tx, PROJECT, Some("round-high"), serde_json::from_value(asked.clone()).unwrap(), NOW).unwrap_err();
        assert!(refused.contains("flow.failed_repeat"), "{refused}");
        asked["options"][0]["label"] = json!("Wait");
        decisions::propose(tx, PROJECT, Some("round-high"), serde_json::from_value(asked).unwrap(), NOW)?;
        decisions::advance(tx, PROJECT, NOW)?;
        let words = page(tx, PROJECT, None, NOW)?.entries.remove(0).card.happened;
        assert!(words.contains("\\[the plan\\](https://evil.example/x)") && words.contains("\\*safe\\*"), "no link or mark of the agent's: {words}");
        Ok(())
    }).unwrap();
    f.write("UPDATE supervisor_decisions SET recurring = 'Shall {\"detector\":\"flow.failed_repeat\"} go?'", []);
    let entry = entries(&f).remove(0);
    assert!(entry.card.happened.contains("so it is not shown here") && !entry.card.happened.contains("detector"), "{}", entry.card.happened);
    held(&entry);
}

#[test]
fn ac253_a_long_quiet_and_a_review_of_the_owners_say_what_the_replay_found() {
    let f = with_failures("stands-replay", 2);
    f.store.with(|tx| {
        filed(tx, "round-1", &json!({"detector":"flow.failed_repeat","action":{"operation":"mute","mode":"digest","reason":"Quiet","until":NOW + 30 * DAY}}), NOW)?;
        filed(tx, "round-2", &json!({"detector":"flow.failed_repeat","action":{"operation":"owner_review","target":"page"}}), NOW)?;
        for entry in page(tx, PROJECT, None, NOW)?.entries {
            assert!(entry.card.happened.contains("On the project's past data, week by week from"), "{}", entry.card.happened);
        }
        Ok(())
    }).unwrap();
}

#[test]
fn ac247_a_card_judged_no_more_opens_no_breaker() {
    let f = Fixture::new("stands-retired");
    f.write("INSERT INTO project_supervisor (project, enabled, generation, enabled_at) VALUES (?1, 1, 1, 1)", [PROJECT]);
    for id in [1, 2, 3] {
        f.write("INSERT INTO supervisor_actions (id, project, detector, response, kind, source, fingerprint, target, at, retired)
            VALUES (?1, ?2, 'flow.failed_repeat', 'R3', 'card', ?1, 'f', '', ?3, ?1 < 3)", (id, PROJECT, NOW));
        f.write("INSERT INTO supervisor_outcomes VALUES (?1, 0, ?2, 'wrong', 'Closed without an answer.')", (id, NOW));
    }
    f.store.with(|tx| {
        let action = outcomes::find(tx, PROJECT, outcomes::Kind::Card, "3")?.unwrap();
        crate::supervisor::breakers::wrong(tx, PROJECT, &action, false, NOW)?;
        assert!(crate::supervisor::breakers::open_id(tx, PROJECT, "flow.failed_repeat", "R3")?.is_none(), "one wrong action, not three");
        assert!(words::STARTS.contains("the project's manager"));
        Ok(())
    }).unwrap();
}
