// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The coding agent in front of a pane, by its hooks whatever its program's name, else by the name (AC-285).
use super::*;
use serde_json::json;

const K: &str = "tmux:local:terminum:%3";

fn ev(agent: &str, event: &str, extra: Value) -> Value {
    let mut v = json!({"agent": agent, "event": event, "session": "s1", "turn": "t1"});
    v.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
    v
}

/// A main agent's `event` applied, then the program tmux found in front of its pane bound to it (sock.rs).
fn found(h: &Hooks, key: &str, agent: &str, event: &str, front: &str) {
    h.apply(key, &ev(agent, event, json!({})), Instant::now());
    h.found_front(key, agent, "s1", front);
}

#[test]
fn ac285_the_program_its_hooks_found_in_front_is_the_agent_whatever_its_name() {
    let h = Hooks::default();
    found(&h, K, "claude", "SessionStart", "claude-next");
    assert!(h.front_found(K), "a prompt asks tmux no more");
    assert_eq!(h.agent_in_front(K, "claude-next"), Some("claude"), "a name no list holds");
    assert_eq!(h.agent_in_front(K, "vim"), None, "another program in front: its editor, a tool");
    assert_eq!(h.agent_in_front(K, "claude-next"), Some("claude"), "back in front");
    // a start finds another program in front: that one is the agent's now
    found(&h, K, "claude", "SessionStart", "cc");
    assert_eq!((h.agent_in_front(K, "cc"), h.agent_in_front(K, "claude-next")), (Some("claude"), None));
    // its session ended: only names are left
    h.apply(K, &ev("claude", "SessionEnd", json!({})), Instant::now());
    assert_eq!((h.agent_in_front(K, "cc"), h.agent_in_front(K, "claude.exe")), (None, Some("claude")));
    // another session starts: nothing found yet, its prompt asks
    h.apply(K, &json!({"agent": "claude", "event": "SessionStart", "session": "s2"}), Instant::now());
    assert!(!h.front_found(K));
}

#[test]
fn ac285_a_shell_or_no_program_found_in_front_binds_nothing() {
    let h = Hooks::default();
    // the agent runs in the background of a shell: the shell is never the agent
    found(&h, K, "codex", "SessionStart", "zsh");
    assert_eq!(h.agent_in_front(K, "zsh"), None);
    assert!(!h.front_found(K), "its prompt asks again");
    assert_eq!(h.agent_in_front(K, "codex"), Some("codex"), "by its name");
    // no program read (tmux did not answer): nothing bound
    let other = "tmux:local:terminum:%4";
    h.apply(other, &ev("claude", "SessionStart", json!({})), Instant::now());
    assert_eq!(h.agent_in_front(other, "claude-next"), None);
    assert_eq!(h.agent_in_front(other, "2.1.302"), Some("claude"), "by its name");
    // no hooks at all: names alone
    assert_eq!(h.agent_in_front("tmux:local:terminum:%9", "vim"), None);
}

#[test]
fn ac285_a_program_found_after_the_event_binds_only_its_own_session() {
    let h = Hooks::default();
    h.apply(K, &ev("claude", "SessionStart", json!({})), Instant::now());
    h.found_front(K, "claude", "s0", "claude-next");
    h.found_front(K, "codex", "s1", "claude-next");
    assert_eq!(h.agent_in_front(K, "claude-next"), None, "another session's or agent's answer binds nothing");
    h.found_front(K, "claude", "s1", "claude-next");
    assert_eq!(h.agent_in_front(K, "claude-next"), Some("claude"));
    h.found_front(K, "claude", "s1", "zsh");
    assert_eq!((h.agent_in_front(K, "zsh"), h.agent_in_front(K, "claude-next")), (None, None), "a shell in front: nothing bound");
    h.found_front("tmux:local:terminum:%5", "claude", "s1", "claude-next");
    assert_eq!(h.agent_in_front("tmux:local:terminum:%5", "claude-next"), None, "no record: nothing made");
}

#[test]
fn ac330_a_turn_is_at_work_from_its_prompt_to_its_stop() {
    let h = Hooks::default();
    let heard = |event: &str, extra: Value| h.apply(K, &ev("claude", event, extra), Instant::now());
    assert_eq!(h.turn_at_work(K), None);
    heard("SessionStart", json!({"turn": ""}));
    assert_eq!(h.turn_at_work(K), None, "started, asked nothing");
    heard("UserPromptSubmit", json!({}));
    assert_eq!(h.turn_at_work(K).as_deref(), Some("t1"));
    heard("PermissionRequest", json!({}));
    assert_eq!(h.turn_at_work(K).as_deref(), Some("t1"), "it asks: its turn has not ended");
    heard("PostToolUse", json!({}));
    heard("Stop", json!({}));
    assert_eq!(h.turn_at_work(K), None);
    heard("UserPromptSubmit", json!({"turn": "t2"}));
    assert_eq!(h.turn_at_work(K).as_deref(), Some("t2"));
    // hooks of an agent that names no turn
    h.apply("tmux:local:terminum:%4", &ev("codex", "UserPromptSubmit", json!({"turn": ""})), Instant::now());
    assert_eq!(h.turn_at_work("tmux:local:terminum:%4").as_deref(), Some(""));
}

/// AC-39: a subagent's question by Codex's tool that does not wait is not its main agent's turn's, whose end stays an end,
/// also where that question's hook comes after it.
#[test]
fn ac39_a_subagents_question_is_not_the_turns() {
    let (h, t) = (Hooks::default(), Instant::now());
    let asks = |turn: &str| h.apply(K, &ev("codex", "PreToolUse", json!({"turn": turn, "sub": "scout", "tool": "request_user_input_async", "message": "Mine?"})), t);
    h.apply(K, &ev("codex", "UserPromptSubmit", json!({})), t);
    asks("t1");
    h.apply(K, &ev("codex", "Stop", json!({})), t);
    asks("scout-1");
    assert_eq!(h.turn_ended(K), Some(("codex", "s1".into(), "t1".into(), "ended")));
}
