// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's send_to_session (`terminum-boss.md` AC-322): its text into another agent session of its project, one the
//! human opened included, under terminumd's first line, through the typing gate. What the session cannot take now is
//! kept (boss/kept.rs); what it never takes is refused here, and nothing is kept.

use rusqlite::Transaction;
use serde_json::Value;

use super::{arg, bossasked, supervisor, Actor};
use crate::app::Shared;
use crate::boss::answers::Answer;
use crate::boss::kept::{self, Facts, Kept};
use crate::boss::{lives, typing, HANDS_OFF};
use crate::dispatcher::{front, has_stray, runs, takes_only_its_prompt, Front, Missed};
use crate::tasks::api::store;
use crate::tasks::ops;

/// The characters a text holds.
pub(crate) const MOST: usize = 2000;
/// How the answer of a text that waits begins.
pub(super) const KEPT: &str = "Kept: ";

/// The words of a call, as they may be typed.
fn words(args: &Value) -> Result<String, String> {
    if !args["enter"].is_null() {
        return Err("enter is no argument of yours: a text goes with Enter, once.".into());
    }
    arg(args, "text")?;
    let text = args["text"].as_str().unwrap_or("").trim_end_matches(['\n', '\r']);
    let long = text.chars().count();
    if long > MOST {
        return Err(format!("Not typed: the text is {long} characters: at most {MOST}."));
    }
    if has_stray(text) {
        return Err("Not typed: the text has control or invisible characters.".into());
    }
    Ok(text.to_string())
}

/// The session `args` names, by what the store says of it: its pane, the conversation where it is named by one (c41), its
/// open tasks and the run that holds it. Refused where it never takes a word of the Boss's.
struct To {
    key: String,
    conversation: Option<String>,
    tasks: Vec<String>,
    run: Option<runs::Run>,
    stay: Option<i64>,
    seen: i64,
}

fn never(name: &str) -> String {
    format!("Not typed: {name} is a Supervisor's session or an integration task's: those take no words but their own prompt's.")
}

fn to(tx: &Transaction, project: &str, args: &Value) -> Result<To, String> {
    let asked = bossasked::asked(tx, project, args)?;
    if asked.seat {
        return Err(HANDS_OFF.into());
    }
    let (name, key) = (asked.name, asked.session.key);
    if !asked.session.open {
        return Err(format!("Not typed: {name} is closed."));
    }
    let (tasks, run) = kept::work(tx, &key)?;
    let mut its_own = match &run { Some(run) => takes_only_its_prompt(tx, &run.id)?, None => false };
    for task in &tasks {
        its_own |= crate::integrate::store::decides(tx, task)?;
    }
    if its_own || supervisor::marked(tx, &key)?.is_some() {
        return Err(never(&name));
    }
    let conversation = name.strip_prefix('c').and_then(|n| n.parse::<i64>().ok())
        .map(|n| tx.query_row("SELECT session FROM conversations WHERE id = ?1", [n], |r| r.get(0)).map_err(ops::sql)).transpose()?;
    Ok(To { stay: lives::stay(tx, &key)?, seen: kept::seen(tx)?, key, conversation, tasks, run })
}

/// What the pane adds to it: the mark of a run that let it go, and what its tasks and its conversation ask or were told by
/// the owner (AC-326).
pub(super) fn takes(tx: &Transaction, name: &str, run: &str, text: &Kept) -> Result<(), String> {
    if !run.is_empty() && takes_only_its_prompt(tx, run)? {
        return Err(never(name));
    }
    kept::may(tx, text)
}

/// `text` for the session `args` names, as that stands now, and the agent in front of it: nothing of it is typed or kept
/// yet. `typing::still` is held.
pub(super) async fn found(app: &Shared, actor: &Actor, args: &Value, text: Kept) -> Result<(Kept, Front), String> {
    let name = arg(args, "session")?.to_string();
    let (project, given) = (actor.project.clone(), args.clone());
    let To { key, conversation: named, tasks, run, stay, seen } = store(app, move |tx| to(tx, &project, &given)).await?;
    let at = match front(app, &key).await {
        Ok(at) => at,
        Err(Missed::NoAgent) => return Err(format!("Not typed: no coding agent is in front in {name}; in a shell the text would be a command.")),
        Err(Missed::NotNow(why) | Missed::CalledOff(why) | Missed::NoEnter(why)) => return Err(format!("Not typed: {why}.")),
    };
    // a kept text is typed into the conversation it was sent to, and into no other
    let conversation = at.conversation.clone().ok_or_else(|| format!("Not typed: which conversation {name} holds is not known until its agent's next turn."))?;
    if named.is_some_and(|named| named != conversation) {
        return Err(format!("Not typed: {name} is not the conversation its session holds now: name the session as list_sessions does."));
    }
    let facts = Facts { conversation, turn: at.turn.clone(), asks: at.asks && !at.beside, tasks, run: run.map(|r| r.id), stay, seen };
    let title = crate::page::sent::title_of(app, &key);
    Ok((Kept { key, project: actor.project.clone(), title: if title.is_empty() { name } else { title }, facts, at: ops::now(), ..text }, at))
}

/// `row`: the call's row of the journal, whose end is written with the typing where the text goes at once.
pub(super) async fn send(app: &Shared, actor: &Actor, args: &Value, answer: Option<Answer>, why: &str, row: i64) -> Result<String, String> {
    let (text, name) = (words(args)?, arg(args, "session")?.to_string());
    let held = typing::still(app).await;
    let (text, at) = found(app, actor, args, Kept { text, reason: why.to_string(), answer, ..Kept::default() }).await?;
    let (of, judged) = (name.clone(), text.clone());
    store(app, move |tx| takes(tx, &of, &at.run, &judged)).await?;
    let (tried, replaced) = typing::send(app, text, row, &held).await?;
    let instead = if replaced { " It takes the place of the text kept there before, which is not typed." } else { "" };
    match tried {
        typing::Tried::Ended(why) => Err(format!("Not typed: {why}.")),
        typing::Tried::NoEnter(why) => Err(format!("Not sent: {why}.")),
        typing::Tried::Went => Ok(format!("Typed into {name}.{instead} get_history shows what it does with it.")),
        typing::Tried::Waits(why) => Ok(format!("{KEPT}{name} cannot take it now ({why}). It is typed once when it can, within 24 hours.{instead}")),
    }
}
