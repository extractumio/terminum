// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The checkpoint and the making again of every other server (AC-15), on a real private tmux.

use super::*;

#[tokio::test]
async fn restore_keeps_literal_hash_names_and_folders_on_both_transports() {
    let Some(tm) = crate::testutil::Tmux::start("restore-formats", (80, 30), "/bin/sh") else { panic!("tmux required") };
    let dirs: Vec<_> = ["#S", "#{session_name}"].iter().map(|name| tm.dir.join(name)).collect();
    for dir in &dirs { std::fs::create_dir(dir).unwrap(); }
    let tmux = crate::config::find_program("tmux", "TM_TMUX").expect("tmux on PATH");
    let server = Server::new("local", &tm.socket, Link::Local {
        tmux: tmux.clone(), socket: tm.socket.clone(), conf: "/dev/null".into(),
    }, std::sync::Arc::new(tokio::sync::Notify::new()));
    for (name, exec) in [
        ("restoredlocal", Exec::Local { tmux: &tmux, socket: &tm.socket, conf: None }),
        ("restoredctl", Exec::Ctl(&server)),
    ] {
        if matches!(exec, Exec::Ctl(_)) {
            server.sync_clients(&["main".to_string()]).unwrap();
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(2);
            while !server.attached() && tokio::time::Instant::now() < deadline {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            assert!(server.attached(), "control client did not attach: {:?}", server.last_words());
        }
        let sessions = json!([{"name": name, "windows": [
            {"name": "#S #{session_name}", "panes": [{"id": "%70", "dir": dirs[0]}, {"id": "%71", "dir": dirs[1]}]},
            {"name": "second #S", "panes": [{"id": "%72", "dir": dirs[1]}]}
        ]}]);
        let mut out = Made::default();
        make(&exec, sessions.as_array().unwrap(), &[], None, |_| true, tm.dir.to_str().unwrap(), &HashMap::new(), &mut out).await;
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        assert_eq!((out.sessions, out.windows, out.panes.len()), (1, 2, 3));
        let names = tm.read(&["list-windows", "-t", name, "-F", "#{window_name}"]);
        assert_eq!(names.lines().collect::<Vec<_>>(), ["#S #{session_name}", "second #S"]);
        for ((_, pane), dir) in out.panes.iter().zip([&dirs[0], &dirs[1], &dirs[1]]) {
            assert_eq!(tm.read(&["display-message", "-p", "-t", pane, "#{pane_current_path}"]).trim(), dir.to_str().unwrap());
        }
    }
    server.disconnect();
}

#[test]
fn sessions_are_kept_with_their_windows_and_folders_but_quick_shells() {
    let wins = ["main\t@1\t\tapi\tlayout1\t0", "main\t@2\t%9\tquick\tlayout2\t0", "work\t@3\t\t2.1.310\tlayout3\t1", "work\t@5\t\t2.1.312\tlayout5\t0", "work\t@6\t\t2.1.312\tlayout6\t1",
                "work\t@7\t\tbash\tlayout7\t1", "other\t@4\t\tx\tl\t0"].map(String::from);
    let panes = ["main\t@1\t%1\tzsh\t/dev/ttys1\t/Users/alex/api\t\tdevbox", "main\t@1\t%2\tnode\t/dev/ttys2\t/Users/alex/api/web\t\t",
                 "main\t@2\t%9\tzsh\t/dev/ttys3\t/tmp\t\t", "work\t@3\t%4\tzsh\t/dev/ttys4\t/var/log\t\t\u{2733} Claude Code",
                 "work\t@5\t%5\tbash\t/dev/ttys5\t/var/log\tRestored talk\tdevbox", "work\t@6\t%6\t2.1.312\t/dev/ttys6\t/var/log\tRestored talk\t\u{2733} Fix the login\u{7} form",
                 "work\t@7\t%7\tbash\t/dev/ttys7\t/var/log\t\t\u{2733} Old talk"].map(String::from);
    let s = sessions_of(&wins, &panes, |n| n != "other", |c, _| simple_kind(c));
    assert_eq!(s.len(), 2, "a session the server does not show is not kept");
    assert_eq!(s[0]["windows"].as_array().unwrap().len(), 1, "the quick shell's window is not kept");
    assert_eq!(s[0]["windows"][0]["panes"][1], json!({"kind": "other", "program": "node", "dir": "/Users/alex/api/web", "id": "%2"}));
    assert_eq!(s[1]["windows"][0]["panes"][0], json!({"kind": "shell", "dir": "/var/log", "id": "%4"}));
    assert_eq!(s[0]["windows"][0].get("auto"), None, "a window the user named keeps its name");
    assert_eq!(s[1]["windows"][0]["auto"], true, "a window tmux names after its program is marked so");
    assert_eq!(s[1]["windows"][1]["auto"], true, "a version's name an earlier restore fixed is tmux's again");
    let title = |w: usize| s[1]["windows"][w]["panes"][0].get("title").cloned();
    assert_eq!(title(0), None, "Claude Code's own title names nothing");
    assert_eq!(title(1), Some(json!("Restored talk")), "a shell keeps the title a restore gave it");
    assert_eq!(title(2), Some(json!("Fix the login form")), "a coding agent's title wins, its mark and control characters dropped");
    assert_eq!(title(3), Some(json!("Old talk")), "a shell under a marked title (the agent just ended) too");
    assert_eq!(s[1]["windows"][2]["auto"], true, "and the window stays tmux's to name");
    assert_eq!(s[0]["windows"][0]["panes"][1].get("title"), None, "another program's title is not kept");
}

#[test]
fn ac01_a_subagents_checkpoint_keeps_its_own_name() {
    assert_eq!(agent_title("2.1.319", "\u{2733} general-purpose", "", "simplify-reuse").as_deref(), Some("simplify-reuse"));
    assert_eq!(agent_title("2.1.319", "\u{2733} general-purpose", "", "").as_deref(), Some("general-purpose"));
    assert_eq!(agent_title("2.1.319", "\u{2733} general-purpose", "", "$(id)").as_deref(), Some("general-purpose"));
    assert_eq!(agent_title("zsh", "shell", "", "simplify-reuse"), None, "not an agent");
}

/// TERM-1309: Claude Code started under a shell without job control (`bash -c 'claude …; exec bash'`,
/// a manager's new window) leaves bash in front as tmux sees it; the list's row (its hooks) names
/// the agent, so the checkpoint keeps the pane as that agent and the restore names it to start again.
#[tokio::test]
async fn ac15_an_agent_under_bash_c_is_kept_and_named_to_start_again() {
    let Some(tm) = crate::testutil::Tmux::start("restore-agent", (80, 30), "bash -c 'sleep 60; exec bash'") else { panic!("tmux required") };
    tm.read(&["split-window", "-d", "-t", "main", "bash"]);
    tm.read(&["new-window", "-d", "-t", "main", "bash -c 'sleep 60; exec bash'"]);
    let panes_of = |f: &str| tm.read(&["list-panes", "-a", "-F", f]).lines().map(String::from).collect::<Vec<_>>();
    let ids = panes_of("#{pane_id}");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while panes_of("#{pane_current_command}").iter().any(|c| c != "bash") && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(panes_of("#{pane_current_command}"), ["bash"; 3], "tmux sees the shell, not the agent under it");
    let (wins, panes) = (tm.read(&["list-windows", "-a", "-F", WINDOWS]).lines().map(String::from).collect::<Vec<_>>(), panes_of(PANES));
    let prefix = format!("tmux:devbox.example:{}:", tm.socket);
    let layout = json!([{"items": [
        {"id": format!("{prefix}{}", ids[0]), "agent": "claude"},
        {"id": format!("{prefix}{}", ids[1]), "agent": null},
        {"id": format!("{prefix}{}", ids[2]), "agent": "codex"},
        {"id": format!("tmux:other:{}:{}", tm.socket, ids[1]), "agent": "claude"},
    ]}]);
    let mut s = sessions_of(&wins, &panes, |_| true, |c, _| simple_kind(c));
    with_agents(&mut s, row_agent(&layout, &prefix));
    let kind = |w: usize, p: usize| { let mut k = s[0]["windows"][w]["panes"][p].clone(); k.as_object_mut().unwrap().retain(|n, _| n != "dir" && n != "id"); k };
    assert_eq!(kind(0, 0), json!({"kind": "other", "program": "claude", "agent": "claude"}));
    assert_eq!(kind(0, 1), json!({"kind": "shell"}), "a shell whose row names no agent (another server's row does) stays one");
    assert_eq!(kind(1, 0), json!({"kind": "other", "program": "codex", "agent": "codex"}));

    let tmux = crate::config::find_program("tmux", "TM_TMUX").expect("tmux on PATH");
    let mut renamed = s.clone();
    renamed[0]["name"] = json!("restored");
    let mut m = Made::default();
    make(&Exec::Local { tmux: &tmux, socket: &tm.socket, conf: None }, &renamed, &[], None, |_| true, tm.dir.to_str().unwrap(), &HashMap::new(), &mut m).await;
    assert!(m.errors.is_empty(), "{:?}", m.errors);
    assert_eq!((m.windows, m.panes.len()), (2, 3));
    assert_eq!(ran(&m.programs), " 2 panes ran claude, codex: start them again");
    assert_eq!(tm.read(&["list-panes", "-s", "-t", "restored", "-F", "#{pane_current_command}"]).lines().filter(|c| *c != "bash").count(), 0, "only shells are made again");
}

#[test]
fn ac15_the_report_counts_each_program_once() {
    let p = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(ran(&[]), "");
    assert_eq!(ran(&p(&["ssh devbox"])), " 1 pane ran ssh devbox: start it again");
    assert_eq!(ran(&p(&["claude"; 7])), " 7 panes ran claude: start them again");
    assert_eq!(ran(&p(&["claude", "vim", "claude"])), " 3 panes ran claude (2), vim: start them again");
    assert_eq!(other("2.1.310"), json!({"kind": "other", "program": "claude", "agent": "claude"}), "Claude Code's process is its version");
    assert_eq!(other("node"), json!({"kind": "other", "program": "node"}));
}
