// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-297: the source is only read. Its store file and state files stay as they were, nothing beside them is
//! removed, and a server that starts on it while the copy is made keeps its -wal and -shm.

use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::Connection;

use super::run;
use super::tests::{fixture, moved, rows, snapshot, unchanged};

fn beside(db: &Path, ext: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(format!("{}{ext}", db.display()))
}

#[test]
fn ac297_a_stopped_source_stays_as_it_was() {
    let f = fixture("u");
    let before = snapshot(&f.from);
    run(&moved(&f)).unwrap();
    unchanged(&f, &before);
}

#[test]
fn ac297_a_server_starting_on_the_source_during_the_copy_keeps_its_wal_and_shm() {
    let f = fixture("w");
    let db = f.from.join("state/kanban.sqlite");
    // enough pages that the copy lasts while the server starts
    Connection::open(&db).unwrap().execute_batch("CREATE TABLE bulk (b BLOB);
        WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 20000) INSERT INTO bulk SELECT randomblob(2000) FROM n;").unwrap();
    assert!(!beside(&db, "-wal").exists() && !beside(&db, "-shm").exists(), "a stopped store: its last connection took them");
    let copying = f.root.join(".moved.relocating/state/kanban.sqlite");
    let (server_db, done) = (db.clone(), f.to.clone());
    let server = std::thread::spawn(move || {
        let t0 = Instant::now();
        while !copying.exists() {
            assert!(t0.elapsed() < Duration::from_secs(30), "the copy never started");
            std::thread::sleep(Duration::from_micros(200));
        }
        // the source's terminumd starting: it opens the store and writes, its -wal and -shm made now
        let c = Connection::open(&server_db).unwrap();
        c.execute("INSERT INTO meta (key, value) VALUES ('first', 'during the copy')", []).unwrap();
        assert!(!done.exists(), "the server started before the copy was published");
        c
    });
    run(&moved(&f)).unwrap();
    let c = server.join().unwrap();
    assert!(beside(&db, "-shm").exists(), "the running server's -shm is never removed");
    assert!(beside(&db, "-wal").exists(), "the running server's -wal is never removed");
    c.execute("INSERT INTO meta (key, value) VALUES ('second', 'after the copy')", []).unwrap();
    let other = Connection::open(&db).unwrap();
    let seen: i64 = other.query_row("SELECT COUNT(*) FROM meta WHERE key IN ('first', 'second')", [], |r| r.get(0)).unwrap();
    assert_eq!(seen, 2, "another connection sees both of the server's commits: one wal-index");
    drop((c, other));
    assert_eq!(rows(&db, "PRAGMA integrity_check"), ["ok"]);
    assert_eq!(rows(&db, "SELECT value FROM meta WHERE key IN ('first', 'second') ORDER BY key"), ["during the copy", "after the copy"], "both commits kept");
}
