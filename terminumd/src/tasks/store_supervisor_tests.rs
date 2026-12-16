// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum-supervisor.md AC-233, AC-237, AC-238: the upgrade that ends the Supervisor's own runs.

use super::*;

#[test]
fn ac233_ac237_ac238_the_upgrade_ends_self_started_rounds_and_keeps_fix_tasks_from_starting() {
    let path = crate::testutil::fresh_dir("store-schema69").join("kanban.sqlite");
    let mut db = Connection::open(&path).unwrap();
    db.pragma_update(None, "foreign_keys", "ON").unwrap();
    upgrade(&mut db, &path, &MIGRATIONS[..68]).unwrap();
    db.execute_batch(r#"
        INSERT INTO users (id, name, kind, role) VALUES ('supervisor:default', 'Supervisor', 'agent', 'agent');
        INSERT INTO agents (id, name, kind, command, color, project) VALUES ('a', 'a', 'codex', '', 0, 'default');
        INSERT INTO tasks (id, number, project, status, severity, rank, owner, updated_at, title, body) VALUES
            ('fix', 1, 'default', 'TODO', 'P1', 1, 'human', 1, 'Fix', ''), ('card', 2, 'default', 'TODO', 'P1', 2, 'human', 1, 'Card', '');
        INSERT INTO schedules (id, number, project, title, body, severity, agent_id, cron, budget_seconds, last_due, author, created_at, updated_at)
            VALUES ('review', 1, 'default', 'Supervisor weekly review', '', 'P2', 'a', '0 9 * * 1', 600, 1, 'human', 1, 1),
                   ('own', 2, 'default', 'Nightly', '', 'P2', 'a', '0 3 * * *', 600, 1, 'human', 1, 1);
        INSERT INTO supervisor_reviews (project, schedule) VALUES ('default', 'review');
        INSERT INTO supervisor_settings (project, revision, pack) VALUES ('default', 2,
            '{"level":"advisor","tiers":{"small":"a","independent":"a"},"budgets":{"judgment_percent":3},"guardrails":{"threshold_percent":50,"decisions_minimum":30}}');
        INSERT INTO supervisor_signals (fingerprint, project, detector, subject_kind, subject_id, metric, evidence, measure, scores,
            first_seen, last_seen, count, state) VALUES
            ('auto', 'default', 'flow.stuck', 'task', 'fix', 'm', '[]', '{}', '{}', 1, 1, 1, 'new'),
            ('pressed', 'default', 'flow.stuck', 'task', 'card', 'm', '[]', '{}', '{}', 1, 1, 1, 'new'),
            ('spend', 'default', 'self.budget', 'project', 'default', 'judgment_tokens', '[]', '{}', '{}', 1, 1, 1, 'raised');
        INSERT INTO supervisor_round_requests (fingerprint, owner_requested, reason) VALUES ('auto', 0, 'waits'), ('pressed', 1, NULL);
        INSERT INTO supervisor_problems (id, project, title, lens, hypothesis, disproof, options, confidence, effort, state, opened_at)
            VALUES (1, 'default', 'P', 'flow', '', '', '[]', 1, 1, 'fix_in_work', 1);
        INSERT INTO supervisor_problem_tasks VALUES (1, 'fix');
        INSERT INTO supervisor_task_marks (task, project, estimate) VALUES ('fix', 'default', 0), ('card', 'default', 0);
        INSERT INTO supervisor_holds (project, kind, target, fingerprint, detector, response, level, reason, actor, applied_at, shadow, until)
            VALUES ('default', 'pause_integration', '', 'pressed', 'flow.stuck', 'R4', 2, 'Interim.', 'system', 1, 0, 100);
    "#).unwrap();
    upgrade(&mut db, &path, &MIGRATIONS[..69]).unwrap();
    let one = |sql: &str| db.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(one("SELECT group_concat(id) FROM schedules WHERE deleted_at IS NULL"), "own", "the review schedule is gone, the owner's stays");
    assert_eq!(one("SELECT group_concat(fingerprint) FROM supervisor_round_requests"), "pressed", "only the owner's press waits");
    assert_eq!(one("SELECT state FROM supervisor_signals WHERE fingerprint = 'spend'"), "resolved");
    let pack: serde_json::Value = serde_json::from_str(&one("SELECT pack FROM supervisor_settings")).unwrap();
    assert_eq!(pack, serde_json::json!({"level":"advisor","tiers":{"small":"a"},"guardrails":{"threshold_percent":50}}));
    let (until, why): (Option<i64>, String) = db.query_row("SELECT until, end_failed FROM supervisor_holds", [],
        |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert!(until.is_none() && why.contains("Keep or release"), "an interim hold stays, for a key to release: {why}");
    assert_eq!(one("SELECT group_concat(task || '=' || eligible) FROM (SELECT * FROM supervisor_auto_marks ORDER BY task)"),
        "card=1,fix=0", "a fix task never starts by itself");
    for gone in ["supervisor_reviews", "supervisor_reflections", "supervisor_budget_cards", "supervisor_scheduled_reviews"] {
        let left: i64 = db.query_row("SELECT count(*) FROM sqlite_schema WHERE name = ?1", [gone], |r| r.get(0)).unwrap();
        assert_eq!(left, 0, "{gone}");
    }
}

#[test]
fn ac237_ac253_ac256_the_upgrade_drops_the_removed_rounds_leftovers_and_resolves_ended_rounds_failures() {
    let path = crate::testutil::fresh_dir("store-schema70").join("kanban.sqlite");
    let mut db = Connection::open(&path).unwrap();
    db.pragma_update(None, "foreign_keys", "ON").unwrap();
    upgrade(&mut db, &path, &MIGRATIONS[..69]).unwrap();
    db.execute_batch(r#"
        INSERT INTO tasks (id, number, project, status, severity, rank, owner, updated_at, title, body)
            VALUES ('gated', 1, 'default', 'TODO', 'P1', 1, 'human', 1, 'Gated', '');
        INSERT INTO runs (id, agent_id, kind, command, folder, state) VALUES ('r1', 'a', 'codex', '', '', 'closed'), ('r2', 'a', 'codex', '', '', 'running');
        INSERT INTO supervisor_rounds (id, run, project, generation, fingerprint, signal_revision, case_file, deadline, failure, ended_at)
            VALUES ('ended', 'r1', 'default', 1, 'x', 1, '{}', 9, 'No result.', 5), ('open', 'r2', 'default', 1, 'x', 1, '{}', 9, NULL, NULL);
        INSERT INTO supervisor_signals (fingerprint, project, detector, subject_kind, subject_id, metric, evidence, measure, scores,
            first_seen, last_seen, count, state) VALUES
            ('f1', 'default', 'self.round_failed', 'round', 'ended', 'failed_rounds', '[]', '{}', '{}', 1, 1, 1, 'raised'),
            ('f2', 'default', 'self.round_failed', 'round', 'open', 'refused_findings', '[]', '{}', '{}', 1, 1, 1, 'raised');
        INSERT INTO supervisor_design_gates (task, project, tier, evidence, scope, existing_review, opened, deadline, architecture_round)
            VALUES ('gated', 'default', 3, '[]', 'scope', 0, 1, 2, 'ended');
    "#).unwrap();
    upgrade(&mut db, &path, &MIGRATIONS).unwrap();
    let one = |sql: &str| db.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(one("SELECT group_concat(fingerprint || '=' || state) FROM (SELECT * FROM supervisor_signals ORDER BY fingerprint)"),
        "f1=resolved,f2=raised", "an ended round's failure is resolved, an open round's stays");
    assert_eq!(one("SELECT task || ' ' || scope || ' ' || status FROM supervisor_design_gates"), "gated scope waiting");
    let column = |table: &str, name: &str| db.query_row("SELECT count(*) FROM pragma_table_info(?1) WHERE name = ?2",
        [table, name], |r| r.get::<_, i64>(0)).unwrap();
    for (table, name) in [("supervisor_rounds", "token_cap"), ("supervisor_rounds", "reserved_class"),
        ("supervisor_rounds", "budget_overrun_at"), ("supervisor_round_requests", "owner_requested"),
        ("supervisor_design_gates", "architecture_round"), ("supervisor_design_gates", "independent_round"),
        ("project_supervisor", "review_setup_error"), ("supervisor_task_marks", "estimate"),
        ("supervisor_task_marks", "exception"), ("supervisor_holds", "until"), ("supervisor_holds", "round")] {
        assert_eq!(column(table, name), 0, "{table}.{name}");
    }
    for gone in ["supervisor_verdicts", "supervisor_review_items", "supervisor_review_reports", "supervisor_holds_interim"] {
        let left: i64 = db.query_row("SELECT count(*) FROM sqlite_schema WHERE name = ?1", [gone], |r| r.get(0)).unwrap();
        assert_eq!(left, 0, "{gone}");
    }
    let broken: i64 = db.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0)).unwrap();
    assert_eq!(broken, 0);
}

#[test]
fn ac303_upgrade_preserves_only_existing_permissions_and_queued_full_commits() {
    let path=crate::testutil::fresh_dir("store-schema76").join("kanban.sqlite");
    let mut db=Connection::open(&path).unwrap();
    db.pragma_update(None,"foreign_keys","ON").unwrap();
    upgrade(&mut db,&path,&MIGRATIONS[..75]).unwrap();
    db.execute_batch(r#"
        UPDATE projects SET auto_improve=1,auto_severities='["P0"]';
        INSERT INTO projects(id,name,color,dir,place,auto_improve,auto_severities)
          VALUES ('prior','Prior',1,'',1,1,'["P2"]');
        INSERT INTO tasks(id,number,project,status,severity,rank,owner,updated_at,title,body) VALUES
          ('original',1,'default','INTEGRATION','P1',1,'human',1,'Repair',''),
          ('review',2,'default','DONE','P1',2,'human',1,'Review','');
        INSERT INTO supervisor_experiments(project,metric,episode,task,baseline,goal,evidence_at,creation_event,workload)
          VALUES ('default','panel.failure',1,'original',1,0,1,1,'abcdef');
        INSERT INTO integration_entries(task,project,commit_sha,result,author,queued_at)
          VALUES ('original','default',printf('%040d',1),'','human',1);
    "#).unwrap();
    upgrade(&mut db,&path,&MIGRATIONS).unwrap();
    db.execute_batch(r#"
        DELETE FROM integration_entries;
        UPDATE tasks SET status='DONE' WHERE id='original';
        INSERT INTO integration_batches(id,project,number,tasks,base_sha,candidate_sha,state,created_at)
          VALUES (1,'default',1,'["review"]','base',printf('%040d',2),'published',2);
        INSERT INTO events(id,task,at,author,kind,data) VALUES ('pub','review',2,'dispatcher','comment',
          json_object('left','landed','batch',1,'commit',printf('%040d',1)));
    "#).unwrap();
    let one=|sql|db.query_row(sql,[],|r|r.get::<_,String>(0)).unwrap();
    assert_eq!(one("SELECT group_concat(id) FROM projects WHERE auto_optimize"),"prior");
    assert_eq!(one("SELECT published_task FROM supervisor_experiments"),"review");
}
