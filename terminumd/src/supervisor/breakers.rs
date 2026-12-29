// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-247: quarantine only the detector and response that made the wrong decisions.

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};

use crate::tasks::ops::{rows, sql};
use super::{Detector, Mode, Rule, Signal, Threshold, flow, holds, outcomes, replay, settings, signals, taken};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
struct Config {
    mode: Mode,
    window_days: u16,
    threshold: Threshold,
    allocation: std::collections::BTreeMap<String, f64>,
    muted: bool,
}

impl Config {
    fn of(d: &Detector, muted: bool) -> Self {
        Self { mode: d.mode, window_days: d.window_days, threshold: d.threshold, allocation: d.allocation.clone(), muted }
    }
}

const OPEN: &str = "SELECT id FROM supervisor_breakers WHERE project = ?1 AND detector = ?2 AND response = ?3 AND closed_at IS NULL";

pub(super) fn open_id(tx: &Transaction, project: &str, detector: &str, response: &str) -> Result<Option<i64>, String> {
    tx.query_row(OPEN, (project, detector, response), |r| r.get(0)).optional().map_err(sql)
}

pub(super) fn wrong(tx: &Transaction, project: &str, action: &outcomes::Action, alert: bool, at: i64) -> Result<(), String> {
    if action.response.is_empty() { return Ok(()); }
    if open_id(tx, project, &action.detector, &action.response)?.is_some() { return Ok(()); }
    let cutoff: i64 = tx.query_row("SELECT coalesce(max(reset_after_action), 0) FROM supervisor_breakers
        WHERE project = ?1 AND detector = ?2 AND response = ?3",
        (project, &action.detector, &action.response), |r| r.get(0)).map_err(sql)?;
    if !alert && action.id <= cutoff { return Ok(()); }
    if !alert {
        let wrong: i64 = tx.query_row("SELECT count(*) FROM (
            SELECT a.id FROM supervisor_actions a WHERE a.project = ?1 AND a.detector = ?2 AND a.response = ?3
              AND a.id > ?4 AND EXISTS (SELECT 1 FROM supervisor_outcomes o WHERE o.action = a.id AND o.verdict = 'wrong')
            LIMIT 2)", (project, &action.detector, &action.response, cutoff), |r| r.get(0)).map_err(sql)?;
        if wrong < 2 { return Ok(()); }
    }
    let config = Rule::named(&action.detector).ok().map(|rule| {
        let saved = settings::read(tx, project)?.settings;
        Ok::<_, String>(Config::of(&saved.detector(rule), saved.muted(rule, at)))
    }).transpose()?;
    tx.execute("INSERT INTO supervisor_breakers (project, detector, response, opened_at, opened_by, config)
        VALUES (?1,?2,?3,?4,?5,?6)", (project, &action.detector, &action.response, at, action.id, signals::encode(&config)?))
        .map(drop).map_err(sql)
}

/// What an agent hears that asked for an action of a rule whose breaker is open (AC-247).
pub(crate) const NOT_DONE: &str = "Not done: this check may not act by itself now. What it would have done is on the Supervisor screen for the owner; do not try it again.";

/// What a rule would do by itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Wanted { Hold(holds::Kind), Run, Promote, ResumeRun, Alert }

impl Wanted {
    pub(super) const ALL: [Self; 8] = [Self::Hold(holds::Kind::StopRun), Self::Hold(holds::Kind::PauseDispatch), Self::Hold(holds::Kind::PauseIntegration),
        Self::Hold(holds::Kind::TakeOut), Self::Run, Self::Promote, Self::ResumeRun, Self::Alert];

    fn name(self) -> &'static str {
        match self {
            Self::Hold(kind) => kind.name(), Self::Run => "run", Self::Promote => "promote", Self::ResumeRun => "resume_run", Self::Alert => "alert",
        }
    }
}

/// Whether `wanted` on `target`, which the rule behind `s` would do, is not done: its breaker is open. It is then a
/// decision taken (AC-240), listed once for the breaker, the signal, the action and the target. `reason`: a round's words.
pub(super) fn divert(tx: &Transaction, s: &Signal, wanted: Wanted, target: &str, reason: &str, at: i64) -> Result<bool, String> {
    divert_rule(tx, s, s.response, wanted, target, reason, at)
}

pub(super) fn divert_rule(tx: &Transaction, s: &Signal, response: &str, wanted: Wanted, target: &str, reason: &str, at: i64) -> Result<bool, String> {
    let Some(breaker) = open_id(tx, &s.project, &s.detector, response)? else { return Ok(false) };
    let source = format!("{breaker}:{}:{}:{target}", wanted.name(), s.fingerprint);
    taken::put(tx, &s.project, taken::Kind::Paused, &source, &card(tx, s, breaker, wanted, target, reason, at)?, at)?;
    Ok(true)
}

/// The parts of the source an entry is kept by: the breaker, the action, the signal, its target.
pub(super) fn parts(source: &str) -> Result<(i64, Wanted, &str, &str), String> {
    const UNREADABLE: &str = "This paused action's record is unreadable.";
    let mut parts = source.splitn(4, ':');
    let mut part = || parts.next().ok_or(UNREADABLE);
    let (breaker, name) = (part()?.parse().map_err(|_| UNREADABLE)?, part()?);
    Ok((breaker, Wanted::ALL.into_iter().find(|wanted| wanted.name() == name).ok_or(UNREADABLE)?, part()?, part()?))
}

pub(super) fn is_open(tx: &Transaction, project: &str, id: i64) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_breakers WHERE project = ?1 AND id = ?2 AND closed_at IS NULL)",
        (project, id), |r| r.get(0)).map_err(sql)
}

pub(super) fn card(tx: &Transaction, s: &Signal, breaker: i64, wanted: Wanted, target: &str, reason: &str, at: i64) -> Result<taken::Card, String> {
    let subject = if target.is_empty() && s.subject_kind == "task" { &s.subject_id } else { target };
    let task = super::problem_text::board_id(tx, &s.project, subject)?;
    let marked: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_breakers b JOIN supervisor_actions a ON a.id = b.opened_by
        JOIN supervisor_outcomes o ON o.action = a.id AND o.days = 0 AND o.verdict = 'wrong' WHERE b.id = ?1 AND a.kind = 'alert')", [breaker], |r| r.get(0)).map_err(sql)?;
    Ok(taken::words::not_done(&s.project, &taken::words::NotDone { wanted, task: task.as_deref(), rule: Rule::named(&s.detector).ok(), breaker, marked, reason, value: s.measure.value, limit: s.measure.threshold,
        found: super::problem_text::signal_link(&s.project, &s.fingerprint) }, at))
}

#[derive(Debug, Serialize)]
pub(super) struct Open {
    id: i64,
    detector: String,
    response: String,
    opened_at: i64,
    /// The rule by what it watches.
    check: Option<String>,
}

pub(super) fn list(tx: &Transaction, project: &str) -> Result<Vec<Open>, String> {
    rows(tx, "SELECT id, detector, response, opened_at FROM supervisor_breakers
        WHERE project = ?1 AND closed_at IS NULL ORDER BY id DESC", [project], |r|
        Ok(Open { id: r.get(0)?, check: Rule::named(&r.get::<_, String>(1)?).ok().map(Rule::check), detector: r.get(1)?, response: r.get(2)?, opened_at: r.get(3)? }))
}

#[derive(Deserialize, Serialize)]
pub(super) struct Review {
    pub revision: i64,
    before: Config,
    after: Config,
    first: i64,
    as_of: i64,
    before_firings: usize,
    after_firings: usize,
}

pub(super) fn review(tx: &Transaction, project: &str, id: i64, at: i64) -> Result<Review, String> {
    let (name, old) = tx.query_row("SELECT detector, config FROM supervisor_breakers
        WHERE project = ?1 AND id = ?2 AND closed_at IS NULL", (project, id),
        |r| Ok((r.get::<_, String>(0)?, signals::decode::<Option<Config>>(r, 1)?)))
        .optional().map_err(sql)?.ok_or("That rule's breaker is no longer open.")?;
    let rule = Rule::named(&name)?;
    let before = old.ok_or("The previous rule configuration is unavailable.")?;
    let saved = settings::read(tx, project)?;
    let current = saved.settings.detector(rule);
    let after = Config::of(&current, saved.settings.muted(rule, at));
    if after.mode != Mode::Live || after.muted {
        return Err("Set this detector to Live and clear its mute before reviewing its replay.".into());
    }
    if (before.window_days, before.threshold, &before.allocation) == (after.window_days, after.threshold, &after.allocation) {
        return Err("Change this detector's measurement settings before reviewing its replay.".into());
    }
    if !rule.has_historical_query() { return Err("The detector has no retained historical replay.".into()); }
    let (first, _) = flow::history_bounds(tx, project, at)?;
    let as_of = at;
    if first <= 0 || as_of - first < 2 * super::WEEK {
        return Err("There is not enough retained history to replay this rule.".into());
    }
    let mut previous = current.clone();
    previous.mode = Mode::Live;
    previous.window_days = before.window_days;
    previous.threshold = before.threshold;
    previous.allocation.clone_from(&before.allocation);
    let (before_firings, after_firings) = replay::compare_rule(tx, project, first, as_of, [&previous, &current])?;
    Ok(Review { revision: saved.revision, before, after, first, as_of, before_firings, after_firings })
}

pub(super) fn save_review(tx: &Transaction, project: &str, id: i64, review: &Review) -> Result<String, String> {
    if !is_open(tx, project, id)? || settings::revision(tx, project)? != review.revision {
        return Err("The breaker or its settings changed. Review the replay again.".into());
    }
    let text = signals::encode(review)?;
    tx.execute("INSERT INTO supervisor_breaker_reviews VALUES (?1,?2,?3)
        ON CONFLICT (breaker) DO UPDATE SET revision = excluded.revision, review = excluded.review",
        (id, review.revision, &text)).map_err(sql)?;
    Ok(proof(id, &text))
}

/// Called only by the signed-in owner route, with proof from the displayed review card.
pub(super) fn restore(tx: &Transaction, project: &str, id: i64, key: &str, at: i64) -> Result<(), String> {
    let (revision, raw, detector) = tx.query_row("SELECT r.revision, r.review, b.detector
        FROM supervisor_breaker_reviews r JOIN supervisor_breakers b ON b.id = r.breaker
        WHERE b.project = ?1 AND b.id = ?2 AND b.closed_at IS NULL", (project, id),
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
        .optional().map_err(sql)?.ok_or("Review this open breaker's replay before restoring autonomy.")?;
    let saved = settings::read(tx, project)?;
    let review: Review = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let rule = Rule::named(&detector)?;
    let current = Config::of(&saved.settings.detector(rule), saved.settings.muted(rule, at));
    if saved.revision != revision || current != review.after || proof(id, &raw) != key {
        return Err("The breaker or its settings changed. Review the replay again.".into());
    }
    tx.execute("UPDATE supervisor_breakers SET closed_at = ?3,
        reset_after_action = (SELECT coalesce(max(id),0) FROM supervisor_actions WHERE project = ?1)
        WHERE project = ?1 AND id = ?2 AND closed_at IS NULL", (project, id, at)).map(drop).map_err(sql)
}

fn proof(breaker: i64, review: &str) -> String {
    crate::auth::crypto::sha256_hex(format!("{breaker}
{review}").as_bytes())
}
