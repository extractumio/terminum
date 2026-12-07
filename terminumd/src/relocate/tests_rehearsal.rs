// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-297: a rehearsal copy acts on nothing, also taken from a running source; the map's own rules.

use rusqlite::Connection;
use serde_json::json;

use super::map::{Fate, Map};
use super::run;
use super::tests::{fixture, moved, read, rows, K3};

#[test]
fn ac297_a_rehearsal_copy_acts_on_nothing() {
    let f = fixture("r");
    let db = f.from.join("state/kanban.sqlite");
    let c = Connection::open(&db).unwrap();
    c.execute_batch("UPDATE projects SET auto_on = 1 WHERE id = 'api';
        INSERT INTO project_integration (project, is_on, target, check_line, publish_line, after_line, batch_most, check_minutes, agent_budget_minutes, red_rounds_most, prompt)
          VALUES ('api', 1, 'origin/main', 'make check', 'git push', 'make install', 5, 30, 30, 3, '');
        INSERT INTO integration_batches (project, number, tasks, base_sha, state, created_at, agent_tree, pane)
          VALUES ('api', 1, '[]', 'abc', 'after', 1, '/Users/alex/api/.worktrees/agent-1', 'tmux:local:terminum:%3');
        INSERT INTO integration_batches (project, number, tasks, base_sha, state, created_at, agent_tree) VALUES ('api', 2, '[]', 'abc', 'ended', 1, '/Users/alex/x');
        INSERT INTO supervisor_line (id, revision, settings, checked_at) VALUES (1, 4, '{\"channels\":[\"alerts\"],\"quiet\":null,\"ladder\":[10,30,60]}', 1);").unwrap();
    drop(c);
    // a running source: only a rehearsal copy may be taken from it
    let listener = std::os::unix::net::UnixListener::bind(f.from.join("state/terminumd.sock")).unwrap();
    let mut a = moved(&f);
    a.rehearsal = true;
    let report = run(&a).unwrap().text();
    drop(listener);
    let to = f.to.join("state/kanban.sqlite");
    assert_eq!(rows(&to, "SELECT CAST(auto_on AS TEXT) FROM projects WHERE id = 'api'"), ["0"], "{report}");
    assert_eq!(rows(&to, "SELECT CAST(is_on AS TEXT) FROM project_integration"), ["0"]);
    assert_eq!(rows(&to, "SELECT CAST(enabled AS TEXT) FROM project_supervisor"), ["0"]);
    assert_eq!(rows(&to, "SELECT state FROM runs"), ["left"], "the open run is let go");
    assert_eq!(rows(&to, "SELECT status FROM tasks WHERE title = 'linked'"), rows(&db, "SELECT status FROM tasks WHERE title = 'linked'"), "its task stays where it stood");
    assert_eq!(rows(&to, "SELECT state || ' ' || COALESCE(agent_tree, '-') || ' ' || COALESCE(pane, '-') FROM integration_batches ORDER BY number"),
        ["given up - -", "ended - -"], "no batch left to follow, no tree to tidy");
    assert_eq!(read_line(&to)["channels"], json!([]));
    let st = read(&f.to.join("settings.json"));
    assert_eq!((st["agentExitDays"].clone(), st["restore"].clone(), st["dispatcher"]["usageCommands"].clone()), (json!(0), json!(false), json!({"claude": "", "codex": ""})));
    assert_eq!(st["hosts"]["mac"]["off"], json!(true));
    assert_eq!(st["attach"], json!({}), "no tmux of the user's");
    assert!(st["tmux"]["socket"].as_str().unwrap().starts_with("terminum-rehearsal-"), "{st}");
    assert!(report.contains("schedules paused") || report.contains("open runs let go"), "{report}");
    assert!(f.to.join(super::rehearsal::MARK).is_file(), "the copy says it is one");
}

#[test]
fn ac297_a_rehearsal_copy_refuses_an_environment_pointing_elsewhere() {
    use super::rehearsal::confined;
    let f = fixture("e");
    let mut a = moved(&f);
    a.rehearsal = true;
    std::fs::remove_file(f.from.join("settings.json")).unwrap();
    let report = run(&a).unwrap().text();
    let socket = read(&f.to.join("settings.json"))["tmux"]["socket"].as_str().unwrap_or_default().to_string();
    assert!(socket.starts_with("terminum-rehearsal-"), "a source without settings still gets a socket of its own: {socket} {report}");
    // TM_PORT given unless a case leaves it out
    let env = |mut pairs: Vec<(&'static str, std::path::PathBuf)>| {
        if !pairs.iter().any(|p| p.0 == "TM_PORT") {
            pairs.push(("TM_PORT", "48090".into()));
        }
        move |k: &str| pairs.iter().find(|p| p.0 == k).map(|p| p.1.clone().into_os_string()).filter(|v| !v.is_empty())
    };
    let live = f.from.join("state");
    assert_eq!(confined(&f.to, env(vec![])), Ok(()), "TM_HOME and TM_PORT alone");
    assert_eq!(confined(&f.to, env(vec![("TM_APP_DIR", f.to.join("state")), ("TM_PASTE_DIR", f.to.join("tmp"))])), Ok(()), "its own folders");
    for (var, dir, says) in [("TM_APP_DIR", live.clone(), "TM_APP_DIR"), ("TM_PASTE_DIR", f.from.join("tmp"), "TM_PASTE_DIR"),
                             ("TM_APP_DIR", f.to.join("../h/state"), "outside it"), ("TM_TMUX_SOCKET", "terminum".into(), "TM_TMUX_SOCKET"),
                             ("TM_PORT", "".into(), "TM_PORT is not set")] {
        let err = confined(&f.to, env(vec![(var, dir)])).unwrap_err();
        assert!(err.contains("is a rehearsal copy") && err.contains(says), "{err}");
    }
    assert_eq!(confined(&f.from, env(vec![("TM_APP_DIR", live)])), Ok(()), "a home that is no rehearsal copy is not judged");
}

fn read_line(db: &std::path::Path) -> serde_json::Value {
    serde_json::from_str(&rows(db, "SELECT settings FROM supervisor_line")[0]).unwrap()
}

#[test]
fn ac297_the_map_judges_keys_prefixes_web_keys_and_hosts() {
    let m = Map::new(&["local:terminum=mac:default".into(), "devbox:default=local:main".into()], &["ci".into(), "local:default".into()], false, None).unwrap();
    assert_eq!(m.key(K3), Fate::To("tmux:mac:default:%3".into()));
    assert_eq!(m.key("tmux:ci:other:%9"), Fate::Drop, "every server of a dropped host");
    assert_eq!(m.key("tmux:local:default:%1"), Fate::Drop);
    assert_eq!(m.key("tmux:elsewhere:default:%1"), Fate::Same);
    assert_eq!(m.key("not a key"), Fate::Same);
    assert_eq!(m.prefix("tmux:devbox:default:"), Fate::To("tmux:local:main:".into()));
    assert_eq!(m.state_key(r#"web:["","tmux:local:terminum:%3"]"#), Fate::To(r#"web:["mac","tmux:mac:default:%3"]"#.into()));
    assert_eq!(m.state_key(r#"web:["devbox","w2"]"#), Fate::To(r#"web:["","w2"]"#.into()), "devbox is the server's own now");
    assert_eq!(m.host_or_local(None), Fate::To("mac".into()));
    assert_eq!(m.host_or_local(Some("devbox")), Fate::To(String::new()), "NULL: the server's own machine");
    assert_eq!(m.host("ci"), Fate::Drop);
    for (servers, drops, says) in [
        (vec!["local:a=x:default", "local:b=y:default"], vec![], "maps to both x and y"),
        (vec!["a:default=b:default", "b:default=c:default"], vec![], "relocate once for each step"),
        (vec!["local:a=ci:default"], vec!["ci"], "a server of dropped host ci"),
        (vec!["bad"], vec![], "OLD=NEW"),
        (vec!["local:a=no socket"], vec![], "is no server"),
    ] {
        let err = Map::new(&servers.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &drops.iter().map(|s| s.to_string()).collect::<Vec<_>>(), false, None).unwrap_err();
        assert!(err.contains(says), "{err}");
    }
}

#[test]
fn ac297_the_command_line() {
    let a = super::parse(&["--from", "/Users/alex/.terminum", "--to", "/Users/alex/moved", "--server", "local:terminum=mac:default", "--drop", "ci", "--rehearsal"].map(String::from)).unwrap();
    assert_eq!((a.servers, a.drops, a.rehearsal), (vec!["local:terminum=mac:default".to_string()], vec!["ci".to_string()], true));
    assert!(super::parse(&["--from".to_string()]).is_err());
    assert!(super::parse(&["--to".to_string(), "/x".to_string()]).unwrap_err().contains("usage: terminum relocate"));
    assert!(crate::cli::wanted(&["terminumd".into(), "relocate".into()]));
}
