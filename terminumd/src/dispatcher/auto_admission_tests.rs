// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use super::*;
use crate::tasks::tools;

#[tokio::test]
async fn ac170_round_gives_back_both_slots_when_permission_changes_before_run() {
    for (change, reason) in [
        (serde_json::json!({"on": false}), "turned off"),
        (serde_json::json!({"mode": "order"}), "priority and saved order"),
    ] {
        let (root, app) = crate::testutil::app_with_tasks("auto-admission");
        let (pane, pick) = app.tasks.with(|tx| {
            configure(tx, root.to_str().unwrap())?;
            let t = task(tx, "candidate", "P1");
            let (id, _) = round(tx);
            let run = running(tx, "p", &ops::get(tx, &id)?);
            let pane = format!("tmux:local:t:%{run}");
            let pick = chosen(tx, &pane, &t.id, NOW)?;
            let guard = Pick::Round { pane: pane.clone(), key: pick.round.0.clone() };
            assert!(guard.admits(tx, &t)?);
            let mut moved = t;
            moved.project = "other".into();
            assert_eq!(guard.admits(tx, &moved).unwrap_err(), ONLY_ROUND);
            Ok((pane, pick))
        }).unwrap();
        let (key, id) = pick.round.clone();
        let task = pick.task.clone();
        app.tasks.with(|tx| {
            assert_eq!(auto::started_by(tx, &key)?, 1);
            assert_eq!(auto::started_in_day(tx, "api", NOW)?, 1);
            auto::set(tx, "api", &setting(tx).with(&change)?, NOW + 1)
        }).unwrap();
        let refusal = start_chosen(&app, &pane, pick, String::new()).await.unwrap_err();
        app.tasks.with(|tx| {
            assert!(runs::last_of(tx, &task.key)?.is_none(), "{refusal}");
            assert!(refusal.contains(reason) && refusal.contains(&format!("finish {id}.")), "{refusal}");
            assert!(crate::dispatcher::waits::of_task(tx, &task.key)?.is_none());
            assert_eq!(ops::get(tx, &task.id)?.status, "TODO");
            assert_eq!(auto::started_by(tx, &key)?, 0);
            assert_eq!(auto::started_in_day(tx, "api", NOW)?, 0);
            assert_eq!(auto::round_in_pane(tx, &pane)?.unwrap().1.id, id);
            Ok(())
        }).unwrap();
        let who = tools::Who { key: pane.clone(), project: Some("api".into()), title: "Picker".into(),
            agent: "claude".into(), dir: None, supervisor: false, conversation: None };
        let result = "Outcome: ok\nSummary: No starts.\nDetails: The project setting changed.\nFor the human: Nothing.";
        let (said, _) = tools::run(&app.tasks, &root, &who, "finish_task", &serde_json::json!({ "id": id, "result": result })).unwrap();
        app.tasks.with(|tx| {
            assert_eq!(ops::get(tx, &id)?.status, "DONE", "{said}");
            let guard = Pick::Round { pane, key };
            assert_eq!(guard.admits(tx, &ops::get(tx, &task.id)?).unwrap_err(), ONLY_ROUND);
            Ok(())
        }).unwrap();
    }
}
