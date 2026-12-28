// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Local, content-free MCP call measurements (AC-155). One process serves one connection.
//! Only known names and schema fingerprints leave memory. No transcript or request IDs.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};

use super::{mcp_catalog as catalog, mcp_meta as meta};
use crate::auth::crypto::{sha256, sha256_hex};
use crate::logs;
use crate::roles::Role;

pub type Reply = (Value, Outcome);

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Ok,
    Arguments,
    Lookup,
    Outside,
    Unavailable,
    Transport,
    Refused,
    CommentOnly,
}

impl Outcome {
    pub fn is_error(self) -> bool {
        !matches!(self, Self::Ok | Self::CommentOnly)
    }

    pub fn server(tool: &str, text: &str, error: bool) -> Self {
        if error {
            if text == super::mcp::NOT_IN_PANE { Self::Outside } else { Self::Refused }
        } else if tool == "finish_task" && (text.starts_with("Not a result:") || text.starts_with("Not finished:")) {
            // AC-123 keeps the comment, so MCP reports success even though the task stays open.
            Self::CommentOnly
        } else {
            Self::Ok
        }
    }
}

const WINDOW: Duration = Duration::from_secs(300);
const MAX_SERIES: usize = 256;
type Key = ([u8; 32], &'static str);

struct Series {
    opened: Instant,
    first: Option<Instant>,
    previous: Option<[u8; 32]>,
    attempts: usize,
    corrections: usize,
    reads: usize,
}

impl Series {
    fn new(opened: Instant) -> Self {
        Self { opened, first: None, previous: None, attempts: 0, corrections: 0, reads: 0 }
    }
}

#[derive(Default)]
pub struct Metrics {
    client: Option<&'static str>,
    role: Role,
    versions: HashMap<&'static str, String>,
    series: HashMap<Key, Series>,
    pending: Option<Value>,
    log: Option<logs::Log>,
    warned: bool,
}

fn schema(def: &Value) -> String {
    sha256_hex(def["inputSchema"].to_string().as_bytes())[..16].to_string()
}

fn known(name: &str) -> Option<&'static str> {
    meta::META.into_iter().find(|&n| n == name).or_else(|| catalog::card(name).map(|c| c.name))
}

impl Metrics {
    pub fn initialize(&mut self, params: &Value) {
        self.series.clear();
        self.client = match params.pointer("/clientInfo/name").and_then(Value::as_str) {
            Some("codex-mcp-client" | "codex" | "codex_cli_rs" | "codex-app-server") => Some("codex"),
            Some("claude-code" | "claude-ai" | "claude-vscode") => Some("claude"),
            _ => None,
        };
    }

    fn keep(&mut self, key: Key, series: Series) {
        if self.series.len() >= MAX_SERIES
            && let Some(oldest) = self.series.iter().min_by_key(|(_, s)| s.opened).map(|(k, _)| *k)
        {
            self.series.remove(&oldest);
        }
        self.series.insert(key, series);
    }

    fn reads(&mut self, session: [u8; 32], names: &[&str], start: Instant) -> Vec<&'static str> {
        let mut reads = Vec::new();
        for n in names.iter().filter_map(|n| known(n)) {
            if !reads.contains(&n) {
                let key = (session, n);
                let mut s = self.series.remove(&key).unwrap_or_else(|| Series::new(start));
                s.reads += 1;
                self.keep(key, s);
                reads.push(n);
            }
        }
        reads
    }

    pub fn record(&mut self, params: &Value, role: Role, mut outcome: Outcome, start: Instant, bytes: usize) {
        let end = Instant::now();
        self.series.retain(|_, s| start.duration_since(s.opened) < WINDOW);
        let session = sha256(params.pointer("/_meta/sessionId").and_then(Value::as_str).unwrap_or("").as_bytes());
        let outer = params["name"].as_str().and_then(known).unwrap_or("unknown");
        let args = &params["arguments"];
        let wrapped = outer == "execute_tool";
        let tool = if wrapped { args["name"].as_str().and_then(known).unwrap_or("unknown") } else { outer };
        let definition = catalog::definition_for(role, tool);
        if self.role != role {
            self.role = role;
            self.versions.clear();
            self.series.clear();
        }
        if !self.versions.contains_key(tool) {
            if meta::META.contains(&tool) {
                for d in meta::definitions(role) {
                    if let Some(name) = d["name"].as_str().and_then(known) {
                        self.versions.insert(name, schema(&d));
                    }
                }
            } else if let Some(d) = definition {
                self.versions.insert(tool, schema(d));
            }
        }
        let mut reads = Vec::new();
        let arguments = if wrapped { &args["arguments"] } else { args };
        if tool == "get_tool_info" && let Some(names) = meta::names(arguments) {
            match outcome {
                Outcome::Arguments => outcome = Outcome::Lookup,
                Outcome::Ok => reads = self.reads(session, &names, start),
                _ => {}
            }
        }
        if outcome == Outcome::Arguments && wrapped && args["name"].as_str().is_some_and(|s| !s.is_empty()) && definition.is_none() {
            outcome = Outcome::Lookup;
        }
        let input = definition.map(|d| &d["inputSchema"]);
        let missing: Vec<_> = input.and_then(|s| s["required"].as_array()).into_iter().flatten()
            .filter_map(Value::as_str).filter(|k| arguments[*k].is_null()).collect();
        let extra = input.and_then(|s| s["properties"].as_object()).zip(arguments.as_object())
            .map_or(0, |(fields, given)| given.keys().filter(|k| !fields.contains_key(*k)).count());

        let key = (session, tool);
        let success = outcome == Outcome::Ok;
        let mut s = self.series.remove(&key).unwrap_or_else(|| Series::new(start));
        let first = *s.first.get_or_insert(start);
        let corrected = if !success || s.previous.is_some() {
            let digest = if arguments.is_null() { sha256(b"{}") } else { sha256(arguments.to_string().as_bytes()) };
            s.previous.replace(digest).is_some_and(|old| old != digest)
        } else {
            false
        };
        s.corrections += usize::from(corrected);
        s.attempts += 1;
        self.pending = Some(json!({
            "at": crate::auth::store::unix_now(), "client": self.client.unwrap_or("unknown"),
            "role": role.name(), "build": option_env!("TM_BUILD").unwrap_or("dev"),
            "outer": outer, "tool": tool, "schema": self.versions.get(tool), "outcome": outcome, "error": outcome.is_error(),
            "missing": missing, "extra_fields": extra,
            "attempt": s.attempts, "corrected": corrected, "corrections": s.corrections, "schemas": reads,
            "schema_repeats": s.reads.saturating_sub(1), "response_bytes": bytes, "duration_ms": end.duration_since(start).as_millis(),
            "success_ms": success.then(|| end.duration_since(first).as_millis()),
        }));
        if !success && tool != "unknown" {
            self.keep(key, s);
        }
    }

    /// Called only after stdout has been flushed. A missing or unwritable log cannot change a reply.
    pub fn write(&mut self) {
        let Some(mut event) = self.pending.take().map(|e| e.to_string()) else { return };
        event.push('\n');
        if self.append(event.as_bytes()).is_err() && !self.warned {
            self.warned = true;
            eprintln!("terminum mcp: could not write local call metrics");
        }
    }

    fn append(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if self.log.is_none() {
            let home = std::env::var_os("TM_HOME").map(std::path::PathBuf::from)
                .unwrap_or_else(|| crate::config::home().join(".terminum"));
            self.log = Some(logs::Log::open(home.join("logs/mcp-calls.jsonl"), logs::DAEMON)?);
        }
        self.log.as_mut().expect("opened log").append(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(m: &mut Metrics, params: Value, outcome: Outcome, start: Instant) -> Value {
        m.record(&params, Role::Worker, outcome, start, 240);
        m.pending.take().unwrap()
    }

    fn call(session: usize, tool: &str, args: Value) -> Value {
        json!({"_meta":{"sessionId":format!("private-{session}")}, "name":"execute_tool",
               "arguments":{"name":tool, "arguments":args}})
    }

    #[test]
    fn ac155_only_changes_after_errors_count_and_success_resets_the_series() {
        let mut m = Metrics::default();
        m.initialize(&json!({"clientInfo":{"name":"codex-mcp-client"}}));
        let at = Instant::now() - Duration::from_secs(2);
        let mut bad = call(1, "get_task", Value::Null);
        bad["arguments"].as_object_mut().unwrap().remove("arguments");
        let first = run(&mut m, bad, Outcome::Arguments, at);
        assert_eq!(first["missing"], json!(["id"]));
        assert_eq!(first["client"], "codex");
        assert_eq!(first["schema"].as_str().unwrap().len(), 16);
        assert!(first["success_ms"].is_null());
        let again = run(&mut m, call(1, "get_task", json!({})), Outcome::Arguments, at);
        assert_eq!(again["attempt"], 2);
        assert_eq!(again["corrections"], 0);
        let info = json!({"name":"get_tool_info","arguments":{"names":["get_task","get_task"]},"_meta":{"sessionId":"private-1"}});
        // asked by its own name, then through execute_tool: a schema read either way
        for read in [info, call(1, "get_tool_info", json!({"names":["get_task"]}))] {
            assert_eq!(run(&mut m, read, Outcome::Ok, at)["schemas"], json!(["get_task"]));
        }
        let good = |id| call(id, "get_task", json!({"id":"private-task", "private-key":"private-text"}));
        assert_eq!(run(&mut m, good(2), Outcome::Ok, at)["attempt"], 1);
        let done = run(&mut m, good(1), Outcome::Ok, Instant::now());
        assert_eq!(done["attempt"], 3);
        assert_eq!(done["corrections"], 1);
        assert_eq!(done["schema_repeats"], 1);
        assert_eq!(done["extra_fields"], 1);
        assert!(done["success_ms"].as_u64().unwrap() >= 2000);
        assert!(!done.to_string().contains("private"));
        assert_eq!(run(&mut m, good(1), Outcome::Ok, Instant::now())["attempt"], 1);
    }

    #[test]
    fn ac155_unknown_names_and_client_ids_never_reach_the_log() {
        let mut m = Metrics::default();
        m.initialize(&json!({"clientInfo":{"name":"private-client"}}));
        for params in [call(0, "private-tool", json!({})), json!({"name":"get_tool_info","arguments":{"names":["private-name"]}})] {
            let e = run(&mut m, params, Outcome::Arguments, Instant::now());
            assert_eq!(e["outcome"], "lookup");
            assert!(e["error"] == true && !e.to_string().contains("private"));
        }
    }

    #[test]
    fn ac155_series_expire_and_a_success_at_capacity_evicts_nothing() {
        let mut m = Metrics::default();
        let now = Instant::now();
        for i in 0..MAX_SERIES {
            run(&mut m, call(i, "get_task", json!({})), Outcome::Arguments, now);
        }
        run(&mut m, call(1, "list_tasks", json!({})), Outcome::Ok, now);
        assert_eq!(m.series.len(), MAX_SERIES);
        run(&mut m, call(MAX_SERIES, "get_task", json!({})), Outcome::Arguments, now);
        assert_eq!(m.series.len(), MAX_SERIES);
        assert_eq!(run(&mut m, call(1, "get_task", json!({})), Outcome::Arguments, now + WINDOW)["attempt"], 1);
        assert_eq!(m.series.len(), 1);
    }

    #[test]
    fn ac155_count_a_kept_comment_separately_from_an_error_or_a_finished_task() {
        use crate::tasks::closeout::{missing_words, not_done_words};
        for text in [missing_words("T-1", "TODO", &["Done"]), not_done_words("T-1", "TODO")] {
            let status = Outcome::server("finish_task", &text, false);
            assert!(status == Outcome::CommentOnly && !status.is_error());
            assert!(Outcome::server("get_task", &text, false) == Outcome::Ok);
        }
        assert!(Outcome::server("finish_task", "T-1 is DONE", false) == Outcome::Ok);
        assert!(Outcome::server("finish_task", "private", true) == Outcome::Refused);
    }
}
