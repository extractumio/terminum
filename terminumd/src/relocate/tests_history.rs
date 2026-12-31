// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-297 "History": the new server's copy of a split keeps what its projects did on the old machine's own tmux
//! (`--history <name>`): every run with its usage, task links and Supervisor round, every message, input and measure,
//! under keys of a host nothing reaches; links, memberships and state files' entries go, nothing is restored, the
//! report counts each kept project's rows kept and lost; live work there refuses the copy.

use std::path::Path;

use rusqlite::Connection;

use super::tests::{args, fixture, read, rows, Fixture, K3};
use super::{run, Args};

const HIST: &str = "tmux:old:terminum:%3";

/// tests.rs's fixture with, on the old machine's own tmux (K3), api's run ended, its usage and Supervisor round,
/// a Supervisor mark, api's message, input and measure, and api's pool agent on the old machine.
fn history(tag: &str) -> Fixture {
    let f = fixture(tag);
    let c = Connection::open(f.from.join("state/kanban.sqlite")).unwrap();
    let run: String = c.query_row("SELECT id FROM runs WHERE pane_key = ?1", [K3], |r| r.get(0)).unwrap();
    c.execute_batch(&format!("
        UPDATE runs SET state = 'closed' WHERE id = '{run}';
        INSERT INTO usage (run, agent_id, at, input, output, cache_write, cache_read) VALUES ('{run}', 'a', 1, 1, 1, 0, 0), ('{run}', 'a', 2, 1, 1, 0, 0);
        INSERT INTO supervisor_rounds (id, run, project, generation, fingerprint, signal_revision, case_file, deadline, ended_at) VALUES ('rd1', '{run}', 'api', 1, 'fp', 1, 'c', 1, 2);
        INSERT INTO supervisor_panes (pane_key, project, generation, round) VALUES ('{K3}', 'api', 1, 'rd1');
        INSERT INTO messages (at, sender, via, pane, host, cwd, project, text) VALUES (2, 'human', 'page', '{K3}', 'local', '/Users/alex/api', 'api', 'make test');
        INSERT INTO inputs (at, ended, sender, component, kind, text, bytes, pane, machine, project, version) VALUES (2, 2, 'human', 'page', 'keys', 'ls', 2, '{K3}', 'm', 'api', 'v');
        INSERT INTO user_interaction (at, ended, kind, surface, target, n, amount, pane, project, device) VALUES (2, 2, 'click', 'list', 'x', 1, 0, '{K3}', 'api', 'mac');
        INSERT INTO agents (id, project, name, kind, command, color) VALUES ('ag-api', 'api', 'apibot', 'claude', 'claude', 1);")).unwrap();
    f
}

/// The kept split: api only, devbox the new server's own, the old machine's servers history of "old".
fn split(f: &Fixture, to: &str, history: Option<&str>, drops: &[&str]) -> Args {
    Args { to: f.root.join(to), keep_projects: vec!["api".into()], history: history.map(str::to_string), ..args(f, &["devbox:default=local:main"], drops) }
}

fn count(db: &Path, q: &str) -> i64 {
    Connection::open(db).unwrap().query_row(q, [], |r| r.get(0)).unwrap()
}

/// api's rows per table: the runs, their usage, task links and rounds, its messages, inputs and measures.
const API: [&str; 7] = [
    "SELECT COUNT(*) FROM runs WHERE project = 'api'",
    "SELECT COUNT(*) FROM usage u JOIN runs r ON r.id = u.run WHERE r.project = 'api'",
    "SELECT COUNT(*) FROM run_tasks m JOIN runs r ON r.id = m.run WHERE r.project = 'api'",
    "SELECT COUNT(*) FROM supervisor_rounds WHERE project = 'api'",
    "SELECT COUNT(*) FROM messages WHERE pane IN (SELECT pane_key FROM project_members WHERE project = 'api') OR project = 'api' OR pane LIKE 'tmux:old:%'",
    "SELECT COUNT(*) FROM inputs WHERE project = 'api'",
    "SELECT COUNT(*) FROM user_interaction WHERE project = 'api'",
];

#[test]
fn ac297_history_keeps_a_kept_projects_records_of_the_old_machine() {
    let f = history("hk");
    let src = f.from.join("state/kanban.sqlite");
    let before: Vec<i64> = API.iter().map(|q| count(&src, q)).collect();
    assert!(before.iter().all(|n| *n > 0), "the fixture holds each: {before:?}");
    let report = run(&split(&f, "new", Some("old"), &[])).unwrap().text();
    let db = f.root.join("new/state/kanban.sqlite");
    let after: Vec<i64> = API.iter().map(|q| count(&db, q)).collect();
    assert_eq!(after, before, "no row of api is lost: {report}");
    for (table, column, _) in super::store::HISTORY.into_iter().filter(|h| h.2) {
        assert_eq!(rows(&db, &format!("SELECT DISTINCT \"{column}\" FROM \"{table}\" WHERE \"{column}\" LIKE 'tmux:old:%'")), [HIST], "{table}.{column} keeps its pane as history");
    }
    assert_eq!(rows(&db, "SELECT COALESCE(pane_key, 'NULL') || ' ' || COALESCE(host, 'NULL') || ' ' || state FROM runs WHERE host IS NULL"), ["NULL NULL closed"],
        "the run keeps its row, loses its pane, and its machine is the server's own");
    assert_eq!(rows(&db, "SELECT COALESCE(session_key, 'NULL') || ' ' || COALESCE(made_in, 'NULL') FROM tasks WHERE title = 'linked'"), ["NULL NULL"]);
    for q in ["SELECT pane_key FROM project_members WHERE pane_key LIKE 'tmux:old:%' OR pane_key LIKE 'tmux:local:terminum:%'",
              "SELECT pane_key FROM supervisor_panes", "SELECT start FROM servers WHERE start LIKE 'tmux:old:%' OR start LIKE 'tmux:local:terminum:%'"] {
        assert!(rows(&db, q).is_empty(), "live state of a closed pane goes: {q}");
    }
    assert_eq!(rows(&db, "SELECT COALESCE(host, 'own') FROM projects WHERE id = 'api' UNION ALL SELECT COALESCE(host, 'own') FROM agents"), ["own", "own"],
        "the project and its pool agent live on the new server's own machine");
    assert_eq!(rows(&db, "SELECT DISTINCT host FROM messages WHERE pane = 'tmux:old:terminum:%3'"), ["local"], "its folder's messages stay the server's own machine's");
    let state = f.root.join("new/state");
    let layout = read(&state.join("layout.json"));
    assert!(layout["sessions"].as_array().unwrap().is_empty() && layout["servers"].as_object().unwrap().keys().all(|k| !k.starts_with("old:")), "nothing restored: {layout}");
    let settings = read(&f.root.join("new/settings.json"));
    assert!(settings["hosts"].get("old").is_none() && settings["attach"].get("default").is_none(), "no host record, nothing attached: {settings}");
    assert!(!state.join("lastlines/local@terminum").exists() && !state.join("lastlines/old@terminum").exists());
    for file in ["plans.json", "unread.json", "workspaces.json", "scheduled-prompts.json"] {
        let text = std::fs::read_to_string(state.join(file)).unwrap();
        assert!(!text.contains("tmux:old:") && !text.contains(K3), "{file}: a closed pane's state goes: {text}");
    }
    assert!(report.contains("project API: ") && report.contains("2 runs kept") && report.contains("1 sessions' panes closed") && report.contains("2 runs' usage rows kept") && !report.contains(" lost"), "{report}");
    assert!(report.contains("history under host old") && report.contains("none of them is restored"), "{report}");
}

#[test]
fn ac297_dropping_the_old_machine_says_what_each_kept_project_loses() {
    let f = history("hd");
    let report = run(&split(&f, "dropped", None, &["local:terminum", "local:default"])).unwrap().text();
    let db = f.root.join("dropped/state/kanban.sqlite");
    assert_eq!(count(&db, "SELECT COUNT(*) FROM runs WHERE project = 'api'"), 1, "{report}");
    for lost in ["1 runs lost", "2 runs' usage rows lost", "1 Supervisor rounds lost", "1 messages lost", "1 inputs lost", "1 runs kept"] {
        assert!(report.contains(lost), "{lost}: {report}");
    }
}

#[test]
fn ac297_history_refusals_write_nothing() {
    let f = history("hr");
    let check = |a: Args, says: &str| {
        let to = a.to.clone();
        let err = run(&a).err().unwrap_or_else(|| panic!("{says}: refused"));
        assert!(err.contains(says), "{says}: {err}");
        assert!(!to.exists(), "{says}: nothing written");
    };
    check(split(&f, "n1", Some("local"), &[]), "--history local: the server's own machine is `local`");
    check(split(&f, "n2", Some("devbox"), &[]), "--history devbox: the map names host devbox");
    check(Args { to: f.root.join("n5"), history: Some("mac".into()), ..args(&f, &["local:terminum=mac:default", "devbox:default=local:main"], &["ci"]) },
        "--history mac: the map names host mac");
    check(split(&f, "n3", Some("ci"), &[]), "--history ci: the state names a host ci");
    check(Args { to: f.root.join("n4"), history: Some("old".into()), drop_projects: vec!["api".into()], same_machine: true, ..args(&f, &[], &[]) },
        "--history keeps the old machine's sessions as history on another server");
    let db = f.from.join("state/kanban.sqlite");
    let c = Connection::open(&db).unwrap();
    let live = [
        ("UPDATE runs SET state = 'working' WHERE pane_key IS NULL OR pane_key = 'tmux:local:terminum:%3'", "UPDATE runs SET state = 'closed' WHERE host IS NULL", "a run not ended ("),
        ("INSERT INTO integration_batches (project, number, tasks, base_sha, state, created_at) VALUES ('api', 7, '[]', 'b', 'checking', 1)", "DELETE FROM integration_batches",
            "an integration batch not ended (batch 7)"),
        ("UPDATE supervisor_rounds SET ended_at = NULL", "UPDATE supervisor_rounds SET ended_at = 2", "a Supervisor round not ended (round rd1)"),
        ("UPDATE tasks SET status = 'IN PROGRESS' WHERE title = 'linked'", "UPDATE tasks SET status = 'TODO' WHERE title = 'linked'", "a task IN PROGRESS linked to one of its sessions ("),
    ];
    for (n, (start, end, says)) in live.into_iter().enumerate() {
        c.execute_batch(start).unwrap();
        check(split(&f, &format!("l{n}"), Some("old"), &[]), says);
        check(split(&f, &format!("d{n}"), None, &["local:terminum", "local:default"]), "Live work on the old machine does not travel: end it first");
        c.execute_batch(end).unwrap();
    }
    // a rehearsal copy lets live work go instead; the old machine becoming a host takes it with it
    c.execute_batch("UPDATE runs SET state = 'working'").unwrap();
    run(&Args { rehearsal: true, ..split(&f, "r", Some("old"), &[]) }).unwrap();
    run(&Args { to: f.root.join("m"), keep_projects: vec!["api".into()], ..args(&f, &["local:terminum=mac:default", "devbox:default=local:main"], &["local:default"]) }).unwrap();
}

#[test]
fn ac297_history_without_a_project_scope_and_beside_a_mapped_server() {
    let f = history("hm");
    // the whole installation moves: every project's records of the old machine stay as history
    let whole = run(&Args { to: f.root.join("w"), history: Some("old".into()), ..args(&f, &["devbox:default=local:main"], &["ci"]) }).unwrap().text();
    let db = f.root.join("w/state/kanban.sqlite");
    assert_eq!(rows(&db, "SELECT DISTINCT pane FROM messages WHERE pane LIKE 'tmux:old:%'"), [HIST], "{whole}");
    assert_eq!(rows(&db, "SELECT COALESCE(host, 'own') FROM projects WHERE id = 'api'"), ["own"]);
    // one server of the old machine becomes host mac's, the other is history: the machine travels to mac, so its
    // projects and runs name mac, and the history server's keys are old's
    let c = Connection::open(f.from.join("state/kanban.sqlite")).unwrap();
    c.execute("INSERT INTO messages (at, sender, via, pane, host, cwd, project, text) VALUES (3, 'human', 'page', 'tmux:local:default:%5', 'local', '/Users/alex/api', 'api', 'notes')", []).unwrap();
    drop(c);
    let report = run(&Args { to: f.root.join("x"), history: Some("old".into()), ..args(&f, &["local:terminum=mac:default", "devbox:default=local:main"], &["ci"]) }).unwrap().text();
    assert!(report.contains("sessions on servers no --server maps and no --drop names are history under host old") && report.contains("host mac lists the old machine's sessions: "), "each note says which sessions it means: {report}");
    assert!(report.contains("resumes in its folder on host mac, so") && whole.contains("resumes in its folder on this machine, so"), "{report} {whole}");
    let db = f.root.join("x/state/kanban.sqlite");
    assert_eq!(rows(&db, "SELECT pane FROM messages WHERE text = 'notes'"), ["tmux:old:default:%5"]);
    assert_eq!(rows(&db, "SELECT DISTINCT pane FROM messages WHERE pane LIKE '%:%3'"), ["tmux:mac:default:%3"]);
    assert_eq!(rows(&db, "SELECT COALESCE(host, 'own') FROM projects WHERE id = 'api'"), ["mac"]);
    assert!(read(&f.root.join("x/settings.json"))["hosts"].get("old").is_none());
}
