// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a press leaves in the session it goes on in (`terminum-boss.md` AC-327): the Boss's, or one of a session that took
//! its words, makes that session's work the Boss's; a human's own is the human's word there again.

use rusqlite::Transaction;

use super::Press;
use crate::boss::answers::{self, Answer};
use crate::boss::led::{self, Place};
use crate::dispatcher::runs::Run;
use crate::inputs::now_ms;
use crate::tasks::ops::{self, sql, Task};
use crate::tasks::voice::Voice;

/// What an agent's run_task asks of its press beside the task, its agent and its words.
#[derive(Default)]
pub(crate) struct Asked {
    pub fresh: bool,
    pub queue: bool,
    pub reopen: bool,
    /// its session took a Boss's words (AC-327)
    pub led: bool,
    /// the Boss's answer to a question of the owner's (AC-326)
    pub by_rule: Option<Answer>,
}

impl Press {
    /// Whether a human pressed it: not Dispatcher going on by itself, nor another agent.
    pub(super) fn a_humans(&self) -> bool {
        self.manager.is_none() && self.supervisor.is_none() && !self.auto && !self.how.automatic() && self.after.is_empty() && !self.resumes
    }

    /// Its words are about to go into the conversation of `r`.
    pub(in crate::dispatcher) fn goes_into(&self, tx: &Transaction, r: &Run) -> Result<(), String> {
        if !self.led && Voice::of(self.by()) != Voice::Boss {
            return Ok(());
        }
        let place = Place { conversation: r.agent_session.as_deref(), pane: r.pane_key.as_deref() };
        if place.conversation.is_none() {
            // no conversation to mark: the run itself is the Boss's work from here on
            tx.execute("UPDATE runs SET led = 1 WHERE id = ?1", [&r.id]).map_err(sql)?;
        }
        led::told(tx, &r.project, place, None, now_ms())
    }

    /// Run `run` begins with its words, or took them: the Boss's answer by a rule is given (AC-326).
    pub(in crate::dispatcher) fn gave(&self, tx: &Transaction, run: &str) -> Result<(), String> {
        self.by_rule.as_ref().map_or(Ok(()), |answer| answers::given(tx, answer, Some(run), Place::default()))
    }

    /// A human's press on `tasks`, with or without words: an answer of the Boss's it goes against is reversed (AC-326).
    pub(super) fn overrules(&self, tx: &Transaction, tasks: &[Task], said: Option<&str>) -> Result<(), String> {
        if !self.a_humans() || self.waited {
            return Ok(());
        }
        for t in tasks {
            match said {
                _ if t.status == "DONE" => answers::reopened(tx, &t.key, ops::now())?,
                Some(words) => answers::commented(tx, &t.key, words, ops::now())?,
                None => {}
            }
        }
        Ok(())
    }

    /// Its words went into the conversation of `r`, or `r` goes on by it: a human's are the last word there.
    pub(in crate::dispatcher) fn went_into(&self, tx: &Transaction, r: &Run) -> Result<(), String> {
        if !self.a_humans() {
            return Ok(());
        }
        led::prompted(tx, Place { conversation: r.agent_session.as_deref(), pane: r.pane_key.as_deref() }, now_ms())
    }
}
