// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Restart of a Codex under a shared app-server (AC-306): the line it types, the panes it refuses,
//! and its keys on a real private tmux with the idle exit's stand-in agent drawing Codex's composer.

use super::*;
use crate::idle_exit::tests::Stage;

fn l(words: &str) -> Option<String> {
    line(&words.split(' ').map(str::to_string).collect::<Vec<_>>())
}

#[test]
fn ac306_the_line_is_the_runs_own_with_no_daemon_added() {
    assert_eq!(l("codex").as_deref(), Some("codex --no-daemon"));
    // an alias's expansion, a node Codex: the program's name and its options, its prompt left out
    assert_eq!(l("/opt/homebrew/bin/codex --no-alt-screen --yolo -m gpt-5 fix the tests").as_deref(), Some("codex --no-alt-screen --yolo -m gpt-5 --no-daemon"));
    assert_eq!(l("node /x/codex/bin/codex.js --search").as_deref(), Some("codex --search --no-daemon"));
    // the conversation it was started in is started again: a session, the last one, the picker, a fork
    assert_eq!(l("codex resume 3f2a9c1e-0b7d --yolo").as_deref(), Some("codex --yolo resume 3f2a9c1e-0b7d --no-daemon"));
    assert_eq!(l("codex --yolo resume --last").as_deref(), Some("codex --yolo resume --last --no-daemon"));
    assert_eq!(l("codex resume").as_deref(), Some("codex resume --no-daemon"));
    assert_eq!(l("codex fork 3f2a go on").as_deref(), Some("codex fork 3f2a --no-daemon"));
}

#[test]
fn ac306_no_line_where_it_cannot_be_told_or_would_not_help() {
    // in its own process already, a remote server's client (Codex refuses the pair), not a Codex
    for words in ["codex --no-daemon", "codex -c tui.alternate_screen=never", "codex exec fix", "codex --remote unix://", "codex --remote=ws://127.0.0.1:1",
                  "claude", "vim"] {
        assert_eq!(l(words), None, "{words}");
    }
    assert_eq!(l("codex --new-thing fix"), None, "an option not known before a bare word");
    assert_eq!(l("codex --yolo --api-key=opensesame-value"), None, "a secret among its options");
    assert_eq!(l("codex resume --last fix the tests").as_deref(), Some("codex resume --last --no-daemon"), "its prompt is never typed");
    // nothing is quoted (the shell in front may be fish or tcsh): a word any shell could read as more than itself gives no line
    for word in ["my session", "a\nb", "\\';rm -rf x;'", "$(id)", "`id`", "a;b", "~x", "a!b", "x*", "=ls", "%self", ""] {
        assert_eq!(line(&["codex".to_string(), "resume".into(), word.into()]), None, "{word:?}");
        assert_eq!(line(&["codex".to_string(), "-m".into(), word.into()]), None, "{word:?} as an option's value");
    }
}

fn fields(run: &str, in_mode: &str, start: &str) -> Vec<String> {
    ["0", "1", "codex", "/dev/pts/3", in_mode, run, "", start].map(str::to_string).to_vec()
}

#[test]
fn ac306_a_pane_that_is_dispatchers_in_a_mode_or_the_agents_own_takes_no_restart() {
    let words = ["codex".to_string()];
    assert_eq!(refused(&fields("", "0", "")), None);
    assert_eq!(offered(&fields("", "0", "/bin/zsh -l"), &words).as_deref(), Some("codex --no-daemon"));
    assert!(refused(&fields("r1", "0", "")).unwrap().contains("Dispatcher"));
    assert!(refused(&fields("", "1", "")).unwrap().contains("mode"));
    assert!(refused(&fields("", "0", "codex resume")).unwrap().contains("own program"));
    assert_eq!(offered(&fields("r1", "0", ""), &words), None);
    assert_eq!(offered(&fields("", "0", ""), &["codex".to_string(), "--no-daemon".into()]), None, "no line, no offer");
}

fn who() -> crate::inputs::Who {
    crate::inputs::Who { sender: crate::tasks::store::HUMAN, component: "restart", ..Default::default() }
}

/// The process in front of the stage's pane, as the press reads it.
async fn front(s: &Stage) -> u32 {
    crate::agentnotice::read(&s.server, &s.pane).await.unwrap().1.expect("a program in front").pid
}

async fn press(s: &Stage, pid: u32, line: &str) -> Result<(), String> {
    restart(&s.app, &s.server, &s.pane, &s.key, pid, line, who()).await
}

#[tokio::test]
async fn ac306_the_codex_is_quit_and_its_line_typed_into_the_shell() {
    let Some(s) = Stage::new("restart-ok", "codex", "cc", "").await else { return };
    let got = press(&s, front(&s).await, "echo started --no-daemon").await;
    assert_eq!(got, Ok(()), "{}", s.screen());
    let mut shown = String::new();
    for _ in 0..30 {
        shown = s.screen();
        if shown.contains("started --no-daemon") { break; }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(shown.contains("started --no-daemon"), "the shell ran the line (the stand-in left the echo off: only its output shows):\n{shown}");
    assert!(is_shell(&s.command()), "its shell is in front: {}", s.command());
}

#[tokio::test]
async fn ac306_a_draft_in_its_box_types_nothing() {
    let Some(s) = Stage::new("restart-draft", "codex", "cc", "half a thought").await else { return };
    let got = press(&s, front(&s).await, "echo started").await;
    assert!(got.as_ref().is_err_and(|e| e.contains("draft")), "{got:?}");
    assert!(!is_shell(&s.command()) && !s.screen().contains("started"), "the agent still runs, nothing typed:\n{}", s.screen());
}

#[tokio::test]
async fn ac306_a_codex_that_does_not_end_gets_no_line() {
    let Some(s) = Stage::new("restart-stuck", "codex", "stuck", "").await else { return };
    let got = press(&s, front(&s).await, "echo started").await;
    assert!(got.as_ref().is_err_and(|e| e.contains("still runs")), "{got:?}");
    assert!(!s.screen().contains("echo started"), "its line is not typed into a running agent:\n{}", s.screen());
}

/// A Codex under a shared server sends no hooks: its work is read from its screen alone, the row saying nothing.
#[tokio::test]
async fn ac306_a_codex_at_work_by_its_screen_is_not_interrupted() {
    // Codex names what it reasons about where "Working" stood
    let script = r#"$|=1; $SIG{INT}=sub { print "\e[8;1HINTERRUPTED" }; print "\e[2J\e[H\xe2\x80\xa2 Planning the fix (3s \xe2\x80\xa2 \e[2mesc\e[0m to interrupt)\n\n\xe2\x80\xba \e[2mAsk Codex to do anything\e[0m\n"; sleep 1 while 1"#;
    let program = format!("perl -e {}", crate::tmux::args::quote(script));
    let Some(s) = Stage::with("restart-busy", "codex", (60, 12), &program, |t| t.contains("Planning"), std::time::Duration::from_secs(5)).await else { return };
    let got = press(&s, front(&s).await, "echo started").await;
    assert!(got.as_ref().is_err_and(|e| e.contains("at work")), "{got:?}\n{}", s.screen());
    assert!(!is_shell(&s.command()) && !s.screen().contains("INTERRUPTED"), "no key reached it:\n{}", s.screen());
}

#[tokio::test]
async fn ac306_another_process_in_front_gets_no_key() {
    let Some(s) = Stage::new("restart-other", "codex", "cc", "").await else { return };
    let got = press(&s, front(&s).await + 1, "echo started").await;
    assert!(got.as_ref().is_err_and(|e| e.contains("no longer runs in front")), "{got:?}");
    assert!(!is_shell(&s.command()), "the program in front still runs");
}
