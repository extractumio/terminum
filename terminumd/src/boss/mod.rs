// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A project's Boss (`terminum-boss.md`): its seat's life (AC-318). The owner's presses write the store (seat.rs) and
//! wake the one beat here, which alone starts, restarts and ends a seat's agent; who calls from a seat is
//! roles/boss.rs's.

pub(crate) mod acts;
pub(crate) mod answers;
mod api;
pub(crate) mod brief;
pub(crate) mod cards;
pub(crate) mod chapters;
mod constitution;
pub(crate) mod journal;
pub(crate) mod kept;
pub(crate) mod led;
pub(crate) mod lives;
mod looks;
pub(crate) mod notes;
mod row;
pub(crate) mod seat;
pub(crate) mod start;
mod texts;
pub(crate) mod turns;
pub(crate) mod typing;
pub(crate) mod wakes;

pub(crate) use looks::going as look_going;

/// When this terminumd started: a row with no end from before it never gets one.
fn up_since(app: &Shared) -> i64 {
    ops::now() - app.files.started.elapsed().as_secs() as i64
}

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use rusqlite::Transaction;
use serde_json::Value;
use tokio::sync::Notify;

pub use api::routes;

use self::row::row;
use self::seat::{Seat, State};
use crate::app::Shared;
use crate::dispatcher::screen::Screen;
use crate::dispatcher::start::while_marked;
use crate::inputs::Who;
use crate::restore_srv::Exec;
use crate::tasks::api::store;
use crate::tasks::ops;
use crate::tasks::store::DISPATCHER;
use crate::tmux::Server;

/// Whether `prompt` is words terminumd types into a seat, whoever pressed Enter on them.
pub(crate) fn ours(prompt: &str) -> bool {
    brief::asks(prompt) || chapters::ours(prompt) || wakes::ours(prompt) || crate::dispatcher::same_prompt(looks::WORDS, prompt)
}

/// What a seat's pane answers every caller and the page that would type into it or close it (AC-318).
pub const HANDS_OFF: &str = "That is the project's Boss: only the owner types into it, and nobody closes it.";

const EVERY: Duration = Duration::from_secs(5);
/// A start whose agent has not reported its session within this many seconds, or ended within them, failed.
const STARTS_WITHIN: i64 = 60;
/// Between two tries at ending the agent of a seat turned off, while it works or a draft stands in its box.
const QUIT_EVERY: Duration = Duration::from_secs(20);
/// The longest line of a screen a failed start's cause quotes.
const MOST_QUOTED: usize = 160;

/// What terminumd holds of the seats in memory, as the store last said: for a hook, a page's list, a guard.
#[derive(Default)]
pub struct Boss {
    soon: Notify,
    /// a seat's pane, while its Boss is on or its agent is ending: its project
    panes: Mutex<HashMap<String, String>>,
    /// a project's seat as its row shows it
    rows: Mutex<HashMap<String, Value>>,
    /// a seat's agent that asks something of its own before it starts, by project
    asking: Mutex<HashSet<String>>,
    /// by project, the start (its time) whose failure is counted: one that no other could follow is seen at each look
    counted: Mutex<HashMap<String, i64>>,
    /// one run of a project's Boss at a time: what a refused one left is told from what the next one did
    starting: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    quits: Mutex<HashMap<String, Instant>>,
    /// main agents' hooks that say where a conversation runs, in the order they came, until the store has them
    pub(crate) talks: Mutex<Vec<lives::Said>>,
    /// the turn to write them
    hearing: Mutex<()>,
    /// one search at a time reads, for all projects (AC-330, AC-331)
    pub(crate) searching: tokio::sync::Mutex<()>,
    /// one text is sent or tried at a time, for all projects (AC-322)
    pub(crate) sending: tokio::sync::Mutex<()>,
    /// the panes a kept text waits for, each with its text
    waits: Mutex<HashMap<String, i64>>,
    /// the facts on their way to a seat's prompt hook, by its pane (AC-323)
    offers: Mutex<HashMap<String, wakes::Offer>>,
    /// the last look at the subagents of each project with a Boss
    looks: Mutex<HashMap<String, wakes::Looked>>,
    /// the clock of each seat's next look, by project (AC-324)
    clocks: Mutex<HashMap<String, looks::Clock>>,
    /// the conversations of the seats that end and begin (AC-325)
    chapters: chapters::Chapters,
    /// what the owner's pages typed for the seats, in one lane each: whichever page of theirs typed it
    pub(crate) lanes: Mutex<crate::page::typing::Queue>,
    /// whose the turn of each seat's agent is (AC-333)
    pub(crate) turns: turns::Turns,
    /// the briefs answered whose conversation did not go on yet, by project (AC-320)
    answered: Mutex<brief::Answers>,
    /// the turn marks of this machine's panes that were read while their hooks had said nothing yet, by pane
    marks: Mutex<HashMap<String, String>>,
    /// one new window at a time: two projects whose names make one tmux session's would both make it
    opening: tokio::sync::Mutex<()>,
}

impl Boss {
    /// The beat looks now: a press, a restore or a hook changed what it would do.
    pub fn soon(&self) {
        self.soon.notify_one();
    }

    /// The turn of `project`'s Boss to run a task, held until that run's row of the journal has its end.
    pub(crate) async fn turn(&self, project: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let turn = self.starting.lock().entry(project.to_string()).or_default().clone();
        turn.lock_owned().await
    }

    fn holds_pane(&self, key: &str, project: &str) {
        self.panes.lock().insert(key.to_string(), project.to_string());
    }

    /// The project whose seat pane `key` is.
    pub(crate) fn seat_of(&self, key: &str) -> Option<String> {
        self.panes.lock().get(key).cloned()
    }

    /// Whether `key` is the pane of a seat that is on, or whose agent is ending.
    pub fn holds(&self, key: &str) -> bool {
        self.panes.lock().contains_key(key)
    }

    /// Whether pane `key` may leave its project, for another or none.
    pub fn may_leave(&self, key: &str) -> Result<(), String> {
        if self.holds(key) { Err(seat::STAYS.into()) } else { Ok(()) }
    }

    /// As before terminumd's first look at the store.
    #[cfg(test)]
    pub(crate) fn forget_waits(&self) {
        self.waits.lock().clear();
    }

    /// Whether a text of a Boss's is kept for pane `key` (AC-322).
    pub fn text_waits(&self, key: &str) -> bool {
        self.waits.lock().contains_key(key)
    }

    /// The row of `project`'s seat; none where it never had a Boss.
    pub fn row(&self, project: &str) -> Option<Value> {
        self.rows.lock().get(project).cloned()
    }

    /// The seats as the store holds them; whether a row changed.
    pub(crate) fn took(&self, seats: &[Seat]) -> bool {
        *self.panes.lock() = seats.iter().filter(|s| s.state != State::Off).filter_map(|s| s.pane.clone().map(|key| (key, s.project.clone()))).collect();
        let (asking, clocks) = (self.asking.lock(), self.clocks.lock());
        let rows: HashMap<String, Value> = seats.iter().filter(|s| s.state != State::Off || s.started > 0)
            .map(|s| (s.project.clone(), row(s, asking.contains(&s.project), clocks.get(&s.project).is_some_and(|c| c.draft), self.chapters.long(s)))).collect();
        let mut held = self.rows.lock();
        let changed = *held != rows;
        *held = rows;
        changed
    }
}

/// What tmux says of a seat's pane.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Seen {
    /// tmux was not read: nothing is judged
    Unread,
    /// closed, or no more the seat's
    Gone,
    Here { exit: Option<i32> },
}

/// What a look at a seat decides.
#[derive(Debug, PartialEq)]
enum Due {
    Nothing,
    /// start the agent; `failed`: the start before it failed, so
    Start { why: String, failed: Option<String> },
    /// its agent runs and has reported no session in time: a failed start, unless it asks something
    Silent,
    /// turned off: ask the agent to exit
    Quit,
    /// turned off before its agent ever reported: its pane closes
    Drop,
    /// turned off and ended; `gone`: its pane too
    Off { gone: bool },
}

fn due(s: &Seat, seen: Seen, now: i64, within: i64) -> Due {
    let seen = if s.pane.is_none() { Seen::Gone } else { seen };
    match (s.state, seen) {
        (State::Off, _) | (_, Seen::Unread) => Due::Nothing,
        (State::Ending, Seen::Gone) => Due::Off { gone: true },
        (State::Ending, Seen::Here { exit: Some(_) }) => Due::Off { gone: false },
        (State::Ending, Seen::Here { exit: None }) => if s.heard { Due::Quit } else { Due::Drop },
        (State::On, _) if s.cause.is_some() => Due::Nothing,
        (State::On, seen) => {
            if let Some(why) = &s.again {
                return Due::Start { why: why.clone(), failed: None };
            }
            let brief = !s.heard || now - s.started < within;
            match seen {
                Seen::Here { exit: Some(code) } => Due::Start { why: "its agent exited".into(), failed: brief.then(|| ended(code)) },
                Seen::Here { exit: None } if !s.heard && now - s.started >= within => Due::Silent,
                Seen::Here { exit: None } => Due::Nothing,
                _ => Due::Start { why: "its pane was closed".into(), failed: brief.then(|| "its pane closed as it started".into()) },
            }
        }
    }
}

fn ended(code: i32) -> String {
    if code < 0 { "its project's folder is not there".into() } else { format!("its agent ended with exit {code}") }
}

/// Watches the seats until terminumd ends.
pub async fn run(app: Shared) {
    let mut clock = tokio::time::interval(EVERY);
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut any = true;
    loop {
        let woken = tokio::select! { _ = clock.tick() => false, _ = app.boss.soon.notified() => true };
        if any || woken {
            any = match beat(&app).await {
                Ok(any) => any,
                Err(error) => { tracing::warn!(event = "boss.beat", %error); true }
            };
        }
    }
}

/// One look at every seat; whether any is on or ending.
async fn beat(app: &Shared) -> Result<bool, String> {
    let seats = read(app).await?;
    let live: Vec<Seat> = seats.into_iter().filter(|s| s.state != State::Off).collect();
    let left = chapters::orphans(app, &live).await;
    if live.is_empty() {
        return Ok(left);
    }
    let panes = panes(&app.tmux.local).await;
    lives::marked(app, panes.as_deref().unwrap_or_default());
    // side by side: one seat's exit takes seconds, and no other project's Boss waits for it
    let acted = futures_util::future::join_all(live.iter().map(|s| async {
        let seen = seen(s, &app.tmux.local, panes.as_deref());
        act(app, s, seen).await.unwrap_or_else(|error| {
            tracing::warn!(event = "boss.seat", project = %s.project, %error);
            true
        })
    })).await;
    if acted.contains(&true) {
        read(app).await?;
    }
    Ok(true)
}

/// The seats as they stand and the panes kept texts wait for, kept in memory; the pages hear of a row that changed.
async fn read(app: &Shared) -> Result<Vec<Seat>, String> {
    let (seats, waits) = store(app, |tx| Ok((seat::all(tx)?, kept::all(tx)?.into_iter().map(|(id, key)| (key, id)).collect::<HashMap<_, _>>()))).await?;
    if std::mem::replace(&mut *app.boss.waits.lock(), waits.clone()) != waits {
        app.dirty.notify_one();                    // the list's rows say it
    }
    if app.boss.took(&seats) {
        crate::page::projects::tell(app);
    }
    Ok(seats)
}

/// A pane of this machine's own tmux: its ID, the seat's mark, its recorded exit, its agent's turn mark.
type Pane = (String, String, String, String);

/// The panes of this machine's own tmux; none while terminumd has not read
/// its list, a restore among that, whose panes have no keys yet.
async fn panes(server: &Server) -> Option<Vec<Pane>> {
    if !server.connected() || !server.list.with_told(|t| t.is_some_and(|t| t.ok && t.every.is_some())) {
        return None;
    }
    let rows = crate::idle_exit::ask(server, format!("list-panes -a -F '#{{pane_id}}\t#{{{}}}\t#{{@terminum-exit}}\t#{{{}}}'", start::MARK, crate::tmux::turnmark::OPTION)).await.ok()?;
    Some(rows.iter().filter_map(|row| {
        let mut f = row.split('\t').map(str::to_string);
        Some((f.next()?, f.next()?, f.next()?, f.next()?))
    }).collect())
}

fn seen(s: &Seat, server: &Server, panes: Option<&[Pane]>) -> Seen {
    let Some(panes) = panes else { return Seen::Unread };
    let its = |(id, mark, ..): &&Pane| s.pane.as_deref() == Some(server.key(id).as_str()) && s.mark.as_deref() == Some(mark);
    panes.iter().find(its).map_or(Seen::Gone, |(_, _, exit, _)| Seen::Here { exit: exit.parse().ok() })
}

/// Whether it did anything.
async fn act(app: &Shared, s: &Seat, seen: Seen) -> Result<bool, String> {
    let place = s.pane.as_deref().filter(|_| matches!(seen, Seen::Here { .. })).and_then(|key| app.tmux.resolve(key));
    let within = STARTS_WITHIN / crate::dispatcher::scale();
    let due = due(s, seen, ops::now(), within);
    if !matches!(due, Due::Nothing | Due::Silent | Due::Quit) {      // those two come again at each look
        tracing::info!(event = "boss.seat", project = %s.project, due = ?due);
    }
    if chapters::watch(app, s, seen, place.as_ref(), due == Due::Nothing).await? {
        app.boss.soon();                               // what else is due comes in the next look
        return Ok(true);
    }
    if due == Due::Nothing {
        let wakes = if s.state == State::On { wakes::find(app, s).await? } else { Vec::new() };
        let Some((server, pane)) = place else { return Ok(false) };
        if looks::read(app, s).await? {
            return Ok(true);
        }
        if s.state == State::On && let Some(did) = chapters::step(app, s, &server, &pane).await? {
            return Ok(did);
        }
        return Ok(brief::give(app, s, &server, &pane).await? || wakes::give(app, s, &server, &pane, wakes).await?);
    }
    match (due, place) {
        (Due::Start { why, failed }, place) => again(app, s, place, &why, failed).await,
        (Due::Silent, Some((server, pane))) => {
            match crate::dispatcher::read_screen(&server, &pane, "claude").await {
                Ok(Screen::Asks) => {
                    app.boss.asking.lock().insert(s.project.clone());
                    return Ok(true);
                }
                // the owner's draft stands in its box, or tmux does not answer: the next look judges
                Ok(Screen::Holds(_)) | Err(_) => return Ok(false),
                Ok(_) => {}
            }
            let why = "no session start was reported within a minute";
            again(app, s, Some((server, pane)), "its last start was silent", Some(why.into())).await
        }
        (Due::Quit, Some((server, pane))) => quit(app, s, &server, &pane).await,
        (Due::Drop, Some((server, pane))) if ending(app, s).await => while_marked(&server, &pane, (start::MARK, s.mark.as_deref().unwrap_or("")), &format!("kill-pane -t {pane}")).await,
        (Due::Off { gone }, _) => {
            let project = s.project.clone();
            app.boss.quits.lock().remove(&project);
            store(app, move |tx| seat::off(tx, &project, gone, ops::now())).await
        }
        (Due::Nothing | Due::Silent | Due::Quit, None) | (Due::Nothing | Due::Drop, _) => Ok(()),
    }.map(|()| true)
}

/// Starts the agent, unless the start before it `failed` and was the third: then the owner hears it once, in a
/// critical report (AC-318). Nor when that start did not fail after all.
async fn again(app: &Shared, s: &Seat, place: Option<start::Place>, why: &str, failed: Option<String>) -> Result<(), String> {
    app.boss.asking.lock().remove(&s.project);
    chapters::started(app, &s.project).await?;
    let counted = app.boss.counted.lock().get(&s.project) == Some(&s.started);
    if let Some(cause) = failed.filter(|_| !counted) {
        let stops = fails(app, s, place.as_ref(), cause).await?;
        app.boss.counted.lock().insert(s.project.clone(), s.started);
        if stops {
            return Ok(());
        }
    }
    if let Err(error) = start::start(app, s, place, why).await {
        fails(app, s, None, error.clone()).await?;
        return Err(error);
    }
    Ok(())
}

/// A failed start is counted, with what its screen last said; whether no other is to follow it.
async fn fails(app: &Shared, s: &Seat, place: Option<&start::Place>, cause: String) -> Result<bool, String> {
    let rows = match place {
        Some((server, pane)) => server.run(format!("capture-pane -p -J -t {pane}")).await.unwrap_or_default(),
        None => Vec::new(),
    };
    let shown: Vec<String> = rows.iter().map(|l| crate::termtext::clean(l, false).trim_end().to_string()).filter(|l| !l.is_empty()).collect();
    let screen = crate::sent::redact(&shown[shown.len().saturating_sub(20)..].join("\n"));
    let last: String = screen.lines().last().unwrap_or("").trim().chars().take(MOST_QUOTED).collect();
    let cause = if last.is_empty() { cause } else { format!("{cause}: {last}") };
    let was = s.clone();
    let stopped = store(app, move |tx| {
        let stops = seat::failed(tx, &was, &cause, ops::now())?;
        if stops == Some(true) {
            gave_up(tx, &was.project, &cause, &screen)?;
        }
        Ok(stops)
    }).await?;
    if stopped == Some(true) {
        crate::reports::changed(app);
    }
    Ok(stopped != Some(false))
}

/// Three starts failed: its cause and its `screen`'s last lines.
fn gave_up(tx: &Transaction, project: &str, cause: &str, screen: &str) -> Result<(), String> {
    let name = ops::project_place(tx, project)?.0;
    let fence = if screen.is_empty() { String::new() } else { format!("\n\nIts screen's last lines:\n\n````\n{}\n````", screen.replace("````", "")) };
    report(tx, project, format!("The Boss of {name} does not start"), cause,
        format!("Three starts failed within 10 minutes, so terminum stopped trying. The last: {cause}.\n\nPress Restart in the Boss's row once its cause is gone.{fence}"))
}

/// A critical report on the seat of `project`, terminum's word.
fn report(tx: &Transaction, project: &str, title: String, summary: &str, body: String) -> Result<(), String> {
    use crate::reports::record::{create, kind, role, New};
    create(tx, New {
        project: project.into(), title, summary: summary.chars().take(200).collect(), body,
        critical: true, author: seat::user(tx, project)?.0, role: role::TERMINUM, kind: kind::FAILED, ..New::default()
    }, ops::now()).map(drop)
}

/// The agent of a seat turned off is asked to exit, as an idle agent is (`terminum-agents.md` AC-153): each key only
/// while the seat is still off, its agent idle and its box empty.
async fn quit(app: &Shared, s: &Seat, server: &Arc<Server>, pane: &str) -> Result<(), String> {
    let wait = QUIT_EVERY / crate::dispatcher::scale() as u32;
    if app.boss.quits.lock().get(&s.project).is_some_and(|at| at.elapsed() < wait) {
        return Ok(());
    }
    let key = server.key(pane);
    let at = Instant::now();
    let _held = server.typing(pane).lock_owned().await;
    let Some(first) = crate::idle_exit::read(server, pane).await else { return Ok(()) };
    let holds = || may_quit(app, s, server, pane, &key, &first.command, at);
    let who = Who { sender: DISPATCHER, component: "boss.off", ..Default::default() };
    let (keys, done) = crate::idle_exit::quit(app, server, pane, who, "claude", holds).await;
    if done.is_err() {
        app.boss.quits.lock().insert(s.project.clone(), Instant::now());
    }
    tracing::info!(event = "boss.quit", project = %s.project, keys, why = done.err().unwrap_or_default());
    Ok(())
}

/// Whether the seat `s` is still turned off, its agent not known to have ended.
async fn ending(app: &Shared, s: &Seat) -> bool {
    let (project, mark) = (s.project.clone(), s.mark.clone());
    store(app, move |tx| Ok(seat::of(tx, &project)?.is_some_and(|now| now.state == State::Ending && now.mark == mark))).await == Ok(true)
}

/// Why the next key may not go, `first` the program in front when they began; none: it may.
async fn may_quit(app: &Shared, s: &Seat, server: &Server, pane: &str, key: &str, first: &str, at: Instant) -> Option<String> {
    if !ending(app, s).await {
        return Some("the Boss was turned on again".into());
    }
    let row = crate::idle_exit::ask(server, format!("display -p -t {pane} '#{{{}}}\t#{{@terminum-exit}}'", start::MARK)).await.unwrap_or_default();
    if row.first().map(String::as_str) != Some(format!("{}\t", s.mark.as_deref().unwrap_or("")).as_str()) {
        return Some("its pane is no more the seat's, or its agent has ended".into());
    }
    let Some(p) = crate::idle_exit::read(server, pane).await else { return Some("tmux does not answer".into()) };
    crate::idle_exit::unready(app, server, pane, key, "claude", &p, first, at).await
}

/// A hook of a seat's own agent: its session's start or a prompt says the start went well, and names the conversation
/// (AC-318); any says whether what it was given arrived (AC-320).
pub fn heard(app: &Shared, key: &str, ev: &Value) {
    let Some(project) = app.boss.panes.lock().get(key).cloned() else { return };
    brief::hook(app, &project, ev);
    chapters::hook(app, &project, key, ev);
}

/// A tmux server was restored (AC-15; `made`: a pane's old ID, the ID of the one made in its place). A seat whose pane
/// still runs there, its mark on it, goes on. Another's pane made again takes the mark through `exec`, since no client
/// of terminumd's may stand yet, and its agent starts again in it.
pub async fn restored(app: &Shared, exec: &Exec<'_>, prefix: &str, made: &[(String, String)]) {
    let seats: Vec<Seat> = read(app).await.unwrap_or_default().into_iter().filter(|s| s.pane.as_deref().is_some_and(|key| key.starts_with(prefix))).collect();
    if seats.is_empty() {
        return;
    }
    let marks = match exec.run(&["list-panes", "-a", "-F", &format!("#{{{}}}", start::MARK)]).await {
        Ok(marks) => marks,
        Err(error) => return tracing::warn!(event = "boss.restored", %error),
    };
    for s in seats {
        let mark = s.mark.as_deref().unwrap_or("");
        if marks.lines().any(|m| !mark.is_empty() && m == mark) {
            continue;
        }
        let old = s.pane.as_deref().and_then(|key| key.strip_prefix(prefix)).unwrap_or("");
        let mut key = None;
        if let Some((_, new)) = made.iter().find(|(from, _)| from == old) && exec.run(&["set-option", "-p", "-t", new, start::MARK, mark]).await.is_ok() {
            key = Some(format!("{prefix}{new}"));
        }
        let project = s.project;
        if let Err(error) = store(app, move |tx| seat::lost(tx, &project, key.as_deref(), ops::now())).await {
            tracing::warn!(event = "boss.restored", %error);
        }
    }
    app.boss.soon();
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
