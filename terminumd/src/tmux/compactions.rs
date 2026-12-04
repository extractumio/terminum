// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! How many times a coding agent's session compacted its context (terminum-agents.md AC-293):
//! its hooks' PostCompact, counted by agent and session, so a resumed or a restarted session's
//! count goes on and a new session starts at none. Kept in a file of the state folder: a restart
//! of terminumd (each landing installs one) keeps the counts.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

/// Sessions counted at most: the one compacted longest ago goes first.
const MOST: usize = 500;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    n: u32,
    /// unix seconds of its last compaction
    at: i64,
}

/// The compactions of each session ("agent session"), kept in `path` (none: in memory only).
#[derive(Default)]
pub struct Compactions {
    all: Mutex<HashMap<String, Entry>>,
    path: Option<PathBuf>,
    write: Mutex<()>,
    /// a count changed since `take_unsaved` was last asked
    unsaved: AtomicBool,
}

fn key(agent: &str, session: &str) -> String {
    format!("{agent} {session}")
}

impl Compactions {
    /// The counts kept in `path`; a missing file is none, an unreadable one is set aside as the other state files are.
    pub fn load(path: PathBuf) -> Compactions {
        let all = crate::auth::store::read_or_set_aside(&path, |v| serde_json::from_value(v).map_err(|e| e.to_string())).unwrap_or_default();
        Compactions { all: Mutex::new(all), path: Some(path), ..Compactions::default() }
    }

    /// Session `session` of `agent` compacted once more. `save` keeps it (`take_unsaved`).
    pub fn add(&self, agent: &str, session: &str) {
        let mut all = self.all.lock();
        let k = key(agent, session);
        if !all.contains_key(&k) && all.len() >= MOST
            && let Some(oldest) = all.iter().min_by_key(|(_, e)| e.at).map(|(k, _)| k.clone()) {
            all.remove(&oldest);
        }
        let e = all.entry(k).or_insert(Entry { n: 0, at: 0 });
        e.n = e.n.saturating_add(1);
        e.at = crate::tasks::ops::now();
        self.unsaved.store(true, Ordering::Relaxed);
    }

    /// Whether a count changed since this was last asked: then `save` is due.
    pub fn take_unsaved(&self) -> bool {
        self.unsaved.swap(false, Ordering::Relaxed)
    }

    /// How many times session `session` of `agent` compacted.
    pub fn count(&self, agent: &str, session: &str) -> u32 {
        self.all.lock().get(&key(agent, session)).map_or(0, |e| e.n)
    }

    /// Writes the counts to their file, atomically. Blocking: off the async workers.
    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        let _one = self.write.lock();
        let bytes = serde_json::to_vec(&*self.all.lock()).unwrap_or_default();
        if let Err(e) = crate::config::write_private(path, &bytes) {
            tracing::warn!(event = "compactions.save", path = %path.display(), error = %e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // AC-293: counted by agent and session, kept across a restart, a file that cannot be read is none
    #[test]
    fn ac293_a_session_s_compactions_are_counted_and_kept() {
        let dir = crate::testutil::temp_root();
        let path = dir.join("compactions.json");
        let c = Compactions::load(path.clone());
        assert_eq!(c.count("claude", "s1"), 0, "none before its first");
        c.add("claude", "s1");
        c.add("claude", "s1");
        c.add("codex", "s1");
        c.save();
        let c = Compactions::load(path.clone());
        assert_eq!((c.count("claude", "s1"), c.count("codex", "s1"), c.count("claude", "s2")), (2, 1, 0), "by agent and session, after a restart");
        std::fs::write(&path, "not json").unwrap();
        assert_eq!(Compactions::load(path).count("claude", "s1"), 0, "an unreadable file is none");
    }

    // AC-293: the main agent's PostCompact counts for its pane's session, in Claude Code and Codex alike:
    // a subagent's does not, the compaction's own SessionStart keeps the count, a new session starts at none
    #[test]
    fn ac293_a_pane_shows_its_session_s_compactions() {
        use crate::tmux::agentstate::State;
        use crate::tmux::hookstate::Hooks;
        use serde_json::json;
        const K: &str = "tmux:local:terminum:%3";
        let (h, t) = (Hooks::default(), std::time::Instant::now());
        let ev = |agent: &str, event: &str, session: &str| json!({"agent": agent, "event": event, "session": session, "turn": "p1"});
        for agent in ["claude", "codex"] {
            assert_eq!(h.compactions(K), 0, "{agent}: no hooks spoke");
            h.apply(K, &ev(agent, "UserPromptSubmit", "s1"), t);
            assert_eq!(h.compactions(K), 0, "{agent}: none yet");
            assert!(h.apply(K, &ev(agent, "PostCompact", "s1"), t), "{agent}: the list reads it again");
            assert!(h.compactions.take_unsaved() && !h.compactions.take_unsaved(), "{agent}: a save is due, once");
            assert_eq!(h.view(K, agent, t).map(|v| v.state), Some(State::Working), "{agent}: its state stays");
            let mut sub = ev(agent, "PostCompact", "s1");
            sub["sub"] = json!("worker");
            h.apply(K, &sub, t);
            assert_eq!(h.compactions(K), 1, "{agent}: a subagent's compaction is its own");
            assert!(!h.compactions.take_unsaved(), "{agent}: nothing to save");
            h.apply(K, &ev(agent, "SessionStart", "s1"), t);
            h.apply(K, &ev(agent, "PostCompact", "s1"), t);
            assert_eq!(h.compactions(K), 2, "{agent}: a start of the same session keeps the count");
            h.apply(K, &ev(agent, "SessionStart", "s2"), t);
            assert_eq!(h.compactions(K), 0, "{agent}: a new session (/clear) starts at none");
            h.apply(K, &ev(agent, "SessionEnd", "s2"), t);
        }
    }

    // AC-293: past MOST sessions, the one compacted longest ago goes
    #[test]
    fn ac293_the_oldest_session_goes_past_the_limit() {
        let c = Compactions::default();
        for i in 0..MOST {
            c.add("claude", &i.to_string());
        }
        c.all.lock().get_mut("claude 0").unwrap().at = -1;
        c.add("claude", "new");
        assert_eq!((c.count("claude", "0"), c.count("claude", "new"), c.all.lock().len()), (0, 1, MOST));
    }
}
