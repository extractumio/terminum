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

    /// The hook before Codex's question by its tool that does not wait.
    fn question(&self, turn: &str) -> Value {
        let mut ev = self.event("codex", "PreToolUse", "s1", turn);
        ev["tool"] = json!("request_user_input_async");
        ev
    }

    /// The hook's whole run for an event, as `main` marks: first, then last.
    fn hook(&self, ev: &Value) {
        keep(ev, At::First);
        keep(ev, At::Last);
    }

    fn say(&self, agent: &str, name: &str, session: &str, turn: &str) {
        self.hook(&self.event(agent, name, session, turn));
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
        // a failure, which is said (terminum-boss.md AC-323), and Codex's interrupt end the turn too
        for (turn, end, how) in [("t2", "StopFailure", "failed"), ("t3", "Interrupt", "over")] {
            pane.say(agent, "UserPromptSubmit", "s1", turn);
            pane.say(agent, end, "s1", turn);
            assert_eq!(pane.mark(), format!("{agent} s1 {turn} {how}"));
        }
        // terminum-boss.md AC-322: an end whose last words ask the user says so
        pane.say(agent, "UserPromptSubmit", "s1", "t4");
        let mut asks = pane.event(agent, "Stop", "s1", "t4");
        asks["asks"] = json!(true);
        keep(&asks, At::Last);
        assert_eq!(pane.mark(), format!("{agent} s1 t4 asked"));
    }
}

/// terminum-boss.md AC-322: a question Codex asks by its tool that does not wait stands beside the turn until its end.
#[test]
fn ac322_a_question_asked_beside_a_turn_is_marked_until_the_next_prompt() {
    let Some(pane) = Pane::new("turn-beside") else { return };
    let asks = |turn: &str, sub: &str| {
        let mut ev = pane.question(turn);
        ev["sub"] = json!(sub);
        pane.hook(&ev);
    };
    for (end, left) in [("Stop", "asked"), ("StopFailure", "failed"), ("Interrupt", "over")] {
        pane.say("codex", "UserPromptSubmit", "s1", "t1");
        // another tool's call, another turn's question and a subagent's change nothing
        let mut other = pane.event("codex", "PreToolUse", "s1", "t1");
        other["tool"] = json!("request_user_input");
        pane.hook(&other);
        asks("t0", "");
        asks("t1", "a1");
        assert_eq!(pane.mark(), "codex s1 t1 working");
        asks("t1", "");
        assert_eq!(pane.mark(), "codex s1 t1 asking");
        // its work goes on, and a turn before it ends late
        asks("t1", "");
        pane.say("codex", "PostToolUse", "s1", "t1");
        pane.say("codex", "Stop", "s1", "t0");
        assert_eq!(pane.mark(), "codex s1 t1 asking");
        pane.say("codex", end, "s1", "t1");
        assert_eq!(pane.mark(), format!("codex s1 t1 {left}"));
    }
    // its hook comes after its turn's end, as Codex runs them in the background: the question stands
    pane.say("codex", "UserPromptSubmit", "s1", "t2");
    pane.say("codex", "Stop", "s1", "t2");
    asks("t2", "");
    assert_eq!(pane.mark(), "codex s1 t2 asked");
    // an event the hook could not read, a tool's long answer, takes no question away
    let unread = || forget(&format!("{},1,0", pane.socket), &pane.id);
    pane.say("codex", "UserPromptSubmit", "s1", "t3");
    asks("t3", "");
    unread();
    assert_eq!(pane.mark(), "codex s1 t3 asking");
    pane.say("codex", "Stop", "s1", "t3");
    assert_eq!(pane.mark(), "codex s1 t3 asked");
    // it may have been a prompt: the turn is not over by the mark any more
    unread();
    assert_eq!(pane.mark(), "codex s1 t3 asking");
    pane.say("codex", "UserPromptSubmit", "s1", "t4");
    pane.say("codex", "Stop", "s1", "t4");
    unread();
    assert_eq!(pane.mark(), "");
}

/// terminum-boss.md AC-322: Codex waits for the hook before its question alone, so the question is marked before the turn
/// can end, whatever mark the pane carries; the hook of every tool, however late, then changes nothing.
#[test]
fn ac322_the_hook_codex_waits_for_marks_its_question_whatever_the_mark() {
    let Some(pane) = Pane::new("turn-held") else { return };
    let ask = |turn: &str, at: At| keep(&pane.question(turn), at);
    let unread = || forget(&format!("{},1,0", pane.socket), &pane.id);
    // the late one comes after the end
    pane.say("codex", "UserPromptSubmit", "s1", "t1");
    ask("t1", At::Held);
    assert_eq!(pane.mark(), "codex s1 t1 asking");
    pane.say("codex", "Stop", "s1", "t1");
    ask("t1", At::First);
    assert_eq!(pane.mark(), "codex s1 t1 asked");
    // an event the hook could not read took the mark away; of a turn whose prompt tmux did not take, the one before stands
    pane.say("codex", "UserPromptSubmit", "s1", "t2");
    unread();
    assert_eq!(pane.mark(), "");
    let mut other = pane.question("t2");
    other["tool"] = json!("Bash");
    keep(&other, At::Held);
    assert_eq!(pane.mark(), "", "of its question alone");
    ask("t2", At::Held);
    assert_eq!(pane.mark(), "codex s1 t2 asking");
    pane.say("codex", "Stop", "s1", "t2");
    ask("t3", At::Held);
    assert_eq!(pane.mark(), "codex s1 t3 asking");
    // a subagent's is not the pane's turn
    let mut sub = pane.question("t4");
    sub["sub"] = json!("a1");
    keep(&sub, At::Held);
    assert_eq!(pane.mark(), "codex s1 t3 asking");
    // the hook of every tool, come in a later turn, changes neither that turn's mark nor its missing one
    pane.say("codex", "UserPromptSubmit", "s1", "t5");
    ask("t3", At::First);
    assert_eq!(pane.mark(), "codex s1 t5 working");
    unread();
    ask("t3", At::First);
    assert_eq!(pane.mark(), "");
}

/// AC-39, terminum-boss.md AC-323: a Codex's Stop says by the mark that its turn asked, which a terminumd started since
/// the tool's call did not hear.
#[test]
fn ac39_ac323_a_stop_says_the_question_its_pane_is_marked_with() {
    let Some(pane) = Pane::new("turn-leaves") else { return };
    let stop = |turn: &str| pane.event("codex", "Stop", "s1", turn);
    pane.say("codex", "UserPromptSubmit", "s1", "t1");
    assert!(!leaves_question(&stop("t1")));
    keep(&pane.question("t1"), At::Held);
    assert!(leaves_question(&stop("t1")));
    // a terminumd that heard nothing of the turn until then says it waits, and how its turn ended
    let hooks = crate::tmux::hookstate::Hooks::default();
    let mut heard = stop("t1");
    heard["asks"] = json!(leaves_question(&heard));
    hooks.apply("k", &heard, std::time::Instant::now());
    let view = hooks.view("k", "codex", std::time::Instant::now()).unwrap();
    assert_eq!((view.state, view.turn_over), (crate::tmux::agentstate::State::Waiting, true));
    assert_eq!(hooks.turn_ended("k"), Some(("codex", "s1".into(), "t1".into(), "asks")));
    // another turn's end, one that names none, a subagent's, a failure and Claude Code's say nothing by it
    let mut others = vec![stop("t2"), stop(""), pane.event("codex", "StopFailure", "s1", "t1"), pane.event("claude", "Stop", "s1", "t1"), stop("t1")];
    others[4]["sub"] = json!("a1");
    assert!(others.iter().all(|ev| !leaves_question(ev)));
    // of two terminums' hooks for one end the later finds it marked; not one of a turn that went on after an end
    pane.say("codex", "Stop", "s1", "t1");
    assert_eq!(pane.mark(), "codex s1 t1 asked");
    assert!(leaves_question(&stop("t1")));
    let mut on = stop("t1");
    on["stop_active"] = json!(true);
    assert!(!leaves_question(&on));
    // the turn after it asked nothing
    pane.say("codex", "UserPromptSubmit", "s1", "t2");
    assert!(!leaves_question(&stop("t2")));
}

#[test]
fn ac285_an_end_that_is_not_the_marked_turns_changes_nothing() {
    let Some(pane) = Pane::new("turn-late") else { return };
    // the end of turn 1 comes after the prompt of turn 2 (Codex's hooks run in the background, a queued message)
    pane.say("codex", "UserPromptSubmit", "s1", "t1");
    pane.say("codex", "UserPromptSubmit", "s1", "t2");
    pane.say("codex", "Stop", "s1", "t1");
    assert_eq!(pane.mark(), "codex s1 t2 working");
    // another conversation's end, a subagent's, one with work in the background, one that names no turn
    pane.say("codex", "Stop", "s2", "t2");
    let mut sub = pane.event("codex", "Stop", "s1", "t2");
    sub["sub"] = json!("a1");
    pane.hook(&sub);
    let mut background = pane.event("codex", "Stop", "s1", "t2");
    background["background"] = json!(true);
    pane.hook(&background);
    pane.say("codex", "Stop", "s1", "");
    assert_eq!(pane.mark(), "codex s1 t2 working");
    // a prompt that names no turn: marked working, never over
    pane.say("codex", "UserPromptSubmit", "s1", "");
    assert_eq!(pane.mark(), "codex s1 - working");
    pane.say("codex", "Stop", "s1", "");
    assert_eq!(pane.mark(), "codex s1 - working");
    // an end with no prompt marked before it (an agent that began before the mark was kept)
    let Some(bare) = Pane::new("turn-bare") else { return };
    bare.say("claude", "Stop", "s1", "t1");
    assert_eq!(bare.mark(), "");
}

#[test]
fn ac285_a_sessions_start_or_end_takes_another_conversations_mark_and_makes_none() {
    let Some(pane) = Pane::new("turn-session") else { return };
    pane.say("claude", "SessionStart", "s1", "");
    assert_eq!(pane.mark(), "", "a start is no turn's end");
    pane.say("claude", "UserPromptSubmit", "s1", "t1");
    // a compaction starts the same session again mid-turn
    pane.say("claude", "SessionStart", "s1", "");
    assert_eq!(pane.mark(), "claude s1 t1 working");
    pane.say("claude", "Stop", "s1", "t1");
    // a late end of a conversation before this one
    pane.say("claude", "SessionEnd", "s0", "");
    assert_eq!(pane.mark(), "claude s1 t1 over");
    // another conversation starts in the pane (/clear, a new agent): the mark goes
    pane.say("claude", "SessionStart", "s2", "");
    assert_eq!(pane.mark(), "");
    pane.say("claude", "UserPromptSubmit", "s2", "t5");
    pane.say("claude", "Stop", "s2", "t5");
    assert_eq!(pane.mark(), "claude s2 t5 over");
    pane.say("claude", "SessionEnd", "s2", "");
    assert_eq!(pane.mark(), "");
}

#[test]
fn ac285_an_id_tmux_would_read_as_its_own_is_never_sent_to_it() {
    let Some(pane) = Pane::new("turn-words") else { return };
    let touched = pane.tm.dir.join("touched");
    let shell = format!("#(touch {})", touched.display());
    pane.say("claude", "UserPromptSubmit", "s1", "t1");
    pane.say("claude", "Stop", "s1", "t1");
    // an end of a conversation whose ID has not an ID's shape changes nothing; its prompt or start takes the mark away
    for event in ["Stop", "SessionEnd"] {
        pane.say("claude", event, &shell, &shell);
        assert_eq!(pane.mark(), "claude s1 t1 over", "{event}");
    }
    for event in ["UserPromptSubmit", "SessionStart"] {
        pane.say("claude", "UserPromptSubmit", "s1", "t1");
        pane.say("claude", event, &shell, &shell);
        assert_eq!(pane.mark(), "", "{event}");
    }
    // a turn's ID of that kind leaves the pane unmarked too
    pane.say("claude", "UserPromptSubmit", "s1", "t1");
    pane.say("claude", "UserPromptSubmit", "s1", &shell);
    assert_eq!(pane.mark(), "");
    pane.say("vim", "UserPromptSubmit", "s1", "t1");
    assert_eq!(pane.mark(), "");
    assert!(!touched.exists(), "no format of an ID's was run");
    // an event the hook could not read (one over its size) may have been a prompt: the mark goes
    pane.say("claude", "UserPromptSubmit", "s1", "t1");
    forget("/nowhere/else,1,0", &pane.id);
    forget(&format!("{},1,0", pane.socket), "%1; kill-server");
    assert_eq!(pane.mark(), "claude s1 t1 working");
    forget(&format!("{},1,0", pane.socket), &pane.id);
    assert_eq!(pane.mark(), "");
    // a tmux server that is not there: nothing happens, none is started
    let mut gone = pane.event("claude", "UserPromptSubmit", "s1", "t1");
    gone["socket_path"] = json!(pane.tm.dir.join("none").display().to_string());
    keep(&gone, At::First);
    assert!(!pane.tm.dir.join("none").exists());
}
