// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The only outbound requests for AC-314. Project files and provider URLs never select a command or host.
use std::process::Stdio;
use std::time::Duration;
use serde_json::{Value, json};
use tokio::process::Command;

use super::Repo;
use crate::hosts::bounded;
use crate::sent::redact;

pub(super) const INVALID: &str = "Unexpected CI/CD response. Check the repository on the provider.";

fn sha(v: &Value) -> Result<&str, String> {
    v.as_str().filter(|s| matches!(s.len(), 40 | 64) && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| INVALID.into())
}

fn text(v: &Value) -> String {
    redact(v.as_str().unwrap_or_default()).chars()
        .filter(|c| !crate::termtext::stray(*c)).take(512).collect()
}

fn number(v: &Value) -> Result<u64, String> {
    v.as_u64().filter(|n| *n > 0).ok_or_else(|| INVALID.into())
}

fn status(v: &Value) -> Result<String, String> {
    let state = v["conclusion"].as_str().or_else(|| v["status"].as_str()).ok_or(INVALID)?;
    Ok(redact(state))
}

impl Repo {
    fn program(&self) -> &'static str {
        if self.github() { "gh" } else { "glab" }
    }

    fn host(&self) -> &'static str {
        if self.github() { "github.com" } else { "gitlab.com" }
    }

    fn endpoint(&self, suffix: &str) -> String {
        if self.github() {
            format!("repos/{}{suffix}", self.path)
        } else {
            format!("projects/{}{suffix}", self.path.replace('/', "%2F"))
        }
    }

    pub(super) async fn call(&self, method: &str, suffix: &str, field: Option<&str>) -> Result<Value, String> {
        static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(12);
        let _slot = LIMIT.try_acquire().map_err(|_| "Too many CI/CD requests. Refresh shortly.")?;
        let cli = self.program();
        let missing = || format!("Cannot start {cli}. Install it on the machine running terminumd.");
        let key = if self.github() { "TM_GH" } else { "TM_GLAB" };
        let program = tokio::task::spawn_blocking(move || crate::config::find_program(cli, key))
            .await.ok().flatten().filter(|p| p.is_absolute()).ok_or_else(missing)?;
        let mut command = Command::new(program);
        command.current_dir("/").args(["api", "--hostname", self.host(), "--method", method, &self.endpoint(suffix)])
            .env("GH_PROMPT_DISABLED", "1").env("GLAB_PROMPT_DISABLED", "1")
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        if let Some(f) = field {
            command.args(["--raw-field", f]);
        }
        let mut child = command.spawn().map_err(|_| missing())?;
        let output = bounded::output(&mut child, 8 << 20, Duration::from_secs(20)).await
            .map_err(|_| format!("{cli} timed out or exceeded the response limit."))?;
        if !output.status.success() {
            // Only recognize fixed diagnostics. Raw output may contain credentials or private data.
            let error = String::from_utf8_lossy(&output.stderr);
            let why = if error.contains("409") || error.contains("405") || error.contains("422") {
                "Check for conflicts, changed commits, required checks and merge rules."
            } else if error.contains("429") || error.contains("rate limit") {
                "The provider rate limit was reached. Try later."
            } else {
                "Check the repository, permissions and CLI sign-in on the server."
            };
            return Err(format!("{cli} could not complete the request. {why}"));
        }
        if output.stdout.iter().all(u8::is_ascii_whitespace) && method == "POST" {
            return Ok(Value::Null); // GitHub acknowledges cancel and rerun without a body.
        }
        serde_json::from_slice(&output.stdout).map_err(|_| INVALID.into())
    }

    pub(super) async fn verify(&self) -> Result<(), String> {
        let v = self.call("GET", "", None).await?;
        let name = &v[if self.github() { "full_name" } else { "path_with_namespace" }];
        if !name.as_str().is_some_and(|s| s.eq_ignore_ascii_case(&self.path)) {
            return Err("The provider returned a different repository. Check its current path.".into());
        }
        Ok(())
    }

    pub(super) fn request(&self, v: &Value) -> Result<Value, String> {
        let (id, head, branch, target, author) = if self.github() {
            (&v["number"], &v["head"]["sha"], &v["head"]["ref"], &v["base"]["ref"], &v["user"]["login"])
        } else {
            (&v["iid"], &v["sha"], &v["source_branch"], &v["target_branch"], &v["author"]["username"])
        };
        Ok(json!({"id":number(id)?, "title":text(&v["title"]), "author":text(author),
            "sha":sha(head).ok(), "branch":text(branch), "target":text(target), "draft":v["draft"].as_bool().unwrap_or(false)}))
    }

    pub(super) fn run(&self, v: &Value) -> Result<Value, String> {
        let (head, branch, event) = if self.github() {
            (&v["head_sha"], &v["head_branch"], &v["event"])
        } else {
            (&v["sha"], &v["ref"], &v["source"])
        };
        Ok(json!({"id":number(&v["id"])?, "name":text(&v["name"]), "title":text(&v["display_title"]),
            "sha":sha(head)?, "branch":text(branch), "event":text(event), "status":status(v)?,
            "created":text(&v["created_at"]), "attempt":v["run_attempt"].as_u64()}))
    }

    fn job(&self, v: &Value) -> Result<Value, String> {
        let step = v["steps"].as_array().and_then(|steps| steps.iter()
            .find(|s| s["status"] == "in_progress" || s["conclusion"] == "failure"));
        Ok(json!({"id":number(&v["id"])?, "name":text(&v["name"]), "status":status(v)?,
            "detail":step.map_or_else(|| text(&v["stage"]), |s| text(&s["name"]))}))
    }

    async fn list(&self, path: &str, key: &str) -> Result<Vec<Value>, String> {
        let response = self.call("GET", path, None).await?;
        let list = if self.github() && !key.is_empty() { &response[key] } else { &response };
        list.as_array().ok_or(INVALID)?.iter().map(|item| match key {
            "workflow_runs" => self.run(item),
            "jobs" => self.job(item),
            _ => self.request(item),
        }).collect()
    }

    pub(super) async fn jobs(&self, run: u64) -> Result<Value, String> {
        let path = if self.github() { "actions/runs" } else { "pipelines" };
        let jobs = self.list(&format!("/{path}/{run}/jobs?per_page=100"), "jobs").await?;
        Ok(json!({"jobs":jobs}))
    }

    pub(super) async fn overview(&self) -> Value {
        let (requests, running, recent) = if self.github() {
            ("/pulls?state=open&sort=updated&per_page=30", "/actions/runs?status=in_progress&per_page=30", "/actions/runs?per_page=20")
        } else {
            ("/merge_requests?state=opened&scope=all&order_by=updated_at&per_page=30", "/pipelines?scope=running&per_page=30", "/pipelines?per_page=20")
        };
        let (pulls, active, latest) = tokio::join!(self.list(requests, ""), self.list(running, "workflow_runs"), self.list(recent, "workflow_runs"));
        let mut errors = Vec::new();
        let mut rows = |label: &str, result: Result<Vec<Value>, String>| result.unwrap_or_else(|e| {
            errors.push(format!("{label}: {e}"));
            Vec::new()
        });
        let requests = rows("Requests", pulls);
        let mut runs = rows("Running", active);
        for run in rows("Recent", latest) {
            if !runs.iter().any(|r| r["id"] == run["id"]) {
                runs.push(run);
            }
        }
        json!({"repo":self, "requests":requests, "runs":runs, "errors":errors})
    }
}
