// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! No migration after the journal's edits or erases a row of it, or leaves it unguarded (terminum-boss.md AC-321).

use super::*;

const ROWS: &str = "SELECT json_array(id, project, at, kind, what, subject, why, typed, outcome, result, lasting, ended_at) FROM boss_journal ORDER BY id";
const REMARKS: &str = "SELECT json_array(id, row, text, at) FROM boss_remarks ORDER BY id";
/// What the guards refuse, each on a row under 180 days old.
const CHANGES: [&str; 6] = ["UPDATE boss_journal SET why = 'x'", "UPDATE boss_journal SET result = 'x' WHERE outcome IS NOT NULL", "DELETE FROM boss_journal",
    "INSERT OR REPLACE INTO boss_journal (id, project, at, kind, what) VALUES (1, 'api', 1, 'act', 'x')", "UPDATE boss_remarks SET text = 'x'", "DELETE FROM boss_remarks"];

fn read(conn: &Connection, query: &str) -> Vec<String> {
    conn.prepare(query).unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
}

/// A store as the journal's own migration left it, with rows and a remark; and that migration's version.
fn journaled(tag: &str) -> (Connection, PathBuf, usize) {
    let path = crate::testutil::fresh_store_path(tag);
    let mut conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let version = MIGRATIONS.iter().position(|m| m.contains("CREATE TABLE boss_journal")).expect("the journal's migration") + 1;
    upgrade(&mut conn, &path, &MIGRATIONS[..version]).unwrap();
    conn.execute_batch("INSERT INTO boss_journal (project, at, kind, what, subject, why, outcome, result, ended_at) VALUES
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
fn ac321_a_migration_that_drops_the_table_fails_whole() {
    let (mut conn, path, version) = journaled("journal-rebuilt");
    let was = (read(&conn, ROWS), read(&conn, REMARKS));
    let rebuild = "CREATE TABLE anew AS SELECT * FROM boss_journal; DROP TABLE boss_journal; ALTER TABLE anew RENAME TO boss_journal;";
    let later: Vec<&str> = MIGRATIONS[..version].iter().copied().chain([rebuild]).collect();
    assert!(upgrade(&mut conn, &path, &later).is_err());
    assert_eq!((read(&conn, ROWS), read(&conn, REMARKS)), was);
}
