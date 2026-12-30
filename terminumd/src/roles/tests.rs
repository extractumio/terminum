// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Who is a manager and what each role may run (terminum-agents.md AC-174 to AC-181).

#[path = "queue_tests.rs"]
mod queue_tests;
#[path = "move_tests.rs"]
mod move_tests;

use serde_json::json;

use super::*;
use crate::dispatcher::runs::{Phase, Run};
use crate::tasks::ops::{self, sql, NewTask};
use crate::tasks::store::HUMAN;

pub(crate) const MANAGER: &str = "tmux:local:t:%1";
pub(crate) const WORKER: &str = "tmux:local:t:%2";
const PLAIN: &str = "tmux:local:t:%3";

/// A run of the pool's agent `a` in pane `key`, working: + Session's with no `task`.
fn run_in(tx: &Transaction, key: &str, project: &str, task: Option<&str>) -> String {
    let like = Run { agent_id: "a1".into(), agent_name: "Opus".into(), kind: "claude".into(), command: "claude".into(), folder: "/w".into(), project: project.into(), ..Default::default() };
    let keys: Vec<String> = task.map(|t| ops::key_of(tx, t).unwrap()).into_iter().collect();
    let id = runs::add(tx, &like, &keys, Default::default(), 2).unwrap();
    runs::change(tx, &id, |r| { r.state = Phase::Working; r.pane_key = Some(key.into()); }).unwrap();
    id
}

pub(crate) fn task_in(tx: &Transaction, project: &str, title: &str) -> String {
    ops::create(tx, HUMAN, NewTask { title: title.into(), text: "body".into(), project: Some(project.into()), ..Default::default() }, 1).unwrap().id
}

/// An app with projects api and web, a pool agent, a manager in MANAGER (api), a worker's run in WORKER.
pub(crate) fn app(tag: &str) -> (crate::app::Shared, String) {
    let (_, app) = crate::testutil::app_with_tasks(tag);
    let task = app.tasks.with(|tx| {
        tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('api', 'api', 1, '', 0), ('web', 'web', 2, '', 1)", []).map_err(sql)?;
        crate::tasks::slugs::fill(tx)?;
        tx.execute("INSERT INTO agents (id, project, name, kind, command, effort, color, at_once) VALUES ('a1', 'api', 'Opus', 'claude', 'claude', '', 0, 2), ('w1', 'web', 'Opus', 'claude', 'claude', '', 0, 2)", []).map_err(sql)?;
        run_in(tx, MANAGER, "api", None);
        let task = task_in(tx, "api", "worked on");
        run_in(tx, WORKER, "api", Some(&task));
        Ok(task)
    }).unwrap();
    (app, task)
}

async fn call(app: &crate::app::Shared, key: &str, tool: &str, args: Value) -> Result<String, String> {
    in_pane(app, key, true, false, tool, &args).await
}

#[tokio::test]
async fn ac174_only_a_plus_session_s_session_is_its_project_s_manager() {
    let (app, _) = app("roles-who");
    let role = |key: &'static str| app.tasks.with(move |tx| Ok(manager_in(tx, key)?.map(|b| (b.project, b.name)))).unwrap();
    assert_eq!(role(MANAGER), Some(("api".into(), "Opus · manager".into())), "+ Session's run: its project's manager");
    assert_eq!(role(WORKER), None, "a run with a task is a worker, whoever started it");
    assert_eq!(role(PLAIN), None, "a pane with no run is a worker: a new window gives no role");
    // let go, its session is no manager any more
    app.tasks.with(|tx| { let r = runs::in_pane(tx, MANAGER)?.unwrap(); runs::let_go(tx, &r.id).map(drop) }).unwrap();
    assert_eq!(role(MANAGER), None);
}

#[tokio::test]
async fn ac174_a_worker_neither_finds_nor_runs_a_manager_s_tool() {
    let (app, _) = app("roles-refuse");
    for key in [WORKER, PLAIN] {
        for tool in MANAGER_TOOLS {
            assert_eq!(call(&app, key, tool, json!({})).await.unwrap_err(), not_yours(tool), "{key} {tool}");
        }
    }
    assert!(call(&app, MANAGER, "list_agents", json!({})).await.unwrap().contains("\"name\":\"Opus\""));
}

#[tokio::test]
async fn ac178_a_manager_s_call_comes_from_its_pane_and_its_main_agent() {
    let (app, _) = app("roles-pane");
    let not_from = in_pane(&app, MANAGER, false, false, "list_agents", &json!({})).await.unwrap_err();
    assert!(not_from.starts_with("Not done: this call does not come from the manager's own pane"), "{not_from}");
    // a subagent reads, never writes
    assert!(in_pane(&app, MANAGER, true, true, "list_agents", &json!({})).await.is_ok());
    assert_eq!(in_pane(&app, MANAGER, true, true, "delete_agent", &json!({"agent": "Opus"})).await.unwrap_err(), SUBAGENT);
    assert!(app.tasks.with(|tx| crate::tasks::agents::in_project(tx, "a1", "api")).unwrap().is_some(), "nothing was done");
}

#[tokio::test]
async fn ac179_a_manager_runs_and_stops_only_its_project_s_tasks() {
    let (app, task) = app("roles-run");
    let far = app.tasks.with(|tx| Ok(task_in(tx, "web", "another project's"))).unwrap();
    assert_eq!(call(&app, MANAGER, "run_task", json!({"id": far, "agent": "Opus"})).await.unwrap_err(), format!("{far} is outside your project."));
    assert_eq!(call(&app, MANAGER, "stop_task", json!({"id": far, "why": "postponed"})).await.unwrap_err(), format!("{far} is outside your project."));
    let no_agent = call(&app, MANAGER, "run_task", json!({"id": task, "agent": "Nobody"})).await.unwrap_err();
    assert_eq!(no_agent, "Your project's pool has no agent \"Nobody\": Opus.");
    // what runs in its project, a worker's run and its own session
    let runs = call(&app, MANAGER, "list_runs", json!({})).await.unwrap();
    assert!(runs.starts_with(DATA) && runs.contains(&format!("\"tasks\":[\"{task}\"]")) && runs.contains("\"kind\":\"session\""), "{runs}");
    // stop: no why, or one too long, is refused and nothing changes
    assert_eq!(call(&app, MANAGER, "stop_task", json!({"id": task})).await.unwrap_err(), "why is required");
    let long = "x".repeat(crate::tasks::attrs::REASON_MOST + 1);
    assert_eq!(call(&app, MANAGER, "stop_task", json!({"id": task, "why": long})).await.unwrap_err(), "why: at most 1000 characters.");
    assert_eq!(app.tasks.with(|tx| Ok(ops::get(tx, &task)?.status)).unwrap(), "TODO", "still as it was: its run holds it");
    app.tasks.with(|tx| ops::move_to(tx, HUMAN, &task, "IN PROGRESS", 3)).unwrap();
    // stop: a postponement, never a failure: back to TODO, the why the manager's comment, the history naming the
    // manager and no human's Give up
    let stopped = call(&app, MANAGER, "stop_task", json!({"id": task, "why": "Postponed: the owner moved it to a later epic."})).await.unwrap();
    assert_eq!(stopped, format!("Stopped: {task}. It waits in TODO; its slot is free. Its window stays, and an agent still working there goes on: close_session ends it."));
    let (status, history) = app.tasks.with(|tx| Ok((ops::get(tx, &task)?.status, ops::history(tx, &task)?))).unwrap();
    assert_eq!(status, "TODO");
    let said = |kind: &str, text: &str| history.as_array().unwrap().iter().any(|e| e["kind"] == kind && e["text"] == text);
    assert!(said("why", "Opus · manager stopped it.") && said("why", crate::dispatcher::runs::STOPPED), "{history}");
    assert!(said("comment", "Postponed: the owner moved it to a later epic."), "{history}");
    assert!(!history.to_string().contains(crate::dispatcher::runs::GAVE_UP) && !history.to_string().contains("FAILED"), "no human gave up, nothing failed: {history}");
    assert!(app.tasks.with(|tx| Ok(runs::holding(tx, &ops::key_of(tx, &task)?)?.is_none())).unwrap(), "its run is let go");
}

#[tokio::test]
async fn ac180_a_manager_keeps_the_pool_by_the_board_s_rules() {
    let (app, _) = app("roles-agents");
    let made = call(&app, MANAGER, "create_agent", json!({"name": "Sonnet", "kind": "claude", "command": "claude --model sonnet", "at_once": "3", "week_limit": "5"})).await.unwrap();
    assert_eq!(made, "Sonnet is in your project's pool: run_task starts tasks on it.");
    for (bad, why) in [(json!({"name": "Sonnet", "kind": "claude", "command": "claude"}), "The pool already has an agent named Sonnet."),
                       (json!({"name": "X", "kind": "claude", "command": "a\u{1b}[0m"}), "An agent's command is one line, with no control or invisible characters."),
                       (json!({"name": "X", "kind": "claude", "command": "claude", "at_once": "0"}), "at_once: a whole number from 1 to 100")] {
        assert_eq!(call(&app, MANAGER, "create_agent", bad).await.unwrap_err(), why);
    }
    // a change keeps what it does not name; an empty limit clears it
    call(&app, MANAGER, "update_agent", json!({"agent": "Sonnet", "at_once": "4", "week_limit": ""})).await.unwrap();
    let a = app.tasks.with(crate::tasks::agents::list).unwrap().into_iter().find(|a| a.name == "Sonnet").unwrap();
    assert_eq!((a.command.as_str(), a.at_once, a.week_limit), ("claude --model sonnet", 4, None));
    assert_eq!(call(&app, MANAGER, "delete_agent", json!({"agent": "Sonnet"})).await.unwrap(), "Sonnet is out of your project's pool.");
    // the agent its own session runs on is held
    assert!(call(&app, MANAGER, "delete_agent", json!({"agent": "Opus"})).await.unwrap_err().contains("has a session open"));
    // AC-137: another project's pool is not its own, by name or by id
    app.tasks.with(|tx| tx.execute("INSERT INTO agents (id, project, name, kind, command, color) VALUES ('w2', 'web', 'Webby', 'claude', 'claude', 1)", []).map(drop).map_err(sql)).unwrap();
    let listed = call(&app, MANAGER, "list_agents", json!({})).await.unwrap();
    assert!(listed.contains("\"a1\"") && !listed.contains("Webby") && !listed.contains("\"w1\""), "{listed}");
    for (tool, named) in [("update_agent", "Webby"), ("delete_agent", "w2"), ("delete_agent", "w1")] {
        assert!(call(&app, MANAGER, tool, json!({"agent": named, "at_once": "9"})).await.unwrap_err().starts_with("Your project's pool has no agent"), "{tool} {named}");
    }
    assert_eq!(app.tasks.with(|tx| crate::tasks::agents::of_project(tx, "web")).unwrap().len(), 2, "web's stand as they were");
    call(&app, MANAGER, "create_agent", json!({"name": "Webby", "kind": "claude", "command": "claude"})).await.expect("a name another project has is free here");
    assert_eq!(app.tasks.with(|tx| crate::tasks::agents::of_project(tx, "api")).unwrap().iter().filter(|a| a.name == "Webby").count(), 1);
}

#[tokio::test]
async fn ac180_a_manager_keeps_its_project_s_schedules_and_no_other_s() {
    let (app, _) = app("roles-sched");
    let made = call(&app, MANAGER, "create_schedule", json!({"title": "Nightly", "text": "check the deps", "agent": "Opus", "cron": "0 3 * * *", "budget_minutes": "30"})).await.unwrap();
    assert!(made.starts_with("SCH-1 is made: Every day at 03:00."), "{made}");
    let s = app.tasks.with(crate::tasks::schedules::all).unwrap().pop().unwrap();
    assert_eq!((s.project.as_str(), s.author_name.as_str(), s.paused), ("api", "Opus · manager", false), "in its project, under its name, active");
    call(&app, MANAGER, "update_schedule", json!({"schedule": "SCH-1", "paused": "yes"})).await.unwrap();
    let s = app.tasks.with(crate::tasks::schedules::all).unwrap().pop().unwrap();
    assert_eq!((s.paused, s.title.as_str(), s.cron.as_deref(), s.budget_seconds), (true, "Nightly", Some("0 3 * * *"), 1800), "what it did not name stays");
    assert!(call(&app, MANAGER, "create_schedule", json!({"title": "No budget", "text": "x", "agent": "Opus", "cron": "0 3 * * *"})).await.unwrap_err().starts_with("A scheduled run needs a time budget"));
    // another project's schedule is not its own
    app.tasks.with(|tx| {
        let given = crate::tasks::schedules::Given::of(tx, &json!({"title": "Web's", "body": "x", "project": "web", "agent": "w1", "cron": "0 4 * * *", "budget_minutes": 10}), 1)?;
        crate::tasks::schedules::add(tx, HUMAN, &given, 1).map(drop)
    }).unwrap();
    for tool in ["update_schedule", "delete_schedule", "run_schedule"] {
        assert_eq!(call(&app, MANAGER, tool, json!({"schedule": "SCH-2"})).await.unwrap_err(), "Your project has no schedule \"SCH-2\": list_schedules shows them.", "{tool}");
    }
    let listed = call(&app, MANAGER, "list_schedules", json!({})).await.unwrap();
    assert!(listed.contains("Nightly") && !listed.contains("Web's"), "{listed}");
    assert_eq!(call(&app, MANAGER, "delete_schedule", json!({"schedule": "sch-1"})).await.unwrap(), "SCH-1 is deleted; its tasks and firings stay.");
}

#[tokio::test]
async fn ac181_a_token_is_kept_as_its_hash_and_names_its_role_and_project() {
    let (app, task) = app("roles-token");
    let (worker, manager) = app.tasks.with(|tx| Ok((tokens::add(tx, "ci", "worker", "api", None, 100)?, tokens::add(tx, "ops", "manager", "api", None, 100)?))).unwrap();
    assert!(worker.starts_with(tokens::PREFIX) && worker.len() == tokens::PREFIX.len() + 48);
    let kept: Vec<String> = app.tasks.with(|tx| ops::rows(tx, "SELECT hash FROM tokens", [], |r| r.get(0))).unwrap();
    assert!(kept.iter().all(|h| !worker.contains(h.as_str()) && h.len() == 64), "only hashes are kept");
    let listed = app.tasks.with(tokens::list).unwrap();
    assert!(!json!(listed).to_string().contains(&worker[tokens::PREFIX.len()..]), "the list never shows one");
    for (name, role, project, days, why) in [("ci", "worker", "api", None, "A token named ci exists: remove it first."), ("x", "admin", "api", None, "A token's role is manager or worker."),
                                             ("", "worker", "api", None, "A token's name is 1 to 40 characters on one line."), ("x", "worker", "api", Some(0), "A token lasts 1 to 3650 days, or until removed.")] {
        assert_eq!(app.tasks.with(|tx| tokens::add(tx, name, role, project, days, 100)).unwrap_err(), why);
    }
    assert!(app.tasks.with(|tx| tokens::add(tx, "x", "worker", "nowhere", None, 100)).is_err(), "a project that is there");
    let by = |token: &str, tool: &str, args: Value| { let body = json!({"token": token, "tool": tool, "args": args}); let app = app.clone(); async move { by_token(&app, &body).await } };
    assert_eq!(by(&worker, "probe", json!({})).await.unwrap(), "worker");
    assert_eq!(by(&manager, "probe", json!({})).await.unwrap(), "manager");
    // a worker's token: its project's tasks, no manager's tool, nothing of a session's own
    assert!(by(&worker, "get_task", json!({"id": task})).await.unwrap().contains("worked on"));
    assert_eq!(by(&worker, "list_agents", json!({})).await.unwrap_err(), not_yours("list_agents"));
    for own in ["take_task", "ask_human", "dispatch_task", "update_session_plan"] {
        assert_eq!(by(&worker, own, json!({"id": task})).await.unwrap_err(), format!("{own} is a session's own: a token has no session."));
    }
    // AC-251: review evidence needs an attributed local pane, including for manager tokens.
    for token in [&worker, &manager] {
        for tool in [crate::supervisor::design_gates::BRIEF, crate::supervisor::design_gates::RECORD] {
            assert_eq!(by(token, tool, json!({"id": task})).await.unwrap_err(),
                format!("{tool} is a session's own: a token has no session."));
        }
    }
    by(&worker, "add_comment", json!({"id": task, "text": "from ci"})).await.unwrap();
    assert!(app.tasks.with(|tx| ops::history(tx, &task)).unwrap().to_string().contains("\"author_name\":\"token · ci\""), "what it writes carries its name");
    // a manager's token runs the manager's tools, in its project
    assert!(by(&manager, "list_agents", json!({})).await.unwrap().contains("Opus"));
    // unknown, ended and removed tokens are refused alike
    let not = by(&format!("{}{}", tokens::PREFIX, "0".repeat(48)), "probe", json!({})).await.unwrap_err();
    assert!(not.starts_with("terminum does not know this token"), "{not}");
    let short = app.tasks.with(|tx| tokens::add(tx, "a day", "manager", "api", Some(1), 100)).unwrap();
    assert!(app.tasks.with(|tx| tokens::of(tx, &short, 100 + 86399)).is_ok());
    assert_eq!(app.tasks.with(|tx| tokens::of(tx, &short, 100 + 86400)).unwrap_err(), not, "its day is over");
    app.tasks.with(|tx| tokens::remove(tx, "ci")).unwrap();
    assert_eq!(by(&worker, "probe", json!({})).await.unwrap_err(), not);
}

#[tokio::test]
async fn ac182_a_schedule_runs_now_whatever_its_cadence() {
    let (app, _) = app("roles-now");
    call(&app, MANAGER, "create_schedule", json!({"title": "Nightly", "text": "check the deps", "agent": "Opus", "cron": "0 3 * * *", "budget_minutes": "30", "paused": "yes"})).await.unwrap();
    let before = app.tasks.with(crate::tasks::schedules::all).unwrap().pop().unwrap();
    // no tmux here: its task is made as a firing's and its start refused, which the answer says
    let said = call(&app, MANAGER, "run_schedule", json!({"schedule": "SCH-1"})).await.unwrap();
    assert!(said.starts_with("SCH-1 ran now: its task S_API-") && said.contains(" is FAILED."), "{said}");
    let (after, made) = app.tasks.with(|tx| { let s = crate::tasks::schedules::all(tx)?.pop().unwrap(); let t = crate::tasks::schedules::last_task(tx, &s)?.unwrap(); Ok((s, t)) }).unwrap();
    assert_eq!((after.last_due, after.paused, after.cron.as_deref()), (before.last_due, true, Some("0 3 * * *")), "its cadence and its pause are as they were");
    assert_eq!((made.title.as_str(), made.project.as_str()), ("Nightly", "api"));
    let history = app.tasks.with(|tx| ops::history(tx, &made.id)).unwrap().to_string();
    assert!(history.contains("Opus · manager ran schedule SCH-1 now."), "{history}");
    // while a task of it is in progress nothing is made
    app.tasks.with(|tx| {
        let t = ops::create(tx, crate::tasks::store::DISPATCHER, NewTask { title: "Nightly".into(), project: Some("api".into()), scheduled: true, ..Default::default() }, 5)?;
        crate::tasks::schedules::fired(tx, &after, (5, 0), Some(&t.key), "made", None, 5).map(drop)
    }).unwrap();
    let busy = call(&app, MANAGER, "run_schedule", json!({"schedule": "SCH-1"})).await.unwrap_err();
    assert!(busy.starts_with("Not run: S_API-") && busy.ends_with(" is still in progress."), "{busy}");
    let fires: i64 = app.tasks.with(|tx| tx.query_row("SELECT count(*) FROM schedule_fires WHERE schedule = ?1 AND task IS NOT NULL", [&after.id], |r| r.get(0)).map_err(sql)).unwrap();
    assert_eq!(fires, 2, "the run now and the one in progress, each a firing on the Scheduled page; the refused one wrote none");
}

#[tokio::test]
async fn ac179_a_session_outside_its_project_is_not_a_manager_s() {
    let (app, _) = app("roles-sessions");
    for tool in ["get_session", "send_to_session", "close_session"] {
        let said = call(&app, MANAGER, tool, json!({"session": WORKER, "text": "x"})).await.unwrap_err();
        assert_eq!(said, format!("Your project has no session {WORKER:?}: list_sessions shows them."), "{tool}: only what the session list holds for its project");
    }
    assert_eq!(call(&app, MANAGER, "list_sessions", json!({})).await.unwrap(), format!("{DATA}\n[]"));
}

#[tokio::test]
async fn ac174_the_list_s_rows_say_which_sessions_are_managers() {
    let (app, _) = app("roles-rows");
    let rows = || {
        app.tasks.with(|tx| app.dispatcher.read_runs(tx).map(drop)).unwrap();
        let mut groups = vec![json!({"items": [{"id": MANAGER}, {"id": WORKER}, {"id": PLAIN, "manager": true}]})];
        mark(&app, &mut groups);
        groups[0]["items"].clone()
    };
    assert_eq!(rows(), json!([{"id": MANAGER, "manager": true}, {"id": WORKER}, {"id": PLAIN}]), "only a + Session's session, and a row that was one says so no more");
    assert!(app.dispatcher.rows_changed() && !app.dispatcher.rows_changed(), "the list is read again once");
    app.tasks.with(|tx| { let r = runs::in_pane(tx, MANAGER)?.unwrap(); runs::let_go(tx, &r.id).map(drop) }).unwrap();
    assert_eq!(rows(), json!([{"id": MANAGER}, {"id": WORKER}, {"id": PLAIN}]), "let go, its row has no mark");
    assert!(app.dispatcher.rows_changed());
}

/// Pane `key` a member of `project`, as the human's + in the list or Add to Project leaves it.
fn member(app: &crate::app::Shared, key: &str, project: &str) {
    app.tasks.with(|tx| tx.execute("INSERT INTO project_members (project, pane_key, place) VALUES (?1, ?2, 0)", (project, key)).map(drop).map_err(sql)).unwrap();
}

#[tokio::test]
async fn ac174_a_session_the_human_opened_in_a_project_is_its_manager() {
    let (app, _) = app("roles-opened");
    let role = |key: &'static str| app.tasks.with(move |tx| Ok(manager_in(tx, key)?.map(|b| (b.project, b.name)))).unwrap();
    const DEFAULTS: &str = "tmux:local:t:%4";
    member(&app, PLAIN, "api");
    member(&app, WORKER, "api");
    member(&app, DEFAULTS, "default");
    assert_eq!(role(PLAIN), Some(("api".into(), "api · manager".into())), "a member no run named: the human's, its project's manager");
    assert_eq!(role(WORKER), None, "Dispatcher's pane stays a worker in its project");
    assert_eq!(role(DEFAULTS), None, "Default is no project: no manager there");
    app.tasks.with(|tx| { let r = runs::in_pane(tx, WORKER)?.unwrap(); runs::let_go(tx, &r.id).map(drop) }).unwrap();
    assert_eq!(role(WORKER), None, "and stays one when its run ends");
    let mut groups = vec![json!({"items": [{"id": PLAIN}, {"id": WORKER}, {"id": DEFAULTS}]})];
    app.tasks.with(|tx| app.dispatcher.read_runs(tx).map(drop)).unwrap();
    mark(&app, &mut groups);
    assert_eq!(groups[0]["items"], json!([{"id": PLAIN, "manager": true}, {"id": WORKER}, {"id": DEFAULTS}]), "its row has the crown");
}

#[tokio::test]
async fn ac231_supervisor_marks_follow_only_restored_panes() {
    let (app, _) = app("supervisor-restore");
    let restored = "tmux:local:t:%11";
    let prefix = "tmux:local:t:";
    app.tasks.with(|tx| {
        tx.execute("INSERT INTO project_supervisor (project, enabled, generation, enabled_at) VALUES ('api', 1, 1, 1)", []).map_err(sql)?;
        tx.execute("INSERT INTO supervisor_panes (pane_key, project, generation) VALUES (?1, 'api', 1), (?2, 'api', 1)", [MANAGER, WORKER]).map_err(sql)?;
        assert_eq!(supervisor::marked(tx, MANAGER)?.unwrap().role, Role::Supervisor(Some(crate::supervisor::Level::Operator)));
        assert!(ordinary_manager(tx, MANAGER)?.is_some());
        assert!(manages(tx, MANAGER)?.is_none(), "a stored mark wins over a previously issued manager role");
        crate::tasks::projects::links_restored(tx, prefix, &[("%1".into(), "%11".into())], 1)?;
        assert!(supervisor::marked(tx, MANAGER)?.is_none());
        assert!(supervisor::marked(tx, WORKER)?.is_none());
        assert_eq!(supervisor::marked(tx, restored)?.unwrap().role, Role::Supervisor(None));
        assert!(manages(tx, restored)?.is_none(), "matching a restored pane cannot restore its authority");
        crate::tasks::projects::links_dropped(tx, prefix, 2)?;
        assert!(supervisor::marked(tx, restored)?.is_none(), "a new tmux server may reuse the pane ID");
        Ok(())
    }).unwrap();
}

/// The catalog's tools every session has, beside MANAGER_TOOLS.
fn session_tools() -> impl Iterator<Item = &'static str> {
    ["update_session_plan", "get_session_plan"].into_iter().chain(crate::tasks::tools::NAMES)
}

/// terminum-supervisor.md AC-231, AC-232 and terminum-reports.md AC-280: each level's tools, its report tools among them.
#[test]
fn ac231_ac232_each_level_allows_exactly_its_list_of_the_catalog() {
    use crate::supervisor::Level::{Advisor, Observer, Operator};
    // reports by level (terminum-reports.md AC-280): read, then write, then change and delete
    // what agents told is read at every level (terminum-agents.md AC-300, AC-301)
    let observer = ["list_tasks", "get_task", "get_report", "list_reports", "list_feedback", "list_intents"].into_iter()
        .chain(crate::supervisor::round_tools::NAMES.iter().copied()).collect::<Vec<_>>();
    let advisor = ["add_comment", "create_report", "append_to_report", "attach_report_file"].into_iter()
        .chain(crate::supervisor::round_tools::ADVISOR.iter().copied()).collect::<Vec<_>>();
    let operator = ["run_task", "promote_queued_task", "stop_task", "list_runs", "get_dashboard", "update_report", "delete_report"];
    let expected = [(Observer, observer.len()), (Advisor, observer.len() + advisor.len()), (Operator, observer.len() + advisor.len() + operator.len())];
    for (level, count) in expected {
        let wanted: Vec<&str> = observer.iter().chain(advisor.iter().filter(|_| level != Observer))
            .chain(operator.iter().filter(|_| level == Operator)).copied().collect();
        let allowed: Vec<&str> = session_tools().chain(MANAGER_TOOLS).chain(crate::supervisor::round_tools::NAMES.iter().copied())
            .chain(crate::supervisor::round_tools::ADVISOR.iter().copied()).filter(|t| Role::Supervisor(Some(level)).allows(t)).collect();
        assert_eq!(allowed.len(), count, "{level:?}: {allowed:?}");
        assert!(wanted.iter().all(|t| allowed.contains(t)), "{level:?}: {allowed:?}");
    }
    for never in ["send_to_session", "close_session", "create_agent", "update_agent", "delete_agent", "create_schedule", "update_schedule",
        "delete_schedule", "run_schedule", "get_session", "get_file", "attach_file", "create_task", "update_task", "integrate", "dispatch_task", "probe"] {
        assert!(!Role::Supervisor(Some(Operator)).allows(never), "{never} at Operator");
    }
    assert!(session_tools().chain(MANAGER_TOOLS).all(|t| !Role::Supervisor(None).allows(t)), "an inactive mark allows nothing");
    let managers: Vec<&str> = crate::reports::tools::MANAGERS.into_iter().chain(crate::feedback::tools::READS).collect();
    assert!(session_tools().all(|t| Role::Worker.allows(t) != managers.contains(&t)) && MANAGER_TOOLS.iter().all(|t| !Role::Worker.allows(t)),
        "a worker's reach: no report's change or delete, no reading of what agents told");
    assert!(session_tools().chain(MANAGER_TOOLS).all(|t| Role::Manager.allows(t)), "a manager's reach");
    assert!(crate::supervisor::round_tools::NAMES.iter().chain(crate::supervisor::round_tools::ADVISOR).all(|t| !Role::Worker.allows(t) && !Role::Manager.allows(t)));
}

#[test]
fn ac231_an_unknown_local_peer_is_refused_while_a_supervisor_pane_is_marked() {
    let marks = vec![MANAGER.to_string()];
    assert!(supervisor::unjudged(Some(peer::Peer(None)), &marks), "it could be a process under the Supervisor's pane");
    assert!(!supervisor::unjudged(Some(peer::Peer(Some(42))), &marks), "a known peer is judged by its ancestry");
    assert!(!supervisor::unjudged(Some(peer::Peer(None)), &[]), "with no Supervisor pane, as before");
    assert!(!supervisor::unjudged(None, &marks), "a host's link names no local process");
}

/// A purge of the Boss's journal is no tool: not for a manager's session, a worker's, nor either's token (terminum-boss.md
/// AC-321; the other ways in: boss/purge_tests.rs).
#[tokio::test]
async fn ac321_no_session_s_call_purges_the_boss_s_journal() {
    let (app, _) = app("roles-purge");
    let count = || app.tasks.with(|tx| tx.query_row("SELECT count(*) FROM boss_journal", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap();
    let tokens = app.tasks.with(|tx| {
        crate::boss::journal::open(tx, "api", &crate::boss::journal::New { kind: crate::boss::journal::ACT, what: "run_task", ..Default::default() }, 1)?;
        ["manager", "worker"].into_iter().map(|role| tokens::add(tx, role, role, "api", None, ops::now())).collect::<Result<Vec<_>, _>>()
    }).unwrap();
    for tool in ["purge_journal", "purge", "boss/journal/purge"] {
        assert!(call(&app, MANAGER, tool, json!({"last": 1})).await.unwrap_err().contains("unknown tool"), "a manager's session: {tool}");
        assert!(call(&app, WORKER, tool, json!({"last": 1})).await.is_err(), "a worker's: {tool}");
        for token in &tokens {
            assert!(by_token(&app, &json!({"token": token, "tool": tool, "args": {"last": 1}})).await.is_err(), "a token: {tool}");
        }
    }
    assert_eq!(count(), 1);
}
