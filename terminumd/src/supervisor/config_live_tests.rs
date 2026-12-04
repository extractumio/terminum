// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-253: the owner's key alone makes a shadow detector live.

use serde_json::json;

use super::{make_live, shadowed};
use crate::supervisor::{DAY, Mode, Rule, config_changes, config_lifecycle, engine_tests::{Fixture, NOW, PROJECT}, settings};
use crate::tasks::ops::sql;

const NAME: &str = "flow.failed_repeat";
const RULE: Rule = Rule::FailedRepeat;

/// An enabled Supervisor whose attach scan came before `flow.failed_repeat` (so it is in shadow) and found
/// `flow.stuck` unable to run, with one open shadow finding.
fn attached(name: &str) -> Fixture {
    let f = Fixture::new(name);
    f.write("INSERT INTO project_supervisor (project,enabled,generation,enabled_at) VALUES (?1,1,1,?2)", (PROJECT, NOW - DAY));
    let scan = |can_run: bool| json!({"mode":"shadow","can_run":can_run,"unavailable":[],"threshold":null,
        "observed_thresholds":{},"replay_firings":0,"holds":{"live_at_attach":false,"replay_judged":0,"replay_right":0}});
    let report = json!({"attached_at":NOW - DAY,"scanned_at":NOW - DAY,"first_observation":null,"limited_history":true,
        "code_only":false,"sources":{"integration":false,"code_host":false,"pool_agents":0,"routines":0},
        "detectors":{NAME: scan(true), "flow.stuck": scan(false)}});
    f.write("UPDATE project_supervisor SET attachment = ?2 WHERE project = ?1", (PROJECT, report.to_string()));
    f.write("INSERT INTO supervisor_signals
        (fingerprint,project,detector,subject_kind,subject_id,metric,evidence,measure,scores,first_seen,last_seen,count,state)
        VALUES ('found',?1,?2,'task','t','failed_runs','[]','{}','{}',?3,?3,1,'shadow')", (PROJECT, NAME, NOW - 60));
    f
}

fn effective(f: &Fixture, at: i64) -> Mode {
    f.store.with(|tx| {
        let saved = settings::read(tx, PROJECT)?.settings;
        let report = crate::supervisor::attach::read(tx, PROJECT)?;
        let weekly = config_lifecycle::on_weekly(tx, PROJECT)?;
        Ok(config_lifecycle::mode(&saved, report.as_ref(), &saved.detector(RULE), &weekly, at))
    }).unwrap()
}

#[test]
fn ac253_the_owners_key_makes_a_rule_added_after_attach_live_without_ratings() {
    let f = attached("live-key");
    assert_eq!(effective(&f, NOW), Mode::Shadow, "a rule the attach scan did not make live stays in shadow");
    let listed = f.store.with(|tx| shadowed(tx, PROJECT, NOW)).unwrap();
    assert_eq!(listed.iter().map(|s| (s.detector.as_str(), s.open)).find(|(d, _)| *d == NAME), Some((NAME, 1)));
    assert!(listed.iter().all(|s| s.detector != "flow.stuck"), "a rule that cannot run is not offered");
    let change = f.store.with(|tx| make_live(tx, PROJECT, NAME, NOW)).unwrap();
    assert_eq!(effective(&f, NOW), Mode::Live);
    let (class, author, since): (String, String, i64) = f.store.with(|tx| tx.query_row(
        "SELECT c.class, c.author, l.live_since FROM supervisor_config_changes c
         JOIN supervisor_detector_lifecycle l ON l.project = c.project AND l.detector = c.detector WHERE c.id = ?1",
        [change], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(sql)).unwrap();
    assert_eq!((class.as_str(), author.as_str(), since), ("owner", "human", NOW), "the inactivity clock starts at the press");
    assert!(f.store.with(|tx| shadowed(tx, PROJECT, NOW)).unwrap().iter().all(|s| s.detector != NAME));
    let again = f.store.with(|tx| make_live(tx, PROJECT, NAME, NOW + 1)).unwrap_err();
    assert!(again.contains("in shadow"), "{again}");
    f.store.with(|tx| config_changes::revert(tx, PROJECT, change, NOW + 2)).unwrap();
    assert_eq!(effective(&f, NOW + 2), Mode::Shadow, "one key reverts it");
}

#[test]
fn ac253_the_key_refuses_a_muted_off_or_disabled_detector() {
    let f = attached("live-key-refused");
    let refused = |at| f.store.with(|tx| make_live(tx, PROJECT, NAME, at)).unwrap_err();
    f.store.with(|tx| {
        let mut saved = settings::read(tx, PROJECT)?;
        saved.settings.detectors.entry(NAME.into()).or_default().mute = Some(settings::Mute {
            reason: "Noisy.".into(), until: NOW + DAY, owner: Some("human".into()), mode: Some(Mode::Shadow) });
        settings::write_at(tx, PROJECT, saved.revision, saved.settings, NOW).map(drop)
    }).unwrap();
    assert!(refused(NOW).contains("not muted"));
    f.store.with(|tx| {
        let mut saved = settings::read(tx, PROJECT)?;
        let config = saved.settings.detectors.entry(NAME.into()).or_default();
        config.mute = None;
        config.mode = Some(Mode::Off);
        settings::write_at(tx, PROJECT, saved.revision, saved.settings, NOW).map(drop)
    }).unwrap();
    assert!(refused(NOW).contains("on"));
    f.store.with(|tx| {
        let mut saved = settings::read(tx, PROJECT)?;
        saved.settings.detectors.remove(NAME);
        settings::write_at(tx, PROJECT, saved.revision, saved.settings, NOW).map(drop)
    }).unwrap();
    f.write("UPDATE project_supervisor SET enabled = 0 WHERE project = ?1", [PROJECT]);
    assert!(refused(NOW).contains("disabled"));
    assert!(f.store.with(|tx| make_live(tx, PROJECT, "flow.unknown", NOW)).is_err());
}
