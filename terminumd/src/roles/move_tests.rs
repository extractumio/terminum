// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-295: a manager moves a task of its project to another project.

use super::*;

fn moving(id: &str, project: &str) -> Value {
    json!({"id": id, "project": project, "reason": "The change is in web's repository."})
}

#[tokio::test]
async fn ac295_a_task_and_its_subtasks_take_the_next_free_ids_and_keep_the_old_ones() {
    let (app, _) = app("roles-move");
    let (lead, kid, linked, web_last) = app.tasks.with(|tx| {
        let (lead, kid, linked) = (task_in(tx, "api", "lead"), task_in(tx, "api", "kid"), task_in(tx, "api", "linked"));
        crate::tasks::family::set_parent(tx, HUMAN, &kid, Some(&lead), 2)?;
        ops::link(tx, HUMAN, &linked, Some(PLAIN), 2)?;
        Ok((lead, kid, linked, task_in(tx, "web", "web's own")))
    }).unwrap();
    assert_eq!(web_last, "WEB-1");
    let said = call(&app, BOSS, "move_task_to_project", moving(&lead, "web")).await.unwrap();
    assert_eq!(said, format!("{lead} is WEB-2 in web now, with its subtasks WEB-3; {lead} still finds it. It is outside your project from now on: its new project's manager or a human runs it."));
    app.tasks.with(|tx| {
        let (moved, child) = (ops::get(tx, &lead)?, ops::get(tx, &kid)?);
        assert_eq!((moved.id.as_str(), moved.project.as_str(), child.id.as_str(), child.project.as_str()), ("WEB-2", "web", "WEB-3", "web"));
        assert_eq!(child.parent.as_deref(), Some("WEB-2"), "the family moves whole");
        let history = ops::history(tx, "WEB-2")?.to_string();
        assert!(history.contains("Opus · manager moved it to web, as WEB-2"), "{history}");
        assert!(history.contains(&format!("Moved from {lead} by its manager: The change is in web's repository.")), "{history}");
        assert_eq!(ops::create(tx, HUMAN, NewTask { title: "next".into(), text: "b".into(), project: Some("web".into()), ..Default::default() }, 3)?.id, "WEB-4", "web counts on");
        Ok(())
    }).unwrap();
    // by its ID letters, any case; a session stays in its project, unlinked
    call(&app, BOSS, "move_task_to_project", moving(&linked, "WeB")).await.unwrap();
    app.tasks.with(|tx| { let t = ops::get(tx, &linked)?; assert_eq!((t.project.as_str(), t.session.is_none()), ("web", true)); Ok(()) }).unwrap();
    assert_eq!(call(&app, BOSS, "move_task_to_project", moving("WEB-2", "api")).await.unwrap_err(), "WEB-2 is outside your project.", "gone from the manager's reach");
}

#[tokio::test]
async fn ac295_refused_with_what_to_do() {
    let (app, worked) = app("roles-move-no");
    let (lead, kid) = app.tasks.with(|tx| {
        let (lead, kid) = (task_in(tx, "api", "lead"), task_in(tx, "api", "kid"));
        crate::tasks::family::set_parent(tx, HUMAN, &kid, Some(&lead), 2)?;
        Ok((lead, kid))
    }).unwrap();
    for (args, words) in [
        (json!({"id": lead, "project": "web"}), "reason is required".to_string()),
        (json!({"id": lead, "project": "web", "reason": "x".repeat(1001)}), "reason: at most 1000 characters.".into()),
        (moving(&lead, "api"), format!("{lead} is in api already.")),
        (moving(&lead, "Default"), "No project \"Default\": name one by its ID letters or its name: API (api), WEB (web).".into()),
        (moving(&kid, "web"), format!("{kid} is a subtask of {lead}: move {lead}, or take it out with update_task parent \"none\" first.")),
        (moving(&worked, "web"), format!("{worked} runs: stop_task first, then move it.")),
    ] {
        assert_eq!(call(&app, BOSS, "move_task_to_project", args).await.unwrap_err(), words);
    }
    assert!(call(&app, WORKER, "move_task_to_project", moving(&lead, "web")).await.unwrap_err().contains("it is a worker's"), "a manager's tool");
    assert_eq!(in_pane(&app, BOSS, true, true, "move_task_to_project", &moving(&lead, "web")).await.unwrap_err(), SUBAGENT);
    app.tasks.with(|tx| { assert_eq!(ops::get(tx, &lead)?.project, "api", "nothing moved"); Ok(()) }).unwrap();
}
