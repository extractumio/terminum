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

/// Cards of before schema 84: a configuration change, a paused action, a charter date, drift, two choices, a card once
/// run, one a session holds and one already answered.
const OLD_CARDS: &str = r#"
    INSERT INTO users (id, name, kind, role) VALUES ('supervisor:default', 'Supervisor', 'agent', 'agent');
    INSERT INTO agents (id, name, kind, command, color, project) VALUES ('a', 'a', 'codex', '', 0, 'default');
    INSERT INTO project_supervisor (project, generation, enabled, enabled_at) VALUES ('default', 1, 1, 1);
    WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 9)
    INSERT INTO tasks (id, number, slug, project, status, severity, rank, owner, created_at, updated_at, title, body)
        SELECT 'k' || i, i, 'TASK-' || i, 'default', 'WAIT FOR HUMAN', 'P1', i, 'human', 100, 100, 'Supervisor decision', '' FROM n;
    INSERT INTO events (id, task, at, author, kind, text, data)
        SELECT 'q' || number, id, 100, 'supervisor:default', 'comment', 'Why you are needed: …',
            '{"questions":1,"question":{"kind":"strategic","options":[{"id":"keep","label":"Keep it"},{"id":"act","label":"Split it"}]}}' FROM tasks;
    INSERT INTO supervisor_signals (fingerprint, project, detector, subject_kind, subject_id, metric, evidence, measure, scores, first_seen, last_seen, count, state)
        VALUES ('f', 'default', 'flow.failed_repeat', 'task', 'k9', 'failed_runs', '[{"table":"events","id":"q9"}]',
            '{"value":3,"threshold":2,"baseline":2,"window_start":0,"window_end":1}', '{"impact":2,"blast":0,"reversibility":0,"confidence":1.0}', 1, 1, 1, 'raised');
    INSERT INTO runs (id, agent_id, kind, command, folder, state) VALUES ('r', 'a', 'codex', '', '', 'closed'), ('own', 'a', 'codex', '', '', 'closed');
    INSERT INTO supervisor_rounds (id, run, project, generation, fingerprint, signal_revision, case_file, deadline, finding, found_at)
        VALUES ('round', 'r', 'default', 1, 'f', 1, '{}', 9, '{}', 90);
    INSERT INTO supervisor_config_changes (id, project, detector, class, author, at, generation, revision, proposal, replay, previous, next, task)
        VALUES (1, 'default', 'owner.priority_churn', 'owner', 'r', 91, 1, 0,
            '{"detector":"owner.priority_churn","action":{"operation":"owner_review","target":"charter"}}',
            '{"at":90,"first":1,"source":"retained project history","before":{"firings":4,"disabled":false,"measured_cutoffs":9,"unavailable_cutoffs":0,"exact_right":0,"exact_wrong":0},"after":{"firings":4,"disabled":false,"measured_cutoffs":9,"unavailable_cutoffs":0,"exact_right":0,"exact_wrong":0},"labeled_weeks":[],"proof":"p"}',
            'null', 'null', 'k1');
    INSERT INTO supervisor_actions (id, project, detector, response, kind, source, fingerprint, target, at) VALUES
        (1, 'default', 'flow.failed_repeat', 'R4', 'alert', '1', 'f', '1', 80), (2, 'default', 'owner.priority_churn', 'R3', 'card', 'q1', 'f', 'k1', 100),
        (3, 'default', 'flow.failed_repeat', 'R3', 'card', 'other', 'f', 'elsewhere', 100);
    INSERT INTO supervisor_breakers (id, project, detector, response, opened_at, opened_by, config) VALUES (5, 'default', 'flow.failed_repeat', 'R4', 85, 1, '{}');
    INSERT INTO supervisor_breaker_cards (breaker, kind, fingerprint, target, task) VALUES (5, 'stop_run', 'f', 'k9', 'k2');
    INSERT INTO supervisor_charter_questions VALUES ('default', 'priorities', 86400, 'k3');
    INSERT INTO supervisor_drift_questions VALUES ('default', 'claude/s1', 'Sessions:
- `claude/s1` measured 9 against a drift threshold of 2.', 'k4', 100);
    INSERT INTO supervisor_problems (id, project, title, lens, hypothesis, disproof, options, confidence, effort, state, opened_at) VALUES
        (1, 'default', 'The slow check', 'flow', 'h', 'd', '[]', 1, 1, 'confirmed', 1);
    INSERT INTO supervisor_problem_signals (problem, fingerprint, threshold, weeks) VALUES (1, 'f', 2, 4);
    INSERT INTO supervisor_decisions (id, project, problem, kind, evidence, question, cost, task, source_run, choices, published) VALUES
        (1, 'default', 1, 'fix_options', 'e1', 'Two fixes fit', 1, 'k5', 'r', '{"recommended":"keep","options":[{"id":"keep","label":"Keep it"},{"id":"act","label":"Split it"}],"because":"It is cheap","waiting":"A day"}', 1),
        (2, 'default', 1, 'fix_options', 'e2', 'Two fixes fit', 1, 'k5', 'r', '{"recommended":"keep","options":[{"id":"keep","label":"Keep it"},{"id":"act","label":"Split it"}],"because":"It is cheap","waiting":"A day"}', 1),
        (4, 'default', 1, 'hold', 'e4', 'The queue may wait', 1, 'k6', 'r', '{"recommended":"keep","options":[{"id":"keep","label":"Keep it"},{"id":"act","label":"Split it"}],"because":"It is cheap","waiting":"A day"}', 1),
        (3, 'default', 1, 'budget', 'e3', 'The goal is far', 1, NULL, 'r', '{"recommended":"keep","options":[{"id":"keep","label":"Keep it"},{"id":"act","label":"Split it"}],"because":"It is cheap","waiting":"A day"}', 1);
    INSERT INTO supervisor_charter_questions VALUES ('default', 'allocation', 86400, 'k7'), ('default', 'priorities', 172800, 'k8');
    INSERT INTO run_tasks (run, task) VALUES ('own', 'k7');
    UPDATE tasks SET session_key = 'tmux:local:s:%1' WHERE id = 'k8';
    UPDATE tasks SET status = 'DONE', updated_at = 130 WHERE id IN ('k5', 'k6');
    INSERT INTO events (id, task, at, author, kind, text, data) VALUES ('said5', 'k5', 120, 'human', 'comment', 'Split it', '{"choice":{"option":"act"}}');
"#;

#[test]
fn ac240_the_upgrade_lists_the_questions_kept_so_far_and_closes_the_cards_nobody_worked_on() {
    let path = crate::testutil::fresh_dir("store-schema84").join("kanban.sqlite");
    let mut db = Connection::open(&path).unwrap();
    db.pragma_update(None, "foreign_keys", "ON").unwrap();
    upgrade(&mut db, &path, &MIGRATIONS[..83]).unwrap();
    db.execute_batch(OLD_CARDS).unwrap();
    drop(db);
    let read = |sql: &str| {
        let db = Connection::open(&path).unwrap();
        let mut query = db.prepare(sql).unwrap();
        query.query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect::<Vec<_>>()
    };
    // a second start changes nothing more
    for _ in 0..2 {
        let store = Store::open(path.clone());
        assert!(matches!(*store.state.lock(), State::Open(_)), "the store opens");
        drop(store);
        assert_eq!(read("SELECT kind || ' ' || json_extract(card, '$.title') FROM supervisor_taken ORDER BY kind, source"), [
            "change The project's charter stays as it is",
            "charter The split of effort between kinds of work stays as it is",
            "charter The project's priorities stay as they are",
            "charter The project's priorities stay as they are",
            "choice No way to fix it chosen yet: The slow check",
            "choice Nothing chosen yet: The slow check",
            "choice Nothing chosen yet: The slow check",
            "drift Kept under watch: a session that may be going in circles",
            "paused Not stopped: the run of TASK-9",
        ]);
        assert_eq!(read("SELECT t.slug || ' ' || t.status FROM tasks t WHERE t.id <> 'k9' ORDER BY t.number"), [
            "TASK-1 DONE", "TASK-2 DONE", "TASK-3 DONE", "TASK-4 DONE", "TASK-5 DONE", "TASK-6 DONE",
            // someone worked on these: one was run, one a session holds
            "TASK-7 WAIT FOR HUMAN", "TASK-8 WAIT FOR HUMAN",
        ]);
        assert_eq!(read("SELECT source || ' ' || chosen || ' ' || came FROM supervisor_taken WHERE chosen IS NOT NULL"),
            ["2 Split it Said on its card, [TASK-5](/kanban/TASK-5).", "4 Put away without an answer Said on its card, [TASK-6](/kanban/TASK-6)."]);
        assert_eq!(read("SELECT id || ' ' || retired || ' ' || coalesce(next_days, 'never') FROM supervisor_actions ORDER BY id"), ["1 0 1", "2 1 never", "3 0 1"]);
        // each such move is marked, so no lead time or throughput counts it as finished work (flow.rs FIRST_DONE)
        assert_eq!(read("SELECT task || ' ' || json_extract(data, '$.listed') FROM events WHERE kind = 'move' ORDER BY task"), ["k1 1", "k2 1", "k3 1", "k4 1"]);
    }
}
