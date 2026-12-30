// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What terminum typed into panes, told apart from a human's own prompt (`terminum-dispatcher.md` §9; `terminum.md` AC-147).
//! Kept in a file of the state folder before its Enter goes, so that a terminumd started since knows its words too.

use std::path::PathBuf;
use std::time::Duration;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::app::Shared;
use crate::inputs::now_ms;

/// Whose words terminum typed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) enum By {
    Dispatcher,
    /// a project's manager's, with Enter (send_to_session): its agent's hook says them as a prompt, the manager's message (AC-147)
    Manager,
    /// a project's Boss's, terminumd's first line with them (terminum-boss.md AC-322)
    Boss,
}

impl By {
    /// How long they wait for their agent's hook to say them: a busy agent queues a manager's prompt to its turn's end.
    fn known_for(self) -> Duration {
        Duration::from_secs(if self == By::Dispatcher { 300 } else { 30 * 60 })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Entry {
    pane: String,
    by: By,
    /// the words' `digest`
    words: String,
    /// unix ms
    at: i64,
}

impl Entry {
    fn within(&self, last: Duration) -> bool {
        now_ms() - self.at < last.as_millis() as i64
    }
}

/// What terminum typed into panes and no hook has said yet as a prompt.
#[derive(Default)]
pub(crate) struct Typed {
    all: Mutex<Vec<Entry>>,
    path: Option<PathBuf>,
    write: Mutex<()>,
    known: bool,
}

impl Typed {
    /// What the terminumd before this one typed, by the file at `path`.
    pub(crate) fn load(path: PathBuf) -> Typed {
        let kept: Option<Vec<Entry>> = crate::auth::store::read_or_set_aside(&path, |v| serde_json::from_value(v).map_err(|e| e.to_string()));
        Typed { known: kept.is_some(), all: Mutex::new(kept.unwrap_or_default()), path: Some(path), write: Mutex::default() }
    }

    /// Whether what was typed before this terminumd started is known: a prompt that is none of it is nobody's of terminum's.
    pub(crate) fn known(&self) -> bool {
        self.known
    }

    fn live(&self) -> parking_lot::MutexGuard<'_, Vec<Entry>> {
        let mut all = self.all.lock();
        all.retain(|e| e.within(e.by.known_for()));
        all
    }

    pub(crate) fn remember(&self, by: By, key: &str, text: &str) {
        self.live().push(Entry { pane: key.into(), by, words: digest(text), at: now_ms() });
    }

    /// Whether a hook's `prompt` in pane `key` is what was typed there `by` them (`same_prompt`, §9); `take`: once.
    pub(crate) fn has(&self, by: By, key: &str, prompt: &str, take: bool) -> bool {
        let (mut all, words) = (self.live(), digest(prompt));
        let found = all.iter().position(|e| e.pane == key && e.by == by && e.words == words);
        if let (Some(at), true) = (found, take) {
            all.remove(at);
        }
        found.is_some()
    }

    /// Whether words typed into pane `key` within `last` wait for its agent's hook to say them.
    pub(crate) fn awaited(&self, key: &str, last: Duration) -> bool {
        self.all.lock().iter().any(|e| e.pane == key && e.within(last))
    }

    /// Writes what is known to its file, atomically; one that cannot be written is no more, for it would say less than was
    /// typed. Blocking: off the async workers.
    pub(crate) fn save(&self) {
        let Some(path) = &self.path else { return };
        let _one = self.write.lock();
        let bytes = serde_json::to_vec(&*self.all.lock()).unwrap_or_default();
        if let Err(e) = crate::config::write_private(path, &bytes) {
            tracing::warn!(event = "typed.save", path = %path.display(), error = %e);
            let _ = std::fs::remove_file(path);
        }
    }
}

/// `text` is about to be sent into pane `key` as `by`'s: known from here on, to a terminumd started since too.
pub(crate) async fn will_send(app: &Shared, by: By, key: &str, text: &str) {
    app.sent.typed.remember(by, key, text);
    let app = app.clone();
    let _ = tokio::task::spawn_blocking(move || app.sent.typed.save()).await;
}

/// Whether a hook's `prompt` in pane `key` is what was typed there `by` them: once, over a restart too.
pub(crate) fn was_typed(app: &Shared, by: By, key: &str, prompt: &str) -> bool {
    let was = app.sent.typed.has(by, key, prompt, true);
    if was {
        let app = app.clone();
        tokio::task::spawn_blocking(move || app.sent.typed.save());
    }
    was
}

/// What tells a prompt from another: its first 8,000 characters, blanks aside. A hook cuts a prompt at 20,000 with them, so
/// that many are in what it says of a long one.
fn told(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().filter(|c| !c.is_whitespace()).take(8_000)
}

/// Whether a hook's prompt `b` is the text `a` typed into its pane.
pub(crate) fn same_prompt(a: &str, b: &str) -> bool {
    told(a).eq(told(b))
}

/// The same for all that are the `same_prompt`, and nothing of what they say.
pub(crate) fn digest(text: &str) -> String {
    crate::auth::crypto::sha256_hex(told(text).collect::<String>().as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE: &str = "T-0412: do it";

    /// A prompt Dispatcher typed is its message (AC-147) and still its own for the gate (§9), once.
    #[test]
    fn ac147_a_prompt_dispatcher_typed_is_told_apart_and_left_for_its_gate() {
        let t = Typed::default();
        let is = |key: &str, prompt: &str| t.has(By::Dispatcher, key, prompt, false);
        t.remember(By::Dispatcher, "k1", LINE);
        assert!(is("k1", "T-0412:  do it") && !is("k2", LINE) && !is("k1", "my own words") && !t.has(By::Boss, "k1", LINE, false));
        assert!(is("k1", LINE), "asking takes nothing");
        assert!(t.has(By::Dispatcher, "k1", LINE, true));
        assert!(!is("k1", LINE), "the gate's once");
    }

    /// The hook says 20,000 characters of a long prompt, its blanks among them.
    #[test]
    fn ac147_a_long_prompt_is_known_as_its_hook_cuts_it() {
        let long = "word and\n   word ".repeat(2_000);
        let said: String = long.chars().take(crate::sent::TEXT).collect();
        assert!(said.len() < long.len() && same_prompt(&long, &said) && digest(&long) == digest(&said));
    }

    /// terminumd's own words stay its own over a restart between their Enter and the prompt's hook; without the file nothing
    /// is known of what was typed before.
    #[test]
    fn ac147_a_terminumd_started_since_knows_what_was_typed() {
        let file = crate::testutil::fresh_dir("typed-restart").join("typed-prompts.json");
        let first = Typed::load(file.clone());
        assert!(!first.known());
        for by in [By::Dispatcher, By::Manager, By::Boss] { first.remember(by, "k1", LINE); }
        first.save();
        let second = Typed::load(file.clone());
        assert!(second.known() && second.awaited("k1", Duration::from_secs(60)));
        assert!([By::Dispatcher, By::Manager, By::Boss].into_iter().all(|by| second.has(by, "k1", LINE, true)));
        assert!(!std::fs::read_to_string(&file).unwrap().contains("do it"), "no word of it stands there");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        second.save();
        assert!(!Typed::load(file).known(), "one that could not be written says nothing");
    }
}
