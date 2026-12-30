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
        let place = place_of(r);
        if place.conversation.is_none() {
            // no conversation to mark: the run itself is the Boss's work from here on
            tx.execute("UPDATE runs SET led = 1 WHERE id = ?1", [&r.id]).map_err(sql)?;
        }
        led::told(tx, &r.project, place, None, now_ms())
    }

    /// Run `run` begins with its words, or took them: the Boss's answer by a rule is given (AC-326).
    pub(in crate::dispatcher) fn gave(&self, tx: &Transaction, run: &str) -> Result<(), String> {
        self.by_rule.as_ref().map_or(Ok(()), |answer| answers::given(tx, answer, run))
    }

    /// Whether it may go against an answer of the Boss's (AC-326): a human's own, new.
    fn overrules(&self) -> bool {
        self.a_humans() && !self.waited && !self.reply
    }

    /// Its words are kept on `tasks`: an answer of the Boss's to one of them is reversed.
    pub(super) fn answers(&self, tx: &Transaction, tasks: &[Task], words: &str) -> Result<(), String> {
        if !self.overrules() { return Ok(()) }
        tasks.iter().try_for_each(|t| answers::commented(tx, &t.key, words, ops::now()))
    }

    /// It starts, or waits for its slot: so is the answer one of `tasks` was finished by.
    pub(in crate::dispatcher) fn reopens(&self, tx: &Transaction, tasks: &[Task]) -> Result<(), String> {
        if !self.overrules() { return Ok(()) }
        tasks.iter().filter(|t| t.status == "DONE").try_for_each(|t| answers::reopened(tx, &t.key, ops::now()))
    }

    /// Its words went into the conversation of `r`: a human's are the last word there.
    pub(in crate::dispatcher) fn went_into(&self, tx: &Transaction, r: &Run) -> Result<(), String> {
        if self.a_humans() { led::prompted(tx, place_of(r), now_ms()) } else { Ok(()) }
    }

    /// The conversation of `r` goes on by it in a new start, which takes its words once it stands.
    pub(in crate::dispatcher) fn starts_in(&self, tx: &Transaction, r: &Run) -> Result<(), String> {
        if self.a_humans() { led::lifted(tx, place_of(r), now_ms()) } else { Ok(()) }
    }
}

fn place_of(r: &Run) -> Place<'_> {
    Place { conversation: r.agent_session.as_deref(), pane: r.pane_key.as_deref() }
}
