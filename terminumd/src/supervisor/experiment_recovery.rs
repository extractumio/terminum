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
        JOIN events src ON src.rowid=x.creation_event AND src.task=t.id AND src.author=?2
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
