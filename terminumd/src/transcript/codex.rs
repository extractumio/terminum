// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Codex's transcript (`terminum-boss.md` AC-330), a rollout: `{timestamp, ordinal, type, payload}` a line. Turns are
//! said (`task_started`, `task_complete`, `turn_aborted`); messages are its completed items, tool calls its response items; a
//! command runs inside a script, so its failure is its completed item's alone. A subagent is a rollout of its own,
//! which may begin with a copy of its parent's lines.

use std::collections::HashMap;

use serde_json::Value;

use super::{millis, words, Item, Kind, Said};

/// Records that hold no item, megabytes each at times.
const RECORDS: [&[u8]; 4] = [b"\"type\":\"world_state\"", b"\"type\":\"token_usage_record\"", b"\"type\":\"turn_context\"", b"\"type\":\"inter_agent_communication_metadata\""];
/// Where a line's type stands, after its time and number.
const HEAD: usize = 120;
/// What opens a message the program put in the user's place.
const OWN: [&str; 3] = ["<subagent_notification>", "<codex_internal_context", "<turn_aborted>"];

pub struct Codex {
    sub: bool,
    /// a subagent's lines before this number are its parent's, copied
    copied: u64,
    tools: HashMap<String, String>,
}

/// Whether a line names a subagent: its parent's lines alone do.
pub fn names_sub(line: &[u8]) -> bool {
    /// What such a line says near its beginning, and how near.
    const SAYS: &[u8] = b"SubAgentActivity";
    const NEAR: usize = 600;
    line[..line.len().min(NEAR)].windows(SAYS.len()).any(|w| w == SAYS)
}

pub fn no_item(line: &[u8]) -> bool {
    let head = &line[..line.len().min(HEAD)];
    // the type alone, never a word of the payload after it
    let end = head.windows(10).position(|w| w == b"\"payload\":").unwrap_or(head.len());
    RECORDS.iter().any(|r| head[..end].windows(r.len()).any(|w| w == *r))
}

impl Codex {
    pub fn new(sub: bool) -> Codex {
        Codex { sub, copied: 0, tools: HashMap::new() }
    }

    pub fn line(&mut self, v: &Value) -> Vec<Said> {
        let (at, p) = (millis(&v["timestamp"]), &v["payload"]);
        if self.sub && v["type"] == "session_meta" && self.copied == 0 {
            self.copied = p["subagent_history_start_ordinal"].as_u64().unwrap_or(0);
        }
        if v["ordinal"].as_u64().is_some_and(|n| n < self.copied) {
            return Vec::new();
        }
        match (v["type"].as_str().unwrap_or(""), p["type"].as_str().unwrap_or("")) {
            ("event_msg", "task_started") => {
                let turn = if self.sub { p["root_turn_id"].as_str().or_else(|| p["turn_id"].as_str()) } else { p["turn_id"].as_str() };
                vec![Said::Turn(turn.unwrap_or("").to_string())]
            }
            ("event_msg", "task_complete") => {
                let mut said = Vec::new();
                if let Some(why) = p["error"]["message"].as_str().or_else(|| p["error"].as_str()) {
                    said.push(Said::Item(Item { error: true, ..Item::new(Kind::Answer, at, why) }));
                }
                said.push(Said::End { cut: false, ms: p["duration_ms"].as_i64() });
                said
            }
            ("event_msg", "turn_aborted") => vec![Said::End { cut: true, ms: p["duration_ms"].as_i64() }],
            ("event_msg", "item_completed") => self.completed(&p["item"], at),
            ("response_item", kind) => self.response(kind, p, at),
            ("compacted", _) => vec![Said::Item(Item::new(Kind::Compaction, at, words(&p["message"])))],
            _ => Vec::new(),
        }
    }

    fn completed(&self, item: &Value, at: i64) -> Vec<Said> {
        let one = |item: Item| vec![Said::Item(item)];
        match item["type"].as_str().unwrap_or("") {
            "UserMessage" => {
                let text = words(&item["content"]);
                let own = OWN.iter().any(|t| text.trim_start().starts_with(t)) || crate::messages::injected(&text);
                one(Item { own, ..Item::new(if self.sub { Kind::SubagentStart } else { Kind::Prompt }, at, text) })
            }
            "AgentMessage" => {
                let last = self.sub && item["phase"] == "final_answer";
                one(Item::new(if last { Kind::SubagentEnd } else { Kind::Answer }, at, words(&item["content"])))
            }
            "SubAgentActivity" => {
                let id = item["agent_thread_id"].as_str().unwrap_or("").to_string();
                let name = item["agent_path"].as_str().unwrap_or(&id).to_string();
                if id.is_empty() { Vec::new() } else { vec![Said::Child { id, name }] }
            }
            "CommandExecution" => {
                let command = item["command"].as_array().and_then(|c| c.last()).and_then(Value::as_str).unwrap_or("");
                let out = item["aggregated_output"].as_str().unwrap_or("");
                let code = item["exit_code"].as_i64().unwrap_or(0);
                let failed = code != 0 || failed(item);
                let result = |text: String| Item { tool: "command".into(), error: failed, ..Item::new(Kind::ToolResult, at, text) };
                if item["source"] == "user_shell" {
                    return vec![Said::Item(Item::new(Kind::Prompt, at, format!("!{command}"))), Said::Item(result(out.to_string()))];
                }
                // the others stand in their script's call and its output
                if failed { one(result(format!("{command}\n{out}\nexit code {code}"))) } else { Vec::new() }
            }
            other if failed(item) => one(Item { tool: other.to_string(), error: true, ..Item::new(Kind::ToolResult, at, item.to_string()) }),
            _ => Vec::new(),
        }
    }

    fn response(&mut self, kind: &str, p: &Value, at: i64) -> Vec<Said> {
        if kind == "agent_message" && self.sub {
            // what its parent asks of it: the readable part, the rest is sealed
            let text: Vec<&str> = p["content"].as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect();
            return vec![Said::Item(Item::new(Kind::SubagentStart, at, text.join("\n")))];
        }
        let call = p["call_id"].as_str().unwrap_or("");
        if kind.ends_with("_output") {
            let tool = self.tools.remove(call).unwrap_or_default();
            return vec![Said::Item(Item { tool, ..Item::new(Kind::ToolResult, at, words(&p["output"])) })];
        }
        if !kind.ends_with("_call") {
            return Vec::new();                           // its messages are completed items above; its reasoning is sealed
        }
        let name = p["name"].as_str().unwrap_or_else(|| kind.trim_end_matches("_call"));
        let tool = match p["namespace"].as_str().filter(|n| *n != "functions" && !n.is_empty()) {
            Some(space) => format!("{space}.{name}"),
            None => name.to_string(),
        };
        if !call.is_empty() {
            self.tools.insert(call.to_string(), tool.clone());
        }
        let input = ["arguments", "input", "action"].iter().map(|k| &p[*k]).find(|v| !v.is_null());
        vec![Said::Item(Item::call(at, tool, input.unwrap_or(&Value::Null)))]
    }
}

fn failed(item: &Value) -> bool {
    matches!(item["status"].as_str(), Some("failed" | "declined"))
}
