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

#[test]
fn ac285_the_program_its_hooks_found_in_front_is_the_agent_whatever_its_name() {
    let (h, t) = (Hooks::default(), Instant::now());
    h.apply(K, &ev("claude", "SessionStart", json!({"front": "claude-next"})), t);
    assert_eq!(h.agent_in_front(K, "claude-next"), Some("claude"), "a name no list holds");
    assert_eq!(h.agent_in_front(K, "vim"), None, "another program in front: its editor, a tool");
    assert_eq!(h.agent_in_front(K, "claude-next"), Some("claude"), "back in front");
    // a prompt finds another program in front: that one is the agent's now
    h.apply(K, &ev("claude", "UserPromptSubmit", json!({"front": "cc"})), t);
    assert_eq!((h.agent_in_front(K, "cc"), h.agent_in_front(K, "claude-next")), (Some("claude"), None));
    // a subagent's start binds nothing
    h.apply(K, &ev("claude", "SubagentStart", json!({"sub": "w", "front": "python3"})), t);
    assert_eq!(h.agent_in_front(K, "python3"), None);
    // its session ended: only names are left
    h.apply(K, &ev("claude", "SessionEnd", json!({})), t);
    assert_eq!((h.agent_in_front(K, "cc"), h.agent_in_front(K, "claude.exe")), (None, Some("claude")));
}

#[test]
fn ac285_a_shell_or_no_program_found_in_front_binds_nothing() {
    let (h, t) = (Hooks::default(), Instant::now());
    // the agent runs in the background of a shell: the shell is never the agent
    h.apply(K, &ev("codex", "SessionStart", json!({"front": "zsh"})), t);
    assert_eq!(h.agent_in_front(K, "zsh"), None);
    assert_eq!(h.agent_in_front(K, "codex"), Some("codex"), "by its name");
    // no program read (an event made in terminumd, or tmux did not answer): nothing bound
    let other = "tmux:local:terminum:%4";
    h.apply(other, &ev("claude", "SessionStart", json!({})), t);
    assert_eq!(h.agent_in_front(other, "claude-next"), None);
    assert_eq!(h.agent_in_front(other, "2.1.302"), Some("claude"), "by its name");
    // no hooks at all: names alone
    assert_eq!(h.agent_in_front("tmux:local:terminum:%9", "vim"), None);
}

#[test]
fn ac285_a_program_found_after_the_event_binds_only_its_own_session() {
    let (h, t) = (Hooks::default(), Instant::now());
    h.apply(K, &ev("claude", "SessionStart", json!({})), t);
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
