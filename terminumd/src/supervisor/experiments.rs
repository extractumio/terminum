// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-298. Only closed, numeric measurements can commission a repair.
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::tasks::ops::{self, NewTask, rows, sql};
use super::{DAY, probe_gate::{Gate, Sample}, settings::{self, Level}};

struct Opportunity<'a> {
    metric: &'a str,
    baseline: f64,
    goal: f64,
    at: i64,
    commit: &'a str,
    workload: &'a str,
    optimization: bool,
}

fn opportunity<'a>(metric: &'a str, series: &'a [Sample], now: i64) -> Option<Opportunity<'a>> {
    let [prior @ .., a, b] = series else { return None };
    if a.at < now - 7 * DAY || b.at < now - 2 * DAY || b.at > now || b.at <= a.at { return None; }
    if b.workload.is_empty() || a.workload != b.workload { return None; }
    let mut baseline = a.value.min(b.value);
    let mut optimization = false;
    let goal = if metric.ends_with(".failure") {
        if baseline != 1. { return None; }
        0.
    } else {
        let [.., x, y, z] = prior else { return None };
        if x.at < now - 21 * DAY || [x,y,z].iter().any(|s| s.workload != b.workload) { return None; }
        let reference = super::impact::percentile(&mut [x.value, y.value, z.value], 50)?;
        let floor = match metric {
            "echo_ms" | "page_ms" => 5.,
            "listing_ms" => 25.,
            "rss_mb" => 10.,
            _ => 30.,
        };
        if baseline >= reference + floor && baseline >= reference * 1.3 {
            reference * 1.1
        } else {
            if !metric.ends_with(".seconds") { return None; }
            let values = [x.value, y.value, z.value, a.value, b.value];
            baseline = values.into_iter().fold(baseline, f64::min);
            if baseline < 300. || values.iter().any(|v| *v > baseline * 1.2) { return None; }
            optimization = true;
            baseline * 0.85
        }
    };
    Some(Opportunity { metric, baseline, goal, at: b.at, commit: &b.commit, workload: &b.workload, optimization })
}

fn enabled(tx: &Transaction, project: &str) -> Result<bool, String> {
    let active: bool = tx.query_row("SELECT EXISTS (
        SELECT 1 FROM projects p JOIN project_supervisor s ON s.project=p.id
        JOIN project_integration i ON i.project=p.id WHERE p.id=?1 AND p.auto_on AND p.auto_improve
        AND p.auto_supervisor AND s.enabled AND i.is_on AND length(trim(i.check_line))>0 AND NOT i.paused AND p.auto_default IS NOT NULL)",
        [project], |r| r.get(0)).map_err(sql)?;
    if !active { return Ok(false); }
    let saved = settings::read(tx, project)?.settings;
    Ok(saved.level == Level::Operator && saved.gate_enabled())
}

/// Automatic selection and the transaction taking the slot share this test.
/// Any later change to the scope or conversation leaves the decision to a person.
pub(crate) fn allowed(tx: &Transaction, project: &str, task: &str, now: i64) -> Result<bool, String> {
    let eligible: bool = tx.query_row("SELECT EXISTS (
        SELECT 1 FROM supervisor_experiments x JOIN tasks t ON t.id=x.task
        WHERE x.project=?1 AND t.project=?1 AND t.id=?2 AND t.parent IS NULL
          AND t.status='TODO' AND t.archived_at IS NULL AND t.budget_seconds=1800
          AND (NOT x.optimization OR EXISTS (SELECT 1 FROM projects p, json_each(p.auto_severities) j
              WHERE p.id=x.project AND j.value='P2' AND t.severity='P2'))
          AND (NOT x.red_target OR EXISTS (SELECT 1 FROM project_integration WHERE project=?1 AND red_bug=t.id))
          AND x.started IS NULL AND x.verdict='queued' AND x.evidence_at>0 AND x.evidence_at>=?3
          AND NOT EXISTS (SELECT 1 FROM events e WHERE e.task=t.id AND e.rowid>x.creation_event)
          AND NOT EXISTS (SELECT 1 FROM tasks k WHERE k.parent=t.id)
          AND NOT EXISTS (SELECT 1 FROM run_tasks WHERE task=t.id)
          AND NOT EXISTS (SELECT 1 FROM supervisor_experiments b JOIN tasks k ON k.id=b.task
            WHERE b.project=x.project AND b.started IS NOT NULL AND k.status NOT IN ('DONE','FAILED')
              AND k.archived_at IS NULL)
          AND (SELECT count(*) FROM supervisor_experiments b WHERE b.project=x.project AND b.started>?4)<2)",
        (project, task, now-2*DAY, now-DAY), |r| r.get(0)).map_err(sql)?;
    Ok(eligible && enabled(tx, project)?)
}

pub(crate) fn measured(tx: &Transaction, key: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_experiments WHERE task=?1)", [key], |r| r.get(0)).map_err(sql)
}

pub(crate) fn started(tx: &Transaction, key: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE supervisor_experiments SET started=?2, verdict='running' WHERE task=?1 AND started IS NULL",
        (key, at)).map(drop).map_err(sql)
}

fn commission(tx: &Transaction, project: &str, o: Opportunity, at: i64) -> Result<Option<String>, String> {
    let component = o.metric.split('.').next().unwrap_or(o.metric);
    let duplicate: bool = tx.query_row("SELECT EXISTS (
        SELECT 1 FROM tasks t WHERE project=?1 AND archived_at IS NULL AND status<>'DONE'
        AND (instr(lower(title),?2)>0 AND (instr(lower(title),'nightly')>0 OR instr(lower(title),'ci on main')>0)
          OR EXISTS (SELECT 1 FROM supervisor_experiments x WHERE x.task=t.id AND x.verdict!='workload_changed'
            AND (x.metric=?2 OR x.metric GLOB ?2 || '.*'))))",
        (project, component), |r| r.get(0)).map_err(sql)?;
    if duplicate { return Ok(None); }
    let by = crate::roles::supervisor::author(tx, project)?;
    let metric = o.metric;
    let (action, kind, severity, count) = if o.optimization {
        ("Optimize sustained cost of", "Debt", "P2", "Five")
    } else { ("Repair repeated regression in", "Bug", "P1", "Two") };
    let title = format!("{action} {metric}");
    let text = format!("{count} comparable runs show {metric} at or above {:.2}. Latest commit {}. Target ≤ {:.2}.\n\n\
        Reproduce on the same input before changing code. Identify the shared cause, including repeated work in the Supervisor itself. \
        If it cannot be reproduced or needs a policy, security, migration or architectural change, stop and ask the owner. \
        Add an early regression check. Preserve coverage, budgets, selection rules and measurement code. \
        Compare the baseline and patch under the same load. Integrate only a passing, measured improvement through the project queue. \
        Record both results. Two fresh qualifying runs after publication verify the fix.",
        o.baseline, o.commit, o.goal);
    let task = ops::create(tx, &by, NewTask { title, kind: Some(kind.into()), text,
        project: Some(project.into()), severity: Some(severity.into()), owner: Some(by.clone()), ..Default::default() }, at)?;
    ops::set_budget(tx, &by, &task.id, Some(30), at)?;
    super::task_policy::mark_card(tx, &task)?;
    tx.execute("INSERT INTO supervisor_experiments
        (project,metric,episode,task,baseline,goal,evidence_at,creation_event,workload,optimization)
        VALUES (?1,?2,?3,?4,?5,?6,?3,(SELECT max(rowid) FROM events WHERE task=?4),?7,?8)",
        params![project, metric, o.at, task.key, o.baseline, o.goal, o.workload, o.optimization]).map_err(sql)?;
    Ok(Some(task.id))
}

fn clean_pair(gate: &Gate, metric: &str) -> bool {
    if metric=="integration.seconds" { return true; }
    let Some(step) = metric.strip_suffix(".seconds") else { return true };
    let Some([.., a, b]) = gate.samples.get(&format!("{step}.failure")).map(Vec::as_slice) else { return false };
    let Some([.., x, y]) = gate.samples.get(metric).map(Vec::as_slice) else { return false };
    a.value == 0. && b.value == 0. && (a.at,b.at)==(x.at,y.at)
}

fn evaluate(tx: &Transaction, project: &str, gate: &Gate) -> Result<(), String> {
    let experiments = rows(tx, "SELECT x.task,x.metric,x.baseline,x.goal,b.candidate_sha,e.at,x.verdict,x.workload
        FROM supervisor_experiments x JOIN tasks t ON t.id=x.task AND t.project=x.project AND t.status='DONE'
        JOIN events e ON e.task=x.task AND e.author='dispatcher' AND e.kind='comment' AND json_extract(e.data,'$.left')='landed'
        JOIN integration_batches b ON b.id=json_extract(e.data,'$.batch') AND b.project=x.project
        WHERE x.project=?1 AND b.candidate_sha IS NOT NULL AND x.verdict NOT IN ('regressed','unchanged','recurred','workload_changed','unversioned')",
        [project], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,f64>(2)?,r.get::<_,f64>(3)?,
            r.get::<_,String>(4)?,r.get::<_,i64>(5)?,r.get::<_,String>(6)?,r.get::<_,String>(7)?)))?;
    let index_of: std::collections::HashMap<_,_> = gate.history.iter().enumerate().map(|(i,s)|(s,i)).collect();
    for (task, metric, baseline, goal, candidate, landed, previous, workload) in experiments {
        let Some(index) = index_of.get(&candidate) else { continue };
        let observed: Vec<_> = gate.samples.get(&metric).into_iter().flatten()
            .filter(|s| s.at > landed && index_of.get(&s.commit).is_some_and(|i| i<=index)).collect();
        if workload.is_empty() && previous != "improved" {
            tx.execute("UPDATE supervisor_experiments SET candidate=?2,observed=NULL,samples=0,verdict='unversioned'
                WHERE task=?1", (&task,&candidate)).map_err(sql)?;
            continue;
        }
        if observed.iter().any(|s| s.workload != workload) {
            if previous != "improved" {
                tx.execute("UPDATE supervisor_experiments SET candidate=?2,observed=NULL,samples=0,verdict='workload_changed'
                    WHERE task=?1", (&task,&candidate)).map_err(sql)?;
            }
            continue;
        }
        let value = observed.last().map(|s| s.value);
        let clean = clean_pair(gate, &metric);
        let verdict = match observed.as_slice() {
            _ if !clean && previous == "improved" => continue,
            _ if !clean => "insufficient_data",
            [.., a, b] if a.value <= goal && b.value <= goal => "improved",
            [.., a, b] if a.value > goal && b.value > goal => {
                if previous == "improved" { "recurred" }
                else if a.value.min(b.value) > baseline { "regressed" } else { "unchanged" }
            }
            _ if previous == "improved" => continue,
            _ => "insufficient_data",
        };
        // Count only the first qualifying pair. Refreshes and later observations add no credit.
        let saved = (verdict == "improved" && metric.ends_with(".seconds")).then(||
            observed.iter().rev().take(2).map(|s| baseline - s.value).sum::<f64>().max(0.));
        tx.execute("UPDATE supervisor_experiments SET candidate=?2,observed=?3,samples=?4,verdict=?5,
            saved_seconds=coalesce(saved_seconds,?6) WHERE task=?1",
            params![task,candidate,value,observed.len() as i64,verdict,saved]).map_err(sql)?;
    }
    Ok(())
}

/// Only single-task first-round publications are comparable. Exclude rebuilds and shared batches.
pub(super) fn integration_times(tx: &Transaction, project:&str, gate:&mut Gate, now:i64) -> Result<(),String> {
    let mut series = rows(tx,"SELECT ended_at,candidate_sha,ended_at-created_at,workload FROM integration_batches
        WHERE project=?1 AND ended_at BETWEEN ?2 AND ?3 AND ended_at>created_at AND round=1
          AND json_array_length(tasks)=1 AND candidate_sha IS NOT NULL AND state='ended'
        ORDER BY ended_at DESC LIMIT 32", (project,now-21*DAY,now), |r| Ok(Sample {
            at:r.get(0)?, commit:r.get(1)?, value:r.get(2)?, workload:r.get(3)?
        }))?;
    let history: std::collections::HashSet<_> = gate.history.iter().collect();
    series.retain(|sample| history.contains(&sample.commit));
    series.reverse();
    series.dedup_by_key(|s| s.at);
    super::probe_gate::trim(&mut series);
    gate.samples.insert("integration.seconds".into(),series);
    Ok(())
}

/// A second red on the target already owns a Dispatcher Bug. Adopt only that untouched task.
pub(crate) fn confirmed_red(tx:&Transaction, project:&str, task:&str, steps:&[String], now:i64) -> Result<(),String> {
    let [step] = steps else { return Ok(()) };
    if !super::probe_gate::tracked(step) || !enabled(tx,project)? { return Ok(()); }
    let metric=format!("{step}.failure");
    let slug:Option<String>=tx.query_row("SELECT t.slug FROM tasks t JOIN project_integration i ON i.red_bug=t.id
        WHERE t.project=?1 AND i.project=?1 AND t.id=?2 AND t.status='TODO' AND t.archived_at IS NULL
          AND t.parent IS NULL AND t.severity='P1' AND t.budget_seconds IS NULL
          AND NOT EXISTS (SELECT 1 FROM events WHERE task=t.id AND author!='dispatcher')
          AND NOT EXISTS (SELECT 1 FROM supervisor_experiments x WHERE x.project=?1 AND x.metric=?3
             AND x.verdict NOT IN ('improved','recurred','workload_changed','unversioned'))",
        (project,task,&metric),|r|r.get(0)).optional().map_err(sql)?;
    let Some(id)=slug else {return Ok(())};
    let target: Option<String> = tx.query_row("SELECT ran_sha FROM integration_red WHERE project=?1",
        [project], |r| r.get(0)).optional().map_err(sql)?.flatten();
    let workload = super::probes::read::<Gate>(tx,project,super::probes::GATE,now)?
        .and_then(|(_,gate)| gate.samples.get(&metric)?.iter().rev()
            .find(|s| Some(&s.commit)==target.as_ref() && s.value==1.).map(|s| s.workload.clone())).unwrap_or_default();
    let by=crate::roles::supervisor::author(tx,project)?;
    ops::set_budget(tx,&by,&id,Some(30),now)?;
    super::task_policy::mark_card(tx,&ops::get(tx,&id)?)?;
    tx.execute("INSERT INTO supervisor_experiments
        (project,metric,episode,task,baseline,goal,evidence_at,creation_event,red_target,workload)
        VALUES (?1,?2,?3,?4,1,0,?3,(SELECT max(rowid) FROM events WHERE task=?4),1,?5)",
        (project,metric,now,task,workload)).map(drop).map_err(sql)
}

// AC-302. A target that has not moved normally gets no further Verify. Ask Dispatcher
// to refresh its own proof once a day while real entries are waiting on an untouched P1.
pub(crate) fn recheck_stalled(tx: &Transaction, project: &str, task: &str, now: i64) -> Result<bool, String> {
    let blocked: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM tasks t
        WHERE t.id=?2 AND t.project=?1 AND t.status='TODO' AND t.severity='P1'
          AND t.archived_at IS NULL AND t.created_at<=?3 AND t.parent IS NULL
          AND EXISTS (SELECT 1 FROM supervisor_blocked_work WHERE project=?1 AND blocker=t.id AND ci)
          AND NOT EXISTS (SELECT 1 FROM events e WHERE e.task=t.id AND (e.at>?3 OR e.author!='dispatcher'))
          AND NOT EXISTS (SELECT 1 FROM run_tasks WHERE task=t.id)
          AND NOT EXISTS (SELECT 1 FROM supervisor_experiments WHERE task=t.id))",
        (project,task,now-DAY), |r| r.get(0)).map_err(sql)?;
    Ok(blocked && enabled(tx,project)?)
}

fn candidates(gate: &Gate, now: i64) -> Vec<Opportunity<'_>> {
    let mut found: Vec<_> = gate.samples.iter().filter_map(|(name, series)| opportunity(name, series, now))
        .filter(|o| clean_pair(gate,o.metric)).collect();
    found.sort_by(|a,b| (a.optimization,!a.metric.ends_with(".failure"))
        .cmp(&(b.optimization,!b.metric.ends_with(".failure"))).then_with(|| b.baseline.total_cmp(&a.baseline)));
    found
}

pub(super) fn expensive(gate: &Gate, at: i64) -> Vec<Value> {
    candidates(gate,at).into_iter().filter(|o| o.optimization).take(5)
        .map(|o| json!({"metric":o.metric,"baseline":o.baseline,"goal":o.goal})).collect()
}

pub(super) fn invalidate(tx: &Transaction, project:&str) -> Result<(), String> {
    tx.execute("UPDATE supervisor_experiments SET evidence_at=0 WHERE project=?1 AND verdict='queued' AND NOT red_target",[project])
        .map(drop).map_err(sql)
}

pub(super) fn observe(tx: &Transaction, project: &str, gate: &Gate, now: i64) -> Result<Option<String>, String> {
    evaluate(tx, project, gate)?;
    invalidate(tx,project)?;
    if !enabled(tx, project)? { return Ok(None); }
    // Retire untouched, never-started episodes only on positive evidence of a new workload.
    let queued = rows(tx,"SELECT x.task,x.metric,x.workload,x.episode FROM supervisor_experiments x
        JOIN tasks t ON t.id=x.task AND t.project=x.project WHERE x.project=?1 AND NOT x.red_target
        AND x.verdict='queued' AND x.started IS NULL AND t.status='TODO' AND t.archived_at IS NULL
        AND NOT EXISTS (SELECT 1 FROM events e WHERE e.task=t.id AND e.rowid>x.creation_event)
        AND NOT EXISTS (SELECT 1 FROM run_tasks WHERE task=t.id)
        AND NOT EXISTS (SELECT 1 FROM tasks k WHERE k.parent=t.id)", [project],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?)))?;
    for (task,metric,workload,episode) in queued {
        if gate.samples.get(&metric).and_then(|s| s.last()).is_some_and(|s|
            s.at > episode && !s.workload.is_empty() && s.workload != workload) {
            tx.execute("UPDATE supervisor_experiments SET verdict='workload_changed' WHERE task=?1",[task]).map_err(sql)?;
        }
    }
    let allow_optimization = crate::tasks::auto::setting(tx,project)?.severities.iter().any(|s| s=="P2");
    let candidates = candidates(gate, now);
    let mut created = None;
    for o in candidates {
        if o.optimization && !allow_optimization { continue; }
        let prior = tx.query_row("SELECT task, verdict FROM supervisor_experiments WHERE project=?1 AND metric=?2
            AND workload=?3 AND verdict NOT IN ('workload_changed','unversioned') ORDER BY episode DESC LIMIT 1", (project,o.metric,o.workload), |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))
            .optional().map_err(sql)?;
        if let Some((task, state)) = prior {
            if state == "queued" {
                tx.execute("UPDATE supervisor_experiments SET evidence_at=?2 WHERE task=?1 AND NOT red_target AND optimization=?3", (task,o.at,o.optimization)).map_err(sql)?;
            }
            if state != "recurred" { continue; }
        }
        if created.is_none() { created = commission(tx, project, o, now)?; }
    }
    Ok(created)
}

pub(super) fn report(tx: &Transaction, project: &str) -> Result<Vec<Value>, String> {
    rows(tx, "SELECT x.metric,t.slug,t.status,x.baseline,x.goal,x.observed,x.samples,x.candidate,x.verdict,t.archived_at,x.evidence_at,x.workload,x.optimization,x.saved_seconds
        FROM supervisor_experiments x JOIN tasks t ON t.id=x.task AND t.project=x.project
        WHERE x.project=?1 ORDER BY x.episode DESC LIMIT 50", [project], |r| Ok(json!({
            "metric":r.get::<_,String>(0)?, "task":r.get::<_,String>(1)?, "status":r.get::<_,String>(2)?,
            "baseline":r.get::<_,f64>(3)?, "goal":r.get::<_,f64>(4)?, "observed":r.get::<_,Option<f64>>(5)?,
            "samples":r.get::<_,i64>(6)?, "commit":r.get::<_,Option<String>>(7)?, "verdict":r.get::<_,String>(8)?,
            "archived":r.get::<_,Option<i64>>(9)?.is_some(), "evidence_at":r.get::<_,i64>(10)?, "workload":r.get::<_,String>(11)?,
            "optimization":r.get::<_,bool>(12)?, "saved_seconds":r.get::<_,Option<f64>>(13)?
        })))
}

/// Measured work may improve the implementation, never change the judge or its authority.
fn protected(path: &str) -> bool {
    let code = path.starts_with("terminumd/src/") || path.starts_with("web/static/") || path.starts_with("ui/src/");
    !code || ["terminumd/src/auth", "terminumd/src/roles", "terminumd/src/integrate", "terminumd/src/dispatcher",
        "terminumd/src/tasks/", "terminumd/src/supervisor/experiment", "terminumd/src/supervisor/settings",
        "terminumd/src/supervisor/probe_gate", "terminumd/src/supervisor/probe_watch", "terminumd/src/supervisor/probes", "terminumd/src/supervisor/task_policy",
        "web/static/kanbanauto", "web/static/supervisor"].iter().any(|prefix| path.starts_with(prefix))
}

pub(crate) fn guard(store: &crate::tasks::store::Store, project:&str, tasks:&[String],
    repo:&std::path::Path, base:&str, head:&str) -> Result<(),String>
{
    let map = store.snapshot(super::SCHEMA, |tx| {
        for key in tasks {
            if measured(tx,key)? {
                if !enabled(tx,project)? { return Err("Measured repairs are disabled. Return this change for owner review.".into()); }
                return Ok(Some(settings::read(tx,project)?.settings.charter.surfaces));
            }
        }
        Ok(None)
    })?;
    if let Some(map) = map {
        let changes = super::surfaces::changes(repo,base,head)?;
        if changes.is_empty() || changes.iter().any(|change| protected(&change.path))
            || map.classify(&changes).is_some_and(|hit| hit.tier >= super::surfaces::Tier::T2) {
            return Err("Measured repair requires owner review. Use a separate reviewed task for protected changes.".into());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path="experiment_tests.rs"]
mod tests;
