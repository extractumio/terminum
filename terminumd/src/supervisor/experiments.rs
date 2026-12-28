// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-298. Only closed, numeric measurements can commission a repair.
use rusqlite::{OptionalExtension, Transaction, params};
use serde_json::{Value, json};

use crate::dispatcher::runs::STILL;
use crate::tasks::ops::{self, NewTask, rows, sql};
use super::{DAY, probe_gate::{BLOCKER, Gate, Sample}, settings::{self, Level}};

struct Opportunity<'a> {
    metric: &'a str,
    baseline: f64,
    goal: f64,
    at: i64,
    commit: &'a str,
    workload: &'a str,
    optimization: bool,
    runs: usize,
    ready: bool,
    effort: f64,
    origin: Option<&'a super::probe_gate::Origin>,
}

impl Opportunity<'_> {
    fn instructions(&self)->String {
        let runner=if self.metric==BLOCKER {"Mac runner only. Never substitute a failure of the local suite."}
            else {"Local rehearsal only. Never substitute a failure of the Mac runner or another step."};
        let Some(origin)=self.origin else {
            return if self.metric==BLOCKER {format!("{runner} Inspect the blocking runner log for this commit. ")} else {String::new()};
        };
        format!("{runner} Inspect .worktrees/rehearse/{} for {} on workload {}. Recorded cases: {}. If missing, reproduce this exact check or report missing evidence. ",
            origin.log,self.metric,self.workload,origin.cases.join(", "))
    }
    fn weekly(&self) -> f64 { (self.baseline-self.goal)*self.runs as f64 }
    fn score(&self) -> f64 {
        if self.optimization { self.weekly()/self.effort } else { self.baseline }
    }
}

fn fresh(b: &Sample, now: i64) -> bool {
    !b.workload.is_empty() && (now-2*DAY..=now).contains(&b.at)
}

pub(super) fn recent_pair(a:&Sample, b:&Sample, now:i64) -> bool {
    a.at >= now-super::WEEK && fresh(b, now) && b.at > a.at && a.workload == b.workload
}

fn opportunity<'a>(metric: &'a str, series: &'a [Sample], now: i64) -> Option<Opportunity<'a>> {
    let (b, prior) = series.split_last()?;
    let mut o = Opportunity { metric, baseline:b.value, goal:0., at:b.at, commit:&b.commit, workload:&b.workload,
        optimization:false, runs:0, ready:true, effort:1800., origin:b.origin.as_ref() };
    if b.retried() { return None; }
    if b.direct_failure(metric) { return fresh(b,now).then_some(o); }
    let (a, prior) = prior.split_last()?;
    if !recent_pair(a,b,now) { return None; }
    let baseline = a.value.min(b.value);
    o.baseline = baseline;
    if metric.ends_with(".failure") { return (baseline==1. && b.value==1. && !a.retried()).then_some(o); }
    let mut stable = None;
    if let [..,x,y,z] = prior && x.at>=now-21*DAY && [x,y,z].iter().all(|s| s.workload==b.workload) {
        let reference = super::impact::percentile(&mut [x.value, y.value, z.value], 50)?;
        let floor = match metric {
            "listing_ms" => 25.,
            m if m.ends_with("_ms") => 5.,
            m if m.ends_with("_mb") => 10.,
            _ => 30.,
        };
        if baseline >= reference + floor && baseline >= reference * 1.3 {
            o.goal = reference * 1.1;
            return Some(o);
        }
    }
    if let Some(z)=prior.last() && z.at>=now-super::WEEK && z.workload==b.workload {
        let values = [z.value, a.value, b.value];
        let minimum = values.into_iter().fold(baseline, f64::min);
        if minimum >= 300. && values.iter().all(|v| *v <= minimum*1.2) { stable=Some(minimum); }
    }
    if !metric.ends_with(".seconds") || baseline<300. { return None; }
    o.optimization = true;
    o.ready = stable.is_some();
    o.baseline = stable.unwrap_or(baseline);
    o.goal = o.baseline * 0.85;
    o.runs = series.iter().filter(|s| s.workload==b.workload && s.at>=now-super::WEEK).count();
    Some(o)
}

#[derive(Default)]
struct Permissions { repair:bool, optimize:bool }

impl Permissions {
    fn allows(&self, optimization:bool) -> bool {
        if optimization { self.optimize } else { self.repair }
    }
}

pub(super) fn owns_repairs(tx:&Transaction,project:&str)->Result<bool,String> {
    Ok(permissions(tx,project)?.repair)
}

fn permissions(tx: &Transaction, project: &str) -> Result<Permissions, String> {
    let active = tx.query_row("SELECT p.auto_improve,p.auto_optimize
        FROM projects p JOIN project_supervisor s ON s.project=p.id
        JOIN project_integration i ON i.project=p.id WHERE p.id=?1 AND p.auto_on
        AND (p.auto_improve OR p.auto_optimize) AND p.auto_supervisor AND s.enabled AND i.is_on
        AND length(trim(i.check_line))>0 AND NOT i.paused AND p.auto_default IS NOT NULL",
        [project], |r| Ok(Permissions { repair:r.get(0)?,optimize:r.get(1)? })).optional().map_err(sql)?;
    if let Some(active) = active {
        let saved = settings::read(tx, project)?.settings;
        if saved.level == Level::Operator && saved.gate_enabled() { return Ok(active); }
    }
    Ok(Permissions::default())
}

/// Automatic selection and the transaction taking the slot share this test.
/// Any later change to the scope or conversation leaves the decision to a person.
pub(crate) fn allowed(tx: &Transaction, project: &str, task: &str, now: i64) -> Result<bool, String> {
    if let Some(source)=super::experiment_review::source(tx,task)? {
        return Ok(super::experiment_review::eligible(tx,task,now)? && authorized(tx,project,&source)?);
    }
    let approved = super::experiment_review::plan_approved("x");
    let eligible: bool = tx.query_row(&format!("SELECT EXISTS (
        SELECT 1 FROM supervisor_experiments x JOIN tasks t ON t.id=x.task
        WHERE x.project=?1 AND t.project=?1 AND t.id=?2 AND t.parent IS NULL
          AND t.status='TODO' AND t.archived_at IS NULL AND t.budget_seconds=1800
          AND t.severity=CASE WHEN x.optimization THEN 'P2' ELSE 'P1' END
          AND (NOT x.red_target OR EXISTS (SELECT 1 FROM project_integration WHERE project=?1 AND red_bug=t.id))
          AND {approved}
          AND (x.started IS NULL OR x.resumed_at>x.started) AND x.verdict='queued' AND x.evidence_at>0 AND x.evidence_at>=?3
          AND NOT EXISTS (SELECT 1 FROM events e WHERE e.task=t.id AND e.rowid>x.creation_event)
          AND NOT EXISTS (SELECT 1 FROM tasks k WHERE k.parent=t.id)
          AND (CASE WHEN x.resumed_at IS NULL THEN NOT EXISTS (SELECT 1 FROM run_tasks WHERE task=t.id)
            ELSE (SELECT count(*) FROM run_tasks WHERE task=t.id)=1 END)
          AND NOT EXISTS (SELECT 1 FROM supervisor_experiments b JOIN tasks k ON k.id=b.task
            WHERE b.project=x.project AND b.started IS NOT NULL AND k.status NOT IN ('DONE','FAILED')
              AND k.archived_at IS NULL AND (b.started>?4 OR EXISTS (SELECT 1 FROM integration_entries WHERE task=k.id)
                OR EXISTS (SELECT 1 FROM run_tasks m JOIN runs r ON r.id=m.run WHERE m.task=k.id AND {STILL})))
          AND (SELECT count(*) FROM supervisor_experiments b WHERE b.project=x.project AND b.started>?4)<2)"),
        (project, task, now-2*DAY, now-DAY), |r| r.get(0)).map_err(sql)?;
    Ok(eligible && authorized(tx, project, task)?)
}

pub(super) fn authorized(tx: &Transaction, project: &str, task: &str) -> Result<bool, String> {
    let optimization = tx.query_row("SELECT optimization FROM supervisor_experiments WHERE project=?1 AND task=?2",
        (project,task), |r| r.get(0)).map_err(sql)?;
    Ok(permissions(tx,project)?.allows(optimization))
}

pub(crate) fn measured(tx: &Transaction, key: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_experiments WHERE task=?1 UNION ALL SELECT 1 FROM supervisor_reviews WHERE task=?1)", [key], |r| r.get(0)).map_err(sql)
}

/// A repair queued for integration and returned, not published yet.
pub(crate) fn unpublished(tx: &Transaction, key: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_experiments WHERE task=?1 AND submitted_sha IS NOT NULL
        AND candidate IS NULL)", [key], |r| r.get(0)).map_err(sql)
}

pub(crate) fn started(tx: &Transaction, key: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE supervisor_experiments SET started=?2, verdict='running' WHERE task=?1 AND (started IS NULL OR resumed_at>started)",
        (key, at)).map(drop).map_err(sql)
}

pub(crate) fn submitted(tx:&Transaction, task:&str, commit:&str) -> Result<(),String> {
    let full = crate::integrate::git::is_commit(commit).then_some(commit);
    tx.execute("UPDATE supervisor_experiments SET submitted_sha=?2 WHERE task=?1 AND candidate IS NULL",
        (task,full)).map(drop).map_err(sql)
}

fn critique(tx:&Transaction,project:&str,key:&str,o:&Opportunity,now:i64)->Result<(),String> {
    super::experiment_review::request(tx,project,key,"",&format!(
        "Evaluate {} at {:.1}s per run. A 15% reduction would save {:.1}s/week across {} runs. Estimated effort {:.1}s. Challenge these assumptions and specify a reproducible baseline and falsification test.",
        o.metric,o.baseline,o.weekly(),o.runs,o.effort),now)
}

fn commission(tx: &Transaction, project: &str, o: Opportunity, at: i64) -> Result<Option<String>, String> {
    let component = o.metric.split('.').next().unwrap_or(o.metric);
    let duplicate: bool = tx.query_row("SELECT EXISTS (
        SELECT 1 FROM tasks t JOIN supervisor_experiments x ON x.task=t.id
        WHERE t.project=?1 AND t.archived_at IS NULL AND t.status NOT IN ('DONE','FAILED')
          AND x.verdict NOT IN ('workload_changed','rejected') AND x.metric=?2 AND x.optimization=?3)",
        (project, o.metric,o.optimization), |r| r.get(0)).map_err(sql)?;
    if duplicate { return Ok(None); }
    let by = crate::roles::supervisor::author(tx, project)?;
    let metric = o.metric;
    let direct = o.origin.is_some();
    let (action, kind, severity, count) = if o.optimization {
        ("Optimize sustained cost of", "Debt", "P2", "Three comparable runs")
    } else if metric == BLOCKER || direct {
        ("Repair blocking check", "Bug", "P1", "One direct rehearsal")
    } else { ("Repair repeated regression in", "Bug", "P1", "Two comparable runs") };
    let mut title = format!("{action} {metric}");
    let source=o.instructions();
    if direct {
        let pin=&o.commit[..9];
        title=if metric==BLOCKER { format!("the Mac test runner is red in the nightly full run on {pin}") }
            else {format!("the nightly full run is red at {component} on {pin}")};
        if super::experiment_review::duplicate(tx,project,&title.to_ascii_lowercase())?.is_some() { return Ok(None); }
    }
    let text = format!("{count} with {metric} at or above {:.2}. Latest commit {}. Target ≤ {:.2}.\n\n\
        {source}Reproduce on the same input before changing code. Identify the shared cause, including repeated work in the Supervisor itself. \
        If it cannot be reproduced or needs a policy, security, migration or architectural change, stop and ask the owner. \
        Add an early regression check. Preserve coverage, budgets, selection rules and measurement code. \
        Compare the baseline and patch under the same load. Integrate only a passing, measured improvement through the project queue. \
        Record both results, suite inventory and assertion counts. Resubmit a returned integration under this same task. Never hand off publication or close early. Two fresh qualifying runs after publication verify the fix.",
        o.baseline, o.commit, o.goal);
    let task = ops::create(tx, &by, NewTask { title, kind: Some(kind.into()), text,
        project: Some(project.into()), severity: Some(severity.into()), owner: Some(by.clone()), ..Default::default() }, at)?;
    ops::set_budget(tx, &by, &task.id, Some(30), at)?;
    super::task_policy::mark_card(tx, &task)?;
    if metric.ends_with(".failure") {
        let source = json!({"failure_commit":o.commit,"origin":o.origin});
        let note = format!("Source: {metric} at {} on {} (workload {}).", o.at, o.commit, o.workload);
        ops::log(tx, &task.key, &by, "comment", &note, Some(&source), at)?;
    }
    tx.execute("INSERT INTO supervisor_experiments
        (project,metric,episode,task,baseline,goal,evidence_at,creation_event,workload,optimization)
        VALUES (?1,?2,?3,?4,?5,?6,?3,(SELECT max(rowid) FROM events WHERE task=?4),?7,?8)",
        params![project, metric, o.at, task.key, o.baseline, o.goal, o.workload, o.optimization]).map_err(sql)?;
    if o.optimization { critique(tx,project,&task.key,&o,at)?; }
    Ok(Some(task.id))
}

// A failed or retried run has no timing. Never bridge that gap with two fast runs.
fn clean_window(gate: &Gate, metric: &str, start: i64, end: i64, count: usize) -> bool {
    if metric=="integration.seconds" { return true; }
    let Some(step) = metric.strip_suffix(".seconds") else { return true };
    let Some(results) = gate.samples.get(&format!("{step}.failure")) else { return false };
    let mut window = results.iter().filter(|s| (start..=end).contains(&s.at));
    window.clone().count()==count && window.all(|s| s.value==0.)
}

fn clean_pair(gate: &Gate, metric: &str) -> bool {
    let Some([.., x, y]) = gate.samples.get(metric).map(Vec::as_slice) else { return false };
    if let Some(step) = metric.strip_suffix(".seconds") && step!="integration"
        && gate.samples.get(&format!("{step}.failure")).and_then(|v| v.last()).is_none_or(|s| s.at!=y.at) {
        return false;
    }
    clean_window(gate,metric,x.at,y.at,2)
}

fn evaluate(tx: &Transaction, project: &str, gate: &Gate) -> Result<(), String> {
    let experiments = rows(tx, "SELECT task,metric,baseline,goal,candidate,published_at,verdict,workload
        FROM supervisor_experiments WHERE project=?1 AND candidate IS NOT NULL AND published_at IS NOT NULL
          AND (verdict IN ('insufficient_data','improved') OR (verdict='workload_changed' AND metric GLOB '*.failure'))",
        [project], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,f64>(2)?,r.get::<_,f64>(3)?,
            r.get::<_,String>(4)?,r.get::<_,i64>(5)?,r.get::<_,String>(6)?,r.get::<_,String>(7)?)))?;
    let index_of: std::collections::HashMap<_,_> = gate.history.iter().enumerate().map(|(i,s)|(s,i)).collect();
    for (task, metric, baseline, goal, candidate, landed, previous, workload) in experiments {
        let Some(index) = index_of.get(&candidate) else { continue };
        let observed: Vec<_> = gate.samples.get(&metric).into_iter().flatten()
            .filter(|s| s.at > landed && index_of.get(&s.commit).is_some_and(|i| i<=index)).collect();
        if workload.is_empty() && previous != "improved" {
            tx.execute("UPDATE supervisor_experiments SET observed=NULL,samples=0,verdict='unversioned'
                WHERE task=?1", [&task]).map_err(sql)?;
            continue;
        }
        if observed.iter().any(|s| s.workload != workload) {
            if previous != "improved" {
                let b=observed.last().unwrap();
                let healthy=metric.ends_with(".failure") && !b.workload.is_empty() && b.workload!=workload
                    && matches!(observed.as_slice(), [..,a,c] if a.at<c.at && a.workload==c.workload
                        && a.value==0. && c.value==0. && index_of[&a.commit]>=index_of[&c.commit]);
                let state=if healthy {"healthy_revised"} else {"workload_changed"};
                tx.execute("UPDATE supervisor_experiments SET observed=NULL,samples=?2,verdict=?3,revised_workload=?4
                    WHERE task=?1", (&task,if healthy {2} else {0},state,&b.workload)).map_err(sql)?;
            }
            continue;
        }
        let value = observed.last().map(|s| s.value);
        let mut verdict = previous.as_str();
        let mut saved = None;
        for pair in observed.windows(2) {
            let (a,b) = (pair[0],pair[1]);
            if !clean_window(gate,&metric,a.at,b.at,2) { continue; }
            if a.value <= goal && b.value <= goal && verdict != "improved" {
                verdict = "improved";
                if metric.ends_with(".seconds") { saved = Some((2.*baseline-a.value-b.value).max(0.)); }
            } else if a.value > goal && b.value > goal {
                verdict = if verdict == "improved" { "recurred" }
                    else if a.value.min(b.value) > baseline { "regressed" } else { "unchanged" };
                break;
            }
        }
        if verdict=="improved" && observed.last().is_some_and(|s|s.direct_failure(&metric)) {
            verdict = "recurred";
        }
        tx.execute("UPDATE supervisor_experiments SET observed=?2,samples=?3,verdict=?4,
            saved_seconds=coalesce(saved_seconds,?5) WHERE task=?1",
            params![task,value,observed.len() as i64,verdict,saved]).map_err(sql)?;
    }
    Ok(())
}

/// Only single-task first-round publications are comparable. Exclude rebuilds and shared batches.
pub(super) fn integration_times(tx: &Transaction, project:&str, gate:&mut Gate, now:i64) -> Result<(),String> {
    let mut series = rows(tx,"SELECT ended_at,candidate_sha,ended_at-created_at,workload FROM integration_batches
        WHERE project=?1 AND ended_at BETWEEN ?2 AND ?3 AND ended_at>created_at AND round=1
          AND json_array_length(tasks)=1 AND candidate_sha IS NOT NULL AND state='ended'
        ORDER BY ended_at DESC LIMIT 32", (project,now-21*DAY,now), |r| Ok(Sample { origin:None,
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
    if !super::probe_gate::related_steps(step).contains(&step.as_str()) || !permissions(tx,project)?.repair { return Ok(()); }
    let metric=format!("{step}.failure");
    let slug:Option<String>=tx.query_row("SELECT t.slug FROM tasks t JOIN project_integration i ON i.red_bug=t.id
        WHERE t.project=?1 AND i.project=?1 AND t.id=?2 AND t.status='TODO' AND t.archived_at IS NULL
          AND t.parent IS NULL AND t.severity='P1' AND t.budget_seconds IS NULL
          AND NOT EXISTS (SELECT 1 FROM events WHERE task=t.id AND author!='dispatcher')
          AND NOT EXISTS (SELECT 1 FROM supervisor_experiments x WHERE x.project=?1 AND x.metric=?3
             AND x.verdict NOT IN ('improved','recurred','recovered','workload_changed','unversioned'))",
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
    Ok(blocked && permissions(tx,project)?.repair)
}

// AC-303. A preview never authorizes a start. A failure splits clean timing windows.
fn candidates<'a>(tx:&Transaction, project:&str, gate:&'a Gate, now:i64) -> Result<Vec<Opportunity<'a>>,String> {
    let mut found = Vec::new();
    for (metric,series) in &gate.samples {
        if metric.ends_with(".seconds") && !clean_pair(gate,metric) { continue; }
        let Some(mut o) = opportunity(metric,series,now) else { continue };
        if o.optimization && o.ready {
            o.ready = clean_window(gate,metric,series[series.len()-3].at,o.at,3);
        }
        found.push(o);
    }
    if found.iter().any(|o| o.optimization) {
        let costs = rows(tx,"SELECT metric,avg(seconds) FROM (
            SELECT x.metric,x.task,sum(r.budget_used) seconds FROM supervisor_experiments x
            JOIN supervisor_experiment_runs r ON r.task=x.task
            WHERE x.project=?1 AND x.started BETWEEN ?2 AND ?3 AND x.optimization
              AND x.verdict NOT IN ('running','queued') GROUP BY x.task HAVING seconds>0
            ) GROUP BY metric", (project,now-30*DAY,now), |r| Ok((r.get::<_,String>(0)?,r.get::<_,f64>(1)?)))?;
        for o in &mut found {
            if let Some((_,effort))=costs.iter().find(|(metric,_)| metric==o.metric) { o.effort = *effort; }
        }
    }
    let class = |o:&Opportunity| (o.metric != BLOCKER,o.optimization,!o.metric.ends_with(".failure"));
    found.sort_by(|a,b| class(a).cmp(&class(b)).then_with(|| b.score().total_cmp(&a.score())));
    Ok(found)
}

pub(super) fn expensive(tx:&Transaction, project:&str, gate:&Gate, at:i64) -> Result<Vec<Value>,String> {
    Ok(candidates(tx,project,gate,at)?.into_iter().filter(|o| o.optimization)
        .map(|o| json!({"metric":o.metric,"baseline":o.baseline,"goal":o.goal,"ready":o.ready,
            "runs":o.runs,"weekly":o.weekly(),"effort":o.effort,
            "payback":(o.effort/(o.baseline-o.goal)).ceil() as i64})).collect())
}

pub(super) fn invalidate(tx: &Transaction, project:&str) -> Result<(), String> {
    tx.execute("UPDATE supervisor_experiments SET evidence_at=0 WHERE project=?1 AND verdict='queued' AND NOT red_target",[project])
        .map(drop).map_err(sql)
}

pub(super) fn observe(tx: &Transaction, project: &str, gate: &Gate, now: i64) -> Result<Vec<String>, String> {
    evaluate(tx, project, gate)?;
    invalidate(tx,project)?;
    let permission = permissions(tx,project)?;
    let mut changed = Vec::new();
    if !permission.repair && !permission.optimize { return Ok(changed); }
    if permission.repair { changed = recovery::recover(tx,project,gate,now)?; }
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
    let candidates = candidates(tx,project,gate,now)?;
    // the best last: a new task goes on top of its column
    for o in candidates.into_iter().rev() {
        if !o.ready || !permission.allows(o.optimization) { continue; }
        let prior = tx.query_row("SELECT task, verdict, evidence_at FROM supervisor_experiments WHERE project=?1 AND metric=?2
            AND workload=?3 AND optimization=?4 AND verdict NOT IN ('workload_changed','unversioned') ORDER BY episode DESC LIMIT 1", (project,o.metric,o.workload,o.optimization), |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,i64>(2)?)))
            .optional().map_err(sql)?;
        if let Some((task, state, last)) = prior {
            if state=="running" && let Some(id)=recovery::resume(tx,project,&task,&o,now)? { changed.push(id); }
            if state=="queued" {
                recovery::refresh(tx,project,&task,&o,now)?;
                if o.optimization && super::experiment_review::missing(tx,&task)? {
                    critique(tx,project,&task,&o,now)?;
                }
            }
            let retry=state=="unpublished" && recovery::retry(tx,&task,&o)?;
            if !retry && state != "recurred" && !(state == "recovered" && o.at > last) { continue; }
        }
        changed.extend(commission(tx, project, o, now)?);
    }
    Ok(changed)
}

pub(super) fn report(tx: &Transaction, project: &str) -> Result<Vec<Value>, String> {
    rows(tx, "SELECT x.metric,t.slug,t.status,x.baseline,x.goal,x.observed,x.samples,x.candidate,x.verdict,t.archived_at,x.evidence_at,x.workload,x.optimization,x.saved_seconds,
        (SELECT slug FROM tasks WHERE id=x.published_task AND id!=x.task),
        (SELECT sum(budget_used) FROM supervisor_experiment_runs WHERE task=x.task),x.revised_workload,
        CASE WHEN v.task IS NOT NULL THEN coalesce(v.decision,CASE WHEN c.status IN ('DONE','FAILED')
            OR c.archived_at IS NOT NULL THEN 'incomplete' ELSE 'pending' END) END,c.slug,
        x.resumed_at,x.submitted_sha,
        (SELECT json_extract(e.data,'$.origin.log') FROM events e WHERE e.rowid=x.creation_event AND e.task=x.task)
        FROM supervisor_experiments x JOIN tasks t ON t.id=x.task AND t.project=x.project
        LEFT JOIN supervisor_reviews v ON v.rowid=(SELECT max(rowid) FROM supervisor_reviews WHERE source=x.task)
        LEFT JOIN tasks c ON c.id=v.task
        WHERE x.project=?1 ORDER BY x.episode DESC LIMIT 50", [project], |r| Ok(json!({
            "metric":r.get::<_,String>(0)?, "task":r.get::<_,String>(1)?, "status":r.get::<_,String>(2)?,
            "baseline":r.get::<_,f64>(3)?, "goal":r.get::<_,f64>(4)?, "observed":r.get::<_,Option<f64>>(5)?,
            "samples":r.get::<_,i64>(6)?, "commit":r.get::<_,Option<String>>(7)?, "verdict":r.get::<_,String>(8)?,
            "archived":r.get::<_,Option<i64>>(9)?.is_some(), "evidence_at":r.get::<_,i64>(10)?, "workload":r.get::<_,String>(11)?,
            "optimization":r.get::<_,bool>(12)?, "saved_seconds":r.get::<_,Option<f64>>(13)?,
            "revised":r.get::<_,Option<String>>(16)?, "review":r.get::<_,Option<String>>(17)?,
            "critic":r.get::<_,Option<String>>(18)?, "resumed":r.get::<_,Option<i64>>(19)?,
            "submitted":r.get::<_,Option<String>>(20)?, "log":r.get::<_,Option<String>>(21)?,
            "via":r.get::<_,Option<String>>(14)?, "effort":r.get::<_,Option<i64>>(15)?
        })))
}

/// Measured work may improve the implementation, never change the judge or its authority.
pub(super) fn protected(path: &str) -> bool {
    let code = path.starts_with("terminumd/src/") || path.starts_with("web/static/") || path.starts_with("ui/src/");
    !code || ["terminumd/src/auth", "terminumd/src/roles", "terminumd/src/integrate", "terminumd/src/dispatcher",
        "terminumd/src/tasks/", "terminumd/src/supervisor/experiment", "terminumd/src/supervisor/settings",
        "terminumd/src/supervisor/probe_gate", "terminumd/src/supervisor/probe_watch", "terminumd/src/supervisor/probes", "terminumd/src/supervisor/task_policy",
        "web/static/kanbanauto", "web/static/supervisor"].iter().any(|prefix| path.starts_with(prefix))
}

pub(crate) fn guard(store: &crate::tasks::store::Store, project:&str, tasks:&[String],
    repo:&std::path::Path, base:&str, head:&str) -> Result<(),String>
{
    super::experiment_review::check(store,project,tasks,repo,base,head,None).map(drop)
}

#[path="experiment_recovery.rs"]
mod recovery;

#[cfg(test)]
#[path="experiment_tests.rs"]
mod tests;
