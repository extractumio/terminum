// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's chapters (`terminum-boss.md` AC-325): one conversation of its seat each. A chapter that grew long is rotated
//! as its next look is due, one its client compacts at that turn's end: terminumd asks for a note for the next one, clears
//! the conversation and has the brief read in the new one. The owner's keys come first until `/clear` goes, and wait on the
//! pane's typing queue from there until the brief's prompt is taken (hold.rs), as they do when the agent is started.

mod hold;
mod kept;
pub(super) mod open;
mod size;
#[cfg(test)]
mod keys_tests;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::Value;

use super::journal::Outcome;
use super::seat::{Seat, State};
use super::start::{Place, MARK};
use super::{brief, lives, typing, Seen};
use crate::app::Shared;
use crate::dispatcher::screen::Screen;
use crate::dispatcher::{by_hand_since, human_at, read_screen, same_prompt, scale, type_into_seat, SeatMiss as Miss};
use crate::tasks::api::store;
use crate::tasks::ops;
use crate::tmux::Server;

pub(super) use hold::{gone, held, keep, let_go, starts};
pub(super) use kept::{before, heard as of_hook, Begins, Chapter, Heard, Said, COLUMN};

/// The words that ask for a chapter's note: fixed, nothing of the project's in them (CLAUDE.md §2).
const NOTE: &str = "terminum: this conversation ends after your answer, and a new one takes its place. Leave it a note now with execute_tool(\"note\", {\"chapter\": \"...\"}), at most 300 words: what you were doing and why, what you told the owner, what comes next. Your brief lists by itself the owner's prompts you have not answered, your notes with a due time, your wakes, your open questions to the owner and the acts whose result is not known. Then say \"noted\", and nothing more.";
const CLEAR: &str = "/clear";

/// No conversation is cleared for its size while the owner typed there within this time, and none within it of a rotation
/// that was called off, in seconds.
const QUIET: u64 = 600;
/// Waits for the agent, in seconds, and how many times as fast a test's clock runs in each at most, its program being as slow
/// as ever: the note's request is taken, and answered; a new conversation reports itself after `/clear`; the owner's keys
/// wait for its brief.
const TAKEN_WITHIN: (u64, i64) = (60, 4);
const ANSWERED_WITHIN: (u64, i64) = (600, 20);
const BACK_WITHIN: (u64, i64) = (30, 4);
const HELD_MOST: (u64, i64) = (120, 4);
/// Facts typed for the seat within this time, and not taken yet, are on their way.
const IN_FLIGHT: i64 = 60_000;

fn within((seconds, fastest): (u64, i64)) -> Duration {
    Duration::from_secs(seconds) / scale().min(fastest) as u32
}

fn quiet() -> Duration {
    Duration::from_secs(QUIET) / scale() as u32
}

/// What terminumd holds in memory of the seats' chapters, by project.
#[derive(Default)]
pub(crate) struct Chapters {
    /// the typing queues held while a conversation is on its way
    holds: Mutex<HashMap<String, hold::Hold>>,
    /// the chapters asked for their note
    asked: Mutex<HashMap<String, Asked>>,
    /// when a rotation was called off last
    off: Mutex<HashMap<String, Instant>>,
    sizes: Mutex<HashMap<String, size::Sized>>,
    /// since when the row says that a chapter was cut short, where this terminumd began to say it
    cuts: Mutex<HashMap<String, Instant>>,
}

/// Why a chapter is rotated.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Why {
    Long,
    Compacted,
}

impl Why {
    /// As the rotation's row of the journal and the next chapter say it.
    fn words(self) -> &'static str {
        match self { Why::Long => "the conversation had grown long", Why::Compacted => "its agent compacted the conversation" }
    }
}

/// A chapter whose note was asked for.
#[derive(Clone, Debug)]
struct Asked {
    why: Why,
    at: Instant,
    /// the turn the request began, once its hook said so
    turn: Option<String>,
}

/// Whether `prompt` is the request for a chapter's note.
pub(super) fn ours(prompt: &str) -> bool {
    same_prompt(NOTE, prompt)
}

/// Before anything else is done for the seat `s`: the owner's keys that wait for its new conversation are let in where that
/// is not coming, and one a terminumd that ended cut short is said, and begun again in its `place`, unless the seat has
/// something else to come (`calm`: it has not). Whether it did anything.
pub(super) async fn watch(app: &Shared, s: &Seat, seen: Seen, place: Option<&Place>, calm: bool) -> Result<bool, String> {
    let Some(since) = hold::since(app, &s.project) else {
        return if s.begins.is_some() && seen != Seen::Unread { cut(app, s, place, calm).await } else { Ok(false) };
    };
    let asks = match place {
        Some((server, pane)) => matches!(read_screen(server, pane, "claude").await, Ok(Screen::Asks)),
        None => false,
    };
    let why = match () {
        _ if s.state != State::On => "the Boss was turned off",
        _ if s.cause.is_some() => "its agent does not start",
        _ if asks => "its agent asks something first",
        _ if since.elapsed() >= within(HELD_MOST) => "it did not take its brief in time",
        _ => return Ok(false),
    };
    tracing::info!(event = "boss.chapter", project = %s.project, why, "the keys that waited go in");
    let_go(app, &s.project, Outcome::Partly, format!("The new conversation has no brief yet: {why}.")).await.map(|()| true)
}

/// What the chapters of the running seat `s` need next. None: nothing, the beat goes on; else whether it did anything, and
/// nothing else is typed into the seat now.
pub(super) async fn step(app: &Shared, s: &Seat, server: &Arc<Server>, pane: &str) -> Result<Option<bool>, String> {
    let key = server.key(pane);
    let said = app.boss.chapters.cuts.lock().get(&s.project).copied().unwrap_or(app.files.started);
    if s.cut.is_some() && human_at(app, server, pane, said.elapsed()).await.unwrap_or(false) {
        let project = s.project.clone();
        store(app, move |tx| kept::typed_again(tx, &project)).await?;
        return Ok(Some(true));
    }
    if held(app, &s.project) {
        let cleared = hold::cleared(app, &s.project, s.chapter.as_ref().map(|c| c.id));
        return match cleared.filter(|at| at.elapsed() >= within(BACK_WITHIN)) {
            Some(at) => back(app, s, server, pane, at).await,
            None => brief::give(app, s, server, pane).await,
        }.map(Some);
    }
    let asked = app.boss.chapters.asked.lock().get(&s.project).cloned();
    if let Some(asked) = asked {
        return noted(app, s, server, pane, asked).await.map(Some);
    }
    if size::measure(app, s, &key).await? {
        return Ok(Some(true));
    }
    let compacted = s.heard && s.owed.is_none() && s.chapter.as_ref().is_some_and(|c| c.compacted);
    if compacted && app.hooks.turn_ended(&key).is_some() && may(app, s, &key) && idle(app, server, pane, &key).await {
        return ask(app, s, server, pane, Why::Compacted).await.map(Some);
    }
    Ok(None)
}

/// Whether a human typed into `pane` since `at`; one who may have is one.
async fn typed_since(app: &Shared, server: &Server, pane: &str, at: Instant) -> bool {
    app.inputs.human_since(&server.key(pane), at) || by_hand_since(server, pane, at).await.unwrap_or(true)
}

async fn idle(app: &Shared, server: &Server, pane: &str, key: &str) -> bool {
    let Some(front) = crate::idle_exit::read(server, pane).await else { return false };
    crate::idle_exit::not_idle(app, server, pane, key, "claude", &front, &front.command).await.is_none()
}

/// Whether a rotation of the seat `s` may begin: none was called off just now, and no facts are on their way to it.
fn may(app: &Shared, s: &Seat, key: &str) -> bool {
    let off = app.boss.chapters.off.lock().get(&s.project).is_some_and(|at| at.elapsed() < quiet());
    let coming = app.boss.offers.lock().get(key).is_some_and(|o| crate::inputs::now_ms() - o.asked_at() < IN_FLIGHT);
    !off && !coming
}

/// A look is due for the seat `s`, its agent idle at an empty box: whether its chapter is rotated instead, as it has grown
/// and the owner has not typed there for ten minutes; one whose keys this terminumd was not there to see may have.
pub(super) async fn instead_of_a_look(app: &Shared, s: &Seat, server: &Server, pane: &str) -> Result<bool, String> {
    if !size::grown(app, s) || !may(app, s, &server.key(pane)) || app.files.started.elapsed() < quiet() || human_at(app, server, pane, quiet()).await.unwrap_or(true) {
        return Ok(false);
    }
    ask(app, s, server, pane, Why::Long).await
}

/// Asks the chapter of the seat `s` for its note: whether it did.
async fn ask(app: &Shared, s: &Seat, server: &Server, pane: &str, why: Why) -> Result<bool, String> {
    let _still = typing::still(app).await;
    let go = async {
        let was = s.clone();
        store(app, move |tx| kept::asks(tx, &was, why.words(), ops::now())).await?;
        app.boss.chapters.asked.lock().insert(s.project.clone(), Asked { why, at: Instant::now(), turn: None });
        Ok(())
    };
    match type_into_seat(app, server, pane, mark(s), NOTE, "boss.note", false, go).await {
        Ok(()) => {
            tracing::info!(event = "boss.chapter", project = %s.project, ?why, "asked for its note");
            Ok(true)
        }
        Err(Miss { why, took: None }) => {
            tracing::debug!(event = "boss.chapter", project = %s.project, why, "not yet");
            Ok(false)
        }
        Err(Miss { why, .. }) => call_off(app, s, &why).await,
    }
}

fn mark(s: &Seat) -> (&'static str, &str) {
    (MARK, s.mark.as_deref().unwrap_or(""))
}

/// The rotation of the seat `s` is called off, for ten minutes: `why` stands in its row of the journal.
async fn call_off(app: &Shared, s: &Seat, why: &str) -> Result<bool, String> {
    tracing::info!(event = "boss.chapter", project = %s.project, why, "called off");
    app.boss.chapters.off.lock().insert(s.project.clone(), Instant::now());
    let_go(app, &s.project, Outcome::Refused, format!("Called off: {why}.")).await?;
    app.boss.chapters.asked.lock().remove(&s.project);
    Ok(true)
}

/// The chapter of the seat `s` was asked for its note: once that turn is over it is cleared, with a note or none; the
/// owner's word meanwhile, or a turn that does not come or does not end, calls it off. Whether it did anything.
async fn noted(app: &Shared, s: &Seat, server: &Arc<Server>, pane: &str, asked: Asked) -> Result<bool, String> {
    let (key, waited) = (server.key(pane), asked.at.elapsed());
    if typed_since(app, server, pane, asked.at).await {
        return call_off(app, s, "the owner typed there").await;
    }
    let over = app.hooks.turn_ended(&key).filter(|(_, _, turn, _)| Some(turn) == asked.turn.as_ref());
    match over {
        Some((.., "failed")) => call_off(app, s, "the turn that was to write its note failed").await,
        Some(_) => clear(app, s, server, pane, &asked).await,
        None if asked.turn.is_none() && waited >= within(TAKEN_WITHIN) => call_off(app, s, "the request for its note was not taken").await,
        None if waited >= within(ANSWERED_WITHIN) => call_off(app, s, "the turn that was to write its note did not end").await,
        None => Ok(false),
    }
}

/// Clears the conversation of the seat `s`, the owner's keys waiting from before `/clear` goes: whether it did anything.
async fn clear(app: &Shared, s: &Seat, server: &Server, pane: &str, asked: &Asked) -> Result<bool, String> {
    // a Turn off waits for this, and nothing is typed after it
    let _still = typing::still(app).await;
    let queue = server.typing(pane).lock_owned().await;
    // a key that waits in the queue now was typed before it: it goes in, and nothing is cleared
    if typed_since(app, server, pane, asked.at).await {
        drop(queue);
        return call_off(app, s, "the owner typed there").await;
    }
    keep(app, &s.project, queue, s.chapter.as_ref().map(|c| c.id));
    let (was, why) = (s.clone(), asked.why.words());
    let go = async { store(app, move |tx| kept::clears(tx, &was, why, ops::now())).await };
    match type_into_seat(app, server, pane, mark(s), CLEAR, "boss.chapter", true, go).await {
        // it may stand in the box with no Enter: no key of the owner's goes in behind it, and `back` ends the wait
        Err(Miss { why, took: Some(true) }) => tracing::warn!(event = "boss.chapter", project = %s.project, why, "/clear may stand in the box"),
        Err(Miss { why, .. }) => return call_off(app, s, &why).await,
        Ok(()) => tracing::info!(event = "boss.chapter", project = %s.project, "cleared"),
    }
    app.boss.chapters.asked.lock().remove(&s.project);
    Ok(true)
}

/// No session start came of the seat's `/clear`, typed at `at`: its agent is ended and started again in the same pane, the
/// brief as it was, unless words that are not terminumd's stand in its box, or the owner was at a terminal of his own
/// there since, whose keys waited for nothing. Whether it did anything.
async fn back(app: &Shared, s: &Seat, server: &Arc<Server>, pane: &str, at: Instant) -> Result<bool, String> {
    let theirs = match read_screen(server, pane, "claude").await {
        Err(_) => return Ok(false),                    // tmux does not answer: the next look judges
        Ok(Screen::Holds(text)) if text == CLEAR => None,
        Ok(Screen::Holds(_)) => Some("words stand in the box"),
        Ok(_) => by_hand_since(server, pane, at).await.unwrap_or(true).then_some("the owner typed there"),
    };
    if let Some(theirs) = theirs {
        return call_off(app, s, &format!("no new conversation came of /clear, and {theirs}")).await;
    }
    super::again(app, s, Some((server.clone(), pane.to_string())), "no new conversation was reported within 30 seconds of /clear", None).await.map(|()| true)
}

/// A terminumd that ended left a conversation on its way into the seat `s`, the keys that waited for it lost: its row says
/// so, and one that was cleared starts as after an exit, unless a human is at it by now. Whether it did anything.
async fn cut(app: &Shared, s: &Seat, place: Option<&Place>, calm: bool) -> Result<bool, String> {
    let _still = typing::still(app).await;
    let mut queue = None;
    if let Some((server, pane)) = place.filter(|_| calm && s.state == State::On && s.begins.is_some_and(|b| b.cleared)) {
        let held = server.typing(pane).lock_owned().await;
        let theirs = typed_since(app, server, pane, app.files.started).await || match read_screen(server, pane, "claude").await {
            Ok(Screen::Empty | Screen::Unknown) => false,
            Ok(Screen::Holds(text)) => text != CLEAR,  // it ended before the Enter
            Ok(Screen::Asks) | Err(_) => true,
        };
        queue = (!theirs).then_some(held);
    }
    let was = s.clone();
    if !store(app, move |tx| kept::cut(tx, &was, ops::now())).await? {
        return Ok(false);
    }
    app.boss.chapters.cuts.lock().insert(s.project.clone(), Instant::now());
    tracing::warn!(event = "boss.chapter", project = %s.project, again = queue.is_some(), "a new conversation was cut short");
    if let Some(queue) = queue {
        keep(app, &s.project, queue, None);
        super::again(app, s, place.cloned(), "terminumd restarted as a new conversation began", None).await?;
    }
    Ok(true)
}

/// The agent of `project`'s seat is started: a chapter that was asked for its note is not cleared any more.
pub(super) async fn started(app: &Shared, project: &str) -> Result<(), String> {
    if app.boss.chapters.asked.lock().remove(project).is_none() {
        return Ok(());
    }
    let project = project.to_string();
    store(app, move |tx| kept::over(tx, &project, Outcome::Refused, "Called off: its agent was started again first.", ops::now())).await
}

/// A hook of the seat's own main agent, in pane `key` of `project`'s seat.
pub(super) fn hook(app: &Shared, project: &str, key: &str, ev: &Value) {
    let of = |field: &str| ev[field].as_str().unwrap_or_default();
    let said = match of("event") {
        "SessionStart" | "UserPromptSubmit" if brief::asks(of("prompt")) => Said::Taken,
        "PreCompact" | "PostCompact" => Said::Compacts,
        "SessionStart" if of("source") == "compact" => Said::Compacts,
        "SessionStart" | "UserPromptSubmit" => Said::Runs,
        _ => return,
    };
    if ours(of("prompt")) && let Some(asked) = app.boss.chapters.asked.lock().get_mut(project) {
        asked.turn = Some(of("turn").to_string());
    }
    let heard = |said| lives::Said::Seat(Heard { project: project.into(), key: key.into(), session: of("session").into(), said, at: ops::now() });
    if said != Said::Runs {
        lives::push(app, heard(Said::Runs));           // each names the conversation that goes on
    }
    if said == Said::Taken {
        hold::let_in(app, project);
    }
    lives::push(app, heard(said));
}

/// note {chapter}: the note of the conversation that goes on for the next one.
pub(crate) async fn note(app: &Shared, project: &str, args: &Value, row: Option<i64>) -> Result<String, String> {
    let (project, text) = (project.to_string(), args["chapter"].as_str().unwrap_or_default().to_string());
    store(app, move |tx| kept::note(tx, &project, &text, row, ops::now())).await
}
