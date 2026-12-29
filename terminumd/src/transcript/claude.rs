// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Claude Code's transcript (`terminum-boss.md` AC-330): one item a line, among lines of its own records, some of
//! which repeat a prompt. A turn is a prompt line's `promptId`, which its hooks name too; a message typed while tools run is an
//! attachment of the turn it joined; a subagent's file names the turn it works for the same way.

use std::collections::HashMap;

use serde_json::Value;

use super::{millis, words, Item, Kind, Said};

/// What opens the user's lines that no one typed as a prompt.
const LOCAL_OUT: [&str; 3] = ["<local-command-stdout>", "<local-command-stderr>", "<local-command-caveat>"];
const INTERRUPTED: &str = "[Request interrupted by user";

#[derive(Default)]
pub struct Claude {
    sub: bool,
    turn: String,
    ended: bool,
    /// the last line was a command of the program's own (`/clear`): a turn only if the agent goes on to answer it
    command: bool,
    /// tools by their calls' IDs, for their results
    tools: HashMap<String, String>,
}

/// Whether a line is one of the program's records, told by how it begins: never parsed.
pub fn no_item(line: &[u8]) -> bool {
    line.strip_prefix(b"{\"type\":\"").is_some_and(|rest| ![&b"user\""[..], b"assistant\"", b"system\"", b"attachment\""].iter().any(|t| rest.starts_with(t)))
}

/// What stands between a tag of the program's in a line's text.
fn tagged<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let rest = &text[text.find(&format!("<{tag}>"))? + tag.len() + 2..];
    rest.find(&format!("</{tag}>")).map(|end| rest[..end].trim())
}

/// A prompt as the user typed it: a command's name and words, a shell line after "!".
fn typed(text: &str) -> String {
    let t = text.trim_start();
    if t.starts_with("<command-") && let Some(name) = tagged(t, "command-name") {
        return format!("{name} {}", tagged(t, "command-args").unwrap_or("")).trim_end().to_string();
    }
    if t.starts_with("<bash-input>") && let Some(line) = tagged(t, "bash-input") {
        return format!("!{line}");
    }
    text.to_string()
}

impl Claude {
    pub fn new(sub: bool, turn: &str) -> Claude {
        Claude { sub, turn: turn.to_string(), ended: true, ..Claude::default() }
    }

    pub fn line(&mut self, v: &Value) -> Vec<Said> {
        let at = millis(&v["timestamp"]);
        let mut said = Vec::new();
        // a subagent's file names the main agent's turn on its prompts and results; another agent's lines in the main
        // file are none of its items
        if self.sub {
            self.named(v, &mut said);
        } else if v["isSidechain"] == true {
            return said;
        }
        match v["type"].as_str() {
            Some("user") => self.user(v, at, &mut said),
            Some("assistant") => self.assistant(v, at, &mut said),
            Some("system") => match v["subtype"].as_str() {
                Some("turn_duration") => self.end(false, v["durationMs"].as_i64(), &mut said),
                Some("local_command") if std::mem::take(&mut self.command) => said.push(Said::NoTurn),
                _ => {}
            },
            Some("attachment") if v["attachment"]["type"] == "queued_command" => {
                let a = &v["attachment"];
                let own = a["commandMode"].as_str().is_some_and(|m| m != "prompt") || a["origin"]["kind"].as_str().is_some_and(|k| k != "human");
                self.item(Item { own, ..Item::new(Kind::Prompt, at, words(&a["prompt"])) }, &mut said);
            }
            _ => {}
        }
        said
    }

    fn item(&mut self, item: Item, said: &mut Vec<Said>) {
        (self.ended, self.command) = (false, false);
        said.push(Said::Item(item));
    }

    fn end(&mut self, cut: bool, ms: Option<i64>, said: &mut Vec<Said>) {
        self.ended = true;
        said.push(Said::End { cut, ms });
    }

    /// The turn a line names, when it is another than the one going on.
    fn named(&mut self, v: &Value, said: &mut Vec<Said>) {
        if let Some(turn) = v["promptId"].as_str().filter(|t| !t.is_empty() && *t != self.turn) {
            self.turn = turn.to_string();
            said.push(Said::Turn(self.turn.clone()));
        }
    }

    /// A line that begins a turn: by its prompt's ID, else its own; none begins when that turn goes on.
    fn begins(&mut self, v: &Value, said: &mut Vec<Said>) {
        let turn = v["promptId"].as_str().filter(|t| !t.is_empty()).or_else(|| v["uuid"].as_str()).unwrap_or("");
        if !self.sub && (turn != self.turn || turn.is_empty()) {
            self.turn = turn.to_string();
            said.push(Said::Turn(self.turn.clone()));
        }
    }

    fn user(&mut self, v: &Value, at: i64, said: &mut Vec<Said>) {
        let content = &v["message"]["content"];
        if v["isCompactSummary"] == true {
            // compacted while idle, by the user's command: a turn of its own, as Codex keeps it
            let idle = self.ended;
            if idle {
                self.begins(v, said);
            }
            self.item(Item::new(Kind::Compaction, at, words(content)), said);
            if idle {
                self.end(false, None, said);
            }
            return;
        }
        if v["isMeta"] == true {
            return;
        }
        let mut text = Vec::new();
        for block in content.as_array().into_iter().flatten() {
            if block["type"] == "tool_result" {
                let tool = block["tool_use_id"].as_str().and_then(|id| self.tools.remove(id)).unwrap_or_default();
                self.item(Item { tool, error: block["is_error"] == true, ..Item::new(Kind::ToolResult, at, words(&block["content"])) }, said);
            } else {
                text.push(block.clone());
            }
        }
        let text = content.as_str().map_or_else(|| words(&Value::Array(text)), str::to_string);
        let t = text.trim_start();
        if t.is_empty() {
            return;
        }
        if LOCAL_OUT.iter().any(|tag| t.starts_with(tag)) {
            if std::mem::take(&mut self.command) {
                said.push(Said::NoTurn);
            }
        } else if t.starts_with(INTERRUPTED) {
            self.end(true, None, said);
        } else if t.starts_with("<bash-stdout>") || t.starts_with("<bash-stderr>") {
            let out = ["bash-stdout", "bash-stderr"].iter().filter_map(|tag| tagged(t, tag)).filter(|o| !o.is_empty()).collect::<Vec<_>>().join("\n");
            self.item(Item { tool: "!".into(), ..Item::new(Kind::ToolResult, at, out) }, said);
        } else {
            self.begins(v, said);
            let kind = if self.sub { Kind::SubagentStart } else { Kind::Prompt };
            let own = v["origin"]["kind"].as_str().is_some_and(|k| k != "human") || crate::messages::injected(t);
            self.item(Item { own, ..Item::new(kind, at, typed(&text)) }, said);
            self.command = t.starts_with("<command-");
        }
    }

    fn assistant(&mut self, v: &Value, at: i64, said: &mut Vec<Said>) {
        let message = &v["message"];
        let failed = v["isApiErrorMessage"] == true;
        if message["model"] == "<synthetic>" && !failed {
            return;                                      // the program's own filler ("No response requested.")
        }
        // a turn that goes on for a tool says so; every other reason ends it
        let over = failed || message["stop_reason"].as_str().is_some_and(|r| !matches!(r, "tool_use" | "pause_turn"));
        let mut spoke = false;
        for block in message["content"].as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("text") => {
                    let kind = if self.sub && over { Kind::SubagentEnd } else { Kind::Answer };
                    self.item(Item { error: failed, ..Item::new(kind, at, words(&block["text"])) }, said);
                    spoke = true;
                }
                Some("tool_use" | "server_tool_use") => {
                    let tool = block["name"].as_str().unwrap_or("").to_string();
                    if let Some(id) = block["id"].as_str() {
                        self.tools.insert(id.to_string(), tool.clone());
                    }
                    self.item(Item::call(at, tool, &block["input"]), said);
                }
                _ => {}
            }
        }
        if over && spoke {
            self.end(false, None, said);
        }
    }
}
