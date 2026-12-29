// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-253, AC-254, AC-257 and AC-263: proposals, mutes and detector retirement.

use rusqlite::Transaction;
use serde_json::{Value, json};

use super::{DAY, Mode, Rule, Threshold, WEEK, config_changes as config, config_lifecycle as lifecycle,
    engine_tests::{Fixture, NOW, OTHER, PROJECT}, settings};
use crate::tasks::ops::{self, sql};

const NAME: &str = "flow.failed_repeat";
const RULE: Rule = Rule::FailedRepeat;
const ROUND: &str = "reflection-run";

pub(super) fn fixture(name: &str) -> Fixture {
    with_failures(name, 3)
}

pub(super) fn with_failures(name: &str, failures: usize) -> Fixture {
    let f = Fixture::new(name);
    f.write("INSERT INTO project_supervisor (project,enabled,generation,enabled_at) VALUES (?1,1,1,?2)",
        (PROJECT, NOW - 20 * WEEK));
    f.task("repeat", Some("Bug"), "P2", "IN PROGRESS", NOW - 20 * WEEK);
    for i in 0..failures {
        f.failed_run("repeat", &format!("failed-{i}"), NOW - 50 + 5 * i as i64);
    }
    f
}

fn preview(tx: &Transaction, change: &Value, at: i64) -> Result<Value, String> {
    preview_in(tx, ROUND, change, at)
}

fn preview_in(tx: &Transaction, round: &str, change: &Value, at: i64) -> Result<Value, String> {
    config::preview(tx, PROJECT, round, serde_json::from_value(change.clone()).unwrap(), at)
}

fn submission(tx: &Transaction, change: &Value, replay: &Value, at: i64) -> Result<config::Submitted, String> {
    submission_in(tx, ROUND, change, replay, at)
}

fn submission_in(tx: &Transaction, round: &str, change: &Value, replay: &Value, at: i64) -> Result<config::Submitted, String> {
    let input = serde_json::from_value(json!({"change": change, "replay": replay})).unwrap();
    let verified = config::verify(tx, PROJECT, round, input, at)?;
    config::submit(tx, PROJECT, round, verified, at)
}

/// Previews `change` in `round`'s name and files it with that replay.
pub(super) fn filed(tx: &Transaction, round: &str, change: &Value, at: i64) -> Result<config::Submitted, String> {
    let replay = &preview_in(tx, round, change, at)?["replay"];
    submission_in(tx, round, change, replay, at)
}

/// Configuration changes as the Supervisor screen lists them.
fn listed(tx: &Transaction) -> Result<Vec<Value>, String> {
    Ok(config::list(tx, PROJECT, 0)?.iter().map(|e| serde_json::to_value(e).unwrap()).collect())
}

pub(super) fn tune(threshold: f64) -> Value {
    json!({"detector": NAME, "action":{"operation":"tune","threshold":{"absolute":threshold}}})
}

pub(super) fn engine(requirement: &str) -> Value {
    json!({"detector": NAME, "action":{"operation":"engine","requirement":requirement,"what":"How long each review took"}})
}

/// The owner's key on change `id`, listed among the decisions taken.
fn choose(tx: &Transaction, id: i64, at: i64) -> Result<(), String> {
    let entry: i64 = tx.query_row("SELECT id FROM supervisor_taken WHERE kind = 'change' AND source = ?1", [id.to_string()], |r| r.get(0)).map_err(sql)?;
    super::taken::tests::press(tx, PROJECT, entry, "do", at).map(drop)
}

#[test]
fn ac253_config_classes_replay_and_revert() {
    let f = fixture("config-revert");
    f.store.with(|tx| {
        let change = tune(2.5);
        let evidence = preview(tx, &change, NOW)?;
        assert_eq!(evidence["class"], "tune");
        assert_eq!(evidence["replay"]["before"]["firings"], 1);
        assert_eq!(evidence["replay"]["after"]["firings"], 1);
        assert_eq!(evidence["replay"]["labeled_weeks"], json!([]));
        assert!(serde_json::from_value::<config::Submission>(json!({"change": change})).is_err());
        let mut forged = evidence["replay"].clone();
        forged["after"]["firings"] = json!(900);
        assert!(submission(tx, &change, &forged, NOW).unwrap_err().contains("does not reproduce"));

        let applied = submission(tx, &change, &evidence["replay"], NOW)?;
        assert_eq!(settings::read(tx, PROJECT)?.settings.detector(RULE).threshold, Threshold::Absolute(2.5));

        let mut owner = settings::read(tx, PROJECT)?;
        owner.settings.round_minutes = settings::RoundMinutes(45);
        settings::write_at(tx, PROJECT, owner.revision, owner.settings, NOW + 1)?;
        assert!(config::revert(tx, OTHER, applied.change, NOW + 1).is_err());
        let entry = &listed(tx)?[0];
        assert_eq!(entry["check"], "the check for “a task that fails again and again”");
        assert_eq!(entry["changed"], json!(["Its limit: 2 failed runs of one task → 2.5 failed runs of one task"]));
        assert!(entry["tried"].as_str().unwrap().contains("the check would have reported once, as often as now"), "{entry}");
        config::revert(tx, PROJECT, applied.change, NOW + 2)?;
        config::revert(tx, PROJECT, applied.change, NOW + 3)?;
        let after = settings::read(tx, PROJECT)?;
        assert_eq!(after.settings.detector(RULE).threshold, Threshold::Absolute(2.0));
        assert_eq!(after.settings.round_minutes.0, 45, "a revert keeps the owner's later settings");
        Ok(())
    }).unwrap();
}

#[test]
fn ac253_coverage_reduction_and_open_breaker_require_owner() {
    let f = with_failures("config-owner", 2);
    f.store.with(|tx| {
        let change = tune(2.5);
        let evidence = preview(tx, &change, NOW)?;
        assert_eq!(evidence["class"], "owner");
        assert_eq!(evidence["replay"]["after"]["firings"], 0);
        let pending = submission(tx, &change, &evidence["replay"], NOW)?;
        assert!(pending.task.is_none() && listed(tx)?.is_empty(), "it is a decision taken, not a card or a change");
        assert_eq!(settings::read(tx, PROJECT)?.settings.detector(RULE).threshold, Threshold::Absolute(2.0));
        choose(tx, pending.change, NOW + 1)?;
        assert_eq!(settings::read(tx, PROJECT)?.settings.detector(RULE).threshold, Threshold::Absolute(2.5));
        config::revert(tx, PROJECT, pending.change, NOW + 2)?;
        let action: i64 = tx.query_row("INSERT INTO supervisor_actions
            (project,detector,response,kind,source,fingerprint,target,at) VALUES (?1,?2,'R5','alert','fixture','','',?3)
            RETURNING id", (PROJECT, NAME, NOW), |r| r.get(0)).map_err(sql)?;
        tx.execute("INSERT INTO supervisor_breakers (project,detector,response,opened_at,opened_by,config)
            VALUES (?1,?2,'R5',?3,?4,'null')", (PROJECT, NAME, NOW, action)).map_err(sql)?;
        let change = tune(1.8);
        let evidence = preview(tx, &change, NOW + 3)?;
        assert_eq!(evidence["class"], "owner");
        Ok(())
    }).unwrap();
}

#[test]
fn ac253_ac263_enable_runs_in_shadow_and_engine_requests_keep_their_class() {
    let f = fixture("config-shadow");
    f.store.with(|tx| {
        let mut saved = settings::read(tx, PROJECT)?;
        saved.settings.detectors.entry(NAME.into()).or_default().mode = Some(Mode::Off);
        settings::write_at(tx, PROJECT, saved.revision, saved.settings, NOW - 1)?;
        let change = json!({"detector":NAME,"action":{"operation":"enable"}});
        let result = preview(tx, &change, NOW)?;
        assert_eq!(result["class"], "extend");
        let applied = submission(tx, &change, &result["replay"], NOW)?;
        assert_eq!(settings::read(tx, PROJECT)?.settings.mode(RULE), Mode::Shadow);
        assert!(super::config_live::shadowed(tx, PROJECT, &settings::read(tx, PROJECT)?.settings, NOW)?.iter().any(|s| s.detector == NAME), "the owner's key applies to the trial");
        super::config_live::make_live(tx, PROJECT, NAME, NOW + 2)?;
        let live = settings::read(tx, PROJECT)?.settings;
        assert_eq!(live.mode(RULE), Mode::Live);
        assert!(live.owner_live(RULE));
        let promotion = tx.query_row("SELECT max(id) FROM supervisor_config_changes", [], |r| r.get(0)).map_err(sql)?;
        config::revert(tx, PROJECT, promotion, NOW + 3)?;
        config::revert(tx, PROJECT, applied.change, NOW + 4)?;
        assert_eq!(settings::read(tx, PROJECT)?.settings.mode(RULE), Mode::Off);
        let engine = engine("query");
        let evidence = preview(tx, &engine, NOW + 5)?;
        assert_eq!(evidence["class"], "engine");
        let pending = submission(tx, &engine, &evidence["replay"], NOW + 5)?;
        assert!(pending.task.is_none(), "with no project chosen for it, no task is made");
        let mut saved = settings::read(tx, PROJECT)?;
        saved.settings.engine_board = Some(OTHER.into());
        settings::write_at(tx, PROJECT, saved.revision, saved.settings, NOW + 6)?;
        let evidence = preview(tx, &engine, NOW + 6)?;
        let queued = submission(tx, &engine, &evidence["replay"], NOW + 6)?;
        let task = ops::get(tx, &queued.task.unwrap())?;
        assert_eq!(task.project, OTHER);
        let body: String = tx.query_row("SELECT body FROM tasks WHERE id = ?1", [&task.key], |r| r.get(0)).map_err(sql)?;
        assert_eq!(body, format!("The Supervisor's {} (detector `{NAME}`) would need a new way to count what terminum keeps (a new named query). \
            Review whether it does. Specify its contract and add tests before enabling it.", RULE.check()));
        let mut unsaid = engine.clone();
        unsaid["action"].as_object_mut().unwrap().remove("what");
        for (what, why) in [(None, "Say in what"), (Some("The detector flow.stuck"), "A newcomer reads this once")] {
            if let Some(what) = what { unsaid["action"]["what"] = json!(what); }
            let evidence = preview(tx, &unsaid, NOW + 6)?;
            assert!(submission(tx, &unsaid, &evidence["replay"], NOW + 6).err().is_some_and(|said| said.contains(why)), "{what:?}");
        }
        assert!(serde_json::from_value::<config::Proposal>(json!({
            "detector": NAME, "action": {"operation": "engine", "requirement": "query", "samples": [ROUND]},
        })).is_err());
        assert!(!super::task_policy::check_marked(tx, &task, true)?);
        Ok(())
    }).unwrap();
}

#[test]
fn ac254_mute_authority_and_expiry() {
    let f = fixture("config-mute");
    f.store.with(|tx| {
        let until = NOW + 2 * DAY;
        let change = json!({"detector":NAME,"action":{"operation":"mute","mode":"digest","reason":"Repeated alerts","until":until}});
        let evidence = preview(tx, &change, NOW)?;
        assert_eq!(evidence["class"], "tune");
        submission(tx, &change, &evidence["replay"], NOW)?;
        let old = settings::read(tx, PROJECT)?.settings;
        assert_eq!(old.mode(RULE), Mode::Live);
        assert_eq!(old.delivery(RULE, until - 1), Some(Mode::Digest));
        assert!(settings::recall_due(tx, PROJECT, until - 1, until)?.1, "the mute expired in that beat");
        assert_eq!(old.delivery(RULE, until), None);
        let mute = old.detectors[NAME].mute.as_ref().unwrap();
        assert_eq!(mute.owner.as_deref(), Some(ROUND));
        assert_eq!(mute.reason, "Repeated alerts");
        assert_eq!(preview(tx, &change, NOW + 1)?["class"], "owner");
        let malformed = json!({"detector":NAME,"action":{"operation":"mute","mode":"shadow","reason":"","until":until}});
        assert!(preview(tx, &malformed, NOW).unwrap_err().contains("reason and an end"));
        let length = json!({"detector":NAME,"action":{"operation":"mute","mode":"off","reason":"Review","until":NOW+15*DAY}});
        assert_eq!(preview(tx, &length, NOW)?["class"], "owner");
        Ok(())
    }).unwrap();
}

#[test]
fn ac257_sunset_age_and_exemptions() {
    let f = fixture("config-sunset");
    f.write("INSERT INTO supervisor_signals
        (fingerprint,project,detector,subject_kind,subject_id,metric,evidence,measure,scores,first_seen,last_seen,count,state)
        VALUES ('protected',?1,'flow.failed_repeat','task','repeat','failed_runs','[]','{}',
            '{\"impact\":3,\"blast\":0,\"reversibility\":0,\"confidence\":1}',?2,?2,1,'new')",
        (PROJECT, NOW - 15 * WEEK));
    f.write("INSERT INTO supervisor_actions (project,detector,response,kind,source,fingerprint,target,at)
        VALUES (?1,'flow.backlog_growth','R4','run','fixture','','',?2)", (PROJECT, NOW - WEEK));
    f.store.with(|tx| {
        let enabled = NOW - 8 * WEEK;
        lifecycle::advance(tx, PROJECT, enabled, NOW - 1)?;
        assert!(lifecycle::status(tx, PROJECT)?.is_empty());
        lifecycle::advance(tx, PROJECT, enabled, NOW)?;
        let weekly = lifecycle::on_weekly(tx, PROJECT)?;
        assert!(weekly.contains("flow.wait_human_age"));
        assert!(!weekly.contains(NAME));
        assert!(!weekly.contains("flow.backlog_growth"));
        assert!(!weekly.contains("self.collector_dead"));
        lifecycle::advance(tx, PROJECT, enabled, NOW + 8 * WEEK)?;
        assert!(lifecycle::status(tx, PROJECT)?.iter().any(|r| r.detector == "flow.wait_human_age" && r.removal));
        assert_eq!(settings::read(tx, PROJECT)?.settings.mode(Rule::WaitHuman), Mode::Live);
        Ok(())
    }).unwrap();
}

#[test]
fn ac253_an_open_engine_request_is_reused_across_rounds_and_revisions() {
    let f = fixture("config-engine-reuse");
    f.store.with(|tx| {
        let mut saved = settings::read(tx, PROJECT)?;
        saved.settings.engine_board = Some(OTHER.into());
        settings::write_at(tx, PROJECT, saved.revision, saved.settings, NOW - 1)?;
        let file = |tx: &Transaction, round: &str, change: &Value, at: i64| Ok::<_, String>(filed(tx, round, change, at)?.task.unwrap());
        let query = engine("query");
        let first = file(tx, "round-1", &query, NOW)?;
        assert_eq!(file(tx, "round-2", &query, NOW + 1)?, first, "a later round reuses the open task");
        let mut owner = settings::read(tx, PROJECT)?;
        owner.settings.round_minutes = settings::RoundMinutes(45);
        settings::write_at(tx, PROJECT, owner.revision, owner.settings, NOW + 2)?;
        assert_eq!(file(tx, "round-3", &query, NOW + 3)?, first, "a new settings revision reuses it too");
        let field = file(tx, "round-3", &engine("recorded_field"), NOW + 3)?;
        assert_ne!(field, first, "another kind is another request");
        let tasks: i64 = tx.query_row("SELECT count(DISTINCT task) FROM supervisor_config_changes WHERE project = ?1",
            [PROJECT], |r| r.get(0)).map_err(sql)?;
        assert_eq!(tasks, 2);

        tx.execute("UPDATE tasks SET status = 'DONE' WHERE id = ?1", [&ops::get(tx, &first)?.key]).map_err(sql)?;
        let second = file(tx, "round-4", &query, NOW + 4)?;
        assert_ne!(second, first, "a DONE task lets a new request through");
        tx.execute("UPDATE tasks SET archived_at = ?2 WHERE id = ?1", (&ops::get(tx, &second)?.key, NOW + 5)).map_err(sql)?;
        let third = file(tx, "round-5", &query, NOW + 6)?;
        assert!(third != first && third != second, "an archived task lets a new request through");
        assert_eq!(file(tx, "round-6", &query, NOW + 7)?, third);

        filed(tx, "round-7", &tune(2.5), NOW + 8)?;
        let shown: Vec<_> = listed(tx)?.iter().map(|e| (e["task"].clone(), e["decision"].clone())).collect();
        let engine = |task: &str, decision: &str| (json!(task), json!(decision));
        assert_eq!(shown, [(Value::Null, json!("applied")), engine(&third, "queued"), engine(&field, "queued"),
            engine(&second, "closed"), engine(&first, "closed")],
            "open requests and the applied tune come before requests whose task is DONE or archived, which read as closed");
        Ok(())
    }).unwrap();
}

// AC-240, AC-253: a change kept for a detector that left the catalog hides itself, never the screen it is listed on.
#[test]
fn ac253_a_change_of_a_retired_detector_hides_itself_alone() {
    let f = fixture("config-retired");
    f.store.with(|tx| {
        let mut saved = settings::read(tx, PROJECT)?;
        saved.settings.engine_board = Some(OTHER.into());
        settings::write_at(tx, PROJECT, saved.revision, saved.settings, NOW - 1)?;
        filed(tx, "round-1", &engine("query"), NOW)?;
        filed(tx, "round-2", &tune(2.5), NOW + 1)?;
        let all = listed(tx)?.len();
        let retired: i64 = tx.query_row("SELECT id FROM supervisor_config_changes WHERE class = 'engine'", [], |r| r.get(0)).map_err(sql)?;
        tx.execute("UPDATE supervisor_config_changes SET detector = 'drift.misrouted' WHERE id = ?1", [retired]).map_err(sql)?;
        assert_eq!((all, listed(tx)?.len()), (2, 1));
        assert!(config::card(tx, PROJECT, retired)?.is_none());
        assert_eq!(config::choose(tx, PROJECT, retired, NOW + 2).unwrap_err(), "That configuration change is gone.");
        Ok(())
    }).unwrap();
}

#[test]
fn ac253_a_window_that_changes_nothing_is_no_tuning() {
    let f = fixture("config-no-window");
    f.store.with(|tx| {
        let change = json!({"detector": "flow.stuck", "action": {"operation": "tune", "window_days": 14}});
        assert!(preview(tx, &change, NOW).unwrap_err().contains("its window changes nothing"));
        Ok(())
    }).unwrap();
}
