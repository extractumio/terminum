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
        // as terminumd itself knows it, but where it started since that question (AC-39, terminum-boss.md AC-323)
        if super::hookturn::leaves_question(&ev) {
            ev["asks"] = json!(true);
        }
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
#[path = "hook_tests.rs"]
mod tests;
