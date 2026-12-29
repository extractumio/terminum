// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a coding agent's transcript says (`terminum-boss.md` AC-330): Claude Code's and Codex's files, lines of JSON
//! their agents only append to, read where they lie, on this machine or by a host's Agent, as turns and items. Nothing
//! here writes, keeps an index or calls a model; every text leaves redacted whole, before it is cut (`excerpt`).

pub mod ask;
mod claude;
mod codex;
pub mod lines;
pub mod matcher;
pub mod place;
pub mod rows;
pub mod search;
pub mod turns;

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
}

impl Item {
    fn new(kind: Kind, at: i64, text: impl Into<String>) -> Item {
        Item { kind, at, tool: String::new(), text: text.into(), input: None, error: false, own: false }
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
        for one in &mut said {
            if let Said::Item(item) = one && item.at != 0 {
                item.at -= self.clock;
            }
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
    let mut out = String::new();
    let mut left = most;
    for word in text.split_whitespace() {
        let n = word.chars().count() + usize::from(!out.is_empty());
        if !out.is_empty() && left > 0 {
            out.push(' ');
        }
        if n > left {
            out.extend(word.chars().take(left.saturating_sub(usize::from(!out.is_empty()))));
            out.push('…');
            return out;
        }
        out.push_str(word);
        left -= n;
    }
    out
}

/// A transcript's time ("2026-12-29T12:08:36.441Z", always UTC) in unix ms; 0 for anything else.
fn millis(v: &Value) -> i64 {
    v.as_str().and_then(utc_ms).unwrap_or(0)
}

fn utc_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 20 || !s.is_ascii() || (b[4], b[7], b[10], b[13], b[16]) != (b'-', b'-', b'T', b':', b':') || !s.ends_with('Z') {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s[r].parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    // days since 1970 of a civil date, its year begun in March
    let y = if m <= 2 { y - 1 } else { y };
    let days = y.div_euclid(400) * 146_097 + y.rem_euclid(400) * 365 + y.rem_euclid(400) / 4 - y.rem_euclid(400) / 100 + (153 * ((m + 9) % 12) + 2) / 5 + d - 1 - 719_468;
    let part = s[19..].trim_end_matches('Z').strip_prefix('.').map_or(Some(0), |f| format!("{f:0<3}")[..3].parse::<i64>().ok())?;
    Some((days * 86_400 + n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?) * 1000 + part)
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
mod search_tests;
#[cfg(test)]
pub(crate) mod tests;
