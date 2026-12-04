// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-230 and AC-157: recording a choice uses the existing human-answer path.

use super::*;
use crate::tasks::{closeout::ASKED, ops::{self, NewTask}, store::Store, tools::{self, Who}};

fn fixture(name: &str) -> (Store, std::path::PathBuf, Who, String) {
    let dir = crate::testutil::fresh_dir(name);
    let store = Store::open(dir.join("kanban.sqlite"));
    let who = Who { conversation: None, key: "tmux:local:terminum:%7".into(), agent: "claude".into(), title: "Testing".into(), project: None, dir: None, supervisor: false };
    let task = store.with(|tx| ops::create(tx, HUMAN, NewTask { title: "Choose API version".into(),
        session: Some(who.key.clone()), ..Default::default() }, 1)).unwrap().id;
    (store, dir, who, task)
}

fn args(task: &str) -> Value {
    json!({"id": task, "questions": ASKED, "kind": "operational",
           "options": [{"id": "retry", "label": "Retry"}, {"id": "wait", "label": "<b>Wait</b>"}], "recommended": "wait"})
}

#[test]
fn ac230_ask_human_refuses_invalid_fields_before_moving_or_adding_a_comment() {
    let (store, dir, who, task) = fixture("question-refusals");
    for (field, value, error) in [
        ("kind", json!("routine"), "kind must be operational or strategic."),
        ("options", json!("Retry"), "options must be an array"),
        ("options", json!([{"id": "wait"}]), "Each option must have a string id and label."),
        ("options", json!([{"id": "wait", "label": "One"}, {"id": "wait", "label": "Two"}]), "Option IDs and labels must be distinct."),
        ("options", json!([{"id": "wait", "label": " " }]), "Option labels must be"),
        ("options", json!([{"id": "wait", "label": "Two\nlines"}]), "Option labels must be plain, single-line text."),
        ("options", json!([{"id": "wait", "label": "Wait"}, {"id": "/start", "label": "Start"}]), "Option IDs must be"),
        ("options", json!([{"id": "wait", "label": "W".repeat(LABEL_MOST + 1)}]), "Option labels must be"),
        ("recommended", json!("absent"), "recommended must be an ID of a listed option."),
        ("recommended", Value::Null, "Questions with options require kind and recommended."),
        ("kind", Value::Null, "Questions with options require kind and recommended."),
    ] {
        let mut a = args(&task);
        a[field] = value;
        let refused = tools::run(&store, &dir, &who, "ask_human", &a).unwrap_err();
        assert!(refused.starts_with(error), "{field}: {refused}");
    }
    store.with(|tx| {
        assert_eq!(ops::get(tx, &task)?.status, "TODO");
        assert!(ops::history(tx, &task)?.as_array().unwrap().iter().all(|e| e["kind"] != "comment"));
        Ok(())
    }).unwrap();
}

/// An option recorded on a question still waiting, as a press of terminum-dispatcher.md AC-285 checks and records it.
fn record_waiting(tx: &Transaction, task: &str, question: &str, option: &str, at: i64) -> Result<(String, bool), String> {
    let t = ops::get(tx, task)?;
    still_waits(tx, &t, question)?;
    record(tx, &t, question, &[option.to_string()], at)
}

#[test]
fn ac230_ac157_picks_once_and_free_text_uses_the_same_resume_path() {
    let (store, dir, who, task) = fixture("question-choices");
    let a = args(&task);
    tools::run(&store, &dir, &who, "ask_human", &a).unwrap();
    let event = store.with(|tx| {
        let t = ops::get(tx, &task)?;
        let question = waiting(tx, &t)?.unwrap();
        let e = ops::history(tx, &task)?.as_array().unwrap().iter().find(|e| e["id"] == question).unwrap().clone();
        assert_eq!(e["question"], json!({"kind": a["kind"], "options": a["options"], "recommended": a["recommended"]}));
        assert_eq!(e["text"], a["questions"]);
        Ok(question)
    }).unwrap();
    let choose = |event: &str, option: &str| store.with(|tx| record_waiting(tx, &task, event, option, 10));
    assert_eq!(choose(&event, "missing").unwrap_err(), "That option is not on the question.");
    let (picked, kept) = choose(&event, "wait").unwrap();
    assert!(kept);
    assert_eq!(choose(&event, "wait").unwrap(), (picked.clone(), false));
    assert_eq!(choose(&event, "retry").unwrap_err(), "An option was already chosen for this question.");
    store.with(|tx| {
        assert!(ops::change_comment(tx, HUMAN, &task, &picked, Some("changed"), 10).is_err());
        let human = ops::comment(tx, HUMAN, &task, "Give it an hour.", 11)?;
        let history = ops::history(tx, &task)?;
        let e = history.as_array().unwrap().iter().find(|e| e["id"] == picked).unwrap();
        assert_eq!(e["author_kind"], "human");
        assert_eq!(e["choice"], json!({"question": event, "option": "wait"}));
        assert!(history.as_array().unwrap().iter().any(|e| e["id"] == human && e.get("choice").is_none()));
        assert_eq!(ops::answers(tx, &task)?.unwrap(), ["Selected option: wait.", "Give it an hour."]);
        assert_eq!(ops::get(tx, &task)?.status, "WAIT FOR HUMAN");
        ops::change_comment(tx, HUMAN, &task, &picked, None, 12)?;
        let scrubbed: bool = tx.query_row("SELECT json_extract(data, '$.choice') IS NULL FROM events WHERE id = ?1", [&picked], |r| r.get(0)).map_err(sql)?;
        assert!(scrubbed, "deletion removes the choice as well as the comment text");
        Ok(())
    }).unwrap();
    assert!(choose(&event, "retry").unwrap().1, "removing a choice lets the human choose again");

    tools::run(&store, &dir, &who, "ask_human", &a).unwrap();
    assert_eq!(choose(&event, "wait").unwrap_err(), STALE, "a later question supersedes it");
    let newest = store.with(|tx| {
        let t = ops::get(tx, &task)?;
        let next = waiting(tx, &t)?.unwrap();
        assert_eq!(ops::answers(tx, &task)?.unwrap(), Vec::<String>::new());
        ops::move_to(tx, HUMAN, &task, "IN PROGRESS", 14)?;
        ops::move_to(tx, HUMAN, &task, "WAIT FOR HUMAN", 15)?;
        Ok(next)
    }).unwrap();
    assert_eq!(choose(&newest, "wait").unwrap_err(), STALE, "moving back to waiting does not revive an old question");
}

#[test]
fn ac230_kind_can_be_recorded_without_making_a_free_text_question_selectable() {
    let (store, dir, who, task) = fixture("question-kind");
    tools::run(&store, &dir, &who, "ask_human", &json!({"id": task, "questions": ASKED, "kind": "strategic"})).unwrap();
    store.with(|tx| {
        let t = ops::get(tx, &task)?;
        assert_eq!(asked(tx, &t)?.map(|(_, options)| options), Some(false), "it waits with no option to press");
        assert!(ops::history(tx, &task)?.as_array().unwrap().iter().any(|e| e["question"] == json!({"kind": "strategic"})));
        Ok(())
    }).unwrap();
}

/// Two numbered questions, the first's options listed under it with "-" and numbered inside an indented list.
const TWO: &str = "Why you are needed: two choices are yours.\nRecommended:\n1. Keep v1 a month.\n   1. keep\n   2. drop\n2) Ship on Friday.\n3 Fridays went by.\nDetails: 1. the task moves the clients.";

fn decisions() -> Value {
    json!([{"options": [{"id": "keep", "label": "Keep v1"}, {"id": "drop", "label": "Drop v1"}], "recommended": "keep"},
           {"options": [{"id": "fri", "label": "Friday"}, {"id": "mon", "label": "Monday"}], "recommended": "fri"}])
}

#[test]
fn ac230_numbered_questions_count_only_unindented_numbers_in_order_up_to_details() {
    use crate::tasks::closeout::numbered;
    assert_eq!(numbered(TWO), 2);
    assert_eq!(numbered(ASKED), 1);
    assert_eq!(numbered("Why you are needed: x\nRecommended: 1. Keep it.\n2. Ship it.\nDetails: y"), 2, "the first on Recommended's own line");
    assert_eq!(numbered("Why you are needed: x\nRecommended:\nKeep it: 1. keep, 2. drop.\nDetails: y"), 0);
    assert_eq!(numbered("Why you are needed: x\nRecommended:\n2. Ship it.\nDetails: y"), 0, "the run starts at 1");
    assert_eq!(numbered("1. Why you are needed: x\nRecommended:\n1. Ship it.\nDetails: y"), 1, "only the Recommended part counts");
    assert_eq!(numbered("Why you are needed: x\n**Recommended:**\n**1.** Keep it.\n**2.** Ship it.\nDetails: y"), 2, "bold numbers");
    assert_eq!(numbered("Why you are needed: x\n1. Recommended: keep v1.\n2. Recommended: ship it.\nDetails: y"), 2, "each question its own Recommended line");
}

#[test]
fn ac230_several_numbered_questions_record_options_for_each() {
    let (store, dir, who, task) = fixture("question-several");
    let ask = |extra: Value| {
        let mut a = json!({"id": task, "questions": TWO, "kind": "operational"});
        a.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        tools::run(&store, &dir, &who, "ask_human", &a)
    };
    for (extra, error) in [
        (json!({"options": decisions()[0]["options"], "recommended": "keep"}), "Not asked: Recommended numbers 2 questions"),
        (json!({"decisions": [decisions()[0], decisions()[1], decisions()[1]]}), "Not asked: Recommended numbers 2 questions"),
        (json!({"decisions": decisions(), "recommended": "keep"}), "Give options and recommended for one question, or decisions for several, not both."),
        (json!({"decisions": [decisions()[0], {"options": decisions()[1]["options"]}]}), "decisions: question 2: Questions with options require kind and recommended."),
        (json!({"decisions": [decisions()[0], {"options": decisions()[1]["options"], "recommended": "keep"}]}), "decisions: question 2: recommended must be an ID of a listed option."),
        (json!({"decisions": [decisions()[0], {"options": [], "recommended": "fri", "why": "x"}]}), "decisions: question 2 needs options and recommended, alone."),
        (json!({"decisions": []}), "decisions must be an array of 1 to 9"),
        (json!({"decisions": decisions(), "kind": null}), "Questions with options require kind and recommended."),
    ] {
        let refused = ask(extra.clone()).unwrap_err();
        assert!(refused.starts_with(error), "{extra}: {refused}");
    }
    store.with(|tx| { assert_eq!(ops::get(tx, &task)?.status, "TODO", "nothing asked"); Ok(()) }).unwrap();
    ask(json!({"decisions": decisions()})).unwrap();
    store.with(|tx| {
        let t = ops::get(tx, &task)?;
        let (question, keys) = asked(tx, &t)?.unwrap();
        assert!(keys, "the window shows its keys");
        let e = ops::history(tx, &task)?.as_array().unwrap().iter().find(|e| e["id"] == question).unwrap().clone();
        assert_eq!(e["question"], json!({"kind": "operational", "decisions": decisions()}));
        assert_eq!(recommended(tx, &question)?, Some(vec!["keep".to_string(), "fri".to_string()]));
        Ok(())
    }).unwrap();
    // one decision given as decisions keeps the one-decision shape every reader knows
    let (store, dir, who, task) = fixture("question-one-decision");
    tools::run(&store, &dir, &who, "ask_human", &json!({"id": task, "questions": ASKED, "kind": "strategic", "decisions": [decisions()[0]]})).unwrap();
    store.with(|tx| {
        let question = waiting(tx, &ops::get(tx, &task)?)?.unwrap();
        let e = ops::history(tx, &task)?.as_array().unwrap().iter().find(|e| e["id"] == question).unwrap().clone();
        assert_eq!(e["question"], json!({"kind": "strategic", "options": decisions()[0]["options"], "recommended": "keep"}));
        Ok(())
    }).unwrap();
}

#[test]
fn ac285_closes_is_recorded_alone_and_refused_with_options() {
    let (store, dir, who, task) = fixture("question-closes");
    let mut a = args(&task);
    a["closes"] = json!("yes");
    let refused = tools::run(&store, &dir, &who, "ask_human", &a).unwrap_err();
    assert!(refused.starts_with("closes goes without options"), "{refused}");
    let refused = tools::run(&store, &dir, &who, "ask_human", &json!({"id": task, "questions": ASKED, "closes": "no"})).unwrap_err();
    assert_eq!(refused, "closes: \"yes\" or left out.");
    tools::run(&store, &dir, &who, "ask_human", &json!({"id": task, "questions": ASKED, "closes": "yes"})).unwrap();
    let question = store.with(|tx| Ok(waiting(tx, &ops::get(tx, &task)?)?.unwrap())).unwrap();
    assert!(store.with(|tx| closes(tx, &question)).unwrap(), "the question says it closes");
    let h = store.with(|tx| ops::history(tx, &task)).unwrap();
    assert!(h.as_array().unwrap().iter().any(|e| e["id"] == question.as_str() && e["question"] == json!({"closes": true})), "the page reads it: {h}");
    let (_, plain_dir, plain_who, plain) = fixture("question-not-closes");
    let plain_store = Store::open(plain_dir.join("kanban.sqlite"));
    tools::run(&plain_store, &plain_dir, &plain_who, "ask_human", &json!({"id": plain, "questions": ASKED})).unwrap();
    let asked = plain_store.with(|tx| Ok(waiting(tx, &ops::get(tx, &plain)?)?.unwrap())).unwrap();
    assert!(!plain_store.with(|tx| closes(tx, &asked)).unwrap(), "a question without it does not");
}
