// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a press says to its agent (`terminum-dispatcher.md` AC-121, AC-122): a first run's words, and a continuation's.

use super::Press;
use crate::dispatcher::press::{again_words, answers_of, facts, with_open, Facts, Way};
use crate::dispatcher::recent::{self, Again};
use crate::dispatcher::runs::How;
use crate::tasks::ops::{self, Task};
use crate::tasks::voice::Voice;

impl Press {
    /// The words a first run's agent hears, from the tasks as they stand: refused when they are not what the human
    /// saw, as an agent may have changed a task meanwhile (AC-121).
    pub(in crate::dispatcher) fn first_words(&self, tx: &rusqlite::Transaction, tasks: &[Task]) -> Result<Facts, String> {
        let mut goes = facts(tx, tasks, self.comment.as_deref().map(str::trim).filter(|c| !c.is_empty()))?;
        // a batch's integration task speaks the project's Prompt with the batch's facts (terminum-integration.md AC-194)
        if self.how == How::Integration {
            goes.integration = crate::integrate::agent::prompt_of(tx, &tasks[0].key)?;
        }
        if self.how == How::Schedule && self.manager.is_none() {
            use crate::dispatcher::fire::{run_now_by, Initiator};
            goes.schedule_initiator = Initiator::of(run_now_by(tx, &tasks[0].key)?.as_deref());
        }
        goes.auto = self.auto;
        goes.supervisor = self.supervisor.is_some();
        goes.voice = Voice::of(self.by());
        if self.prompt_rev.as_ref().is_some_and(|rev| *rev != goes.rev()) {
            return Err("The task's text changed: look at it again.".to_string());
        }
        Ok(goes)
    }
}

/// Prepare a continuation and its exact cutoff in the transaction that keeps the draft.
pub(super) fn continuation(tx: &rusqlite::Transaction, way: &Way, tasks: &[Task], press: &Press, draft: Option<&str>) -> Result<Again, String> {
    if matches!(way, Way::First) {
        return Ok(String::new().into());
    }
    if matches!(way, Way::Anew(_)) {
        return Ok(Again { words: press.first_words(tx, tasks)?.prompt(draft), through: recent::through(tx, tasks)? });
    }
    let asked = matches!(way, Way::Live(r) | Way::Shell(r) | Way::Resume(r) if r.asked);
    let id = &tasks[0].id;
    // Dispatcher goes on after a prerequisite wait in fixed words with the task IDs alone (AC-210).
    if !press.after.is_empty() {
        return Ok((with_open(crate::dispatcher::after::go_on(id, &press.after), tasks) + &recent::chosen(tx, tasks)?).into());
    }
    if !press.how.automatic() && press.manager.is_none() {
        let saved = recent::saved(tx, tasks, &press.kept_comments, asked)?;
        let words = saved.words(id, &ops::user_name(tx, press.by())?, draft)?;
        return Ok(Again { words: with_open(words, tasks), through: recent::through(tx, tasks)? });
    }
    let mut answers = if asked { answers_of(tx, tasks)? } else { None };
    if let (Some(a), Some(c), true) = (&mut answers, draft, press.manager.is_some()) {
        a.push(c.to_string());
    }
    // A later red round goes on in the integration task's own words (terminum-integration.md AC-194).
    if press.how == How::Integration && let Some(words) = crate::integrate::agent::red_again(tx, &tasks[0].key, &crate::config::tm_home(), answers.as_deref())? {
        return Ok(words.into());
    }
    let words = with_open(again_words(id, &ops::user_name(tx, press.by())?, draft, answers.as_deref(), Voice::of(press.by())), tasks);
    Ok((words + &recent::chosen(tx, tasks)?).into())
}
