// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-233, AC-237: only the owner's press starts a round, which ends at the project's round time limit.

use serde_json::json;

use super::{candidate, save, status, waiting, waiting_reason};
use crate::supervisor::{engine_tests::{Fixture, NOW, PROJECT}, register_tests, settings};

fn request(f: &Fixture, key: &str) {
    f.write("INSERT INTO supervisor_round_requests (fingerprint) VALUES (?1)", [key]);
}

#[test]
fn ac233_no_signal_starts_a_round_without_the_owners_press() {
    let f = Fixture::new("owner-only");
    register_tests::enabled(&f, json!({}));
    for (key, impact) in [("critical", 3), ("card", 2), ("low", 1)] {
        register_tests::signal(&f, key, key, impact, 0.5, false);
    }
    f.write("UPDATE supervisor_signals SET detector = 'flow.stuck' WHERE fingerprint = 'low'", []);
    let waits = || f.store.with(|tx| waiting(tx, None)).unwrap();
    assert!(waits().is_empty(), "no level, detector or recurrence starts a round by itself");
    request(&f, "low");
    assert_eq!(waits(), [(PROJECT.to_string(), "low".to_string())]);
    f.agent("agent");
    f.task("work", None, "P2", "TODO", NOW);
    f.run("work", "run", "agent", NOW);
    f.write("INSERT INTO supervisor_rounds (id, run, project, generation, fingerprint, signal_revision, case_file, deadline)
        VALUES ('case', 'run', ?1, 1, 'low', 1, '{}', ?2)", (PROJECT, NOW + 60));
    assert!(waits().is_empty(), "one round at a time on a signal");
    f.write("UPDATE supervisor_rounds SET ended_at = ?1", [NOW + 1]);
    assert_eq!(waits().len(), 1);
    f.write("UPDATE project_supervisor SET enabled = 0", []);
    assert!(waits().is_empty(), "an off Supervisor admits nothing");
}

#[test]
fn ac233_the_waiting_reason_is_written_for_the_owners_request_only() {
    let f = Fixture::new("waiting-reason");
    register_tests::enabled(&f, json!({}));
    register_tests::signal(&f, "signal", "subject", 2, 0.5, false);
    f.store.with(|tx| {
        waiting_reason(tx, "signal", "No free slot.")?;
        let rows: i64 = tx.query_row("SELECT count(*) FROM supervisor_round_requests", [], |r| r.get(0))
            .map_err(crate::tasks::ops::sql)?;
        assert_eq!(rows, 0, "no request, nothing written");
        Ok(())
    }).unwrap();
    request(&f, "signal");
    f.store.with(|tx| {
        assert_eq!(status(tx, "signal")?.as_deref(), Some("Investigation requested."));
        waiting_reason(tx, "signal", "No free slot.")?;
        assert_eq!(status(tx, "signal")?.as_deref(), Some("No free slot."), "the page says why the press waits");
        Ok(())
    }).unwrap();
}

#[test]
fn ac237_a_round_ends_at_the_projects_time_limit_and_carries_no_token_cap() {
    let f = Fixture::new("round-minutes");
    f.agent("medium");
    register_tests::enabled(&f, json!({"tiers":{"medium":"medium"}}));
    register_tests::signal(&f, "signal", "subject", 2, 0.5, false);
    request(&f, "signal");
    f.task("work", None, "P2", "TODO", NOW);
    let deadline = |run: &str| f.store.with(|tx| {
        tx.execute("INSERT INTO supervisor_round_requests (fingerprint) VALUES ('signal')
            ON CONFLICT DO NOTHING", []).map_err(crate::tasks::ops::sql)?;
        tx.execute("INSERT INTO runs (id, task, project, agent_id, kind, command, folder, state, started_by, started_how)
            VALUES (?1, 'work', ?2, 'medium', 'codex', '', '', 'closed', 'human', 'supervisor')", (run, PROJECT)).map_err(crate::tasks::ops::sql)?;
        let prompt = save(tx, run, candidate(tx, PROJECT, "signal")?, NOW, 1)?;
        assert!(prompt.contains(&format!("case_{run}")), "{prompt}");
        let (deadline, case): (i64, String) = tx.query_row("SELECT deadline, case_file FROM supervisor_rounds WHERE run = ?1",
            [run], |r| Ok((r.get(0)?, r.get(1)?))).map_err(crate::tasks::ops::sql)?;
        let case: serde_json::Value = serde_json::from_str(&case).unwrap();
        assert!(case.get("budget_tokens").is_none() && case["kind"] == "investigation", "{case}");
        tx.execute("UPDATE supervisor_rounds SET ended_at = ?1 WHERE run = ?2", (NOW, run)).map_err(crate::tasks::ops::sql)?;
        Ok(deadline)
    }).unwrap();
    assert_eq!(deadline("first"), NOW + 30 * 60, "30 minutes by default");
    f.store.with(|tx| {
        let mut saved = settings::read(tx, PROJECT)?;
        saved.settings.round_minutes = settings::RoundMinutes(45);
        settings::write(tx, PROJECT, saved.revision, saved.settings, false).map(drop)
    }).unwrap();
    assert_eq!(deadline("second"), NOW + 45 * 60, "the owner's setting");
    f.store.with(|tx| {
        let mut saved = settings::read(tx, PROJECT)?;
        for wrong in [0, 4, 241] {
            saved.settings.round_minutes = settings::RoundMinutes(wrong);
            let refused = settings::write(tx, PROJECT, saved.revision, std::mem::take(&mut saved.settings), false);
            assert!(refused.is_err(), "{wrong} minutes");
            saved = settings::read(tx, PROJECT)?;
        }
        Ok(())
    }).unwrap();
}

/// F6: a pack saved or exported with removed settings still reads, and the next save leaves them out.
#[test]
fn ac220_a_pack_with_removed_settings_still_reads() {
    let f = Fixture::new("removed-settings");
    f.write("INSERT INTO supervisor_settings (project, revision, pack) VALUES (?1, 3, ?2)", (PROJECT,
        json!({"level":"advisor","budgets":{"judgment_percent":3.0,"round_token_ceiling":100},
            "tiers":{"independent":"gone"},"language":"English","probes":{"code_host":true,"git":false},
            "charter":{"mission":"Kept.","users":["Accountants"],"risk_appetite":"Low","surfaces":{"t1":["src/**"],"t2":["api/**"]}},
            "detectors":{"drift.misrouted":{"mode":"shadow"},"flow.stuck":{"mode":"shadow","window_days":14},"flow.rerun":{"window_days":14}}}).to_string()));
    let saved = f.store.with(|tx| settings::read(tx, PROJECT)).unwrap();
    assert_eq!((saved.revision, saved.settings.round_minutes.0), (3, 30));
    f.store.with(|tx| settings::write(tx, PROJECT, 3, saved.settings, false).map(drop)).unwrap();
    let stored = f.store.with(|tx| tx.query_row("SELECT pack FROM supervisor_settings", [], |r| r.get::<_, String>(0)).map_err(crate::tasks::ops::sql)).unwrap();
    let pack: serde_json::Value = serde_json::from_str(&stored).unwrap();
    let kept = json!({"mission": pack["charter"]["mission"], "t2": pack["charter"]["surfaces"]["t2"], "git": pack["probes"]["git"], "stuck": pack["detectors"]["flow.stuck"]["mode"],
        "window": pack["detectors"]["flow.rerun"]["window_days"], "users": pack["charter"]["users"], "risk": pack["charter"]["risk_appetite"]});
    assert_eq!(kept, json!({"mission": "Kept.", "t2": ["api/**"], "git": false, "stuck": "shadow", "window": 14, "users": ["Accountants"], "risk": "Low"}), "the settings beside them stay");
    for gone in ["/budgets", "/language", "/tiers/independent", "/probes/code_host", "/charter/surfaces/t1", "/detectors/drift.misrouted", "/detectors/flow.stuck/window_days"] {
        assert!(pack.pointer(gone).is_none(), "{gone}: {pack}");
    }
    f.write("UPDATE supervisor_settings SET pack = json_set(pack, '$.unknown', 1)", []);
    assert!(f.store.with(|tx| settings::read(tx, PROJECT)).is_err(), "other unknown fields are still refused");
}

// AC-235: a round's failure signals end with their round; another round's stay raised while it runs.
#[test]
fn ac235_an_ended_rounds_failure_signals_are_resolved() {
    let f = Fixture::new("round-ended");
    f.agent("agent");
    f.task("work", None, "P2", "TODO", NOW);
    for (round, run) in [("ending", "run-a"), ("running", "run-b")] {
        f.run("work", run, "agent", NOW);
        f.write("INSERT INTO supervisor_rounds (id, run, project, generation, fingerprint, signal_revision, case_file, deadline)
            VALUES (?1, ?2, ?3, 1, ?1, 1, '{}', ?4)", (round, run, PROJECT, NOW + 60));
        f.store.with(|tx| crate::supervisor::signals::round_failed(tx, PROJECT, round, "refused_findings", 1., NOW)).unwrap();
    }
    f.store.with(|tx| super::ended(tx, "run-a", NOW + 5)).unwrap();
    let states = f.store.with(|tx| crate::tasks::ops::rows(tx, "SELECT subject_id || '=' || state FROM supervisor_signals
        WHERE detector = 'self.round_failed' ORDER BY subject_id", [], |r| r.get::<_, String>(0))).unwrap();
    assert_eq!(states, ["ending=resolved", "running=raised"]);
}
