// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A project's Boss (`terminum-boss.md`): its seat's life (AC-318). The owner's presses write the store (seat.rs) and
//! wake the one beat here, which alone starts, restarts and ends a seat's agent; who calls from a seat is
//! roles/boss.rs's.

mod api;
pub(crate) mod seat;
pub(crate) mod start;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::{json, Value};
use tokio::sync::Notify;

pub use api::routes;

use self::seat::{Seat, State};
use crate::app::Shared;
use crate::dispatcher::screen::Screen;
use crate::inputs::Who;
use crate::restore_srv::Exec;
use crate::tasks::api::store;
use crate::tasks::ops;
use crate::tasks::store::DISPATCHER;
use crate::tmux::Server;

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
    quits: Mutex<HashMap<String, Instant>>,
}

impl Boss {
    /// The beat looks now: a press, a restore or a hook changed what it would do.
    pub fn soon(&self) {
        self.soon.notify_one();
    }

    fn holds_pane(&self, key: &str, project: &str) {
        self.panes.lock().insert(key.to_string(), project.to_string());
    }

    /// Whether `key` is the pane of a seat that is on, or whose agent is ending.
    pub fn holds(&self, key: &str) -> bool {
        self.panes.lock().contains_key(key)
    }

    /// A page's change of the projects that would take a seat out of its project, or its project from under it.
    pub fn may_change(&self, action: &str, key: &str, project: Option<&str>) -> Result<(), String> {
        let panes = self.panes.lock();
        match action {
            "add" | "remove" if panes.contains_key(key) => Err("That is the project's Boss: it stays in its project.".into()),
            "delete" if project.is_some_and(|p| panes.values().any(|of| of == p)) => Err("Its Boss is on: turn it off first.".into()),
            _ => Ok(()),
        }
    }

    /// The row of `project`'s seat; none where it never had a Boss.
    pub fn row(&self, project: &str) -> Option<Value> {
        self.rows.lock().get(project).cloned()
    }

    /// The seats as the store holds them; whether a row changed.
    pub(crate) fn took(&self, seats: &[Seat]) -> bool {
        *self.panes.lock() = seats.iter().filter(|s| s.state != State::Off).filter_map(|s| s.pane.clone().map(|key| (key, s.project.clone()))).collect();
        let asking = self.asking.lock();
        let rows: HashMap<String, Value> = seats.iter().filter(|s| s.state != State::Off || s.started > 0)
            .map(|s| (s.project.clone(), row(s, asking.contains(&s.project)))).collect();
        let mut held = self.rows.lock();
        let changed = *held != rows;
        *held = rows;
        changed
    }
}

/// The seat's row: its state, its pane, terminumd's words and the press they offer (AC-318).
fn row(s: &Seat, asks: bool) -> Value {
    let (says, press) = match s.state {
        State::Off => ("Boss is off".to_string(), Some("Turn on")),
        State::Ending => ("Boss is off · its agent is ending".into(), None),
        State::On if s.stopped => (format!("The Boss does not start: {}", s.cause.as_deref().unwrap_or("its agent ended")), Some("Restart")),
        State::On if asks && !s.heard => ("The Boss's agent asks something before it starts: answer in its terminal".into(), None),
        State::On if !s.heard || s.again.is_some() => ("The Boss is starting".into(), None),
        State::On => (String::new(), None),
    };
    json!({"state": match s.state { State::On => "on", State::Ending => "ending", State::Off => "off" }, "key": s.pane, "says": says, "press": press})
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
        (State::On, _) if s.stopped => Due::Nothing,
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
    if live.is_empty() {
        return Ok(false);
    }
    let panes = panes(&app.tmux.local).await;
    for s in &live {
        let seen = seen(s, &app.tmux.local, panes.as_deref());
        if let Err(error) = act(app, s, seen).await {
            tracing::warn!(event = "boss.seat", project = %s.project, %error);
        }
    }
    read(app).await?;
    Ok(true)
}

/// The seats as they stand, kept in memory; the pages hear of a row that changed.
async fn read(app: &Shared) -> Result<Vec<Seat>, String> {
    let seats = store(app, seat::all).await?;
    if app.boss.took(&seats) {
        crate::page::projects::tell(app);
    }
    Ok(seats)
}

/// The panes of this machine's own tmux: (ID, the seat's mark, its recorded exit); none while terminumd has not read
/// its list, a restore among that, whose panes have no keys yet.
async fn panes(server: &Server) -> Option<Vec<(String, String, String)>> {
    if !server.connected() || !server.list.with_told(|t| t.is_some_and(|t| t.ok && t.every.is_some())) {
        return None;
    }
    let rows = crate::idle_exit::ask(server, format!("list-panes -a -F '#{{pane_id}}\t#{{{}}}\t#{{@terminum-exit}}'", start::MARK)).await.ok()?;
    Some(rows.iter().filter_map(|row| {
        let mut f = row.split('\t').map(str::to_string);
        Some((f.next()?, f.next()?, f.next()?))
    }).collect())
}

fn seen(s: &Seat, server: &Server, panes: Option<&[(String, String, String)]>) -> Seen {
    let Some(panes) = panes else { return Seen::Unread };
    let its = |(id, mark, _): &&(String, String, String)| s.pane.as_deref() == Some(server.key(id).as_str()) && s.mark.as_deref() == Some(mark);
    panes.iter().find(its).map_or(Seen::Gone, |(.., exit)| Seen::Here { exit: exit.parse().ok() })
}

async fn act(app: &Shared, s: &Seat, seen: Seen) -> Result<(), String> {
    let place = s.pane.as_deref().filter(|_| matches!(seen, Seen::Here { .. })).and_then(|key| app.tmux.resolve(key));
    let within = STARTS_WITHIN / crate::dispatcher::scale();
    let due = due(s, seen, ops::now(), within);
    if !matches!(due, Due::Nothing | Due::Silent | Due::Quit) {      // those two come again at each look
        tracing::info!(event = "boss.seat", project = %s.project, due = ?due);
    }
    match (due, place) {
        (Due::Nothing, _) => Ok(()),
        (Due::Start { why, failed }, place) => again(app, s, place, &why, failed).await,
        (Due::Silent, Some((server, pane))) => {
            match crate::dispatcher::read_screen(&server, &pane, "claude").await {
                Ok(Screen::Asks) => {
                    app.boss.asking.lock().insert(s.project.clone());
                    return Ok(());
                }
                // the owner's draft stands in its box, or tmux does not answer: the next look judges
                Ok(Screen::Holds(_)) | Err(_) => return Ok(()),
                Ok(_) => {}
            }
            let why = "no session start was reported within a minute";
            again(app, s, Some((server, pane)), "its last start was silent", Some(why.into())).await
        }
        (Due::Quit, Some((server, pane))) => quit(app, s, &server, &pane).await,
        (Due::Drop, Some((server, pane))) if ending(app, s).await => start::marked(&server, &pane, s.mark.as_deref().unwrap_or(""), &format!("kill-pane -t {pane}")).await,
        (Due::Off { gone }, _) => {
            let project = s.project.clone();
            app.boss.quits.lock().remove(&project);
            store(app, move |tx| seat::off(tx, &project, gone, ops::now())).await
        }
        (Due::Silent | Due::Quit, None) | (Due::Drop, _) => Ok(()),
    }
}

/// Starts the agent, unless the start before it `failed` and was the third: then the owner hears it once, in a
/// critical report (AC-318). Nor when that start did not fail after all.
async fn again(app: &Shared, s: &Seat, place: Option<start::Place>, why: &str, failed: Option<String>) -> Result<(), String> {
    app.boss.asking.lock().remove(&s.project);
    if let Some(cause) = failed && fails(app, s, place.as_ref(), cause).await? {
        return Ok(());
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
            report(tx, &was.project, &cause, &screen)?;
        }
        Ok(stops)
    }).await?;
    if stopped == Some(true) {
        crate::reports::changed(app);
    }
    Ok(stopped != Some(false))
}

fn report(tx: &rusqlite::Transaction, project: &str, cause: &str, screen: &str) -> Result<(), String> {
    use crate::reports::record::{create, kind, role, New};
    let name = ops::project_place(tx, project)?.0;
    let fence = if screen.is_empty() { String::new() } else { format!("\n\nIts screen's last lines:\n\n````\n{}\n````", screen.replace("````", "")) };
    create(tx, New {
        project: project.into(), title: format!("The Boss of {name} does not start"), summary: cause.chars().take(200).collect(),
        body: format!("Three starts failed within 10 minutes, so terminum stopped trying. The last: {cause}.\n\nPress Restart in the Boss's row once its cause is gone.{fence}"),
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
    let front = front(server, pane).await;
    let holds = || may_quit(app, s, server, pane, &key, &front, at);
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

/// The program in front of a pane.
async fn front(server: &Server, pane: &str) -> String {
    crate::idle_exit::ask(server, format!("display -p -t {pane} '#{{pane_current_command}}'")).await.unwrap_or_default().concat()
}

/// Why the next key may not go; none: it may.
async fn may_quit(app: &Shared, s: &Seat, server: &Server, pane: &str, key: &str, was: &str, at: Instant) -> Option<String> {
    if !ending(app, s).await {
        return Some("the Boss was turned on again".into());
    }
    let row = crate::idle_exit::ask(server, format!("display -p -t {pane} '#{{{}}}\t#{{@terminum-exit}}\t#{{pane_in_mode}}'", start::MARK)).await.unwrap_or_default();
    if row.first().map(String::as_str) != Some(format!("{}\t\t0", s.mark.as_deref().unwrap_or("")).as_str()) {
        return Some("its pane is no more the seat's, its agent has ended, or it is in a tmux mode".into());
    }
    if was.is_empty() || front(server, pane).await != was {
        return Some("its agent no longer runs in front".into());
    }
    if crate::idle_exit::busy(app, key) {
        return Some("its agent is at work".into());
    }
    let screen = crate::dispatcher::read_screen(server, pane, "claude").await;
    if app.inputs.human_since(key, at) {
        return Some("a human typed in it meanwhile".into());
    }
    match screen {
        Ok(Screen::Empty) => None,
        Ok(_) => Some("its box is not empty".into()),
        Err(why) => Some(why),
    }
}

/// A hook of a seat's own agent: its session's start or a prompt says the start went well, and names the conversation
/// (AC-318).
pub fn heard(app: &Shared, key: &str, ev: &Value) {
    if !matches!(ev["event"].as_str(), Some("SessionStart" | "UserPromptSubmit")) || !app.boss.holds(key) {
        return;
    }
    let (a, key, session) = (app.clone(), key.to_string(), ev["session"].as_str().unwrap_or("").to_string());
    tokio::spawn(async move {
        match store(&a, move |tx| seat::heard(tx, &key, &session, ops::now())).await {
            Ok(true) => a.boss.soon(),
            Ok(false) => {}
            Err(error) => tracing::warn!(event = "boss.heard", %error),
        }
    });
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
