// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-253 and AC-254: the proposed diff cannot grant its own authority.

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::tasks::{ops::{rows, sql}, store::HUMAN};

use super::{DAY, Detector, Mode, Rule, Threshold, config_engine::{self, EngineRequirement}, config_replay::{self, Receipt}, rounds, settings::{self, Mute, RuleSettings, Saved, Settings}, signals,
    taken::{self, Done, words::{self, Proposed}}};

#[path = "config_listed.rs"]
mod listed;
pub(super) use listed::once;

pub(crate) const PREVIEW: &str = "replay_config_change";
pub(crate) const PROPOSE: &str = "propose_config_change";
const MAX_MUTE: i64 = 14 * DAY;
const STALE: &str = "Supervisor settings changed. Replay the configuration change again.";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proposal {
    detector: String,
    action: Change,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
enum Change {
    Tune { threshold: Option<Threshold>, window_days: Option<u16> },
    Enable,
    Promote,
    Mute { mode: Quiet, reason: String, until: i64 },
    Remove,
    OwnerReview { target: OwnerTarget },
    Engine {
        requirement: EngineRequirement,
        /// What is missing, in the round's words for the owner (AC-240); a request kept by an older terminum has none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        what: Option<String>,
    },
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Quiet { Off, Shadow, Digest }

impl From<Quiet> for Mode {
    fn from(mode: Quiet) -> Self {
        match mode { Quiet::Off => Self::Off, Quiet::Shadow => Self::Shadow, Quiet::Digest => Self::Digest }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum OwnerTarget { Page, Charter, SurfaceMap }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Submission {
    change: Proposal,
    replay: Receipt,
}

enum Class { Tune, Extend, Owner, Engine(EngineRequirement) }

impl Class {
    fn label(&self) -> &'static str {
        match self { Self::Tune => "tune", Self::Extend => "extend", Self::Owner => "owner", Self::Engine(_) => "engine" }
    }
}

pub(super) fn rule(name: &str) -> Result<Rule, String> {
    let rule = Rule::named(name)?;
    if !rule.configurable() || rule.id() != name {
        return Err("Choose a configurable Supervisor detector ID.".into());
    }
    Ok(rule)
}

fn near(value: f64, anchor: f64, fraction: f64) -> bool {
    (value - anchor).abs() <= anchor * fraction
}

fn in_band(rule: Rule, before: &super::Detector, after: &super::Detector, band: f64) -> bool {
    let default = super::Detector::for_rule(rule);
    let threshold = if before.threshold == after.threshold { true } else {
        match (default.threshold, after.threshold) {
            (Threshold::Absolute(a), Threshold::Absolute(b)) |
            (Threshold::Change { by: a }, Threshold::Change { by: b }) => near(b, a, band),
            (Threshold::Baseline { percentile: a, floor: x }, Threshold::Baseline { percentile: b, floor: y }) =>
                near(f64::from(b), f64::from(a), band) && near(y, x, band),
            _ => false,
        }
    };
    threshold && (before.window_days == after.window_days
        || near(f64::from(after.window_days), f64::from(default.window_days), band))
}

struct Prepared {
    rule: Rule,
    before: Option<RuleSettings>,
    next: Option<RuleSettings>,
    class: Class,
    receipt: Receipt,
    revision: i64,
}

fn prepare(tx: &Transaction, project: &str, author: &str, change: &Proposal, as_of: i64, at: i64) -> Result<Prepared, String> {
    let rule = rule(&change.detector)?;
    let mut saved = settings::read(tx, project)?;
    let before = saved.settings.detectors.get(rule.id()).cloned();
    let mut next = before.clone().unwrap_or_default();
    let previous_detector = saved.settings.detector(rule);
    let class = match &change.action {
        Change::Tune { threshold, window_days } => {
            if previous_detector.mode == Mode::Off { return Err("Enable the detector in shadow before tuning it.".into()); }
            if threshold.is_none_or(|t| t == previous_detector.threshold) &&
                window_days.is_none_or(|days| days == previous_detector.window_days)
            {
                return Err("Change the detector threshold or window.".into());
            }
            if let Some(threshold) = threshold { next.threshold = Some(*threshold); }
            if window_days.is_some() && !rule.windowed() { return Err("This detector reads the present state alone: its window changes nothing.".into()); }
            if let Some(days) = window_days { next.window_days = Some(*days); }
            Class::Tune
        }
        Change::Promote => return Err("Only the owner's Make live key makes a shadow detector live.".into()),
        Change::Enable => {
            if previous_detector.mode != Mode::Off { return Err("Only an off detector can start a new shadow trial.".into()); }
            next.mode = Some(Mode::Shadow);
            next.owner_live = false;
            next.mute = None;
            Class::Extend
        }
        Change::Mute { mode, reason, until } => {
            if reason.is_empty() || reason.len() > 1000 || *until <= at || *until > at.saturating_add(365 * DAY) {
                return Err("Give the mute a reason and an end time in the next year.".into());
            }
            if previous_detector.mode != Mode::Live {
                return Err("Only a live detector can have its delivery muted.".into());
            }
            let renewal = next.mute.as_ref().is_some_and(|mute| mute.until > at - MAX_MUTE);
            next.mute = Some(Mute { reason: reason.clone(), until: *until, owner: Some(author.into()), mode: Some((*mode).into()) });
            if renewal || *until - as_of > MAX_MUTE {
                Class::Owner
            } else {
                Class::Tune
            }
        }
        Change::Remove => {
            if previous_detector.mode == Mode::Off { return Err("That detector is already off.".into()); }
            next.mode = Some(Mode::Off);
            next.owner_live = false;
            next.mute = None;
            Class::Owner
        }
        Change::OwnerReview { .. } => Class::Owner,
        Change::Engine { requirement, .. } => Class::Engine(*requirement),
    };
    let next = match change.action {
        Change::OwnerReview { .. } | Change::Engine { .. } => before.clone(),
        _ => Some(next),
    };
    if let Some(config) = &next {
        saved.settings.detectors.insert(rule.id().into(), config.clone());
    }
    let mut next_detector = saved.settings.detector(rule);
    if matches!(change.action, Change::Mute { mode: Quiet::Off, .. }) { next_detector.mode = Mode::Off; }
    if !next_detector.valid() { return Err("Invalid Supervisor threshold or measurement window.".into()); }
    let receipt = config_replay::run(tx, project, as_of, saved.revision, change, &previous_detector, &next_detector)?;

    let class = match class {
        Class::Tune | Class::Extend if open_breaker(tx, project, rule)? ||
            super::config_lifecycle::protected(tx, project, rule, &saved.settings)? || receipt.quiets() ||
            matches!(change.action, Change::Mute { mode: Quiet::Off, .. }) ||
            (matches!(change.action, Change::Tune { .. }) && paces_by_samples(rule)) ||
            (!receipt.measured() && matches!(change.action, Change::Mute { .. })) ||
            !in_band(rule, &previous_detector, &next_detector, saved.settings.threshold_band()) => Class::Owner,
        class => class,
    };
    Ok(Prepared { rule, before, next, class, receipt, revision: saved.revision })
}

fn paces_by_samples(rule: Rule) -> bool {
    matches!(rule, Rule::QueueGrowth | Rule::LimitNear | Rule::StalePlan | Rule::Loop | Rule::Subagents)
}

fn normalized(mut proposal: Proposal) -> Proposal {
    if let Change::Mute { reason: words, .. } | Change::Engine { what: Some(words), .. } = &mut proposal.action {
        *words = crate::plans::rules::clean_with(words, false);
    }
    proposal
}

fn open_breaker(tx: &Transaction, project: &str, rule: Rule) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_breakers
        WHERE project = ?1 AND detector = ?2 AND closed_at IS NULL)", (project, rule.id()), |r| r.get(0)).map_err(sql)
}

pub(super) fn preview(tx: &Transaction, project: &str, author: &str, change: Proposal, at: i64) -> Result<Value, String> {
    let change = normalized(change);
    let p = prepare(tx, project, author, &change, at, at)?;
    Ok(json!({"class":p.class.label(),"replay":p.receipt}))
}

pub(super) fn verify(tx: &Transaction, project: &str, author: &str, input: Submission, at: i64) -> Result<Verified, String> {
    let as_of = input.replay.at;
    if as_of < at - DAY || as_of > at {
        return Err("Replay the proposal again. The receipt must be from the last 24 hours.".into());
    }
    let change = normalized(input.change);
    let prepared = prepare(tx, project, author, &change, as_of, at)?;
    if let Change::Engine { what, .. } = &change.action {
        let what = what.as_deref().filter(|what| !what.is_empty()).ok_or("Say in what, in words a newcomer reads, what the check is missing.")?;
        taken::plain::check(&[what])?;
    }
    if prepared.receipt != input.replay {
        return Err("The proposed Supervisor replay does not reproduce. Replay the change again.".into());
    }
    if !prepared.receipt.measured() && !matches!(change.action, Change::Engine { .. } | Change::OwnerReview { .. } | Change::Mute { .. } | Change::Remove | Change::Enable) {
        return Err("This change has no measurable retained replay inputs.".into());
    }
    let generation = rounds::enabled(tx, project)?.ok_or("The Supervisor is disabled.")?;
    Ok(Verified { prepared, change, generation })
}

pub(super) struct Verified {
    prepared: Prepared,
    change: Proposal,
    generation: i64,
}

#[derive(Debug, Serialize)]
pub(super) struct Submitted {
    pub change: i64,
    class: String,
    pub task: Option<String>,
    /// Not made: the owner's to make, on the Supervisor screen (AC-240).
    #[serde(skip_serializing_if = "Option::is_none")]
    decided: Option<&'static str>,
}

const LISTED: &str = "Not made: only the owner makes it. The Supervisor screen lists it with its replay; do not propose it again.";

pub(super) fn submit(tx: &Transaction, project: &str, author: &str, verified: Verified, at: i64) -> Result<Submitted, String> {
    let Verified { prepared: mut p, change, generation } = verified;
    if settings::revision(tx, project)? != p.revision || rounds::enabled(tx, project)? != Some(generation) {
        return Err(STALE.into());
    }
    if settings::level(tx, project)? == settings::Level::Observer {
        return Err("Observer cannot submit Supervisor configuration changes.".into());
    }
    let proposal = signals::encode(&change)?;
    let engine_board = match change.action {
        Change::Engine { .. } => settings::read(tx, project)?.settings.engine_board,
        _ => None,
    };
    if matches!(change.action, Change::Engine { .. })
        && let Some(open) = open_engine_request(tx, project, &proposal, engine_board.as_deref().unwrap_or(project))?
    {
        return Ok(open);
    }
    // listed once, whichever round proposes it; one the settings moved under is listed anew
    if let Some(same) = listed::same_as(tx, project, &change, &p.next)? {
        // with an engine project chosen since, the request goes there
        if engine_board.is_none() && gone(tx, project, same.change, at)?.is_none() { return Ok(Submitted { decided: Some(LISTED), ..same }); }
        taken::replaced(tx, project, taken::Kind::Change, &same.change.to_string())?;
    }
    let n: i64 = tx.query_row("SELECT count(*) FROM supervisor_config_changes WHERE project = ?1 AND author = ?2",
        (project, author), |r| r.get(0)).map_err(sql)?;
    if n >= 8 { return Err("Submit at most eight configuration proposals per round.".into()); }
    if matches!(p.class, Class::Tune | Class::Extend)
        && (open_breaker(tx, project, p.rule)?
            || super::config_lifecycle::protected(tx, project, p.rule, &settings::read(tx, project)?.settings)?)
    {
        p.class = Class::Owner;
    }
    if let Change::Mute { until, .. } = &change.action && *until <= at {
        return Err("This mute already expired. Propose a new end date.".into());
    }
    let class = p.class.label();
    let id: i64 = tx.query_row("INSERT INTO supervisor_config_changes
        (project, detector, class, author, at, generation, revision, proposal, replay, previous, next)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) RETURNING id",
        (project, p.rule.id(), class, author, at, generation, p.revision, proposal,
            signals::encode(&p.receipt)?, signals::encode(&p.before)?, signals::encode(&p.next)?), |r| r.get(0)).map_err(sql)?;
    let mut done = Submitted { change: id, class: class.into(), task: None, decided: None };
    match (p.class, engine_board) {
        (Class::Tune | Class::Extend, _) => {
            let revision = apply(tx, project, p.rule, p.next, p.revision, at)?;
            applied(tx, id, revision, at)?;
        }
        (Class::Engine(requirement), Some(board)) => {
            let what = match &change.action { Change::Engine { what, .. } if board == project => what.as_deref(), _ => None };
            done.task = Some(config_engine::create(tx, &board, p.rule, requirement, what, id, at)?.id);
        }
        (Class::Engine(_) | Class::Owner, _) => {
            let card = card(tx, project, id)?.ok_or(MISSING)?;
            taken::put(tx, project, taken::Kind::Change, &id.to_string(), &card, at)?;
            done.decided = Some(LISTED);
        }
    }
    Ok(done)
}

fn submitted(r: &rusqlite::Row) -> rusqlite::Result<Submitted> {
    Ok(Submitted { change: r.get(0)?, class: r.get(1)?, task: r.get(2)?, decided: None })
}

/// One engine request per detector and kind while its task is open on `board`, where engine requests go now,
/// whichever round or settings revision filed it, in whatever words.
fn open_engine_request(tx: &Transaction, project: &str, proposal: &str, board: &str) -> Result<Option<Submitted>, String> {
    tx.query_row("SELECT c.id, c.class, t.slug FROM supervisor_config_changes c JOIN tasks t ON t.id = c.task
        WHERE c.project = ?1 AND json_remove(c.proposal, '$.action.what') = json_remove(?2, '$.action.what') AND t.project = ?3 AND t.archived_at IS NULL
        AND t.status NOT IN ('DONE', 'FAILED') ORDER BY c.id LIMIT 1", (project, proposal, board),
        submitted).optional().map_err(sql)
}

pub(super) fn apply(tx: &Transaction, project: &str, rule: Rule, next: Option<RuleSettings>, revision: i64, at: i64) -> Result<i64, String> {
    let Saved { mut settings, .. } = settings::read(tx, project)?;
    match next {
        Some(next) => { settings.detectors.insert(rule.id().into(), next); }
        None => { settings.detectors.remove(rule.id()); }
    }
    if settings.muted(rule, at) {
        super::config_lifecycle::quiet_signals(tx, project, rule)?;
    }
    Ok(settings::write_at(tx, project, revision, settings, at)?.revision)
}

pub(super) fn applied(tx: &Transaction, id: i64, revision: i64, at: i64) -> Result<(), String> {
    tx.execute("UPDATE supervisor_config_changes SET applied_at = ?2, applied_revision = ?3, decision = 'applied' WHERE id = ?1",
        (id, at, revision)).map(drop).map_err(sql)
}

struct Record {
    rule: Rule,
    author: String,
    at: i64,
    generation: i64,
    revision: i64,
    proposal: Proposal,
    replay: Receipt,
    previous: Option<RuleSettings>,
    next: Option<RuleSettings>,
}

impl Record {
    /// The check as set before the change and after it.
    fn detectors(&self) -> (Detector, Detector) {
        (set(self.rule, &self.previous), set(self.rule, &self.next))
    }
}

/// The check as `config` sets it, what it leaves out as the catalog has it.
fn set(rule: Rule, config: &Option<RuleSettings>) -> Detector {
    let mut settings = Settings::default();
    if let Some(config) = config { settings.detectors.insert(rule.id().into(), config.clone()); }
    settings.detector(rule)
}

const MISSING: &str = "That configuration change is gone.";

fn record(tx: &Transaction, project: &str, id: i64) -> Result<Option<Record>, String> {
    let found = tx.query_row("SELECT detector, author, at, generation,
        revision, proposal, replay, previous, next FROM supervisor_config_changes WHERE project = ?1 AND id = ?2", (project, id),
        |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, signals::decode(r, 5)?, signals::decode(r, 6)?,
            signals::decode(r, 7)?, signals::decode(r, 8)?))).optional().map_err(sql)?;
    let Some((name, author, at, generation, revision, proposal, replay, previous, next)) = found else { return Ok(None) };
    let Ok(rule) = rule(&name) else { return Ok(None) };   // its detector left the catalog
    Ok(Some(Record { rule, author, at, generation, revision, proposal, replay, previous, next }))
}

/// The words of change `id`, which only the owner makes, for the Supervisor screen (AC-240); none: it or its detector is gone.
pub(super) fn card(tx: &Transaction, project: &str, id: i64) -> Result<Option<taken::Card>, String> {
    let Some(c) = record(tx, project, id)? else { return Ok(None) };
    let link = tx.query_row("SELECT fingerprint FROM supervisor_rounds WHERE run = ?1 AND project = ?2", (&c.author, project),
        |r| r.get::<_, String>(0)).optional().map_err(sql)?.map(|found| super::problem_text::signal_link(project, &found));
    let (before, after) = c.detectors();
    let proposed = match &c.proposal.action {
        Change::OwnerReview { target } => return Ok(Some(words::owned(c.rule, project, target, &c.replay, link, c.at))),
        Change::Engine { requirement, what } => {
            let to = config_engine::chosen(tx, project)?;
            return Ok(Some(words::engine(c.rule, project, to.as_ref().map(|(_, name)| name.as_str()), &requirement.missing(what.as_deref()), link, c.at)));
        }
        Change::Tune { .. } => Proposed::Limits { before: &before, after: &after },
        Change::Enable | Change::Promote => Proposed::On,
        Change::Remove => Proposed::Off,
        Change::Mute { mode, reason, until } => Proposed::Quiet { mode: (*mode).into(), reason, until: *until },
    };
    Ok(Some(words::change(c.rule, &proposed, &c.replay, link, c.at)))
}

/// Why the owner's key no longer makes change `id`, not made so far, if it does not (AC-240).
pub(super) fn gone(tx: &Transaction, project: &str, id: i64, at: i64) -> Result<Option<String>, String> {
    let Some(c) = record(tx, project, id)? else { return Ok(None) };
    if rounds::enabled(tx, project)? != Some(c.generation) {
        return Ok(Some("The Supervisor was switched off since, so this can no longer be made from here.".into()));
    }
    if let Change::Engine { .. } = c.proposal.action {
        let board = config_engine::chosen(tx, project)?.map_or_else(|| project.to_string(), |(board, _)| board);
        let open = open_engine_request(tx, project, &signals::encode(&c.proposal)?, &board)?;
        return Ok(open.and_then(|open| open.task).map(|task| format!("{task} asks for this already.")));
    }
    if settings::revision(tx, project)? != c.revision {
        return Ok(Some("The Supervisor's settings changed since, so what this was tried on no longer holds.".into()));
    }
    Ok(matches!(c.proposal.action, Change::Mute { until, .. } if until <= at).then(|| "The time it was to be quiet has passed.".into()))
}

/// The owner's key on change `id`, which is not `gone`: it is made, or its engine request becomes a task, here or in the
/// project chosen for them since, whose board reads none of the round's words.
pub(super) fn choose(tx: &Transaction, project: &str, id: i64, at: i64) -> Result<Done, String> {
    let c = record(tx, project, id)?.ok_or(MISSING)?;
    if let Change::Engine { requirement, what } = &c.proposal.action {
        let board = config_engine::chosen(tx, project)?.map_or_else(|| project.to_string(), |(board, _)| board);
        let task = config_engine::create(tx, &board, c.rule, *requirement, what.as_deref().filter(|_| board == project), id, at)?;
        return Ok(Done { came: format!("{} is in TODO. {}", super::problem_text::task_link(&task.id), words::STARTS), task: Some(task), comment: None });
    }
    let mut next = c.next;
    if matches!(c.proposal.action, Change::Mute { .. }) && let Some(mute) = next.as_mut().and_then(|config| config.mute.as_mut()) {
        mute.owner = Some(HUMAN.into());
        tx.execute("UPDATE supervisor_config_changes SET next = ?2 WHERE id = ?1", (id, signals::encode(&next)?)).map_err(sql)?;
    }
    let revision = apply(tx, project, c.rule, next, c.revision, at)?;
    applied(tx, id, revision, at)?;
    Ok(Done { came: "The change is made. Revert change, under Configuration changes on this screen, takes it back.".into(), ..Done::default() })
}

pub(super) fn revert(tx: &Transaction, project: &str, id: i64, at: i64) -> Result<(), String> {
    let change = tx.query_row("SELECT detector, previous, next, applied_revision, reverted_at FROM supervisor_config_changes
        WHERE project = ?1 AND id = ?2 AND applied_at IS NOT NULL", (project, id),
        |r| Ok((r.get::<_, String>(0)?, signals::decode::<Option<RuleSettings>>(r, 1)?,
            signals::decode::<Option<RuleSettings>>(r, 2)?, r.get::<_, i64>(3)?, r.get::<_, Option<i64>>(4)?)))
        .optional().map_err(sql)?.ok_or("That configuration change was not applied in this project.")?;
    let (name, before, after, revision, reverted) = change;
    if reverted.is_some() { return Ok(()); }
    let later = tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_config_changes
        WHERE project = ?1 AND detector = ?2 AND applied_revision > ?3 AND reverted_at IS NULL)",
        (project, &name, revision), |r| r.get::<_, bool>(0)).map_err(sql)?;
    let saved = settings::read(tx, project)?;
    if later || saved.settings.detectors.get(&name) != after.as_ref() {
        return Err("This detector changed since then. Revert the newer change first or review its settings.".into());
    }
    apply(tx, project, rule(&name)?, before, saved.revision, at)?;
    tx.execute("UPDATE supervisor_config_changes SET reverted_at = ?2 WHERE id = ?1", (id, at)).map(drop).map_err(sql)
}

/// The owner's Make live key's proposal (`config_live`).
pub(super) fn promotion(detector: &str) -> Proposal {
    Proposal { detector: detector.into(), action: Change::Promote }
}

#[derive(Serialize)]
pub(super) struct Entry {
    id: i64,
    /// The check it is about, by what it watches.
    check: String,
    at: i64,
    /// What it changed, a line each, or what an engine request asks for.
    changed: Vec<String>,
    tried: String,
    /// Made by the owner's key; else by an investigation, within its limits.
    by_owner: bool,
    applied: bool,
    reverted: bool,
    task: Option<String>,
    decision: Option<String>,
}

/// The newest 50 made changes and engine requests, open requests and applied changes before closed requests
/// (AC-253): a request whose task is archived, DONE or FAILED reads as `closed`. What nobody made stands among the
/// decisions taken (`taken`).
pub(super) fn list(tx: &Transaction, project: &str, after: i64) -> Result<Vec<Entry>, String> {
    let found = rows(tx, "SELECT * FROM (SELECT c.id, c.at, c.class = 'owner', c.applied_at IS NOT NULL, c.reverted_at IS NOT NULL, t.slug,
        CASE WHEN c.applied_at IS NULL AND (t.archived_at IS NOT NULL OR t.status IN ('DONE', 'FAILED')) THEN 'closed' ELSE c.decision END AS decision
        FROM supervisor_config_changes c LEFT JOIN tasks t ON t.id = c.task
        WHERE c.project = ?1 AND (c.applied_at IS NOT NULL OR c.decision = 'queued')
            AND (c.at >= ?2 OR c.reverted_at >= ?2 OR c.applied_at >= ?2))
        ORDER BY decision NOT IN ('queued', 'applied'), id DESC LIMIT 50",
        (project, after), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?;
    found.into_iter().map(|(id, at, by_owner, applied, reverted, task, decision)| {
        let Some(c) = record(tx, project, id)? else { return Ok(None) };
        let (before, after) = c.detectors();
        let changed = match &c.proposal.action {
            Change::Engine { requirement, what } => vec![format!("It would need {}.", requirement.missing(what.as_deref()))],
            Change::Mute { reason, until, .. } => words::made(c.rule, &before, &after, Some((reason, *until))),
            _ => words::made(c.rule, &before, &after, None),
        };
        Ok(Some(Entry { id, check: c.rule.check(), at, changed, tried: words::tried(&c.replay), by_owner, applied, reverted, task, decision }))
    }).filter_map(Result::transpose).collect()
}
