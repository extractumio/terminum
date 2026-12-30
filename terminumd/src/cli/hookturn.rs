// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The pane's turn mark, kept by `terminum hook` itself (terminum-dispatcher.md AC-285, tmux/turnmark.rs): one tmux
//! command of the main agent's prompt, turn's end, session's start and end, sent to the tmux server the pane is in
//! whether or not a terminumd hears the event. A prompt marks its turn working before anything else; an end marks
//! over only the turn the mark still names, tmux comparing and setting at once, so an end that comes late (Codex's
//! hooks run in the background) or one whose prompt was never marked changes nothing; a question Codex asks beside its
//! turn is marked too, for that turn's end to say (terminum-boss.md AC-322), by a hook of its own that Codex waits for,
//! so before the turn can end; a session's start or end takes away another conversation's mark, never makes one; an event the hook cannot read takes the mark away. An end
//! that is missed leaves the turn working: an answer waits, kept. A prompt tmux did not take within LIMIT leaves the
//! turn before it marked over: the one miss that is not a refusal, as long as tmux is that slow.

use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use crate::tmux::hookstate::asks_beside;
use crate::tmux::turnmark::{self, OPTION};

/// tmux is not waited for longer; it answers in a few milliseconds, and a prompt's hook has 2 s.
const LIMIT: Duration = Duration::from_secs(1);

/// When in its run the hook marks: a prompt and a session's start or end before the event is posted, so a hook cut
/// short has marked; a turn's end once nothing keeps the turn going (the plan's question, AC-97). Held: in the hook before
/// Codex's question alone, which Codex waits for (`--ask-mark`).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum At {
    First,
    Last,
    Held,
}

fn words(of: &[&str]) -> Vec<String> {
    of.iter().map(|w| w.to_string()).collect()
}

/// tmux's arguments that take pane `pane`'s mark off.
fn unset_words(pane: &str) -> Vec<String> {
    turnmark::unset(pane).split(' ').map(str::to_string).collect()
}

/// tmux's arguments for `ev`'s mark at `at`; None when the event changes nothing of it there.
pub(super) fn command(ev: &Value, at: At) -> Option<Vec<String>> {
    let s = |k: &str| ev[k].as_str().unwrap_or("");
    // a subagent's events are not the pane's turn
    if !s("sub").is_empty() {
        return None;
    }
    let (agent, session, turn, pane) = (s("agent"), s("session"), s("turn"), s("pane"));
    let unset = turnmark::unset(pane);
    // `then` while the pane's mark passes `test`, else `or`
    let when = |test: &str, then: &str, or: &str| words(&["if-shell", "-F", "-t", pane, test, then, or]);
    let set = |to: &str| words(&["set-option", "-p", "-t", pane, OPTION, to]);
    let from = |mark: &str, to: &str| when(&turnmark::is(mark), &format!("set-option -p -t {pane} {OPTION} '{to}'"), "");
    Some(match (s("event"), at) {
        ("UserPromptSubmit", At::First) => match turnmark::value(agent, session, turn, false) {
            Some(working) => set(&working),
            None => unset_words(pane),
        },
        // a compaction starts the same session again mid-turn: its mark stays
        ("SessionStart", At::First) => match turnmark::names(agent, session) {
            Some(mine) => when(&mine, "", &unset),
            None => unset_words(pane),
        },
        ("SessionEnd", At::First) => when(&turnmark::names(agent, session)?, &unset, ""),
        // it answers at once and the turn goes on: the question stands beside it. Codex waits for this hook, so the turn it
        // names is the one at work, whatever mark tmux holds, and also where an event the hook could not read took it
        ("PreToolUse", At::Held) if asks_beside(s("tool")) => set(&turnmark::asking(&turnmark::value(agent, session, turn, false)?)),
        // and in the background, for a Codex that does not run that one: it may come after its turn's end, or in a later turn,
        // whose mark or missing mark it leaves
        ("PreToolUse", At::First) if asks_beside(s("tool")) => {
            let (working, over) = (turnmark::value(agent, session, turn, false)?, turnmark::value(agent, session, turn, true)?);
            [from(&working, &turnmark::asking(&working)), words(&[";"]), from(&over, &turnmark::asked(&over))].concat()
        }
        // work it started runs on in the background: the turn only pauses
        ("Stop" | "StopFailure" | "Interrupt", At::Last) if ev["background"] != true && !turn.is_empty() => {
            let (working, over) = (turnmark::value(agent, session, turn, false)?, turnmark::value(agent, session, turn, true)?);
            // a failure or an interrupt leaves no question, as in terminumd's record of the hooks (hookstate.rs)
            let ended = |asked: bool| match s("event") {
                "StopFailure" => turnmark::failed(&over),
                "Stop" if asked => turnmark::asked(&over),
                _ => over.clone(),
            };
            [from(&working, &ended(ev["asks"] == true)), words(&[";"]), from(&turnmark::asking(&working), &ended(true))].concat()
        }
        _ => return None,
    })
}

/// Keeps `ev`'s mark at `at` in its pane, on the tmux server the event names.
pub(super) fn keep(ev: &Value, at: At) {
    if let (Some(words), Some(socket)) = (command(ev, at), ev["socket_path"].as_str()) {
        tmux(socket, &words);
    }
}

/// Whether the turn that `ev`, the main agent's Stop, ends leaves a question Codex asked beside it, by its pane's mark:
/// asked of tmux for Codex alone, which has such a tool. `asked`: another terminum's hook marked this same end first (a
/// Mac's on a host beside the host's own); of a turn that went on after an end, that mark is the end's before.
pub(super) fn leaves_question(ev: &Value) -> bool {
    let s = |k: &str| ev[k].as_str().unwrap_or("");
    if s("agent") != "codex" || s("event") != "Stop" || !s("sub").is_empty() || ev["asks"] == true {
        return false;
    }
    let Some(working) = turnmark::value("codex", s("session"), s("turn"), false) else { return false };
    let (asking, asked) = (turnmark::asking(&working), turnmark::asked(&working));
    let mark = tmux(s("socket_path"), &words(&["display-message", "-p", "-t", s("pane"), &format!("#{{{OPTION}}}")]));
    mark.trim() == asking || mark.trim() == asked && ev["stop_active"] != true
}

/// Takes the mark off pane `pane` of the tmux server `TMUX` names, for an event the hook could not read (one over
/// its size among them): it may have been a prompt. One that says a question stays, its turn over no more:
/// nothing is typed by it until the next prompt.
pub(super) fn forget(tmux_env: &str, pane: &str) {
    let digits = pane.strip_prefix('%').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if let Some(socket) = tmux_env.split(',').next().filter(|_| digits) {
        let (asks, unended) = turnmark::in_doubt();
        tmux(socket, &words(&["if-shell", "-F", "-t", pane, &asks, &format!("set-option -p -F -t {pane} {OPTION} '{unended}'"), &turnmark::unset(pane)]));
    }
}

/// What one tmux command on the server at `socket` prints; tmux missing, slow or gone prints and changes nothing (none
/// of these commands starts a server).
fn tmux(socket: &str, words: &[String]) -> String {
    let Some(tmux) = crate::config::find_program("tmux", "TM_TMUX") else { return String::new() };
    let mut cmd = Command::new(tmux);
    cmd.args(["-S", socket]).args(words);
    super::launch::run_timeout(cmd, LIMIT).map_or_else(|_| String::new(), |out| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
#[path = "hookturn_tests.rs"]
mod tests;
