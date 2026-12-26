// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use super::*;

#[path="experiment_loop_tests.rs"]
mod lifecycle;
use super::super::{engine_tests::{Fixture, NOW, PROJECT}, register_tests};
use crate::tasks::auto;

fn fixture(name: &str) -> Fixture {
    let f = Fixture::new(name);
    register_tests::enabled(&f,json!({}));
    f.agent("worker");
    f.write("UPDATE projects SET auto_on=1,auto_mode='order',auto_default='worker',auto_wait_minutes=0,
        auto_severities='[\"P0\"]' WHERE id=?1", [PROJECT]);
    f.write("INSERT INTO project_integration(project,is_on,target,check_line,publish_line,after_line,
        batch_most,check_minutes,agent_budget_minutes,red_rounds_most,prompt)
        VALUES (?1,1,'main','check','','',1,20,20,1,'')",[PROJECT]);
    f
}

fn sample(at: i64, value: f64) -> Sample {
    Sample { origin:None, at, value, workload:"a".repeat(16), commit:"a".repeat(40)}
}

fn published_batch(f:&Fixture) {
    f.write("INSERT INTO integration_batches (id,project,number,tasks,base_sha,candidate_sha,state,created_at)
        VALUES(1,?1,1,'[]','base',?2,'published',?3)",(PROJECT,"b".repeat(40),NOW));
}

fn gate() -> Gate {
    Gate { since:NOW-DAY,nightly_since:None,events:vec![],history:vec!["a".repeat(40),"b".repeat(40)],
        samples:[("panel.failure".to_string(),vec![sample(NOW-DAY,1.),sample(NOW,1.)])].into() }
}

#[test]
fn ac298_one_attempt_rechecks_consent_scope_and_freshness() {
    let f=fixture("improve-pick");
    f.store.with(|tx| {
        let g=gate();
        assert!(observe(tx,PROJECT,&g,NOW)?.is_empty());
        let switch=|on:bool|tx.execute("UPDATE projects SET auto_improve=?1 WHERE id=?2",(on,PROJECT)).map_err(sql);
        switch(true)?;
        let slug=observe(tx,PROJECT,&g,NOW)?.pop().unwrap();
        assert!(observe(tx,PROJECT,&g,NOW)?.is_empty());
        let c=auto::candidates(tx,PROJECT,&auto::setting(tx,PROJECT)?,NOW,None)?;
        assert_eq!(c.len(),1);
        assert_eq!(c[0].id,slug);
        let key=&c[0].key;
        assert!(!allowed(tx,PROJECT,key,NOW+3*DAY)?);
        let mut recovered=gate();
        recovered.samples.get_mut("panel.failure").unwrap().push(sample(NOW+1,0.));
        observe(tx,PROJECT,&recovered,NOW+1)?;
        assert!(!allowed(tx,PROJECT,key,NOW+1)?);
        observe(tx,PROJECT,&g,NOW)?;
        switch(false)?;
        assert!(!allowed(tx,PROJECT,key,NOW)?);
        switch(true)?;
        ops::log(tx,key,"human","comment","Stop",None,NOW)?;
        assert!(!allowed(tx,PROJECT,key,NOW)?);
        Ok(())
    }).unwrap();
}

#[test]
fn ac298_published_candidate_requires_fresh_comparable_evidence() {
    let f=fixture("improve-result");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    let mut g=gate();
    let task=f.store.with(|tx| {
        let id=observe(tx,PROJECT,&g,NOW)?.pop().unwrap();
        let key=ops::get(tx,&id)?.key;
        started(tx,&key,NOW)?;
        assert!(!allowed(tx,PROJECT,&key,NOW)?);
        Ok(key)
    }).unwrap();
    f.transition(&task,NOW+1,"TODO","DONE");
    published_batch(&f);
    f.event(&task,NOW+1,"dispatcher","comment","",Some(json!({"left":"landed","batch":1,"commit":"c".repeat(40)})));
    f.store.with(|tx| {
        for (i,(value,expected)) in [(0.,"insufficient_data"),(0.,"improved"),(1.,"improved"),(1.,"recurred")].into_iter().enumerate() {
            g.samples.get_mut("panel.failure").unwrap().push(sample(NOW+2+i as i64,value));
            evaluate(tx,PROJECT,&g)?;
            let result=&report(tx,PROJECT)?[0];
            assert_eq!(result["commit"],"b".repeat(40));
            assert_eq!(result["verdict"],expected);
        }
        Ok(())
    }).unwrap();
}

#[test]
fn ac298_slowdown_requires_a_baseline_and_two_material_misses() {
    let mut s=vec![sample(NOW-5,10.),sample(NOW-4,9.),sample(NOW-3,11.),sample(NOW-2,18.)];
    assert!(opportunity("echo_ms",&s,NOW).is_none());
    s.push(sample(NOW,17.));
    assert_eq!(opportunity("echo_ms",&s,NOW).unwrap().goal,11.);
    assert!(opportunity("test.seconds",&s,NOW).is_none());
}

#[test]
fn ac298_protected_measurements_and_failed_checks() {
    assert!(protected("scripts/bench_echo.py"));
    assert!(protected("terminumd/src/tasks/auto.rs"));
    assert!(!protected("terminumd/src/supervisor/impact.rs"));
    let mut g=gate();
    g.samples.insert("panel.seconds".into(),vec![sample(NOW-1,9.),sample(NOW,8.)]);
    g.samples.insert("panel.failure".into(),vec![sample(NOW-1,0.),sample(NOW,0.)]);
    assert!(clean_pair(&g,"panel.seconds"));
    g.samples.get_mut("panel.failure").unwrap().push(sample(NOW+1,1.));
    assert!(!clean_pair(&g,"panel.seconds"));
}

#[test]
fn ac298_a_failed_check_and_a_newer_good_reading_cancel_admission() {
    let f = fixture("improve-lost");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    f.store.with(|tx| {
        let slug=observe(tx,PROJECT,&gate(),NOW)?.pop().unwrap();
        let task=ops::get(tx,&slug)?;
        assert!(allowed(tx,PROJECT,&task.key,NOW)?);
        invalidate(tx,PROJECT)?;
        assert!(!allowed(tx,PROJECT,&task.key,NOW+1)?);
        Ok(())
    }).unwrap();
}

#[test]
fn ac298_reuse_only_the_confirmed_dispatcher_bug() {
    let f=fixture("improve-red");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    f.store.with(|tx| {
        let previous=observe(tx,PROJECT,&gate(),NOW)?.pop().unwrap();
        let mut clean=gate();
        clean.samples.get_mut("panel.failure").unwrap().extend([sample(NOW+1,0.),sample(NOW+2,0.)]);
        assert_eq!(observe(tx,PROJECT,&clean,NOW+2)?,[previous]);
        let t=ops::create(tx,"dispatcher",NewTask{title:"Bug: main red".into(),severity:Some("P1".into()),..Default::default()},NOW)?;
        tx.execute("UPDATE project_integration SET red_bug=?1 WHERE project=?2",(&t.key,PROJECT)).map_err(sql)?;
        confirmed_red(tx,PROJECT,&t.key,&["unrecognized".into()],NOW)?;
        assert!(!measured(tx,&t.key)?);
        confirmed_red(tx,PROJECT,&t.key,&["panel".into()],NOW+3)?;
        assert!(allowed(tx,PROJECT,&t.key,NOW)?);
        assert_eq!(report(tx,PROJECT)?[0]["task"],t.id);
        Ok(())
    }).unwrap();
}

#[test]
fn ac302_changed_workload_does_not_authorize_or_verify_a_repair() {
    let f=fixture("changed-work");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    let mut g=gate();
    let key=f.store.with(|tx| {
        let id=observe(tx,PROJECT,&g,NOW)?.pop().unwrap();
        let key=ops::get(tx,&id)?.key;
        let s=g.samples.get_mut("panel.failure").unwrap();
        for row in s { row.workload="b".repeat(16); }
        assert!(observe(tx,PROJECT,&g,NOW)?.is_empty());
        assert!(!allowed(tx,PROJECT,&key,NOW)?);
        Ok(key)
    }).unwrap();
    f.transition(&key,NOW+1,"TODO","DONE");
    published_batch(&f);
    f.event(&key,NOW+1,"dispatcher","comment","",Some(json!({"left":"landed","batch":1})));
    f.store.with(|tx| {
        for (i,row) in g.samples.get_mut("panel.failure").unwrap().iter_mut().enumerate() {
            row.value=0.;
            row.at=NOW+2+i as i64;
        }
        let last=g.samples.get_mut("panel.failure").unwrap().pop().unwrap();
        evaluate(tx,PROJECT,&g)?;
        assert_eq!(report(tx,PROJECT)?[0]["verdict"],"workload_changed");
        g.samples.get_mut("panel.failure").unwrap().push(last);
        evaluate(tx,PROJECT,&g)?;
        let result=report(tx,PROJECT)?.remove(0);
        assert_eq!(result["verdict"],"healthy_revised");
        assert_eq!(result["saved_seconds"],Value::Null);
        Ok(())
    }).unwrap();
    let mut samples=vec![];
    for (i,v) in [21.,21.,21.,52.,51.].into_iter().enumerate() {
        let mut row=sample(NOW-4+i as i64,v);
        if i>=3 { row.workload="b".repeat(16); }
        samples.push(row);
    }
    assert!(opportunity("panel.seconds",&samples,NOW).is_none());
    for row in &mut samples { row.workload.clear(); }
    assert!(opportunity("panel.seconds",&samples,NOW).is_none());
}

#[test]
fn ac302_expensive_stable_work_requires_opt_in_and_counts_only_the_first_verified_pair() {
    let f=fixture("stable-cost");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    let mut g=gate();
    g.samples.clear();
    g.samples.insert("integration.seconds".into(),(0..5).map(|i| sample(NOW-4+i,600.)).collect());
    let key=f.store.with(|tx| {
        assert_eq!(expensive(tx,PROJECT,&g,NOW)?[0]["goal"],510.);
        assert!(observe(tx,PROJECT,&g,NOW)?.is_empty());
        tx.execute("UPDATE projects SET auto_optimize=1,auto_improve=0 WHERE id=?1",[PROJECT]).map_err(sql)?;
        let slug=observe(tx,PROJECT,&g,NOW)?.pop().unwrap();
        let key=ops::get(tx,&slug)?.key;
        assert!(!allowed(tx,PROJECT,&key,NOW)?);
        let review:String=tx.query_row("SELECT task FROM supervisor_reviews WHERE source=?1",[&key],|r|r.get(0)).map_err(sql)?;
        let picks=auto::candidates(tx,PROJECT,&auto::setting(tx,PROJECT)?,NOW,None)?;
        assert_eq!(picks.len(),1);
        assert_eq!(picks[0].key,review);
        tx.execute("UPDATE supervisor_reviews SET decision='approve' WHERE task=?1",[&review]).map_err(sql)?;
        tx.execute("UPDATE tasks SET status='DONE' WHERE id=?1",[&review]).map_err(sql)?;
        assert!(allowed(tx,PROJECT,&key,NOW)?);
        ops::create(tx,"human",NewTask {title:"Unrelated work".into(),severity:Some("P2".into()),
            project:Some(PROJECT.into()),..Default::default()},NOW)?;
        let picks=auto::candidates(tx,PROJECT,&auto::setting(tx,PROJECT)?,NOW,None)?;
        assert_eq!(picks.len(),1);
        assert_eq!(picks[0].id,slug);
        tx.execute("UPDATE projects SET auto_optimize=0 WHERE id=?1",[PROJECT]).map_err(sql)?;
        assert!(!allowed(tx,PROJECT,&key,NOW)?);
        started(tx,&key,NOW)?;
        Ok(key)
    }).unwrap();
    f.run(&key,"attempt","worker",NOW);
    f.write("UPDATE runs SET budget_used=90 WHERE id='attempt'",[]);
    f.transition(&key,NOW+1,"TODO","DONE");
    published_batch(&f);
    f.event(&key,NOW+1,"dispatcher","comment","",Some(json!({"left":"landed","batch":1})));
    f.store.with(|tx| {
        for (i,v) in [500.,490.,450.].into_iter().enumerate() {
            g.samples.get_mut("integration.seconds").unwrap().push(sample(NOW+2+i as i64,v));
            evaluate(tx,PROJECT,&g)?;
            let value=super::super::experiment_value::read(tx,PROJECT,NOW+10)?;
            assert_eq!(value["wait_seconds"],if i==0 {0.} else {210.});
            assert_eq!(value["agent_seconds"],90);
            assert!(value["dollars"].is_null());
        }
        // A delayed sweep with all three samples still credits the first pair.
        tx.execute("UPDATE supervisor_experiments SET verdict='insufficient_data',saved_seconds=NULL",[]).map_err(sql)?;
        evaluate(tx,PROJECT,&g)?;
        assert_eq!(report(tx,PROJECT)?[0]["saved_seconds"],210.);
        Ok(())
    }).unwrap();
}

#[test]
fn ac302_stalled_p1_with_dependents_precedes_peers_only_within_approved_severity() {
    let f=fixture("blocked");
    for id in ["peer","blocker","waiting"] { f.task(id,Some("Bug"),"P1","TODO",NOW-2*DAY); }
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    f.write("INSERT INTO task_links (task,kind,other,place) VALUES ('waiting','blocked_by','blocker',0)",[]);
    f.write("UPDATE tasks SET slug='API-' || number",[]);
    f.write("UPDATE tasks SET rank=20 WHERE id='blocker'",[]);
    f.store.with(|tx| {
        assert!(auto::candidates(tx,PROJECT,&auto::setting(tx,PROJECT)?,NOW,None)?.is_empty());
        assert_eq!(super::super::experiment_value::read(tx,PROJECT,NOW)?["blockers"][0]["waiting"],1);
        tx.execute("UPDATE projects SET auto_severities='[\"P1\"]' WHERE id=?1",[PROJECT]).map_err(sql)?;
        let available=auto::candidates(tx,PROJECT,&auto::setting(tx,PROJECT)?,NOW,None)?;
        assert_eq!(available[0].key,"blocker");
        tx.execute("UPDATE tasks SET status='DONE' WHERE id='waiting'",[]).map_err(sql)?;
        assert_eq!(auto::candidates(tx,PROJECT,&auto::setting(tx,PROJECT)?,NOW,None)?[0].key,"peer");
        assert_eq!(super::super::experiment_value::read(tx,PROJECT,NOW)?["blockers"],json!([]));
        Ok(())
    }).unwrap();
}

#[test]
fn ac302_stale_ci_requires_a_held_entry_and_untouched_dispatcher_bug_even_without_gate_file() {
    let f=fixture("held-ci");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    f.task("waiting",Some("Bug"),"P2","INTEGRATION",NOW-DAY);
    f.store.with(|tx| {
        let t=ops::create(tx,"dispatcher",NewTask{title:"Bug: red".into(),severity:Some("P1".into()),..Default::default()},NOW-2*DAY)?;
        tx.execute("UPDATE project_integration SET red_bug=?1 WHERE project=?2",(&t.key,PROJECT)).map_err(sql)?;
        assert!(!recheck_stalled(tx,PROJECT,&t.key,NOW)?);
        tx.execute("INSERT INTO integration_entries(task,project,commit_sha,result,author,queued_at,stage)
            VALUES('waiting',?1,'sha','{}','human',?2,?3)",(PROJECT,NOW-DAY,crate::integrate::red_target::HELD)).map_err(sql)?;
        assert!(recheck_stalled(tx,PROJECT,&t.key,NOW)?);
        ops::log(tx,&t.key,"human","comment","Stop",None,NOW-DAY)?;
        assert!(!recheck_stalled(tx,PROJECT,&t.key,NOW)?);
        Ok(())
    }).unwrap();
}

#[test]
fn ac302_a_fresh_regression_can_replace_unstarted_superseded_evidence() {
    let f=fixture("fresh-workload");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    f.store.with(|tx| {
        let mut g=gate();
        let old=observe(tx,PROJECT,&g,NOW)?.pop().unwrap();
        for row in g.samples.get_mut("panel.failure").unwrap() {
            row.workload="b".repeat(16);
            row.at+=2;
        }
        let new=observe(tx,PROJECT,&g,NOW+2)?.pop().unwrap();
        assert_ne!(old,new);
        assert!(!allowed(tx,PROJECT,&ops::get(tx,&old)?.key,NOW+2)?);
        assert!(allowed(tx,PROJECT,&ops::get(tx,&new)?.key,NOW+2)?);
        Ok(())
    }).unwrap();
}

#[test]
fn ac303_only_the_latest_full_submission_can_follow_a_reviewed_task() {
    let f=fixture("reviewed");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    f.task("review",Some("Bug"),"P1","DONE",NOW);
    f.task_in("other","foreign",Some("Bug"),"P1","DONE",NOW);
    f.write("UPDATE tasks SET slug='FIX-90' WHERE id='review'",[]);
    let mut g=gate();
    let task=f.store.with(|tx| {
        let id=observe(tx,PROJECT,&g,NOW)?.pop().unwrap();
        let key=ops::get(tx,&id)?.key;
        started(tx,&key,NOW)?;
        Ok(key)
    }).unwrap();
    published_batch(&f);
    let publish=|key,sha:String| f.event(key,NOW+1,"dispatcher","comment","",
        Some(json!({"left":"landed","batch":1,"commit":sha})));
    publish("review","d".repeat(40));
    f.store.with(|tx| {
        submitted(tx,&task,&"c".repeat(40))?;
        submitted(tx,&task,&"d".repeat(40))
    }).unwrap();
    f.transition(&task,NOW+1,"TODO","DONE");
    publish("review","c".repeat(40));
    publish("review","d".repeat(9));
    publish("foreign","d".repeat(40));
    let result=||f.store.with(|tx| Ok(report(tx,PROJECT)?.remove(0))).unwrap();
    assert_eq!(result()["verdict"],"unpublished");
    publish("review","d".repeat(40));
    f.run("review","extra","worker",NOW+1);
    f.write("INSERT INTO run_tasks (task,run) VALUES (?1,'extra')",[&task]);
    f.write("UPDATE runs SET budget_used=81 WHERE id='extra'",[]);
    f.store.with(|tx| {
        g.samples.insert("panel.failure".into(),vec![sample(NOW+2,0.),sample(NOW+3,0.)]);
        evaluate(tx,PROJECT,&g)?;
        let value=super::super::experiment_value::read(tx,PROJECT,NOW+10)?;
        assert_eq!(value["agent_seconds"],81);
        Ok(())
    }).unwrap();
    assert_eq!(result()["verdict"],"improved");
    assert_eq!(result()["effort"],81);
    assert_eq!(result()["commit"],"b".repeat(40));
    assert_ne!(result()["via"],Value::Null);
}

#[test]
fn ac303_preview_is_advisory_and_frequency_can_outweigh_duration() {
    let f=fixture("cost-ranking");
    f.write("UPDATE projects SET auto_optimize=1 WHERE id=?1",[PROJECT]);
    let mut g=gate();
    g.samples.clear();
    g.samples.insert("integration.seconds".into(),vec![sample(NOW-1,900.),sample(NOW,700.)]);
    f.store.with(|tx| {
        let options=expensive(tx,PROJECT,&g,NOW)?;
        assert_eq!(options[0]["ready"],false);
        assert_eq!(options[0]["weekly"],210.);
        assert!(observe(tx,PROJECT,&g,NOW)?.is_empty());
        for (metric,v) in [("panel.seconds",400.),("panel.failure",0.)] {
            g.samples.insert(metric.into(),(0..10).map(|i| sample(NOW-9+i,v)).collect());
        }
        let options=expensive(tx,PROJECT,&g,NOW)?;
        assert_eq!(options[0]["metric"],"panel.seconds");
        assert_eq!(options[0]["payback"],30);
        assert!(!observe(tx,PROJECT,&g,NOW)?.is_empty());
        Ok(())
    }).unwrap();
}

#[test]
fn ac303_closed_signals_are_history_but_reports_keep_their_own_lifetime() {
    let f=fixture("operational");
    f.task("old",Some("Bug"),"P1","TODO",NOW-3*DAY);
    f.write("UPDATE tasks SET slug='FIX-1' WHERE id='old'",[]);
    f.store.with(|tx| {
        let v=super::super::experiment_value::read(tx,PROJECT,NOW)?;
        assert_eq!(v["reviews"][0]["task"],"FIX-1");
        for (detector,id) in [("flow.rerun_after_done","old"),("flow.cost_outlier","FIX-1"),
                              ("flow.failed_repeat","old"),("reports.critical","old")] {
            super::super::signals::diagnostic(tx,PROJECT,detector,("task",id,"test"),&[],(2.,1.),NOW)?;
        }
        tx.execute("UPDATE tasks SET archived_at=?1 WHERE id='old'",[NOW]).map_err(sql)?;
        let n:i64=tx.query_row("SELECT count(*) FROM supervisor_signals WHERE state='resolved'",[],|r|r.get(0)).map_err(sql)?;
        assert_eq!(n,3);
        assert_eq!(super::super::experiment_value::read(tx,PROJECT,NOW)?["reviews"],json!([]));
        Ok(())
    }).unwrap();
}

// AC-315. Exercise admission, decision and task history in the same store as dispatch.
#[test]
fn ac315_direct_blocker_dispatches_once_and_recovers_without_credit() {
    let f = fixture("blocker-recovery");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    f.store.with(|tx| {
        let mut g = gate();
        g.samples = [(BLOCKER.into(),vec![sample(NOW,1.)])].into();
        assert!(observe(tx,PROJECT,&g,NOW+3*DAY)?.is_empty());
        let slug = observe(tx,PROJECT,&g,NOW)?.pop().unwrap();
        let task = ops::get(tx,&slug)?;
        assert_eq!(task.severity,"P1");
        assert_eq!(auto::candidates(tx,PROJECT,&auto::setting(tx,PROJECT)?,NOW,None)?[0].id,slug);
        assert!(observe(tx,PROJECT,&g,NOW)?.is_empty());
        for i in 1..=2 {
            g.samples.get_mut(BLOCKER).unwrap().push(sample(NOW+i,0.));
            let closed = observe(tx,PROJECT,&g,NOW+i)?;
            assert!(!allowed(tx,PROJECT,&task.key,NOW+i)?);
            if i==1 { assert!(closed.is_empty()); } else { assert_eq!(closed,[slug.as_str()]); }
        }
        assert_eq!(ops::get(tx,&slug)?.status,"DONE");
        assert!(observe(tx,PROJECT,&g,NOW+3)?.is_empty());
        let result = &report(tx,PROJECT)?[0];
        assert_eq!(result["verdict"],"recovered");
        assert!(result["saved_seconds"].is_null());
        let note:String=tx.query_row("SELECT text FROM events WHERE task=?1 AND kind='move'
            AND json_extract(data,'$.recovered')=1",[&task.key],|r|r.get(0)).map_err(sql)?;
        for at in [NOW+1,NOW+2] {
            assert!(note.contains(&format!("at {at} on {}", "a".repeat(40))));
        }
        g.samples.get_mut(BLOCKER).unwrap().truncate(1);
        assert!(observe(tx,PROJECT,&g,NOW+4)?.is_empty());
        g.samples.get_mut(BLOCKER).unwrap().push(sample(NOW+5,1.));
        assert_ne!(observe(tx,PROJECT,&g,NOW+5)?.pop().unwrap(),slug);
        Ok(())
    }).unwrap();
}

#[test]
fn ac315_recovery_requires_original_evidence_consent_and_no_intervention() {
    let f = fixture("strict-recovery");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    f.store.with(|tx| {
        let mut g=gate();
        let slug=observe(tx,PROJECT,&g,NOW)?.pop().unwrap();
        let task=ops::get(tx,&slug)?;
        let human=ops::create(tx,"human",NewTask {title:task.title.clone(),project:Some(PROJECT.into()),
            severity:Some("P1".into()),kind:Some("Bug".into()),..Default::default()},NOW)?;
        g.samples.get_mut("panel.failure").unwrap().extend([sample(NOW+1,0.),sample(NOW+2,0.)]);
        for (index, bad) in [(1,sample(NOW,0.)),(2,sample(NOW+1,1.)),
            (2,Sample{workload:"c".repeat(16),..sample(NOW+1,0.)}),
            (1,Sample{commit:"b".repeat(40),..sample(NOW,1.)}),
            (3,Sample{commit:"b".repeat(40),..sample(NOW+2,0.)})] {
            let swap = |g:&mut Gate, s| std::mem::replace(&mut g.samples.get_mut("panel.failure").unwrap()[index],s);
            let saved = swap(&mut g,bad);
            assert!(observe(tx,PROJECT,&g,NOW+2)?.is_empty());
            swap(&mut g,saved);
        }
        tx.execute("UPDATE projects SET auto_improve=0",[]).map_err(sql)?;
        assert!(observe(tx,PROJECT,&g,NOW+2)?.is_empty());
        tx.execute("UPDATE projects SET auto_improve=1",[]).map_err(sql)?;
        tx.execute("INSERT INTO task_links(task,kind,other,place) VALUES (?1,'blocked_by',?2,0)",(&human.key,&task.key)).map_err(sql)?;
        assert!(observe(tx,PROJECT,&g,NOW+2)?.is_empty());
        tx.execute("DELETE FROM task_links",[]).map_err(sql)?;
        crate::dispatcher::waits::add(tx,&task,"worker",PROJECT,&json!({}),NOW+1)?;
        assert!(observe(tx,PROJECT,&g,NOW+2)?.is_empty());
        tx.execute("DELETE FROM run_waits",[]).map_err(sql)?;
        g.history.insert(0,"c".repeat(40));
        let series=g.samples.get_mut("panel.failure").unwrap();
        series.insert(2,Sample{commit:"c".repeat(40),..sample(NOW+1,1.)});
        series[3].at=NOW+2;
        series[4].at=NOW+3;
        assert!(observe(tx,PROJECT,&g,NOW+3)?.is_empty());
        g.samples.get_mut("panel.failure").unwrap().remove(2);
        ops::comment(tx,"human",&slug,"Investigating",NOW+1)?;
        assert!(observe(tx,PROJECT,&g,NOW+3)?.is_empty());
        for id in [slug,human.id] { assert_eq!(ops::get(tx,&id)?.status,"TODO"); }
        Ok(())
    }).unwrap();
}

#[test]
fn ac315_verified_blocker_reopens_on_one_direct_failure() {
    let f=fixture("blocker-recurrence");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    let mut g=gate();
    g.samples = [(BLOCKER.into(),vec![sample(NOW,1.)])].into();
    let task=f.store.with(|tx| {
        let slug=observe(tx,PROJECT,&g,NOW)?.pop().unwrap();
        let key=ops::get(tx,&slug)?.key;
        started(tx,&key,NOW)?;
        Ok(key)
    }).unwrap();
    f.transition(&task,NOW+1,"TODO","DONE");
    published_batch(&f);
    f.event(&task,NOW+1,"dispatcher","comment","",Some(json!({"left":"landed","batch":1})));
    f.store.with(|tx| {
        g.samples.get_mut(BLOCKER).unwrap().extend([sample(NOW+2,0.),sample(NOW+3,0.)]);
        assert!(observe(tx,PROJECT,&g,NOW+3)?.is_empty());
        assert_eq!(report(tx,PROJECT)?[0]["verdict"],"improved");
        g.samples.get_mut(BLOCKER).unwrap().push(sample(NOW+4,1.));
        assert_eq!(observe(tx,PROJECT,&g,NOW+4)?.len(),1);
        assert_eq!(report(tx,PROJECT)?[1]["verdict"],"recurred");
        Ok(())
    }).unwrap();
}
