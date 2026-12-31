// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-213, AC-224, AC-245: a run's dollars are judged only where its account pays by the token.

use serde_json::{Value, json};

use crate::tasks::ops::{self, sql};
use super::accounts::{Account, Accounts, UNREAD};
use crate::supervisor::{DAY, Evaluation, Finding, Rule, engine_tests::{Fixture, NOW, PROJECT}, evaluate, holds,
    impact::Unit, register, runaway_tests::{DOLLAR, alerted, incident, lead, pass, project, turn}, signals::{self, State}};

fn windows() -> Value {
    json!({"at": 1, "windows": [{"minutes": 10080, "used": 52, "resets_at": null}], "via": "usage"})
}

fn no_limits() -> Value {
    json!({"no_limits": {"at": 1}})
}

fn evaluated(f: &Fixture, rule: Rule, at: i64) -> Evaluation {
    evaluate(&f.store, PROJECT, at, &[Fixture::detector(rule.id())]).unwrap()
}

fn found<'a>(evaluation: &'a Evaluation, metric: &str) -> Vec<&'a Finding> {
    evaluation.detectors[0].findings.iter().filter(|f| f.metric == metric).collect()
}

fn count(f: &Fixture, query: &str) -> i64 {
    f.store.with(|tx| tx.query_row(query, [], |r| r.get(0)).map_err(sql)).unwrap()
}

/// What a pass leaves of dollars: signals, incidents, reports, comments, holds, notices on the line.
fn left(f: &Fixture) -> [i64; 5] {
    ["supervisor_signals", "supervisor_incidents", "reports", "supervisor_holds", "supervisor_line_pending"]
        .map(|table| count(f, &format!("SELECT count(*) FROM {table}")))
}

/// What code stops at `at`, as the collector does after a pass.
fn stopped(f: &Fixture, at: i64) -> Vec<String> {
    f.store.with(|tx| {
        let mut runs = Vec::new();
        for signal in signals::list(tx, PROJECT)?.iter().filter(|s| s.last_seen == at) {
            runs.extend(holds::automatic(tx, PROJECT, &signal.fingerprint, at)?.and_then(|hold| hold.run).map(|run| run.id));
        }
        Ok(runs)
    }).unwrap()
}

#[test]
fn ac213_ac224_ac245_a_subscription_run_past_every_bar_raises_alerts_and_stops_nothing() {
    let at = ops::now();
    let f = project("subscription-runaway", 400, at);
    f.write("INSERT INTO supervisor_line VALUES (1, 1, '{\"channels\":[\"/test/first\"]}', ?1)", [at]);
    // An old reading counts, however old: the windows were read in 1970.
    f.accounts(json!({"codex": windows(), "claude": no_limits()}));
    let evaluation = evaluated(&f, Rule::CostOutlier, at);
    assert!(evaluation.detectors[0].findings.is_empty(), "{:?}", evaluation.detectors[0].findings);
    assert!(!evaluation.detectors[0].unavailable.contains(&UNREAD), "its account is known");
    assert!(pass(&f, at).is_empty() && stopped(&f, at).is_empty());
    assert_eq!(left(&f), [0; 5]);

    // The same run on an account without limits is judged as ever.
    f.accounts(json!({"codex": no_limits(), "claude": windows()}));
    pass(&f, at + 1);
    assert_eq!(left(&f), [1, 1, 1, 0, 1]);
    assert_eq!(stopped(&f, at + 1), ["original"]);
}

#[test]
fn ac213_an_account_never_read_is_a_missing_input_and_judges_nothing() {
    let at = ops::now();
    let f = project("subscription-unread", 400, at);
    f.accounts(json!({"claude": no_limits(), "hosts": {"devbox": {"codex": no_limits()}}}));
    let evaluation = evaluated(&f, Rule::CostOutlier, at);
    assert!(evaluation.detectors[0].findings.is_empty());
    assert!(evaluation.detectors[0].unavailable.contains(&UNREAD), "the detector names what it lacks");

    // One already alerted of stays as it is: a missing input proves nothing resolved.
    let (f, id) = alerted("subscription-unread-later", 40, at);
    f.accounts(json!({}));
    assert_eq!(turn(&f, at + 60, 20), [1, 1, 1, 0]);
    assert_eq!((incident(&f).id, incident(&f).closed_at), (id, None));
}

#[test]
fn ac213_each_run_of_a_project_is_judged_by_its_own_account() {
    let at = ops::now();
    let f = project("subscription-both", 400, at);
    f.accounts(json!({"codex": windows(), "hosts": {"devbox": {"codex": no_limits()}}}));
    f.task("remote", Some("Bug"), "P2", "IN PROGRESS", at - 120);
    f.run("remote", "remote-run", "agent", at - 50);
    f.write("UPDATE runs SET state = 'working', pane_key = 'fixture-pane-2', host = 'devbox' WHERE id = 'remote-run'", []);
    f.write("UPDATE tasks SET slug = 'FIX-900' WHERE id = 'remote'", []);
    f.cost("remote-run", at - 60, 30 * DOLLAR);
    let evaluation = evaluated(&f, Rule::CostOutlier, at);
    assert!(lead(&evaluation).is_none());
    let [remote] = found(&evaluation, "task_dollars")[..] else { panic!("the paid run alone") };
    let raised = remote.raised.as_ref().expect("the paid run is a runaway");
    assert_eq!((raised.run.as_str(), raised.run_dollars, raised.week_dollars), ("remote-run", 30.0, 30.0),
        "a tenth of what the week cost, not of the subscription's $400");
    assert!(remote.assessment.shares.iter().any(|s| s.unit == Unit::Spend && (s.amount, s.total) == (30.0, 30.0)));

    // A run whose account was never read may have been paid: the week counts it, and the paid run is judged all the same.
    f.accounts(json!({"hosts": {"devbox": {"codex": no_limits()}}}));
    let evaluation = evaluated(&f, Rule::CostOutlier, at);
    let [remote] = found(&evaluation, "task_dollars")[..] else { panic!("the paid run alone") };
    assert!(remote.raised.is_none(), "$30 is under a tenth of the most the week can have cost, $430");
    assert!(evaluation.detectors[0].unavailable.contains(&UNREAD));
}

#[test]
fn ac213_a_command_names_its_own_account() {
    let f = Fixture::new("subscription-commands");
    f.accounts(json!({"claude": windows(), "codex": no_limits(), "hosts": {"devbox": {"claude": no_limits()}}}));
    let of = |host: &str, kind: &str, command: &str| f.store.with(|tx| Ok(Accounts::read(tx)?.of("run", host, kind, command))).unwrap();
    for (host, kind, command, account) in [
        ("", "claude", "claude --model sonnet", Account::Subscription),
        ("", "codex", "codex", Account::Paid),
        ("devbox", "claude", "claude", Account::Paid),
        ("devbox", "codex", "codex", Account::Unread),
        ("", "claude", "CLAUDE_CONFIG_DIR=~/two claude", Account::Unread),
        ("", "codex", "env CODEX_HOME=/srv/x codex", Account::Unread),
        ("", "claude", "CLAUDE_CODE_USE_BEDROCK=1 claude", Account::Paid),
        ("", "claude", "CLAUDE_CODE_USE_VERTEX='true' claude", Account::Paid),
        ("", "claude", "CLAUDE_CONFIG_DIR=~/two ANTHROPIC_API_KEY=$KEY claude", Account::Paid),
        ("", "claude", "CLAUDE_CODE_USE_BEDROCK=0 ANTHROPIC_API_KEY= claude", Account::Subscription),
    ] {
        assert_eq!(of(host, kind, command), account, "{command} on {host:?}");
    }
}

#[test]
fn ac224_an_open_dollar_incident_closes_once_its_account_is_read_as_a_subscription() {
    let at = ops::now();
    let (f, id) = alerted("subscription-change", 40, at);
    f.accounts(json!({"codex": windows()}));
    assert_eq!(turn(&f, at + 60, 40), [1, 1, 1, 1], "its all-clear alone goes out");
    let (state, closed) = f.store.with(|tx| Ok((signals::list(tx, PROJECT)?[0].state,
        tx.query_row("SELECT closed_at FROM supervisor_incidents WHERE id = ?1", [id], |r| r.get::<_, Option<i64>>(0)).map_err(sql)?))).unwrap();
    assert_eq!((state, closed), (State::Resolved, Some(at + 60)));
    assert_eq!(turn(&f, at + 120, 400), [1, 1, 1, 0], "and nothing more, whatever it takes");

    // Its account pays by the token again: judged as today.
    f.accounts(json!({"codex": no_limits()}));
    assert_eq!(turn(&f, at + 180, 0)[0], 2);
}

#[test]
fn ac245_a_run_already_stopped_keeps_its_incident_until_its_release() {
    let at = ops::now();
    let (f, _) = alerted("subscription-stopped", 40, at);
    assert_eq!(stopped(&f, at), ["original"]);
    f.accounts(json!({"codex": windows()}));
    turn(&f, at + 60, 0);
    assert_eq!(incident(&f).closed_at, None, "the stopped run waits for the owner's RUN");
    assert_eq!(count(&f, "SELECT count(*) FROM supervisor_incident_signals"), 0, "its dollars are no ground any more");
}

#[test]
fn ac213_a_withdrawn_signal_leaves_its_problem_and_credits_no_fix() {
    let at = ops::now();
    let f = project("subscription-problem", 40, at);
    pass(&f, at);
    let open = |title: &str, keys: Vec<String>| f.store.with(|tx| register::open(tx, PROJECT, serde_json::from_value(json!({
        "title": title, "lens": "flow", "hypothesis": "h", "disproof": "d", "confidence": 0.9, "effort": 1,
        "fix_options": [{"layer": "test", "action": "a"}], "signals": keys})).unwrap(), at)).unwrap();
    let key = f.store.with(|tx| Ok(signals::list(tx, PROJECT)?.remove(0).fingerprint)).unwrap();
    let problem = open("Dollars alone", vec![key]);
    let read = |at| f.store.with(|tx| { register::advance(tx, PROJECT, at)?; register::get(tx, PROJECT, problem, at) }).unwrap();
    assert_eq!(read(at).state, "suspected");

    f.accounts(json!({"codex": windows()}));
    pass(&f, at + 60);
    let p = read(at + 60);
    assert_eq!((p.state.as_str(), p.yardstick.len()), ("accepted", 0), "closed, not resolved: its silence proves no fix");
    assert!(f.store.with(|tx| register::needing_fixes(tx, PROJECT, at + 60)).unwrap().is_empty());
    pass(&f, at + 40 * DAY);
    assert_eq!(read(at + 40 * DAY).state, "accepted");
}

#[test]
fn ac213_failed_spend_and_shares_of_spend_count_paid_runs_alone() {
    let f = Fixture::new("subscription-failed");
    f.agent("agent");
    for n in 0..3 {
        f.task(&format!("failed-{n}"), Some("Bug"), "P2", "IN PROGRESS", NOW - 200);
        f.failed_run(&format!("failed-{n}"), &format!("failed-run-{n}"), NOW - 100);
        f.cost(&format!("failed-run-{n}"), NOW - 90, 5 * DOLLAR);
    }
    let failed = || evaluated(&f, Rule::CostOutlier, NOW);
    assert_eq!(found(&failed(), "failed_run_dollars")[0].measure.value, 15.0);
    f.transition("failed-0", NOW - 60, "FAILED", "DONE");
    f.run("failed-0", "again", "agent", NOW - 40);
    f.cost("again", NOW - 39, 5 * DOLLAR);
    let units = || evaluated(&f, Rule::RerunAfterDone, NOW).detectors[0].findings.iter()
        .flat_map(|f| f.assessment.shares.iter().map(|s| s.unit)).collect::<std::collections::BTreeSet<_>>();
    assert!(units().is_superset(&[Unit::Tokens, Unit::Spend].into()), "{:?}", units());
    f.accounts(json!({"codex": windows()}));
    assert!(found(&failed(), "failed_run_dollars").is_empty());
    assert!(units().contains(&Unit::Tokens) && !units().contains(&Unit::Spend), "sized in tokens: {:?}", units());
}

#[test]
fn ac213_allocation_is_shared_out_in_tokens_and_agents_are_not_compared_by_price() {
    let f = Fixture::new("subscription-shares");
    for agent in ["peer", "dear"] {
        f.agent(agent);
        for n in 0..30 {
            let task = format!("{agent}-{n}");
            f.task(&task, Some(if agent == "peer" { "Bug" } else { "Feature" }), "P2", "IN PROGRESS", NOW - 200);
            f.run(&task, &format!("{task}-run"), agent, NOW - 120);
            f.cost(&format!("{task}-run"), NOW - 118, if agent == "peer" { DOLLAR } else { 9 * DOLLAR });
        }
    }
    let mut detector = Fixture::detector("product.allocation");
    detector.allocation.extend([("Bug".into(), 0.5), ("Feature".into(), 0.5)]);
    let shares = || {
        let evaluation = evaluate(&f.store, PROJECT, NOW, std::slice::from_ref(&detector)).unwrap();
        let feature = evaluation.detectors[0].findings.iter().find(|f| f.subject_id == "Feature").unwrap();
        (feature.measure.value, feature.assessment.shares.iter().map(|s| (s.unit, s.amount)).collect::<Vec<_>>())
    };
    let (value, sized) = shares();
    assert!((value - 0.9).abs() < 1e-9 && sized[0].0 == Unit::Spend);
    // A cheaper model for the features: the same tokens, a lower price.
    f.accounts(json!({"codex": windows()}));
    f.write("UPDATE usage SET model = 'unknown' WHERE run GLOB 'dear-*'", []);
    let (value, sized) = shares();
    assert!((value - 0.9).abs() < 1e-9, "tokens need no price");
    let [(Unit::Tokens, amount)] = sized[..] else { panic!("{sized:?}") };
    assert!((amount - 0.4 * 300.0 * DOLLAR as f64).abs() < 1e-3);

    f.write("UPDATE usage SET model = 'gpt-6-sol'", []);
    f.write("UPDATE tasks SET type = 'Feature'", []);
    let priced = |accounts: Value| {
        f.accounts(accounts);
        let evaluation = evaluated(&f, Rule::AgentScorecard, NOW);
        (found(&evaluation, "dollars_per_run").len(), evaluation.detectors[0].unavailable.contains(&UNREAD))
    };
    assert_eq!(priced(json!({"codex": no_limits()})), (1, false), "the dear agent, against its peer");
    assert_eq!(priced(json!({"codex": windows()})), (0, false));
    assert_eq!(priced(json!({})), (0, true));
    // The dear agent alone pays by the token: its peer's price is still the norm of such work.
    f.write("UPDATE runs SET host = 'devbox' WHERE agent_id = 'dear'", []);
    assert_eq!(priced(json!({"codex": windows(), "hosts": {"devbox": {"codex": no_limits()}}})), (1, false));
}
