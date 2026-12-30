// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What the answer's gate asks of a pane's record (AC-285): the coding agent in front, the program its hooks' start or
//! prompt found there whatever its name, and how much its hooks said; and which turn is at work (terminum-boss.md AC-330).
use super::{Hooks, State, WAIT_LEASE};

impl Hooks {
    /// The program tmux found in front of pane `key` once its main agent's start or prompt was applied (sock.rs):
    /// kept only while the record is still `agent`'s `session` (AC-285).
    pub fn found_front(&self, key: &str, agent: &str, session: &str, front: &str) {
        if let Some(r) = self.recs.lock().get_mut(key).filter(|r| r.agent == agent && r.session == session) {
            r.front = bound(front);
        }
    }

    /// Whether pane `key`'s turn ended since this was last asked (its reminders, unread).
    pub fn take_ended(&self, key: &str) -> bool {
        self.recs.lock().get_mut(key).is_some_and(|r| std::mem::take(&mut r.ended))
    }

    /// Whether pane `key`'s record holds the program found in front: a prompt then asks tmux no more (AC-285).
    pub fn front_found(&self, key: &str) -> bool {
        self.recs.lock().get(key).is_some_and(|r| r.front.is_some())
    }

    /// The turn pane `key`'s main agent is at work on, or asks something in, "" where its hooks do not name it; none once
    /// it stopped, or its lease ran out (terminum-boss.md AC-330).
    pub fn turn_at_work(&self, key: &str) -> Option<String> {
        let recs = self.recs.lock();
        let r = recs.get(key).filter(|r| !r.waits && (r.turn.is_empty() || r.stopped.as_deref() != Some(r.turn.as_str())))?;
        let lease = match r.state? {
            State::Working => r.working_lease(),
            State::Waiting => WAIT_LEASE,
            _ => return None,
        };
        (r.at.elapsed() < lease).then(|| r.turn.clone())
    }

    /// Pane `key`'s conversation as its hooks last said, and whether its turn is over where they also said its
    /// turn's state: a record made again by a late event (a subagent's end, a compaction) knows its conversation
    /// alone, and the answer's gate then asks the pane's own mark (AC-285).
    pub fn heard(&self, key: &str) -> Option<(String, Option<bool>)> {
        self.recs.lock().get(key).map(|r| (r.session.clone(), r.over()))
    }

    /// Pane `key`'s conversation and the last turn its main agent began there, each "" where its hooks do not name it, and
    /// whether that ended leaving a question to the user, or goes on beside one (terminum-boss.md AC-322).
    pub fn last_turn(&self, key: &str) -> Option<(String, String, bool)> {
        self.recs.lock().get(key).map(|r| (r.session.clone(), r.turn.clone(), r.waits || r.asked && r.over() == Some(false)))
    }

    /// The turn of pane `key`'s main agent that ended last, while no other goes on (terminum-boss.md AC-323): its agent, its
    /// conversation, its ID, and how it ended: "asks", "failed" or "ended". None where its hooks name no turn.
    pub fn turn_ended(&self, key: &str) -> Option<(&'static str, String, String, &'static str)> {
        let recs = self.recs.lock();
        let r = recs.get(key).filter(|r| r.over() == Some(true) && !r.turn.is_empty())?;
        let how = match r.state? { State::Waiting => "asks", State::Failed => "failed", _ => "ended" };
        Some((r.agent, r.session.clone(), r.turn.clone(), how))
    }

    /// The background work that the last Stop of pane `key`'s agent listed, by the agent's own IDs (terminum-boss.md AC-334).
    pub fn left_running(&self, key: &str) -> Vec<String> {
        self.recs.lock().get(key).map_or_else(Vec::new, |r| r.background.clone())
    }

    /// Whether pane `key`'s agent shows idle by a compaction alone, within a turn whose end was not heard (terminum-boss.md
    /// AC-325).
    pub fn compacted_within(&self, key: &str) -> bool {
        self.recs.lock().get(key).is_some_and(|r| r.state == Some(super::State::Done) && r.over().is_none())
    }

    /// The coding agent in front of pane `key` running `command`: its hooks' agent while the program they found in
    /// front is there, whatever its name; else the one `command`'s name says (`titles::agent_of`).
    pub fn agent_in_front(&self, key: &str, command: &str) -> Option<&'static str> {
        let hooked = self.recs.lock().get(key).filter(|r| r.front.as_deref() == Some(command)).map(|r| r.agent);
        hooked.or_else(|| crate::tmux::titles::agent_of(command))
    }
}

/// Whether `tool` asks the user in a dialog that waits for the answer; Codex's asynchronous one ends as it is asked.
pub(crate) fn asks_in_dialog(tool: &str) -> bool {
    tool.starts_with("AskUserQuestion") || tool.starts_with("request_user_input") && !asks_beside(tool)
}

/// Whether `tool` puts a question to the user and does not wait: the turn goes on, and its end leaves the question standing.
pub(crate) fn asks_beside(tool: &str) -> bool {
    tool.starts_with("request_user_input_async")
}

impl super::Rec {
    /// Whether its agent ended its turn, on its hooks' word (AC-285): done, failed, or a turn that ended asking the
    /// user; never work, a lapsed lease, or a permission still asked or granted mid-turn. None: no state was said.
    pub(super) fn over(&self) -> Option<bool> {
        Some(match self.state? {
            // idle by a compaction's start alone, within a turn: no end of it was heard, the pane's mark says it
            State::Done if self.stopped.is_none() && !self.turn.is_empty() => return None,
            State::Done | State::Failed => true,
            State::Waiting => self.waits,
            State::Working => false,
        })
    }
}

/// A program found in front, bound to the agent's record: never a shell, never nothing (AC-285).
fn bound(front: &str) -> Option<String> {
    Some(front).filter(|f| !f.is_empty() && !crate::tmux::titles::is_shell(f)).map(str::to_string)
}
