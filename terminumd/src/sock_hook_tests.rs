// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The socket's /hook: whose an event is, what it changes, what its answer asks of the hook.

use super::*;
use crate::dispatcher::{By, Typed};

/// Pane %1's event of Claude Code, with `extra`'s fields.
fn ev(event: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut v = json!({"agent": "claude", "event": event, "pane": "%1", "session": "s1", "cwd": "/Users/alex/api"});
    v.as_object_mut().unwrap().extend(extra.as_object().cloned().unwrap_or_default());
    v
}

#[test]
fn hook_dispatch_waits_before_accepting_identity_or_mutating_plans() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let _entered = rt.enter();
    let (root, app) = crate::testutil::app("hook-dispatch-order");
    let server = app.tmux.local.clone();
    server.set_panes(std::collections::HashMap::from([("%1".to_string(), "main".to_string())]));
    let key = server.key("%1");
    let serial = app.hooks.dispatch.lock();
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let a = app.clone();
    let worker = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        started_tx.send(()).unwrap();
        let response = rt.block_on(hook_on(a, Some(server), json!({"agent": "claude", "event": "UserPromptSubmit",
            "pane": "%1", "session": "new", "plan": {"op": "all", "items": [{"text": "current"}]}})));
        done_tx.send(response.status()).unwrap();
    });
    started_rx.recv().unwrap();
    let blocked = done_rx.recv_timeout(std::time::Duration::from_millis(50)).is_err();
    let untouched = app.plans.details(&key, false, 2).is_none() && !app.hooks.working(&key);
    drop(serial);
    worker.join().unwrap();
    assert!(blocked && untouched, "hook acceptance and side effects bypassed dispatch serialization");
    assert_eq!(app.plans.details(&key, false, 2).unwrap().items[0].text, "current");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// AC-153: the hook is asked for the agent's command line at a start or a prompt until one came, then never.
#[tokio::test]
async fn ac153_the_command_line_is_asked_for_once_a_session() {
    let (root, app) = crate::testutil::app("hook-argv");
    let server = app.tmux.local.clone();
    server.set_panes(std::collections::HashMap::from([("%1".to_string(), "main".to_string())]));
    let key = server.key("%1");
    let post = |v: serde_json::Value| hook_on(app.clone(), Some(server.clone()), v);
    let asked = |r: Response| async move {
        let body = axum::body::to_bytes(r.into_body(), 1 << 16).await.unwrap();
        serde_json::from_slice::<serde_json::Value>(&body).ok().is_some_and(|v| v["argv"] == true)
    };
    assert!(asked(post(ev("SessionStart", json!({}))).await).await, "a start asks");
    assert!(!asked(post(ev("PreToolUse", json!({"tool": "Bash"}))).await).await, "a tool's event never does");
    assert!(!asked(post(ev("UserPromptSubmit", json!({"sub": "a1", "prompt": "x"}))).await).await, "nor a subagent's prompt");
    assert_eq!(post(ev("Argv", json!({"session": "other", "argv": "claude --theirs"}))).await.status(), StatusCode::NO_CONTENT);
    assert!(asked(post(ev("UserPromptSubmit", json!({"prompt": "go"}))).await).await, "another session's line is not its: asked again");
    post(ev("Argv", json!({"argv": "claude --model opus"}))).await;
    assert!(!asked(post(ev("UserPromptSubmit", json!({"prompt": "on"}))).await).await, "once it came, never again");
    assert_eq!(app.hooks.started(&key).unwrap().launch.argv, "claude --model opus");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// AC-97: a Stop with a plan item in progress is answered with the question and held back: the turn goes on
/// until the agent ends it again, or its hook says the question never reached it.
#[tokio::test]
async fn ac97_a_stop_with_an_item_in_progress_is_asked_about_and_held_back() {
    let (root, app) = crate::testutil::app("hook-stop-plan");
    let server = app.tmux.local.clone();
    server.set_panes(std::collections::HashMap::from([("%1".to_string(), "main".to_string())]));
    let key = server.key("%1");
    let post = |v: serde_json::Value| hook_on(app.clone(), Some(server.clone()), v);
    let question = |r: Response| async move {
        let body = axum::body::to_bytes(r.into_body(), 1 << 16).await.unwrap();
        serde_json::from_slice::<serde_json::Value>(&body).ok().and_then(|v| v["close_plan"].as_str().map(str::to_string))
    };
    let plan = |last: &str| json!({"plan": {"op": "all", "items": [{"text": "write", "status": "completed"}, {"text": "report", "status": last}]}});
    post(ev("UserPromptSubmit", json!({"prompt": "go"}))).await;
    post(ev("PostToolUse", plan("in_progress"))).await;
    let text = question(post(ev("Stop", json!({"stop_check": true}))).await).await.expect("asked");
    assert!(text.contains("1 item in progress (1 of 2 completed)"), "{text}");
    assert!(app.hooks.working(&key) && !app.hooks.turn_over(&key), "the Stop is held back: the turn goes on");
    // the agent closes its plan and ends its turn again
    post(ev("PostToolUse", plan("completed"))).await;
    assert_eq!(question(post(ev("Stop", json!({"stop_check": true, "stop_active": true}))).await).await, None);
    assert!(app.hooks.turn_over(&key), "its second Stop ends the turn");
    assert_eq!(app.plans.row(&key, false, u64::MAX).map(|r| r.pct), Some(100));
    // a question that never reached the agent: the hook's final Stop ends the turn, once
    post(ev("UserPromptSubmit", json!({"prompt": "more"}))).await;
    post(ev("PostToolUse", plan("in_progress"))).await;
    assert!(question(post(ev("Stop", json!({"stop_check": true}))).await).await.is_some());
    assert!(!app.hooks.turn_over(&key));
    post(ev("Stop", json!({"stop_check": true, "final": true}))).await;
    assert!(app.hooks.turn_over(&key), "the held Stop is applied");
    // a turn that went on for the question and was cut off: the user's next prompt ends it first
    post(ev("UserPromptSubmit", json!({"prompt": "once more"}))).await;
    post(ev("PostToolUse", json!({"plan": {"op": "all", "items": [{"text": "land", "status": "in_progress"}]}}))).await;
    assert!(question(post(ev("Stop", json!({"stop_check": true}))).await).await.is_some());
    assert!(!app.hooks.take_ended(&key), "held: no turn's end to tell");
    post(ev("SessionEnd", json!({}))).await;
    assert!(app.plans.overtaken(&key, &ev("SessionEnd", json!({}))).is_none(), "the held Stop was applied before the session's end");
    // a hook in the background (an older install) is never asked: its Stop ends the turn at once
    post(ev("UserPromptSubmit", json!({"prompt": "again"}))).await;
    post(ev("PostToolUse", plan("in_progress"))).await;
    post(ev("PostToolUse", plan("in_progress"))).await;
    assert_eq!(question(post(ev("Stop", json!({}))).await).await, None);
    assert!(app.hooks.turn_over(&key));
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn rejected_session_events_have_no_plan_or_turn_side_effects() {
    let (root, app) = crate::testutil::app("stale-hook-side-effects");
    let server = app.tmux.local.clone();
    server.set_panes(std::collections::HashMap::from([("%1".to_string(), "main".to_string())]));
    let key = server.key("%1");
    app.hooks.apply_event(&key, &json!({"agent": "claude", "event": "UserPromptSubmit", "session": "new"}), std::time::Instant::now());
    app.plans.hook(&key, "claude", Some("new"), &json!({"op": "all", "items": [{"text": "current"}]}), 1);
    for event in ["PostToolUse", "SessionEnd"] {
        let response = hook_on(app.clone(), Some(server.clone()), json!({"agent": "claude", "event": event,
            "pane": "%1", "session": "old", "plan": {"op": "all", "items": [{"text": "stale"}]}})).await;
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        assert_eq!(app.plans.details(&key, false, 2).unwrap().items[0].text, "current");
        assert!(app.hooks.working(&key));
        assert!(!app.hooks.take_ended(&key));
    }
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn ac90_an_agents_own_turns_and_a_subagents_prompts_are_no_ones_messages() {
    let (root, mut app) = crate::testutil::app("hook-injected");
    std::sync::Arc::get_mut(&mut app).unwrap().tasks = std::sync::Arc::new(crate::tasks::store::Store::open(root.join("kanban.sqlite")));
    let server = app.tmux.local.clone();
    server.set_panes(std::collections::HashMap::from([("%1".to_string(), "main".to_string())]));
    let key = server.key("%1");
    let human = || app.inputs.human_since(&key, std::time::Instant::now() - std::time::Duration::from_secs(60));
    let prompt = |p: &str, sub: Option<&str>| json!({"agent": "claude", "event": "UserPromptSubmit", "pane": "%1", "session": "s1",
        "cwd": "/Users/alex/api", "prompt": p, "sub": sub});
    for (p, sub) in [("<task-notification>\n<task-id>b1</task-id>", None), ("the child's own", Some("a1"))] {
        hook_on(app.clone(), Some(server.clone()), prompt(p, sub)).await;
        assert!(!human(), "no human typed {p}");
    }
    hook_on(app.clone(), Some(server.clone()), prompt("fix the <task-notification> parser", None)).await;
    assert!(human());
    let kept = || app.tasks.with(|tx| crate::messages::nth_of_folder(tx, "local", "/Users/alex/api", 0)).unwrap();
    for _ in 0..300 {
        if kept().0 > 0 { break }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let (n, last) = kept();
    assert_eq!((n, last.unwrap()["text"].as_str().map(str::to_string)), (1, Some("fix the <task-notification> parser".into())));
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn ac147_a_message_keeps_its_session_s_tasks_and_a_manager_s_is_the_manager_s() {
    let (root, mut app) = crate::testutil::app_with_tasks("hook-message-who");
    let server = app.tmux.local.clone();
    server.set_panes(std::collections::HashMap::from([("%1".to_string(), "main".to_string())]));
    let key = server.key("%1");
    // typed by the terminumd before this one
    let before = Typed::load(root.join("typed-prompts.json"));
    before.remember(By::Manager, &key, "review the diff\nand say what is left");
    before.remember(By::Manager, "tmux:local:other:%9", "go on");
    before.save();
    std::sync::Arc::get_mut(&mut app).unwrap().sent = crate::sent::Sent::new(root.join("sessions"), Typed::load(root.join("typed-prompts.json")));
    app.tasks.with(|tx| {
        use crate::tasks::ops::{self, NewTask};
        crate::tasks::slugs::fill(tx)?;
        for (title, status) in [("here", "IN PROGRESS"), ("done here", "DONE"), ("elsewhere", "IN PROGRESS")] {
            let id = ops::create(tx, crate::tasks::store::HUMAN, NewTask { title: title.into(), text: "body".into(), ..Default::default() }, 1)?.id;
            let session = if title == "elsewhere" { "tmux:local:other:%9" } else { key.as_str() };
            tx.execute("UPDATE tasks SET session_key = ?1, status = ?2 WHERE slug = ?3", (session, status, &id)).map_err(ops::sql)?;
        }
        crate::tasks::users::agent_named(tx, crate::inputs::MANAGER.into(), "Manager").map(drop)
    }).unwrap();
    let prompt = |p: &str| json!({"agent": "claude", "event": "UserPromptSubmit", "pane": "%1", "session": "s1", "cwd": "/Users/alex/api", "prompt": p});
    let kept = |n: usize| app.tasks.with(|tx| crate::messages::nth_of_folder(tx, "local", "/Users/alex/api", n)).unwrap();
    let wait = |n: usize| async move {
        for _ in 0..300 {
            if kept(0).0 >= n { break }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        kept(0).1.unwrap()
    };
    // a busy agent says a prompt at its turn's end: what a manager typed waits for it, blanks aside, once
    hook_on(app.clone(), Some(server.clone()), prompt("go on")).await;
    let first = wait(1).await;
    assert_eq!((first["sender"].as_str(), first["tasks"].clone()), (Some("human"), json!(["TASK-1"])), "typed into another pane: the human's here; its tasks not done");
    hook_on(app.clone(), Some(server.clone()), prompt("review the diff\n and say what is left")).await;
    assert_eq!(wait(2).await["sender"], "manager");
    let again = |typed: &Typed| typed.has(By::Manager, &key, "review the diff\nand say what is left", false);
    assert!(!again(&app.sent.typed), "once: the same words typed again are the human's");
    let next = || Typed::load(root.join("typed-prompts.json"));
    tokio::time::timeout(std::time::Duration::from_secs(10), async { while again(&next()) { tokio::time::sleep(std::time::Duration::from_millis(10)).await; } }).await.expect("over a restart too");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn ac92_a_session_that_takes_a_message_goes_to_its_projects_top() {
    let (root, app) = crate::testutil::app("hook-to-top");
    let server = app.tmux.local.clone();
    server.set_panes(std::collections::HashMap::from([("%1".to_string(), "main".to_string()), ("%2".to_string(), "main".to_string())]));
    let (a, b) = (server.key("%1"), server.key("%2"));
    let p1 = app.projects.lock().add_new(&a, None, None, "/Users/alex/api".into()).unwrap();
    app.projects.lock().add_to(&b, &p1, None).unwrap();
    let prompt = |pane: &str, p: &str| json!({"agent": "claude", "event": "UserPromptSubmit", "pane": pane, "session": "s1", "prompt": p});
    let members = || app.projects.lock().of(&a).unwrap().members.clone();
    hook_on(app.clone(), Some(server.clone()), prompt("%2", "<task-notification>\n<task-id>b1</task-id>")).await;
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(members(), [a.clone(), b.clone()], "the agent's own turn is no message: nothing moves");
    hook_on(app.clone(), Some(server.clone()), prompt("%2", "fix the tests")).await;
    for _ in 0..300 {
        if members()[0] == b { break }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(members(), [b, a], "a message raises its session");
    drop(app);
    std::fs::remove_dir_all(root).unwrap();
}

/// AC-285 (TERM-1488): a main agent's start and prompt are applied within the hook client's budget however late
/// tmux answers; the program in front is bound to its agent once tmux names it.
#[tokio::test]
async fn ac285_a_slow_tmux_never_holds_a_start_or_a_prompt() {
    let Some(tm) = crate::testutil::Tmux::start("hook-slow-front", (80, 24), "sleep 600") else { return };
    let pane = tm.read(&["display", "-p", "-t", "main", "#{pane_id}"]).trim().to_string();
    let link = crate::tmux::server::Link::Local { tmux: crate::config::find_program("tmux", "TM_TMUX").unwrap(), socket: tm.socket.clone(), conf: "/dev/null".into() };
    let (root, app) = crate::testutil::app_linked("hook-slow-front", link);
    let server = app.tmux.local.clone();
    server.sync_clients(&["main".into()]).unwrap();
    let wait = std::time::Duration::from_secs(6);
    tokio::time::timeout(wait, async {
        while !server.connected() { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        crate::lists::refresh_server(&app, &server).await;
    }).await.expect("tmux connected");
    let key = server.key(&pane);
    // the hook client's budget (cli/hook.rs) past which it closes the connection and the handler is dropped
    let budget = std::time::Duration::from_millis(150);
    let post = |event: &str| hook_on(app.clone(), Some(server.clone()), json!({"agent": "claude", "event": event,
        "pane": pane, "session": "s1", "turn": "t1", "front": "vim"}));
    for event in ["SessionStart", "UserPromptSubmit"] {
        // tmux answers nothing for a second: a slow spell, a host over ssh
        let s = server.clone();
        let held = tokio::spawn(async move { s.run("run-shell 'sleep 1'").await });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        tokio::time::timeout(budget, post(event)).await.unwrap_or_else(|_| panic!("{event} waited for tmux"));
        assert!(app.hooks.has(&key), "{event} applied");
        assert_eq!(app.hooks.agent_in_front(&key, "sleep"), None, "{event}: tmux has not named the program yet, the sender's word is not taken");
        assert_eq!(app.hooks.agent_in_front(&key, "vim"), None, "{event}: never the sender's program");
        tokio::time::timeout(wait, async {
            while app.hooks.agent_in_front(&key, "sleep").is_none() { tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
        }).await.unwrap_or_else(|_| panic!("{event}: tmux's answer binds the program in front"));
        held.await.unwrap().unwrap();
        app.hooks.found_front(&key, "claude", "s1", "");   // unbound again for the next event
    }
    assert!(app.hooks.working(&key), "the prompt's turn is working");
    drop((app, server));
    drop(tm);
    std::fs::remove_dir_all(root).unwrap();
}

/// terminum-remote.md AC-84: what the helper of v0.36 to v0.39 posts, recorded from its binary. A host keeps such
/// a helper's link, so these bodies are taken for as long as its words are (runlink.rs `UP`).
#[test]
fn ac84_an_older_helpers_events_and_calls_are_taken() {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let root = rt.block_on(older_helper());
    // a call that changes the plan leaves its write to a blocking thread (plans::save): the runtime's end waits for it
    drop(rt);
    std::fs::remove_dir_all(root).unwrap();
}

/// The older helper's posts and calls; the test's folder, to remove once nothing of its runtime runs.
async fn older_helper() -> std::path::PathBuf {
    let (root, app) = crate::testutil::app_with_tasks("hook-older");
    let link = crate::tmux::server::Link::Ssh { ssh: "unused".into(), args: vec!["alex@devbox.example".into()] };
    let server = crate::tmux::Server::new("devbox", "default", link, app.changed.clone());
    app.tmux.add_host(server.clone());
    server.set_panes(std::collections::HashMap::from([("%1".to_string(), "main".to_string())]));
    let key = server.key("%1");
    let parsed = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
    let post = |s: &str| hook_on(app.clone(), Some(server.clone()), parsed(s));
    let call = |s: &str| crate::agentapi::agent_on(app.clone(), Some(server.clone()), parsed(s), None);
    let at = r#""pane": "%1", "socket": "default", "socket_path": "/tmp/tmux-1000/default""#;
    post(&format!(r#"{{"agent": "claude", "cwd": "/home/alex/api", "event": "UserPromptSubmit", "prompt": "go on", "round_usage": true, "session": "s1", "turn": "p1", {at}}}"#)).await;
    assert!(app.hooks.working(&key), "a prompt begins its turn");
    let probed = call(&format!(r#"{{"args": {{}}, "tool": "probe", {at}}}"#)).await;
    assert_eq!(probed["error"], false, "{probed:?}");
    let said = call(&format!(r#"{{"args": {{"items": [{{"status": "in_progress", "text": "one"}}]}}, "tool": "update_session_plan", {at}}}"#)).await;
    assert_eq!(said["error"], false, "{said:?}");
    assert_eq!(app.plans.details(&key, false, 2).unwrap().items[0].text, "one");
    let stop = post(&format!(r#"{{"agent": "claude", "cwd": "/home/alex/api", "event": "Stop", "round_usage": true, "session": "s1", "turn": "p1", {at}}}"#)).await;
    assert_eq!(stop.status(), StatusCode::NO_CONTENT, "never held back: this helper cannot carry the plan's question");
    assert!(!app.hooks.working(&key), "its Stop ends the turn");
    drop(app);
    root
}
