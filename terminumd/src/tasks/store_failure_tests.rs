// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum-kanban.md AC-296: the upgrade that gives the failures of before their cause.

use serde_json::{json, Value};

use super::*;

/// terminum-kanban.md AC-119: each upgrade copies the store; the two newest copies and any under 7 days old stay,
/// older ones go, other files are left alone.
#[test]
fn ac119_upgrades_keep_the_newest_and_recent_copies() {
    let dir = crate::testutil::fresh_dir("store-copies");
    let path = dir.join("kanban.sqlite");
    std::fs::write(dir.join("kanban.sqlite.bak-x"), b"not ours").unwrap();
    std::fs::write(dir.join("kanban.sqlite.bad-1"), b"set aside").unwrap();
    let mut db = Connection::open(&path).unwrap();
    let steps = ["CREATE TABLE a (x)", "CREATE TABLE b (x)", "CREATE TABLE c (x)", "CREATE TABLE d (x)", "CREATE TABLE e (x)"];
    let week_ago = std::time::SystemTime::now() - Duration::from_secs(8 * 86_400);
    for n in 1..=steps.len() {
        upgrade(&mut db, &path, &steps[..n]).unwrap();
        if n == 2 {   // bak-1 is old, bak-2 recent when the later upgrades run
            std::fs::File::options().write(true).open(dir.join("kanban.sqlite.bak-1")).unwrap().set_modified(week_ago).unwrap();
        }
    }
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    names.sort();
    let want = ["kanban.sqlite", "kanban.sqlite.bad-1", "kanban.sqlite.bak-2", "kanban.sqlite.bak-3", "kanban.sqlite.bak-4", "kanban.sqlite.bak-x"];
    assert_eq!(names, want, "bak-1 went: neither among the two newest nor recent");
}

/// terminum-lifecycle.md AC-316: the copies are judged again without an upgrade, for a store in use alone; a folder
/// of a copy's name takes no copy's place.
#[test]
fn ac316_the_copies_are_judged_at_a_start_and_daily() {
    let dir = crate::testutil::fresh_dir("store-copies-daily");
    let store = Store::open(dir.join("kanban.sqlite"));
    store.with(|_| Ok(())).unwrap();
    let week_ago = std::time::SystemTime::now() - Duration::from_secs(8 * 86_400);
    for n in 1..=3 {
        std::fs::File::create(dir.join(format!("kanban.sqlite.bak-{n}"))).unwrap().set_modified(week_ago).unwrap();
    }
    std::fs::create_dir(dir.join("kanban.sqlite.bak-9")).unwrap();
    let copies = || (1..=3).filter(|n| dir.join(format!("kanban.sqlite.bak-{n}")).exists()).collect::<Vec<_>>();
    Store::absent().prune_backups();
    Store::open(dir.join("absent/kanban.sqlite")).prune_backups();
    assert_eq!(copies(), [1, 2, 3], "a store not in use judges nothing");
    store.prune_backups();
    assert_eq!(copies(), [2, 3]);
    assert!(dir.join("kanban.sqlite.bak-9").is_dir());
}

/// A store of before causes were kept, each task FAILED by `mover` with `why` (none: a bare move), then upgraded.
#[test]
fn ac296_the_upgrade_gives_old_failures_their_cause() {
    let path = crate::testutil::fresh_dir("failure-schema72").join("kanban.sqlite");
    let mut db = Connection::open(&path).unwrap();
    db.pragma_update(None, "foreign_keys", "ON").unwrap();
    upgrade(&mut db, &path, &MIGRATIONS[..70]).unwrap();
    let old = [
        ("dispatcher", Some("No answer in 24 hours.\nWhat it asked stays above: comment with your answer and press RUN, and it goes on in its conversation."), "unanswered"),
        ("dispatcher", Some("The human gave up on it."), "gave_up"),
        ("dispatcher", Some("The agent's turn failed: rate limit"), "turn_failed"),
        ("dispatcher", Some("Time budget of 60 minutes used: the agent was ended."), "budget"),
        ("dispatcher", Some("Memory limit of 8 GiB exceeded: 9.2 GiB"), "memory"),
        ("dispatcher", Some("Session did not start: the program ended with exit 1\n\n```\nscreen\n```"), "not_started"),
        ("dispatcher", Some("It did not start: no room"), "not_started"),
        ("dispatcher", Some("Conversation 1fca could not be continued: no such conversation"), "no_conversation"),
        ("dispatcher", Some("Its window was closed."), "interrupted"),
        ("dispatcher", Some("The agent's process ended: exit 137."), "interrupted"),
        ("dispatcher", Some("Its session closed with this task open, without a result. RUN takes it up again."), "interrupted"),
        ("dispatcher", Some("Subagent a1 has been silent for 20 minutes and cannot be ended alone: it runs inside the agent. RUN goes on in this session."), "interrupted"),
        ("dispatcher", Some("Words of a terminum long gone."), "unknown"),
        ("dispatcher", None, "unknown"),
        ("human", None, "unknown"),
    ];
    for (n, (mover, why, _)) in old.iter().enumerate() {
        let (task, at) = (format!("t{n}"), 10 * n as i64);
        db.execute("INSERT INTO tasks (id, number, project, status, severity, rank, owner, updated_at, title, body) VALUES (?1, ?2, 'default', 'FAILED', 'P1', ?2, 'human', 1, ?1, '')", (&task, n as i64 + 1)).unwrap();
        db.execute("INSERT INTO events (id, task, at, author, kind, text, data) VALUES (?1, ?2, ?3, ?4, 'move', 'moved', '{\"from\":\"IN PROGRESS\",\"to\":\"FAILED\"}')", (format!("m{n}"), &task, at, mover)).unwrap();
        if let Some(why) = why {
            db.execute("INSERT INTO events (id, task, at, author, kind, text) VALUES (?1, ?2, ?3, ?4, 'why', ?5)", (format!("w{n}"), &task, at, mover, why)).unwrap();
        }
    }
    // closed as not wanted, by its mark; a failure whose task ran again: the why of its later move is not its own
    db.execute_batch(r#"
        INSERT INTO tasks (id, number, project, status, severity, rank, owner, updated_at, title, body) VALUES
            ('nw', 101, 'default', 'FAILED', 'P1', 101, 'human', 1, 'nw', ''), ('again', 102, 'default', 'IN PROGRESS', 'P1', 102, 'human', 1, 'again', '');
        INSERT INTO events (id, task, at, author, kind, text, data) VALUES
            ('nw1', 'nw', 1, 'human', 'move', 'moved: archived, not wanted', '{"from":"WAIT FOR HUMAN","to":"FAILED","archived":true}'),
            ('ag1', 'again', 1, 'dispatcher', 'move', 'moved', '{"from":"IN PROGRESS","to":"FAILED"}'),
            ('ag2', 'again', 2, 'dispatcher', 'move', 'moved', '{"from":"FAILED","to":"IN PROGRESS"}'),
            ('ag3', 'again', 2, 'dispatcher', 'why', 'The agent''s turn failed: not this move''s', NULL),
            ('ag4', 'again', 3, 'dispatcher', 'move', 'moved', '{"from":"TODO","to":"DONE"}');
    "#).unwrap();
    upgrade(&mut db, &path, &MIGRATIONS).unwrap();
    let cause = |event: &str| db.query_row("SELECT json_extract(data, '$.cause') FROM events WHERE id = ?1", [event], |r| r.get::<_, Option<String>>(0)).unwrap();
    for (n, (_, why, code)) in old.iter().enumerate() {
        assert_eq!(cause(&format!("m{n}")).as_deref(), Some(*code), "{why:?}");
    }
    assert_eq!((cause("nw1").as_deref(), cause("ag1").as_deref()), (Some("not_wanted"), Some("unknown")));
    assert_eq!((cause("ag2"), cause("ag4")), (None, None), "only a move to FAILED has a cause");
    let kept: String = db.query_row("SELECT data FROM events WHERE id = 'm0'", [], |r| r.get(0)).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&kept).unwrap(), json!({"from": "IN PROGRESS", "to": "FAILED", "cause": "unanswered"}), "what the move kept stays");
}

/// terminum-schedules.md AC-162: of the tasks schedules made before, those that may have run are marked so, and the
/// firing of one whose session did not start is written failed with why.
#[test]
fn ac162_the_upgrade_marks_the_firings_whose_task_an_agent_took() {
    let path = crate::testutil::fresh_dir("store-taken").join("kanban.sqlite");
    let mut db = Connection::open(&path).unwrap();
    upgrade(&mut db, &path, &MIGRATIONS[..79]).unwrap();
    db.execute_batch(r#"PRAGMA foreign_keys = OFF;
        INSERT INTO users (id, kind, name, role) VALUES ('agent:pool:a', 'agent', 'A', 'agent');
        INSERT INTO tasks (id, number, slug, project, title, status, severity, rank, owner, updated_at, body) VALUES
            ('ran', 1, 'S_T-1', 'default', 'ran', 'FAILED', 'P2', 1, 'agent:pool:a', 1, ''), ('not', 2, 'S_T-2', 'default', 'not', 'FAILED', 'P2', 2, 'dispatcher', 1, ''),
            ('later', 3, 'S_T-3', 'default', 'later', 'FAILED', 'P2', 3, 'dispatcher', 1, ''), ('exits', 4, 'S_T-4', 'default', 'exits', 'FAILED', 'P2', 4, 'dispatcher', 1, ''),
            ('own', 5, 'S_T-5', 'default', 'own', 'FAILED', 'P2', 5, 'dispatcher', 1, '');
        INSERT INTO run_tasks (run, task) VALUES ('r1', 'later'), ('r2', 'exits');
        INSERT INTO events (id, task, at, author, kind, text, data) VALUES
            ('e1', 'exits', 4, 'dispatcher', 'move', 'm', '{"from": "IN PROGRESS", "to": "FAILED"}'), ('e2', 'exits', 4, 'dispatcher', 'why', 'Session did not start: exit 2' || char(10) || 'its screen', NULL),
            ('e3', 'own', 5, 'dispatcher', 'why', 'Session did not start: exit 2', NULL), ('e4', 'own', 6, 'dispatcher', 'move', 'm', '{"from": "FAILED", "to": "IN PROGRESS"}');
        INSERT INTO schedule_fires (schedule, due_at, at, task, state, missed) VALUES ('s', 1, 1, 'ran', 'started', 0), ('s', 2, 2, 'not', 'failed', 0), ('s', 3, 3, NULL, 'skipped', 0), ('s', 4, 4, 'later', 'failed', 0), ('s', 5, 5, 'exits', 'started', 0), ('s', 6, 6, 'own', 'started', 0);"#).unwrap();
    upgrade(&mut db, &path, &MIGRATIONS).unwrap();
    let shown: String = db.query_row("SELECT group_concat(line, '; ') FROM (SELECT coalesce(task, '-') || ' ' || state || ' ' || taken || ' ' || coalesce(why, '-') AS line FROM schedule_fires ORDER BY id)", [], |r| r.get(0)).unwrap();
    assert_eq!(shown, "ran started 1 -; not failed 0 -; - skipped 0 -; later failed 1 -; exits failed 0 Session did not start: exit 2; own started 1 -");
}

/// terminum-boss.md AC-327: whose words an agent's schedule holds was not kept before, so where the project had a Boss by its
/// last save they count as the Boss's, with what it set going and did not end; a human's schedule, and one from before the
/// Boss, do not.
#[test]
fn ac327_the_upgrade_holds_what_may_be_the_boss_s_of_the_schedules() {
    let path = crate::testutil::fresh_dir("store-led-schedules").join("kanban.sqlite");
    let mut db = Connection::open(&path).unwrap();
    upgrade(&mut db, &path, &MIGRATIONS[..94]).unwrap();
    db.execute_batch(r#"PRAGMA foreign_keys = OFF;
        INSERT INTO projects (id, name, color, dir, place) VALUES ('api', 'api', 1, '/w', 1), ('own', 'own', 1, '/o', 2);
        INSERT INTO boss_chapters (project, session, cause, began_at) VALUES ('api', 's', 'turned on', 50);
        INSERT INTO schedules (id, number, project, title, body, severity, agent_id, cron, budget_seconds, last_due, author, created_at, updated_at) VALUES
            ('boss', 1, 'api', 't', 'b', 'P2', 'a', '0 3 * * *', 60, 1, 'boss:api', 1, 60), ('since', 2, 'api', 't', 'b', 'P2', 'a', '0 3 * * *', 60, 1, 'manager:api:t', 1, 60),
            ('before', 3, 'api', 't', 'b', 'P2', 'a', '0 3 * * *', 60, 1, 'manager:api:t', 1, 40), ('human', 4, 'api', 't', 'b', 'P2', 'a', '0 3 * * *', 60, 1, 'human', 1, 60),
            ('bossless', 5, 'own', 't', 'b', 'P2', 'a', '0 3 * * *', 60, 1, 'manager:own:t', 1, 60);
        INSERT INTO tasks (id, number, slug, project, title, status, severity, rank, owner, updated_at, body)
            SELECT id || '-' || state, 100 + 10 * number + n, 'S_' || number || '-' || n, project, 't', 'IN PROGRESS', 'P2', 10 * number + n, 'dispatcher', 1, '' FROM schedules, (SELECT 1 AS n, 'made' AS state UNION SELECT 2, 'started');
        INSERT INTO schedule_fires (schedule, due_at, at, task, state) SELECT id, 1, 1, id || '-' || state, state FROM schedules, (SELECT 'made' AS state UNION SELECT 'started');
        INSERT INTO events (id, task, at, author, kind, text, data) SELECT 'e-' || task, task, 1, 'dispatcher', 'why', 'made', iif(schedule = 'since', '{"run_now_by": "human"}', NULL) FROM schedule_fires;
        INSERT INTO run_waits (task, agent_id, project, status, body, at) SELECT task, 'a', 'api', 'IN PROGRESS', '{"agent": "a", "how": "schedule"}', 1 FROM schedule_fires WHERE state = 'started';
        INSERT INTO integration_entries (task, project, commit_sha, result, author, queued_at) SELECT task, 'api', 'c-' || task, '', 'a', 1 FROM schedule_fires WHERE state = 'started';
        INSERT INTO boss_commits (project, commit_sha, why, released_at) VALUES ('api', 'c-boss-started', 'its run', 5);"#).unwrap();
    upgrade(&mut db, &path, &MIGRATIONS).unwrap();
    let all = |sql: &str| db.query_row(&format!("SELECT group_concat(x, ' ') FROM ({sql})"), [], |r| r.get::<_, Option<String>>(0)).unwrap().unwrap_or_default();
    assert_eq!(all("SELECT id AS x FROM schedules WHERE led = 1 ORDER BY number"), "boss since");
    assert_eq!(all("SELECT task AS x FROM events WHERE json_extract(data, '$.led') = 1 ORDER BY task"), "boss-made since-made");
    assert_eq!(all("SELECT commit_sha || iif(released_at IS NULL, '', ':released') AS x FROM boss_commits ORDER BY commit_sha"), "c-boss-started:released c-since-started", "what they queued waits, but what the owner released");
    assert_eq!(all("SELECT task AS x FROM run_waits WHERE json_extract(body, '$.led') = 1 ORDER BY task"), "boss-started since-started");
}
