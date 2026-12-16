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
    let odd = line(&["codex".to_string(), "resume".into(), "my session; rm -rf x".into()]);
    assert_eq!(odd.as_deref(), Some("codex resume 'my session; rm -rf x' --no-daemon"), "a session's name is one quoted word");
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
    assert_eq!(line(&["codex".to_string(), "resume".into(), "a\nb".into()]), None, "a control character");
}

#[test]
fn ac306_a_pane_that_is_dispatchers_in_a_mode_or_the_agents_own_takes_no_restart() {
    assert_eq!(refused(&Pane::default()), None);
    assert_eq!(refused(&Pane { start: "/bin/zsh -l".into(), ..Pane::default() }), None);
    assert!(refused(&Pane { run: "r1".into(), ..Pane::default() }).unwrap().contains("Dispatcher"));
    assert!(refused(&Pane { in_mode: true, ..Pane::default() }).unwrap().contains("mode"));
    assert!(refused(&Pane { start: "codex resume".into(), ..Pane::default() }).unwrap().contains("own program"));
}

fn who() -> crate::inputs::Who {
    crate::inputs::Who { sender: crate::tasks::store::HUMAN, component: "restart", ..Default::default() }
}

#[tokio::test]
async fn ac306_the_codex_is_quit_and_its_line_typed_into_the_shell() {
    let Some(s) = Stage::new("restart-ok", "codex", "cc", "").await else { return };
    let first = read(&s.server, &s.pane).await.unwrap();
    assert_eq!(refused(&first), None, "{first:?}");
    assert_eq!(offered(&s.server, &s.pane, &["codex".to_string()]).await.as_deref(), Some("codex --no-daemon"));
    let got = restart(&s.app, &s.server, &s.pane, &s.key, &first, "echo started 'a b' --no-daemon", who()).await;
    assert_eq!(got, Ok(()), "{}", s.screen());
    let mut shown = String::new();
    for _ in 0..30 {
        shown = s.screen();
        if shown.contains("started a b --no-daemon") { break; }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(shown.contains("started a b --no-daemon"), "the shell ran the line, its words as quoted:\n{shown}");
    assert!(is_shell(&s.command()), "its shell is in front: {}", s.command());
}

#[tokio::test]
async fn ac306_a_draft_in_its_box_types_nothing() {
    let Some(s) = Stage::new("restart-draft", "codex", "cc", "half a thought").await else { return };
    let first = read(&s.server, &s.pane).await.unwrap();
    let got = restart(&s.app, &s.server, &s.pane, &s.key, &first, "echo started", who()).await;
    assert!(got.as_ref().is_err_and(|e| e.contains("draft")), "{got:?}");
    assert!(!is_shell(&s.command()) && !s.screen().contains("started"), "the agent still runs, nothing typed:\n{}", s.screen());
}

#[tokio::test]
async fn ac306_a_codex_that_does_not_end_gets_no_line() {
    let Some(s) = Stage::new("restart-stuck", "codex", "stuck", "").await else { return };
    let first = read(&s.server, &s.pane).await.unwrap();
    let got = restart(&s.app, &s.server, &s.pane, &s.key, &first, "echo started", who()).await;
    assert!(got.as_ref().is_err_and(|e| e.contains("still runs") || e.contains("after")), "{got:?}");
    assert!(!s.screen().contains("echo started"), "its line is not typed into a running agent:\n{}", s.screen());
}

#[tokio::test]
async fn ac306_a_working_codex_is_not_quit() {
    let Some(s) = Stage::new("restart-busy", "codex", "cc", "").await else { return };
    *s.app.layout.write() = serde_json::json!([{"items": [{"id": s.key, "agent": "codex", "state": "working"}]}]);
    let first = read(&s.server, &s.pane).await.unwrap();
    let got = restart(&s.app, &s.server, &s.pane, &s.key, &first, "echo started", who()).await;
    assert!(got.as_ref().is_err_and(|e| e.contains("at work")), "{got:?}");
    assert!(!is_shell(&s.command()), "it still runs");
}
