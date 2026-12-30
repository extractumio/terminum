// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use serde_json::json;

use super::*;
use crate::cli::mcp;

/// The cases whose tool is not where `found` wants it in the first three hits.
fn misses(cases: &[(&str, &str)], found: impl Fn(&[String], &str) -> bool) -> String {
    cases.iter().filter_map(|(query, want)| {
        let got = catalog::index(Role::Worker).search(query, 3);
        (!found(&got, want)).then(|| format!("{query:?}: {got:?}, want {want}"))
    }).collect::<Vec<_>>().join("\n")
}

/// What an agent asks, and the tool it must get first: the search's specification. A new tool
/// adds its phrasings here.
const GOLDEN: [(&str, &str); 51] = [
    ("change a task's priority", "update_task"),
    ("bump the severity of a ticket", "update_task"),
    ("reprioritize an issue", "update_task"),
    ("lower priority to P3", "update_task"),
    ("make a task a subtask of another", "update_task"),
    ("make it a subtask of T-3", "update_task"),
    ("move a task under another task", "update_task"),
    ("take a task out of its parent", "update_task"),
    ("rename a task", "update_task"),
    ("edit a task's text", "update_task"),
    ("archive a done task", "update_task"),
    ("delete the task", "update_task"),
    ("remove a card from the board", "update_task"),
    ("create a task", "create_task"),
    ("file a bug", "create_task"),
    ("open a new ticket", "create_task"),
    ("add a feature request", "create_task"),
    ("record tech debt left to do", "create_task"),
    ("list the open tasks", "list_tasks"),
    ("see the board", "list_tasks"),
    ("find tasks with severity P1", "list_tasks"),
    ("what is in the backlog", "list_tasks"),
    ("read a task", "get_task"),
    ("show a ticket's details and comments", "get_task"),
    ("claim a task", "take_task"),
    ("assign the task to me", "take_task"),
    ("start working on a task", "take_task"),
    ("I need a human", "ask_human"),
    ("wait until another task is done", "wait_for_task"),
    ("it needs the change of TERM-9 first", "wait_for_task"),
    ("start a prerequisite for my worker", "wait_for_task"),
    ("block the task waiting for a person", "ask_human"),
    ("move my task to another column", "move_task"),
    ("change a task's status to failed", "move_task"),
    ("mark my task done", "finish_task"),
    ("close the ticket with its result", "finish_task"),
    ("complete my task", "finish_task"),
    ("leave a comment on a task", "add_comment"),
    ("reply on a ticket", "add_comment"),
    ("add a note to an issue", "add_comment"),
    ("attach a screenshot to a task", "attach_file"),
    ("upload a log file", "attach_file"),
    ("download the attachment", "get_file"),
    ("get a task's file", "get_file"),
    ("update my plan", "update_session_plan"),
    ("report progress and the ETA", "update_session_plan"),
    ("what is my plan", "get_session_plan"),
    ("give feedback to terminum's owner", "send_feedback"),
    ("this tool's description is confusing", "send_feedback"),
    ("suggest an improvement to terminum", "send_feedback"),
    ("a tool misled me and wasted time", "send_feedback"),
];

/// What a manager asks of what agents told (AC-300, AC-301).
#[test]
fn ac300_a_manager_finds_what_agents_told_and_a_worker_does_not() {
    for (query, want) in [("read agents' feedback", "list_feedback"), ("why agents call a tool", "list_intents")] {
        assert_eq!(catalog::index(Role::Manager).search(query, 3).first().map(String::as_str), Some(want), "{query}");
        assert!(!catalog::index(Role::Worker).search(query, 5).iter().any(|got| got == want), "{query}: a worker finds no {want}");
    }
}

/// Each tool of the list shows an optional intent in its schema and signature, no other tool does (AC-301).
#[test]
fn ac301_the_tools_that_take_an_intent_say_so() {
    use crate::feedback::intents::{FIELD, TOOLS};
    for d in catalog::definitions() {
        let (name, schema) = (d["name"].as_str().unwrap(), &d["inputSchema"]);
        assert_eq!(schema["properties"].get(FIELD).is_some(), TOOLS.contains(&name), "{name}");
        assert!(!schema["required"].as_array().unwrap().iter().any(|r| r == FIELD), "{name}: never required");
    }
    for name in TOOLS {
        assert!(catalog::definition(name).is_some(), "{name} is a tool");
    }
    let out = search(&json!({"query": "read a task"}), Role::Worker).unwrap();
    assert!(out.contains("get_task(id, intent?, page?)"), "{out}");
}

/// Looser phrasings: the tool is among the first three, the agent choosing by their lines.
const NEAR: [(&str, &str); 10] = [
    ("prioritize this bug higher", "update_task"),
    ("split a task into subtasks", "update_task"),
    ("group tasks under an epic", "update_task"),
    ("escalate to the user", "ask_human"),
    ("give up on the task, it failed", "move_task"),
    ("postpone a task", "move_task"),
    ("what should I work on next", "list_tasks"),
    ("see the comments of a task", "get_task"),
    ("mark a step of my plan done", "update_session_plan"),
    ("add a document to the ticket", "attach_file"),
];

#[test]
fn ac155_a_looser_phrasing_finds_its_tool_among_three() {
    let wrong = misses(&NEAR, |got, want| got.iter().any(|g| g == want));
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn ac155_each_phrasing_finds_its_tool_first() {
    let wrong = misses(&GOLDEN, |got, want| got.first().is_some_and(|g| g == want));
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn ac155_every_tool_has_its_card_and_a_valid_example() {
    let cards: Vec<&str> = catalog::CARDS.iter().map(|c| c.name).collect();
    assert_eq!(cards, mcp::tool_names(), "one card for each tool, in its order");
    for c in catalog::CARDS {
        let example: Value = serde_json::from_str(c.example).unwrap_or_else(|e| panic!("{}: {e}", c.name));
        assert!(mcp::checked(c.name, &example).is_ok(), "{}'s example is refused", c.name);
        assert!(catalog::AREAS.iter().any(|(a, _)| *a == c.area), "{}: no area {}", c.name, c.area);
    }
}

/// Each place terminum's words name `name` outside a call: none may be, but for a listed tool. A call
/// is `execute_tool("name", {a, b?})`: its arguments the tool's own, every required one there, `?` on
/// an optional one. A source's `//` comment lines are no words of terminum's: no agent reads them.
fn uncalled(words: &str, name: &str) -> Vec<String> {
    let spoken: Vec<&str> = words.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
    let text = spoken.join("\n").replace("\\\"", "\"").replace("{{", "{").replace("}}", "}");
    let schema = &catalog::definition(name).unwrap()["inputSchema"];
    let required: Vec<&str> = schema["required"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let mut wrong = Vec::new();
    for (at, _) in text.match_indices(name) {
        let after = &text[at + name.len()..];
        let word = !text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') && !after.starts_with(|c: char| c.is_alphanumeric() || c == '_');
        if !word {
            continue;
        }
        let Some(args) = text[..at].ends_with("execute_tool(\"").then(|| after.strip_prefix("\", {")).flatten().and_then(|a| a.split_once('}')) else {
            wrong.push(format!("{name} at {at}: not as execute_tool(\"{name}\", {{...}})"));
            continue;
        };
        let given: Vec<(&str, bool)> = args.0.split(',').map(str::trim).filter(|a| !a.is_empty()).map(|a| (a.trim_end_matches('?'), a.ends_with('?'))).collect();
        for (arg, optional) in &given {
            if schema["properties"].get(arg).is_none() || (*optional && required.contains(arg)) {
                wrong.push(format!("{name} at {at}: {arg} is not its argument as written"));
            }
        }
        wrong.extend(required.iter().filter(|r| !given.iter().any(|(g, _)| g == *r)).map(|r| format!("{name} at {at}: {r} is required")));
    }
    wrong
}

#[test]
fn ac155_terminum_s_words_call_a_tool_not_listed_by_execute_tool() {
    // sources by include_str!, never a constant's path: scripts/check_changed.py runs this test when one changes
    let words = [mcp::INSTRUCTIONS, include_str!("../dispatcher/press.rs"), include_str!("../dispatcher/acts.rs"), include_str!("../dispatcher/fire.rs"), include_str!("../tasks/closeout.rs"), include_str!("../plans.rs")];
    let wrong: Vec<String> = mcp::tool_names().into_iter().filter(|n| !DIRECT.contains(n)).flat_map(|n| words.iter().flat_map(move |w| uncalled(w, n))).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let listed: Vec<String> = listed(Role::Worker).iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(listed, ["search_tools", "get_tool_info", "execute_tool", "update_session_plan"]);
}

#[test]
fn ac155_a_name_outside_its_call_or_a_wrong_argument_is_found() {
    assert_eq!(uncalled("call get_task now", "get_task").len(), 1);
    assert_eq!(uncalled(r#"execute_tool("get_task", {page})"#, "get_task").len(), 1, "id is required");
    assert_eq!(uncalled(r#"execute_tool("get_task", {id, page, task})"#, "get_task").len(), 1, "task is no argument of it");
    assert_eq!(uncalled(r#"execute_tool("get_task", {id?})"#, "get_task").len(), 1, "a required one is not optional");
    assert!(uncalled(r#"execute_tool("get_task", {id, page?})"#, "get_task").is_empty());
    assert!(uncalled("/// Why get_task answers\n    //! get_task too", "get_task").is_empty(), "a comment is no word to an agent");
}

#[test]
fn ac155_search_answers_signatures_or_the_areas() {
    let out = search(&json!({"query": "move my task to another column"}), Role::Worker).unwrap();
    assert!(out.starts_with("Tools for \"move my task to another column\", best first"), "{out}");
    assert!(out.contains("1. move_task(id, to: TODO|IN PROGRESS|FAILED|DONE, waits_for?, why?) [tasks]: Moves a task of your project to another column (status): yours, or one no human's RUN holds elsewhere."), "{out}");
    assert!(out.contains("execute_tool"), "{out}");
    let none = search(&json!({"query": "zzz qqq"}), Role::Worker).unwrap();
    assert!(none.starts_with("No tool matches \"zzz qqq\"") && none.contains("files (on a task: attach, get): attach_file, get_file"), "{none}");
    assert_eq!(search(&json!({"query": "find a task", "limit": 1}), Role::Worker).unwrap().lines().filter(|l| l.starts_with(char::is_numeric)).count(), 1);
    assert!(search(&json!({}), Role::Worker).unwrap_err().starts_with("query is required"));
    assert!(search(&json!({"query": "  "}), Role::Worker).unwrap_err().starts_with("query is required"));
    assert!(search(&json!({"query": "x".repeat(501)}), Role::Worker).unwrap_err().contains("over 500"));
    for bad in [json!(0), json!(11), json!("3"), json!(-1)] {
        assert!(search(&json!({"query": "a task", "limit": bad}), Role::Worker).unwrap_err().starts_with("limit"), "{bad}");
    }
}

#[test]
fn ac155_get_tool_info_gives_schema_hints_and_an_example() {
    let out: Value = serde_json::from_str(&describe(&json!({"names": ["update_task", "list_tasks"]}), Role::Worker).unwrap().0).unwrap();
    assert_eq!(out[0]["name"], "update_task");
    assert_eq!(out[0]["inputSchema"]["properties"]["severity"]["enum"], json!(["P0", "P1", "P2", "P3"]));
    assert_eq!(out[0]["example"]["name"], "execute_tool");
    assert_eq!(out[0]["example"]["arguments"]["name"], "update_task");
    assert_eq!(out[1]["annotations"]["readOnlyHint"], true);
    assert_eq!(serde_json::from_str::<Value>(&describe(&json!({"names": "get_file"}), Role::Worker).unwrap().0).unwrap()[0]["name"], "get_file", "a bare name is a list of one");
    assert!(describe(&json!({"names": ["update_tasks"]}), Role::Worker).unwrap_err().contains("Nearest: update_task"));
    assert!(describe(&json!({"names": []}), Role::Worker).is_err());
    assert!(describe(&json!({"names": ["a", "b", "c", "d", "e", "f"]}), Role::Worker).is_err());
}

#[test]
fn ac155_execute_tool_runs_a_catalog_tool_only() {
    assert_eq!(target(&json!({"name": "list_tasks", "arguments": {"status": "TODO"}}), Role::Worker).unwrap(), ("list_tasks", json!({"status": "TODO"})));
    assert_eq!(target(&json!({"name": "get_session_plan"}), Role::Worker).unwrap(), ("get_session_plan", json!({})), "arguments default to none");
    assert!(target(&json!({"name": "execute_tool", "arguments": {}}), Role::Worker).unwrap_err().contains("directly"));
    assert!(target(&json!({"name": "search_tools"}), Role::Worker).unwrap_err().contains("directly"));
    // search_tools and get_tool_info asked through execute_tool answer as themselves; execute_tool never runs itself
    let names = json!({"names": ["get_task"]});
    assert_eq!(unwrapped("execute_tool", &json!({"name": "get_tool_info", "arguments": names})), ("get_tool_info", &names));
    assert_eq!(unwrapped("execute_tool", &json!({"name": "search_tools"})), ("search_tools", &Value::Null));
    let (own, itself) = (json!({"name": "get_task", "arguments": {"id": "T-1"}}), json!({"name": "execute_tool"}));
    assert_eq!((unwrapped("execute_tool", &own), unwrapped("execute_tool", &itself)), (("execute_tool", &own), ("execute_tool", &itself)));
    assert!(target(&json!({"name": "drop_table"}), Role::Worker).unwrap_err().starts_with("No tool is named \"drop_table\""));
    assert_eq!(target(&json!({"name": "add_comment", "arguments": "x"}), Role::Worker).unwrap(), ("add_comment", json!("x")), "`checked` refuses it");
    assert!(target(&json!({}), Role::Worker).unwrap_err().starts_with("name is required"));
}

#[test]
fn ac155_a_field_whose_example_is_a_number_may_come_as_one() {
    // an agent sends a count as a number: a field the catalog shows with digits is taken either way
    for card in super::super::mcp_catalog::CARDS {
        let example: Value = serde_json::from_str(card.example).unwrap();
        for (field, value) in example.as_object().into_iter().flatten() {
            if value.as_str().is_some_and(|v| v.parse::<i64>().is_ok()) {
                assert!(super::super::mcp_tasks::NUMBERS.contains(&field.as_str()), "{}: {field} is no number's field", card.name);
            }
        }
    }
}

#[test]
fn ac155_examples_agree_with_the_server() {
    use crate::tasks::closeout::{missing, not_done, SECTIONS};
    for name in ["finish_task", "integrate"] {
        let example = example_call(Role::Worker, catalog::card(name).unwrap());
        let result = example["arguments"]["result"].as_str().unwrap();
        assert_eq!(missing(result, &SECTIONS), Vec::<&str>::new(), "{name}");
        assert!(!not_done(result));
    }
}

#[test]
fn ac155_only_ask_human_can_start_a_wait() {
    let example = example_call(Role::Worker, catalog::card("move_task").unwrap());
    assert_ne!(example["arguments"]["to"], "WAIT FOR HUMAN");
    for (tool, field, allowed) in [("move_task", "to", false), ("list_tasks", "status", true)] {
        let values = &catalog::definition(tool).unwrap()["inputSchema"]["properties"][field]["enum"];
        assert_eq!(values.as_array().unwrap().contains(&json!("WAIT FOR HUMAN")), allowed);
    }
    assert!(mcp::checked("move_task", &json!({"id":"T-1","to":"WAIT FOR HUMAN"})).unwrap_err().contains("ask_human"));
}

#[test]
fn ac155_describe_the_public_wrappers_in_a_batch() {
    let args = json!({"names":["execute_tool","get_task","get_tool_info","search_tools"]});
    let (text, cards) = describe(&args, Role::Worker).unwrap();
    let defs: Vec<Value> = serde_json::from_str(&text).unwrap();
    assert_eq!(cards, ["get_task"]);
    for d in definitions(Role::Worker) {
        assert!(defs.contains(&d));
    }
    // a name that is no tool of the role is said under the others' answer; alone, it is the error
    let (mixed, cards) = describe(&json!({"names":["execute_tool","run_task", "get_task"]}), Role::Worker).unwrap();
    let (known, wrong) = mixed.split_once('\n').unwrap();
    assert_eq!(serde_json::from_str::<Value>(known).unwrap().as_array().unwrap().len(), 2);
    assert!(wrong.starts_with("No tool is named \"run_task\"."), "{wrong}");
    assert_eq!(cards, ["get_task"]);
    let none = describe(&json!({"names":["run_task", "list_comments"]}), Role::Worker).unwrap_err();
    assert!(none.lines().count() == 2 && none.lines().nth(1).is_some_and(|l| l.starts_with("No tool is named \"list_comments\". Nearest: ") && l.contains("get_task")), "{none}");
    // `name` is taken as `names` is, one name or a list
    for args in [json!({"name": "get_task"}), json!({"name": ["get_task"]}), json!({"names": "get_task"}), json!({"names": null, "name": "get_task"})] {
        assert_eq!(describe(&args, Role::Worker).unwrap().1, ["get_task"], "{args}");
    }
    assert!(describe(&json!({}), Role::Worker).unwrap_err().contains("{\"names\": [\"create_task\"]}"));
}

#[test]
fn ac155_field_types_cover_the_values_the_checker_accepts() {
    for (name, field, choices) in [
        ("list_reports", "unread", json!(["yes"])),
        ("update_report", "critical", json!(["yes", "no"])),
        ("create_report", "critical", json!(["yes", "no"])),
    ] {
        let properties = &catalog::definition(name).unwrap()["inputSchema"]["properties"];
        assert_eq!(properties[field]["enum"], choices);
    }
    for (name, field) in [("get_task", "page"), ("list_feedback", "days"), ("get_session", "lines")] {
        let properties = &catalog::definition(name).unwrap()["inputSchema"]["properties"];
        assert_eq!(properties[field]["type"], json!(["string", "integer"]));
    }
}

/// An argument a tool does not have was dropped in silence: list_tasks {query} answered the whole board, update_task
/// {comment} kept no comment (AC-155).
#[test]
fn ac155_an_argument_a_tool_does_not_have_is_refused_by_name() {
    assert_eq!(mcp::checked("list_tasks", &json!({"query": "scroll", "status": "TODO", "limit": 20, "page": "2", "intent": "look for a duplicate"})).unwrap(),
        json!({"query": "scroll", "status": "TODO", "limit": "20", "page": "2"}), "its own, an intent beside them");
    assert_eq!(mcp::checked("list_tasks", &json!({"project": "api"})).unwrap_err(),
        "\"project\" is no argument of list_tasks(hours?, hours_of?: updated|created, intent?, limit?, page?, query?, severity?: P0|P1|P2|P3, status?: TODO|IN PROGRESS|WAIT FOR HUMAN|INTEGRATION|FAILED|DONE)");
    assert!(mcp::checked("update_task", &json!({"id": "T-1", "comment": "done", "status": "DONE"})).unwrap_err().starts_with("\"comment\", \"status\" are no arguments of update_task("));
    assert!(mcp::checked("add_comment", &json!({"id": "T-1", "text": "x", "intent": "a note"})).is_ok(), "an intent is no fault on any tool");
    // beside the tool's own faults, so one retry mends them all; a fault that names the argument itself stands alone
    assert_eq!(mcp::checked("move_task", &json!({"id": "T-1", "status": "DONE"})).unwrap_err(),
        "to is required\n\"status\" is no argument of move_task(id, to: TODO|IN PROGRESS|FAILED|DONE, waits_for?, why?)");
    assert_eq!(mcp::checked("finish_task", &json!({"id": "T-1", "result": "r", "report": "x"})).unwrap_err(), crate::tasks::finish::GONE_REPORT);
    assert_eq!(mcp::checked("update_project_setup", &json!({"auto": "on"})).unwrap_err(), "auto: not a setup field; nothing changed");
    assert!(mcp::checked("create_agent", &json!({"name": "A", "nope": 1})).unwrap_err().starts_with("\"nope\" is no argument of create_agent("), "a manager's tool too");
}

/// The owner alone purges the Boss's journal, on the page (terminum-boss.md AC-321; the other ways in: boss/purge_tests.rs).
#[test]
fn ac321_no_role_has_a_tool_that_purges() {
    use crate::supervisor::Level;
    for role in [Role::Worker, Role::Manager, Role::Token { manager: true }, Role::Token { manager: false }, Role::Supervisor(Some(Level::Observer)), Role::Supervisor(Some(Level::Advisor)), Role::Supervisor(Some(Level::Operator)), Role::Boss] {
        let named: Vec<&str> = catalog::cards(role).map(|c| c.name).filter(|name| ["purge", "erase", "journal"].iter().any(|word| name.contains(word))).collect();
        assert!(named.is_empty(), "{role:?}: {named:?}");
    }
}
