// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! `terminum hook claude|codex` (AC-39): what a coding agent's hooks run (`terminum hooks
//! install`). It observes, and at a turn's end may ask once that the plan be closed (AC-97): it reads the event the agent gives on stdin (to its end, so the
//! agent's write never breaks), keeps a few fields of it, cut short (never a tool's output, a
//! file's text or the agent's answer; of a plan tool, its items'
//! words: hookplan.rs), and posts them to every sink at once (the local terminumd's private
//! socket, the Macs' links on a host: sinks.rs) with a budget of 150 ms. It prints context only
//! on the agent's tool carrier or synchronous prompt hook, terminumd's question about the plan only
//! on its synchronous Stop hook (`--stop-check`), and exits 0. Its one write is the pane's turn mark, a tmux option
//! of that pane (hookturn.rs, AC-285): one tmux command at a prompt, Codex's question (`--ask-mark`), a turn's end, a
//! session's start and end, beside the 150 ms.
//! The pane is the one tmux names in the agent's environment (TMUX, TMUX_PANE); outside tmux,
//! or under a shared Codex app-server (AC-207), nothing is sent.

use std::io::{Read, Write};
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

/// The most of the event read (its rest is read and dropped).
const KEEP: usize = 1 << 20;
pub(super) const BUDGET: Duration = Duration::from_millis(150);
pub const PROMPT_CONTEXT: &str = "--prompt-context";
/// The Stop hook installed in the foreground: it can carry terminumd's question (plans_stop.rs).
pub const STOP_CHECK: &str = "--stop-check";
/// The hook that Codex waits for before its question that does not wait: it marks the pane and sends nothing, as the hook of
/// every tool, in the background, sends that event (terminum-boss.md AC-322).
pub const ASK_MARK: &str = "--ask-mark";
/// Leave time to acknowledge a reachable sink's notice even if another sink stalls.
const PROMPT_HEARD: Duration = Duration::from_millis(25);
const PROMPT_REPLY: Duration = BUDGET.saturating_sub(PROMPT_HEARD);

/// Whether the pane in the environment is the agent's: not for Codex under a shared app-server
/// (AC-207); asked only once there is an event to send.
pub(super) fn takes_pane(agent: &str) -> bool {
    agent != "codex" || !crate::process::codex::under_shared()
}

/// Runs the hook for `agent`; always 0 when an agent runs it. Run by a person (an unknown
/// agent, or a terminal for stdin), it says what to run instead: it would wait for the keys.
pub fn main(agent: &str, flag: &str) -> i32 {
    // SAFETY: isatty has no preconditions
    let by_hand = unsafe { libc::isatty(0) } == 1;
    if let Some(why) = refused(agent, by_hand) {
        eprintln!("{why}");
        return 2;
    }
    let mut kept = Vec::new();
    let mut buf = [0u8; 65536];
    let mut stdin = std::io::stdin().lock();
    while let Ok(n) = stdin.read(&mut buf) {
        if n == 0 {
            break;
        }
        if kept.len() < KEEP {
            kept.extend_from_slice(&buf[..n.min(KEEP - kept.len())]);
        }
    }
    let (Ok(tmux), Ok(pane)) = (std::env::var("TMUX"), std::env::var("TMUX_PANE")) else { return 0 };
    let Ok(input) = serde_json::from_slice::<Value>(&kept) else {
        // an event it cannot read (one over its size) may have been a prompt: the pane's turn mark goes (AC-285)
        if takes_pane(agent) {
            super::hookturn::forget(&tmux, &pane);
        }
        return 0;
    };
    if let Some(mut ev) = event(agent, &input, &tmux, &pane) && takes_pane(agent) {
        if flag == ASK_MARK {
            super::hookturn::keep(&ev, super::hookturn::At::Held);
            return 0;
        }
        // the pane's turn mark first: a prompt's hook cut short has still marked its turn working (AC-285)
        super::hookturn::keep(&ev, super::hookturn::At::First);
        ev["round_usage"] = json!(true);
        let prompt = flag == PROMPT_CONTEXT && ev["event"] == "UserPromptSubmit";
        if prompt {
            ev["prompt_context"] = json!(true);
        }
        let stop_check = flag == STOP_CHECK && ev["event"] == "Stop";
        if stop_check {
            ev["stop_check"] = json!(true);
            // names this Stop to its own `final`, should that overtake it
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
            ev["stop_id"] = json!(format!("{}-{nanos}", std::process::id()));
        }
        let deadline = Instant::now() + BUDGET;
        let remaining = || if prompt { deadline.saturating_duration_since(Instant::now()) } else { BUDGET };
        let sinks = super::sinks::all();
        let budget = if prompt { remaining().min(PROMPT_REPLY) } else { BUDGET };
        let mut answers = super::sinks::post_all(&sinks, "/hook", &ev, budget);
        if let Some((i, line)) = first_reminder(&ev, &answers) {
            // a closed stdout is the agent's choice: never a panic, still 0
            let printed = writeln!(std::io::stdout().lock(), "{line}").is_ok();
            // Dispatcher's lines in it go once they were printed, else they come again (AC-114)
            if printed && let Ok((_, Some(answer))) = &answers[i] && let Some(n) = answer["lines"].as_u64() {
                let heard = json!({"event": "Heard", "socket": ev["socket"], "socket_path": ev["socket_path"],
                    "pane": ev["pane"], "lines": n});
                let budget = if prompt { PROMPT_HEARD } else { BUDGET };
                let _ = super::sockhttp::call(&sinks[i], "POST", "/hook", Some(&heard), budget);
            }
        }
        if stop_check {
            let lines: Vec<Option<String>> = answers.iter().map(block_line).collect();
            if lines.iter().flatten().next().is_some_and(|line| writeln!(std::io::stdout().lock(), "{line}").is_ok()) {
                // the turn goes on: its next Stop reads what this one would have, and nothing keeps the agent waiting
                return 0;
            }
            // a question that did not reach the agent: the Stop terminumd held back for it ends the turn after all,
            // and that answer is the Stop's (the turn's usage asked for, AC-129)
            let unheard: Vec<usize> = (0..sinks.len()).filter(|&i| answers[i].is_err() || lines[i].is_some()).collect();
            if !unheard.is_empty() {
                let mut last = ev.clone();
                last["final"] = json!(true);
                let to: Vec<_> = unheard.iter().map(|&i| sinks[i].clone()).collect();
                for (i, answer) in unheard.into_iter().zip(super::sinks::post_all(&to, "/hook", &last, BUDGET)) {
                    answers[i] = answer;
                }
            }
        }
        // the turn ends here: nothing asked it to go on (AC-285)
        super::hookturn::keep(&ev, super::hookturn::At::Last);
        // the agent's command line, once a session: when a terminumd asks, after the event has gone (AC-153)
        if remaining() > PROMPT_HEARD && answers.iter().any(|a| matches!(a, Ok((200, Some(answer))) if answer["argv"] == true)) {
            let mut said = ev.clone();
            said["event"] = json!("Argv");
            if let Some(said) = said.as_object_mut() {
                said.extend(super::hookargv::started_as(agent));
            }
            let _ = super::sinks::post_all(&sinks, "/hook", &said, remaining());
        }
        // Codex's final usage and account windows share the same bounded transcript read.
        let asked = answers.iter().any(|a| matches!(a, Ok((200, Some(answer))) if answer["tokens"] == true));
        let limits = agent == "codex" && ev["event"] == "Stop";
        let (tokens, windows) = super::hooktokens::readings(agent, &input, asked, limits);
        if let Some(tokens) = tokens { super::sinks::usage(&sinks, &answers, &ev, &tokens, BUDGET); }
        if let Some(windows) = windows {
            let _ = super::sinks::post_all(&sinks, "/hook", &limits_event(&ev, &windows), BUDGET);
        }
    }
    0
}

/// A `Limits` event of the pane `ev` came from: its windows, and nothing else of the session (AC-168).
pub fn limits_event(ev: &Value, windows: &[crate::dispatcher::subscriptions::Window]) -> Value {
    json!({"agent": ev["agent"], "socket": ev["socket"], "socket_path": ev["socket_path"], "pane": ev["pane"], "event": "Limits",
           "windows": windows})
}

/// The first sink whose answer reminds, and its reminder line, if any.
pub fn first_reminder(ev: &Value, answers: &[super::sinks::Answer]) -> Option<(usize, String)> {
    answers.iter().enumerate().find_map(|(i, a)| match a {
        Ok((200, Some(answer))) => remind_line(ev, answer).map(|l| (i, l)),
        _ => None,
    })
}

/// The agent's context, when terminumd sent text and the hook can carry it (AC-97, AC-209).
pub fn remind_line(ev: &Value, answer: &Value) -> Option<String> {
    let text = answer["remind"].as_str().filter(|t| !t.is_empty())?;
    let name = ev["event"].as_str()?;
    let tool = crate::plans::remind_event(ev["agent"].as_str().unwrap_or(""));
    (name == tool || crate::tmux::hookstate::prompt_context(ev))
        .then(|| json!({"hookSpecificOutput": {"hookEventName": name, "additionalContext": text}}).to_string())
}

/// The agent's reason to go on when a terminumd asked that the plan be closed (AC-97): Claude Code's and Codex's Stop decision.
pub fn block_line(answer: &super::sinks::Answer) -> Option<String> {
    let Ok((200, Some(answer))) = answer else { return None };
    // only terminum's own question, by its fixed opening and size, becomes the agent's instruction
    let text = answer["close_plan"].as_str().filter(|t| t.starts_with(crate::plans::QUESTION) && t.len() <= 1000)?;
    Some(json!({"decision": "block", "reason": text}).to_string())
}

/// Why `terminum hook <agent>` is not an agent's run (`by_hand`: its stdin is a terminal).
pub fn refused(agent: &str, by_hand: bool) -> Option<String> {
    let how = "terminum hook is what a coding agent's hooks run; to set them up: terminum hooks install";
    if crate::tmux::hookstate::agent(agent).is_none() {
        return Some(format!("usage: terminum hook claude|codex (an event on stdin)\n{how}"));
    }
    by_hand.then(|| how.to_string())
}

/// At most `n` characters of `s`, control characters dropped.
fn cut(s: &str, n: usize) -> String {
    s.chars().filter(|c| !c.is_control() || *c == '\n').take(n).collect()
}

fn text(v: &Value, k: &str, n: usize) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(|s| cut(s, n)).filter(|s| !s.is_empty())
}

/// What a tool does, in a few words: a shell's command (its first two words), a file's name,
/// else the tool's name. Never its whole input.
pub fn tool_summary(name: &str, input: &Value) -> String {
    let command = match input.get("command") {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Array(a)) => Some(a.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ")),
        _ => None,
    };
    let what = if let Some(c) = command {
        // a word with a value (TOKEN=abc, --password=x) keeps only its name
        c.split_whitespace().take(2).map(|w| w.split_once('=').map_or(w.to_string(), |(k, _)| format!("{k}=…"))).collect::<Vec<_>>().join(" ")
    } else if let Some(p) = input.get("file_path").or_else(|| input.get("path")).and_then(Value::as_str) {
        p.rsplit('/').next().unwrap_or(p).to_string()
    } else {
        String::new()
    };
    cut(&crate::sent::redact(&if what.is_empty() { name.to_string() } else { format!("{name}: {what}") }), 80)
}

/// 16 hex digits of one digest of a tool call's name and input, so the Supervisor tells the same call
/// again from another call of the same tool without seeing either (AC-212, AC-218); object keys sort.
fn call_digest(name: &str, input: &Value) -> String {
    let mut call = format!("{name}\0").into_bytes();
    let _ = serde_json::to_writer(&mut call, input); // a Value always serializes into a Vec
    crate::auth::crypto::sha256_hex(&call)[..16].to_owned()
}

/// Whether a message ends in a question mark, of any script, past closing marks and Markdown.
fn ends_asking(message: &str) -> bool {
    message.trim_end_matches(|c: char| c.is_whitespace() || "*_`)]»”\"'」』）".contains(c))
        .ends_with(['?', '？', '؟', '\u{37e}', '՞', '፧', '\u{a60f}', '\u{2cfa}'])
}

/// The fields terminumd gets of `input`, the agent's event, from pane `pane` of the tmux
/// whose socket `tmux` names ("/private/tmp/tmux-501/terminum,123,0"); None when it is no event.
pub fn event(agent: &str, input: &Value, tmux: &str, pane: &str) -> Option<Value> {
    let socket_path = tmux.split(',').next()?;
    let socket = socket_path.rsplit('/').next()?.to_string();
    let name = text(input, "hook_event_name", 40)?;
    if crate::tmux::hookstate::agent(agent).is_none() || socket.is_empty() || !pane.starts_with('%') || !pane[1..].bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut out = Map::new();
    out.insert("agent".into(), json!(agent));
    out.insert("socket".into(), json!(cut(&socket, 64)));
    out.insert("socket_path".into(), json!(cut(socket_path, 300)));
    out.insert("pane".into(), json!(pane));
    out.insert("event".into(), json!(name));
    for (from, to, n) in [("session_id", "session", 100), ("agent_id", "sub", 100), ("agent_type", "subtype", 60),
                          ("notification_type", "kind", 40), ("error", "error", 60), ("reason", "reason", 40), ("cwd", "cwd", 1000), ("model", "model", 80)] {
        if let Some(v) = text(input, from, n) {
            out.insert(to.into(), json!(v));
        }
    }
    // where its transcript lies, and how its session began: for the project's Boss, which reads it there (terminum-boss.md AC-330)
    if matches!(name.as_str(), "SessionStart" | "UserPromptSubmit") {
        for (from, to, n) in [("transcript_path", "transcript", 1000), ("source", "source", 40)] {
            if let Some(v) = text(input, from, n) {
                out.insert(to.into(), json!(v));
            }
        }
    }
    if let Some(t) = text(input, "turn_id", 100).or_else(|| text(input, "prompt_id", 100)) {
        out.insert("turn".into(), json!(t));
    }
    let tool = input.get("tool_name").and_then(Value::as_str);
    if let Some(t) = tool {
        let tool_input = input.get("tool_input").unwrap_or(&Value::Null);
        if name == "PreToolUse" && !t.is_empty() && t.len() <= 100 {
            out.insert("tool_call_hash".into(), json!(call_digest(t, tool_input)));
        }
        out.insert("tool".into(), json!(tool_summary(t, tool_input)));
    }
    // a question it asks the user (Claude Code's AskUserQuestion), else a notification's words
    let asked = tool.filter(|t| matches!(*t, "AskUserQuestion" | "request_user_input" | "request_user_input_async"))
        .and_then(|_| input.pointer("/tool_input/questions/0/question").or_else(|| input.pointer("/tool_input/questions/0/title")))
        .and_then(Value::as_str);
    if let Some(m) = asked.map(|q| cut(q, 200)).or_else(|| text(input, "message", 200)) {
        out.insert("message".into(), json!(m));
    }
    // one bit of its last message: the message itself stays here (AC-39)
    if name == "Stop" && input.get("last_assistant_message").and_then(Value::as_str).is_some_and(ends_asking) {
        out.insert("asks".into(), json!(true));
    }
    if name == "Stop" {
        // what tells a turn that only pauses from one that ends: it goes on for a Stop hook, or its own tasks still run
        if input["stop_hook_active"] == true {
            out.insert("stop_active".into(), json!(true));
        }
        let running: Vec<&Value> = input["background_tasks"].as_array().into_iter().flatten().filter(|t| t["status"].as_str().is_none_or(|s| s == "running")).collect();
        if !running.is_empty() {
            out.insert("background".into(), json!(true));
            // which: a report's own is told from what ran before it (terminum-boss.md AC-334)
            out.insert("background_ids".into(), running.iter().filter_map(|t| text(t, "id", 64)).take(100).collect());
        }
    }
    if let Some(p) = super::hookplan::plan(input) {
        out.insert("plan".into(), p);
    }
    if name == "UserPromptSubmit"
        && let Some(p) = input.get("prompt").and_then(Value::as_str) {
            out.insert("prompt".into(), json!(p.chars().take(crate::sent::TEXT).collect::<String>()));
        }
    // the prompt the agent schedules for itself, which a later prompt of its own repeats (AC-90, AC-122)
    if name == "PreToolUse" && tool.is_some_and(|t| matches!(t, "ScheduleWakeup" | "CronCreate"))
        && let Some(p) = input.pointer("/tool_input/prompt").and_then(Value::as_str) {
            out.insert("scheduled".into(), json!(p.chars().take(crate::sent::TEXT).collect::<String>()));
        }
    Some(Value::Object(out))
}

#[cfg(test)]
mod tests {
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
}
