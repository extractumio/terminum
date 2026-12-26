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
    let (attempts, verified, ci, wait,published,revised): (i64,i64,f64,f64,i64,i64) = tx.query_row("SELECT count(*),
        count(*) FILTER (WHERE verdict='improved'),
        total(saved_seconds) FILTER (WHERE verdict='improved' AND metric!='integration.seconds'),
        total(saved_seconds) FILTER (WHERE verdict='improved' AND metric='integration.seconds'),
        count(candidate), count(*) FILTER (WHERE verdict='healthy_revised')
        FROM supervisor_experiments WHERE project=?1 AND started BETWEEN ?2 AND ?3",
        (project,start,at), |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).map_err(sql)?;
    let runs = rows(tx,"SELECT DISTINCT r.id,r.budget_used FROM supervisor_experiments x
        JOIN supervisor_experiment_runs r ON r.task=x.task
        WHERE x.project=?1 AND (x.started BETWEEN ?2 AND ?3 OR EXISTS (
            SELECT 1 FROM supervisor_reviews v JOIN run_tasks m ON m.task=v.task JOIN tasks c ON c.id=v.task
            WHERE v.source=x.task AND m.run=r.id AND c.created_at BETWEEN ?2 AND ?3))", (project,start,at),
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
    let latest = probes::read(tx,project,probes::GATE,at)?;
    let gate = latest.as_ref().map(|(_,g)| g);
    let expensive = gate.map(|g| experiments::expensive(tx,project,g,at)).transpose()?.unwrap_or_default();
    Ok(json!({
        "signals":total, "useful":useful, "unjudged":unjudged,
        "published":published, "revised":revised, "attempts":attempts, "verified":verified, "ci_seconds":ci, "wait_seconds":wait,
        "agent_seconds":runs.iter().map(|(_,s)| *s).sum::<i64>(), "runs":runs.len(),
        "dollars":dollars.filter(|_| !runs.is_empty()), "expensive":expensive,
        "blockers":blockers(tx,project,at)?, "reviews":reviews(tx,project,at,gate)?
    }))
}

fn blockers(tx: &Transaction, project: &str, at: i64) -> Result<Vec<Value>, String> {
    rows(tx,"SELECT t.slug, count(DISTINCT b.waiting) AS impact, max(b.ci)
        FROM supervisor_blocked_work b JOIN tasks t ON t.id=b.blocker AND t.project=?1
        WHERE b.project=?1 AND t.status='TODO' AND t.archived_at IS NULL AND t.severity='P1' AND t.created_at<=?2
        GROUP BY t.id ORDER BY impact DESC,t.created_at LIMIT 10", (project,at-DAY),
        |r| Ok(json!({"task":r.get::<_,String>(0)?,"waiting":r.get::<_,i64>(1)?,"ci":r.get::<_,bool>(2)?})))
}

// AC-303. Titles can select evidence for a human. They cannot authorize a transition.
pub(crate) fn nightly(title: &str) -> Option<(&str,&str)> {
    let title = title.strip_prefix("bug: ").unwrap_or(title);
    let (step, rest) = title.strip_prefix("the nightly full run is red at ")?.split_once(" on ")?;
    let pin = rest.strip_suffix(" (p1)").unwrap_or(rest);
    (super::probe_gate::tracked(step) && pin.len()==9 && pin.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some((step,pin))
}

fn review(title:&str, since:i64, now:i64, gate:Option<&super::probe_gate::Gate>) -> Value {
    let lower=title.to_ascii_lowercase();
    let nightly=nightly(&lower);
    let external=lower.contains("ci on main");
    let steps=if external { super::probe_gate::related_steps(&lower) }
        else { nightly.into_iter().map(|(step,_)| step).collect() };
    let mut checks=Vec::new();
    let mut suggest=false;
    if let Some(gate)=gate {
        for step in steps {
            let Some([..,a,b])=gate.samples.get(&format!("{step}.failure")).map(Vec::as_slice) else { continue };
            if a.at<=since || !experiments::recent_pair(a,b,now) { continue; }
            let green=a.value==0. && b.value==0.;
            if let Some((_,pin))=nightly && green {
                let mut matching=gate.history.iter().enumerate().filter(|(_,sha)| sha.starts_with(pin));
                if let Some((index,_))=matching.next() && matching.next().is_none() {
                    suggest=[a,b].iter().all(|s| gate.history[..=index].contains(&s.commit));
                }
            }
            checks.push(json!({"step":step,"green":green,"first":a.at,"last":b.at,"commit":b.commit}));
        }
    }
    json!({"checks":checks,"suggest":suggest,"external":external})
}

fn reviews(tx:&Transaction, project:&str, now:i64, gate:Option<&super::probe_gate::Gate>) -> Result<Vec<Value>,String> {
    rows(tx,"WITH stale AS (
        SELECT coalesce(t.slug,t.id) AS slug,t.title,max(t.updated_at,coalesce((SELECT max(at) FROM events WHERE task=t.id),0)) AS activity
        FROM tasks t WHERE t.project=?1 AND t.severity='P1' AND t.status='TODO'
          AND t.archived_at IS NULL AND t.updated_at<=?2 AND t.session_key IS NULL
          AND NOT EXISTS (SELECT 1 FROM project_integration WHERE project=t.project AND red_bug=t.id)
    ) SELECT slug,title,activity FROM stale WHERE activity<=?2 ORDER BY activity,slug LIMIT 50",
        (project,now-DAY), |r| {
            let since=r.get(2)?;
            let title:String=r.get(1)?;
            let mut item=review(&title,since,now,gate);
            item["task"]=json!(r.get::<_,String>(0)?);
            item["title"]=json!(title);
            item["days"]=json!((now-since)/DAY);
            Ok(item)
        })
}

#[test]
fn ac303_only_the_matching_nightly_can_suggest_closure() {
    use super::probe_gate::{Gate,Sample};
    let sample=|at| Sample { origin:None, at,commit:"b".repeat(40),value:0.,workload:"c".repeat(16)};
    let mut gate=Gate {since:0,nightly_since:None,events:vec![],history:vec!["b".repeat(40),"a".repeat(40)],
        samples:[("panel.failure".into(),vec![sample(DAY),sample(2*DAY)])].into()};
    let title="Bug: the nightly full run is red at panel on aaaaaaaaa (P1)";
    let check=|title:&str,since,gate:&Gate| review(title,since,2*DAY,Some(gate));
    assert_eq!(check(title,0,&gate)["suggest"],true);
    assert_eq!(check(title,DAY,&gate)["suggest"],false);
    let ci=check("Bug: CI on main is red in e2e_panel and e2e_live",0,&gate);
    assert_eq!(ci["checks"][0]["green"],true);
    assert_eq!(ci["suggest"],false);
    assert_eq!(check(&format!("{title} and CI on main is red in e2e_live"),0,&gate)["suggest"],false);
    assert_eq!(super::probe_gate::related_steps("e2e_live").len(),4);
    gate.samples.get_mut("panel.failure").unwrap()[0].value=1.;
    assert_eq!(check(title,0,&gate)["suggest"],false);
}
