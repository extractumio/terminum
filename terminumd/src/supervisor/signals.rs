// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-211, AC-235, AC-236 and AC-255: retained signals, the refusal signal and code-owned yardstick observations.

use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};


use crate::tasks::{ops::{rows, sql}, store::Store};

use super::impact::{Assessment, Source};
use super::{Evaluation, Evidence, Finding, Measure, Mode, Rule, Scores, incidents};

pub(super) type Observations = std::collections::BTreeMap<(String, String, String), Option<(f64, super::Comparison)>>;

impl super::Comparison {
    pub(super) fn fires(self, value: f64, limit: f64) -> bool {
        match self {
            Self::Above => value > limit,
            Self::AtLeast => value >= limit,
            Self::Below => value < limit,
            Self::Deviation(target) => (value - target).abs() > limit,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State { New, Shadow, Raised, Held, Resolved, Recurred, Muted, Rejected }

#[derive(Debug, PartialEq, Serialize)]
pub(crate) struct Signal {
    /// The fingerprint doubles as the stable record ID.
    pub fingerprint: String,
    pub project: String,
    pub detector: String,
    pub subject_kind: String,
    pub subject_id: String,
    pub metric: String,
    pub evidence: Vec<Evidence>,
    pub measure: Measure,
    pub scores: Scores,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(super) score_raises: Vec<super::scoring::Raise>,
    pub(super) impact_basis: Assessment,
    pub(super) charter_breach: bool,
    pub(super) charter_never: Option<String>,
    /// The score a checked round's critical escalation raised, while the evidence it judged stands (AC-213).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) escalated: Option<super::escalations::Score>,
    /// `runaway_run`'s raise while its evidence stood; other measured raises are in `score_raises` (AC-213).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) raised: Option<super::runaway::Raised>,
    pub level: u8,
    /// `level`'s word for a human (AC-213).
    pub level_word: &'static str,
    pub response: &'static str,
    pub first_seen: i64,
    pub last_seen: i64,
    pub count: i64,
    pub state: State,
}

/// `at`, or one second past `rule`'s last evaluation: an evaluation recorded twice in one second must still
/// advance the detector's clock, or the second is skipped (AC-212).
pub(super) fn after_last(tx: &Transaction, project: &str, rule: Rule, at: i64) -> Result<i64, String> {
    let last = tx.query_row("SELECT evaluated_at FROM supervisor_evaluations WHERE project = ?1 AND detector = ?2",
        (project, rule.id()), |r| r.get::<_, i64>(0)).optional().map_err(sql)?;
    Ok(last.map_or(at, |last| at.max(last + 1)))
}

fn fingerprint(project: &str, detector: &str, (kind, id, metric): (&str, &str, &str)) -> String {
    let mut hash = Sha256::new();
    for field in [project, detector, kind, id, metric] {
        hash.update((field.len() as u64).to_be_bytes());
        hash.update(field.as_bytes());
    }
    crate::auth::crypto::hex(&hash.finalize())
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct RecordedScores {
    #[serde(flatten)]
    pub scores: Scores,
    #[serde(default)]
    pub impact_basis: Assessment,
    #[serde(default)]
    pub charter_breach: bool,
    /// The owner's never line whose checked fact set `charter_breach` (AC-213).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charter_never: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raised: Option<super::runaway::Raised>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub score_raises: Vec<super::scoring::Raise>,
}

struct PreparedFinding<'a> {
    key: String,
    found: &'a Finding,
    evidence: String,
    measure: String,
    scores: String,
}

pub(super) const ACTIVE: &str = "state IN ('new', 'shadow', 'raised', 'recurred')";

/// AC-211: a repeat is the condition back after it resolved, or, for a counted reading, an evidence row the signal
/// did not hold (`fresh`). A counted reading's rows are its events; other readings' rows are inputs to a level or a
/// window total, so a persisting condition only moves last seen. `self.round_failed` counts every call (`diagnostic`).
fn repeated_count(fresh: &str) -> String {
    format!("count + (state = 'resolved' OR {fresh})")
}

/// Whether `evidence` (`encoded`) holds a row the stored signal `key` does not. AC-217: one lookup that returns the
/// stored rows only when they differ, and one pass over each side, so a counted signal with thousands of rows costs
/// the write turn at most a parse, never a scan of its rows per row.
fn fresh_rows(tx: &Transaction, key: &str, encoded: &str, evidence: &[Evidence]) -> Result<bool, String> {
    let held: Option<Vec<Evidence>> = tx.prepare_cached("SELECT CASE WHEN evidence = ?2 THEN NULL ELSE evidence END
        FROM supervisor_signals WHERE fingerprint = ?1").and_then(|mut q| q.query_row((key, encoded), |r|
            r.get_ref(0)?.as_str_or_null()?.map(|_| decode(r, 0)).transpose()).optional())
        .map_err(sql)?.flatten();
    let Some(held) = held else { return Ok(false) };
    let held: std::collections::BTreeSet<_> = held.iter().collect();
    Ok(evidence.iter().any(|row| !held.contains(row)))
}

struct PreparedRule<'a> {
    checked: &'a super::Checked,
    findings: Vec<PreparedFinding<'a>>,
    keys: String,
    complete_metrics: String,
    measured: String,
}

pub(super) struct Prepared<'a> {
    evaluation: &'a Evaluation,
    batches: Vec<PreparedRule<'a>>,
}

pub(super) fn record(store: &Store, evaluation: &Evaluation) -> Result<(), String> {
    let prepared = prepare(evaluation)?;
    store.with(|tx| {
        let seen = super::spend::accounts::Seen::read(tx, evaluation)?;
        prepared.write(tx, false)?;
        seen.withdraw(tx, &evaluation.project, evaluation.at)
    })
}

pub(super) fn prepare(evaluation: &Evaluation) -> Result<Prepared<'_>, String> {
    let mut batches = Vec::new();
    for detector in &evaluation.detectors {
        let complete = detector.unavailable.is_empty();
        if !complete && detector.complete_metrics.is_empty() && detector.findings.is_empty() {
            continue;
        }
        let rule = detector.rule.id();
        let findings: Vec<_> = detector.findings.iter().map(|found| {
            Ok::<_, String>(PreparedFinding {
                key: fingerprint(&evaluation.project, rule, found.key()), found,
                evidence: encode(&found.evidence)?, measure: encode(&found.measure)?,
                scores: encode(&RecordedScores { scores: found.scores, impact_basis: found.assessment.clone(),
                    charter_breach: found.charter_breach(), charter_never: found.charter_never.clone(),
                    raised: found.raised.clone(), score_raises: found.score_raises.clone() })?,
            })
        }).collect::<Result<_, _>>()?;
        let keys = encode(&findings.iter().map(|f| &f.key).collect::<Vec<_>>())?;
        let measured = detector.measured.as_deref().unwrap_or_default().iter()
            .map(|(kind, id, metric)| fingerprint(&evaluation.project, rule, (kind, id, metric))).collect::<Vec<_>>();
        batches.push(PreparedRule { checked: detector, findings, keys,
            complete_metrics: encode(&detector.complete_metrics)?, measured: encode(&measured)? });
    }
    Ok(Prepared { evaluation, batches })
}

impl Prepared<'_> {
    pub(super) fn write(self, tx: &Transaction, seed_attachment: bool) -> Result<(), String> {
        let Self { evaluation, batches } = self;
        // A task transition or migration can resolve the signal before this pass.
        for rule in rows(tx, "SELECT DISTINCT s.detector FROM supervisor_incident_signals m
            JOIN supervisor_signals s USING(fingerprint) JOIN supervisor_operational_rules op USING(detector)
            WHERE s.project=?1 AND s.state='resolved'", [&evaluation.project], |r| r.get::<_,String>(0))? {
            incidents::clear_resolved(tx,&evaluation.project,super::Rule::named(&rule)?,evaluation.at)?;
        }
        let mut upsert = tx.prepare_cached(&format!("INSERT INTO supervisor_signals
            (fingerprint, project, detector, subject_kind, subject_id, metric, evidence, measure, scores, first_seen, last_seen, count, state)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, 1, ?11)
            ON CONFLICT (fingerprint) DO UPDATE SET evidence = excluded.evidence, measure = excluded.measure,
            scores = excluded.scores, last_seen = excluded.last_seen, count = {},
            state = CASE
                WHEN state = 'muted' AND EXISTS (SELECT 1 FROM supervisor_incident_rulings r
                    WHERE r.fingerprint = supervisor_signals.fingerprint AND r.evidence = supervisor_signals.evidence
                      AND r.evidence <> excluded.evidence) THEN excluded.state
                WHEN state IN ('held', 'muted', 'rejected') THEN state
                WHEN excluded.state = 'shadow' THEN 'shadow'
                WHEN state = 'shadow' THEN 'new'
                WHEN state = 'resolved' THEN 'recurred'
                ELSE state END RETURNING state NOT IN ('muted', 'rejected')", repeated_count("?12"))).map_err(sql)?;
        for PreparedRule { checked, findings, keys, complete_metrics, measured } in batches {
            let rule = checked.rule.id();
            let advanced = tx.execute("INSERT INTO supervisor_evaluations VALUES (?1, ?2, ?3)
                ON CONFLICT (project, detector) DO UPDATE SET evaluated_at = excluded.evaluated_at
                WHERE excluded.evaluated_at > supervisor_evaluations.evaluated_at", (&evaluation.project, rule, evaluation.at)).map_err(sql)?;
            if advanced == 0 {
                continue;
            }
            let complete = checked.unavailable.is_empty() && checked.measured.is_none();
            let fired: std::collections::HashSet<_> = findings.iter().map(|f| f.found.key()).collect();
            let known = rows(tx, "SELECT y.fingerprint, y.threshold, s.subject_kind, s.subject_id, s.metric, y.clear_at, y.clear_seen
                FROM supervisor_problem_signals y JOIN supervisor_signals s USING (fingerprint)
                WHERE s.project = ?1 AND s.detector = ?2", (&evaluation.project, rule),
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?, (r.get::<_, String>(2)?, r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?), r.get::<_, Option<i64>>(5)?, r.get::<_, Option<i64>>(6)?)))?;
            for (key, threshold, mut subject, previous, sampled) in known {
                // Existing churn yardsticks follow actual start/stop pairs.
                if checked.rule == Rule::PriorityChurn && matches!(subject.2.as_str(), "owner_starts" | "owner_stops") {
                    subject.2 = "owner_stopped_runs".into();
                }
                let clear = checked.mode == Mode::Live && !fired.contains(&(subject.0.as_str(), subject.1.as_str(), subject.2.as_str())) &&
                    match checked.observations.get(&subject) {
                        Some(reading) => reading.is_some_and(|(value, compare)| !compare.fires(value, threshold)),
                        None => complete || checked.complete_metrics.iter().any(|m| *m == subject.2),
                    };
                let since = clear.then(|| previous.filter(|_| sampled.is_some_and(|t| evaluation.at - t <= super::register::FRESH_EVIDENCE))
                    .unwrap_or(evaluation.at));
                tx.execute("UPDATE supervisor_problem_signals SET clear_at = ?2, clear_seen = ?3
                    WHERE fingerprint = ?1 AND (clear_at, clear_seen) IS NOT (?2, ?3)",
                    (&key, since, clear.then_some(evaluation.at))).map_err(sql)?;
            }
            let mut ruling = tx.prepare_cached("SELECT EXISTS (SELECT 1 FROM supervisor_incident_rulings
                WHERE fingerprint = ?1 AND evidence = ?2)").map_err(sql)?;
            // AC-236: a level reading's rows are its latest sample, never new evidence, so an owner's Accept takes them
            // as they come, until `register::advance` lets its window's clear stretch expire the ruling's rows.
            let mut follow = tx.prepare_cached("UPDATE supervisor_problem_signals AS y SET ruling_evidence = ?2
                WHERE fingerprint = ?1 AND ruling_evidence IS NOT NULL AND ruling_evidence IS NOT ?2
                  AND EXISTS (SELECT 1 FROM supervisor_problems p WHERE p.id = y.problem AND p.state = 'accepted')").map_err(sql)?;
            let mut closed = tx.prepare_cached("SELECT EXISTS (
                    SELECT 1 FROM tasks JOIN supervisor_operational_rules op ON op.detector=?3
                    WHERE (id=?1 OR slug=?1) AND project=?2
                      AND (archived_at IS NOT NULL OR status='DONE' OR (status='FAILED' AND op.retire_failed)))").map_err(sql)?;
            for row in findings {
                // AC-302. The task can close between the measurement snapshot and this write.
                if row.found.subject_kind == "task" && closed.query_row(
                    (&row.found.subject_id, &evaluation.project,rule), |r| r.get::<_,bool>(0)).map_err(sql)? {
                    continue;
                }
                let ruled: bool = ruling.query_row((&row.key, &row.evidence), |r| r.get(0)).map_err(sql)?;
                if ruled { continue; }
                let counted = matches!(row.found.source, Source::Count(_));
                let fresh = counted && fresh_rows(tx, &row.key, &row.evidence, &row.found.evidence)?;
                if !counted {
                    follow.execute((&row.key, &row.evidence)).map_err(sql)?;
                }
                let accepted: bool = upsert.query_row(params![row.key, evaluation.project, rule, row.found.subject_kind,
                    row.found.subject_id, row.found.metric, row.evidence, row.measure, row.scores, evaluation.at,
                    if checked.mode == Mode::Shadow { "shadow" } else { "new" }, fresh],
                    |r| r.get(0)).map_err(sql)?;
                if checked.mode == Mode::Live && accepted {
                    incidents::observe(tx, incidents::Observation {
                        project: &evaluation.project, rule: checked.rule, fingerprint: &row.key,
                        finding: row.found, evidence: &row.evidence, at: evaluation.at,
                    })?;
                }
                if seed_attachment && checked.mode == Mode::Live && row.found.scores.impact >= 2 {
                    tx.execute("INSERT OR IGNORE INTO supervisor_attach_seeds (fingerprint, seeded_at)
                        VALUES (?1, ?2)", (&row.key, evaluation.at)).map_err(sql)?;
                }
            }
            let resolved = tx.execute(&format!("UPDATE supervisor_signals SET state = 'resolved'
                WHERE project = ?1 AND detector = ?2 AND ({ACTIVE} OR (state = 'muted' AND EXISTS (
                    SELECT 1 FROM supervisor_incident_rulings r
                    WHERE r.fingerprint = supervisor_signals.fingerprint AND r.evidence = supervisor_signals.evidence)))
                AND fingerprint NOT IN (SELECT value FROM json_each(?3))
                AND (?4 OR metric IN (SELECT value FROM json_each(?5)) OR fingerprint IN (SELECT value FROM json_each(?6)))"),
                (&evaluation.project, rule, keys, checked.unavailable.is_empty() && checked.measured.is_none(),
                    complete_metrics, measured)).map_err(sql)?;
            if resolved != 0 {
                incidents::clear_resolved(tx, &evaluation.project, checked.rule, evaluation.at)?;
            }
        }
        Ok(())
    }
}

pub(super) fn resolve_rule(tx: &Transaction, project: &str, rule: super::Rule, at: i64) -> Result<(), String> {
    let resolved = tx.execute(&format!("UPDATE supervisor_signals SET state = 'resolved'
        WHERE project = ?1 AND detector = ?2 AND {ACTIVE}"), (project, rule.id())).map_err(sql)?;
    if resolved != 0 {
        incidents::clear_resolved(tx, project, rule, at)?;
    }
    Ok(())
}

pub(super) fn encode(value: &impl Serialize) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| format!("Could not encode Supervisor signal: {e}"))
}

pub(super) fn decode<T: serde::de::DeserializeOwned>(row: &rusqlite::Row<'_>, col: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&row.get::<_, String>(col)?)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, Box::new(e)))
}

const COLUMNS: &str = "fingerprint, detector, subject_kind, subject_id, metric, evidence, measure, scores,
    first_seen, last_seen, count, json_quote(state), (SELECT e.score FROM supervisor_escalations e
        WHERE e.fingerprint = supervisor_signals.fingerprint AND e.evidence = supervisor_signals.evidence)";

fn read(project: &str, r: &rusqlite::Row<'_>) -> rusqlite::Result<Signal> {
    let RecordedScores { scores, impact_basis, charter_breach, charter_never, raised, score_raises } = decode(r, 7)?;
    let escalated = r.get::<_, Option<String>>(12)?.as_deref().and_then(super::escalations::Score::read);
    let effective = escalated.map_or(scores, |score| score.raise(scores));
    let level = effective.level();
    let count = r.get(10)?;
    Ok(Signal {
        fingerprint: r.get(0)?, project: project.into(), detector: r.get(1)?, subject_kind: r.get(2)?,
        subject_id: r.get(3)?, metric: r.get(4)?, evidence: decode(r, 5)?, measure: decode(r, 6)?,
        scores, impact_basis, charter_breach, charter_never, escalated, raised, score_raises, level,
        level_word: super::impact::level_word(level), response: effective.response(count > 1),
        first_seen: r.get(8)?, last_seen: r.get(9)?, count, state: decode(r, 11)?,
    })
}

pub(super) fn list(tx: &Transaction, project: &str) -> Result<Vec<Signal>, String> {
    rows(tx, &format!("SELECT {COLUMNS} FROM supervisor_signals WHERE project = ?1
        ORDER BY detector, subject_kind, subject_id, metric"), [project], |r| read(project, r))
}

pub(super) fn page(tx: &Transaction, project: &str, after: Option<&str>, limit: usize) -> Result<Vec<Signal>, String> {
    rows(tx, &format!("SELECT {COLUMNS} FROM supervisor_signals WHERE project = ?1
        AND (?2 IS NULL OR (first_seen, fingerprint) < (
            SELECT first_seen, fingerprint FROM supervisor_signals WHERE fingerprint = ?2 AND project = ?1
        )) ORDER BY first_seen DESC, fingerprint DESC LIMIT ?3"),
        (project, after, limit as i64), |r| read(project, r))
}


pub(super) fn get(tx: &Transaction, project: &str, key: &str) -> Result<Signal, String> {
    tx.query_row(&format!("SELECT {COLUMNS} FROM supervisor_signals WHERE project = ?1 AND fingerprint = ?2"),
        (project, key), |r| read(project, r)).optional().map_err(sql)?.ok_or("No such signal in this project.".into())
}


/// A point event is retained by case and never resolves unrelated failures. Each call is an event of its own
/// (a refused finding, or a round's one failure) citing the same round row, so every call is a repeat (AC-235);
/// its value must change per event, since an unchanged reading writes nothing.
pub(super) fn round_failed(tx: &Transaction, project: &str, id: &str, metric: &str, value: f64, at: i64) -> Result<(), String> {
    diagnostic(tx, project, "self.round_failed", ("round", id, metric),
        &[Evidence::SupervisorRounds(id.into())], (value, 0.), at)
}

/// Round `id` of `project` ended: its failures are events of that round, kept on its row (failure, refused), so none
/// stays raised after it (AC-237).
pub(super) fn round_ended(tx: &Transaction, project: &str, id: &str) -> Result<(), String> {
    tx.execute("UPDATE supervisor_signals SET state = 'resolved' WHERE project = ?1 AND detector = 'self.round_failed'
        AND subject_kind = 'round' AND subject_id = ?2 AND state <> 'resolved'", (project, id)).map(drop).map_err(sql)
}

/// A code-owned diagnostic carries typed evidence and a fixed metric.
pub(super) fn diagnostic(tx: &Transaction, project: &str, detector: &str, subject: (&str, &str, &str),
    evidence: &[Evidence], (value, threshold): (f64, f64), at: i64) -> Result<(), String> {
    let (kind, id, metric) = subject;
    let key = fingerprint(project, detector, subject);
    let rows = evidence;
    let evidence = encode(&rows)?;
    let fresh = detector == "self.round_failed" || fresh_rows(tx, &key, &evidence, rows)?;
    let measure = encode(&Measure { value, baseline: 0., threshold, window_start: at, window_end: at })?;
    let scores = encode(&RecordedScores { scores: Scores { impact: 1, ..Scores::default() }, ..RecordedScores::default() })?;
    tx.execute(&format!("INSERT INTO supervisor_signals (fingerprint, project, detector, subject_kind, subject_id,
        metric, evidence, measure, scores, first_seen, last_seen, count, state)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, 1, 'raised')
        ON CONFLICT (fingerprint) DO UPDATE SET measure = excluded.measure, evidence = excluded.evidence,
            last_seen = excluded.last_seen, count = {}, state = 'raised'
        WHERE (state, evidence, json_extract(measure, '$.value'), json_extract(measure, '$.threshold'))
            IS NOT (excluded.state, excluded.evidence, ?11, ?12)", repeated_count("?13")),
        params![key, project, detector, kind, id, metric, evidence, measure, scores, at, value, threshold, fresh]).map_err(sql)?;
    Ok(())
}
