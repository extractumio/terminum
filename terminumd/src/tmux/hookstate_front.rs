// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The coding agent in front of a pane: the program its hooks' start or prompt found there, whatever its name (AC-285).
use super::Hooks;

impl Hooks {
    /// The program tmux found in front of pane `key` once its main agent's start or prompt was applied (sock.rs):
    /// kept only while the record is still `agent`'s `session` (AC-285).
    pub fn found_front(&self, key: &str, agent: &str, session: &str, front: &str) {
        if let Some(r) = self.recs.lock().get_mut(key).filter(|r| r.agent == agent && r.session == session) {
            r.front = bound(front);
        }
    }

    /// Whether pane `key`'s record holds the program found in front: a prompt then asks tmux no more (AC-285).
    pub fn front_found(&self, key: &str) -> bool {
        self.recs.lock().get(key).is_some_and(|r| r.front.is_some())
    }

    /// The coding agent in front of pane `key` running `command`: its hooks' agent while the program they found in
    /// front is there, whatever its name; else the one `command`'s name says (`titles::agent_of`).
    pub fn agent_in_front(&self, key: &str, command: &str) -> Option<&'static str> {
        let hooked = self.recs.lock().get(key).filter(|r| r.front.as_deref() == Some(command)).map(|r| r.agent);
        hooked.or_else(|| crate::tmux::titles::agent_of(command))
    }
}

/// A program found in front, bound to the agent's record: never a shell, never nothing (AC-285).
fn bound(front: &str) -> Option<String> {
    Some(front).filter(|f| !f.is_empty() && !crate::tmux::titles::is_shell(f)).map(str::to_string)
}
