// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-213, AC-245: the cost outlier's runaway raise to level 3, from the real detector over a fixture store.

use crate::dispatcher::runs;
use crate::tasks::ops::{self, sql};
use super::{DAY, Evaluation, Finding, Rule, SCHEMA, Window, engine_tests::{Fixture, PROJECT}, evaluate, holds::{self, Disposition},
    holds_tests::{PANE, arm, comments, waits_for_its_agent, with_agent, working_lead}, incidents, incidents_api, measure_detector, nudges, runaway, signals};

/// gpt-6-sol's output price is $10 a million tokens.
const DOLLAR: i64 = 100_000;

/// Twenty earlier Bug tasks of $1 to $3 (p95 near $3), and task `lead`'s working run `original` at `dollars`.
fn project(name: &str, dollars: i64, at: i64) -> Fixture {
    let f = Fixture::new(name);
    spent(&f, dollars, at);
    f
}

fn spent(f: &Fixture, dollars: i64, at: i64) {
    arm(f, Rule::CostOutlier, at);
    working_lead(f, at);
    for n in 0..20 {
        let (task, run) = (format!("old-{n}"), format!("old-{n}-run"));
        f.task(&task, Some("Bug"), "P2", "DONE", at - 36 * DAY);
        f.run(&task, &run, "agent", at - 35 * DAY);
        f.cost(&run, at - 35 * DAY + 60, DOLLAR + n * DOLLAR / 10);
    }
    f.cost("original", at - 60, dollars * DOLLAR);
}

fn lead(evaluation: &Evaluation) -> Option<&Finding> {
    evaluation.detectors[0].findings.iter().find(|f| f.subject_id == "lead" && f.metric == "task_dollars")
}

fn raised(f: &Fixture, at: i64) -> Option<runaway::Raised> {
    lead(&evaluate(&f.store, PROJECT, at, &[Fixture::detector(Rule::CostOutlier.id())]).unwrap()).and_then(|f| f.raised.clone())
}

#[test]
fn ac213_ac245_a_fresh_runaway_marked_run_is_level_three_and_code_stops_only_it() {
    let at = ops::now();
    let f = project("runaway-stop", 30, at);
    let evaluation = evaluate(&f.store, PROJECT, at, &[Fixture::detector(Rule::CostOutlier.id())]).unwrap();
    let found = lead(&evaluation).expect("the run's $30 is past its type's p95");
    let raised = found.raised.clone().expect("fresh, decisive evidence names the marked run");
    assert_eq!((found.scores.impact, raised.score.as_str(), raised.rule.as_str(), raised.run.as_str()),
        (3, "impact", runaway::RULE, "original"));
    assert!(raised.from < 3 && (raised.run_dollars - 30.0).abs() < 1e-9 && (raised.week_dollars - 30.0).abs() < 1e-9);
    assert!(found.charter_never.is_none(), "a measured raise is never a charter breach");
    evaluation.record(&f.store).unwrap();
    let fingerprint = f.store.with(|tx| {
        let [signal] = signals::list(tx, PROJECT)?.into_iter().filter(|s| s.subject_id == "lead").collect::<Vec<_>>()
            .try_into().map_err(|_| "one lead signal")?;
        assert_eq!((signal.level, signal.response, signal.raised.as_ref().map(|r| r.run.as_str())), (3, "R5", Some("original")));
        let Some(Disposition::Applied(stopped)) = holds::automatic(tx, PROJECT, &signal.fingerprint, at)? else {
            panic!("code stops the named run without a round")
        };
        assert!(!stopped.shadow);
        assert_eq!(stopped.run.unwrap().state, runs::Phase::Left);
        Ok(signal.fingerprint)
    }).unwrap();

    // The owner's RUN resumes the task: the new run starts at its own $0, so the raise lapses.
    f.write("UPDATE tasks SET status = 'IN PROGRESS' WHERE id = 'lead'", []);
    f.run("lead", "resumed", "agent", at + 10);
    f.write("UPDATE runs SET state = 'working', pane_key = 'fixture-pane-2' WHERE id = 'resumed'", []);
    f.cost("resumed", at + 20, DOLLAR);
    let again = evaluate(&f.store, PROJECT, at + 30, &[Fixture::detector(Rule::CostOutlier.id())]).unwrap();
    let found = lead(&again).expect("the task's total still fires");
    assert!(found.raised.is_none() && found.scores.impact < 3, "the resumed run is no runaway");
    again.record(&f.store).unwrap();
    f.store.with(|tx| {
        assert!(signals::get(tx, PROJECT, &fingerprint)?.level < 3);
        assert!(holds::automatic(tx, PROJECT, &fingerprint, at + 30)?.is_none());
        // A level 3 the rule did not raise (a round's escalation) is no code stop either.
        tx.execute("UPDATE supervisor_signals SET scores = json_set(scores, '$.impact', 3) WHERE fingerprint = ?1",
            [&fingerprint]).map_err(sql)?;
        assert_eq!(signals::get(tx, PROJECT, &fingerprint)?.level, 3);
        assert!(holds::automatic(tx, PROJECT, &fingerprint, at + 30)?.is_none());
        Ok(())
    }).unwrap();
}

#[test]
fn ac213_ordinary_spending_drift_stays_below_level_three() {
    let at = ops::now();
    let f = project("runaway-drift", 30, at);
    assert!(raised(&f, at).is_some(), "the fixture's base case is a runaway");
    let undo = |statements: &[&str]| statements.iter().for_each(|s| f.write(s, []));

    undo(&["UPDATE usage SET at = at - 1000 WHERE run = 'original'"]);
    assert!(raised(&f, at).is_none(), "a run with no report for 15 minutes is not spending now");
    undo(&["UPDATE usage SET at = at + 1000 WHERE run = 'original'", "UPDATE usage SET output = output / 2 WHERE run = 'original'"]);
    assert!(raised(&f, at).is_none(), "$15 is under the $20 floor");
    undo(&["UPDATE usage SET output = output * 2 WHERE run = 'original'",
        "UPDATE usage SET output = output * 10 WHERE run GLOB 'old-*'"]);
    assert!(raised(&f, at).is_none(), "$30 is under three times a $29 p95");
    undo(&["UPDATE usage SET output = output / 10 WHERE run GLOB 'old-*'", "UPDATE tasks SET type = 'Feature' WHERE id = 'old-0'"]);
    assert!(raised(&f, at).is_none(), "19 earlier tasks are too few for a p95");
    undo(&["UPDATE tasks SET type = 'Bug' WHERE id = 'old-0'", "UPDATE runs SET state = 'closed' WHERE id = 'original'"]);
    assert!(raised(&f, at).is_none(), "a run that no longer works is no current run");
    undo(&["UPDATE runs SET state = 'working' WHERE id = 'original'"]);

    // The rest of the week's spend makes $30 under a tenth of it.
    f.task("busy", Some("Feature"), "P2", "DONE", at - 3 * DAY);
    f.run("busy", "busy-run", "agent", at - 3 * DAY);
    f.cost("busy-run", at - 3 * DAY + 60, 400 * DOLLAR);
    assert!(raised(&f, at).is_none(), "$30 of a $430 week");
    // An unpriced report makes the week's total a lower bound: no raise, and the detector says why.
    f.write("UPDATE usage SET output = 1, model = 'unknown' WHERE run = 'busy-run'", []);
    let evaluation = evaluate(&f.store, PROJECT, at, &[Fixture::detector(Rule::CostOutlier.id())]).unwrap();
    assert!(lead(&evaluation).unwrap().raised.is_none());
    assert!(evaluation.detectors[0].unavailable.contains(&runaway::UNPRICED_WEEK));
}

#[test]
fn ac213_ac215_replay_and_weekly_samples_never_raise() {
    let at = ops::now();
    let f = project("runaway-replay", 30, at);
    let detector = Fixture::detector(Rule::CostOutlier.id());
    f.store.snapshot(super::SCHEMA, |tx| {
        let mut past = measure_detector(tx, PROJECT, &detector, Window::of(at, detector.window_days), false)?;
        let current = measure_detector(tx, PROJECT, &detector, Window::of(at, detector.window_days), true)?;
        assert!(current.readings.iter().any(|r| r.raised.is_some()), "the present reading raises");
        assert!(past.readings.iter().all(|r| r.raised.is_none()), "a historical reading never does");
        assert!(super::collect_findings(&mut past, &detector, Window::of(at, detector.window_days), false)
            .iter().all(|f| f.raised.is_none()));
        Ok(())
    }).unwrap();
}

/// The detector's pass at `at`: its evaluation kept, then the comments it leaves (`runtime::chores_after`).
fn pass(f: &Fixture, at: i64) -> nudges::Nudges {
    evaluate(&f.store, PROJECT, at, &[Fixture::detector(Rule::CostOutlier.id())]).unwrap().record(&f.store).unwrap();
    f.store.with(|tx| nudges::collected(tx, PROJECT, at, at)).unwrap()
}

#[tokio::test]
async fn ac241_a_critical_incident_tells_the_session_whose_work_raised_it_once() {
    let (app, f) = with_agent("incident-nudge");
    let at = ops::now();
    spent(&f, 30, at);
    f.write("UPDATE tasks SET session_key = ?1 WHERE id = 'lead'", [PANE]);

    let told = pass(&f, at);
    let incident = f.store.snapshot(SCHEMA, incidents_api::pending).unwrap()[0].id;
    waits_for_its_agent(&app, &told).await;
    let (title, summary): (String, String) = f.store.with(|tx| tx.query_row("SELECT title, summary FROM reports WHERE incident = ?1", [incident],
        |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)).unwrap();
    assert_eq!(title, format!("Incident: task {}", told[0].0), "AC-272: the board's ID, never the store's");
    assert!(summary.starts_with("Cost outlier: 30 task dollars, threshold "), "{summary}");
    let said = comments(&f);
    assert_eq!(said.len(), 1);
    assert!(said[0].starts_with(&format!("Supervisor opened critical incident {incident} on this task.\n\ntask dollars measured 30 against")), "{}", said[0]);
    assert!(said[0].ends_with("Reassess the work and ask the owner if a decision is needed."), "{}", said[0]);

    assert!(pass(&f, at + 10).is_empty(), "the signal's repeat is no news");
    f.cost("original", at + 20, DOLLAR);
    assert!(pass(&f, at + 30).is_empty(), "nor is a grown measure: a rewrite would make the next pass due (AC-217)");
    assert_eq!(comments(&f), said);
    // AC-246, AC-247: spent money keeps the signal, so a judged notice would be wrong each time and pause the rule's alerts.
    let judged: i64 = f.store.with(|tx| tx.query_row("SELECT count(*) FROM supervisor_actions WHERE kind = 'nudge'", [], |r| r.get(0)).map_err(sql)).unwrap();
    assert_eq!(judged, 0);
}

#[test]
fn ac241_an_incident_the_owner_acknowledged_first_still_tells_its_session() {
    let at = ops::now();
    let f = project("incident-nudge-acknowledged", 30, at);
    f.write("UPDATE tasks SET session_key = ?1 WHERE id = 'lead'", [PANE]);
    evaluate(&f.store, PROJECT, at, &[Fixture::detector(Rule::CostOutlier.id())]).unwrap().record(&f.store).unwrap();
    let incident = f.store.snapshot(SCHEMA, incidents_api::pending).unwrap()[0].id;
    f.store.with(|tx| incidents::act(tx, incident, incidents::Action::Acknowledge, at)).unwrap();
    assert!(matches!(f.store.with(|tx| nudges::collected(tx, PROJECT, at, at)).unwrap().as_slice(), [(_, Some(_))]));
}

#[test]
fn ac241_an_incident_on_a_task_no_session_is_linked_to_comments_nothing() {
    let at = ops::now();
    let f = project("incident-nudge-unlinked", 30, at);
    assert!(pass(&f, at).is_empty() && comments(&f).is_empty());
    assert_eq!(f.store.snapshot(SCHEMA, incidents_api::pending).unwrap().len(), 1, "its incident is open all the same");
}

fn incident(f: &Fixture) -> incidents_api::Incident {
    f.store.snapshot(SCHEMA, incidents_api::pending).unwrap().remove(0)
}

fn acknowledge(f: &Fixture, id: i64, at: i64) {
    f.store.with(|tx| incidents::act(tx, id, incidents::Action::Acknowledge, at)).unwrap();
}

/// A run's turn ends at `at` with `dollars` more, and the detector looks: how many incidents, incident reports,
/// judged alerts and waiting notices there are now.
fn turn(f: &Fixture, at: i64, dollars: i64) -> [i64; 4] {
    if dollars > 0 { f.cost("original", at, dollars * DOLLAR); }
    pass(f, at);
    f.store.with(|tx| tx.query_row("SELECT (SELECT count(*) FROM supervisor_incidents), (SELECT count(*) FROM reports WHERE incident IS NOT NULL),
        (SELECT count(*) FROM supervisor_actions WHERE kind = 'alert'), (SELECT count(*) FROM supervisor_line_pending)", [],
        |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?])).map_err(sql)).unwrap()
}

/// `project` with a line to the owner whose first notice, the incident's own, has gone out.
fn alerted(name: &str, dollars: i64, at: i64) -> (Fixture, i64) {
    let f = project(name, dollars, at);
    f.write("INSERT INTO supervisor_line VALUES (1, 1, '{\"channels\":[\"/test/first\"]}', ?1)", [at]);
    assert_eq!(turn(&f, at, 0), [1, 1, 1, 1], "the run's first alert");
    f.write("DELETE FROM supervisor_line_pending", []);
    let id = incident(&f).id;
    (f, id)
}

fn levels(f: &Fixture, id: i64) -> Vec<(String, Option<u8>)> {
    let mut events = f.store.snapshot(SCHEMA, |tx| incidents_api::events(tx, id, None)).unwrap();
    events.reverse();
    events.into_iter().map(|e| (e.kind, e.level)).collect()
}

#[test]
fn ac224_a_long_turn_of_an_alerted_run_joins_its_incident_and_alerts_no_more() {
    let at = ops::now();
    let (f, id) = alerted("runaway-again", 96, at);
    acknowledge(&f, id, at + 60);
    assert_eq!(turn(&f, at + 11 * 60, 2), [1, 1, 1, 0], "a second turn within the grouping window");
    assert_eq!(turn(&f, at + 27 * 60, 0), [1, 1, 1, 0], "the reading goes stale inside a long turn");
    assert_eq!(turn(&f, at + 64 * 60, 2), [1, 1, 1, 0], "that turn's end, past the window");
    let shown = incident(&f);
    assert_eq!((shown.id, shown.acknowledged_at, shown.closed_at), (id, Some(at + 60), None));
    let level = |kind: &str, level| (kind.to_string(), level);
    let seen = levels(&f, id);
    assert_eq!((&seen[0], &seen[1], &seen[2], seen[3].0.as_str(), &seen[4]), (&level("signal", Some(3)), &level("acknowledged", None),
        &level("signal", Some(3)), "updated", &level("signal", Some(3))), "each reading is on the timeline");
    assert!(seen[3].1 < Some(3) && seen.len() == 5);
}

#[test]
fn ac224_a_run_alerts_again_once_its_spend_grew_by_half_since_the_last_alert() {
    let at = ops::now();
    let (f, id) = alerted("runaway-half", 40, at);
    acknowledge(&f, id, at + 60);
    // Small steps never move the bar: $40 alerted, so $60 alerts, whatever was read between.
    assert_eq!(turn(&f, at + 20 * 60, 10), [1, 1, 1, 0]);
    assert_eq!(turn(&f, at + 40 * 60, 9), [1, 1, 1, 0], "$59 is under half again");
    assert_eq!(turn(&f, at + 60 * 60, 1), [2, 2, 2, 2], "$60 opens a new incident; the old one says it goes on there");
    let second = incident(&f);
    assert!(second.id != id && second.acknowledged_at.is_none());
    f.write("DELETE FROM supervisor_line_pending", []);
    assert_eq!(turn(&f, at + 80 * 60, 29), [2, 2, 2, 0], "$89 of the $90 that alerts next; unacknowledged, its own ladder repeats");
}

#[test]
fn ac224_an_acknowledged_incident_that_closed_takes_the_same_runs_next_reading() {
    let at = ops::now();
    let reclosed = |f: &Fixture, id, at| {
        f.store.with(|tx| signals::resolve_rule(tx, PROJECT, Rule::CostOutlier, at)).unwrap();
        f.write("DELETE FROM supervisor_line_pending", []);
        assert!(f.store.with(|tx| tx.query_row("SELECT closed_at IS NOT NULL FROM supervisor_incidents WHERE id = ?1", [id],
            |r| r.get::<_, bool>(0)).map_err(sql)).unwrap());
    };
    let (f, id) = alerted("runaway-closed", 40, at);
    acknowledge(&f, id, at + 60);
    reclosed(&f, id, at + 120);
    assert_eq!(turn(&f, at + 30 * 60, 1), [1, 1, 1, 0]);
    assert_eq!((incident(&f).id, incident(&f).closed_at), (id, None), "its cause is active again");

    let (f, id) = alerted("runaway-closed-unread", 40, at);
    reclosed(&f, id, at + 120);
    assert_eq!(turn(&f, at + 30 * 60, 1), [2, 2, 2, 1], "nobody acknowledged it: the owner is alerted");
}

#[test]
fn ac224_another_run_or_another_signal_of_the_task_opens_its_own_incident() {
    let at = ops::now();
    let (f, id) = alerted("runaway-other", 40, at);
    acknowledge(&f, id, at + 60);
    f.write("UPDATE runs SET state = 'closed' WHERE id = 'original'", []);
    assert_eq!(turn(&f, at + 16 * 60, 0), [1, 1, 2, 1], "the run ended: an update says its level fell");
    f.write("DELETE FROM supervisor_line_pending", []);
    f.run("lead", "second", "agent", at + 17 * 60);
    f.write("UPDATE runs SET state = 'working', pane_key = 'fixture-pane-2' WHERE id = 'second'", []);
    f.cost("second", at + 30 * 60, 41 * DOLLAR);
    assert_eq!(turn(&f, at + 30 * 60, 0)[..3], [2, 2, 3], "a second run's own $41");

    let (f, id) = alerted("runaway-other-signal", 40, at);
    acknowledge(&f, id, at + 60);
    assert_eq!(turn(&f, at + 20 * 60, 1)[0], 1);
    let mut other = super::Reading::new("task", "lead", "failed_deliveries", 3.0, vec![super::Evidence::Inputs(3)], super::impact::Source::Present)
        .finding(super::Threshold::Absolute(0.0), Window { before: at, start: at, end: at + 1 }).unwrap();
    other.scores = super::Scores { impact: 3, ..super::Scores::default() };
    Evaluation { project: PROJECT.into(), at: at + 21 * 60, detectors: vec![super::Checked { rule: Rule::FailedWithoutReason,
        mode: super::Mode::Live, findings: vec![other], unavailable: vec![], thresholds: Default::default(), complete_metrics: vec![],
        measured: None, observations: Default::default(), due: None }] }.record(&f.store).unwrap();
    let opened = incident(&f);
    assert!(opened.id != id && opened.acknowledged_at.is_none(), "a quiet reading holds no window open for another signal");
}
