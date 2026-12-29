// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's send_to_session (`terminum-boss.md` AC-322): its text into another agent session of its project, one the
//! human opened included, under terminumd's first line, through the typing gate. What the session cannot take now is
//! kept (boss/kept.rs); what it never takes is refused here, and nothing is kept.

use rusqlite::Transaction;
use serde_json::Value;

use super::{arg, bossasked, supervisor, Actor};
use crate::app::Shared;
use crate::boss::kept::{self, Facts, Kept};
use crate::boss::{typing, HANDS_OFF};
use crate::dispatcher::{front, runs, takes_only_its_prompt, Missed};
use crate::tasks::api::store;
use crate::tasks::ops;

/// The characters a text holds.
pub(crate) const MOST: usize = 2000;
pub(super) const OWNERS: &str = "This question is the owner's: prepare it with add_comment.";

/// How the answer of a text that waits begins.
pub(super) const KEPT: &str = "Kept: ";

/// The words of a call, as they may be typed.
fn words(args: &Value) -> Result<String, String> {
    if !args["enter"].is_null() {
        return Err("enter is no argument of yours: a text goes with Enter, once.".into());
    }
    let text = arg(args, "text")?.trim_end_matches(['\n', '\r']);
    let long = text.chars().count();
    if long > MOST {
        return Err(format!("Not typed: the text is {long} characters: at most {MOST}."));
    }
    if text.split(['\n', '\t']).any(crate::termtext::has_control) {
        return Err("Not typed: the text has control or invisible characters.".into());
    }
    Ok(text.to_string())
}

/// The session `args` names, by what the store says of it: its pane, its open tasks and the run that holds it. Refused
/// where it never takes a word of the Boss's.
fn to(tx: &Transaction, project: &str, args: &Value) -> Result<(String, Vec<String>, Option<runs::Run>), String> {
    let asked = bossasked::asked(tx, project, args)?;
    if asked.seat {
        return Err(HANDS_OFF.into());
    }
    let (name, key) = (asked.name, asked.session.key);
    if !asked.session.open {
        return Err(format!("Not typed: {name} is closed."));
    }
    let (tasks, run) = kept::work(tx, &key)?;
    let its_own = match &run { Some(run) => takes_only_its_prompt(tx, &run.id)?, None => false };
    if its_own || supervisor::marked(tx, &key)?.is_some() {
        return Err(format!("Not typed: {name} is a Supervisor's session or an integration task's: those take no words but their own prompt's."));
    }
    if kept::owners(tx, &tasks)? {
        return Err(OWNERS.into());
    }
    Ok((key, tasks, run))
}

/// `row`: the call's row of the journal, whose end is written with the typing where the text goes at once.
pub(super) async fn send(app: &Shared, actor: &Actor, args: &Value, why: &str, row: i64) -> Result<String, String> {
    let (text, name) = (words(args)?, arg(args, "session")?.to_string());
    let (project, given) = (actor.project.clone(), args.clone());
    let (key, tasks, run) = store(app, move |tx| to(tx, &project, &given)).await?;
    let no_agent = format!("Not typed: no coding agent is in front in {name}; in a shell the text would be a command.");
    let at = match front(app, &key).await {
        Ok(at) => at,
        Err(Missed::NoAgent) => return Err(no_agent),
        Err(Missed::NotNow(why) | Missed::CalledOff(why) | Missed::NoEnter(why)) => return Err(format!("Not typed: {why}.")),
    };
    // a kept text is typed into the conversation it was sent to, and into no other
    let conversation = at.conversation.clone().ok_or_else(|| format!("Not typed: which conversation {name} holds is not known until its agent's next turn."))?;
    let facts = Facts { conversation, turn: at.turn.clone(), asks: at.asks, tasks, run: run.map(|r| r.id) };
    let title = crate::page::sent::title_of(app, &key);
    let text = Kept { key, project: actor.project.clone(), title: if title.is_empty() { name.clone() } else { title }, text, reason: why.to_string(), facts, at: ops::now(), ..Kept::default() };
    let (tried, replaced) = typing::send(app, text, row, at).await?;
    let instead = if replaced { " It takes the place of the text kept there before, which is not typed." } else { "" };
    match tried {
        typing::Tried::NoAgent => Err(no_agent),
        typing::Tried::Ended(why) => Err(format!("Not typed: {why}.")),
        typing::Tried::NoEnter(why) => Err(format!("Not sent: {why}.")),
        typing::Tried::Went => Ok(format!("Typed into {name}.{instead} get_history shows what it does with it.")),
        typing::Tried::Waits(why) => Ok(format!("{KEPT}{name} cannot take it now ({why}). It is typed once when it can, within 24 hours.{instead}")),
    }
}
