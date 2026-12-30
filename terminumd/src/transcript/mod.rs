// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a coding agent's transcript says (`terminum-boss.md` AC-330): Claude Code's and Codex's files, lines of JSON
//! their agents only append to, read where they lie, on this machine or by a host's Agent, as turns and items. Nothing
//! here writes, keeps an index or calls a model; every text leaves redacted whole, before it is cut (`excerpt`).

mod added;
pub mod ask;
mod claude;
mod codex;
pub mod lines;
pub mod matcher;
pub mod place;
pub mod rows;
pub mod search;
mod subs;
pub mod turns;
pub mod words;

use std::borrow::Cow;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What an item of a transcript is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Prompt,
    Answer,
    ToolCall,
    ToolResult,
    SubagentStart,
    SubagentEnd,
    Compaction,
}

/// One item: a line's, or one of a line's blocks.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: Kind,
    /// unix ms, 0 when its line says none
    pub at: i64,
    /// a tool's name; "" where its line does not say it
    pub tool: String,
    pub text: String,
    /// a tool call's input, where it is JSON: its texts are redacted one by one
    pub input: Option<Value>,
    pub error: bool,
    /// a prompt no one typed: the agent's program wrote it
    pub own: bool,
    /// its place among its line's items, the first 0
    pub n: usize,
}

impl Item {
    fn new(kind: Kind, at: i64, text: impl Into<String>) -> Item {
        Item { kind, at, tool: String::new(), text: text.into(), input: None, error: false, own: false, n: 0 }
    }

    /// A tool's call; an input that is itself a text of JSON is read as that.
    fn call(at: i64, tool: String, input: &Value) -> Item {
        let inner = input.as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()).filter(|v| v.is_object() || v.is_array());
        match inner.as_ref().unwrap_or(input) {
            Value::String(text) => Item { tool, ..Item::new(Kind::ToolCall, at, text.as_str()) },
            Value::Null => Item { tool, ..Item::new(Kind::ToolCall, at, "") },
            json => Item { tool, input: Some(json.clone()), ..Item::new(Kind::ToolCall, at, "") },
        }
    }

    /// Its whole text as it was written: never to leave.
    fn raw(&self) -> Cow<'_, str> {
        self.input.as_ref().map_or(Cow::Borrowed(self.text.as_str()), |input| Cow::Owned(input.to_string()))
    }

    /// Its whole text as it may leave: redacted.
    pub fn shown(&self) -> String {
        match &self.input {
            Some(input) => {
                let mut input = input.clone();
                crate::sent::redact_json(&mut input);
                input.to_string()
            }
            None => crate::sent::redact(&self.text),
        }
    }
}

/// What one line says, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// a turn begins, by the ID the agent's hooks give it; of a subagent's line, the turn of the main agent it works for
    Turn(String),
    Item(Item),
    /// the turn ended; `cut`: interrupted; `ms`: how long it ran, where the line says
    End { cut: bool, ms: Option<i64> },
    /// what looked like a turn was a command the program ran by itself
    NoTurn,
    /// a subagent's own transcript: its thread and its name
    Child { id: String, name: String },
}

/// Reads one agent's lines, one after another.
struct Parser {
    of: Agent,
    clock: i64,
}

enum Agent {
    Claude(claude::Claude),
    Codex(codex::Codex),
}

impl Parser {
    /// `sub`: of a subagent's file; `turn`: the turn the lines before belong to, which had ended; `clock`: how far this
    /// machine's clock, which the lines go by, is before terminumd's, which every time given goes by.
    fn new(agent: &str, clock: i64, sub: bool, turn: &str) -> Parser {
        let of = if agent == "codex" { Agent::Codex(codex::Codex::new(sub)) } else { Agent::Claude(claude::Claude::new(sub, turn)) };
        Parser { of, clock }
    }

    fn line(&mut self, line: &[u8]) -> Result<Vec<Said>, serde_json::Error> {
        let skipped = match self.of {
            Agent::Claude(_) => claude::no_item(line),
            Agent::Codex(_) => codex::no_item(line),
        };
        if skipped {
            return Ok(Vec::new());
        }
        let v: Value = serde_json::from_slice(line)?;
        let mut said = match &mut self.of {
            Agent::Claude(p) => p.line(&v),
            Agent::Codex(p) => p.line(&v),
        };
        let items = said.iter_mut().filter_map(|s| if let Said::Item(item) = s { Some(item) } else { None });
        for (n, item) in items.enumerate() {
            (item.n, item.at) = (n, if item.at == 0 { 0 } else { item.at - self.clock });
        }
        Ok(said)
    }
}

/// `text` as an excerpt: redacted whole, its white space made single, at most `most` characters.
pub fn excerpt(text: &str, most: usize) -> String {
    cut(&crate::sent::redact(text), most)
}

/// `text`, redacted already, on one line and cut.
pub fn cut(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let head = crate::inputs::text::cut(&line, most);
    if head.len() < line.len() { format!("{head}…") } else { line }
}

/// A transcript's time ("2026-12-29T12:08:36.441Z") in unix ms; 0 for anything else.
fn millis(v: &Value) -> i64 {
    let ms = |s: &str| {
        let part = s.split_once('.').map_or(0, |(_, f)| f.bytes().take_while(u8::is_ascii_digit).chain([b'0'; 3]).take(3).fold(0, |n, d| n * 10 + i64::from(d - b'0')));
        Some(crate::dispatcher::usageread::iso_seconds(s)? * 1000 + part)
    };
    v.as_str().and_then(ms).unwrap_or(0)
}

/// A field's text, or the texts of its blocks, one under another; a block that is no text by its name.
fn words(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => {
            let of = |b: &Value| match b["text"].as_str().or_else(|| b.as_str()) {
                Some(t) => t.to_string(),
                None => format!("[{}]", b["type"].as_str().unwrap_or("?")),
            };
            blocks.iter().map(of).collect::<Vec<_>>().join("\n")
        }
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod codex_tests;
#[cfg(test)]
mod cursor_tests;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
pub(crate) mod tests;
