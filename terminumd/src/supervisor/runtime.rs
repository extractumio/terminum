// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Per-project live collection and independent heartbeat watchdog (AC-216, AC-217, AC-218, AC-219).

use std::time::Duration;

use axum::{Json, Router, extract::{Path, State}, response::Response, routing::get};
use parking_lot::Mutex;
use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use tokio::sync::{Notify, watch};
use tokio::time::{MissedTickBehavior, interval};

use crate::app::Shared;
use crate::http::off;
use crate::tasks::{api::answer, ops::{check_project, now, rows, sql}, store::Store};

use super::{DAY, Evaluation, EvaluationInputs, Evidence, Reading, Rule, SCHEMA, Window,
    attach, beat::{self, Beats}, evaluate_snapshot, flow, incidents, rounds, samples, sensors::{Pending, Sensors}, settings, settings_api, signals};

pub(super) const BEAT: i64 = 10;
const DEAD_AFTER: i64 = 3 * BEAT;

#[derive(Default)]
pub(crate) struct Runtime {
    sensors: Sensors,
    // A scope refresh cannot overwrite a newer setting. Hook delivery never takes this lock.
    scopes: Mutex<()>,
    changed: Notify,
    beats: Beats,
    rounds: Notify,
    pub(super) incident_updates: watch::Sender<u64>,
    pub(super) line_serial: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
struct Project {
    id: String,
    generation: i64,
    enabled_at: i64,
    cursor: i64,
    last_ok: Option<i64>,
    last_evaluation: Option<i64>,
    last_sample: Option<i64>,
    last_baseline: Option<i64>,
    reported_dead: bool,
    settings_revision: Option<i64>,
}

const ENABLED: &str = "SELECT project, generation, enabled_at, cursor, last_ok, last_evaluation, last_sample, last_baseline, reported_dead, settings_revision
    FROM project_supervisor WHERE enabled = 1";

fn enabled(tx: &Transaction) -> Result<Vec<Project>, String> {
    rows(tx, ENABLED, [], |r| Ok(Project {
        id: r.get(0)?, generation: r.get(1)?, enabled_at: r.get(2)?, cursor: r.get(3)?,
        last_ok: r.get(4)?, last_evaluation: r.get(5)?, last_sample: r.get(6)?, last_baseline: r.get(7)?, reported_dead: r.get(8)?,
        settings_revision: r.get(9)?,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Switch { enabled: bool }

#[derive(Default, Serialize)]
struct Status {
    enabled: bool,
    last_ok: Option<i64>,
    collector_dead: bool,
    hook_overflow: i64,
    attachment: Option<serde_json::Value>,
    holds: Vec<super::holds::Hold>,
}

pub(crate) fn routes() -> Router<Shared> {
    // Only the signed-in page router mounts this. The agent socket has no settings route.
    Router::new()
        .route("/api/task-projects/{id}/supervisor", get(shown).put(set))
        .merge(settings_api::routes())
        .merge(super::screen::routes())
        .merge(super::taken::api::routes())
        .merge(super::config_api::routes())
        .merge(super::holds_api::routes())
        .merge(super::incidents_api::routes())
        .merge(super::rounds::routes())
        .merge(super::line_api::routes())
}

async fn shown(State(app): State<Shared>, Path(id): Path<String>) -> Response {
    answer(off(move || app.tasks.snapshot(SCHEMA, |tx| {
        check_project(tx, &id)?;
        let (mut status, current, generation) = tx.query_row("SELECT enabled, last_ok, reported_dead,
                settings_revision IS coalesce((SELECT revision FROM supervisor_settings WHERE project = ?1), 0), generation
            FROM project_supervisor WHERE project = ?1", [&id],
            |r| Ok((Status { enabled: r.get(0)?, last_ok: r.get(1)?, collector_dead: r.get(2)?, ..Status::default() }, r.get::<_, bool>(3)?, r.get(4)?)))
            .optional().map_err(sql)?.unwrap_or_default();
        status.last_ok = app.supervisor.beats.last_ok(&id, generation, status.last_ok);
        let active = status.enabled && current && status.last_ok.is_some();
        status.attachment = attach::read(tx, &id)?.map(|report| report.status(now(), active)).transpose()?;
        status.hook_overflow = tx.query_row("SELECT coalesce(sum(count),0) FROM supervisor_hook_overflow WHERE project = ?1",
            [&id], |r| r.get(0)).map_err(sql)?;
        status.holds = super::holds::list(tx, &id)?;
        Ok(status)
    })).await)
}

async fn set(State(app): State<Shared>, Path(id): Path<String>, Json(switch): Json<Switch>) -> Response {
    answer(off(move || {
        let runtime = &app.supervisor;
        let _scope = runtime.scopes.lock();
        if let Some(generation) = set_enabled(&app.tasks, &id, switch.enabled, now())? {
            runtime.sensors.set(&id, generation, switch.enabled);
            runtime.wake(); super::probes::wake();
        }
        let holds = app.tasks.snapshot(SCHEMA, |tx| super::holds::list(tx, &id))?;
        Ok(serde_json::json!({ "enabled": switch.enabled, "holds": holds }))
    }).await)
}

pub(super) fn set_enabled(store: &Store, project: &str, on: bool, at: i64) -> Result<Option<i64>, String> {
    store.with(|tx| {
        check_project(tx, project)?;
        let generation = if on {
            tx.query_row("INSERT INTO project_supervisor (project, enabled, generation, enabled_at) VALUES (?1, 1, 1, ?2)
                ON CONFLICT (project) DO UPDATE SET enabled = 1, generation = generation + 1, enabled_at = excluded.enabled_at,
                    last_ok = NULL, reported_dead = 0 WHERE enabled = 0 RETURNING generation",
                (project, at), |r| r.get(0)).optional().map_err(sql)
        } else {
            tx.execute("DELETE FROM supervisor_changes WHERE project = ?1", [project]).map_err(sql)?;
            tx.execute("DELETE FROM supervisor_round_requests WHERE fingerprint IN (
                SELECT fingerprint FROM supervisor_signals WHERE project = ?1)", [project]).map_err(sql)?;
            tx.query_row("UPDATE project_supervisor SET enabled = 0, generation = generation + 1, reported_dead = 0
                WHERE project = ?1 AND enabled = 1 RETURNING generation", [project], |r| r.get(0)).optional().map_err(sql)
        }?;
        if generation.is_some() {
            super::line_queue::restart(tx, project, on)?;
        }
        Ok(generation)
    })
}

pub(crate) fn hook(app: &Shared, key: &str, event: &serde_json::Value) {
    let sensors = &app.supervisor.sensors;
    if !sensors.any_on() {
        return;
    }
    let project = app.dispatcher.pane_project(key).or_else(|| {
        // Project moves hold this lock across their store change. An event during
        // that ambiguous interval must not be assigned to either project.
        let projects = app.projects.try_lock()?;
        projects.of(key).map(|p| p.id.clone())
    });
    if let Some(project) = project {
        sensors.heard(&project, key, event, now());
    }
}

impl Runtime {
    pub(crate) fn incident_changed(&self) {
        self.incident_updates.send_modify(|revision| *revision = revision.wrapping_add(1));
    }

    pub(crate) fn wake(&self) {
        self.beats.chores_now();
        self.changed.notify_one();
    }

    /// An owner's Investigate press: the rounds loop looks for it now (AC-233).
    pub(crate) fn wake_rounds(&self) {
        self.rounds.notify_one();
    }

    pub(crate) async fn rounds_woken(&self) {
        self.rounds.notified().await;
    }

    pub(crate) fn any_on(&self) -> bool {
        self.sensors.any_on()
    }

    fn read_scopes(&self, store: &Store, at: i64) -> Result<Vec<Project>, String> {
        let _scope = self.scopes.lock();
        let projects = store.snapshot(SCHEMA, enabled)?;
        self.sensors.refresh(projects.iter().map(|p| (p.id.as_str(), p.generation)), at);
        self.beats.keep(&projects.iter().map(|p| p.id.as_str()).collect::<Vec<_>>());
        Ok(projects)
    }
}

pub(crate) async fn collect(app: Shared) {
    let mut clock = interval(Duration::from_secs(BEAT as u64));
    clock.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = clock.tick() => {},
            _ = app.supervisor.changed.notified() => {},
        }
        let a = app.clone();
        if let Err(error) = off(move || {
            let projects = a.supervisor.read_scopes(&a.tasks, now())?;
            for project in projects {
                if let Err(error) = collect_project(&a, &project, now) {
                    tracing::warn!(event = "supervisor.collect", project = %project.id, %error);
                }
            }
            Ok(())
        }).await {
            tracing::warn!(event = "supervisor.scopes", %error);
        }
    }
}

struct Batch {
    at: i64,
    cursor: i64,
    evaluation: Option<Evaluation>,
    points: Vec<samples::Point>,
    sampled: bool,
    baseline: bool,
    settings_revision: i64,
    attachment: Option<String>,
    first_attachment: bool,
    accounts: Option<super::spend::accounts::Seen>,
}

fn read_batch(
    tx: &Transaction, app: &Shared, project: &Project, at: i64, gaps: &super::sensors::Gaps, age_due: bool,
) -> Result<Batch, String> {
    let cursor = tx.query_row("SELECT seq FROM supervisor_changes WHERE project = ?1 AND seq > ?2
        ORDER BY seq DESC LIMIT 1", (&project.id, project.cursor), |r| r.get(0))
        .optional().map_err(sql)?.unwrap_or(project.cursor);
    let sampled = project.last_sample.is_none_or(|last| at - last >= samples::CADENCE);
    let baseline = sampled && project.last_baseline.is_none_or(|last| at - last >= DAY);
    let points = if sampled { samples::measure(tx, app, &project.id, at, baseline)? } else { Vec::new() };
    let previous = project.last_evaluation.unwrap_or(0);
    let first_run = project.last_ok.is_none();
    let (settings_revision, expired) = settings::recall_due(tx, &project.id, previous, at)?;
    let sources_changed = cursor != project.cursor && tx.query_row("SELECT EXISTS(
        SELECT 1 FROM supervisor_changes WHERE project = ?1 AND seq > ?2
            AND source IN ('supervisor_probe_status', 'project_integration', 'subscriptions'))",
        (&project.id, project.cursor), |r| r.get::<_, bool>(0)).map_err(sql)?;
    let scan_due = first_run || project.settings_revision != Some(settings_revision) || expired || sources_changed;
    let changed = cursor != project.cursor || sampled || scan_due;
    let samples_ready = project.last_sample.is_some_and(|last| last >= previous);
    let hooks_ready = tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_hook_counts WHERE project = ?1 AND at >= ?2)",
        (&project.id, previous), |r| r.get::<_, bool>(0)).map_err(sql)?;
    let rules = Rule::ALL.iter().copied().filter(|rule| match rule {
        Rule::CollectorDead | Rule::LineDead => false,
        Rule::QueueGrowth | Rule::LimitNear | Rule::StalePlan => samples_ready || sampled || scan_due,
        Rule::Loop | Rule::Subagents => hooks_ready || sampled || scan_due,
        rule if beat::AGED.contains(rule) => age_due || changed,
        // a task's event or move resolves it at once; its samples come every 15 minutes
        Rule::Stuck => samples_ready || changed,
        _ => changed,
    }).collect::<Vec<_>>();
    let mut batch = Batch { at, cursor: project.cursor, evaluation: None, points, sampled, baseline,
        settings_revision, attachment: None, first_attachment: false, accounts: None };
    if rules.is_empty() || at <= previous {
        return Ok(batch);
    }
    let saved = settings::read(tx, &project.id)?;
    let weekly = super::config_lifecycle::on_weekly(tx, &project.id)?;
    let previous_attach = attach::read(tx, &project.id)?;
    let detectors = rules.into_iter().map(|rule| {
        let mut detector = saved.settings.detector(rule);
        detector.mode = super::config_lifecycle::mode(&saved.settings, previous_attach.as_ref(), &detector, &weekly, at);
        detector
    }).collect::<Vec<_>>();
    let bounds = scan_due.then(|| flow::history_bounds(tx, &project.id, at)).transpose()?;
    let inputs = EvaluationInputs { first: bounds.map(|(first, _)| first), current_state: true,
        observe_thresholds: scan_due, hook_gaps: Some(gaps), settings: Some(&saved.settings), ..EvaluationInputs::default() };
    let mut evaluation = evaluate_snapshot(tx, &project.id, at, &detectors, inputs)?;
    if let Some(bounds) = bounds {
        let report = attach::scan(tx, &mut evaluation, &saved.settings, &detectors, previous_attach.as_ref(), bounds)?;
        batch.attachment = Some(serde_json::to_string(&report).map_err(|_| "Could not encode Supervisor attachment.")?);
        batch.first_attachment = previous_attach.is_none();
    }
    batch.cursor = cursor;
    batch.accounts = Some(super::spend::accounts::Seen::read(tx, &evaluation)?);
    batch.evaluation = Some(evaluation);
    Ok(batch)
}

fn collect_project(app: &Shared, project: &Project, clock: impl Fn() -> i64) -> Result<(), String> {
    let pending = app.supervisor.sensors.take(&project.id, project.generation);
    let memo = app.supervisor.beats.get(&project.id, project.generation);
    let mut chores = false;
    let batch = app.tasks.snapshot(SCHEMA, |tx| {
        let current = tx.query_row("SELECT EXISTS (SELECT 1 FROM project_supervisor
            WHERE project = ?1 AND enabled = 1 AND generation = ?2)",
            (&project.id, project.generation), |r| r.get::<_, bool>(0)).map_err(sql)?;
        let at = clock();
        // On a same-second re-enable the previous rule evaluation still owns
        // that timestamp. Leave the new scope due until it can record results.
        let due = project.last_ok.is_some() || project.last_evaluation.is_none_or(|last| at > last);
        chores = beat::chores_due(memo, at);
        // Aged rules run at a crossing, a change or a sample, and with the chores for a slot another project freed.
        let age_due = chores || memo.and_then(|m| m.aged_due).is_some_and(|due| at >= due);
        (current && due).then(|| read_batch(tx, app, project, at, &pending.overflow, age_due)).transpose()
    })?;
    let live = &app.dispatcher.subscriptions;
    let Some(batch) = batch.filter(|b| b.accounts.as_ref().is_none_or(|seen| seen.current(live))) else { return Ok(()) };
    let at = batch.at;
    let evaluated = batch.evaluation.is_some().then_some(at);
    let aged_due = batch.evaluation.as_ref().and_then(|e| beat::aged_due(&e.detectors)).unwrap_or(memo.and_then(|m| m.aged_due));
    // A quiet beat writes nothing: the heartbeat is in memory for the watchdog (AC-219), stored with the chores.
    let news = evaluated.is_some() || batch.sampled || !pending.is_empty();
    if !(news || chores || project.reported_dead) {
        app.supervisor.beats.ran(&project.id, project.generation, at, aged_due, false);
        return Ok(());
    }
    let sunset_due = batch.baseline;
    let (committed, incidents_changed, holds) = commit(&app.tasks, project, batch, &pending, &clock)?;
    for hold in holds {
        super::holds_api::nudged(app, &hold.nudges);
        if let Some(run) = hold.run { crate::dispatcher::letgo::let_go_of(app, *run); }
    }
    if incidents_changed {
        app.supervisor.incident_changed();
    }
    if committed {
        pending.committed();
        // A beat that only flushed hook counts holds nothing for the chores.
        let followed = evaluated.is_some() || chores || sunset_due || project.reported_dead;
        if followed { chores_after(app, project, evaluated, sunset_due, &clock)?; }
        app.supervisor.beats.ran(&project.id, project.generation, at, aged_due, followed);
    }
    Ok(())
}

/// The second transaction: the register, decisions, threads, nudges and the digest after a committed pass.
fn chores_after(app: &Shared, project: &Project, evaluated: Option<i64>, sunset_due: bool, clock: impl Fn() -> i64) -> Result<(), String> {
    let (changed, nudges) = app.tasks.with(|tx| {
        if rounds::enabled(tx, &project.id)? != Some(project.generation) { return Ok((Vec::new(), Vec::new())); }
        let at = clock();
        if sunset_due { super::config_lifecycle::advance(tx, &project.id, project.enabled_at, at)?; }
        let mut changed = super::fix_tasks::advance(tx, &project.id, at)?;
        if evaluated.is_some() { super::measures::observe_resolutions(tx, &project.id, at)?; }
        super::decisions::advance(tx, &project.id, at)?;
        super::decisions::charter_due(tx, &project.id, at)?;
        if evaluated.is_some() { super::decisions::drift(tx, &project.id, at)?; }
        changed.extend(super::thread::backfill(tx, &project.id, at)?);
        let nudges = evaluated.map(|tick| super::nudges::collected(tx, &project.id, tick, at)).transpose()?.unwrap_or_default();
        super::digest::publish(tx, &project.id, at)?;
        Ok((changed, nudges))
    })?;
    for id in changed { crate::tasks::api::told(app, &id); }
    super::holds_api::nudged(app, &nudges);
    Ok(())
}

type CommitResult = (bool, bool, Vec<super::holds::Applied>);

fn commit(store: &Store, project: &Project, batch: Batch, pending: &Pending<'_>, clock: impl FnOnce() -> i64) -> Result<CommitResult, String> {
    let signals = batch.evaluation.as_ref().map(signals::prepare).transpose()?;
    let counts = pending.encode()?;
    store.with(|tx| {
        let at = batch.at;
        if let Some(seen) = &batch.accounts && !seen.stands(tx)? { return Ok((false, false, Vec::new())); }
        let heartbeat = clock().max(at);
        let enabled = tx.execute("UPDATE project_supervisor SET cursor = ?3, last_ok = ?4, reported_dead = 0,
            last_evaluation = coalesce(?5, last_evaluation), last_sample = coalesce(?6, last_sample),
            last_baseline = coalesce(?7, last_baseline), attachment = coalesce(?10, attachment),
            settings_revision = CASE WHEN ?10 IS NULL THEN settings_revision ELSE ?11 END
            WHERE project = ?1 AND enabled = 1 AND generation = ?2 AND cursor = ?8 AND last_ok IS ?9
              AND coalesce((SELECT revision FROM supervisor_settings WHERE project = ?1), 0) = ?11",
            (&project.id, project.generation, batch.cursor, heartbeat, batch.evaluation.as_ref().map(|e| e.at),
                batch.sampled.then_some(at), batch.baseline.then_some(at), project.cursor, project.last_ok,
                batch.attachment, batch.settings_revision)).map_err(sql)?;
        if enabled == 0 {
            return Ok((false, false, Vec::new()));
        }
        super::outcomes::check(tx, &project.id, at)?;
        let before = incidents::revision(tx)?;
        let mut holds = Vec::new();
        if let Some(signals) = signals {
            signals.write(tx, batch.first_attachment)?;
            if let Some(seen) = &batch.accounts { seen.withdraw(tx, &project.id, at)?; }
            let candidates = crate::tasks::ops::rows(tx, "SELECT fingerprint FROM supervisor_signals
                WHERE project = ?1 AND detector = ?2 AND last_seen = ?3 AND metric = 'task_dollars'
                    AND subject_kind = 'task'",
                (&project.id, Rule::CostOutlier.id(), at), |r| r.get::<_, String>(0))?;
            for fingerprint in candidates {
                holds.extend(super::holds::automatic(tx, &project.id, &fingerprint, at)?);
            }
        }
        samples::write(tx, &project.id, at, &batch.points)?;
        pending.write(tx, at, counts)?;
        tx.execute("DELETE FROM supervisor_changes WHERE seq IN (
            SELECT seq FROM supervisor_changes WHERE project = ?1 AND seq <= ?2 ORDER BY seq LIMIT 256)",
            (&project.id, batch.cursor)).map_err(sql)?;
        signals::resolve_rule(tx, &project.id, Rule::CollectorDead, heartbeat)?;
        Ok((true, before != incidents::revision(tx)?, holds))
    })
}

pub(crate) async fn watch(app: Shared) {
    let mut clock = interval(Duration::from_secs(BEAT as u64));
    clock.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let watchdog = std::sync::Arc::new(Mutex::new(Watchdog::default()));
    loop {
        clock.tick().await;
        if app.files.started.elapsed().as_secs() < DEAD_AFTER as u64 {
            continue;
        }
        let (a, w) = (app.clone(), watchdog.clone());
        match off(move || w.lock().check(&a.tasks, &a.supervisor.beats, now())).await {
            Ok(true) => app.supervisor.incident_changed(),
            Ok(false) => (),
            Err(error) => tracing::warn!(event = "supervisor.watchdog", %error),
        }
    }
}

/// The watchdog shares the collector's process: when its own tick came late by about the collector's
/// silence, the whole process stalled (load, the store's turn) and the collector is not dead (AC-219).
#[derive(Default)]
struct Watchdog {
    previous: Option<i64>,
}

impl Watchdog {
    fn check(&mut self, store: &Store, beats: &Beats, at: i64) -> Result<bool, String> {
        let late = self.previous.map_or(0, |previous| (at - previous - BEAT).max(0));
        self.previous = Some(at);
        check_heartbeat(store, beats, at, late)
    }
}

/// The collector's last pass is in memory; the store keeps one at most `beat::CHORES_EVERY` old (AC-219).
fn check_heartbeat(store: &Store, beats: &Beats, at: i64, late: i64) -> Result<bool, String> {
    let stale = store.snapshot(SCHEMA, |tx| {
        Ok(enabled(tx)?.into_iter().filter_map(|p| {
            let ran = beats.last_ok(&p.id, p.generation, p.last_ok);
            (at - ran.unwrap_or(p.enabled_at) >= DEAD_AFTER).then_some((p, ran))
        }).collect::<Vec<_>>())
    })?;
    let mut changed = false;
    for (project, ran) in stale {
        if !project.reported_dead {
            let silent = at - ran.unwrap_or(project.enabled_at);
            if silent - late < DEAD_AFTER {
                tracing::warn!(event = "runtime.lag", ms = late * 1000, source = "supervisor.watchdog", project = %project.id,
                    silent_s = silent, "the watchdog came late with the collector: a stalled process, no incident");
                continue;
            }
            match report_dead(store, beats, &project, ran, at) {
                Ok(written) => changed |= written,
                Err(error) => tracing::warn!(event = "supervisor.watchdog", project = %project.id, %error),
            }
        }
        if let Err(error) = store.with(|tx| {
            if rounds::enabled(tx, &project.id)? != Some(project.generation) { return Ok(false); }
            super::digest::publish(tx, &project.id, at)
        }) {
            tracing::warn!(event = "supervisor.digest", project = %project.id, %error);
        }
    }
    Ok(changed)
}

/// Stores `ran`, the collector's last pass, as the heartbeat its evidence names.
fn report_dead(store: &Store, beats: &Beats, project: &Project, ran: Option<i64>, at: i64) -> Result<bool, String> {
    let since = ran.unwrap_or(project.enabled_at);
    let rule = Rule::CollectorDead;
    let reading = Reading::new("project", &project.id, "missed_beats", ((at - since) / BEAT) as f64,
        vec![Evidence::SupervisorHeartbeat { project: project.id.clone(), last_ok: ran }], super::impact::OWN_HEALTH)
        .comparison(super::Comparison::AtLeast);
    let Some(evaluation) = Evaluation::critical(&project.id, rule, vec![reading], None, Window { before: since, start: since, end: at }) else {
        return Ok(false);
    };
    let prepared = signals::prepare(&evaluation)?;
    let written = store.with(|tx| {
        // A pass that finished since the watchdog's read keeps the collector alive.
        if beats.last_ok(&project.id, project.generation, project.last_ok) != ran { return Ok(false); }
        let stale = tx.execute("UPDATE project_supervisor SET reported_dead = 1, last_ok = ?4 WHERE project = ?1
            AND enabled = 1 AND generation = ?2 AND last_ok IS ?3 AND reported_dead = 0",
            (&project.id, project.generation, project.last_ok, ran)).map_err(sql)?;
        if stale != 0 {
            prepared.write(tx, false)?;
            let paged = tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_incident_events e
                JOIN supervisor_incidents i ON i.id = e.incident AND i.project = ?1
                WHERE e.detector = ?2 AND e.at = ?3 AND e.level = 3 AND e.kind IN ('signal','updated'))",
                (&project.id, rule.id(), at), |r| r.get::<_, bool>(0)).map_err(sql)?;
            if paged { super::misses::watchdog(tx, &project.id, at, since + DEAD_AFTER)?; }
        }
        Ok(stale != 0)
    })?;
    if written {
        tracing::warn!(event = "supervisor.collector_dead", project = %project.id, last_ok = ?project.last_ok);
    }
    Ok(written)
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "runtime_quiet_tests.rs"]
mod quiet_tests;
