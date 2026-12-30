// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! No migration after the journal's edits or erases a row of it, or leaves it unguarded (terminum-boss.md AC-321).

use super::*;

const ROWS: &str = "SELECT json_array(id, project, at, kind, what, task, session, why, typed, outcome, result, lasting, ended_at) FROM boss_journal ORDER BY id";
const REMARKS: &str = "SELECT json_array(id, row, text, at) FROM boss_remarks ORDER BY id";
/// What the guards refuse, each on a row under 180 days old.
const CHANGES: [&str; 7] = ["UPDATE boss_journal SET why = 'x'", "UPDATE boss_journal SET result = 'x' WHERE outcome IS NOT NULL", "DELETE FROM boss_journal",
    "INSERT OR REPLACE INTO boss_journal (id, project, at, kind, what) VALUES (1, 'api', 1, 'act', 'x')", "INSERT OR REPLACE INTO boss_remarks (id, row, text, at) VALUES (1, 1, 'x', 1)",
    "UPDATE boss_remarks SET text = 'x'", "DELETE FROM boss_remarks"];

fn read(conn: &Connection, query: &str) -> Vec<String> {
    conn.prepare(query).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

/// A store as the journal's own migration left it, with rows and a remark; and that migration's version.
fn journaled(tag: &str) -> (Connection, PathBuf, usize) {
    // from an empty file: the tests' own store has run every migration already
    let path = crate::testutil::fresh_dir(tag).join("kanban.sqlite");
    let mut conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let version = MIGRATIONS.iter().position(|m| m.contains("CREATE TABLE boss_journal")).expect("the journal's migration") + 1;
    upgrade(&mut conn, &path, &MIGRATIONS[..version]).unwrap();
    conn.execute_batch("INSERT INTO boss_journal (project, at, kind, what, task, why, outcome, result, ended_at) VALUES
            ('api', unixepoch(), 'act', 'add_comment', 'API-1', 'it is due', 'done', 'Comment kept on API-1.', unixepoch()), ('gone', unixepoch(), 'act', 'run_task', NULL, 'it is due', NULL, NULL, NULL);
        INSERT INTO boss_remarks (row, text, at) VALUES (1, 'Not again.', 5);").unwrap();
    (conn, path, version)
}

#[test]
fn ac321_every_later_migration_leaves_the_journal_as_it_was() {
    let (mut conn, path, _) = journaled("journal-later");
    let was = (read(&conn, ROWS), read(&conn, REMARKS));
    upgrade(&mut conn, &path, &MIGRATIONS).unwrap();
    assert_eq!((read(&conn, ROWS), read(&conn, REMARKS)), was);
    for change in CHANGES {
        assert!(conn.execute(change, []).is_err(), "unguarded: {change}");
    }
    assert_eq!((read(&conn, ROWS), read(&conn, REMARKS)), was);
}

#[test]
fn ac320_an_upgrade_with_a_boss_at_work_owes_its_chapter_a_brief_and_types_nothing() {
    let (mut conn, path, _) = journaled("briefs-later");
    conn.execute_batch("INSERT INTO projects (id, name, color, dir, place) VALUES ('api', 'api', 1, '/w', 0);
        INSERT INTO boss_seats (project, state, heard) VALUES ('api', 'on', 1);
        INSERT INTO boss_chapters (project, session, cause, began_at, ended_at) VALUES ('api', 's1', 'turned on', 1, 2), ('api', 's2', 'a new conversation', 2, NULL);").unwrap();
    upgrade(&mut conn, &path, &MIGRATIONS).unwrap();
    assert_eq!(read(&conn, "SELECT session || ' ' || coalesce(brief, 'none') || ' ' || brief_tries FROM boss_chapters ORDER BY id"), ["s1 none 0", "s2 owed 1000"], "its agent has no tool that reads one: its row asks for a Restart");
}

#[test]
fn ac324_an_upgrade_counts_the_interval_of_a_boss_that_was_on_and_of_no_other() {
    let (mut conn, path, _) = journaled("looks-later");
    conn.execute_batch("INSERT INTO projects (id, name, color, dir, place) VALUES ('on', 'on', 1, '/w', 0), ('was', 'was', 1, '/w', 1), ('set', 'set', 1, '/w', 2);
        INSERT INTO boss_seats (project, state, started_at) VALUES ('on', 'on', 5), ('was', 'off', 5), ('set', 'off', NULL);").unwrap();
    upgrade(&mut conn, &path, &MIGRATIONS).unwrap();
    assert_eq!(read(&conn, "SELECT project || ' ' || (digest_at > 0) FROM boss_seats ORDER BY project"), ["on 1", "set 0", "was 1"], "one whose settings alone were saved has its first Turn on to come");
}

#[test]
fn ac321_an_upgrade_that_loses_or_changes_a_row_fails_whole() {
    let (mut conn, path, version) = journaled("journal-rebuilt");
    let was = (read(&conn, ROWS), read(&conn, REMARKS));
    let after = |step: &'static str| MIGRATIONS[..version].iter().copied().chain([step]).collect::<Vec<_>>();
    let anew = |rows: &str| format!("CREATE TABLE kept AS SELECT * FROM boss_remarks; DROP TABLE boss_remarks; CREATE TABLE anew AS {rows}; DROP TABLE boss_journal;
        ALTER TABLE anew RENAME TO boss_journal; ALTER TABLE kept RENAME TO boss_remarks;").leak() as &'static str;
    for (what, step) in [("both tables", "DROP TABLE boss_remarks; DROP TABLE boss_journal;"), ("the remarks", "DROP TABLE boss_remarks; CREATE TABLE boss_remarks (id, row, text, at);"),
        ("a row with no remark", anew("SELECT * FROM boss_journal WHERE outcome IS NOT NULL")), ("a row's words", anew("SELECT id, project, at, kind, what, task, session, 'x' AS why, typed, outcome, result, lasting, ended_at FROM boss_journal"))] {
        assert!(upgrade(&mut conn, &path, &after(step)).is_err(), "{what}");
        assert_eq!((read(&conn, ROWS), read(&conn, REMARKS)), was, "{what}");
        assert!(conn.execute("DELETE FROM boss_journal", []).is_err(), "{what}: its guards stand");
    }
    upgrade(&mut conn, &path, &after(anew("SELECT * FROM boss_journal"))).unwrap();     // the same rows in a table made anew
    assert_eq!((read(&conn, ROWS), read(&conn, REMARKS)), was);
}

/// Every column a row has by then is guarded, one that a later migration added among them.
#[test]
fn ac321_an_upgrade_that_loses_what_a_later_column_holds_fails_whole() {
    let (mut conn, path, _) = journaled("journal-columns");
    upgrade(&mut conn, &path, &MIGRATIONS).unwrap();
    conn.execute_batch("INSERT INTO boss_journal (project, at, kind, what, owner, call) VALUES ('api', unixepoch(), 'act', 'update_schedule', 'confirm', '{}')").unwrap();
    let whole = "SELECT json_array(id, look, owner, call) FROM boss_journal ORDER BY id";
    let was = read(&conn, whole);
    for (what, change) in [("the word", "UPDATE boss_journal SET owner = NULL"), ("the call", "UPDATE boss_journal SET call = NULL"), ("the look", "UPDATE boss_journal SET look = 1"), ("a column", "ALTER TABLE boss_journal DROP COLUMN call")] {
        // its guards taken away first, as a table made anew would have none
        let guards = read(&conn, "SELECT name FROM sqlite_master WHERE type = 'trigger' AND sql LIKE '%boss_journal%'");
        let step = format!("{}{change};", guards.iter().map(|g| format!("DROP TRIGGER {g};")).collect::<String>()).leak() as &'static str;
        assert!(upgrade(&mut conn, &path, &MIGRATIONS.iter().copied().chain([step]).collect::<Vec<_>>()).is_err(), "{what}");
        assert_eq!(read(&conn, whole), was, "{what}");
    }
}

/// What the Boss's words set going before the upgrade was not kept, in a run, a wait, a schedule's firing and a queued commit: each
/// counts as the Boss's work where the project had one, a human's own press aside (AC-327).
#[test]
fn ac327_an_upgrade_counts_what_it_does_not_know_as_the_boss_s_work() {
    let path = crate::testutil::fresh_dir("led-upgrade").join("kanban.sqlite");
    let mut conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let before = MIGRATIONS.iter().position(|m| m.contains("CREATE TABLE boss_told")).expect("its migration");
    upgrade(&mut conn, &path, &MIGRATIONS[..before]).unwrap();
    for project in ["had", "none"] {
        conn.execute_batch(&format!("INSERT INTO projects (id, name, color, dir, place) VALUES ('{project}', '{project}', 1, '/w', 0);
            INSERT INTO tasks (id, number, project, status, severity, rank, owner, updated_at, title, body)
                SELECT '{project}-' || value, value + (SELECT count(*) FROM tasks), '{project}', 'TODO', 'P2', value, 'human', 1, 't', '' FROM json_each('[1,2,3]');
            INSERT INTO run_waits (task, agent_id, project, status, body, at) VALUES ('{project}-1', 'a', '{project}', 'TODO', '{{\"manager\":\"manager:{project}\"}}', 1),
                ('{project}-2', 'a', '{project}', 'TODO', '{{\"comment\":\"mine\"}}', 1), ('{project}-3', 'a', '{project}', 'TODO', 'not json', 1);
            INSERT INTO events (id, task, author, kind, data, at) VALUES ('{project}-e', '{project}-3', 'dispatcher', 'why', '{{\"run_now_by\":\"manager:{project}\"}}', 1);
            INSERT INTO integration_entries (task, project, commit_sha, result, author, queued_at) VALUES ('{project}-3', '{project}', '{project}-sha', '', 'human', 1);")).unwrap();
    }
    conn.execute_batch("INSERT INTO boss_seats (project, state) VALUES ('had', 'off'); INSERT INTO boss_chapters (project, session, cause, began_at, ended_at) VALUES ('had', 's', 'turned on', 1, 2);").unwrap();
    upgrade(&mut conn, &path, &MIGRATIONS).unwrap();
    assert_eq!(read(&conn, "SELECT task || ' ' || coalesce(json_extract(body, '$.led'), 'human') FROM run_waits WHERE json_valid(body) ORDER BY task"), ["had-1 1", "had-2 human", "none-1 human", "none-2 human"]);
    assert_eq!(read(&conn, "SELECT id || ' ' || coalesce(json_extract(data, '$.led'), 'none') FROM events WHERE kind = 'why' ORDER BY id"), ["had-e 1", "none-e none"]);
    assert_eq!(read(&conn, "SELECT commit_sha FROM boss_commits"), ["had-sha"]);
    assert_eq!(read(&conn, "SELECT task FROM run_waits WHERE body = 'not json' ORDER BY task"), ["had-3", "none-3"], "what cannot be read stands as it was, and stops no upgrade");
}

/// A Boss turned on before the upgrade: its first day is the earliest trace of it, while the journal lost its first press; what it
/// spends, and its texts beside a human's keys, count from the upgrade on (AC-329).
#[test]
fn ac329_an_upgrade_finds_a_boss_s_first_day() {
    let path = crate::testutil::fresh_dir("measure-upgrade").join("kanban.sqlite");
    let mut conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let before = MIGRATIONS.iter().position(|m| m.contains("CREATE TABLE boss_usage")).expect("its migration");
    upgrade(&mut conn, &path, &MIGRATIONS[..before]).unwrap();
    for project in ["old", "press", "never"] {
        conn.execute_batch(&format!("INSERT INTO projects (id, name, color, dir, place) VALUES ('{project}', '{project}', 1, '/w', 0)")).unwrap();
    }
    conn.execute_batch("INSERT INTO boss_seats (project, state, started_at) VALUES ('old', 'on', 900), ('press', 'off', NULL), ('never', 'off', NULL);
        INSERT INTO boss_chapters (project, session, cause, began_at) VALUES ('old', 's', 'turned on', 100);
        INSERT INTO boss_journal (project, at, kind, what) VALUES ('old', 800, 'seat', 'Turned on'), ('press', 70, 'seat', 'Turned on'), ('press', 80, 'seat', 'Turned off');
        INSERT INTO tasks (id, number, project, status, severity, rank, owner, updated_at, title, body) VALUES ('t', 1, 'old', 'TODO', 'P2', 1, 'human', 1, 't', '');
        INSERT INTO boss_answers (row, project, task, question, rule) SELECT id, project, 't', 'q', 'r' FROM boss_journal WHERE project = 'old'").unwrap();
    upgrade(&mut conn, &path, &MIGRATIONS).unwrap();
    assert_eq!(read(&conn, "SELECT project || ' ' || coalesce(first_on, 'none') || ' ' || (coalesce(counted_from, 0) > 900) FROM boss_seats ORDER BY project"), ["never none 0", "old 100 1", "press 70 1"]);
    assert_eq!(read(&conn, "SELECT coalesce(given_at, 'unknown') FROM boss_answers"), ["unknown"], "its call is not the time it was given");
}
