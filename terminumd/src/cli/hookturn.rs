// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The pane's turn mark, kept by `terminum hook` itself (terminum-dispatcher.md AC-285, tmux/turnmark.rs): one tmux
//! command of the main agent's prompt, turn's end, session's start and end, sent to the tmux server the pane is in
//! whether or not a terminumd hears the event. A prompt marks its turn working before anything else; an end marks
//! over only the turn the mark still names, tmux comparing and setting at once, so an end that comes late (Codex's
//! hooks run in the background) or one whose prompt was never marked changes nothing; a session's start or end takes
//! away another conversation's mark, never makes one. A miss leaves the pane unmarked or working: an answer refused,
//! never one typed into work or into another conversation.

use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use crate::tmux::turnmark::{self, OPTION};

/// tmux is not waited for longer: the hook's time is its agent's.
const LIMIT: Duration = Duration::from_millis(200);

/// When in its run the hook marks: a prompt and a session's start or end before the event is posted, so a hook cut
/// short has marked; a turn's end once nothing keeps the turn going (the plan's question, AC-97).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum At {
    First,
    Last,
}

/// tmux's arguments for `ev`'s mark at `at`; None when the event changes nothing of it there.
pub(super) fn command(ev: &Value, at: At) -> Option<Vec<String>> {
    let s = |k: &str| ev[k].as_str().unwrap_or("");
    // a subagent's events are not the pane's turn
    if !s("sub").is_empty() {
        return None;
    }
    let (agent, session, turn, pane) = (s("agent"), s("session"), s("turn"), s("pane"));
    let unset = format!("set-option -p -u -t {pane} {OPTION}");
    let words: Vec<String> = match (s("event"), at) {
        ("UserPromptSubmit", At::First) => match turnmark::value(agent, session, turn, false) {
            Some(working) => vec!["set-option".into(), "-p".into(), "-t".into(), pane.into(), OPTION.into(), working],
            None => unset.split(' ').map(str::to_string).collect(),
        },
        // a compaction starts the same session again mid-turn: its mark stays
        ("SessionStart", At::First) => match turnmark::names(agent, session) {
            Some(mine) => vec!["if-shell".into(), "-F".into(), "-t".into(), pane.into(), mine, String::new(), unset],
            None => unset.split(' ').map(str::to_string).collect(),
        },
        ("SessionEnd", At::First) => vec!["if-shell".into(), "-F".into(), "-t".into(), pane.into(), turnmark::names(agent, session)?, unset],
        // work it started runs on in the background: the turn only pauses
        ("Stop" | "StopFailure", At::Last) if ev["background"] != true && !turn.is_empty() => {
            let (working, over) = (turnmark::value(agent, session, turn, false)?, turnmark::value(agent, session, turn, true)?);
            vec!["if-shell".into(), "-F".into(), "-t".into(), pane.into(), turnmark::is(&working), format!("set-option -p -t {pane} {OPTION} '{over}'")]
        }
        _ => return None,
    };
    Some(words)
}

/// Keeps `ev`'s mark at `at` in its pane, on the tmux server the event names; tmux missing, slow or gone changes
/// nothing (neither command starts a server).
pub(super) fn keep(ev: &Value, at: At) {
    let (Some(words), Some(socket)) = (command(ev, at), ev["socket_path"].as_str()) else { return };
    let Some(tmux) = crate::config::find_program("tmux", "TM_TMUX") else { return };
    let mut cmd = Command::new(tmux);
    cmd.args(["-S", socket]).args(words);
    let _ = super::launch::run_timeout(cmd, LIMIT);
}

#[cfg(test)]
#[path = "hookturn_tests.rs"]
mod tests;
