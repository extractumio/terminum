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

use super::gate::{self, Miss};
use super::places::linked_panes;
use super::{runs, store, waits};
use crate::app::Shared;
use crate::tasks::api::{answer, told};
use crate::tasks::ops;
use crate::tasks::store::HUMAN;
use crate::tasks::{choices, comments};
use crate::tmux::PaneState;

/// What a transaction that only tries a press's writes answers, so the store rolls them back.
const TRIED: &str = "tried";
/// Continue with Recommended's comment, the human's answer as RUN carries it (AC-122).
pub(crate) const RECOMMENDED: &str = "Go ahead with the recommended answer(s).";
const NOT_READ: &str = "Its session's server is not read now: answer in its window, or once that server answers.";
/// Its session is a run of Dispatcher's other than a + Session's: another task's, or a Supervisor round's.
const OTHER_RUN: &str = "Its session is Dispatcher's run of other work: answer in its window, or once that run ends.";
/// Its pane holds another conversation than the one that asked, or none its hooks said: a pane number tmux gave
/// again after a restart may hold another agent (CLAUDE.md §2).
const NOT_THE_ASKER: &str = "Its session no longer holds the conversation that asked: answer in its window, or unlink the session and answer again.";
/// Neither terminumd's record of its hooks nor the pane's own mark says which conversation the pane holds: its agent
/// took no prompt since the mark is kept.
const NOT_HEARD: &str = "Its session's agent has not been heard from since terminumd restarted or its host's link dropped: answer in its window, or here after its next turn there.";
/// With no record of its hooks, the pane's mark says its turn is at work: so it is, or its end was not marked.
const NO_END: &str = "Its session's agent is at work, or its last turn's end was not heard (an interrupt, work in the background): answer in its window, or here after its next turn there.";
/// Close and Accept and close are refused while a run holds the task.
const HELD: &str = "Its run holds it: give up on the run first.";

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub(super) enum Choice {
    Answer,
    Recommended,
    Option,
    Archive,
    Accept,
}

impl Choice {
    fn said(self, who: &str) -> String {
        match self {
            Choice::Answer => format!("{who} answered"),
            Choice::Recommended => format!("{who} chose Continue with Recommended"),
            Choice::Option => format!("{who} chose an option"),
            Choice::Archive => format!("{who} closed it: not wanted"),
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Press {
    #[serde(flatten)]
    answered: Answered,
    #[serde(default)]
    text: String,
    #[serde(default)]
    files: Vec<String>,
}

pub(super) fn routes() -> Router<Shared> {
    Router::new().route("/api/tasks/{id}/answer", post(press))
}

async fn press(State(app): State<Shared>, Path(id): Path<String>, Json(body): Json<Press>) -> Response {
    let done = pressed(&app, &id, body).await;
    if done.is_ok() {
        told(&app, &id);
    }
    answer(done)
}

/// The history's line of a press that went: its choice, the question, the column it left, how it went.
fn keep(tx: &rusqlite::Transaction, id: &str, a: &Answered, way: &str) -> Result<(), String> {
    let key = ops::key_of(tx, id)?;
    let mut data = json!(a);
    data["from"] = json!("WAIT FOR HUMAN");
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
        Choice::Archive => return store(app, move |tx| archive(tx, &wanted, &a, &text, &files)).await,
        Choice::Accept => return store(app, move |tx| accept(tx, &wanted, &a, &text, &files)).await,
        _ => {}
    }
    let pressed = a.clone();
    let found = store(app, move |tx| {
        let t = ops::get(tx, &wanted)?;
        choices::still_waits(tx, &t, &q)?;
        let last = runs::last_of(tx, &t.key)?;
        // the Supervisor's own card: asked by it on a task no agent ever ran or held, so no agent goes on with it; the
        // owner's option is recorded for the Supervisor to act on (terminum-supervisor.md AC-230)
        if last.is_none() && t.session.is_none() && pressed.picks(tx)?.is_some()
            && choices::asker(tx, &q)? == Some(crate::roles::supervisor::user(&t.project)) {
            return went(tx, &wanted, &pressed, "recorded").map(Found::Recorded);
        }
        // a session linked to it that no run of its holds is one the human opened
        let Some(key) = t.session.clone().filter(|s| last.is_none_or(|r| r.pane_key.as_ref() != Some(s))) else { return Ok(Found::Run) };
        // a + Session's pane is the human's, marked by its run with no task (AC-142, AC-204)
        let mark = match runs::in_pane(tx, &key)? {
            Some(r) if r.ad_hoc() && runs::started(tx, &r.id)?.0 == runs::How::Session => Some(r.id),
            Some(_) => return Err(OTHER_RUN.to_string()),
            None => None,
        };
        Ok(Found::Theirs(Box::new(Theirs { asker: choices::asked_in(tx, &q)?, task: t, key, mark })))
    }).await?;
    let words = a.words(text);
    let theirs = match found {
        Found::Recorded(chosen) => {
            if let Some(event) = chosen { choices::announce(app, id, &event); }
            return Ok(json!({"recorded": true}));
        }
        Found::Theirs(theirs) => theirs,
        Found::Run => return on_as_run(app, id, &a, words).await,
    };
    match linked_panes(app, id, &[]).await(&theirs.key) {
        PaneState::Open => typed(app, *theirs, a, words, files).await,
        PaneState::Unread | PaneState::Unwatched => Err(NOT_READ.to_string()),
        PaneState::Closed => on_as_run(app, id, &a, words).await,
    }
}

/// The page goes on with RUN, its comment `words`; a choice refused refuses the press before RUN's window opens.
async fn on_as_run(app: &Shared, id: &str, a: &Answered, words: String) -> Result<Value, String> {
    tried(app, id, a).await?;
    Ok(json!({"run": true, "comment": words}))
}

/// A task linked to a session the human opened, the conversation that asked it there, and the mark of its + Session's
/// run, if one.
struct Theirs {
    task: ops::Task,
    key: String,
    asker: Option<String>,
    mark: Option<String>,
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
        return Err(format!("Its subtasks are not DONE: {}. Answer it, or close it as not wanted.", open.join(", ")));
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

/// The answer into a live session the human opened (CLAUDE.md §2), only while it holds the conversation that asked,
/// on terminumd's record of its hooks or the pane's own mark (`gate::holds`):
/// the press's comment (Answer's text, or the other presses' words, as RUN keeps them) and its option are kept first,
/// as the agent reads them by get_task once the fixed words go in; a press tmux took no paste of keeps nothing.
async fn typed(app: &Shared, theirs: Theirs, a: Answered, text: String, attached: Vec<String>) -> Result<Value, String> {
    let since = std::time::Instant::now();
    let Theirs { task, key, asker, mark } = theirs;
    let (server, pane) = app.tmux.resolve(&key).ok_or("Its session is gone.")?;
    let turn = gate::holds(app, &server, &pane, asker.as_deref()).await.map_err(|why| match why {
        gate::NotHeld::Other => NOT_THE_ASKER.to_string(),
        gate::NotHeld::NotHeard => NOT_HEARD.to_string(),
        gate::NotHeld::NoEnd => NO_END.to_string(),
        gate::NotHeld::NotRead => NOT_READ.to_string(),
    })?;
    let _held = super::Held::take(app, |d| &d.pressing, &format!("task:{}", task.key)).ok_or("A Run is already being prepared.")?;
    // the task's own ID, never the route's spelling of it
    let (id, session, choice, pressed) = (task.id.clone(), key.clone(), a.choice, a.clone());
    let kept = store(app, move |tx| {
        let t = ops::get(tx, &id)?;
        choices::still_waits(tx, &t, &pressed.question)?;
        ops::check_free(tx, &session, &task.key)?;
        // the choice first, so a press again after a miss finds its comment the latest and keeps no second one
        let chosen = choose(tx, &t, &pressed)?;
        // only Answer's files go: the other presses leave the field and its files unsent
        let files = if choice == Choice::Answer { &attached[..] } else { &[] };
        let (comment, new) = comments::keep_human_comment(tx, &id, &text, files, ops::now())?;
        Ok((new.then_some(comment), chosen))
    }).await?;
    let (comment, chosen) = kept;
    if let Err(gate::Undelivered { miss, pasted }) = gate::deliver_theirs(app, &server, &pane, gate::Admitted { mark: mark.as_deref(), turn: turn.as_deref() }, &task.id, &choice.typed(&task.id), since).await {
        // pasted, it may still be sent: the agent then reads the answer it was told of
        if !pasted {
            let events: Vec<String> = comment.into_iter().chain(chosen).collect();
            store(app, move |tx| events.iter().try_for_each(|event| comments::retract(tx, event))).await?;
        }
        return Err(match miss {
            Miss::NotEmpty(_) => "The session is not at an empty input box: answer there first".to_string(),
            Miss::Other(why) => format!("Not delivered: {why}"),
        });
    }
    let id = task.id.clone();
    store(app, move |tx| {
        keep(tx, &id, &a, "typed")?;
        ops::move_marked(tx, HUMAN, &id, "IN PROGRESS", Some(("answered", "the human answered on the board")), ops::now())
    }).await?;
    // one notice a press: the choice's tells its session, as RUN's does
    match (chosen, comment) {
        (Some(event), _) => choices::announce(app, &task.id, &event),
        (None, Some(event)) => crate::tasks::notify::comment_added(app, &task.id, &event, None),
        (None, None) => {}
    }
    Ok(json!({"typed": key}))
}

#[cfg(test)]
#[path = "answer_tests.rs"]
mod tests;
