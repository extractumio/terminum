// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The question at a turn's end (AC-97): the main agent's Stop with a plan item still in
//! progress is answered once with fixed words and numbers, which its hook prints as the
//! agent's reason to go on (`decision: block`), so the agent itself says what is finished.
//! That Stop is held back, not applied: the turn goes on, and its next Stop ends it. A
//! question that did not reach the agent (no answer in the hook's budget, a closed stdout)
//! is followed by the hook's `final` Stop, which ends the turn after all.
//! Only a hook installed in the foreground asks for it (`stop_check`): a background one
//! could not carry the answer.

use serde_json::Value;

use super::Plans;
use crate::app::Shared;

/// How every question starts: a prompt of these words is the agent's own turn, never a human's.
const START: &str = "terminum: this session's plan still shows ";
const CLOSE: &str = "{n} in progress ({done} of {total} completed) as your turn ends. Send the final plan now, with your plan tool \
(TaskUpdate / update_plan) or terminum's update_session_plan and the whole plan: completed for what is finished, blocked or pending \
for what is not; an item whose work still runs stays in_progress. Then end your turn; do not repeat your report.";

/// What a hook event is to the question.
#[derive(Debug, PartialEq)]
pub enum Gate {
    /// applied as every event
    Pass,
    /// a Stop held back: its hook prints the words
    Ask(String),
    /// a `final` Stop of a turn whose Stop was applied: nothing to do
    Drop,
}

/// Whether `prompt` is the question (Codex takes it as a prompt).
pub fn closing(prompt: &str) -> bool {
    prompt.starts_with(START)
}

impl Plans {
    /// `ev` of pane `key` at the gate. Asked: a main agent's Stop from a foreground hook, of the
    /// plan's session, an item in progress, not already going on for a Stop hook, its last
    /// message no question, nothing of its own running (`running`: its subagents; `background`:
    /// its tasks), and the plan changed since it was last asked.
    pub fn stop(&self, key: &str, ev: &Value, running: bool, now: u64) -> Gate {
        if ev["event"] != "Stop" || ev["sub"].as_str().is_some_and(|s| !s.is_empty()) {
            return Gate::Pass;
        }
        let held = self.held.lock().remove(key);
        if ev["final"] == true {
            return if held { Gate::Pass } else { Gate::Drop };
        }
        if ev["stop_check"] != true || running || ["stop_active", "background", "asks"].iter().any(|k| ev[*k] == true) {
            return Gate::Pass;
        }
        let mut cur = self.cur.lock();
        let Some(p) = cur.get_mut(key).filter(|p| !p.session.is_empty() && ev["session"].as_str() == Some(p.session.as_str())) else {
            return Gate::Pass;
        };
        let n = p.items.iter().filter(|i| i.status == "in_progress").count();
        if n == 0 || p.stop_asked.is_some_and(|a| a >= p.updated) {
            return Gate::Pass;
        }
        p.stop_asked = Some(now);
        self.held.lock().insert(key.to_string());
        let what = if n == 1 { "1 item".to_string() } else { format!("{n} items") };
        Gate::Ask(format!("{START}{}", CLOSE.replace("{n}", &what).replace("{done}", &p.done().to_string()).replace("{total}", &p.items.len().to_string())))
    }
}

/// Pane `key`'s hook event before it is applied (sock.rs `/hook`); a question asked is saved.
pub fn stop_gate(app: &Shared, key: &str, ev: &Value) -> Gate {
    let gate = app.plans.stop(key, ev, app.hooks.has_subs(key), crate::auth::store::unix_now());
    if matches!(gate, Gate::Ask(_)) {
        super::save(app);
    }
    gate
}

#[cfg(test)]
#[path = "plans_stop_tests.rs"]
mod tests;
