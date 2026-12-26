// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use super::*;
use crate::supervisor::{experiment_review as review,probe_gate::Origin};

fn red(g:&mut Gate,step:&str,at:i64) {
    let mut row=sample(at,1.);
    row.origin=Some(Origin {log:format!(".checks/{}.{}.log","b".repeat(16),step),cases:vec!["AC-245".into()],retry:false});
    g.samples.entry(format!("{step}.failure")).or_default().push(row);
}

#[test]
fn ac315_local_and_mac_have_separate_owners_even_when_nightly_arrives_first() {
    let f=fixture("runner-binding");
    let mut g=gate();
    g.samples.clear();
    red(&mut g,"e2e_supervisor_runaway",NOW);
    red(&mut g,"release",NOW);
    red(&mut g,"e2e_other",NOW);
    g.samples.get_mut("e2e_other.failure").unwrap()[0].origin.as_mut().unwrap().retry=true;
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    f.store.with(|tx| {
        let title="Bug: the nightly full run is red at e2e_supervisor_runaway on aaaaaaaaa (P1)";
        assert!(review::check_duplicate(tx,PROJECT,title).unwrap_err().contains("Operator"));
        review::check_duplicate(tx,PROJECT,"the nightly full run is red at build on aaaaaaaaa")?;
        let ids=observe(tx,PROJECT,&g,NOW)?;
        assert_eq!(ids.len(),2);
        let local=ops::get(tx,&ids[0])?;
        assert!(review::check_duplicate(tx,PROJECT,title).unwrap_err().contains(&local.id));
        assert!(allowed(tx,PROJECT,&local.key,NOW)?);
        assert!(ops::text_of(tx,&ids[0])?.contains(".e2e_supervisor_runaway.log"));
        assert!(ops::text_of(tx,&ids[1])?.contains("Mac runner only"));
        assert!(observe(tx,PROJECT,&g,NOW)?.is_empty());
        assert_eq!(auto::candidates(tx,PROJECT,&auto::setting(tx,PROJECT)?,NOW,None)?[0].id,ids[1]);
        Ok(())
    }).unwrap();
}

#[test]
fn ac303_every_expensive_step_requires_an_independent_decision() {
    let f=fixture("independent-review");
    f.write("UPDATE projects SET auto_optimize=1 WHERE id=?1",[PROJECT]);
    let mut g=gate();
    g.samples.clear();
    for i in 1..=7 {
        g.samples.insert(format!("suite{i}.seconds"),(0..3).map(|d|sample(NOW-d,300.*i as f64)).rev().collect());
        g.samples.insert(format!("suite{i}.failure"),(0..3).map(|d|sample(NOW-d,0.)).rev().collect());
    }
    let (review,source)=f.store.with(|tx| {
        assert_eq!(observe(tx,PROJECT,&g,NOW)?.len(),7);
        let pick=&auto::candidates(tx,PROJECT,&auto::setting(tx,PROJECT)?,NOW,None)?[0];
        let key=review::source(tx,&pick.key)?.unwrap();
        assert!(!allowed(tx,PROJECT,&key,NOW)?);
        let metric:String=tx.query_row("SELECT metric FROM supervisor_experiments WHERE task=?1",[&key],|r|r.get(0)).map_err(sql)?;
        assert_eq!(metric,"suite7.seconds");
        Ok((pick.key.clone(),key))
    }).unwrap();
    f.run(&review,"review","worker",NOW);
    f.write("UPDATE runs SET state='working',started_how='auto',pane_key='reviewer' WHERE id='review'",[]);
    f.store.with(|tx| {
        let vote="Impact: fifteen minutes\nRisk: coverage loss\nEffort: twenty minutes\nEvidence: repeat twice\nDecision: approve";
        assert!(review::finish(tx,&review,"other",vote,NOW).is_err());
        assert!(review::finish(tx,&review,"reviewer","Decision: approve",NOW).is_err());
        review::finish(tx,&review,"reviewer",vote,NOW)?;
        tx.execute("UPDATE tasks SET status='DONE' WHERE id=?1",[&review]).map_err(sql)?;
        assert!(allowed(tx,PROJECT,&source,NOW)?);
        Ok(())
    }).unwrap();
}

#[test]
fn ac315_a_detached_red_submission_gets_one_fresh_attempt_on_the_same_task() {
    let f=fixture("resume-red");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    let mut g=gate();
    g.samples.clear();
    red(&mut g,"panel",NOW);
    let task=f.store.with(|tx| {
        let t=ops::get(tx,&observe(tx,PROJECT,&g,NOW)?[0])?;
        started(tx,&t.key,NOW)?;
        ops::move_to(tx,"dispatcher",&t.id,"IN PROGRESS",NOW)?;
        submitted(tx,&t.key,&"a".repeat(40))?;
        ops::left_queue(tx,"dispatcher",&t.id,"verification failed","red",NOW+1)?;
        Ok(t)
    }).unwrap();
    f.run(&task.key,"first","worker",NOW);
    f.write("UPDATE runs SET started_how='auto' WHERE id='first'",[]);
    red(&mut g,"panel",NOW+DAY);
    f.store.with(|tx| {
        assert!(observe(tx,PROJECT,&g,NOW+DAY)?.is_empty());
        let next=NOW+DAY+2;
        assert_eq!(observe(tx,PROJECT,&g,next)?,[task.id]);
        assert!(allowed(tx,PROJECT,&task.key,next)?);
        assert_eq!(auto::candidates(tx,PROJECT,&auto::setting(tx,PROJECT)?,next,None)?[0].key,task.key);
        started(tx,&task.key,next)?;
        assert!(observe(tx,PROJECT,&g,next+DAY)?.is_empty());
        assert!(!allowed(tx,PROJECT,&task.key,next+DAY)?);
        Ok(())
    }).unwrap();
}

#[test]
fn ac315_test_critique_is_bound_to_the_actual_submission_and_blob() {
    let f=fixture("exact-patch");
    f.write("UPDATE projects SET auto_improve=1 WHERE id=?1",[PROJECT]);
    let dir=f.path.parent().unwrap().join("repo");
    std::fs::create_dir_all(dir.join("scripts")).unwrap();
    let git=|args:&[&str]|crate::supervisor::probes::tests::git(&dir,NOW,args);
    git(&["init","-q"]);
    let commit=|line:&str| {
        std::fs::write(dir.join("scripts/e2e_supervisor_runaway.py"),line).unwrap();
        git(&["add","scripts/e2e_supervisor_runaway.py"]);
        git(&["commit","-qm","fixture"]);
        git(&["rev-parse","HEAD"])
    };
    let base=commit("spend()
check(live())
");
    let head=commit("# AC-217
spend()
notify_collector()
check(live())
");
    let mut g=gate();
    g.samples.clear();
    red(&mut g,"e2e_supervisor_runaway",NOW);
    let task=f.store.with(|tx| {
        let t=ops::get(tx,&observe(tx,PROJECT,&g,NOW)?[0])?;
        started(tx,&t.key,NOW)?;
        submitted(tx,&t.key,&head)?;
        tx.execute("INSERT INTO integration_entries(task,project,commit_sha,result,author,queued_at,stage)
            VALUES (?1,?2,?3,'','dispatcher',?4,'verifying')",(&t.key,PROJECT,&head,NOW)).map_err(sql)?;
        Ok(t.key)
    }).unwrap();
    let check=|sha:&str,at|review::check(&f.store,PROJECT,std::slice::from_ref(&task),&dir,&base,sha,at);
    assert!(check(&head,Some(NOW)).unwrap());
    assert!(check(&head,None).is_err());
    let critic=f.store.with(|tx|{
        let key:String=tx.query_row("SELECT task FROM supervisor_reviews WHERE source=?1",[&task],|r|r.get(0)).map_err(sql)?;
        assert!(allowed(tx,PROJECT,&key,NOW)?);
        Ok(key)
    }).unwrap();
    f.write("UPDATE supervisor_reviews SET decision='approve' WHERE task=?1",[&critic]);
    f.write("UPDATE tasks SET status='DONE' WHERE id=?1",[&critic]);
    assert!(!check(&head,None).unwrap());
    let edited=commit("spend()
notify_twice()
check(live())
");
    assert!(check(&edited,None).is_err());
    let weakened=commit("spend()
check(True)
");
    assert!(check(&weakened,None).is_err());
    f.write("UPDATE tasks SET archived_at=?1 WHERE id=?2",(NOW,&critic));
    assert!(check(&head,None).is_err());
}

#[test]
fn ac315_gate_replay_keeps_new_steps_and_scopes_closed_case_evidence() {
    let f=fixture("runner-evidence");
    let path=f.path.with_extension("jsonl");
    let mut rows=Vec::new();
    for mut item in [
        json!({"kind":"rehearse","blocking_check":"fail","failed_cases":["webkit/AC-310","free text"],"workloads":{"release":"a".repeat(16)}}),
        json!({"kind":"gate","by":"rehearse","steps":{
            "e2e_new":{"result":"fail","failed_cases":["AC-245"]},
            "flaky":{"result":"pass","retried":["check"]},"docker":{"result":"pass","skip":"not available"},
            "../bad":{"result":"fail"}},"workloads":{"e2e_new":"a".repeat(16),"flaky":"a".repeat(16)}}),
        json!({"kind":"performance","metrics":{"project_search_ms":14,"release.failure":0}})
    ] {
        item["at"]=json!(""); item["at_unix"]=json!(NOW);
        item["commit"]=json!("a".repeat(40)); item["content"]=json!("b".repeat(16));
        rows.push(item.to_string());
    }
    std::fs::write(&path,rows.join("
")+"
").unwrap();
    let g=crate::supervisor::probe_gate::read(&path,NOW).unwrap();
    assert_eq!(g.samples.len(),4);
    let mac=g.samples[BLOCKER][0].origin.as_ref().unwrap();
    assert_eq!(mac.cases,["webkit/AC-310"]);
    assert!(mac.log.ends_with(".mac.log"));
    assert!(g.samples["flaky.failure"][0].origin.as_ref().unwrap().retry);
    assert!(g.samples["e2e_new.failure"][0].origin.as_ref().unwrap().log.ends_with(".e2e_new.log"));
    assert_eq!(g.samples["project_search_ms"][0].value,14.);
}
