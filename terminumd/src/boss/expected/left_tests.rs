// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use super::*;
use crate::dispatcher::procs::parse;

const NOW: i64 = 1_800_000_000_000;

/// One `ps` at NOW of rows: pid, parent, group, seconds it has run, name; user 501, or the one after a name's `@`.
fn look(rows: &[(u32, u32, u32, u32, &str)]) -> Look {
    let line = |(pid, parent, group, age, name): &(u32, u32, u32, u32, &str)| {
        let (name, user) = name.split_once('@').unwrap_or((name, "501"));
        format!("{pid} {parent} {group} {user} S 0:02 1 {}:{:02} Thu Oct  8 16:17:25 2026 {name}\n", age / 60, age % 60)
    };
    Look::new(parse(&rows.iter().map(line).collect::<String>()), NOW, HashMap::new())
}

/// A turn that began `began` seconds ago and ended `ended` seconds ago, or runs.
fn turn(began: i64, ended: Option<i64>) -> Turn {
    Turn { began: NOW - began * 1000, ended: ended.map(|s| NOW - s * 1000) }
}

fn pids(left: &[Left]) -> Vec<Vec<&str>> {
    left.iter().map(|l| l.all.iter().map(|p| p.pid.as_str()).collect()).collect()
}

/// Claude Code as measured: each command in a group of its own, its MCP servers and helpers in the agent's.
const CLAUDE: [(u32, u32, u32, u32, &str); 9] = [
    (10, 1, 10, 9000, "-zsh"),
    (20, 10, 20, 8000, "/opt/claude/claude.exe"),
    (21, 20, 20, 7999, "/usr/local/bin/terminum"),
    (22, 20, 20, 500, "rust-analyzer"),
    (30, 20, 30, 480, "/bin/bash"),
    (31, 30, 30, 480, "/usr/bin/python3"),
    (32, 31, 30, 30, "python3"),
    (40, 20, 40, 200, "caffeinate"),
    (50, 10, 50, 470, "vim"),
];

#[test]
fn ac332_only_a_command_begun_in_a_turn_was_left_by_the_agent() {
    let look = look(&CLAUDE);
    let turns = [turn(7000, Some(6000)), turn(600, Some(400))];
    let left = look.left("10", &turns, &[]);
    assert_eq!(pids(&left), [["30", "31", "32"]], "no MCP server, no helper of the agent's group, none begun after the turn, none beside the agent");
    assert_eq!((left[0].age, left[0].cpu), (480, 6.0));
    assert_eq!((left[0].job().name.as_str(), left[0].job().pid.as_str()), ("python3", "31"), "the program, not the shell it runs in");
    assert!(look.left("10", &[turn(7000, Some(6000))], &[]).is_empty(), "begun after the last turn heard of");
    assert_eq!(pids(&look.left("10", &[turn(600, None)], &[])), [vec!["30", "31", "32"], vec!["40"]], "a turn that runs, or whose end nobody heard");
    assert!(look.left("99", &turns, &[]).is_empty(), "a pane that is no more");
}

/// Codex as measured: its MCP server in a group of its own, begun with it; here its first prompt came at once.
#[test]
fn ac332_a_helper_begun_with_the_agent_is_none_whatever_its_group() {
    let rows = [(20, 1, 20, 100, "node"), (21, 20, 20, 100, "codex"), (22, 21, 22, 99, "terminum"), (23, 21, 23, 99, "npm exec tool"), (30, 21, 30, 96, "sleep")];
    let look = look(&rows);
    assert_eq!(pids(&look.left("20", &[turn(98, Some(50))], &[])), [["30"]], "a command of the turn's first moments is one");
    // an agent of a name terminum does not know is the one that keeps its MCP server
    let rows = rows.map(|(pid, parent, group, age, name)| (pid, parent, group, age, if name == "codex" { "helper-agent" } else { name }));
    assert_eq!(pids(&super::tests::look(&rows).left("20", &[turn(98, Some(50))], &[])), [["30"]]);
}

#[test]
fn ac332_a_pid_used_again_is_another_process() {
    let held = look(&CLAUDE).held(look(&CLAUDE).of_pid("31").unwrap());
    let later = |pid, age| Look { at: NOW + 60_000, ..look(&[(pid, 1, 31, age, "python3")]) }.runs(&held);
    assert!(later(31, 540) && later(31, 530), "what had the pid as it was marked, its clock some seconds off");
    assert!(!later(31, 40) && !later(32, 540), "one begun since, or none under that pid");
    assert!(!later(31, 59) && !later(31, 65), "nor one begun as the mark was made");
}

/// One job of a shell marked, the other runs on with no mark; what holds both ends with the last of them.
#[test]
fn ac332_a_mark_of_one_job_hides_none_beside_it() {
    let rows = [(10, 1, 10, 900, "zsh"), (20, 10, 20, 800, "claude"), (30, 20, 30, 300, "bash"), (31, 30, 30, 300, "trainer"), (32, 31, 30, 200, "worker"), (33, 30, 30, 300, "server"), (34, 33, 30, 100, "bash")];
    let (look, turns) = (look(&rows), [turn(400, Some(50))]);
    let left = |held: &[&str]| {
        let held: Vec<Held> = held.iter().map(|pid| look.held(look.of_pid(pid).unwrap())).collect();
        look.left("10", &turns, &held.iter().collect::<Vec<_>>())
    };
    let beside = left(&["31"]);
    assert_eq!(pids(&beside), [["33", "34"]], "the worker is the trainer's");
    assert_eq!((beside[0].job().name.as_str(), beside[0].cpu), ("server", 4.0), "with its own processor time");
    assert!(left(&["31", "33"]).is_empty() && left(&["30"]).is_empty());
    assert_eq!(left(&[])[0].all.len(), 5);
}

#[test]
fn ac332_a_session_names_a_process_of_its_own_user_but_no_agent() {
    let mut rows = CLAUDE.to_vec();
    rows.push((23, 20, 23, 7998, "npm exec tool"));
    rows.extend([(70, 1, 70, 90, "ssh"), (71, 70, 70, 90, "ssh-helper"), (80, 1, 80, 90, "sshd@0")]);
    let look = look(&rows);
    let held = look.named_by("10", "70").unwrap();
    assert_eq!(held.iter().map(|p| p.pid.as_str()).collect::<Vec<_>>(), ["70", "71"], "one that hangs under no pane, with its own");
    assert!(look.named_by("10", "22").is_ok(), "one of the agent's group may be a command of its");
    for (pid, why) in [("10", "the agent itself"), ("20", "the agent itself"), ("21", "its helpers"), ("23", "its helpers"), ("80", "another user's"), ("99", "No process 99")] {
        assert!(look.named_by("10", pid).unwrap_err().contains(why), "{pid}");
    }
}

#[test]
fn ac332_a_name_is_shown_clean_and_short() {
    assert_eq!(named("-zsh"), "zsh");
    assert_eq!(named(&"x".repeat(100)).len(), NAME);
    assert!(!named("a\u{1b}[31mb\u{202e}c").contains(['\u{1b}', '\u{202e}']));
}
