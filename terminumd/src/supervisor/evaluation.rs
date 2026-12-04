// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-218: detector windows include the completeness of their hook inputs.

use std::{cell::{OnceCell, RefCell}, rc::Rc};

use super::*;
use super::{probe_arch::Architecture, settings::Settings};
#[cfg(test)]
use crate::tasks::ops::check_project;

/// What one evaluation's queries share (TERM-1237): the project's saved settings, read at most once, and the last
/// Architecture sample decoded, by id: each architecture rule reads it for each of its windows.
#[derive(Default)]
pub(super) struct Reads<'a> {
    given: Option<&'a Settings>,
    settings: OnceCell<Settings>,
    architecture: RefCell<Option<(i64, Rc<Architecture>)>>,
}

impl<'a> Reads<'a> {
    pub(super) fn new(settings: Option<&'a Settings>) -> Self {
        Self { given: settings, ..Self::default() }
    }

    pub(super) fn settings(&self, tx: &Transaction, project: &str) -> Result<&Settings, String> {
        if let Some(settings) = self.given.or_else(|| self.settings.get()) { return Ok(settings); }
        let read = settings::read(tx, project)?.settings;
        Ok(self.settings.get_or_init(|| read))
    }

    pub(super) fn architecture(&self, tx: &Transaction, project: &str, at: i64) -> Result<Option<(i64, Rc<Architecture>)>, String> {
        let Some(id) = probes::sample_id(tx, project, probes::ARCH, at)? else { return Ok(None); };
        let mut kept = self.architecture.borrow_mut();
        if kept.as_ref().is_none_or(|(kept, _)| *kept != id) { *kept = Some((id, Rc::new(probes::decode(tx, id)?))); }
        Ok(kept.clone())
    }
}

#[derive(Default)]
pub(super) struct EvaluationInputs<'a> {
    pub(super) first: Option<i64>,
    pub(super) weeks: Option<&'a [scoreboard::Week]>,
    pub(super) hook_gaps: Option<&'a sensors::Gaps>,
    pub(super) current_state: bool,
    pub(super) observe_thresholds: bool,
    /// The project's saved settings when the caller has just read them.
    pub(super) settings: Option<&'a Settings>,
}

/// Validate every rule before opening the store. The catalog owns all SQL and all identifiers used in SQL.
#[cfg(test)]
pub(crate) fn evaluate(store: &Store, project: &str, at: i64, detectors: &[Detector]) -> Result<Evaluation, String> {
    let mut rules = BTreeSet::new();
    for d in detectors {
        if !d.valid() || !rules.insert(d.rule) {
            return Err(format!("Invalid or duplicate Supervisor parameters for {}.", d.rule.id()));
        }
    }
    if !(0..i64::MAX / 1000 - DAY).contains(&at) {
        return Err("Invalid Supervisor evaluation time.".into());
    }
    store.snapshot(SCHEMA, |tx| {
        check_project(tx, project)?;
        evaluate_snapshot(tx, project, at, detectors, EvaluationInputs { current_state: true, ..EvaluationInputs::default() })
    })
}

pub(super) fn evaluate_snapshot(
    tx: &Transaction, project: &str, at: i64, detectors: &[Detector], inputs: EvaluationInputs<'_>,
) -> Result<Evaluation, String> {
    let EvaluationInputs { first, weeks, current_state, observe_thresholds, hook_gaps, settings } = inputs;
    let reads = Reads::new(settings);
    let mut checked = Vec::new();
    for detector in detectors {
        let window = Window::of(at, detector.window_days);
        // The live snapshot precedes this pass's counter write. Its losses already affect its verdict.
        let mut data = if detector.mode != Mode::Off && hook_gaps.is_some_and(|gaps| gaps.affects(detector.rule, window)) {
            Measurements::missing(sensors::INCOMPLETE)
        } else {
            measure(&Query { tx, project, detector, window, historical: !current_state, reads: &reads })?
        };
        let mut thresholds = BTreeMap::new();
        if observe_thresholds {
            for (metric, limit) in data.threshold_hint.into_iter().chain(data.readings.iter()
                .filter_map(|r| r.limits(detector.threshold).map(|(_, limit)| (r.metric, limit))))
            {
                thresholds.entry(metric).and_modify(|band: &mut attach::Range| band.include(limit))
                    .or_insert_with(|| attach::Range::new(limit));
            }
        }
        let measured = matches!(detector.rule, Rule::LimitNear | Rule::StalePlan | Rule::ProbeFailed).then(|| {
            data.readings.iter().map(|r| (r.subject_kind, r.subject_id.clone(), r.metric)).collect()
        });
        let observations = if current_state {
            data.readings.iter().map(|r| ((r.subject_kind.to_owned(), r.subject_id.clone(), r.metric.to_owned()),
                r.limits(detector.threshold).map(|_| (r.value, r.comparison)))).collect()
        } else { BTreeMap::new() };
        let mut findings = collect_findings(&mut data, detector, window, current_state);
        findings.sort_by(|a, b| a.key().cmp(&b.key()));
        checked.push(Checked {
            rule: detector.rule, mode: detector.mode, unavailable: data.unavailable,
            findings, thresholds, complete_metrics: data.complete_metrics, measured, observations, due: data.due,
        });
    }
    let mut result = Evaluation { project: project.into(), at, detectors: checked };
    if !result.detectors.iter().any(|d| !d.findings.is_empty()) {
        return Ok(result);
    }
    let first = match first { Some(first) => first, None => flow::history_bounds(tx, project, at)?.0 };
    let own_weeks;
    let weeks = if let Some(weeks) = weeks { weeks } else {
        own_weeks = scoreboard::read(tx, project, at, first)?;
        &own_weeks
    };
    let calculator = attribution::Attribution::read(tx, project, weeks)?;
    // Week by week, so each week's rules share the one probe sample `reads` keeps for it.
    let mut samples = detectors.iter().map(|_| Vec::with_capacity(weeks.len())).collect::<Vec<_>>();
    for week in weeks {
        for ((detector, checked), out) in detectors.iter().zip(&result.detectors).zip(&mut samples) {
            if checked.findings.is_empty() { continue; }
            out.push(if !week.available || !detector.rule.needs_weekly_samples() { Measurements::default() } else {
                detector.rule.query(&Query { tx, project, detector, window: Window::week(week.end), historical: true, reads: &reads })?
            });
        }
    }
    for ((detector, checked), samples) in detectors.iter().zip(&mut result.detectors).zip(samples) {
        if checked.findings.is_empty() {
            continue;
        }
        let indexed = samples.iter().map(|week| {
            week.readings.iter().map(|reading| (reading.key(), reading)).collect::<BTreeMap<_, _>>()
        }).collect::<Vec<_>>();
        for found in &mut checked.findings {
            let readings = indexed.iter().map(|week| week.get(&found.key()).copied());
            found.assessment = calculator.assess(detector, found, readings);
            found.scores = Scores {
                impact: detector.rule.fixed_impact()
                    .unwrap_or_else(|| found.assessment.score(at - first < 3 * WEEK, found.charter_breach())),
                ..detector.scores
            };
            scoring::apply(detector.rule, found);
            // A measured escalate rule raises the score it names and keeps the measured one beside it (AC-213).
            if let Some(raised) = &mut found.raised {
                raised.from = found.scores.impact;
                found.scores.impact = super::escalations::CRITICAL;
            }
        }
    }
    Ok(result)
}

pub(super) fn measure_detector(
    tx: &Transaction, project: &str, detector: &Detector, window: Window, current_state: bool,
) -> Result<Measurements, String> {
    measure(&Query { tx, project, detector, window, historical: !current_state, reads: &Reads::default() })
}

fn measure(q: &Query<'_, '_>) -> Result<Measurements, String> {
    if q.detector.mode == Mode::Off {
        Ok(Measurements::missing("Detector is off."))
    } else if let Some(why) = q.detector.rule.present_only().filter(|_| q.historical) {
        Ok(Measurements::missing(why))
    } else {
        q.detector.rule.query(q)
    }
}

pub(super) fn collect_findings(data: &mut Measurements, detector: &Detector, window: Window, current_state: bool) -> Vec<Finding> {
    std::mem::take(&mut data.readings).into_iter()
        .filter(|reading| current_state || !matches!(reading.source, impact::Source::Present))
        .filter_map(|reading| reading.finding(detector.threshold, window))
        .map(|mut found| {
            found.charter_never = detector.never.clone().filter(|_| detector.rule.checked_fact().is_some());
            found
        }).collect()
}

