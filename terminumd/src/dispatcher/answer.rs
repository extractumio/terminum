// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Answering a task its agent asked on (`terminum-dispatcher.md` AC-285): Answer, Continue with Recommended,
//! one of its recorded options (`terminum-supervisor.md` AC-230), Accept and close on a finished result to check, Close
//! (archive: not wanted), whoever started its session and whether it lives. Each press that goes is kept in the
//! task's history.

use std::future::Future;

use axum::extract::{Path, State};
use axum::response::Response;
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::gate;
use super::places::linked_panes;
use super::{runs, store, waits};
use crate::app::Shared;
use crate::supervisor::design_gates;
use crate::tasks::api::{answer, told};
use crate::tasks::ops;
use crate::tasks::store::HUMAN;
use crate::tasks::{choices, comments};
use crate::tmux::PaneState;

#[path = "answer_kept.rs"]
pub(crate) mod kept;
#[path = "answer_later.rs"]
pub(super) mod later;
#[path = "answer_type.rs"]
mod typing;
pub(in crate::dispatcher) use typing::AT_WORK;
use typing::{Theirs, Tried, NOT_READ, UNREAD};

/// What a transaction that only tries a press's writes answers, so the store rolls them back.
const TRIED: &str = "tried";
/// Continue with Recommended's comment, the human's answer as RUN carries it (AC-122).
pub(crate) const RECOMMENDED: &str = "Go ahead with the recommended answer(s).";
/// Close and Accept and close are refused while a run holds the task.
const HELD: &str = "Its run holds it: give up on the run first.";
/// One at a time on a task: a press, Cancel, and the walk's try of its kept answer (`later.rs`).
const BUSY: &str = "It is being answered or run now: try again in a moment.";

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub(super) enum Choice {
    Answer,
    Recommended,
    Option,
    Archive,
    Accept,
    Remind,
}

impl Choice {
    fn said(self, who: &str) -> String {
        match self {
            Choice::Answer => format!("{who} answered"),
            Choice::Recommended => format!("{who} chose Continue with Recommended"),
            Choice::Option => format!("{who} chose an option"),
            Choice::Archive => format!("{who} closed it: not wanted"),
            Choice::Remind => format!("{who} kept a reminder"),
            Choice::Accept => format!("{who} accepted the result and closed it"),
        }
    }

    /// The fixed words typed into a live session the human opened: the task's ID, never the human's text (CLAUDE.md §2).
    fn typed(self, id: &str) -> String {
        match self {
            Choice::Recommended => format!("{id}: the human chose your recommended answers. Go on with the task with them."),
            Choice::Option => format!("{id}: the human chose from your options on the board. Read the choice by execute_tool(\"get_task\", {{id}}) and go on with the task with it."),
            _ => format!("{id}: the human answered your questions on the board. Read the answer by execute_tool(\"get_task\", {{id}}) and go on with the task, taking it into account."),
        }
    }

    /// The fixed words of an answer kept and typed later (`later.rs`): it is not fresh, and the human may have
    /// said more in the session since.
    fn later(id: &str) -> String {
        format!("{id}: the human answered your questions on the board earlier, while this session could not take it. Read the answer by execute_tool(\"get_task\", {{id}}) and go on with the task with it; what the human told you here since then goes first.")
    }
}

/// The question a press answers and how, as the page sends it; RUN carries it when the answer goes as a RUN (api.rs).
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub(super) struct Answered {
    choice: Choice,
    question: String,
    /// The option pressed, with `Choice::Option` alone, on a question of one decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    option: Option<String>,
    /// An option for each of its questions, in order, with `Choice::Option` alone, on a question of several (AC-230).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    options: Option<Vec<String>>,
}

impl Answered {
    /// The options this press records as the human's choice, one per decision: the ones pressed, or Continue with
    /// Recommended's recommended ones on a question with recorded options (AC-230).
    fn picks(&self, tx: &rusqlite::Transaction) -> Result<Option<Vec<String>>, String> {
        match self.choice {
            Choice::Option => Ok(self.option.clone().map(|o| vec![o]).or_else(|| self.options.clone())),
            Choice::Recommended => choices::recommended(tx, &self.question),
            _ => Ok(None),
        }
    }

    /// The human's answer as RUN carries it (AC-122): Answer's text, or the fixed words of the other presses.
    fn words(&self, text: String) -> String {
        match (self.choice, &self.option, &self.options) {
            (Choice::Recommended, ..) => RECOMMENDED.to_string(),
            (Choice::Option, Some(option), _) => format!("Go ahead with option {option}."),
            (Choice::Option, _, Some(options)) => format!("Go ahead with options: {}.", choices::listed(options)),
            _ => text,
        }
    }
}

/// Where a press goes, as the store read it: the Supervisor's own card, recorded (its choice's event when new); a
/// live session the human opened; else on as RUN.
enum Found {
    Recorded(Option<String>),
    Theirs(Box<Theirs>),
    Run,
}

/// A press as the page sends it; a kept answer holds it whole (`kept.rs`).
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
struct Press {
    #[serde(flatten)]
    answered: Answered,
    #[serde(default)]
    text: String,
    #[serde(default)]
    files: Vec<String>,
}

impl Press {
    /// The human's answer in words, as its comment keeps it.
    fn words(&self) -> String {
        self.answered.words(self.text.clone())
    }
}

pub(super) fn routes() -> Router<Shared> {
    Router::new().route("/api/tasks/{id}/answer", post(press).delete(later::cancel))
}

async fn press(State(app): State<Shared>, Path(id): Path<String>, Json(body): Json<Press>) -> Response {
    let done = pressed(&app, &id, body).await;
    if done.is_ok() {
        told(&app, &id);
    }
    answer(done)
}

/// The one press, Cancel or kept answer's try at a time on the task of store key `key`, as a RUN of it: held while
/// it lasts, none while another is under way.
fn turn(app: &Shared, key: &str) -> Option<super::Held> {
    super::Held::take(app, |d| &d.pressing, &format!("task:{key}"))
}

/// `turn` for a key pressed on task `id`: refused while another is under way.
async fn hold(app: &Shared, id: &str) -> Result<super::Held, String> {
    let wanted = id.to_string();
    let key = store(app, move |tx| ops::key_of(tx, &wanted)).await?;
    turn(app, &key).ok_or_else(|| BUSY.to_string())
}

/// The history's line of a press that went: its choice, the question, the column it left, how it went.
fn keep(tx: &rusqlite::Transaction, id: &str, a: &Answered, way: &str) -> Result<(), String> {
    let key = ops::key_of(tx, id)?;
    let mut data = json!(a);
    data["from"] = json!(if a.choice == Choice::Remind { "FAILED" } else { "WAIT FOR HUMAN" });
    data["way"] = json!(way);
    let who = ops::user_name(tx, HUMAN)?;
    let said = if a.options.is_some() { format!("{who} chose options") } else { a.choice.said(&who) };
    ops::log(tx, &key, HUMAN, "answer", &said, Some(&data), ops::now()).map(drop)
}

/// A RUN pressed for an answer (api.rs): refused on a question no longer waiting; once it went or waits for room,
/// kept in the history, with Continue with Recommended's option.
pub(super) async fn going(app: &Shared, id: &str, answered: Option<Answered>, run: impl Future<Output = Result<Value, String>>) -> Result<Value, String> {
    let Some(a) = answered else { return run.await };
    tried(app, id, &a).await?;
    let done = run.await?;
    if done["full"].is_null() {
        let chosen = went_anyway(app, id, a, "run").await?;
        if let Some(event) = chosen { choices::announce(app, id, &event); }
    }
    Ok(done)
}

/// Where the answer goes: Close (archive) and Accept and close here; an option on the Supervisor's own decision card,
/// recorded here; a live session the human opened, typed; else the page goes on with RUN, its comment the answer
/// (`{run, comment}`), and RUN keeps what it went with (`going`).
async fn pressed(app: &Shared, id: &str, body: Press) -> Result<Value, String> {
    let _held = hold(app, id).await?;
    let Press { answered: a, text, files } = body;
    let text = text.trim().to_string();
    if gate::has_stray(&text) {
        return Err("The answer has control or invisible characters.".to_string());
    }
    if a.choice == Choice::Answer && text.is_empty() {
        return Err("Write the answer first.".to_string());
    }
    let given = usize::from(a.option.is_some()) + usize::from(a.options.is_some());
    if given > 1 || (a.choice == Choice::Option) != (given == 1) {
        return Err("An option goes with the option's press alone.".to_string());
    }
    let (wanted, q) = (id.to_string(), a.question.clone());
    match a.choice {
        Choice::Remind => return store(app, move |tx| {
            let task = ops::get(tx, &wanted)?;
            let original = crate::tasks::reminders::original(tx, &task, &q)?;
            keep(tx, &wanted, &a, "remind")?;
            crate::tasks::reminders::restore(tx, &task, &original)?;
            Ok(json!({"reminded": true}))
        }).await,
        Choice::Archive => return store(app, move |tx| archive(tx, &wanted, &a, &text, &files)).await,
        Choice::Accept => return store(app, move |tx| accept(tx, &wanted, &a, &text, &files)).await,
        _ => {}
    }
    let (mut pressed, said, attached) = (a.clone(), text.clone(), files.clone());
    let found = store(app, move |tx| {
        let t = ops::get(tx, &wanted)?;
        choices::still_waits(tx, &t, &q)?;
        if choices::closes(tx, &q)? {
            return Err(crate::tasks::reminders::CHECK.into());
        }
        if kept::has(tx, &t.key)? {
            return Err(kept::ALREADY.to_string());
        }
        // words on a design's sign-off ask for changes: silence and doubt approve nothing (terminum-supervisor.md AC-251)
        if pressed.choice == Choice::Answer && design_gates::asks_sign_off(tx, &t.key, &q)? {
            comments::keep_human_comment(tx, &t.id, &said, &attached, ops::now())?;
            (pressed.choice, pressed.option) = (Choice::Option, Some(design_gates::ASKS_CHANGES.to_string()));
        }
        // the Supervisor's own card: asked by it on a task no agent ever ran or held, so no agent goes on with it; the
        // owner's option is recorded for the Supervisor to act on (terminum-supervisor.md AC-230)
        if runs::last_of(tx, &t.key)?.is_none() && t.session.is_none() && pressed.picks(tx)?.is_some()
            && choices::asker(tx, &q)? == Some(crate::roles::supervisor::user(&t.project)) {
            return went(tx, &wanted, &pressed, "recorded").map(Found::Recorded);
        }
        Ok(typing::theirs(tx, t, &q)?.map_or(Found::Run, |theirs| Found::Theirs(Box::new(theirs))))
    }).await?;
    let press = Press { answered: a.clone(), text, files };
    let theirs = match found {
        Found::Recorded(chosen) => {
            if let Some(event) = chosen { choices::announce(app, id, &event); }
            return Ok(json!({"recorded": true}));
        }
        Found::Theirs(theirs) => theirs,
        Found::Run => return on_as_run(app, id, &a, press.words()).await,
    };
    match linked_panes(app, id, &[]).await(&theirs.key) {
        PaneState::Open => typed(app, *theirs, press).await,
        // a host whose link is down comes back; the user's own server not attached may never
        PaneState::Unread => keep_for_later(app, &theirs, press, UNREAD.to_string()).await,
        PaneState::Unwatched => Err(NOT_READ.to_string()),
        PaneState::Closed => on_as_run(app, id, &a, press.words()).await,
    }
}

/// The page goes on with RUN, its comment `words`; a choice refused refuses the press before RUN's window opens.
async fn on_as_run(app: &Shared, id: &str, a: &Answered, words: String) -> Result<Value, String> {
    tried(app, id, a).await?;
    Ok(json!({"run": true, "comment": words}))
}

/// A press that went: an option's, or Continue with Recommended's on a question with recorded options, carries its
/// option as the human's choice (terminum-supervisor.md AC-230), kept with the press's history line; the choice's
/// event when new.
fn went(tx: &rusqlite::Transaction, id: &str, a: &Answered, way: &str) -> Result<Option<String>, String> {
    let chosen = choose(tx, &ops::get(tx, id)?, a)?;
    keep(tx, id, a, way)?;
    Ok(chosen)
}

/// The press's option recorded as the human's choice, if it carries one: the choice's event when new.
fn choose(tx: &rusqlite::Transaction, t: &ops::Task, a: &Answered) -> Result<Option<String>, String> {
    let Some(picks) = a.picks(tx)? else { return Ok(None) };
    let (event, new) = choices::record(tx, t, &a.question, &picks, ops::now())?;
    Ok(new.then_some(event))
}

/// The question still waits, and the press's option would be recorded: tried, then rolled back, so a choice refused
/// refuses the press before anything goes.
async fn tried(app: &Shared, id: &str, a: &Answered) -> Result<(), String> {
    let (wanted, a) = (id.to_string(), a.clone());
    match store(app, move |tx| {
        let t = ops::get(tx, &wanted)?;
        choices::still_waits(tx, &t, &a.question)?;
        choose(tx, &t, &a)?;
        Err::<(), _>(TRIED.to_string())
    }).await {
        Err(e) if e == TRIED => Ok(()),
        done => done,
    }
}

/// `went` once the answer went: a choice refused meanwhile (tried before it went) keeps the press's line without it,
/// the reason in terminumd's log, as the agent already goes on.
async fn went_anyway(app: &Shared, id: &str, a: Answered, way: &'static str) -> Result<Option<String>, String> {
    let (wanted, tried) = (id.to_string(), a.clone());
    match store(app, move |tx| went(tx, &wanted, &tried, way)).await {
        Ok(chosen) => Ok(chosen),
        Err(why) => {
            tracing::warn!(event = "answer.choice", task = %id, error = %why);
            let wanted = id.to_string();
            store(app, move |tx| keep(tx, &wanted, &a, way)).await.map(|()| None)
        }
    }
}

/// The task `id` its question `a` still waits on, no run holding it: Close and Accept and close may end it.
fn free(tx: &rusqlite::Transaction, id: &str, a: &Answered) -> Result<ops::Task, String> {
    let t = ops::get(tx, id)?;
    choices::still_waits(tx, &t, &a.question)?;
    if runs::holding(tx, &t.key)?.is_some() {
        return Err(HELD.to_string());
    }
    Ok(t)
}

/// Close's and Accept and close's writes before their move: a RUN waiting for room called off, what is written kept
/// as the human's comment, the press kept as `way`.
fn close_out(tx: &rusqlite::Transaction, t: &ops::Task, a: &Answered, way: &str, text: &str, attached: &[String]) -> Result<(), String> {
    if waits::of_task(tx, &t.key)?.is_some() {
        waits::take_out(tx, &t.id)?;
    }
    later::closed(tx, t)?;
    if !text.is_empty() {
        comments::keep_human_comment(tx, &t.id, text, attached, ops::now())?;
    }
    keep(tx, &t.id, a, way)
}

/// Accept and close: the agent asked the human to check its finished result (ask_human's closes), and the human
/// accepts it: the task is DONE as its agent's finish_task leaves it, no agent run; refused as finish_task is while
/// its batch or its subtasks are open.
fn accept(tx: &rusqlite::Transaction, id: &str, a: &Answered, text: &str, attached: &[String]) -> Result<Value, String> {
    let t = free(tx, id, a)?;
    if !choices::closes(tx, &a.question)? {
        return Err("Its agent did not ask to check a finished result: answer it, or close it as not wanted.".to_string());
    }
    if let Some(why) = crate::integrate::agent::finish_refused(tx, &t.key)? {
        return Err(why);
    }
    let open = runs::subtasks_open(tx, &t.key)?;
    if !open.is_empty() {
        return Err(format!("Its subtasks are not DONE: {}. Finish them before accepting this result.", open.join(", ")));
    }
    close_out(tx, &t, a, "accept", text, attached)?;
    ops::move_marked(tx, HUMAN, &t.id, "DONE", Some(("accepted", "the human accepted the result")), ops::now())?;
    runs::finished(tx, &t.key)?;
    Ok(json!({"done": true}))
}

/// What a task closed as not wanted says of its failure (terminum-kanban.md AC-296).
const NOT_WANTED: &str = "A human closed it as not wanted.";

/// Close: not wanted. What is written stays as the human's comment, the task fails and leaves the board, a RUN
/// waiting for room is called off; refused while a run holds it.
fn archive(tx: &rusqlite::Transaction, id: &str, a: &Answered, text: &str, attached: &[String]) -> Result<Value, String> {
    let t = free(tx, id, a)?;
    close_out(tx, &t, a, "archive", text, attached)?;
    let now = ops::now();
    crate::tasks::failure::fail(tx, HUMAN, &t.id, super::Cause::NotWanted, NOT_WANTED, now)?;
    ops::archive(tx, HUMAN, &t.id, true, now)?;
    Ok(json!({"archived": true}))
}

/// The answer into a live session the human opened (`answer_type.rs`): typed now, or, where the session cannot take
/// it now for a reason that passes by itself, kept for it (`answer_kept.rs`); refused where the reason does not.
async fn typed(app: &Shared, theirs: Theirs, press: Press) -> Result<Value, String> {
    match typing::try_typing(app, &theirs, &press, false).await? {
        Tried::Went => Ok(json!({"typed": theirs.key})),
        Tried::Pasted(said) | Tried::Missed { said, lasting: true, .. } => Err(said),
        Tried::Missed { why, .. } => keep_for_later(app, &theirs, press, why).await,
    }
}

/// The press kept for its session, `why` it did not go now: the walk types it once the session can take it. Only
/// one that could go: its option one of the question's, its text a comment's size.
async fn keep_for_later(app: &Shared, theirs: &Theirs, press: Press, why: String) -> Result<Value, String> {
    tried(app, &theirs.task.id, &press.answered).await?;
    let (id, session, said) = (theirs.task.id.clone(), theirs.key.clone(), why.clone());
    store(app, move |tx| {
        let t = ops::get(tx, &id)?;
        choices::still_waits(tx, &t, &press.answered.question)?;
        ops::check_comment(&press.words())?;
        kept::add(tx, &t.key, &session, &press, &said, ops::now())
    }).await?;
    Ok(json!({"kept": true, "why": why}))
}

#[cfg(test)]
#[path = "answer_tests.rs"]
mod tests;
