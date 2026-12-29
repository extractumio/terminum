// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-285 with AC-230's options for each of several questions: the answer goes on only with a pick for every one.

use super::*;

/// Three numbered questions, the first listing its options in the text with "-".
const THREE: &str = "Why you are needed: three choices are yours.\nRecommended:\n1. Keep v1 a month: they move by then.\n   - keep\n   - drop\n2. Ship on Friday.\n3. Tell the clients.\nDetails: the task moves the clients to one API.";

/// THREE's questions, each with its options, keep, fri and mail recommended.
fn several() -> Value {
    json!({"questions": THREE, "kind": "operational", "decisions": [
        {"options": [{"id": "keep", "label": "Keep v1"}, {"id": "drop", "label": "Drop v1"}], "recommended": "keep"},
        {"options": [{"id": "fri", "label": "Friday"}, {"id": "mon", "label": "Monday"}], "recommended": "fri"},
        {"options": [{"id": "mail", "label": "Mail them"}, {"id": "no", "label": "Do not"}], "recommended": "mail"}]})
}

fn picks(question: &str, ids: &[&str]) -> Value {
    json!({"choice": "option", "question": question, "options": ids})
}

#[tokio::test]
async fn ac285_ac230_several_questions_go_on_only_with_a_pick_for_each() {
    let stage = Theirs::new("answer-several", "claude", "").await;
    let (task, question) = asked(&stage.app.tasks, &stage.root, &stage.app.tmux.local.key("%999"), several());
    let each = "Choose an option for each of its 3 questions.";
    for (body, error) in [
        (json!({"choice": "option", "question": question, "option": "keep"}), each),
        (picks(&question, &["keep", "fri"]), each),
        (picks(&question, &["keep", "fri", "mail", "no"]), each),
        (picks(&question, &["keep", "mail", "fri"]), "That option is not on the question."),
        (json!({"choice": "option", "question": question, "option": "keep", "options": ["keep", "fri", "mail"]}), "An option goes with the option's press alone."),
    ] {
        let (_, said) = stage.press(&task.id, body.clone()).await;
        assert_eq!(said["error"].as_str(), Some(error), "refused before a RUN window opens: {body}");
    }
    assert!(!history(&stage.app.tasks, &task.id).iter().any(|e| e["kind"] == "answer" || !e["choice"].is_null()), "nothing kept");
    assert_eq!(store_status(&stage, &task.id), "WAIT FOR HUMAN");
    let (status, said) = stage.press(&task.id, picks(&question, &["drop", "fri", "mail"])).await;
    assert_eq!((status, said.clone()), (StatusCode::OK, json!({"run": true, "comment": "Go ahead with options: 1. drop; 2. fri; 3. mail."})), "{said}");
    let pressed: Answered = serde_json::from_value(picks(&question, &["drop", "fri", "mail"])).unwrap();
    going(&stage.app, &task.id, Some(pressed), async { Ok(json!({"ok": true})) }).await.unwrap();
    let h = history(&stage.app.tasks, &task.id);
    let chose = h.iter().find(|e| !e["choice"].is_null()).expect("the picks are the choice");
    assert_eq!(chose["choice"], json!({"question": question, "options": ["drop", "fri", "mail"], "recommended": false}));
    assert_eq!(chose["text"], "Selected options: 1. drop; 2. fri; 3. mail.", "the agent reads them by get_task");
    let line = h.iter().find(|e| e["kind"] == "answer").unwrap();
    assert!(line["text"].as_str().unwrap().ends_with("chose options"), "{line}");
    assert_eq!(line["answer"]["way"], "run");
}

#[tokio::test]
async fn ac285_ac230_recommended_on_several_questions_takes_each_recommended_option() {
    let stage = Theirs::new("answer-several-rec", "claude", "").await;
    let (task, question) = asked(&stage.app.tasks, &stage.root, &stage.app.tmux.local.key("%999"), several());
    let (_, said) = stage.press(&task.id, json!({"choice": "recommended", "question": question})).await;
    assert_eq!(said, json!({"run": true, "comment": RECOMMENDED}));
    going(&stage.app, &task.id, Some(answered(Choice::Recommended, &question)), async { Ok(json!({"ok": true})) }).await.unwrap();
    let h = history(&stage.app.tasks, &task.id);
    assert!(h.iter().any(|e| e["choice"] == json!({"question": question, "options": ["keep", "fri", "mail"], "recommended": true})));
    // the same picks again (an answer that did not go) are the same choice; others are refused
    let again = |ids: &[&str]| stage.app.tasks.with(|tx| choices::record(tx, &ops::get(tx, &task.id)?, &question,
        &ids.iter().map(|s| s.to_string()).collect::<Vec<_>>(), ops::now()));
    assert!(!again(&["keep", "fri", "mail"]).unwrap().1);
    assert_eq!(again(&["keep", "mon", "mail"]).unwrap_err(), "An option was already chosen for this question.");
}

#[tokio::test]
async fn ac285_ac230_several_picks_into_a_live_session_type_the_fixed_words() {
    let stage = Theirs::new("answer-several-typed", "claude", "").await;
    let (task, question) = stage.asked_here("claude", several());
    let (_, said) = stage.press(&task.id, json!({"choice": "option", "question": question, "option": "keep"})).await;
    assert_eq!(said["error"].as_str(), Some("Choose an option for each of its 3 questions."));
    assert!(stage.typed_nothing(), "one pick types nothing");
    let (status, said) = stage.press(&task.id, picks(&question, &["keep", "mon", "no"])).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    assert_eq!(stage.prompts(1).await, vec![Choice::Option.typed(&task.id)]);
    let h = history(&stage.app.tasks, &task.id);
    assert!(h.iter().any(|e| e["choice"] == json!({"question": question, "options": ["keep", "mon", "no"], "recommended": false})));
    assert_eq!(store_status(&stage, &task.id), "IN PROGRESS");
}

/// terminum-supervisor.md AC-251: what the owner writes on a design's sign-off asks for changes; it approves nothing and starts nothing.
#[tokio::test]
async fn ac285_ac251_words_on_a_designs_sign_off_ask_for_changes() {
    let stage = Theirs::new("answer-sign-off", "claude", "").await;
    let (card, question) = stage.app.tasks.with(|tx| {
        let (t, card) = (ops::create(tx, HUMAN, NewTask { title: "Change the format".into(), ..Default::default() }, 1)?,
            ops::create(tx, HUMAN, NewTask { title: "Decide on the design".into(), ..Default::default() }, 1)?);
        let by = crate::roles::supervisor::author(tx, &t.project)?;
        let options = json!({"kind": "strategic", "options": [{"id": "approve", "label": "Approve"}, {"id": "revise", "label": "Request changes"}], "recommended": "revise"});
        let question = crate::tasks::comments::wait_for_owner(tx, &by, &card, ASKED, &options, 2)?;
        tx.execute("INSERT INTO supervisor_design_gates (task, project, tier, evidence, scope, existing_review, opened, deadline, status, blocker, owner_question)
            VALUES (?1, ?2, 3, 'x', '[]', 0, 1, 1, 'escalated', ?3, ?4)", (&t.key, &t.project, &card.key, &question)).map_err(ops::sql)?;
        Ok((card, question))
    }).unwrap();
    let (status, said) = stage.press(&card.id, json!({"choice": "answer", "question": question, "text": "Keep the old table a month."})).await;
    assert_eq!((status, said.clone()), (StatusCode::OK, json!({"recorded": true})), "{said}");
    let h = history(&stage.app.tasks, &card.id);
    assert!(commented(&h, "Keep the old table a month."), "the words are the owner's comment");
    assert!(h.iter().any(|e| e["choice"] == json!({"question": question, "option": "revise"})), "and ask for changes");
    let line = &h.iter().find(|e| e["kind"] == "answer").unwrap()["answer"];
    assert_eq!((&line["option"], &line["way"]), (&json!("revise"), &json!("recorded")));
    assert!(stage.typed_nothing());
}
