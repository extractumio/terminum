// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-297: a fixture source home relocated: the old machine's own tmux becomes host "mac"'s, host "devbox" becomes
//! the server's own (names swap), host "ci" is dropped; and the refusals, each writing nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::{json, Value};

use super::{run, Args};
use crate::tasks::ops::{self, NewTask};
use crate::tasks::store::{Store, HUMAN};

pub const K3: &str = "tmux:local:terminum:%3";
pub const DEV: &str = "tmux:devbox:default:%1";
pub const CI: &str = "tmux:ci:default:%2";

pub struct Fixture {
    pub root: PathBuf,
    pub from: PathBuf,
    pub to: PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub fn write(path: &Path, v: &Value) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, v.to_string()).unwrap();
}

/// A stopped server's home: project "api" with a pane of each server, a task linked to K3 with a run there and one
/// on "ci", messages from each, the servers' identities, a supervised project, free text naming K3, and its files.
pub fn fixture(tag: &str) -> Fixture {
    // short: the source's socket path ends at 104 bytes
    let root = crate::testutil::fresh_dir(&format!("r{tag}"));
    let (from, to) = (root.join("h"), root.join("moved"));
    let state = from.join("state");
    let s = Store::open(state.join("kanban.sqlite"));
    s.with(|tx| {
        let sql = |e: rusqlite::Error| e.to_string();
        tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('api', 'api', 1, '/Users/alex/api', 0)", []).map_err(sql)?;
        tx.execute("INSERT INTO project_supervisor (project, enabled, generation, enabled_at) VALUES ('api', 1, 1, 1)", []).map_err(sql)?;
        for (i, k) in [K3, DEV, CI].iter().enumerate() {
            tx.execute("INSERT INTO project_members (project, pane_key, place) VALUES ('api', ?1, ?2)", rusqlite::params![k, i as i64]).map_err(sql)?;
        }
        for (start, id) in [("tmux:local:terminum:", "aaaa"), ("tmux:devbox:default:", "bbbb"), ("tmux:ci:default:", "cccc")] {
            tx.execute("INSERT INTO servers (start, terminum_id) VALUES (?1, ?2)", [start, id]).map_err(sql)?;
        }
        for (pane, host) in [(K3, "local"), (DEV, "devbox"), (CI, "ci")] {
            tx.execute("INSERT INTO messages (at, sender, via, pane, host, cwd, text) VALUES (1, 'human', 'page', ?1, ?2, '/Users/alex/api', 'ls')", [pane, host]).map_err(sql)?;
        }
        let t = ops::create(tx, HUMAN, NewTask { title: "linked".into(), text: format!("see {K3} for it"), project: Some("api".into()), session: Some(K3.into()), made_in: Some(K3.into()), ..Default::default() }, 1)?;
        let like = crate::dispatcher::runs::Run { agent_id: "a".into(), agent_name: "Fixer".into(), project: "api".into(), ..Default::default() };
        for (pane, host) in [(K3, None), (CI, Some("ci"))] {
            let id = crate::dispatcher::runs::add(tx, &like, std::slice::from_ref(&t.key), Default::default(), 1)?;
            tx.execute("UPDATE runs SET pane_key = ?1, host = ?2, state = 'working', server_id = 'aaaa' WHERE id = ?3", rusqlite::params![pane, host, id]).map_err(sql)?;
        }
        Ok(())
    }).unwrap();
    drop(s);
    let changes = |k: &str| json!({"version": 1, "current": {k: {"items": []}}, "archived": [[CI, {"items": []}]], "servers": {"tmux:local:terminum:": "aaaa", "tmux:ci:default:": "cccc"}});
    write(&state.join("plans.json"), &changes(K3));
    write(&state.join("unread.json"), &json!({"unread": [K3, CI], "servers": {"tmux:devbox:default:": "bbbb"}}));
    write(&state.join("workspaces.json"), &json!({"version": 1, "panes": {K3: {"rev": 2, "root": "/Users/alex/api"}, format!("web:[\"\",\"{K3}\"]"): {"rev": 1}, "web:[\"ci\",\"w1\"]": {"rev": 1}}}));
    write(&state.join("scheduled-prompts.json"), &json!([{"pane": K3, "text": "later", "at": 1}, {"pane": CI, "text": "x", "at": 1}]));
    write(&state.join("layout.json"), &json!({"version": 2, "at": 100, "identity": "aaaa", "sessions": [{"name": "main"}, {"name": "api"}], "hosts": ["devbox", "ci"],
        "servers": {"devbox:default": {"host": "devbox", "at": 90, "identity": "bbbb", "sessions": [{"name": "work"}]}, "ci:default": {"host": "ci", "at": 90, "identity": "cccc", "sessions": [{"name": "build"}]}}}));
    write(&state.join("lastlines/local@terminum/aaaa_3.json"), &json!({"key": K3, "text": "$ ls"}));
    write(&state.join("lastlines/ci@default/cccc_2.json"), &json!({"key": CI, "text": "secret build"}));
    for f in ["signins.json", "web.json", "local-sessions.json", "unread.json.bak"] {
        write(&state.join(f), &json!({"k": K3}));
    }
    std::fs::write(state.join("mac-id"), "m1").unwrap();
    write(&from.join("settings.json"), &json!({"hosts": {"devbox": {"ssh": ["alex@devbox.example"], "attach": ["work"], "theme": "t"}, "ci": {"ssh": ["ci.example"]}},
        "attach": {"default": ["notes"]}, "themes": {"hosts": {"devbox": "dark", "ci": "light"}}}));
    for (host, path, key) in [("local", "/Users/alex/api", K3), ("ci", "/srv/ci", CI)] {
        let dir = from.join("sessions").join(crate::sent::id(host, path));
        write(&dir.join("meta.json"), &json!({"host": host, "path": path}));
        std::fs::write(dir.join("ends.jsonl"), json!({"key": key, "line": 4, "text": "done"}).to_string() + "\n").unwrap();
        write(&dir.join("quotes.json"), &json!({key: 2}));
    }
    Fixture { root, from, to }
}

pub fn args(f: &Fixture, servers: &[&str], drops: &[&str]) -> Args {
    Args { from: f.from.clone(), to: f.to.clone(), servers: servers.iter().map(|s| s.to_string()).collect(), drops: drops.iter().map(|s| s.to_string()).collect(), ..Default::default() }
}

/// The map of the happy path: the old machine becomes host "mac", devbox the server's own, ci dropped.
pub fn moved(f: &Fixture) -> Args {
    args(f, &["local:terminum=mac:default", "devbox:default=local:main"], &["local:default", "ci"])
}

pub fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))).unwrap()
}

pub fn rows(db: &Path, q: &str) -> Vec<String> {
    let c = Connection::open(db).unwrap();
    let mut st = c.prepare(q).unwrap();
    st.query_map([], |r| r.get::<_, Option<String>>(0)).unwrap().map(|v| v.unwrap().unwrap_or_else(|| "NULL".into())).collect()
}

/// Every file under `dir` with its bytes: what must stay as it was.
pub fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(snapshot(&e.path()));
        } else {
            out.insert(e.path(), std::fs::read(e.path()).unwrap());
        }
    }
    out
}

/// The file beside the store `db` ending in `ext` (its -wal, its -shm).
pub fn beside(db: &Path, ext: &str) -> PathBuf {
    PathBuf::from(format!("{}{ext}", db.display()))
}

/// The source as `before`, but for the empty -wal and the -shm a read of a stopped store leaves.
pub fn unchanged(f: &Fixture, before: &BTreeMap<PathBuf, Vec<u8>>) {
    let db = f.from.join("state/kanban.sqlite");
    let mut after = snapshot(&f.from);
    assert_eq!(after.remove(&beside(&db, "-wal")).map_or(0, |b| b.len()), 0, "no -wal content");
    after.remove(&beside(&db, "-shm"));
    let changed: Vec<_> = after.keys().chain(before.keys()).filter(|p| after.get(*p) != before.get(*p)).collect();
    assert!(changed.is_empty(), "the source's files are never written, removed or added to: {changed:?}");
}

#[test]
fn ac297_the_store_follows_the_map_and_drops_a_host() {
    let f = fixture("s");
    let before = snapshot(&f.from);
    let changes = rows(&f.from.join("state/kanban.sqlite"), "SELECT CAST(COUNT(*) AS TEXT) FROM supervisor_changes");
    let report = run(&moved(&f)).unwrap().text();
    unchanged(&f, &before);
    let db = f.to.join("state/kanban.sqlite");
    assert_eq!(rows(&db, "SELECT pane_key FROM project_members ORDER BY place"), ["tmux:mac:default:%3", "tmux:local:main:%1"], "{report}");
    assert_eq!(rows(&db, "SELECT session_key || ' ' || made_in FROM tasks"), ["tmux:mac:default:%3 tmux:mac:default:%3"]);
    assert_eq!(rows(&db, "SELECT pane_key || ' ' || host || ' ' || server_id FROM runs"), ["tmux:mac:default:%3 mac aaaa"], "ci's run goes, the identity stays");
    assert_eq!(rows(&db, "SELECT CAST(COUNT(*) AS TEXT) FROM run_tasks"), ["1"], "the dropped run's own rows went with it");
    assert_eq!(rows(&db, "SELECT start || terminum_id FROM servers ORDER BY 1"), ["tmux:local:main:bbbb", "tmux:mac:default:aaaa"]);
    assert_eq!(rows(&db, "SELECT host || ' ' || pane FROM messages ORDER BY id"), ["mac tmux:mac:default:%3", "local tmux:local:main:%1"], "names swap without meeting");
    assert_eq!(rows(&db, "SELECT host FROM projects WHERE id = 'api'"), ["mac"], "its folder is on the old machine, now host mac");
    assert_eq!(rows(&db, "SELECT body FROM tasks"), [format!("see {K3} for it")], "free text is kept as written");
    assert!(report.contains("tasks.body: 1 free text naming an old server"), "{report}");
    assert!(report.contains("messages: 1 dropped") && report.contains("runs: 1 dropped"), "{report}");
    assert_eq!(rows(&db, "SELECT CAST(COUNT(*) AS TEXT) FROM supervisor_changes"), changes, "the rewrite is no activity for the Supervisor");
}

#[test]
fn ac297_the_files_follow_the_map() {
    let f = fixture("f");
    run(&moved(&f)).unwrap();
    let state = f.to.join("state");
    let plans = read(&state.join("plans.json"));
    assert_eq!(plans["current"], json!({"tmux:mac:default:%3": {"items": []}}));
    assert_eq!(plans["archived"], json!([]), "ci's plan goes");
    assert_eq!(plans["servers"], json!({"tmux:mac:default:": "aaaa"}));
    assert_eq!(read(&state.join("unread.json")), json!({"unread": ["tmux:mac:default:%3"], "servers": {"tmux:local:main:": "bbbb"}}));
    let ws = read(&state.join("workspaces.json"));
    let keys: Vec<&String> = ws["panes"].as_object().unwrap().keys().collect();
    assert_eq!(keys, ["tmux:mac:default:%3", "web:[\"mac\",\"tmux:mac:default:%3\"]"], "{ws}");
    assert_eq!(read(&state.join("scheduled-prompts.json")), json!([{"pane": "tmux:mac:default:%3", "text": "later", "at": 1}]));
    let layout = read(&state.join("layout.json"));
    assert_eq!(layout["sessions"], json!([]), "the new server's own tmux restores none of the old machine's");
    assert!(layout.get("identity").is_none());
    assert_eq!(layout["servers"]["mac:default"], json!({"host": "mac", "at": 100, "identity": "aaaa", "sessions": [{"name": "main"}, {"name": "api"}]}));
    assert_eq!(layout["servers"]["local:main"]["host"], Value::Null);
    assert!(layout["servers"].get("ci:default").is_none() && layout["hosts"] == json!([]), "{layout}");
    assert_eq!(read(&state.join("lastlines/mac@default/aaaa_3.json"))["key"], "tmux:mac:default:%3");
    assert!(!state.join("lastlines/ci@default").exists() && !state.join("lastlines/local@terminum").exists());
    for gone in ["signins.json", "web.json", "local-sessions.json", "mac-id", "unread.json.bak"] {
        assert!(!state.join(gone).exists(), "{gone} is not copied");
    }
}

/// The report's advice on a session its list may miss.
const HOW: &str = "compare with `tmux -L terminum list-sessions` on the old machine, add one on the new server with `terminum tmux attach <session> --host mac` once that host's plain `tmux` reaches them";

#[test]
fn ac297_settings_and_sessions_follow_the_map() {
    let f = fixture("h");
    let report = run(&moved(&f)).unwrap().text();
    let st = read(&f.to.join("settings.json"));
    assert_eq!(st["hosts"], json!({"mac": {"ssh": ["mac"], "off": true, "attach": ["main", "api"]}}), "devbox is the server's own now, ci dropped");
    assert_eq!(st["attach"], json!({"main": ["work"]}), "devbox's attached sessions are this machine's, on its socket");
    assert_eq!(st["themes"]["hosts"], json!({}));
    assert!(report.contains("host mac added to settings.json, off: check its ssh line"), "{report}");
    assert!(report.contains(&format!("host mac lists the old machine's sessions: \"main\", \"api\", as layout.json names them; one made or renamed in the last seconds before the stop may be missing: {HOW}")), "{report}");
    let sessions = f.to.join("sessions");
    let api = sessions.join(crate::sent::id("mac", "/Users/alex/api"));
    assert_eq!(read(&api.join("meta.json")), json!({"host": "mac", "path": "/Users/alex/api"}));
    assert!(std::fs::read_to_string(api.join("ends.jsonl")).unwrap().contains("tmux:mac:default:%3"));
    assert_eq!(read(&api.join("quotes.json")), json!({"tmux:mac:default:%3": 2}));
    assert_eq!(std::fs::read_dir(&sessions).unwrap().count(), 1, "ci's folder is not copied");
}

/// The old machine's sessions come from layout.json alone: whatever it lacks, their host is added and the report says so.
#[test]
fn ac297_what_the_session_list_may_miss_is_said() {
    let edited = |tag: &str, rehearsal: bool, change: &dyn Fn(&Path)| {
        let f = fixture(tag);
        change(&f.from);
        let report = run(&Args { rehearsal, ..moved(&f) }).unwrap().text();
        (read(&f.to.join("settings.json"))["hosts"]["mac"].clone(), report)
    };
    let record = |names: Value| json!({"ssh": ["mac"], "off": true, "attach": names});
    let restore_off = |from: &Path| {
        let mut st = read(&from.join("settings.json"));
        st["restore"] = json!(false);
        write(&from.join("settings.json"), &st);
    };
    let no_layout = |from: &Path| std::fs::remove_file(from.join("state/layout.json")).unwrap();
    let unkept = "\"restore\" is false in settings.json, so layout.json does not follow the sessions and others may be missing";
    let (mac, report) = edited("l2", false, &restore_off);
    assert_eq!(mac, record(json!(["main", "api"])), "an old layout's names are still a help");
    assert!(report.contains(&format!("\"main\", \"api\", as layout.json names them; {unkept}: {HOW}")), "{report}");
    let none = "host mac lists the old machine's sessions: none, layout.json names no session of it";
    let (mac, report) = edited("l3", false, &|from| {
        restore_off(from);
        no_layout(from);
    });
    assert_eq!(mac, record(json!([])), "its host is added: the moved panes' keys name it");
    assert!(report.contains(&format!("{none}; {unkept}: {HOW}")), "{report}");
    // one name settings.json refuses would cost the whole list when terminumd reads it
    let long = "x".repeat(101);
    let (mac, report) = edited("l6", false, &|from| {
        let mut l = read(&from.join("state/layout.json"));
        l["sessions"] = json!([{"name": "main"}, {"name": long}, {"name": "caf\u{e9}\u{a0}\"api\", x"}]);
        write(&from.join("state/layout.json"), &l);
    });
    assert_eq!(mac, record(json!(["main", "caf\u{e9}\u{a0}\"api\", x"])));
    let (loaded, bad) = crate::settings::parse(&json!({"hosts": {"mac": mac}}).to_string());
    assert!(bad.is_empty() && loaded.hosts["mac"]["attach"].as_array().unwrap().len() == 2, "terminumd reads the list whole: {bad:?}");
    assert!(report.contains(&format!("not listed on mac:default, terminum takes no such session name: \"{long}\"")), "{report}");
    assert!(report.contains("sessions: \"main\", \"caf\u{e9}\u{a0}\\\"api\\\", x\", as layout.json names them; "), "the names are JSON strings: {report}");
    // a source never configured: no settings.json either
    for (tag, rehearsal, names) in [("l4", false, json!(["main", "api"])), ("l5", true, json!([]))] {
        let (mac, report) = edited(tag, rehearsal, &|from| {
            std::fs::remove_file(from.join("settings.json")).unwrap();
            if rehearsal {
                no_layout(from);
            }
        });
        assert_eq!(mac, record(names), "{report}");
        assert_eq!(report.contains(none), rehearsal, "{report}");
        // a rehearsal copy acts on no host: how to turn one on or attach there is not said
        assert_eq!(["terminum hosts on", "terminum tmux attach", "before the stop"].map(|w| report.contains(w)), [!rehearsal; 3], "{report}");
        assert_eq!(report.contains("in the last seconds before the copy may be missing: compare with `tmux -L terminum list-sessions` on the old machine"), rehearsal, "{report}");
    }
}

#[test]
fn ac297_refusals_write_nothing() {
    let f = fixture("x");
    let check = |a: &Args, says: &str| {
        let err = run(a).err().unwrap_or_else(|| panic!("{says}: refused"));
        assert!(err.contains(says), "{err}");
        assert!(!f.to.exists() && !f.root.join(".moved.relocating").exists(), "{says}: nothing written");
    };
    check(&args(&f, &["devbox:default=local:main"], &["ci"]), "the old machine's servers must be mapped");
    check(&args(&f, &["local:terminum=local:other"], &[]), "cannot stay `local`");
    check(&args(&f, &["local:terminum=mac:terminum"], &["local:default", "ci", "devbox"]), "on socket default");
    check(&args(&f, &["local:terminum=devbox:default"], &["local:default", "ci"]), "already names devbox:default");
    check(&args(&f, &["local:terminum=mac:default", "local:default=mac:default"], &[]), "two servers map to mac:default");
    check(&args(&f, &[&format!("local:terminum={}:default", "m".repeat(33))], &["local:default", "ci"]), "not a host name");
    // terminumd reads no settings.json over 64 KB: adding the host takes this one past it
    let settings = std::fs::read(f.from.join("settings.json")).unwrap();
    let mut st = read(&f.from.join("settings.json"));
    st["themes"]["hosts"]["pad"] = json!("");
    st["themes"]["hosts"]["pad"] = json!("x".repeat(64 * 1024 - st.to_string().len()));
    write(&f.from.join("settings.json"), &st);
    assert!(crate::settings::read_capped(&f.from.join("settings.json")).is_ok(), "the source's is read");
    check(&args(&f, &["local:terminum=mac:default"], &["local:default"]), "the copy's settings.json: larger than 64 KB, not read");
    std::fs::write(f.from.join("settings.json"), settings).unwrap();
    for inside in [f.from.join("x"), f.from.join("sessions/x"), f.from.join("state/../x")] {
        let err = run(&Args { to: inside.clone(), ..moved(&f) }).unwrap_err();
        assert!(err.contains("hold one another: write the new home outside the source"), "{err}");
        assert!(!f.from.join(".x.relocating").exists() && !f.from.join("sessions/.x.relocating").exists() && !inside.exists(), "nothing written into the source");
    }
    // a case-insensitive disk (a Mac's): the source named in other letters is the same folder
    if f.root.join("H").exists() {
        assert!(run(&Args { to: f.root.join("H/x"), ..moved(&f) }).unwrap_err().contains("hold one another"), "judged by the folder, not its name's case");
    }
    std::os::unix::fs::symlink(&f.from, f.root.join("link")).unwrap();
    assert!(run(&Args { to: f.root.join("link/x"), ..moved(&f) }).unwrap_err().contains("hold one another"), "judged on resolved paths");
    // a folder of a copy's name that relocate did not make is never removed
    let foreign = f.root.join(".moved.relocating");
    std::fs::create_dir_all(&foreign).unwrap();
    std::fs::write(foreign.join("mine.txt"), "the user's").unwrap();
    let err = run(&moved(&f)).unwrap_err();
    assert!(err.contains("exists and relocate did not make it") && foreign.join("mine.txt").exists() && !f.to.exists(), "{err}");
    std::fs::remove_dir_all(&foreign).unwrap();
    std::fs::create_dir_all(&f.to).unwrap();
    assert!(run(&moved(&f)).unwrap_err().contains("exists: relocate writes a new folder"));
    std::fs::remove_dir(&f.to).unwrap();
    let listener = std::os::unix::net::UnixListener::bind(f.from.join("state/terminumd.sock")).unwrap();
    check(&moved(&f), "Its terminumd runs: stop it first");
    drop(listener);
    std::fs::remove_file(f.from.join("state/terminumd.sock")).unwrap();
    // a place in a column no rule names fails the run: the leftover check is the net
    let db = f.from.join("state/kanban.sqlite");
    Connection::open(&db).unwrap().execute("INSERT INTO meta (key, value) VALUES ('last', ?1)", [K3]).unwrap();
    check(&moved(&f), &format!("Old places are left in structured fields, so nothing was written:\n  meta.value: {K3}"));
    Connection::open(&db).unwrap().execute("DELETE FROM meta WHERE key = 'last'", []).unwrap();
    Connection::open(&db).unwrap().pragma_update(None, "user_version", 3).unwrap();
    check(&moved(&f), "The store's schema is version 3");
}

#[test]
fn ac297_a_killed_run_s_leftover_is_removed_by_the_next() {
    let f = fixture("k");
    let left = f.root.join(".moved.relocating");
    std::fs::create_dir_all(left.join("state")).unwrap();
    std::fs::write(left.join(".relocate"), "").unwrap();
    run(&moved(&f)).unwrap();
    assert!(!left.exists() && f.to.join("state/kanban.sqlite").is_file());
    assert!(!f.to.join(".relocate").exists(), "the published home holds no mark");
}

#[test]
fn ac297_a_project_on_a_dropped_host_is_refused() {
    let f = fixture("p");
    Connection::open(f.from.join("state/kanban.sqlite")).unwrap().execute("UPDATE projects SET host = 'ci' WHERE id = 'api'", []).unwrap();
    let err = run(&moved(&f)).unwrap_err();
    assert!(err.contains("1 row(s) of projects live on dropped host ci: keep the host, or remove their projects"), "{err}");
    assert!(!f.to.exists());
}
