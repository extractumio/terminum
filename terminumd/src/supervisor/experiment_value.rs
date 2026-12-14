// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-302. Count distinct signals and measured work, including unpriced attempts.
use rusqlite::Transaction;
use serde_json::{Value, json};

use crate::tasks::ops::{rows, sql};
use super::{DAY, experiments, outcomes::LATEST, probes};

pub(super) fn read(tx: &Transaction, project: &str, at: i64) -> Result<Value, String> {
    let start = at - 30 * DAY;
    let (total, useful, unjudged): (i64,i64,i64) = tx.query_row(&format!("WITH assessed AS (
        SELECT s.fingerprint, count(*) FILTER (WHERE o.verdict='right') good,
            count(*) FILTER (WHERE o.verdict='wrong') bad
        FROM supervisor_signals s LEFT JOIN supervisor_actions a
          ON a.project=s.project AND a.fingerprint=s.fingerprint {LATEST}
        WHERE s.project=?1 AND s.first_seen BETWEEN ?2 AND ?3 AND s.state!='shadow'
        GROUP BY s.fingerprint)
        SELECT count(*), count(*) FILTER (WHERE good>0 AND bad=0),
          count(*) FILTER (WHERE good+bad=0) FROM assessed"),
        (project,start,at), |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(sql)?;
    let (attempts, verified, ci, wait): (i64,i64,f64,f64) = tx.query_row("SELECT count(*),
        count(*) FILTER (WHERE verdict='improved'),
        total(saved_seconds) FILTER (WHERE verdict='improved' AND metric!='integration.seconds'),
        total(saved_seconds) FILTER (WHERE verdict='improved' AND metric='integration.seconds')
        FROM supervisor_experiments WHERE project=?1 AND started BETWEEN ?2 AND ?3",
        (project,start,at), |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(sql)?;
    let runs = rows(tx,"SELECT DISTINCT r.id,r.budget_used FROM supervisor_experiments x
        JOIN run_tasks t ON t.task=x.task JOIN runs r ON r.id=t.run AND r.project=x.project
        WHERE x.project=?1 AND x.started BETWEEN ?2 AND ?3", (project,start,at),
        |r| Ok((r.get::<_,String>(0)?, r.get::<_,i64>(1)?)))?;
    let mut prices = std::collections::HashMap::<String,Option<f64>>::new();
    if !runs.is_empty() {
        let ids: Vec<_> = runs.iter().map(|(id,_)| id).collect();
        for u in super::spend::reports_for_runs(tx,project,start,at,Some(&ids))? {
            let price = prices.entry(u.run).or_insert(Some(0.));
            *price = price.zip(u.dollars).map(|(sum, cost)| sum + cost);
        }
    }
    let dollars: Option<f64> = runs.iter().map(|(id,_)| prices.get(id).copied().flatten()).sum();
    let expensive = probes::read(tx,project,probes::GATE,at)?
        .map(|(_,gate)| experiments::expensive(&gate,at)).unwrap_or_default();
    Ok(json!({
        "signals":total, "useful":useful, "unjudged":unjudged,
        "attempts":attempts, "verified":verified, "ci_seconds":ci, "wait_seconds":wait,
        "agent_seconds":runs.iter().map(|(_,s)| *s).sum::<i64>(), "runs":runs.len(),
        "dollars":dollars.filter(|_| !runs.is_empty()), "expensive":expensive,
        "blockers":blockers(tx,project,at)?
    }))
}

fn blockers(tx: &Transaction, project: &str, at: i64) -> Result<Vec<Value>, String> {
    rows(tx,"SELECT t.slug, count(DISTINCT b.waiting) AS impact, max(b.ci)
        FROM supervisor_blocked_work b JOIN tasks t ON t.id=b.blocker AND t.project=?1
        WHERE b.project=?1 AND t.status='TODO' AND t.archived_at IS NULL AND t.severity='P1' AND t.created_at<=?2
        GROUP BY t.id ORDER BY impact DESC,t.created_at LIMIT 10", (project,at-DAY),
        |r| Ok(json!({"task":r.get::<_,String>(0)?,"waiting":r.get::<_,i64>(1)?,"ci":r.get::<_,bool>(2)?})))
}
