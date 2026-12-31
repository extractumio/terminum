// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-249: pool agents' measured rates by task type, their samples and the floor below which they cannot gate.

use serde_json::{Value, json};

use crate::tasks::store::DISPATCHER;
use super::{Window, engine_tests::{Fixture, NOW, PROJECT}};

#[test]
fn ac249_agent_rates_and_sample_floor() {
    let f = Fixture::new("agent-scorecard");
    f.agent("reviewed");
    f.agent("other");
    for i in 0..30 {
        let (task, run) = (format!("debt-{i}"), format!("run-{i}"));
        f.task(&task, Some("Debt"), "P2", "IN PROGRESS", NOW - 100);
        f.run(&task, &run, "reviewed", NOW - 90);
        f.cost(&run, NOW - 20, i + 1);
        if i == 0 {
            f.transition(&task, NOW - 40, "IN PROGRESS", "FAILED");
            for how in ["red", "conflict"] {
                f.event(&task, NOW - 45, DISPATCHER, "comment", "Fixture exit.", Some(json!({"left":how})));
            }
            for at in [NOW - 85, NOW - 80] {
                f.event(&task, at, "agent:pool:reviewed", "comment", "Fixture question.", Some(json!({"questions":true})));
            }
        }
    }
    f.task("other-bug", Some("Bug"), "P2", "IN PROGRESS", NOW - 100);
    f.run("other-bug", "other-run", "other", NOW - 90);
    f.cost("other-run", NOW - 20, 17);
    let read = || f.store.with(|tx| super::spend::agent_rates(tx, PROJECT, Window::week(NOW))).unwrap();
    fn row(rates: &[Value], agent: &str, kind: &str) -> Value {
        rates.iter().find(|row| row["agent"] == agent && row["task_type"] == kind).unwrap().clone()
    }
    let rates = read();
    assert_eq!(rates.len(), 8);
    assert!(row(&rates, "reviewed", "Debt")["return"]["value"].is_null());
    f.integration(true);
    let rates = read();
    let r = row(&rates, "reviewed", "Debt");
    assert_eq!(r["return"]["value"], json!(1. / 30.));
    assert_eq!(r["failure"]["value"], json!(1. / 30.));
    assert_eq!(r["questions"]["value"], json!(2. / 30.));
    for metric in ["failure", "return", "questions", "cost"] {
        assert_eq!(r[metric]["sample"], 30, "{r}");
        assert_eq!(r[metric]["can_gate"], true, "{r}");
        assert!(r[metric]["interval_95"].is_array(), "{r}");
    }
    // Runs on a subscription show their list price, and no signal comes of it (AC-213).
    f.accounts(json!({"codex": {"at": 1, "windows": [{"minutes": 10080, "used": 5, "resets_at": null}], "via": "usage"}}));
    let subscribed = row(&read(), "reviewed", "Debt");
    assert_eq!((&subscribed["cost"]["value"], &subscribed["cost"]["can_gate"]), (&r["cost"]["value"], &json!(false)));
    assert!(subscribed["cost"]["missing"].is_string() && subscribed["failure"] == r["failure"]);
    let small = row(&rates, "other", "Bug");
    for metric in ["failure", "return", "questions", "cost"] {
        assert_eq!(small[metric]["sample"], 1, "{small}");
        assert_eq!(small[metric]["can_gate"], false, "{small}");
        assert!(small[metric]["interval_95"].is_array(), "{small}");
    }
    let detector = Fixture::detector("drift.agent_scorecard");
    let observed = super::evaluate(&f.store, PROJECT, NOW, &[detector]).unwrap();
    assert!(observed.detectors.iter().flat_map(|check| &check.findings).all(|row| row.subject_id != "other/Bug"),
        "a one-case agent does not trigger drift");
}
