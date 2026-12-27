// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-285: the hook's turn mark in a private tmux server, as the main agent's events come.

use serde_json::{json, Value};

use super::*;

/// A pane of a private tmux and what its mark says.
struct Pane {
    tm: crate::testutil::Tmux,
    socket: String,
    id: String,
}

impl Pane {
    fn new(name: &str) -> Option<Self> {
        let tm = crate::testutil::Tmux::start(name, (80, 24), "/bin/sh")?;
        let said = tm.read(&["display", "-p", "#{socket_path}\t#{pane_id}"]);
        let (socket, id) = said.trim().split_once('\t').unwrap();
        Some(Self { socket: socket.into(), id: id.into(), tm })
    }

    fn event(&self, agent: &str, name: &str, session: &str, turn: &str) -> Value {
        json!({"agent": agent, "event": name, "session": session, "turn": turn, "pane": self.id, "socket_path": self.socket})
    }

    /// The hook's whole run for an event, as `main` marks: first, then last.
    fn hook(&self, ev: &Value) {
        keep(ev, At::First);
        keep(ev, At::Last);
    }

    fn mark(&self) -> String {
        self.tm.read(&["display", "-p", "-t", &self.id, &format!("#{{{OPTION}}}")]).trim().to_string()
    }
}

#[test]
fn ac285_a_prompt_marks_its_turn_working_and_its_own_end_marks_it_over() {
    for agent in ["claude", "codex"] {
        let Some(pane) = Pane::new(&format!("turn-{agent}")) else { return };
        assert_eq!(pane.mark(), "");
        // a prompt marks before the event is posted; its end only once nothing keeps the turn going
        let prompt = pane.event(agent, "UserPromptSubmit", "s1", "t1");
        keep(&prompt, At::Last);
        assert_eq!(pane.mark(), "");
        keep(&prompt, At::First);
        assert_eq!(pane.mark(), format!("{agent} s1 t1 working"));
        let stop = pane.event(agent, "Stop", "s1", "t1");
        keep(&stop, At::First);
        assert_eq!(pane.mark(), format!("{agent} s1 t1 working"), "a Stop the plan's question holds back ends nothing");
        keep(&stop, At::Last);
        assert_eq!(pane.mark(), format!("{agent} s1 t1 over"));
        // a failure ends the turn too
        pane.hook(&pane.event(agent, "UserPromptSubmit", "s1", "t2"));
        pane.hook(&pane.event(agent, "StopFailure", "s1", "t2"));
        assert_eq!(pane.mark(), format!("{agent} s1 t2 over"));
    }
}

#[test]
fn ac285_an_end_that_is_not_the_marked_turns_changes_nothing() {
    let Some(pane) = Pane::new("turn-late") else { return };
    // the end of turn 1 comes after the prompt of turn 2 (Codex's hooks run in the background, a queued message)
    pane.hook(&pane.event("codex", "UserPromptSubmit", "s1", "t1"));
    pane.hook(&pane.event("codex", "UserPromptSubmit", "s1", "t2"));
    pane.hook(&pane.event("codex", "Stop", "s1", "t1"));
    assert_eq!(pane.mark(), "codex s1 t2 working");
    // another conversation's end, a subagent's, one with work in the background, one that names no turn
    pane.hook(&pane.event("codex", "Stop", "s2", "t2"));
    let mut sub = pane.event("codex", "Stop", "s1", "t2");
    sub["sub"] = json!("a1");
    pane.hook(&sub);
    let mut background = pane.event("codex", "Stop", "s1", "t2");
    background["background"] = json!(true);
    pane.hook(&background);
    pane.hook(&pane.event("codex", "Stop", "s1", ""));
    assert_eq!(pane.mark(), "codex s1 t2 working");
    // a prompt that names no turn: marked working, never over
    pane.hook(&pane.event("codex", "UserPromptSubmit", "s1", ""));
    assert_eq!(pane.mark(), "codex s1 - working");
    pane.hook(&pane.event("codex", "Stop", "s1", ""));
    assert_eq!(pane.mark(), "codex s1 - working");
    // an end with no prompt marked before it (an agent that began before the mark was kept)
    let Some(bare) = Pane::new("turn-bare") else { return };
    bare.hook(&bare.event("claude", "Stop", "s1", "t1"));
    assert_eq!(bare.mark(), "");
}

#[test]
fn ac285_a_sessions_start_or_end_takes_another_conversations_mark_and_makes_none() {
    let Some(pane) = Pane::new("turn-session") else { return };
    pane.hook(&pane.event("claude", "SessionStart", "s1", ""));
    assert_eq!(pane.mark(), "", "a start is no turn's end");
    pane.hook(&pane.event("claude", "UserPromptSubmit", "s1", "t1"));
    // a compaction starts the same session again mid-turn
    pane.hook(&pane.event("claude", "SessionStart", "s1", ""));
    assert_eq!(pane.mark(), "claude s1 t1 working");
    pane.hook(&pane.event("claude", "Stop", "s1", "t1"));
    // a late end of a conversation before this one
    pane.hook(&pane.event("claude", "SessionEnd", "s0", ""));
    assert_eq!(pane.mark(), "claude s1 t1 over");
    // another conversation starts in the pane (/clear, a new agent): the mark goes
    pane.hook(&pane.event("claude", "SessionStart", "s2", ""));
    assert_eq!(pane.mark(), "");
    pane.hook(&pane.event("claude", "UserPromptSubmit", "s2", "t5"));
    pane.hook(&pane.event("claude", "Stop", "s2", "t5"));
    assert_eq!(pane.mark(), "claude s2 t5 over");
    pane.hook(&pane.event("claude", "SessionEnd", "s2", ""));
    assert_eq!(pane.mark(), "");
}

#[test]
fn ac285_an_id_tmux_would_read_as_its_own_is_never_sent_to_it() {
    let Some(pane) = Pane::new("turn-words") else { return };
    let touched = pane.tm.dir.join("touched");
    let shell = format!("#(touch {})", touched.display());
    pane.hook(&pane.event("claude", "UserPromptSubmit", "s1", "t1"));
    pane.hook(&pane.event("claude", "Stop", "s1", "t1"));
    // an end of a conversation whose ID has not an ID's shape changes nothing; its prompt or start takes the mark away
    for event in ["Stop", "SessionEnd"] {
        pane.hook(&pane.event("claude", event, &shell, &shell));
        assert_eq!(pane.mark(), "claude s1 t1 over", "{event}");
    }
    for event in ["UserPromptSubmit", "SessionStart"] {
        pane.hook(&pane.event("claude", "UserPromptSubmit", "s1", "t1"));
        pane.hook(&pane.event("claude", event, &shell, &shell));
        assert_eq!(pane.mark(), "", "{event}");
    }
    // a turn's ID of that kind leaves the pane unmarked too
    pane.hook(&pane.event("claude", "UserPromptSubmit", "s1", "t1"));
    pane.hook(&pane.event("claude", "UserPromptSubmit", "s1", &shell));
    assert_eq!(pane.mark(), "");
    pane.hook(&pane.event("vim", "UserPromptSubmit", "s1", "t1"));
    assert_eq!(pane.mark(), "");
    assert!(!touched.exists(), "no format of an ID's was run");
    // a tmux server that is not there: nothing happens, none is started
    let mut gone = pane.event("claude", "UserPromptSubmit", "s1", "t1");
    gone["socket_path"] = json!(pane.tm.dir.join("none").display().to_string());
    keep(&gone, At::First);
    assert!(!pane.tm.dir.join("none").exists());
}
