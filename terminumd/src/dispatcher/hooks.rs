// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What an agent's hook event means to its run (`terminum-dispatcher.md` AC-121 to AC-124): acted on
//! at once, written when it changes. A hook's fields are data: any process of the user can post one,
//! so only a shape-checked ID is kept, and its words are cleaned.

use std::future::Future;

use parking_lot::Mutex;
use serde_json::Value;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use super::runs::{self, Phase, Run};
use super::{move_all, move_one, store, Cause};
use crate::app::Shared;
use crate::plans::rules;
use crate::tasks::ops;
use crate::tmux::hookstate::Whose;

pub use crate::termtext::good_id;

/// Taking a first prompt and using a task tool prove the same start (AC-157), exactly once.
pub(super) fn accept(tx: &rusqlite::Transaction, r: &mut Run) -> Result<bool, String> {
    if !r.is_starting() || super::design_reviews::called_off(r) {
        return Ok(false);
    }
    r.state = Phase::Working;
    r.new_work();
    r.turn_starts();
    crate::boss::led::taken(tx, r.agent_session.as_deref())?;
    let agent = ops::pool_user(tx, &r.agent_id, &r.agent_name)?;
    for id in &r.ids {
        let task = ops::key_of(tx, id)?;
        ops::set_owner(tx, &task, &agent, ops::now())?;
        crate::tasks::schedules::taken(tx, &task)?;
    }
    move_all(tx, r, "IN PROGRESS", "The agent took it.")?;
    Ok(true)
}

/// Before a task tool changes status, accept its run in that transaction; the first hook's prompt stays
/// pending so its later acknowledgment can record the conversation without resetting the tool's work.
pub(crate) fn taking(tx: &rusqlite::Transaction, key: &str) -> Result<Vec<String>, String> {
    let Some(mut r) = runs::in_pane(tx, key)?.filter(|r| !r.ad_hoc()) else { return Ok(Vec::new()) };
    if !accept(tx, &mut r)? {
        return Ok(Vec::new());
    }
    runs::save(tx, &r)?;
    Ok(r.ids)
}

/// What the event changes in `r`: whether it moved the task, whether it was activity. `typed`: this
/// prompt is what terminum typed.
pub(super) fn apply(tx: &rusqlite::Transaction, r: &mut Run, ev: &Value, typed: bool) -> Result<(bool, bool), String> {
    let event = ev["event"].as_str().unwrap_or("");
    let session = ev["session"].as_str().filter(|s| good_id(s));
    let takes_prompt = event == "UserPromptSubmit" && ev["own"] != true && ev["received_boss"] != true
        && (r.is_starting() || r.prompt.as_deref().zip(ev["prompt"].as_str()).is_some_and(|(a, b)| super::same_prompt(a, b)));
    // Codex can report a new session at startup before it saves a conversation (AC-122).
    let confirms_session = if r.kind == "codex" {
        event == "UserPromptSubmit" && ev["agent"] == "codex"
    } else {
        event == "SessionStart" || takes_prompt
    };
    if confirms_session && let Some(id) = session && r.agent_session.as_deref() != Some(id) {
        r.agent_session = Some(id.to_string());
    }
    if event == "UserPromptSubmit" {
        // only its answer to a Boss's request for a report, one that its own work in the background goes on with too (terminum-boss.md AC-334)
        let of = |name: &str| ev[name].as_str().unwrap_or_default();
        r.report_turn = ev["received_report"] == true || ev["own"] == true && r.report_turn && crate::boss::reports::goes_on(tx, &r.project, (of("agent"), of("session")), of("turn"))?;
    }
    let mut moved = false;
    let mut active = !r.nudge_turn;                    // the turn our request started is no new work (AC-123)
    match event {
        "SessionStart" | "SessionEnd" => active = false,
        // the agent's own turn (a background task's end, another session's message, a wakeup it scheduled, as /hook
        // decided), or one a Boss's text began (terminum-boss.md AC-322): it works, no human asked for new work
        "UserPromptSubmit" if ev["own"] == true || ev["received_boss"] == true => r.turn_starts(),
        "UserPromptSubmit" if takes_prompt => {
            moved = accept(tx, r)?;
            r.prompt = None;
        }
        "UserPromptSubmit" if typed => active = false,
        "UserPromptSubmit" => {
            // a human's own prompt: new work (AC-122); to which of several finished tasks, it does not say
            active = true;
            r.new_work();
            r.turn_starts();
            if r.ids.len() == 1 || !r.open.is_empty() {
                for id in r.targets() {
                    // a manager's words are no human's: a commit held for the owner stays in the queue (terminum-boss.md AC-327)
                    if ev["received_manager"] == true && crate::integrate::held::keeps(tx, &ops::get(tx, id)?).is_err() {
                        continue;
                    }
                    moved |= super::press::bring_back(tx, id)?;
                    if r.status != "IN PROGRESS" {
                        move_one(tx, id, "IN PROGRESS", "Dispatcher moved it: new work in its session")?;
                        moved = true;
                    }
                }
            }
        }
        "Stop" => {
            r.turn_over();
            r.nudge_turn = false;
        }
        "StopFailure" => {
            r.turn_over();
            active = true;
            if !super::plan::finished(&r.status) && !r.report_turn {
                let why: String = rules::clean(ev["error"].as_str().unwrap_or("an error")).chars().take(60).collect();
                super::fail_task(tx, r, Cause::TurnFailed, &format!("The agent's turn failed: {why}"))?;
                moved = true;
            }
        }
        // its tools are work, in the turn our request started too: an agent gone back to work is not idle (AC-123)
        "PreToolUse" => {
            r.open_tools += 1;
            active = true;
        }
        "PostToolUse" | "PostToolUseFailure" => {
            r.open_tools = (r.open_tools - 1).max(0);
            active = true;
        }
        _ => {}
    }
    Ok((moved, active && !r.report_turn))
}

/// Hooks' events waiting for their turn: what comes first is applied first.
pub(super) struct Events {
    sender: UnboundedSender<(String, Value)>,
    waiting: Mutex<Option<UnboundedReceiver<(String, Value)>>>,
}

impl Default for Events {
    fn default() -> Events {
        let (sender, waiting) = unbounded_channel();
        Events { sender, waiting: Mutex::new(Some(waiting)) }
    }
}

pub(crate) fn queue(app: &Shared, key: String, event: Value) {
    if app.dispatcher.events.sender.send((key, event)).is_err() {
        super::acts::note(app, "Dispatcher could not queue an agent hook: its listener is closed.".into());
        tracing::error!(event = "dispatcher.hook_queue_closed");
    }
}

/// Pane `key`'s agent spoke: its run, if Dispatcher started it. A pane with none costs a lookup. Its subagents are
/// counted from their own events; only the main agent's events of its current turn change the run (AC-127). `sender`:
/// who typed its prompt.
pub fn heard(app: &Shared, key: &str, ev: &Value, whose: Whose, sender: &str) {
    let Some(run) = app.dispatcher.panes.lock().get(key).map(|p| p.run.clone()) else { return };
    app.dispatcher.heard_facts(key, ev);
    match whose {
        Whose::Main => {
            let mut event = ev.clone();
            event["received_run"] = run.into();
            event["received_boss"] = [crate::inputs::BOSS, crate::boss::reports::REPORT].contains(&sender).into();
            event["received_report"] = (sender == crate::boss::reports::REPORT).into();
            event["received_manager"] = (sender == crate::inputs::MANAGER).into();
            event["received_typed"] = (ev["event"] == "UserPromptSubmit" &&
                ev["prompt"].as_str().is_some_and(|p| app.dispatcher.was_typed(key, p))).into();
            queue(app, key.to_owned(), event);
        }
        Whose::Sub => app.dispatcher.touched(key, false),     // activity, and no more
        Whose::Stale => {}
    }
}

/// What one of the main agent's events does to its run.
async fn one_event(app: Shared, key: String, ev: Value) {
    let typed = ev["received_typed"] == true;
    let ev = std::sync::Arc::new(ev);
    let mut attempt = 0_u32;
    loop {
        match commit_event(&app, key.clone(), ev.clone(), typed).await {
            Ok(applied) => {
                if attempt != 0 && !applied {
                    tracing::warn!(event = "dispatcher.hook_obsolete", attempt);
                    super::acts::note(&app, "Dispatcher resumed delivery. The queued hook no longer applied to its original run.".into());
                } else if attempt != 0 {
                    tracing::info!(event = "dispatcher.hook_recovered", attempts = attempt + 1);
                    super::acts::note(&app, "Dispatcher recovered the queued hook and resumed event delivery.".into());
                }
                return;
            }
            Err(error) => {
                attempt = attempt.saturating_add(1);
                // Only a failed store transaction reaches here. All run and task writes rolled back.
                if attempt == 1 || attempt.is_multiple_of(30) {
                    tracing::warn!(event = "dispatcher.hook_retry", attempt, %error);
                    super::acts::note(&app, format!("Dispatcher could not save an agent hook. Later hooks are waiting while it retries. {error}"));
                }
                // A permanently invalid event must not block every project's hooks forever.
                if attempt >= 3 && !retryable_store(&error) {
                    tracing::error!(event = "dispatcher.hook_dropped", attempt, %error);
                    super::acts::note(&app, format!("Dispatcher could not apply the hook after {attempt} attempts. It skipped this event. {error}"));
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis((100_u64 << attempt.min(6)).min(5_000))).await;
            }
        }
    }
}

fn retryable_store(error: &str) -> bool {
    ["locked", "busy", "disk I/O error", "unable to open database file", "database or disk is full"]
        .iter().any(|reason| error.contains(reason))
}

async fn commit_event(app: &Shared, key: String, ev: std::sync::Arc<Value>, typed: bool) -> Result<bool, String> {
    if ev["event"] == "Tokens" {
        let a = app.clone();
        let (applied, counted) = store(app, move |tx| {
            if ev.get("round_reading").is_some() {
                return Ok((super::round_usage::record(tx, &key, &ev, ops::now())?, None));
            }
            let Some(models) = super::usage::by_model(&ev["tokens"]) else { return Ok((false, None)) };
            let Some(r) = runs::in_pane(tx, &key)? else { return Ok((false, None)) };
            if ev["received_run"].as_str().is_some_and(|id| id != r.id) { return Ok((false, None)); }
            let session = ev["session"].as_str().filter(|s| !s.is_empty());
            let counted = a.dispatcher.counted_in.lock().get(&r.id).cloned();
            let same = session.zip(counted.as_deref()).map(|(s, c)| s == c);
            let at = ops::now();
            super::usage::heard(tx, &r.id, &r.agent_id, &models, at, same)?;
            Ok((true, session.map(|s| (r.id, s.to_owned()))))
        }).await?;
        if let Some((id, session)) = counted {
            app.dispatcher.counted_in.lock().insert(id, session);
        }
        return Ok(applied);
    }
    if ev["own"] == true {
        crate::boss::lives::caught_up(app).await?;      // how the turn before it ended for the project's Boss
    }
    let ended = ev["event"] == "SessionEnd" && ev["reason"] != "clear";
    let k = key.clone();
    let done = store(app, move |tx| {
        let Some(mut r) = runs::in_pane(tx, &k)? else { return Ok(None) };
        if ev["received_run"].as_str().is_some_and(|id| id != r.id) { return Ok(None); }
        let was = r.clone();
        let (moved, active) = apply(tx, &mut r, &ev, typed)?;
        if r != was {
            runs::save(tx, &r)?;
        }
        let changed = moved || r.agent_session != was.agent_session;
        Ok(Some((r, changed, active)))
    }).await?;
    let Some((r, moved, active)) = done else { return Ok(false) };
    if active { app.dispatcher.touched(&key, false); }
    if moved { super::told_all(app, &r); }
    if ended { app.dispatcher.soon.notify_one(); }
    Ok(true)
}

/// Each item in its turn; one that panics goes to `panicked` and takes no other with it.
async fn in_turn<T, F: Future<Output = ()> + Send + 'static>(mut items: UnboundedReceiver<T>, work: impl Fn(T) -> F, panicked: impl Fn(tokio::task::JoinError)) {
    while let Some(item) = items.recv().await {
        if let Err(e) = tokio::spawn(work(item)).await {
            panicked(e);
        }
    }
}

/// Hooks' events, one at a time (AC-131): a Stop never overtakes the prompt before it.
pub async fn hearing(app: Shared) {
    let Some(events) = app.dispatcher.events.waiting.lock().take() else { return };
    let told = app.clone();
    in_turn(events, move |(key, ev)| one_event(app.clone(), key, ev), move |e| {
        tracing::error!(event = "dispatcher.panic", error = %e);
        super::acts::note(&told, "Dispatcher could not take an agent's event: see terminumd's log. It goes on with the next.".to_string());
    }).await;
}

#[cfg(test)]
#[path = "hooks_order_tests.rs"]
mod order_tests;

#[cfg(test)]
#[path = "hooks_own_tests.rs"]
mod own_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::store::{Store, HUMAN};
    use std::sync::Arc;
    use std::time::Duration;

    #[tokio::test]
    async fn ac131_a_slow_event_is_not_overtaken_by_the_next() {
        let (sender, items) = unbounded_channel();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        for item in [("Prompt", 40), ("Stop", 0)] {
            sender.send(item).unwrap();
        }
        drop(sender);
        in_turn(items, move |(name, wait)| {
            let log = log.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(wait)).await;
                log.lock().push(name);
            }
        }, |e| panic!("{e}")).await;
        assert_eq!(*seen.lock(), vec!["Prompt", "Stop"]);
    }

    #[tokio::test]
    async fn ac131_a_panic_is_said_and_takes_only_its_own_event() {
        let (sender, items) = unbounded_channel();
        let (seen, said) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(0)));
        let (log, count) = (seen.clone(), said.clone());
        for item in [true, false] {
            sender.send(item).unwrap();
        }
        drop(sender);
        in_turn(items, move |bad| {
            let log = log.clone();
            async move {
                assert!(!bad, "a test's own panic");
                log.lock().push(bad);
            }
        }, move |_| *count.lock() += 1).await;
        assert_eq!(*seen.lock(), vec![false]);
        assert_eq!(*said.lock(), 1);
    }

    #[test]
    fn ac122_a_humans_prompt_restores_an_archived_target_even_if_already_in_progress() {
        let s = Store::open(crate::testutil::fresh_dir("hooks-archive").join("kanban.sqlite"));
        for status in ["DONE", "FAILED", "WAIT FOR HUMAN", "IN PROGRESS"] {
            s.with(|tx| {
                let t = ops::create(tx, HUMAN, ops::NewTask { title: "archived".into(), ..Default::default() }, 1)?;
                ops::move_to(tx, HUMAN, &t.id, status, 2)?;
                ops::archive(tx, HUMAN, &t.id, true, 3)?;
                let mut r = Run { state: Phase::Working, ids: vec![t.id.clone()], status: status.into(), ..Default::default() };
                // "own" as /hook decides it (messages::own)
                let prompt = |text: &str| serde_json::json!({"event": "UserPromptSubmit", "prompt": text, "own": crate::messages::injected(text)});
                let history = ops::history(tx, &t.id)?;
                for (text, typed) in [("Dispatcher's prompt", true), ("<task-notification>an agent's turn", false)] {
                    assert!(!apply(tx, &mut r, &prompt(text), typed)?.0);
                    assert_eq!(ops::history(tx, &t.id)?, history, "no human asked for new work");
                    assert!(ops::get(tx, &t.id)?.archived_at.is_some());
                }
                assert!(apply(tx, &mut r, &prompt("Please fix this too"), false)?.0, "the board must hear the restoration");
                let restored = ops::get(tx, &t.id)?;
                assert_eq!(restored.status, "IN PROGRESS");
                assert!(restored.archived_at.is_none(), "new work must be on the board: {status}");
                let history = ops::history(tx, &t.id)?;
                assert_eq!(history.as_array().unwrap().iter().filter(|e| e["kind"] == "archive").count(), 2, "one archive, one return");
                r.status = "IN PROGRESS".into();
                assert!(!apply(tx, &mut r, &prompt("More detail"), false)?.0, "a visible task needs no extra refresh");
                assert_eq!(ops::history(tx, &t.id)?, history, "no repeated restore or move");
                Ok(())
            }).unwrap();
        }
    }

    #[test]
    fn ac122_a_humans_prompt_restores_only_the_runs_open_targets() {
        let s = Store::open(crate::testutil::fresh_dir("hooks-archive-many").join("kanban.sqlite"));
        s.with(|tx| {
            let mut ids = Vec::new();
            for status in ["DONE", "WAIT FOR HUMAN", "WAIT FOR HUMAN"] {
                let t = ops::create(tx, HUMAN, ops::NewTask { title: "archived".into(), ..Default::default() }, 1)?;
                ops::move_to(tx, HUMAN, &t.id, status, 2)?;
                ops::archive(tx, HUMAN, &t.id, true, 3)?;
                ids.push(t.id);
            }
            let prompt = serde_json::json!({"event": "UserPromptSubmit", "prompt": "Go on"});
            let mut r = Run { state: Phase::Working, ids: ids.clone(), status: "DONE".into(), ..Default::default() };
            assert!(!apply(tx, &mut r, &prompt, false)?.0, "several finished tasks are ambiguous");
            assert!(ids.iter().all(|id| ops::get(tx, id).unwrap().archived_at.is_some()));
            r.open = ids[1..].to_vec();
            r.status = "WAIT FOR HUMAN".into();
            assert!(apply(tx, &mut r, &prompt, false)?.0);
            assert!(ops::get(tx, &ids[0])?.archived_at.is_some(), "the finished task stays archived");
            for id in &r.open {
                let t = ops::get(tx, id)?;
                assert!(t.archived_at.is_none());
                assert_eq!(t.status, "IN PROGRESS");
            }
            Ok(())
        }).unwrap();
    }

    #[test]
    fn ac122_an_agents_own_turn_starts_a_turn_but_is_no_new_work() {
        let s = Store::open(crate::testutil::fresh_dir("hooks-injected").join("kanban.sqlite"));
        s.with(|tx| {
            let mut r = runs::Run { state: Phase::Working, turn_ended: true, nudged: 1, ..Default::default() };
            let prompt = |p: &str| serde_json::json!({"agent": "claude", "event": "UserPromptSubmit", "prompt": p});
            let own = serde_json::json!({"agent": "claude", "event": "UserPromptSubmit", "prompt": "<task-notification>\n<task-id>b1</task-id>", "own": true});
            let (moved, _) = apply(tx, &mut r, &own, false)?;
            assert_eq!((moved, r.turn_ended, r.nudged), (false, false, 1), "its clocks go on");
            apply(tx, &mut r, &prompt("and now this"), false)?;
            assert_eq!(r.nudged, 0, "a human's prompt is new work: its requests count anew");
            Ok(())
        }).unwrap();
    }

    #[test]
    fn ac123_the_turn_the_request_started_is_activity_once_it_uses_tools() {
        let s = Store::open(crate::testutil::fresh_dir("hooks-nudge").join("kanban.sqlite"));
        s.with(|tx| {
            let mut r = runs::Run { state: Phase::Working, turn_ended: true, nudged: 1, nudge_turn: true, ..Default::default() };
            let ev = |event: &str| serde_json::json!({"agent": "claude", "event": event, "tool": "Bash: make"});
            let (_, active) = apply(tx, &mut r, &serde_json::json!({"agent": "claude", "event": "UserPromptSubmit", "prompt": "[terminum Dispatcher] T-1"}), true)?;
            assert!(!active, "the request itself starts no clock anew");
            assert!(apply(tx, &mut r, &ev("PreToolUse"), false)?.1 && apply(tx, &mut r, &ev("PostToolUse"), false)?.1, "it went back to work");
            assert!(r.nudged == 1 && r.nudge_turn, "its turn goes on: no new request is due before its Stop");
            apply(tx, &mut r, &ev("Stop"), false)?;
            assert!(!r.nudge_turn, "its Stop ends the request's turn: the next quiet stop may be asked about (AC-123)");
            Ok(())
        }).unwrap();
    }

    /// TERM-34, across the hooks' record, Dispatcher and the plans: a subagent's failure and prompt, a late tool and a
    /// late Stop of an older turn leave the main run, its task and its plan as the main agent left them.
    #[tokio::test]
    async fn ac127_only_the_main_agents_events_of_its_turn_move_its_run_task_and_plan() {
        let (root, mut app) = crate::testutil::app("hooks-whose");
        std::sync::Arc::get_mut(&mut app).unwrap().tasks = Arc::new(Store::open(root.join("kanban.sqlite")));
        let server = app.tmux.local.clone();
        server.set_panes(std::collections::HashMap::from([("%1".to_string(), "main".to_string())]));
        let key = server.key("%1");
        let (run, task) = app.tasks.with(|tx| {
            let t = crate::tasks::ops::create(tx, HUMAN, crate::tasks::ops::NewTask { title: "one".into(), ..Default::default() }, 1)?;
            let like = runs::Run { agent_id: "a".into(), kind: "claude".into(), command: "claude".into(), folder: "/srv".into(), project: "default".into(), ..Default::default() };
            let id = runs::add(tx, &like, std::slice::from_ref(&t.key), Default::default(), 1)?;
            app.dispatcher.pane_opened(tx, &id, &key)?;
            runs::change(tx, &id, |r| r.state = Phase::Working)?;
            Ok((id, t.key))
        }).unwrap();
        let mut events = app.dispatcher.events.waiting.lock().take().unwrap();
        let ev = |name: &str, extra: Value| {
            let mut v = serde_json::json!({"agent": "claude", "event": name, "pane": "%1", "session": "s1"});
            v.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
            v
        };
        let done = serde_json::json!({"op": "all", "items": [{"text": "the main plan", "status": "completed"}]});
        for e in [
            ev("UserPromptSubmit", serde_json::json!({"turn": "p1", "prompt": "fix it", "cwd": "/srv"})),
            ev("PostToolUse", serde_json::json!({"turn": "p1", "tool": "TodoWrite", "plan": done})),
            ev("SubagentStart", serde_json::json!({"turn": "p1", "sub": "a1"})),
            ev("UserPromptSubmit", serde_json::json!({"turn": "p1", "sub": "a1", "prompt": "the child's own", "cwd": "/srv"})),
            ev("StopFailure", serde_json::json!({"turn": "p1", "sub": "a1", "error": "rate_limit"})),
        ] {
            crate::sock::hook_on(app.clone(), Some(server.clone()), e).await;
        }
        while let Ok((k, e)) = events.try_recv() {
            one_event(app.clone(), k, e).await;
        }
        let read = || app.tasks.with(|tx| Ok((runs::by_id(tx, &run)?, crate::tasks::ops::get(tx, &task)?.status))).unwrap();
        let (r, status) = read();
        assert_eq!(status, "IN PROGRESS", "the child's failure is its own");
        assert!(!r.turn_ended);
        assert_eq!(app.plans.details(&key, false, 2).map(|d| d.items.len()), Some(1), "the child's prompt starts no turn: the finished plan stays");
        for e in [
            ev("Stop", serde_json::json!({"turn": "p1"})),
            ev("PreToolUse", serde_json::json!({"turn": "p1", "tool": "Bash: ls"})),
            ev("UserPromptSubmit", serde_json::json!({"turn": "p2", "prompt": "and now this", "cwd": "/srv"})),
            ev("Stop", serde_json::json!({"turn": "p1"})),
        ] {
            crate::sock::hook_on(app.clone(), Some(server.clone()), e).await;
        }
        while let Ok((k, e)) = events.try_recv() {
            one_event(app.clone(), k, e).await;
        }
        let (r, status) = read();
        assert_eq!((r.turn_ended, r.open_tools, status.as_str()), (false, 0, "IN PROGRESS"), "p2 goes on: the late tool and Stop of p1 are no part of it");
        assert!(app.hooks.working(&key));
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn ac131_a_walk_before_or_after_a_window_opens_keeps_its_pane() {
        let store = Store::open(crate::testutil::fresh_dir("hooks-panes").join("kanban.sqlite"));
        let d = crate::dispatcher::Dispatcher::default();
        let run = store.with(|tx| {
            let t = crate::tasks::ops::create(tx, HUMAN, crate::tasks::ops::NewTask { title: "one".into(), ..Default::default() }, 1)?;
            let like = runs::Run { agent_id: "a".into(), kind: "claude".into(), command: "claude".into(), folder: "/srv".into(), project: "default".into(), ..Default::default() };
            runs::add(tx, &like, std::slice::from_ref(&t.key), Default::default(), 1)
        }).unwrap();
        store.with(|tx| d.read_runs(tx)).unwrap();
        assert!(!d.has_run("%7"), "no pane yet");
        store.with(|tx| d.pane_opened(tx, &run, "%7")).unwrap();
        assert!(d.has_run("%7"), "a walk that read first has come and gone");
        store.with(|tx| d.read_runs(tx)).unwrap();
        assert!(d.has_run("%7"), "a walk that reads after it sees it in the store");
        store.with(|tx| runs::change(tx, &run, |r| r.state = Phase::Closed).map(drop)).unwrap();
        store.with(|tx| d.read_runs(tx)).unwrap();
        assert!(!d.has_run("%7"), "over: its hooks cost nothing again");
    }
}
