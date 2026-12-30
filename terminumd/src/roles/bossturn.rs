// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! On whose word a call of the Boss's runs (`terminum-boss.md` AC-333): its own, the owner's in the turn his Enter began
//! (boss/turns.rs), or his Confirm of a card that holds the exact call (bossact.rs, boss/acts.rs). What waits for which, and what runs
//! on none.

use rusqlite::Transaction;
use serde_json::Value;

use super::boss::{ALONE, OWN};
use super::tasks::agent_named;
use super::{arg, bossasked, reads, sessions, supervisor, Actor};
use crate::app::Shared;
use crate::boss::seat;
use crate::boss::turns::Whose;
use crate::tasks::api::store;

const NOT_HIS_TURN: &str = "Not run: this turn is not the owner's. Put it on a card: ask_owner {act}.";
const ONLY_READS: &str = "Not run: this turn is not the owner's, and a card holds no call that only reads.";
const NOT_HIS_PAGE: &str = "Not the owner's turn: type in terminum's page for a manager's tools.";
const NEEDS_CONFIRM: &str = "Not run: an agent's command and its spend limits need the owner's Confirm in every turn. Put it on a card: ask_owner {act}.";
const HOLDS_THE_SEAT: &str = "That agent holds your own seat: only the owner changes or deletes it, on terminum's page.";
/// What an agent's change needs a Confirm for, in any turn: the command runs in the owner's login shell.
const CONFIRMED: [&str; 3] = ["command", "week_limit", "month_limit"];

/// On whose word a call runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Word {
    /// the Boss's own, in a turn that terminumd began or is not sure of
    Own,
    /// the Boss's own, in a turn of a human's words that did not come from a signed-in page
    Outside,
    /// the owner's, in his turn
    Turn,
    /// the owner's, by his Confirm of this very call
    Confirm,
}

impl From<Whose> for Word {
    fn from(whose: Whose) -> Word {
        match whose { Whose::Owner => Word::Turn, Whose::Outside => Word::Outside, Whose::Terminumd => Word::Own }
    }
}

impl Word {
    /// As the journal's row keeps it; none: not the owner's.
    pub(crate) fn owners(self) -> Option<&'static str> {
        match self { Word::Turn => Some("turn"), Word::Confirm => Some("confirm"), Word::Own | Word::Outside => None }
    }
}

/// Whether a call of `tool` runs at the owner's Confirm alone.
fn confirmed(tool: &str, args: &Value) -> bool {
    tool == "create_agent" || tool == "update_agent" && CONFIRMED.iter().any(|name| !args[name].is_null())
}

/// Whether a call of `tool` waits for the owner's turn or his Confirm: a manager's that is not among the Boss's own, and an
/// archive.
pub(crate) fn waits(tool: &str, args: &Value) -> bool {
    !(OWN.contains(&tool) || ALONE.contains(&tool)) || tool == "update_task" && !args["archive"].is_null()
}

/// Whether a call may run on `word`, by its words alone.
pub(super) fn may(word: Word, tool: &str, args: &Value) -> Result<(), String> {
    match word {
        Word::Confirm => Ok(()),
        _ if confirmed(tool, args) => Err(NEEDS_CONFIRM.into()),
        Word::Own if waits(tool, args) => Err(if reads(tool) { ONLY_READS } else { NOT_HIS_TURN }.into()),
        Word::Outside if waits(tool, args) => Err(NOT_HIS_PAGE.into()),
        _ => Ok(()),
    }
}

/// What no word lets a call do: the agent that holds the seat, the seat and a Supervisor's session stay as they are.
pub(super) fn never(tx: &Transaction, project: &str, tool: &str, args: &Value) -> Result<(), String> {
    if tool == "close_session" {
        let asked = bossasked::asked(tx, project, args)?;
        return match supervisor::marked(tx, &asked.session.key)? {
            _ if asked.seat => Err(crate::boss::HANDS_OFF.into()),
            Some(_) => Err("That session is a Supervisor's: only the owner closes it, on terminum's page.".into()),
            None => Ok(()),
        };
    }
    if !["update_agent", "delete_agent"].contains(&tool) {
        return Ok(());
    }
    let named = agent_named(tx, project, arg(args, "agent")?)?.id;
    let chosen = seat::of(tx, project)?.and_then(|s| s.agent);
    let holds = seat::agent_of(tx, project, chosen.as_deref())?.map(|a| a.id);
    if [chosen, holds].contains(&Some(named)) { Err(HOLDS_THE_SEAT.into()) } else { Ok(()) }
}

/// close_session as the Boss has it: any session of its project that `never` lets go, one the human opened too, named as
/// it reads them.
pub(super) async fn close(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let (project, given) = (actor.project.clone(), args.clone());
    let key = store(app, move |tx| Ok(bossasked::asked(tx, &project, &given)?.session.key)).await?;
    sessions::close(app, actor, &serde_json::json!({"session": key}), true).await
}

#[cfg(test)]
#[path = "bossturn_tests.rs"]
mod tests;
