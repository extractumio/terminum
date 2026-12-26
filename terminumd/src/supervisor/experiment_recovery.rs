// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-315. An untouched repair may clear before an agent takes it.
use super::{Gate, Sample, Transaction, ops, recent_pair, rows, sql};

fn proof<'a>(gate: &'a Gate, metric: &str, workload: &str, episode: i64, commit: &str,
             created: i64, now: i64) -> Option<(&'a Sample, &'a Sample)> {
    let [prior @ .., a, b] = gate.samples.get(metric)?.as_slice() else { return None };
    if !recent_pair(a, b, now) || a.at <= created || a.workload != workload || a.value != 0. || b.value != 0. {
        return None;
    }
    let failure = prior.iter().find(|s| s.at == episode)?;
    if failure.value != 1. || failure.commit != commit || failure.workload != workload { return None; }
    let index = |sha: &str| gate.history.iter().position(|s| s == sha);
    let first = index(&a.commit)?;
    for red in prior.iter().filter(|s| s.at >= episode && s.value != 0.) {
        if first > index(&red.commit)? { return None; }
    }
    (index(&b.commit)? <= first).then_some((a, b))
}

pub(super) fn recover(tx: &Transaction, project: &str, gate: &Gate, now: i64)
    -> Result<Vec<String>, String>
{
    let by = crate::roles::supervisor::user(project);
    let queued = rows(tx, "SELECT t.slug,x.metric,x.workload,x.episode,json_extract(src.data,'$.failure_commit'),t.created_at,t.id
        FROM supervisor_experiments x JOIN tasks t ON t.id=x.task AND t.project=x.project
        JOIN events src ON src.rowid=(SELECT min(rowid) FROM events WHERE task=t.id AND author=?2
            AND kind='comment' AND json_type(data,'$.failure_commit')='text')
        WHERE x.project=?1 AND x.verdict='queued' AND NOT x.optimization AND NOT x.red_target
          AND x.started IS NULL AND x.submitted_sha IS NULL AND x.candidate IS NULL
          AND x.metric GLOB '*.failure' AND x.workload<>'' AND json_type(src.data,'$.failure_commit')='text'
          AND t.status='TODO' AND t.type='Bug' AND t.severity='P1' AND t.archived_at IS NULL
          AND t.owner=?2 AND t.parent IS NULL AND t.session_key IS NULL AND t.agent IS NULL
          AND t.updated_at=t.created_at AND t.budget_seconds=1800
          AND EXISTS (SELECT 1 FROM events WHERE task=t.id AND author=?2 AND kind='made')
          AND NOT EXISTS (SELECT 1 FROM events WHERE task=t.id AND (rowid>x.creation_event OR edited_at IS NOT NULL))
          AND NOT EXISTS (SELECT 1 FROM tasks WHERE parent=t.id)
          AND NOT EXISTS (SELECT 1 FROM task_links WHERE task=t.id OR other=t.id)
          AND NOT EXISTS (SELECT 1 FROM run_tasks WHERE task=t.id)", (project,&by),
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,
                r.get::<_,i64>(3)?,r.get::<_,String>(4)?,r.get::<_,i64>(5)?,r.get::<_,String>(6)?)))?;
    let mut closed = Vec::new();
    for (id,metric,workload,episode,commit,created,key) in queued {
        let Some((a,b)) = proof(gate,&metric,&workload,episode,&commit,created,now) else { continue };
        if crate::dispatcher::waits::protecting(tx,&key)?.is_some() { continue; }
        let reason = format!("{metric} recovered without a repair. Workload {workload} passed at {} on {} and at {} on {}.",
            a.at, a.commit, b.at, b.commit);
        tx.execute("UPDATE supervisor_experiments SET verdict='recovered',observed=0,samples=2,evidence_at=?2
            WHERE task=?1", (&key,b.at)).map_err(sql)?;
        ops::move_marked(tx, &by, &id, "DONE", Some(("recovered",&reason)), now)?;
        closed.push(id);
    }
    Ok(closed)
}

// AC-315. A revised direct failure must travel with the exact runner evidence.
// Never rewrite a task somebody has taken, annotated or edited.
fn record(tx:&Transaction,project:&str,key:&str,o:&super::Opportunity,now:i64)->Result<(),String> {
    let by=crate::roles::supervisor::user(project);
    let Some(origin)=o.origin else {return Ok(())};
    let source=serde_json::json!({"failure_commit":o.commit,"origin":origin});
    let note=format!("Latest direct failure supersedes earlier evidence. Repair only {} at {} on {}. {}",
        o.metric,o.at,o.commit,o.instructions());
    ops::log(tx,key,&by,"comment",&note,Some(&source),now)?;
    tx.execute("UPDATE supervisor_experiments SET creation_event=(SELECT max(rowid) FROM events WHERE task=?1)
        WHERE task=?1",[key]).map(drop).map_err(sql)
}

pub(super) fn refresh(tx:&Transaction,project:&str,key:&str,o:&super::Opportunity,now:i64)->Result<(),String> {
    if o.origin.is_some() && tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_experiments x JOIN events e
        ON e.rowid=x.creation_event AND e.task=x.task WHERE x.task=?1 AND NOT x.red_target
        AND json_extract(e.data,'$.failure_commit') IS NOT ?2
        AND NOT EXISTS (SELECT 1 FROM events WHERE task=x.task AND (rowid>x.creation_event OR edited_at IS NOT NULL)))",
        (key,o.commit),|r|r.get::<_,bool>(0)).map_err(sql)? {
        record(tx,project,key,o,now)?;
        // Keep the original episode immutable. Recovery still needs its own pinned failure.
    }
    tx.execute("UPDATE supervisor_experiments SET evidence_at=?2 WHERE task=?1 AND NOT red_target",
        (key,o.at)).map(drop).map_err(sql)
}

// A detached measured P1 may get one additional Dispatcher run. A withdrawn
// change, owner intervention, linked session or unresolved critique stops it.
pub(super) fn resume(tx:&Transaction,project:&str,key:&str,o:&super::Opportunity,now:i64)->Result<Option<String>,String> {
    use rusqlite::OptionalExtension;
    if o.origin.is_none() {return Ok(None);}
    let id:Option<String>=tx.query_row("SELECT t.slug FROM supervisor_experiments x JOIN tasks t ON t.id=x.task
        WHERE x.task=?1 AND x.project=?2 AND t.project=?2 AND x.resumed_at IS NULL AND x.started IS NOT NULL
          AND x.submitted_sha IS NOT NULL AND x.candidate IS NULL AND NOT x.optimization AND NOT x.red_target
          AND t.status='IN PROGRESS' AND t.archived_at IS NULL AND t.session_key IS NULL AND t.parent IS NULL
          AND t.severity='P1' AND t.budget_seconds=1800 AND t.agent IS NULL AND t.updated_at<=?3
          AND (SELECT count(*) FROM run_tasks WHERE task=t.id)=1
          AND EXISTS (SELECT 1 FROM run_tasks m JOIN runs r ON r.id=m.run WHERE m.task=t.id
              AND r.started_how='auto' AND r.state='closed')
          AND EXISTS (SELECT 1 FROM events e WHERE e.task=t.id AND e.author='dispatcher' AND e.kind='comment'
              AND json_extract(e.data,'$.left') IN ('red','conflict') AND e.at BETWEEN x.started AND min(?3,?4)
              AND NOT EXISTS (SELECT 1 FROM events f WHERE f.task=t.id AND f.rowid>e.rowid AND f.kind NOT IN ('told','session','why')))
          AND NOT EXISTS (SELECT 1 FROM events e LEFT JOIN users u ON u.id=e.author WHERE e.task=t.id
              AND (e.edited_at IS NOT NULL OR (e.rowid>x.creation_event AND (u.kind='human' OR e.kind IN ('edit','answer','project')))))
          AND NOT EXISTS (SELECT 1 FROM supervisor_reviews WHERE source=x.task AND decision IS NOT 'approve')
          AND NOT EXISTS (SELECT 1 FROM integration_entries WHERE task=t.id)
          AND NOT EXISTS (SELECT 1 FROM tasks WHERE parent=t.id)
          AND NOT EXISTS (SELECT 1 FROM task_links WHERE task=t.id OR other=t.id)",
        (key,project,now-super::DAY,o.at),|r|r.get(0)).optional().map_err(sql)?;
    let Some(id)=id else {return Ok(None)};
    if crate::dispatcher::waits::protecting(tx,key)?.is_some() {return Ok(None);}
    let by=crate::roles::supervisor::user(project);
    ops::move_marked(tx,&by,&id,"TODO",Some(("resume","Returned integration remains broken. Resume once on this task, resolve the return and resubmit.")),now)?;
    record(tx,project,key,o,now)?;
    tx.execute("UPDATE supervisor_experiments SET resumed_at=?2,evidence_at=?3,verdict='queued' WHERE task=?1",
        (key,now,o.at)).map_err(sql)?;
    Ok(Some(id))
}

pub(super) fn retry(tx:&Transaction,key:&str,o:&super::Opportunity)->Result<bool,String> {
    if o.origin.is_none() {return Ok(false);}
    tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_experiments x JOIN tasks t ON t.id=x.task
        WHERE x.task=?1 AND x.started IS NOT NULL AND x.episode<?2 AND t.updated_at<?2 AND x.resumed_at IS NULL
          AND NOT EXISTS (SELECT 1 FROM events e JOIN users u ON u.id=e.author WHERE e.task=t.id AND u.kind='human')
          AND NOT EXISTS (SELECT 1 FROM integration_entries WHERE project=x.project AND commit_sha=x.submitted_sha)
          AND (SELECT count(*) FROM supervisor_experiments b WHERE b.project=x.project AND b.metric=x.metric
               AND b.workload=x.workload AND b.verdict='unpublished')=1)",(key,o.at),|r|r.get(0)).map_err(sql)
}
