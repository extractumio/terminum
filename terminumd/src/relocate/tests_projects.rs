// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-297: a relocation keeps only some projects (the new server's copy) or drops some (the old machine's pruned
//! copy, `--same-machine`): no row, entry, file or byte of the copy keeps a removed project or its panes, a kept
//! row's reference into one goes, and the refusals write nothing.

use std::collections::BTreeSet;
use std::path::Path;

use rusqlite::Connection;
use serde_json::json;

use super::tests::{args, fixture, read, rows, snapshot, write, Fixture, K3};
use super::{run, Args};
use crate::tasks::ops::{self, NewTask};
use crate::tasks::store::{Store, HUMAN};

/// Words only project "web" holds, and words only Default and a pane of no project hold.
const WEB: &str = "wbwbq";
const DEF: &str = "dfdfq";
/// Project web's panes: one on the old machine's own tmux, one on host "lab", which only web uses.
const K7: &str = "tmux:local:terminum:%7";
const LAB: &str = "tmux:lab:default:%4";
/// A pane of no project.
const K9: &str = "tmux:local:terminum:%9";
/// A pane no project has as a member, named only by api's message: api's.
const K11: &str = "tmux:local:terminum:%11";
const WEB_FILE: &str = "0123456789abcdef0123456789abcdef";
const API_FILE: &str = "fedcba9876543210fedcba9876543210";
/// An upload no task or report holds.
const LOOSE_FILE: &str = "00000000000000000000000000000001";

/// tests.rs's fixture (project "api", ID letters API) and project "web" (WEB) on host "lab" with a task, its
/// comment and file, a schedule, a run, a report, a pool agent, messages, an input, its panes' files; Default's
/// task; an api task blocked by web's, one under web's and one made in web's pane; a message of a pane of no
/// project; an upload of no task; a sessions folder of web's that holds no entry.
fn split(tag: &str) -> Fixture {
    let f = fixture(tag);
    let state = f.from.join("state");
    let s = Store::open(state.join("kanban.sqlite"));
    s.with(|tx| {
        let sql = super::store::sql;
        tx.execute_batch(&format!("
            UPDATE projects SET prefix = 'API' WHERE id = 'api';
            INSERT INTO projects (id, name, color, host, dir, place, prefix) VALUES ('web', '{WEB} site', 2, 'lab', '/Users/alex/{WEB}', 1, 'WEB');
            INSERT INTO project_members (project, pane_key, place) VALUES ('web', '{K7}', 5), ('web', '{LAB}', 6);
            INSERT INTO list_order (place, part) VALUES (0, 'p:api'), (1, 'p:web'), (2, 'g:{WEB}group');
            INSERT INTO agents (id, project, name, kind, command, color, host) VALUES ('ag-web', 'web', '{WEB}bot', 'claude', 'claude', 1, 'lab');
            INSERT INTO users (id, kind, name, role) VALUES ('agent:pool:ag-web', 'agent', '{WEB}bot', 'agent');
            INSERT INTO servers (start, terminum_id) VALUES ('tmux:lab:default:', 'llll');
            INSERT INTO messages (at, sender, via, pane, host, cwd, project, text) VALUES (3, 'human', 'page', '{K7}', 'local', '/Users/alex/w', 'web', '{WEB} typed'),
                (3, 'human', 'page', '{LAB}', 'lab', '/Users/alex/w', 'web', '{WEB} on lab'), (3, 'human', 'page', '{K9}', 'local', '/tmp', NULL, '{DEF} loose'),
                (3, 'human', 'page', '{K11}', 'local', '/tmp', 'api', 'api note');
            INSERT INTO inputs (at, ended, sender, component, kind, text, bytes, pane, machine, project, version) VALUES (3, 3, 'human', 'page', 'keys', '{WEB} keys', 9, '{LAB}', 'lab', 'web', 'v');
            INSERT INTO user_interaction (at, ended, kind, surface, target, n, amount, pane, project, device) VALUES (3, 3, 'click', 'list', '{DEF}x', 1, 0, NULL, NULL, 'mac');
            INSERT INTO supervisor_line_failures (channel, failure) VALUES (1, '{DEF} line');
            INSERT INTO project_supervisor (project, enabled, generation, enabled_at) VALUES ('web', 1, 1, 1);
            INSERT INTO boss_journal (project, at, kind, what, why) VALUES ('web', unixepoch(), 'act', 'run_task', '{WEB} is due'), ('api', unixepoch(), 'act', 'run_task', 'api is due'),
                ('gone', unixepoch(), 'act', 'run_task', 'it is due in a project deleted since');
            INSERT INTO boss_constitutions (project, parts, rev) VALUES ('web', '{{\"rules\":\"{WEB} rules\"}}', 1), ('api', '{{\"rules\":\"api rules\"}}', 1);
            INSERT INTO boss_notes (project, text, at) VALUES ('web', '{WEB} promised', 3), ('api', 'api promised', 3);
            INSERT INTO boss_remarks (row, text, at) SELECT id, project || '{WEB} seen', 3 FROM boss_journal WHERE project = 'web' UNION ALL SELECT id, 'api seen', 3 FROM boss_journal WHERE project = 'api';
            INSERT INTO boss_looks (row, conversation, turn) SELECT id, '{WEB} talk', 'p1' FROM boss_journal WHERE project = 'web';")).map_err(sql)?;
        let web = ops::create(tx, HUMAN, NewTask { title: format!("{WEB} title"), text: format!("{WEB} body"), project: Some("web".into()), session: Some(K7.into()), ..Default::default() }, 2)?;
        crate::tasks::comments::comment(tx, HUMAN, &web.id, &format!("{WEB} comment"), 2)?;
        let api = ops::create(tx, HUMAN, NewTask { title: "blocked".into(), project: Some("api".into()), ..Default::default() }, 2)?;
        let under = ops::create(tx, HUMAN, NewTask { title: "under".into(), project: Some("api".into()), ..Default::default() }, 2)?;
        ops::create(tx, HUMAN, NewTask { title: format!("{DEF} chore"), project: Some("default".into()), ..Default::default() }, 2)?;
        let like = crate::dispatcher::runs::Run { agent_id: "ag-web".into(), agent_name: format!("{WEB}bot"), project: "web".into(), ..Default::default() };
        let run = crate::dispatcher::runs::add(tx, &like, std::slice::from_ref(&web.key), Default::default(), 2)?;
        let api_id: String = tx.query_row("SELECT id FROM tasks WHERE title = 'linked'", [], |r| r.get(0)).map_err(sql)?;
        tx.execute_batch(&format!("
            UPDATE runs SET pane_key = '{LAB}', host = 'lab', state = 'working' WHERE id = '{run}';
            UPDATE tasks SET parent = '{web}' WHERE id = '{under}';
            UPDATE tasks SET made_in = '{K7}' WHERE id = '{api}';
            INSERT INTO files (id, name, bytes, mime, at) VALUES ('{LOOSE_FILE}', 'up.txt', 9, 'text/plain', 2);
            INSERT INTO task_links (task, kind, other, reason, place) VALUES ('{api}', 'blocked_by', '{web}', '', 0);
            INSERT INTO files (id, task, name, bytes, mime, at) VALUES ('{WEB_FILE}', '{web}', '{WEB}.txt', 5, 'text/plain', 2), ('{API_FILE}', '{api_id}', 'api.txt', 3, 'text/plain', 2);
            INSERT INTO schedules (id, cron, number, project, title, body, severity, agent_id, budget_seconds, last_due, author, created_at, updated_at)
                VALUES ('sc-web', '0 3 * * *', 900, 'web', '{WEB} nightly', '{WEB} sweep', 'P2', 'ag-web', 60, 0, 'human', 2, 2);
            INSERT INTO reports (project, number, slug, title, summary, author, role, session_key, task, created_at, updated_at, body)
                VALUES ('web', 1, '{WEB}-r', '{WEB} report', 's', 'human', 'worker', '{K7}', '{web}', 2, 2, '{WEB} found');
            INSERT INTO session_lives (id, pane_key, project) VALUES (70, '{K3}', 'api'), (71, '{K7}', 'web');
            INSERT INTO session_stays (life, project, pane_key, began_at) VALUES (70, 'api', '{K3}', 1), (71, 'web', '{K7}', 1);
            INSERT INTO session_lives (id, pane_key, project, gone) VALUES (72, '{K7}', 'api', 1);
            INSERT INTO session_stays (life, project, pane_key, began_at, ended_at) VALUES (72, 'api', '{K7}', 1, 2), (70, 'web', '{K3}', 0, 1);
            INSERT INTO conversations (id, agent, session, path) VALUES (70, 'claude', 'talk', '/Users/alex/.claude/projects/api/talk.jsonl'), (71, 'claude', '{WEB}-talk', '/Users/alex/{WEB}.jsonl');
            INSERT INTO conversation_runs (conversation, life, began_at, heard_at) VALUES (70, 70, 1, 1), (71, 71, 1, 1);
            INSERT INTO conversation_turns (conversation, turn, sender) VALUES (70, 'p1', 'human'), (71, '{WEB}-p1', 'human');",
            web = web.key, api = api.key, under = under.key)).map_err(sql)?;
        Ok(())
    }).unwrap();
    drop(s);
    for (id, text) in [(WEB_FILE, format!("{WEB} bytes")), (API_FILE, "api".into()), (LOOSE_FILE, format!("{WEB}loose"))] {
        std::fs::create_dir_all(state.join("attachments")).unwrap();
        std::fs::write(state.join("attachments").join(id), text).unwrap();
    }
    let item = |t: &str| json!({"items": [{"text": t}]});
    write(&state.join("plans.json"), &json!({"version": 1, "current": {K3: item("api plan"), K7: item(&format!("{WEB} plan"))}, "archived": [], "servers": {}}));
    write(&state.join("unread.json"), &json!({"unread": [K3, K7, LAB], "servers": {}}));
    write(&state.join("workspaces.json"), &json!({"version": 1, "panes": {K3: {"rev": 2}, LAB: {"rev": 1, "root": format!("/Users/alex/{WEB}")}, "web:[\"\",\"docs\"]": {"rev": 1, "root": format!("/{DEF}")}}}));
    write(&state.join("scheduled-prompts.json"), &json!([{"pane": K3, "text": "later", "at": 1}, {"pane": K7, "text": format!("{WEB} later"), "at": 1}]));
    write(&state.join("web-bookmarks.json"), &json!({"version": 4, "items": [{"id": "b7", "key": K7, "n": 1, "text": format!("{WEB} marked"), "host": null, "at": 1}]}));
    let panes = |ids: &[&str]| json!([{"name": "w", "panes": ids.iter().map(|id| json!({"id": id})).collect::<Vec<_>>()}]);
    write(&state.join("layout.json"), &json!({"version": 2, "at": 100, "identity": "aaaa", "hosts": ["devbox", "ci", "lab"],
        "sessions": [{"name": "api", "windows": panes(&["%3"])}, {"name": format!("{WEB}s"), "windows": panes(&["%7"])}],
        "servers": {"lab:default": {"host": "lab", "at": 90, "identity": "llll", "sessions": [{"name": format!("{WEB}l"), "windows": panes(&["%4"])}]}}}));
    write(&state.join("lastlines/local@terminum/aaaa_7.json"), &json!({"key": K7, "text": format!("{WEB} last")}));
    write(&state.join("lastlines/lab@default/llll_4.json"), &json!({"key": LAB, "text": format!("{WEB} last")}));
    let mut st = read(&f.from.join("settings.json"));
    st["hosts"]["lab"] = json!({"ssh": [format!("{WEB}.example")]});
    st["themes"]["hosts"]["lab"] = json!("dark");
    write(&f.from.join("settings.json"), &st);
    let api_dir = f.from.join("sessions").join(crate::sent::id("local", "/Users/alex/api"));
    let ends = std::fs::read_to_string(api_dir.join("ends.jsonl")).unwrap() + &json!({"key": K7, "line": 9, "text": format!("{WEB} end")}).to_string() + "\n";
    std::fs::write(api_dir.join("ends.jsonl"), ends).unwrap();
    let lab_dir = f.from.join("sessions").join(crate::sent::id("lab", &format!("/Users/alex/{WEB}")));
    write(&lab_dir.join("meta.json"), &json!({"host": "lab", "path": format!("/Users/alex/{WEB}")}));
    std::fs::write(lab_dir.join("ends.jsonl"), json!({"key": LAB, "line": 1, "text": format!("{WEB} end")}).to_string() + "\n").unwrap();
    let bare = f.from.join("sessions").join(crate::sent::id("local", &format!("/Users/alex/docs-{WEB}")));
    write(&bare.join("meta.json"), &json!({"host": "local", "path": format!("/Users/alex/docs-{WEB}")}));
    f
}

fn with(a: Args, keep: &[&str], drop: &[&str], same_machine: bool) -> Args {
    Args { keep_projects: keep.iter().map(|s| s.to_string()).collect(), drop_projects: drop.iter().map(|s| s.to_string()).collect(), same_machine, ..a }
}

/// Every (table, column) of the copy's store whose name says it holds a project.
fn project_columns(c: &Connection) -> Vec<(String, String)> {
    let mut st = c.prepare("SELECT m.name, p.name FROM sqlite_master m, pragma_table_info(m.name) p WHERE m.type = 'table' AND (p.name = 'project' OR p.name LIKE '%\\_project' ESCAPE '\\')").unwrap();
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(Result::unwrap).collect()
}

/// No row of the copy references a removed project, nothing dangles, every pane key of the store and the JSON
/// files is `kept`, and no file holds `words`.
fn nothing_left(to: &Path, removed: &[&str], kept: &BTreeSet<&str>, words: &[&str]) {
    let db = to.join("state/kanban.sqlite");
    let c = Connection::open(&db).unwrap();
    for (table, column) in project_columns(&c) {
        for p in removed {
            let n: i64 = c.query_row(&format!("SELECT COUNT(*) FROM \"{table}\" WHERE \"{column}\" = ?1"), [p], |r| r.get(0)).unwrap();
            assert_eq!(n, 0, "{table}.{column} still names removed project {p}");
        }
    }
    let ids: Vec<String> = rows(&db, "SELECT id FROM projects");
    for p in removed.iter().filter(|p| **p != "default") {
        assert!(!ids.contains(&p.to_string()) && rows(&db, &format!("SELECT part FROM list_order WHERE part = 'p:{p}'")).is_empty(), "{p}");
    }
    let dangling: Vec<String> = c.prepare("PRAGMA foreign_key_check").unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect();
    assert!(dangling.is_empty(), "references to removed rows: {dangling:?}");
    for (table, column) in super::store::key_columns() {
        for v in rows(&db, &format!("SELECT \"{column}\" FROM \"{table}\" WHERE \"{column}\" IS NOT NULL")) {
            assert!(kept.contains(v.as_str()), "{table}.{column} names pane {v}, not a kept one");
        }
    }
    let mut keys = Vec::new();
    for (path, bytes) in snapshot(to) {
        for w in words {
            assert!(!bytes.windows(w.len()).any(|b| b == w.as_bytes()), "{} still holds a removed project's words ({w})", path.display());
        }
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&bytes) {
            super::leftover::visit(&v, &mut |s| keys.extend(crate::tmux::parse_key(s).map(|_| s.to_string())));
        }
    }
    let stray: Vec<_> = keys.iter().filter(|k| !kept.contains(k.as_str())).collect();
    assert!(stray.is_empty(), "files name panes outside the kept ones: {stray:?}");
}

/// The copy's journal is `whose`, and guarded as the source's (terminum-boss.md AC-321).
fn journal_of(db: &Path, whose: &[&str]) {
    assert_eq!(rows(db, "SELECT j.project || coalesce(', ' || r.text, '') FROM boss_journal j LEFT JOIN boss_remarks r ON r.row = j.id ORDER BY j.id"), whose);
    assert!(Connection::open(db).unwrap().execute("DELETE FROM boss_journal", []).unwrap_err().to_string().contains("is kept 180 days"));
}

#[test]
fn ac297_keep_only_the_named_projects() {
    let f = split("ko");
    let a = with(args(&f, &["local:terminum=mac:default", "devbox:default=local:main"], &["local:default", "ci"]), &["API"], &[], false);
    let report = run(&a).unwrap().text();
    assert!(report.contains(", as layout.json names them (those of removed projects left out); "), "{report}");
    let db = f.to.join("state/kanban.sqlite");
    assert_eq!(rows(&db, "SELECT id FROM projects ORDER BY id"), ["api", "default"], "Default stays, empty");
    assert_eq!(rows(&db, "SELECT title FROM tasks ORDER BY title"), ["blocked", "linked", "under"]);
    assert_eq!(rows(&db, "SELECT COALESCE(parent, 'none') FROM tasks WHERE title = 'under'"), ["none"], "a parent in a removed project is unlinked");
    assert_eq!(rows(&db, "SELECT CAST(COUNT(*) AS TEXT) FROM task_links"), ["0"], "a link into a removed project goes");
    assert_eq!(rows(&db, "SELECT COALESCE(made_in, 'none') FROM tasks WHERE title = 'blocked'"), ["none"],
        "a kept task made in a removed project's pane loses the link, and the pane is not kept for it");
    assert_eq!(rows(&db, "SELECT part FROM list_order"), ["p:api"], "the tmux groups' places are no kept project's");
    assert_eq!(rows(&db, "SELECT CAST(COUNT(*) AS TEXT) FROM supervisor_line_failures"), ["0"]);
    assert_eq!(rows(&db, "SELECT l.pane_key || ' ' || c.session || ' ' || t.turn FROM conversations c JOIN conversation_turns t ON t.conversation = c.id JOIN conversation_runs r ON r.conversation = c.id JOIN session_lives l ON l.id = r.life"),
        ["tmux:mac:default:%3 talk p1"], "a kept session's conversation goes with it, a removed one's is gone");
    assert_eq!(rows(&db, "SELECT l.pane_key || ' ' || s.pane_key FROM session_lives l JOIN session_stays s ON s.life = l.id WHERE l.gone = 1"), ["tmux:mac:default:%7 tmux:mac:default:%7"],
        "a kept project's session of before stays, though its number is a removed project's pane today");
    assert!(rows(&db, "SELECT id FROM users").iter().all(|u| u != "agent:pool:ag-web"), "a removed project's agent's user goes");
    assert_eq!(rows(&db, "SELECT c.parts || ' ' || n.text FROM boss_constitutions c JOIN boss_notes n USING (project)"), ["{\"rules\":\"api rules\"} api promised"], "a kept project's Boss keeps its owner's text and its notes");
    journal_of(&db, &["api, api seen"]);           // a deleted project is none of those kept
    let kept: BTreeSet<&str> = ["tmux:mac:default:%3", "tmux:local:main:%1", "tmux:mac:default:%11"].into();
    assert_eq!(rows(&db, "SELECT pane FROM messages WHERE text = 'api note'"), ["tmux:mac:default:%11"], "a pane of no member project that only api names is api's");
    nothing_left(&f.to, &["web", "default"], &kept, &[WEB, DEF]);
    let state = f.to.join("state");
    assert_eq!(std::fs::read_dir(state.join("attachments")).unwrap().count(), 1, "web's attachment and an upload of no task go, api's stays");
    assert_eq!(std::fs::read_dir(f.to.join("sessions")).unwrap().count(), 1, "only api's sessions folder stays");
    let layout = read(&state.join("layout.json"));
    assert_eq!(layout["servers"]["mac:default"]["sessions"].as_array().unwrap().len(), 1, "{layout}");
    assert!(layout["servers"].get("lab:default").is_none() && layout["hosts"] == json!([]), "lab is no kept project's: dropped");
    assert!(read(&f.to.join("settings.json"))["hosts"].get("lab").is_none());
    assert!(report.contains("hosts no kept project, agent or pane names are dropped with their records: lab"), "{report}");
    assert!(report.contains("project WEB: ") && report.contains("1 tasks removed") && report.contains("1 schedules removed"), "{report}");
    assert!(report.contains("project API: ") && report.contains("3 tasks kept"), "{report}");
    assert!(report.contains("tasks: ") && report.contains(" kept"), "the report names each table's kept rows: {report}");
}

/// A host the source holds a record of but no project uses is where the old machine goes: its record stays whole.
#[test]
fn ac297_a_kept_project_moves_to_a_host_already_recorded() {
    let f = split("kr");
    let recorded = json!({"ssh": ["-p", "2222", "alex@mac.example"], "attach": ["own"]});
    let mut st = read(&f.from.join("settings.json"));
    st["hosts"]["mac"] = recorded.clone();
    write(&f.from.join("settings.json"), &st);
    let layout = f.from.join("state/layout.json");
    let mut l = read(&layout);
    l["sessions"].as_array_mut().unwrap().remove(0);      // only the removed project's session is left in it
    write(&layout, &l);
    let report = run(&with(args(&f, &["local:terminum=mac:default", "devbox:default=local:main"], &["local:default", "ci"]), &["API"], &[], false)).unwrap().text();
    assert_eq!(read(&f.to.join("settings.json"))["hosts"], json!({"mac": recorded}), "{report}");
    assert!(report.contains("host mac lists the old machine's sessions: none, layout.json names no session of it that stays; ") && !report.contains("host mac added"), "{report}");
}

#[test]
fn ac297_drop_projects_on_the_same_machine() {
    let f = split("dp");
    let before_api = rows(&f.from.join("state/kanban.sqlite"), "SELECT pane_key FROM project_members WHERE project = 'api' ORDER BY place");
    let a = with(args(&f, &[], &["lab"]), &[], &["web"], true);
    let report = run(&a).unwrap().text();
    let db = f.to.join("state/kanban.sqlite");
    assert_eq!(rows(&db, "SELECT id FROM projects ORDER BY id"), ["api", "default"]);
    assert_eq!(rows(&db, "SELECT pane_key FROM project_members WHERE project = 'api' ORDER BY place"), before_api, "keys unchanged");
    assert_eq!(rows(&db, &format!("SELECT title FROM tasks WHERE title LIKE '{DEF}%'")), [format!("{DEF} chore")], "Default's tasks stay");
    assert_eq!(rows(&db, &format!("SELECT text FROM messages WHERE pane = '{K9}'")), [format!("{DEF} loose")], "a pane of no project stays");
    assert_eq!(rows(&db, "SELECT part FROM list_order ORDER BY place"), ["p:api".to_string(), format!("g:{WEB}group")], "shared rows stay whole");
    let kept: BTreeSet<&str> = [K3, "tmux:devbox:default:%1", "tmux:ci:default:%2", K9, K11].into();
    nothing_left(&f.to, &["web"], &kept, &[&format!("{WEB} "), &format!("{WEB}.example"), &format!("/{WEB}")]);
    assert_eq!(rows(&db, "SELECT name FROM users WHERE id = 'agent:pool:ag-web'"), [format!("{WEB}bot")], "shared rows stay whole, users among them");
    journal_of(&db, &["api, api seen", "gone"]);
    let layout = read(&f.to.join("state/layout.json"));
    assert_eq!(layout["sessions"].as_array().unwrap().len(), 1, "the own tmux keeps api's session only: {layout}");
    assert_eq!(layout["identity"], "aaaa", "the same machine keeps its own tmux's identity");
    assert!(layout["servers"].get("lab:default").is_none(), "--drop lab");
    assert!(report.contains("project WEB: ") && !report.contains("rows of no project"), "{report}");
    assert_eq!(rows(&db, "SELECT id FROM files WHERE task IS NULL"), [LOOSE_FILE], "an upload of no project stays");
    // terminum-boss.md AC-330: api's Boss is not to be shown what its session did before it came
    assert_eq!(rows(&db, "SELECT CAST(life AS TEXT) FROM session_stays WHERE project IS NULL"), ["70"], "a kept session's time in a removed project stays, nameless");
    let kept_lab = run(&Args { to: f.root.join("p2"), ..with(args(&f, &[], &[]), &[], &["WEB"], true) }).unwrap().text();
    assert!(kept_lab.contains("hosts only the removed projects used are kept: lab; drop each the other installation now owns (--drop)"), "{kept_lab}");
}

#[test]
fn ac297_project_refusals_write_nothing() {
    let f = split("pr");
    let base = || args(&f, &["local:terminum=mac:default", "devbox:default=local:main"], &["local:default", "ci"]);
    let check = |a: Args, says: &str| {
        let err = run(&a).err().unwrap_or_else(|| panic!("{says}: refused"));
        assert!(err.contains(says), "{err}");
        assert!(!f.to.exists() && !f.root.join(".moved.relocating").exists(), "{says}: nothing written");
    };
    check(with(base(), &["API"], &["web"], false), "--keep-project and --drop-project together");
    check(with(base(), &["NOPE"], &[], false), "no project NOPE: name it by its ID letters or its id");
    check(with(base(), &[], &["default"], false), "the Default project is every installation's own");
    check(with(args(&f, &[], &[]), &[], &["web"], false), "the old machine's servers must be mapped");
    check(with(args(&f, &["local:terminum=mac:default"], &[]), &[], &["web"], true), "--same-machine keeps the old machine's servers");
    check(with(args(&f, &[], &[]), &["API"], &[], true), "--same-machine makes the old machine's pruned copy: name the projects it drops");
    let mut onto_lab = base();
    onto_lab.drops.push("lab".into());
    check(with(onto_lab, &["web"], &[], false), "1 row(s) of projects live on dropped host lab: keep the host, or remove their projects");
}

#[test]
fn ac297_every_table_belongs_to_a_project_or_is_named_shared() {
    let f = fixture("tc");
    let c = Connection::open(f.from.join("state/kanban.sqlite")).unwrap();
    let tables: Vec<String> = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'messages\\_fts%' ESCAPE '\\'").unwrap()
        .query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    let mut owned: BTreeSet<String> = super::projects::project_tables(&c).unwrap().into_iter().collect();
    owned.insert("projects".into());
    let refs: Vec<(String, String)> = super::projects::foreign_keys(&c).unwrap().into_iter().map(|f| (f.child, f.parent)).collect();
    // a table hanging off an owned one, down the foreign keys, goes with its row
    loop {
        let more: Vec<String> = refs.iter().filter(|(t, p)| owned.contains(p) && !owned.contains(t)).map(|(t, _)| t.clone()).collect();
        if more.is_empty() {
            break;
        }
        owned.extend(more);
    }
    let shared: BTreeSet<&str> = super::projects::SHARED.iter().map(|s| s.0).collect();
    let unclassified: Vec<&String> = tables.iter().filter(|t| !owned.contains(*t) && !shared.contains(t.as_str())).collect();
    assert!(unclassified.is_empty(), "tables of no project, no foreign key to one, not in relocate/projects.rs SHARED: {unclassified:?}");
    let stale: Vec<&&str> = shared.iter().filter(|t| !tables.iter().any(|n| n == **t) || owned.contains(**t)).collect();
    assert!(stale.is_empty(), "SHARED names a table that is gone or belongs to a project: {stale:?}");
    let with_project = super::projects::project_tables(&c).unwrap();
    for (table, _) in super::store::key_columns() {
        assert!(with_project.iter().any(|t| t == table), "{table}: a pane-keyed table says whose pane by its project");
    }
}
