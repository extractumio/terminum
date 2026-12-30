// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The question at a turn's end (AC-97): the main agent's Stop with a plan item still in
//! progress is answered once with fixed words and numbers, which its hook prints as the
//! agent's reason to go on (`decision: block`), so the agent itself says what is finished.
//! That Stop is held back, not applied: the turn goes on, and its next Stop ends it. A
//! question that did not reach the agent (no answer in the hook's budget, a closed stdout)
//! is followed by the hook's `final` Stop, which ends the turn after all; a turn that went
//! on and was cut off (a new prompt, the session's end, an interrupt) ends by its held Stop,
//! applied before that event (`overtaken`).
//! Only a hook installed in the foreground asks for it (`stop_check`): a background one
//! could not carry the answer. Claude Code's is; Codex's stays in the background.

use serde_json::Value;

use super::Plans;
use crate::app::Shared;

/// How every question starts: a prompt of these words is the agent's own turn, never a human's (messages `injected`,
/// whose trim puts them into SQL as they are: no quote in them).
pub const QUESTION: &str = "terminum: the plan of this session still shows ";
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

/// What is kept of a pane's Stop until what follows it.
pub(super) enum Held {
    /// the Stop held back for its question
    Stop(Value),
    /// a `final` that came before its own Stop (the hook gave up on a slow answer): that Stop's `stop_id`
    Final(String),
}

impl Plans {
    /// `ev` of pane `key` at the gate. Asked: a main agent's Stop from a foreground hook, of the
    /// plan's session, not already going on for a Stop hook, its last message no question,
    /// nothing of its own running (`running`: its subagents; `background`: its tasks), and an
    /// item in progress it was not asked about before.
    pub fn stop(&self, key: &str, ev: &Value, running: bool) -> Gate {
        if ev["event"] != "Stop" || ev["sub"].as_str().is_some_and(|s| !s.is_empty()) {
            return Gate::Pass;
        }
        let was = self.held.lock().remove(key);
        let id = ev["stop_id"].as_str();
        if ev["final"] == true {
            if matches!(was, Some(Held::Stop(_))) {
                return Gate::Pass;
            }
            if let Some(id) = id {
                self.held.lock().insert(key.to_string(), Held::Final(id.to_string()));
            }
            return Gate::Drop;
        }
        let given_up = matches!(&was, Some(Held::Final(f)) if Some(f.as_str()) == id);
        if given_up || ev["stop_check"] != true || running || ["stop_active", "background", "asks"].iter().any(|k| ev[*k] == true) {
            return Gate::Pass;
        }
        let mut cur = self.cur.lock();
        // a plan sent by terminum's MCP tool before any hook named its session is this pane's all the same
        let Some(p) = cur.get_mut(key).filter(|p| p.session.is_empty() || ev["session"].as_str() == Some(p.session.as_str())) else {
            return Gate::Pass;
        };
        let open: Vec<String> = p.items.iter().filter(|i| i.status == "in_progress").map(|i| i.text.clone()).collect();
        if open.iter().all(|t| p.stop_asked.contains(t)) {
            return Gate::Pass;
        }
        let what = crate::cli::commands::plural(open.len() as u64, "item");
        p.stop_asked = open;
        self.held.lock().insert(key.to_string(), Held::Stop(ev.clone()));
        Gate::Ask(format!("{QUESTION}{}", CLOSE.replace("{n}", &what).replace("{done}", &p.done().to_string()).replace("{total}", &p.items.len().to_string())))
    }

    /// The Stop held back for pane `key`, marked `final`, when `ev` shows its turn did not go on to another
    /// Stop: the main agent's new prompt (not the question itself, which Codex takes as one), its session's
    /// start or end, an interrupt. It is applied before `ev`.
    pub fn overtaken(&self, key: &str, ev: &Value) -> Option<Value> {
        let cut = match ev["event"].as_str()? {
            "UserPromptSubmit" => !ev["prompt"].as_str().is_some_and(|p| p.trim_start().starts_with(QUESTION)),
            "SessionStart" | "SessionEnd" | "Interrupt" => true,
            _ => false,
        };
        if !cut || ev["sub"].as_str().is_some_and(|s| !s.is_empty()) {
            return None;
        }
        match self.held.lock().get(key) {
            Some(Held::Stop(stop)) => {
                let mut stop = stop.clone();
                stop["final"] = Value::Bool(true);
                Some(stop)
            }
            _ => None,
        }
    }
}

/// Pane `key`'s hook event before it is applied (sock.rs `/hook`); a question asked is saved.
pub fn stop_gate(app: &Shared, key: &str, ev: &Value) -> Gate {
    // every event of every pane passes here: only a Stop is looked at
    if ev["event"] != "Stop" {
        return Gate::Pass;
    }
    let gate = app.plans.stop(key, ev, app.hooks.has_subs(key));
    if matches!(gate, Gate::Ask(_)) {
        crate::boss::reports::stop_held(app, ev);
        super::save(app);
    }
    gate
}

#[cfg(test)]
#[path = "plans_stop_tests.rs"]
mod tests;
