// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What terminum typed into panes, told apart from a human's own prompt (`terminum-dispatcher.md` §9; `terminum.md` AC-147).

use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// What terminum typed into panes and no hook has said yet as a prompt, each known for SECS seconds: (pane, text, when).
#[derive(Default)]
pub(crate) struct Typed<const SECS: u64>(Mutex<Vec<(String, String, Instant)>>);

impl<const SECS: u64> Typed<SECS> {
    pub(crate) fn remember(&self, key: &str, text: &str) {
        let mut all = self.0.lock();
        all.retain(|(_, _, at)| at.elapsed().as_secs() < SECS);
        all.push((key.to_string(), text.to_string(), Instant::now()));
    }

    /// Whether a hook's `prompt` in pane `key` is what was typed there (`same_prompt`, §9); `take`: once.
    pub(crate) fn has(&self, key: &str, prompt: &str, take: bool) -> bool {
        let mut all = self.0.lock();
        all.retain(|(_, _, at)| at.elapsed().as_secs() < SECS);
        let found = all.iter().position(|(k, text, _)| k == key && same_prompt(text, prompt));
        if let (Some(at), true) = (found, take) {
            all.remove(at);
        }
        found.is_some()
    }

    /// Whether words typed into pane `key` within `last` wait for its agent's hook to say them.
    pub(crate) fn awaited(&self, key: &str, last: Duration) -> bool {
        self.0.lock().iter().any(|(k, _, at)| k == key && at.elapsed() < last)
    }
}

/// Whether a hook's prompt `b` is the text `a` typed into its pane: their first 20,000 characters, blanks aside.
pub(crate) fn same_prompt(a: &str, b: &str) -> bool {
    a.chars().filter(|c| !c.is_whitespace()).take(20_000).eq(b.chars().filter(|c| !c.is_whitespace()).take(20_000))
}

#[cfg(test)]
mod tests {
    /// A prompt Dispatcher typed is its message (AC-147) and still its own for the gate (§9), once.
    #[tokio::test]
    async fn ac147_a_prompt_dispatcher_typed_is_told_apart_and_left_for_its_gate() {
        let (root, app) = crate::testutil::app("dispatcher-typed");
        let d = &app.dispatcher;
        d.remember_typed("k1", "T-0412: do it");
        assert!(d.typed_it("k1", "T-0412:  do it") && !d.typed_it("k2", "T-0412: do it") && !d.typed_it("k1", "my own words"));
        assert!(d.typed_it("k1", "T-0412: do it"), "asking takes nothing");
        assert!(d.was_typed("k1", "T-0412: do it"));
        assert!(!d.was_typed("k1", "T-0412: do it") && !d.typed_it("k1", "T-0412: do it"), "the gate's once");
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }
}
