// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use std::cell::RefCell;

use super::*;
use crate::cli::mcp_meta;

#[path = "mcp_boss_tests.rs"]
mod boss;

const TMUX: &str = "/private/tmp/tmux-501/terminum,123,0";

fn in_pane() -> Env {
    env(Some(TMUX), Some("%3"), Some(true))
}

fn env(tmux: Option<&str>, pane: Option<&str>, known: Option<bool>) -> Env {
    Env { tmux: tmux.map(str::to_string), pane: pane.map(str::to_string), known: std::cell::Cell::new(known), ..Default::default() }
}

fn no_call(_: &Value) -> Result<(u16, Option<Value>), Down> {
    panic!("nothing may be forwarded")
}

fn ask(line: &str) -> Value {
    serde_json::from_str(&answer(line, &in_pane(), &no_call).expect("an answer")).unwrap()
}

/// The result of tools/call `tool` with `args`, terminumd answering `reply`; and what it got.
fn tool(tool: &str, args: Value, env: &Env, reply: Result<(u16, Option<Value>), ()>) -> (Value, Option<Value>) {
    let sent = RefCell::new(None);
    let f = |b: &Value| {
        *sent.borrow_mut() = Some(b.clone());
        reply.clone().map_err(|_| Down)
    };
    let line = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": {"name": tool, "arguments": args, "_meta": {"sessionId": "019a-uuid"}}}).to_string();
    let out: Value = serde_json::from_str(&answer(&line, env, &f).unwrap()).unwrap();
    assert_eq!(out["id"], 7);
    (out["result"].clone(), sent.into_inner())
}

fn refused(t: &str, args: Value) -> String {
    let (r, sent) = tool(t, args, &in_pane(), Err(()));
    assert_eq!(r["isError"], true);
    assert!(sent.is_none(), "a refused call is not forwarded");
    r["content"][0]["text"].as_str().unwrap().to_string()
}

#[test]
fn initialize_answers_the_clients_version_when_known() {
    let r = ask(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{}}}"#);
    assert_eq!(r["id"], 0);
    assert_eq!(r["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(r["result"]["capabilities"], json!({"tools": {}}));
    assert_eq!(r["result"]["serverInfo"], json!({"name": "terminum", "version": crate::config::build_id()}));
    assert_eq!(r["result"]["instructions"], worker());
    assert_eq!(ask(r#"{"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#)["result"]["protocolVersion"], "2025-03-26");
    for other in [r#""2026-07-28""#, r#""""#, "3"] {
        let line = format!(r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":{other}}}}}"#);
        assert_eq!(ask(&line)["result"]["protocolVersion"], "2025-06-18", "{other}");
    }
    assert_eq!(ask(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#)["result"]["protocolVersion"], "2025-06-18");
}

/// A worker's instructions: its own, whole in the first 512 characters, then when to call expect (terminum-boss.md AC-332) and
/// what it takes from the project's Boss.
fn worker() -> String {
    format!("{INSTRUCTIONS}{LEAVES}{OF_THE_BOSS}")
}

#[test]
fn the_instructions_stand_in_512_characters() {
    let first: String = INSTRUCTIONS.chars().take(512).collect();
    assert_eq!(first, INSTRUCTIONS, "whole within 512, so a client's cut loses nothing");
    for w in ["update_session_plan", "eta_minutes", "create_task", "finish_task", "every 10 minutes", "stop calling", "search_tools", "execute_tool",
              "update_session_plan {items: [{text, status}]}", "Only the main agent calls it; subagents report to it.", "a Bug: never below P2",
              "execute_tool(\"create_task\", {title, type, severity, text})",
              "a human's step left: execute_tool(\"ask_human\", {id, questions})",
              // AC-97: the final plan is asked for before the turn's end
              "Before stopping: no item in_progress; execute_tool(\"finish_task\", {id, result})"] {
        assert!(first.contains(w), "{w}");
    }
    assert!(first.ends_with('.'));
}

#[test]
fn discover_and_unknown_methods_are_not_found_ping_is_empty() {
    let r = ask(r#"{"jsonrpc":"2.0","id":0,"method":"server/discover","params":{"_meta":{}}}"#);
    assert_eq!((r["id"].clone(), r["error"]["code"].clone()), (json!(0), json!(-32601)));
    assert_eq!(ask(r#"{"jsonrpc":"2.0","id":2,"method":"resources/list"}"#)["error"]["code"], -32601);
    assert_eq!(ask(r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#), json!({"jsonrpc": "2.0", "id": 3, "result": {}}));
}

#[test]
fn notifications_responses_and_blank_lines_get_no_answer() {
    let env = in_pane();
    for line in [r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"get_session_plan"}}"#,
                 r#"{"jsonrpc":"2.0","method":"no/such"}"#, r#"{"jsonrpc":"2.0","id":5,"result":{}}"#, "", "   "] {
        assert_eq!(answer(line, &env, &no_call), None, "{line}");
    }
}

#[test]
fn garbage_is_a_parse_error_never_a_panic() {
    for line in ["{nope", "\u{0}line too long", "{\"id\":1", "\u{fffd}\u{fffd}"] {
        let r = ask(line);
        assert_eq!((r["id"].clone(), r["error"]["code"].clone()), (Value::Null, json!(-32700)), "{line}");
    }
    assert_eq!(ask("[1,2]")["error"]["code"], -32600, "no batches");
    assert_eq!(ask("42")["error"]["code"], -32600);
    assert_eq!(ask(r#"{"jsonrpc":"2.0","id":1}"#)["error"]["code"], -32600, "no method");
    assert_eq!(ask(r#"{"jsonrpc":"2.0","id":{"a":1},"method":"ping"}"#)["error"]["code"], -32600);
    assert_eq!(ask(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"rm_rf"}}"#)["error"]["code"], -32602);
    assert_eq!(ask(r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":7}"#)["error"]["code"], -32602);
}

#[test]
fn a_line_too_long_is_dropped_to_its_newline() {
    let mut input = vec![b'x'; MAX_LINE + 10];
    input.extend_from_slice(b"\n{\"id\":1}\r\nlast");
    let mut r = std::io::Cursor::new(input);
    assert_eq!(read_line(&mut r).as_deref(), Some("\u{0}line too long"));
    assert_eq!(read_line(&mut r).as_deref(), Some("{\"id\":1}"));
    assert_eq!(read_line(&mut r).as_deref(), Some("last"));
    assert_eq!(read_line(&mut r), None);
}

/// terminum-dispatcher.md AC-137: the pool is not an agent's to read or change.
#[test]
fn ac137_no_tool_reaches_a_projects_agents() {
    assert_eq!(tool_names(), ["update_session_plan", "get_session_plan", "list_tasks", "get_task", "create_task", "update_task", "link_task", "take_task", "move_task", "ask_human", "wait_for_task", "add_comment", "attach_file", "get_file", "finish_task", "integrate", "withdraw_integration", "integration_status", "integration_return", "integration_recheck", "integration_add_fix", "dispatch_task", "request_design_review", "record_design_review",
                             "create_report", "append_to_report", "attach_report_file", "get_report", "list_reports", "update_report", "delete_report",
                             "send_feedback", "list_feedback", "list_intents"],
               "dispatch_task starts a task on a pool agent (AC-170). The catalog provides no tool that changes the pool");
}

#[test]
fn tools_list_has_its_tools_with_schemas_and_hints() {
    let r = ask(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{"_meta":{"progressToken":1}}}"#);
    let tools = r["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, mcp_meta::listed(Role::Worker).iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>());
    let catalog = catalog();
    assert_eq!(catalog.iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>(), tool_names().into_iter().chain([EXPECT]).collect::<Vec<_>>());
    for t in &catalog {
        let name = t["name"].as_str().unwrap();
        if crate::tasks::tools::NAMES.contains(&name) || name == EXPECT {
            continue;
        }
        assert_eq!(t["annotations"], json!({"readOnlyHint": name.starts_with("get_"), "destructiveHint": false, "idempotentHint": true, "openWorldHint": false}));
        assert_eq!(t["inputSchema"]["type"], "object");
        assert!(t["description"].as_str().unwrap().len() < 500);
    }
    let plan_tool = tools.iter().find(|t| t["name"] == "update_session_plan").unwrap();
    let plan = &plan_tool["inputSchema"];
    assert_eq!(plan["required"], json!([]), "items may be left out: the stored plan keeps its own");
    assert_eq!((plan["properties"]["items"]["minItems"].clone(), plan["properties"]["items"]["maxItems"].clone()), (json!(1), json!(50)));
    assert_eq!(plan["properties"]["items"]["items"]["properties"]["status"]["enum"], json!(["pending", "in_progress", "completed", "blocked"]));
    assert_eq!(plan["properties"]["items"]["items"]["properties"]["text"]["maxLength"], 200);
    assert_eq!((plan["properties"]["eta_minutes"]["minimum"].clone(), plan["properties"]["eta_minutes"]["maximum"].clone()), (json!(1), json!(1440)));
    assert_eq!((plan["properties"]["doing"]["maxLength"].clone(), plan["properties"]["title"]["maxLength"].clone()), (json!(120), json!(80)));
    let d = plan_tool["description"].as_str().unwrap();
    assert!(d.contains("whole plan") && d.contains("pending, in_progress, completed or blocked") && d.contains("minutes"));
}

#[test]
fn a_call_goes_to_terminumd_with_the_pane_and_only_known_fields() {
    let args = json!({"items": [{"text": "Write the parser", "status": "completed", "extra": 1}, {"text": "Add tests", "status": "in_progress"}],
        "doing": "Run the tests", "eta_minutes": 45, "title": null});
    let reply = Ok((200, Some(json!({"text": "Plan stored: 1 of 2 completed (50%), ETA ~17:40.", "error": false}))));
    let (r, sent) = tool("update_session_plan", args, &in_pane(), reply);
    assert_eq!(r, json!({"content": [{"type": "text", "text": "Plan stored: 1 of 2 completed (50%), ETA ~17:40."}], "isError": false}));
    assert_eq!(sent.unwrap(), json!({"socket": "terminum", "socket_path": "/private/tmp/tmux-501/terminum", "pane": "%3", "tool": "update_session_plan", "session": "019a-uuid",
        "args": {"items": [{"text": "Write the parser", "status": "completed"}, {"text": "Add tests", "status": "in_progress"}],
                 "doing": "Run the tests", "eta_minutes": 45}}));
    let (r, sent) = tool("get_session_plan", json!({}), &in_pane(), Ok((200, Some(json!({"text": "[x] a", "error": true})))));
    assert_eq!((r["isError"].clone(), sent.unwrap()["args"].clone()), (json!(true), json!({})), "terminumd's error flag kept");
}

#[test]
fn without_a_session_id_none_is_sent() {
    let sent = RefCell::new(None);
    let f = |b: &Value| { *sent.borrow_mut() = Some(b.clone()); Ok((200, Some(json!({"text": "ok"})))) };
    let line = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_session_plan","_meta":{"claudecode/toolUseId":"toolu_1"}}}"#;
    answer(line, &in_pane(), &f).unwrap();
    assert!(sent.into_inner().unwrap().get("session").is_none(), "Claude Code gives no session id");
}

#[test]
fn outside_a_pane_each_tool_says_so_and_nothing_is_sent() {
    let outside = [env(None, None, None), env(Some(TMUX), None, None), env(None, Some("%3"), None),
                   env(Some(TMUX), Some("%x"), None), env(Some(TMUX), Some("%"), None),
                   env(Some(",1,0"), Some("%3"), None)];
    for env in &outside {
        for t in tool_names().into_iter().chain(mcp_meta::META) {
            let args = match t {
                "search_tools" => json!({"query": "create a task"}),
                "get_tool_info" => json!({"names": ["get_task"]}),
                "execute_tool" => json!({"name": "get_task", "arguments": {"id": "T-1"}}),
                "update_session_plan" => json!({"items": [{"text": "a", "status": "pending"}]}),
                "list_tasks" | "get_session_plan" | "list_reports" => json!({}),
                "create_report" => json!({"title": "t", "summary": "s", "body": "b"}),
                "append_to_report" => json!({"id": "R_T-1", "text": "a"}),
                "attach_report_file" => json!({"id": "R_T-1", "name": "a", "text": "b"}),
                "update_report" => json!({"id": "R_T-1", "title": "a"}),
                "create_task" => json!({"title": "Bug: t", "text": "x", "severity": "P2"}),
                "move_task" => json!({"id": "T-1", "to": "DONE"}),
                "add_comment" => json!({"id": "T-1", "text": "a"}),
                "ask_human" => json!({"id": "T-1", "questions": "a"}),
                "wait_for_task" => json!({"id": "T-1", "on": "T-2", "why": "a"}),
                "finish_task" | "integrate" => json!({"id": "T-1", "result": "a"}),
                "attach_file" => json!({"task": "T-1", "name": "a", "text": "b"}),
                "get_file" => json!({"task": "T-1", "name": "a"}),
                "integration_return" => json!({"task": "T-1", "analysis": "a"}),
                "integration_recheck" => json!({}),
                "integration_add_fix" => json!({"commit": "abc"}),
                "link_task" => json!({"id": "T-1", "list": "blocked_by", "task": "T-2"}),
                "send_feedback" => json!({"category": "issue", "text": "a"}),
                "request_design_review" | "record_design_review" =>
                    serde_json::from_str(crate::cli::mcp_catalog::card(t).unwrap().example).unwrap(),
                _ => json!({"id": "T-1"}),
            };
            let (r, sent) = tool(t, args, env, Err(()));
            assert_eq!(r, json!({"content": [{"type": "text", "text": NOT_IN_PANE}], "isError": true}), "{t}");
            assert!(sent.is_none());
        }
    }
}

#[test]
fn terminumd_down_or_refusing_is_an_error_result() {
    let (r, sent) = tool("get_session_plan", json!({}), &in_pane(), Err(()));
    assert_eq!((r["content"][0]["text"].clone(), r["isError"].clone()), (json!(DOWN), json!(true)));
    assert!(sent.is_some());
    let (r, _) = tool("get_session_plan", json!({}), &in_pane(), Ok((403, Some(json!({"error": "forbidden", "message": "not a pane of terminum"})))));
    assert_eq!(r["content"][0]["text"], "terminum refused the call: not a pane of terminum");
    let (r, _) = tool("get_session_plan", json!({}), &in_pane(), Ok((404, None)));
    assert_eq!((r["content"][0]["text"].clone(), r["isError"].clone()), (json!("terminum refused the call: HTTP 404"), json!(true)));
    let (r, _) = tool("get_session_plan", json!({}), &in_pane(), Ok((200, Some(json!({"ok": true})))));
    assert_eq!(r["isError"], true, "a 200 without text is no answer");
}

#[test]
fn update_session_plan_is_checked_before_it_goes() {
    let item = |t: &str, s: &str| json!({"text": t, "status": s});
    assert_eq!(refused("update_session_plan", json!({})).lines().next(), Some(crate::cli::mcp_plan::NOTHING), "nothing to store");
    assert!(refused("update_session_plan", json!({"items": "[]"})).contains("items must be a list"));
    // AC-155: an argument it does not have is refused by name, never dropped
    for name in ["plan", "item"] {
        let alone = refused("update_session_plan", json!({name: []}));
        assert!(alone.contains(&format!("\"{name}\" is no argument of update_session_plan(")), "{alone}");
    }
    let plan = refused("update_session_plan", json!({"plan": "[]", "steps": [], "doing": "x"}));
    assert!(plan.starts_with("\"plan\", \"steps\" are no arguments of update_session_plan(doing?, eta_minutes?, items?: [...], title?)"), "{plan}");
    assert!(refused("update_session_plan", json!({"items": []})).contains("send the whole plan"));
    assert!(refused("update_session_plan", json!({"items": vec![item("a", "pending"); 51]})).contains("at most 50"));
    let long = "x".repeat(201);
    assert!(refused("update_session_plan", json!({"items": [item(&long, "pending")]})).contains("items[0].text is over 200"));
    let bad = refused("update_session_plan", json!({"items": [item("a", "pending"), item("b", "done")]}));
    assert!(bad.contains("items[1].status") && bad.contains("pending, in_progress, completed, blocked"), "{bad}");
    assert!(refused("update_session_plan", json!({"items": [{"text": "a"}]})).contains("status is required: one of pending"));
    assert!(refused("update_session_plan", json!({"items": [item(" ", "pending")]})).contains("items[0].text is empty"));
    assert!(refused("update_session_plan", json!({"items": ["a"]})).contains("items[0] must be an object"));
    for eta in [json!(0), json!(1441), json!(-5), json!(2.5), json!(30.0), json!("45")] {
        assert!(refused("update_session_plan", json!({"items": [item("a", "pending")], "eta_minutes": eta})).contains("from 1 to 1440"), "{eta}");
    }
    assert!(refused("update_session_plan", json!({"items": [item("a", "pending")], "doing": "d".repeat(121)})).contains("doing is over 120"));
    assert!(refused("update_session_plan", json!({"items": [item("a", "pending")], "title": "t".repeat(81)})).contains("title is over 80"));
    assert!(refused("update_session_plan", json!([1])).contains("must be an object"));
    // the edges kept: 50 items, 200 characters (not bytes), 1 and 1440 minutes (integers only, as terminumd takes them)
    for (n, eta) in [(50, json!(1)), (1, json!(1440))] {
        let args = json!({"items": vec![item(&"é".repeat(200), "blocked"); n], "eta_minutes": eta});
        assert!(checked("update_session_plan", &args).is_ok(), "{n} {eta}");
    }
}

#[test]
fn mcp_is_a_command_without_arguments() {
    let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert_eq!(crate::cli::parse(&args(&["mcp"])), Ok(crate::cli::Cmd::Mcp));
    assert!(crate::cli::parse(&args(&["mcp", "x"])).is_err());
    assert!(crate::cli::wanted(&args(&["/Users/alex/.terminum/bin/terminumd", "mcp"])));
}

#[test]
fn outside_tmux_initialize_has_no_instructions_and_no_tools() {
    for env in [env(None, None, None), env(Some(TMUX), None, None), env(None, Some("%3"), None)] {
        let say = |line: &str| -> Value { serde_json::from_str(&answer(line, &env, &no_call).unwrap()).unwrap() };
        let init = say(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#);
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert!(init["result"].get("instructions").is_none(), "{init}");
        assert_eq!(say(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)["result"], json!({"tools": []}));
    }
    assert_eq!(ask(r#"{"jsonrpc":"2.0","id":0,"method":"initialize"}"#)["result"]["instructions"], worker(), "in a pane: kept");
    assert_eq!(ask(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)["result"]["tools"].as_array().unwrap().len(), mcp_meta::listed(Role::Worker).len());
}

#[test]
fn lengths_count_after_cleaning_and_eta_is_an_integer() {
    let padded = format!("{}{}", "x".repeat(200), "\u{202E}\u{7}".repeat(20));
    let (r, sent) = tool("update_session_plan", json!({"items": [{"text": padded, "status": "pending"}]}), &in_pane(), Err(()));
    assert_eq!(sent.unwrap()["args"]["items"][0]["text"], "x".repeat(200), "{r}");
    assert!(refused("update_session_plan", json!({"items": [{"text": "\u{2066}\u{7}", "status": "pending"}]})).contains("empty"));
    assert!(refused("update_session_plan", json!({"items": [{"text": "a", "status": "pending"}], "eta_minutes": 30.0})).contains("whole number"));
}

#[test]
fn a_probe_nobody_knows_gives_no_tools_and_no_instructions() {
    let e = env(Some(TMUX), Some("%3"), None);
    let probes = RefCell::new(Vec::new());
    let f = |b: &Value| {
        probes.borrow_mut().push(b.clone());
        Ok((200, Some(json!({"text": NOT_IN_PANE, "error": true}))))
    };
    let init: Value = serde_json::from_str(&answer(r#"{"jsonrpc":"2.0","id":0,"method":"initialize"}"#, &e, &f).unwrap()).unwrap();
    assert!(init["result"].get("instructions").is_none(), "{init}");
    let list: Value = serde_json::from_str(&answer(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#, &e, &f).unwrap()).unwrap();
    assert_eq!(list["result"]["tools"], json!([]));
    let p = probes.into_inner();
    assert_eq!(p.len(), 1, "probed once");
    assert_eq!(p[0], json!({"socket": "terminum", "socket_path": "/private/tmp/tmux-501/terminum", "pane": "%3", "tool": "probe", "args": {}}));
    let outside = env(None, None, None);
    let r = answer(r#"{"jsonrpc":"2.0","id":0,"method":"initialize"}"#, &outside, &|_: &Value| Ok((200, Some(json!({"text": "ok"}))))).unwrap();
    assert!(!r.contains("instructions"), "outside a pane: no instructions, nothing asked");
}

/// A terminumd restarting or a host's link down when the agent starts: the tools are offered
/// (each says DOWN while it lasts), and the pane is asked about again until a sink answers.
#[test]
fn nothing_up_at_the_start_still_offers_the_tools_and_asks_again() {
    let e = env(Some(TMUX), Some("%3"), None);
    let up = std::cell::Cell::new(false);
    let probes = std::cell::Cell::new(0);
    let f = |b: &Value| {
        if b["tool"] == "probe" { probes.set(probes.get() + 1); }
        if up.get() { Ok((200, Some(json!({"text": NOT_IN_PANE, "error": true})))) } else { Err(Down) }
    };
    let say = |line: &str| -> Value { serde_json::from_str(&answer(line, &e, &f).unwrap()).unwrap() };
    let init = say(r#"{"jsonrpc":"2.0","id":0,"method":"initialize"}"#);
    assert_eq!(init["result"]["instructions"], worker(), "nothing up: offered");
    let list = say(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), mcp_meta::listed(Role::Worker).len());
    assert_eq!(probes.get(), 2, "a probe that reached nobody is not kept");
    let call = say(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"get_session_plan","arguments":{}}}"#);
    assert_eq!(call["result"]["content"][0]["text"], DOWN, "{call}");
    up.set(true);
    let list = say(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#);
    assert_eq!(list["result"]["tools"], json!([]), "up and not knowing the pane: none, kept");
    let _ = answer(r#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#, &e, &f);
    assert_eq!(probes.get(), 3);
}

#[test]
fn a_link_that_knows_the_pane_gives_the_tools() {
    use super::super::sinks::first_knowing;
    let e = env(Some(TMUX), Some("%3"), None);
    let sinks: Vec<std::path::PathBuf> = ["local", "mac-a"].iter().map(std::path::PathBuf::from).collect();
    // the local terminumd does not know the pane, the Mac's link does
    let f = |_: &Value| first_knowing(&sinks, |p| Ok((200, Some(if p.to_str() == Some("local") {
        json!({"text": NOT_IN_PANE, "error": true})
    } else {
        json!({"text": "ok"})
    }))));
    let init: Value = serde_json::from_str(&answer(r#"{"jsonrpc":"2.0","id":0,"method":"initialize"}"#, &e, &f).unwrap()).unwrap();
    assert_eq!(init["result"]["instructions"], worker());
    let list: Value = serde_json::from_str(&answer(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#, &e, &f).unwrap()).unwrap();
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), mcp_meta::listed(Role::Worker).len());
}

/// What every session in a terminum pane pays for terminum's tools stays small (the owner
/// asked for compact descriptions): the instructions within 512 characters, each tool's
/// description within 500, all the listed tools' JSON within 3,200: what the catalog adds behind search_tools costs nothing here (AC-155).
#[test]
fn the_tools_stay_compact() {
    let t = Value::Array(mcp_meta::listed(Role::Worker));
    let sizes: Vec<(String, usize)> = t.as_array().unwrap().iter().map(|x| (x["name"].to_string(), x["description"].as_str().unwrap().len())).collect();
    eprintln!("instructions {} tools {} descriptions {sizes:?}", INSTRUCTIONS.len(), t.to_string().len());
    assert!(INSTRUCTIONS.len() <= 512 && t.to_string().len() <= 3200, "{} {}", INSTRUCTIONS.len(), t.to_string().len());
    assert!(sizes.iter().all(|(_, n)| *n <= 500), "{sizes:?}");
}

/// A forward that answers a probe with `role` and any call with its tool's name.
fn as_role(role: &'static str) -> impl Fn(&Value) -> Result<(u16, Option<Value>), Down> {
    move |body: &Value| Ok((200, Some(if body["tool"] == "probe" { json!({"text": "terminum knows this pane.", "error": false, "role": role}) } else { json!({"text": format!("ran {}", body["tool"].as_str().unwrap()), "error": false}) })))
}

fn asked(e: &Env, forward: Forward, method: &str, params: Value) -> Value {
    serde_json::from_str(&answer(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string(), e, forward).unwrap()).unwrap()
}

fn tool_text(e: &Env, forward: Forward, name: &str, args: Value) -> (String, bool) {
    let r = asked(e, forward, "tools/call", json!({"name": name, "arguments": args}));
    (r["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(), r["result"]["isError"] == true)
}

#[test]
fn ac174_a_worker_s_session_neither_finds_nor_runs_a_manager_s_tool() {
    let (e, forward) = (env(Some(TMUX), Some("%3"), None), as_role("worker"));
    let init = asked(&e, &forward, "initialize", json!({}));
    assert_eq!(init["result"]["instructions"], worker(), "a worker is told nothing of a manager");
    let listed = asked(&e, &forward, "tools/list", json!({}))["result"]["tools"].to_string();
    assert!(!listed.contains("run_task") && !listed.contains("sessions (") && !listed.contains("agents ("), "its search names no manager's area");
    let (found, _) = tool_text(&e, &forward, "search_tools", json!({"query": "run a task on an agent", "limit": 10}));
    for theirs in crate::roles::MANAGER_TOOLS {
        assert!(!found.contains(&format!("{theirs}(")), "{theirs} in {found}");
        let (said, refused) = tool_text(&e, &forward, "execute_tool", json!({"name": theirs, "arguments": {}}));
        assert!(refused && said.starts_with(&format!("No tool is named {theirs:?}")), "{said}");
        let (said, refused) = tool_text(&e, &forward, "get_tool_info", json!({"names": [theirs]}));
        assert!(refused && said.starts_with(&format!("No tool is named {theirs:?}")), "{said}");
        assert!(asked(&e, &forward, "tools/call", json!({"name": theirs, "arguments": {}}))["error"]["message"].as_str().unwrap().starts_with("Unknown tool"));
    }
    let (empty, _) = tool_text(&e, &forward, "search_tools", json!({"query": "zzz qqq"}));
    assert!(!empty.contains("run_task"), "the areas listed are a worker's: {empty}");
}

#[test]
fn ac174_a_manager_s_session_finds_and_runs_its_tools() {
    let (e, forward) = (env(Some(TMUX), Some("%3"), None), as_role("manager"));
    let init = asked(&e, &forward, "initialize", json!({}));
    assert_eq!(init["result"]["instructions"], format!("{INSTRUCTIONS}{LEAVES}{MANAGER_INSTRUCTIONS}{OF_THE_BOSS}"));
    assert!(asked(&e, &forward, "tools/list", json!({}))["result"]["tools"].to_string().contains("sessions (the project's sessions"));
    for (query, tool) in [("start a task on an agent", "run_task"), ("add a new agent to the pool", "create_agent"), ("run a schedule now", "run_schedule"), ("promote queued task to front", "promote_queued_task"),
                          ("type text into a session", "send_to_session"), ("close a session", "close_session"), ("what is running", "list_runs"), ("costs statistics", "get_dashboard"),
                          ("move a task to another project", "move_task_to_project")] {
        let (found, _) = tool_text(&e, &forward, "search_tools", json!({"query": query}));
        assert!(found.contains(&format!("{tool}(")), "{query}: {found}");
    }
    assert_eq!(tool_text(&e, &forward, "execute_tool", json!({"name": "run_task", "arguments": {"id": "TERM-1", "agent": "Opus"}})), ("ran run_task".to_string(), false));
    // a call's shape is checked before it goes
    let (said, refused) = tool_text(&e, &forward, "execute_tool", json!({"name": "run_task", "arguments": {}}));
    assert!(refused && said.starts_with("id is required\n\nHow to call it: run_task("), "its first refusal carries its card (AC-155): {said}");
    // a worker's tools stay its own too
    assert!(tool_text(&e, &forward, "search_tools", json!({"query": "create a task"})).0.contains("create_task("));
}

#[test]
fn ac174_a_session_that_becomes_known_as_manager_later_finds_its_tools_then() {
    let role = std::cell::Cell::new("worker");
    let forward = |body: &Value| as_role(role.get())(body);
    let e = env(Some(TMUX), Some("%3"), None);
    assert!(!tool_text(&e, &forward, "search_tools", json!({"query": "start a task on an agent"})).0.contains("run_task("));
    role.set("manager");
    assert!(tool_text(&e, &forward, "search_tools", json!({"query": "start a task on an agent"})).0.contains("run_task("));
}

/// AC-155: a tool's first refusal in a session carries its card (signature, whole description,
/// example), once; a session that read the card with get_tool_info, or a call terminum never
/// answered, gets none.
#[test]
fn ac155_a_tools_first_refusal_carries_its_card_once() {
    let no = |text: &str| Ok((200, Some(json!({"text": text, "error": true}))));
    let card = mcp_meta::card_text(Role::Worker, "create_task").unwrap();
    assert!(card.starts_with("How to call it: create_task(") && card.contains("Bug:, Feat:, Debt:, Story:") && card.contains("\nExample: execute_tool({"), "{card}");
    let text = |r: &Value| r["content"][0]["text"].as_str().unwrap().to_string();
    let args = json!({"name": "create_task", "arguments": {"title": "a gap", "text": "x", "severity": "P2"}});
    let e = in_pane();
    let (r, _) = tool("execute_tool", args.clone(), &e, no("Give it a type: Feature, Bug, Debt or Story."));
    assert_eq!(r["isError"], true);
    assert_eq!(text(&r), format!("Give it a type: Feature, Bug, Debt or Story.\n\n{card}"));
    let (r, _) = tool("execute_tool", args.clone(), &e, no("Give it a type: Feature, Bug, Debt or Story."));
    assert_eq!(text(&r), "Give it a type: Feature, Bug, Debt or Story.", "once a session");
    // refused here (the arguments' shape) carries it as well; a success never
    let e = in_pane();
    let (r, sent) = tool("execute_tool", json!({"name": "get_task", "arguments": {}}), &e, Err(()));
    assert!(sent.is_none() && text(&r).starts_with("id is required\n\nHow to call it: get_task("), "{}", text(&r));
    let (r, _) = tool("execute_tool", json!({"name": "add_comment", "arguments": {"id": "T-1", "text": "a"}}), &e, Ok((200, Some(json!({"text": "Comment kept on T-1."})))));
    assert_eq!(text(&r), "Comment kept on T-1.");
    // read with get_tool_info first: no card under its refusal
    let e = in_pane();
    let (r, _) = tool("get_tool_info", json!({"names": ["create_task"]}), &e, Err(()));
    assert_eq!(r["isError"], false);
    let (r, _) = tool("execute_tool", args.clone(), &e, no("Give it a type: Feature, Bug, Debt or Story."));
    assert_eq!(text(&r), "Give it a type: Feature, Bug, Debt or Story.");
    // terminum down: no card, and the next refusal still gets it
    let e = in_pane();
    let (r, _) = tool("execute_tool", args.clone(), &e, Err(()));
    assert_eq!(text(&r), DOWN);
    let (r, _) = tool("execute_tool", args, &e, no("Give it a type: Feature, Bug, Debt or Story."));
    assert!(text(&r).contains("How to call it: create_task("));
}

/// AC-301: an intent leaves the arguments and goes beside them, for a listed tool and through execute_tool alike.
#[test]
fn ac301_an_intent_goes_beside_the_arguments() {
    let ok = || Ok((200, Some(json!({"text": "ok"}))));
    let (r, sent) = tool("get_task", json!({"id": "T-1", "intent": "read its acceptance cases"}), &in_pane(), ok());
    let sent = sent.unwrap();
    assert_eq!((r["isError"].clone(), sent["args"].clone(), sent["intent"].clone()), (json!(false), json!({"id": "T-1"}), json!("read its acceptance cases")));
    let (_, sent) = tool("execute_tool", json!({"name": "list_tasks", "arguments": {"status": "TODO", "intent": "look for a duplicate"}}), &in_pane(), ok());
    let sent = sent.unwrap();
    assert_eq!((sent["tool"].clone(), sent["args"].clone(), sent["intent"].clone()), (json!("list_tasks"), json!({"status": "TODO"}), json!("look for a duplicate")));
    // none given, or no text: none sent, the call as before
    for args in [json!({"id": "T-1"}), json!({"id": "T-1", "intent": 7})] {
        assert!(tool("get_task", args, &in_pane(), ok()).1.unwrap().get("intent").is_none());
    }
}
