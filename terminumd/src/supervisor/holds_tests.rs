// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-245: authority-sensitive branches that need stable store fixtures.

use serde_json::json;

use crate::app::Shared;
use crate::dispatcher::runs;
use crate::tasks::{auto, ops::{self, sql}, store::HUMAN};
use super::{Rule, WEEK, engine_tests::{Fixture, PROJECT}, holds::{self, Applied, Kind, Request}, incidents, incidents_api, SCHEMA};

pub(super) fn arm(f: &Fixture, rule: Rule, at: i64) {
    let report = json!({
        "attached_at": at - WEEK, "scanned_at": at, "first_observation": at - 4 * WEEK,
        "limited_history": false, "code_only": true,
        "sources": {"integration": false, "code_host": false, "pool_agents": 0, "routines": 0},
        "detectors": {(rule.id()): {"mode":"live","can_run":true,"unavailable":[],
            "threshold":null,"observed_thresholds":{},"replay_firings":0,
            "holds":{"live_at_attach":true,"replay_judged":0,"replay_right":0}}}
    });
    f.write("INSERT INTO project_supervisor (project, enabled, generation, enabled_at, last_ok, attachment, settings_revision)
        VALUES (?1, 1, 1, ?2, ?2, ?3, 0)", (PROJECT, at, report.to_string()));
}

fn signal(f: &Fixture, rule: Rule, task: Option<&str>, level: u8, at: i64) {
    let measure = json!({"value":5,"baseline":2,"threshold":4,"window_start":at-1,"window_end":at});
    let mut scores = json!({"impact":level,"blast":0,"reversibility":0,"confidence":1.0});
    if level == 3 {
        // What code stops: the cost outlier's runaway raise naming the run (AC-213), not a level 3 alone.
        scores["raised"] = json!({"score":"impact","from":2,"rule":"runaway_run","run":"original","run_dollars":50,"week_dollars":100});
    }
    let evidence = json!([{"table":"runs","id":"original"}]);
    f.write("INSERT INTO supervisor_signals (fingerprint, project, detector, subject_kind, subject_id, metric, evidence,
        measure, scores, first_seen, last_seen, count, state) VALUES ('hold-signal', ?1, ?2, ?3, ?4, 'task_dollars',
            ?5, ?6, ?7, ?8, ?8, 1, 'raised')",
        (PROJECT, rule.id(), if task.is_some() { "task" } else { "project" }, task.unwrap_or(PROJECT),
            evidence.to_string(), measure.to_string(), scores.to_string(), at));
}

/// Task `lead`'s working run `original`: what a level 3 cost outlier stops.
pub(super) fn working_lead(f: &Fixture, at: i64) {
    f.task("lead", Some("Bug"), "P2", "IN PROGRESS", at - 120);
    f.write("UPDATE tasks SET slug = 'FIX-' || number WHERE id = 'lead'", []);
    f.agent("agent");
    f.run("lead", "original", "agent", at - 50);
    f.write("UPDATE runs SET state = 'working', pane_key = 'fixture-pane' WHERE id = 'original'", []);
}

fn applied(result: Option<Applied>) -> Applied {
    result.expect("a hold")
}

#[test]
fn ac245_code_can_hold_a_level_three_run_without_a_round() {
    let f = Fixture::new("holds-code");
    let at = ops::now();
    arm(&f, Rule::CostOutlier, at);
    working_lead(&f, at);
    signal(&f, Rule::CostOutlier, Some("lead"), 3, at);
    f.store.with(|tx| {
        let stopped = applied(holds::automatic(tx, PROJECT, "hold-signal", at)?);
        assert!(!stopped.shadow);
        assert_eq!(stopped.run.unwrap().state, runs::Phase::Left);
        assert!(holds::automatic(tx, PROJECT, "hold-signal", at + 1)?.is_none());
        let (actor, response, rounds): (String, String, i64) = tx.query_row(
            "SELECT actor, response, (SELECT count(*) FROM supervisor_rounds) FROM supervisor_holds WHERE id = ?1",
            [stopped.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(sql)?;
        assert_eq!((actor.as_str(), response.as_str(), rounds), ("system", "R5", 0));
        Ok(())
    }).unwrap();
}

#[test]
fn ac245_code_holds_a_level_three_run() {
    let f = Fixture::new("holds-exhausted");
    let at = ops::now();
    arm(&f, Rule::CostOutlier, at);
    f.store.with(|tx| {
        let settings = serde_json::from_value(json!({"level":"operator"})).unwrap();
        super::settings::write(tx, PROJECT, 0, settings, false).map(drop)
    }).unwrap();
    // the collector scanned these settings, as a hold requires
    f.write("UPDATE project_supervisor SET settings_revision = (SELECT revision FROM supervisor_settings WHERE project = ?1)", [PROJECT]);
    working_lead(&f, at);
    f.task("judged", Some("Feature"), "P2", "DONE", at - 120);
    f.run("judged", "round-run", "agent", at - 40);
    f.write("INSERT INTO supervisor_rounds (id, run, project, generation, fingerprint, signal_revision, case_file,
        deadline, ended_at) VALUES ('case', 'round-run', ?1, 1, 'spent', 1, '{}', ?2, ?2)", (PROJECT, at - 30));
    f.cost("round-run", at - 30, 100);
    signal(&f, Rule::CostOutlier, Some("lead"), 3, at);
    f.store.with(|tx| {
        let stopped = applied(holds::automatic(tx, PROJECT, "hold-signal", at)?);
        assert!(!stopped.shadow);
        assert_eq!(stopped.run.unwrap().state, runs::Phase::Left);
        Ok(())
    }).unwrap();
}

#[test]
fn ac245_grouped_run_retains_its_open_members_and_failed_release_stays_held() {
    let f = Fixture::new("holds-group");
    let at = ops::now();
    arm(&f, Rule::FailedRepeat, at);
    for (key, status) in [("lead", "IN PROGRESS"), ("peer", "IN PROGRESS"), ("done", "DONE")] {
        f.task(key, Some("Bug"), "P2", status, at - 120);
        f.write("UPDATE tasks SET slug = 'FIX-' || number WHERE id = ?1", [key]);
    }
    f.agent("agent");
    f.run("lead", "original", "agent", at - 50);
    f.write("INSERT INTO run_tasks (run, task) VALUES ('original','peer'), ('original','done')", []);
    f.write("INSERT INTO auto_starts (task, project, at) VALUES ('lead', ?1, ?2), ('peer', ?1, ?2)", (PROJECT, at - 50));
    f.write("UPDATE runs SET state = 'working', pane_key = 'fixture-pane' WHERE id = 'original'", []);
    signal(&f, Rule::FailedRepeat, Some("lead"), 2, at);
    f.store.with(|tx| {
        let lead: String = tx.query_row("SELECT slug FROM tasks WHERE id = 'lead'", [], |r| r.get(0)).map_err(sql)?;
        let stopped = applied(holds::apply(tx, PROJECT, Request { signal: "hold-signal".into(), kind: Kind::StopRun,
            task: Some(lead), reason: "Fixture measured risk.".into() }, "system", at)?);
        let (undo, pending) = holds::run_undo(tx, PROJECT, stopped.id)?;
        assert_eq!(undo.run, "original");
        assert_eq!(undo.tasks.len(), 2);
        assert!(pending.is_none());
        let tasks: Vec<_> = undo.tasks.iter().map(|id| ops::get(tx, id)).collect::<Result<_, _>>()?;
        assert!(tasks.iter().all(|t| t.status == "FAILED" && t.key != "done"));
        assert!(auto::tripped(tx, PROJECT, at - 100)?.is_none(), "a hold is a Give up, not an agent failure");
        assert!(holds::check_run_release(tx, PROJECT, stopped.id, "original", &tasks[..1], false).is_err());
        holds::check_run_release(tx, PROJECT, stopped.id, "original", &tasks, false)?;

        let run = stopped.run.unwrap();
        let keys = tasks.iter().map(|t| t.key.clone()).collect::<Vec<_>>();
        let new = runs::add(tx, &run, &keys, runs::Started::default(), at + 1)?;
        holds::reserve_run_release(tx, stopped.id, HUMAN, &new)?;
        assert!(holds::check_run_release(tx, PROJECT, stopped.id, &new, &tasks, false).is_err());
        assert_eq!(holds::list(tx, PROJECT)?.len(), 1, "reservation is not release");
        runs::change(tx, &new, |r| r.state = runs::Phase::Gone)?;
        holds::check_run_release(tx, PROJECT, stopped.id, &new, &tasks, false)?;
        assert_eq!(holds::list(tx, PROJECT)?.len(), 1, "failed launch preserves the hold and lets RUN try again");
        tx.execute("UPDATE runs SET command = 'different fixture command' WHERE id = ?1", [&new]).map_err(sql)?;
        assert!(holds::run_launched(tx, &new, at + 2)?);
        assert!(holds::list(tx, PROJECT)?.is_empty());
        let action = super::outcomes::find(tx, PROJECT, super::outcomes::Kind::Hold, &stopped.id.to_string())?.unwrap();
        assert_eq!(super::outcome_evidence::check(tx, PROJECT, &action, at + super::DAY)?.0, super::outcomes::Verdict::Right);
        assert_eq!(tx.query_row("SELECT count(*) FROM supervisor_outcomes WHERE action = ?1 AND days = 0",
            [action.id], |r| r.get::<_, i64>(0)).map_err(sql)?, 0);
        Ok(())
    }).unwrap();
}

#[test]
fn ac245_cleared_signal_leaves_the_project_incident_open_until_release() {
    let f = Fixture::new("holds-incident");
    let at = ops::now();
    arm(&f, Rule::FailedRepeat, at);
    signal(&f, Rule::FailedRepeat, None, 2, at);
    f.write("UPDATE projects SET auto_on = 1, auto_mode = 'order' WHERE id = ?1", [PROJECT]);
    let hold = f.store.with(|tx| {
        let hold = applied(holds::apply(tx, PROJECT, Request { signal: "hold-signal".into(),
            kind: Kind::PauseDispatch, task: None, reason: "Fixture measured risk.".into() }, "system", at)?);
        let incident = holds::get(tx, PROJECT, hold.id)?.incident.unwrap();
        tx.execute("UPDATE supervisor_signals SET state = 'resolved' WHERE fingerprint = 'hold-signal'", []).map_err(sql)?;
        incidents::clear_resolved(tx, PROJECT, Rule::FailedRepeat, at + 1)?;
        assert_eq!(incidents_api::pending(tx)?[0].closed_at, None);
        holds::board_release(tx, PROJECT, Kind::PauseDispatch, "", HUMAN, at + 2)?;
        assert_eq!(incidents_api::pending(tx)?[0].closed_at, Some(at + 2));
        Ok(incident)
    }).unwrap();
    f.store.snapshot(SCHEMA, |tx| {
        assert_eq!(incidents_api::events(tx, hold, None)?[0].kind, "all_clear");
        Ok(())
    }).unwrap();
}

#[test]
fn ac247_two_unchanged_owner_releases_divert_only_that_rules_hold() {
    let f = Fixture::new("breaker-holds");
    let at = ops::now();
    arm(&f, Rule::FailedRepeat, at);
    signal(&f, Rule::FailedRepeat, None, 2, at);
    f.write("UPDATE supervisor_signals SET fingerprint = 'other-hold' WHERE fingerprint = 'hold-signal'", []);
    f.write("UPDATE supervisor_signals SET detector = ?1 WHERE fingerprint = 'other-hold'", [Rule::RerunAfterDone.id()]);
    f.write("UPDATE project_supervisor SET attachment = json_set(attachment, '$.detectors.\"flow.rerun_after_done\"',
        json_extract(attachment, '$.detectors.\"flow.failed_repeat\"')) WHERE project = ?1", [PROJECT]);
    signal(&f, Rule::FailedRepeat, None, 2, at);
    f.write("UPDATE projects SET auto_on = 1, auto_mode = 'order' WHERE id = ?1", [PROJECT]);
    f.store.with(|tx| {
        let pause = |fingerprint: &str, now| holds::apply(tx, PROJECT, Request { signal: fingerprint.into(),
            kind: Kind::PauseDispatch, task: None, reason: "Measured risk.".into() }, "system", now);
        let restart = |now| -> Result<(), String> {
            tx.execute("UPDATE projects SET auto_on = 1 WHERE id = ?1", [PROJECT]).map_err(sql)?;
            holds::board_release(tx, PROJECT, Kind::PauseDispatch, "", HUMAN, now)
        };
        for step in 0..2 {
            let now = at + step * (super::DAY + 10);
            let hold = applied(pause("hold-signal", now)?);
            restart(now + 1)?;
            let action = super::outcomes::find(tx, PROJECT, super::outcomes::Kind::Hold, &hold.id.to_string())?.unwrap();
            assert_eq!(tx.query_row("SELECT verdict FROM supervisor_outcomes WHERE action = ?1 AND days = 0",
                [action.id], |r| r.get::<_, String>(0)).map_err(sql)?, "wrong");
            assert_eq!(super::breakers::open_id(tx, PROJECT, Rule::FailedRepeat.id(), "R4")?.is_some(), step == 1);
        }
        let now = at + 2 * (super::DAY + 10);
        // what does not go on anyway is refused, not listed as something that goes on
        tx.execute("UPDATE projects SET auto_on = 0 WHERE id = ?1", [PROJECT]).map_err(sql)?;
        assert_eq!(pause("hold-signal", now).err().as_deref(), Some("Auto-Dispatcher is already off."));
        let queue = |fingerprint: &str| holds::apply(tx, PROJECT, Request { signal: fingerprint.into(), kind: Kind::PauseIntegration, task: None, reason: "Measured risk.".into() }, "system", now);
        assert_eq!(queue("hold-signal").err().as_deref(), Some("Integration is off for this project."));
        assert_eq!(tx.query_row("SELECT count(*) FROM supervisor_taken", [], |r| r.get::<_, i64>(0)).map_err(sql)?, 0);
        tx.execute("UPDATE projects SET auto_on = 1 WHERE id = ?1", [PROJECT]).map_err(sql)?;
        assert!(pause("hold-signal", now)?.is_none());
        assert!(auto::setting(tx, PROJECT)?.on, "the breaker did not pause the queue");
        assert!(pause("hold-signal", now + 1)?.is_none());
        let listed = super::taken::page(tx, PROJECT, None, now)?.entries;
        assert_eq!(listed.iter().map(|e| e.card.title.as_str()).collect::<Vec<_>>(), ["Not paused: Auto-Dispatcher"], "listed once for the owner");
        assert!(listed[0].card.happened.contains("two of its earlier actions proved wrong"), "{:?}", listed[0].card);
        let independent = applied(pause("other-hold", now + 2)?);
        assert!(!auto::setting(tx, PROJECT)?.on, "the other rule still holds");
        tx.execute("UPDATE projects SET auto_default = 'changed' WHERE id = ?1", [PROJECT]).map_err(sql)?;
        restart(now + 3)?;
        let action = super::outcomes::find(tx, PROJECT, super::outcomes::Kind::Hold, &independent.id.to_string())?.unwrap();
        assert!(!tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_outcomes WHERE action = ?1 AND days = 0)",
            [action.id], |r| r.get::<_, bool>(0)).map_err(sql)?, "changed work is not an immediate wrong");
        assert_eq!(super::settings::level(tx, PROJECT)?, super::Level::Operator);
        Ok(())
    }).unwrap();
}

pub(super) const PANE: &str = "tmux:local:t:%41";

/// A level 2 failed-repeat signal on a working task, which no other nudge trigger covers, stopped by a hold.
fn stop_run(f: &Fixture, at: i64) -> (String, Result<Option<Applied>, String>) {
    arm(f, Rule::FailedRepeat, at);
    f.task("lead", Some("Bug"), "P2", "IN PROGRESS", at - 120);
    f.write("UPDATE tasks SET slug = 'FIX-' || number, session_key = ?1 WHERE id = 'lead'", [PANE]);
    f.agent("agent");
    f.run("lead", "original", "agent", at - 50);
    f.write("UPDATE runs SET state = 'working', pane_key = ?1 WHERE id = 'original'", [PANE]);
    signal(f, Rule::FailedRepeat, Some("lead"), 2, at);
    f.store.with(|tx| {
        let slug: String = tx.query_row("SELECT slug FROM tasks WHERE id = 'lead'", [], |r| r.get(0)).map_err(sql)?;
        let request = Request { signal: "hold-signal".into(), kind: Kind::StopRun, task: Some(slug.clone()),
            reason: "Fixture measured risk.".into() };
        Ok((slug, holds::apply(tx, PROJECT, request, "system", at)))
    }).unwrap()
}

pub(super) fn comments(f: &Fixture) -> Vec<String> {
    f.store.with(|tx| ops::rows(tx, "SELECT text FROM events WHERE task = 'lead' AND kind = 'comment'", [],
        |r| r.get::<_, String>(0))).unwrap()
}

#[test]
fn ac241_a_hold_comments_once_with_its_undo_and_a_retry_or_repeat_adds_none() {
    let f = Fixture::new("hold-nudge");
    let at = ops::now();
    let (slug, done) = stop_run(&f, at);
    let hold = applied(done.unwrap());
    assert_eq!(hold.nudges.len(), 1, "the hold alone triggers its task's comment");
    assert_eq!(hold.nudges[0].0, slug);
    let said = comments(&f);
    assert_eq!(said.len(), 1);
    assert!(said[0].starts_with("Supervisor held this work: Run stopped.\n\n"), "{}", said[0]);
    assert!(said[0].contains(&format!("Undo hold {}: RUN.", hold.id)) && said[0].contains("Signal `hold-signal`"), "{}", said[0]);
    f.store.with(|tx| {
        let retry = holds::apply(tx, PROJECT, Request { signal: "hold-signal".into(), kind: Kind::StopRun,
            task: Some(slug.clone()), reason: "Fixture measured risk.".into() }, "system", at + 1);
        assert!(retry.is_err(), "the retried hold is refused");
        assert!(super::nudges::collected(tx, PROJECT, at, at + 2)?.is_empty(), "the signal's repeat does not stack");
        Ok(())
    }).unwrap();
    assert_eq!(comments(&f), said);
}

/// The incident is about the project, the held task only its evidence: its comment claims no incident of its own.
#[test]
fn ac241_a_held_task_that_is_not_the_incident_s_subject_names_no_incident() {
    let f = Fixture::new("hold-nudge-evidence");
    let at = ops::now();
    arm(&f, Rule::FailedRepeat, at);
    working_lead(&f, at);
    f.write("UPDATE tasks SET session_key = ?1 WHERE id = 'lead'", [PANE]);
    signal(&f, Rule::FailedRepeat, None, 2, at);
    f.write("UPDATE supervisor_signals SET evidence = '[{\"table\":\"tasks\",\"id\":\"lead\"}]'", []);
    f.store.with(|tx| {
        incidents::escalate(tx, &super::signals::get(tx, PROJECT, "hold-signal")?, at)?;
        let slug: String = tx.query_row("SELECT slug FROM tasks WHERE id = 'lead'", [], |r| r.get(0)).map_err(sql)?;
        holds::apply(tx, PROJECT, Request { signal: "hold-signal".into(), kind: Kind::StopRun, task: Some(slug),
            reason: "Fixture measured risk.".into() }, "system", at)
    }).map(applied).unwrap();
    let said = comments(&f);
    assert!(said.len() == 1 && said[0].starts_with("Supervisor held this work: ") && !said[0].contains("incident"), "{said:?}");
}

#[test]
fn ac241_a_shadow_hold_comments_nothing() {
    let f = Fixture::new("hold-nudge-shadow");
    let at = ops::now();
    arm(&f, Rule::FailedRepeat, at);
    f.task("lead", Some("Bug"), "P2", "IN PROGRESS", at - 120);
    f.write("UPDATE tasks SET slug = 'FIX-' || number WHERE id = 'lead'", []);
    signal(&f, Rule::FailedRepeat, Some("lead"), 2, at);
    f.write("UPDATE supervisor_signals SET state = 'shadow'", []);
    let hold = f.store.with(|tx| {
        let slug: String = tx.query_row("SELECT slug FROM tasks WHERE id = 'lead'", [], |r| r.get(0)).map_err(sql)?;
        holds::apply(tx, PROJECT, Request { signal: "hold-signal".into(), kind: Kind::StopRun, task: Some(slug),
            reason: "Fixture measured risk.".into() }, "system", at)
    }).map(applied).unwrap();
    assert!(hold.shadow && hold.nudges.is_empty());
    assert!(comments(&f).is_empty());
}

/// A terminumd whose session list shows an agent with working hooks in `PANE`, and its store.
pub(super) fn with_agent(name: &str) -> (Shared, Fixture) {
    let (root, app) = crate::testutil::app_with_tasks(name);
    *app.layout.write() = json!([{"items": [{"id": PANE, "agent": "codex"}]}]);
    app.hooks.apply(PANE, &json!({"agent": "codex", "event": "SessionStart", "session": "s1"}), std::time::Instant::now());
    (app, Fixture::in_path(root.join("state").join("kanban.sqlite")))
}

/// The one comment of `nudges` waits for `PANE`'s agent, whose next hook gives its notice (terminum-dispatcher.md AC-209).
pub(super) async fn waits_for_its_agent(app: &Shared, nudges: &super::nudges::Nudges) {
    let [(slug, Some(event))] = nudges.as_slice() else { panic!("one comment with its notice: {nudges:?}") };
    super::holds_api::nudged(app, nudges);
    for _ in 0..200 {
        if !app.task_lines.waiting_comments(slug).is_empty() { break }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(app.task_lines.waiting_comments(slug), std::collections::HashSet::from([event.clone()]));
    let (_, said) = app.task_lines.offer(PANE, false).unwrap();
    assert!(said.iter().any(|l| l.starts_with(&format!("[terminum] {slug} has a new comment by"))), "{said:?}");
}

#[tokio::test]
async fn ac241_a_hold_s_comment_waits_for_its_linked_agent() {
    let (app, f) = with_agent("hold-nudge-agent");
    let (_, done) = stop_run(&f, ops::now());
    waits_for_its_agent(&app, &applied(done.unwrap()).nudges).await;
}
