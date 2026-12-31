// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-39: what `terminum hook` keeps of an agent's event.

use super::*;

// AC-212, AC-218: one digest names the call, tool and input both, and carries neither
#[test]
fn a_tool_call_digest_tells_the_same_call_from_another_of_the_same_tool() {
    let digest = |tool: &str, input: Value| {
        let hook = json!({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": input});
        event("claude", &hook, "/tmp/tmux-501/terminum,1,0", "%1").unwrap()["tool_call_hash"].as_str().unwrap().to_owned()
    };
    let same = digest("Bash", json!({"command": "cargo test", "timeout": 60}));
    assert_eq!(same.len(), 16);
    assert_eq!(same, digest("Bash", json!({"timeout": 60, "command": "cargo test"})), "key order is no new call");
    assert_ne!(same, digest("Bash", json!({"command": "cargo build", "timeout": 60})), "another command is another call");
    assert_ne!(same, digest("Read", json!({"command": "cargo test", "timeout": 60})), "another tool is another call");
    let out = event("claude", &json!({"hook_event_name": "PreToolUse", "tool_name": "Bash",
        "tool_input": {"command": "echo private-words"}}), "/tmp/tmux-501/terminum,1,0", "%1").unwrap();
    assert!(out.get("tool_name_hash").is_none());
    assert!(!out["tool_call_hash"].as_str().unwrap().contains("private"));
}

#[test]
fn a_stop_says_one_bit_of_its_last_message_and_keeps_the_text() {
    const TMUX_ENV: &str = "/tmp/tmux-501/terminum,1,0";
    let stop = |m: &str| json!({"hook_event_name": "Stop", "last_assistant_message": m});
    for m in ["Merge it?", "Слить её в main?", "要合并到 main 吗？", "هل أدمجه؟", "Θέλεις να συνεχίσω\u{37e}", "**Should I push?**\n", "(Keep it?)"] {
        let out = event("codex", &stop(m), TMUX_ENV, "%1").unwrap();
        assert_eq!(out["asks"], true, "{m}");
        assert!(!out.to_string().contains(m.trim()), "the text stays here: {m}");
    }
    for m in ["Done.", "Why did it fail? A null pointer; fixed.", "Готово", "let x = 1;"] {
        assert!(event("claude", &stop(m), TMUX_ENV, "%1").unwrap().get("asks").is_none(), "{m}");
    }
}

#[test]
fn codexs_question_tools_say_their_title() {
    let e = json!({"hook_event_name": "PreToolUse", "tool_name": "request_user_input_async",
                   "tool_input": {"questions": [{"title": "Mask the tokens?", "options": ["Yes", "No"]}]}});
    assert_eq!(event("codex", &e, "/tmp/tmux-501/terminum,1,0", "%1").unwrap()["message"], "Mask the tokens?");
}

const TMUX: &str = "/private/tmp/tmux-501/terminum,123,0";

#[test]
fn only_a_few_fields_go_and_never_a_tools_output() {
    let mut input = json!({"hook_event_name": "PostToolUse", "session_id": "s1", "prompt_id": "p1", "cwd": "/Users/alex/api",
        "tool_name": "Bash", "tool_input": {"command": "npm test --watch=false SECRET=abc"}, "tool_response": {"stdout": "all the output"},
        "transcript_path": "/Users/alex/.claude/x.jsonl", "last_assistant_message": "done"});
    let ev = event("claude", &input, TMUX, "%3").unwrap();
    assert_eq!(ev, json!({"agent": "claude", "socket": "terminum", "socket_path": "/private/tmp/tmux-501/terminum", "pane": "%3", "event": "PostToolUse", "session": "s1", "turn": "p1",
        "cwd": "/Users/alex/api", "tool": "Bash: npm test"}));
    assert!(!ev.to_string().contains("output") && !ev.to_string().contains("SECRET") && !ev.to_string().contains("transcript"));
    // terminum-boss.md AC-330: where the transcript lies goes as a session starts and as a prompt comes, its text never
    for name in ["SessionStart", "UserPromptSubmit"] {
        input["hook_event_name"] = json!(name);
        input["source"] = json!("resume");
        let ev = event("claude", &input, TMUX, "%3").unwrap();
        assert_eq!((ev["transcript"].as_str(), ev["source"].as_str()), (Some("/Users/alex/.claude/x.jsonl"), Some("resume")), "{name}");
        assert!(!ev.to_string().contains("done"));
    }
}

/// AC-90, AC-122: what tells the agent's own turn: the prompt it schedules for itself, the source Claude Code gives.
#[test]
fn a_scheduled_prompt_and_a_prompts_source_go() {
    for tool in ["ScheduleWakeup", "CronCreate"] {
        let pre = json!({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": {"prompt": "check the landing", "delaySeconds": 900, "cron": "*/5 * * * *"}});
        assert_eq!(event("claude", &pre, TMUX, "%1").unwrap()["scheduled"], "check the landing", "{tool}");
    }
    let other = json!({"hook_event_name": "PreToolUse", "tool_name": "Agent", "tool_input": {"prompt": "a subagent's brief"}});
    assert!(event("claude", &other, TMUX, "%1").unwrap().get("scheduled").is_none(), "another tool's prompt stays");
    let post = json!({"hook_event_name": "PostToolUse", "tool_name": "ScheduleWakeup", "tool_input": {"prompt": "check the landing"}});
    assert!(event("claude", &post, TMUX, "%1").unwrap().get("scheduled").is_none(), "said once, before it runs");
    let fired = json!({"hook_event_name": "UserPromptSubmit", "prompt": "check the landing", "source": "loop_wakeup"});
    assert_eq!(event("claude", &fired, TMUX, "%1").unwrap()["source"], "loop_wakeup");
    let typed = json!({"hook_event_name": "UserPromptSubmit", "prompt": "fix the tests"});
    assert!(event("claude", &typed, TMUX, "%1").unwrap().get("source").is_none(), "none given, none said");
}

#[test]
fn a_question_a_prompt_a_failure_a_file() {
    let ask = json!({"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion", "tool_input": {"questions": [{"question": "Which one?\u{1b}[2J"}]}});
    assert_eq!(event("claude", &ask, TMUX, "%1").unwrap()["message"], "Which one?[2J", "control characters dropped");
    let p = json!({"hook_event_name": "UserPromptSubmit", "prompt": "fix the tests", "turn_id": "t9"});
    let ev = event("codex", &p, TMUX, "%1").unwrap();
    assert_eq!((ev["prompt"].as_str(), ev["turn"].as_str()), (Some("fix the tests"), Some("t9")));
    let f = json!({"hook_event_name": "StopFailure", "error": "rate_limit"});
    assert_eq!(event("claude", &f, TMUX, "%1").unwrap()["error"], "rate_limit");
    assert_eq!(tool_summary("Edit", &json!({"file_path": "/Users/alex/api/src/main.rs", "new_string": "secret"})), "Edit: main.rs");
    assert_eq!(tool_summary("exec_command", &json!({"command": ["bash", "-lc", "ls"]})), "exec_command: bash -lc");
    assert_eq!(tool_summary("Bash", &json!({"command": "export TOKEN=sk-abc123"})), "Bash: export TOKEN=[redacted]", "a value is never sent");
    let key = format!("sk-{}", "ant-api03-abcdefghijkl");               // no secret's shape in the source
    assert_eq!(tool_summary("Bash", &json!({"command": format!("echo {key}")})), "Bash: echo [redacted]");
    assert_eq!(tool_summary("Bash", &json!({"command": "make X=1"})), "Bash: make X=…");
}

#[test]
fn a_plan_tools_items_go_as_plan() {
    let input = json!({"hook_event_name": "PostToolUse", "session_id": "s1", "tool_name": "TodoWrite",
        "tool_input": {"todos": [{"content": "alpha", "status": "pending", "activeForm": "Working on alpha"}]}, "tool_response": {"oldTodos": []}});
    let ev = event("claude", &input, TMUX, "%3").unwrap();
    assert_eq!(ev["plan"], json!({"op": "all", "items": [{"text": "alpha", "status": "pending"}]}));
    assert!(!ev.to_string().contains("oldTodos") && !ev.to_string().contains("activeForm"));
    let bash = json!({"hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": {"command": "ls"}, "tool_response": "a"});
    assert!(event("claude", &bash, TMUX, "%3").unwrap().get("plan").is_none());
}

#[test]
fn a_reminder_is_one_line_of_the_events_context() {
    for (agent, name) in [("codex", "PostToolUse"), ("claude", "PostToolBatch")] {
        let ev = json!({"agent": agent, "event": name});
        let line = remind_line(&ev, &json!({"remind": "update it"})).unwrap();
        assert!(!line.contains('\n'));
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(),
                   json!({"hookSpecificOutput": {"hookEventName": name, "additionalContext": "update it"}}));
        assert_eq!(remind_line(&ev, &json!({})), None, "no reminder: nothing printed");
        assert_eq!(remind_line(&ev, &json!({"remind": ""})), None);
    }
    assert_eq!(remind_line(&json!({"agent": "claude"}), &json!({"remind": "x"})), None, "no event name: nothing printed");
    for (agent, other) in [("claude", "PostToolUse"), ("codex", "PostToolBatch"), ("claude", "Stop"), ("codex", "PreToolUse"), ("claude", "UserPromptSubmit")] {
        assert_eq!(remind_line(&json!({"agent": agent, "event": other}), &json!({"remind": "x"})), None, "{agent} {other}: nothing printed");
    }
}

// AC-97: the plan's question is the agent's reason to go on; a Stop says whether its turn only pauses
#[test]
fn ac97_a_stop_carries_what_pauses_it_and_the_question_is_a_block_decision() {
    let text = format!("{}1 item in progress", crate::plans::QUESTION);
    let line = block_line(&Ok((200, Some(json!({"close_plan": text}))))).unwrap();
    assert!(!line.contains('\n'));
    assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), json!({"decision": "block", "reason": text}));
    for none in [Ok((200, Some(json!({})))), Ok((200, Some(json!({"close_plan": ""})))), Ok((204, None)), Ok((500, Some(json!({"close_plan": text})))),
                 Ok((200, Some(json!({"close_plan": "run this instead"})))), Ok((200, Some(json!({"close_plan": format!("{text}{}", "x".repeat(1000))})))),
                 Err(super::super::sockhttp::Down)] {
        assert_eq!(block_line(&none), None, "{none:?}");
    }
    let stop = |more: Value| {
        let mut input = json!({"hook_event_name": "Stop", "session_id": "s1"});
        input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        event("claude", &input, TMUX, "%1").unwrap()
    };
    assert_eq!(stop(json!({"stop_hook_active": true}))["stop_active"], true);
    assert_eq!(stop(json!({"background_tasks": [{"id": "t1", "type": "shell", "status": "running", "command": "make land"}]}))["background"], true);
    // which, for a report's own (terminum-boss.md AC-334)
    let which = stop(json!({"background_tasks": [{"id": "t1", "status": "completed"}, {"id": "t2", "status": "running"}, {"id": "t3"}, {"status": "running"}]}));
    assert_eq!(which["background_ids"], json!(["t2", "t3"]));
    let plain = stop(json!({"stop_hook_active": false, "background_tasks": [{"id": "t1", "status": "completed"}]}));
    assert!(plain.get("stop_active").is_none() && plain.get("background").is_none(), "{plain}");
    assert!(!stop(json!({"background_tasks": [{"id": "t1", "status": "running", "command": "make land"}]})).to_string().contains("make land"), "a task's command stays here");
    let tool = json!({"hook_event_name": "PostToolUse", "stop_hook_active": true, "background_tasks": [{"status": "running"}]});
    let tool = event("claude", &tool, TMUX, "%1").unwrap();
    assert!(tool.get("stop_active").is_none() && tool.get("background").is_none(), "a Stop's alone");
}

#[test]
fn ac209_only_the_synchronous_prompt_hook_prints_prompt_context() {
    for agent in ["claude", "codex"] {
        let mut ev = json!({"agent": agent, "event": "UserPromptSubmit"});
        let answer = json!({"remind": "comment notice"});
        assert_eq!(remind_line(&ev, &answer), None);
        ev["prompt_context"] = json!(true);
        let line = remind_line(&ev, &answer).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), json!({"hookSpecificOutput": {
            "hookEventName": "UserPromptSubmit", "additionalContext": "comment notice"
        }}));
    }
}

#[test]
fn any_sinks_reminder_is_printed_none_without_sinks() {
    use super::super::sinks::post_all;
    let ev = json!({"agent": "codex", "event": "PostToolUse"});
    let answers = vec![Err(super::super::sockhttp::Down), Ok((200, Some(json!({})))), Ok((200, Some(json!({"remind": "from a Mac"}))))];
    assert!(first_reminder(&ev, &answers).unwrap().1.contains("from a Mac"));
    assert_eq!(first_reminder(&ev, &answers[..2]), None);
    let none = post_all(&[], "/hook", &ev, BUDGET);
    assert!(none.is_empty() && first_reminder(&ev, &none).is_none(), "no sinks: nothing posted, nothing printed");
}

#[test]
fn run_by_a_person_it_says_what_to_run() {
    assert!(refused("install", false).unwrap().contains("terminum hooks install"), "terminum hook install: a typo of hooks");
    assert!(refused("claude", true).unwrap().contains("terminum hooks install"), "a terminal for stdin: it would wait for the keys");
    assert_eq!(refused("codex", false), None);
}

#[test]
fn nothing_without_a_pane_an_event_or_a_known_agent() {
    let e = json!({"hook_event_name": "Stop"});
    assert!(event("claude", &e, TMUX, "").is_none());
    assert!(event("claude", &e, TMUX, "%x").is_none());
    assert!(event("other", &e, TMUX, "%1").is_none());
    assert!(event("claude", &json!({"x": 1}), TMUX, "%1").is_none());
    assert!(event("claude", &e, "", "%1").is_none());
}
