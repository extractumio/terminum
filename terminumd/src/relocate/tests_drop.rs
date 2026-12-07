// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-297: a dropped host leaves nothing readable in the copy: its rows, a run's own rows, its bookmarks and the
//! store's freed pages; free text naming it is kept and said where; a bookmark of a moved pane follows it.

use std::collections::BTreeSet;

use rusqlite::Connection;
use serde_json::json;

use super::run;
use super::tests::{fixture, moved, read, rows, snapshot, CI, K3};

const WORDS: &str = "qxzzyq";

#[test]
fn ac297_every_reference_to_a_dropped_row_is_handled() {
    let f = fixture("g");
    let c = Connection::open(f.from.join("state/kanban.sqlite")).unwrap();
    let mut st = c.prepare("SELECT m.name, p.\"from\", p.\"table\", p.on_delete FROM sqlite_master m, pragma_foreign_key_list(m.name) p WHERE m.type = 'table'").unwrap();
    let refs: Vec<(String, String, String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap().map(Result::unwrap).collect();
    let mut deleted: BTreeSet<String> = super::store::deleting().into_iter().map(str::to_string).collect();
    // a CASCADE child goes with its row, and so on down
    loop {
        let more: Vec<String> = refs.iter().filter(|r| r.3 == "CASCADE" && deleted.contains(&r.2) && !deleted.contains(&r.0)).map(|r| r.0.clone()).collect();
        if more.is_empty() {
            break;
        }
        deleted.extend(more);
    }
    let handled: BTreeSet<(&str, &str)> = super::store::RUN_ROWS.iter().map(|r| (r.0, r.1)).collect();
    let missed: Vec<String> = refs.iter()
        .filter(|r| deleted.contains(&r.2) && !matches!(r.3.as_str(), "CASCADE" | "SET NULL" | "SET DEFAULT") && !handled.contains(&(r.0.as_str(), r.1.as_str())))
        .map(|r| format!("{}.{} -> {}", r.0, r.1, r.2)).collect();
    assert!(missed.is_empty(), "references to rows a drop deletes that relocate/store.rs RUN_ROWS does not name: {missed:?}");
    assert!(deleted.contains("supervisor_decisions"), "the walk follows CASCADE: {deleted:?}");
}

#[test]
fn ac297_a_dropped_host_leaves_nothing_readable() {
    let f = fixture("d");
    let db = f.from.join("state/kanban.sqlite");
    let c = Connection::open(&db).unwrap();
    let ci_run: String = c.query_row("SELECT id FROM runs WHERE host = 'ci'", [], |r| r.get(0)).unwrap();
    c.execute_batch(&format!("
        INSERT INTO messages (at, sender, via, pane, host, cwd, text) VALUES (2, 'human', 'page', '{CI}', 'ci', '/srv/ci', '{WORDS} typed on ci');
        INSERT INTO inputs (at, ended, sender, component, kind, text, bytes, pane, machine, version) VALUES (2, 2, 'human', 'page', 'keys', '{WORDS} keys', 9, '{CI}', 'ci', 'v');
        INSERT INTO usage (run, agent_id, at, input, output, cache_write, cache_read) VALUES ('{ci_run}', 'a', 1, 1, 1, 0, 0);
        INSERT INTO supervisor_rounds (id, run, project, generation, fingerprint, signal_revision, case_file, deadline) VALUES ('rd1', '{ci_run}', 'api', 1, 'fp', 1, 'c', 1);
        INSERT INTO supervisor_panes (pane_key, project, generation, round) VALUES ('{K3}', 'api', 1, 'rd1');
        UPDATE tasks SET body = body || ' and {CI}';")).unwrap();
    drop(c);
    std::fs::write(f.from.join("state/web-bookmarks.json"), json!({"version": 4, "items": [
        {"id": "b1", "key": K3, "created": null, "n": 1, "text": "kept", "note": "", "title": "", "host": null, "at": 1},
        {"id": "b2", "key": CI, "created": null, "n": 1, "text": format!("{WORDS} marked"), "note": "", "title": "", "host": "ci", "at": 1}]}).to_string()).unwrap();
    let report = run(&moved(&f)).unwrap().text();
    let to = f.to.join("state/kanban.sqlite");
    assert_eq!(rows(&to, "SELECT CAST(COUNT(*) AS TEXT) FROM supervisor_rounds"), ["0"], "{report}");
    assert_eq!(rows(&to, "SELECT CAST(COUNT(*) AS TEXT) FROM usage"), ["0"], "a dropped run's own rows go");
    assert_eq!(rows(&to, "SELECT pane_key || ' ' || COALESCE(round, '-') FROM supervisor_panes"), ["tmux:mac:default:%3 -"], "a kept row loses its reference");
    assert_eq!(rows(&to, "SELECT CAST(COUNT(*) AS TEXT) FROM inputs"), ["0"], "an input on ci goes with its pane");
    assert!(rows(&to, &format!("SELECT CAST(rowid AS TEXT) FROM messages_fts WHERE messages_fts MATCH '{WORDS}'")).is_empty());
    assert_eq!(read(&f.to.join("state/web-bookmarks.json"))["items"], json!([
        {"id": "b1", "key": "tmux:mac:default:%3", "created": null, "n": 1, "text": "kept", "note": "", "title": "", "host": "mac", "at": 1}]),
        "a moved pane's bookmark follows it, a dropped one's goes");
    let number = rows(&to, "SELECT CAST(number AS TEXT) FROM tasks")[0].clone();
    assert!(report.contains(&format!("free text naming a dropped server is kept as written, in: tasks.body (task {number})")), "{report}");
    assert!(report.contains("left as they are: folders and paths"), "{report}");
    for (path, bytes) in snapshot(&f.to) {
        assert!(!bytes.windows(WORDS.len()).any(|w| w == WORDS.as_bytes()), "{} still holds the dropped host's words", path.display());
    }
}
