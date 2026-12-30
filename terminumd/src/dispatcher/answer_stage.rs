// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-285's stage: a live session the human opened, the native stand-in agent in its pane.
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use tower::ServiceExt;
use super::super::*;
use super::asked_by;
use crate::dispatcher::screen::Screen;
use crate::tasks::ops::Task;
use crate::tasks::store::Store;
use crate::tmux::{args::quote, server::Link, turnmark};

/// How long the stand-in may take to draw its box or to take a prompt: a busy machine's seconds, never waited out
/// where it answers.
const READY: Duration = Duration::from_secs(20);

/// A session the human opened: a private tmux, the stand-in for `kind` in front, unmarked, its box idle with `draft`.
pub(super) struct Theirs {
    pub(super) tm: crate::testutil::Tmux,
    pub(super) app: Shared,
    pub(super) pane: String,
    pub(super) log: PathBuf,
    pub(super) root: PathBuf,
}

impl Theirs {
    /// The stand-in of the agent `program` starts with, run as `program` (tmux's pane_current_command): "claude.exe" is Claude Code's.
    pub(super) async fn new(name: &str, program: &str, draft: &str) -> Self {
        let kind = if program.starts_with("codex") { "codex" } else { "claude" };
        let tm = crate::testutil::Tmux::start(name, (120, 30), "/bin/sh").expect("private tmux");
        let binary = tm.dir.join(program);
        std::fs::copy(crate::dispatcher::giveup::tests::native_agent(), &binary).unwrap();
        let log = tm.dir.join("events");
        let command = [binary.to_str().unwrap(), kind, log.to_str().unwrap(), "idle", draft].map(quote).join(" ");
        let pane = tm.read(&["new-window", "-d", "-P", "-F", "#{pane_id}", &command]).trim().to_string();
        let link = Link::Local { tmux: crate::config::find_program("tmux", "TM_TMUX").unwrap(), socket: tm.socket.clone(), conf: "/dev/null".into() };
        let (root, mut app) = crate::testutil::app_linked(name, link);
        let own = Arc::get_mut(&mut app).unwrap();
        own.tasks = Arc::new(Store::open(root.join("kanban.sqlite")));
        own.inputs = crate::inputs::Inputs::new(Some(own.tasks.clone()));
        own.sent = crate::sent::Sent::new(root.join("sessions"), crate::dispatcher::Typed::load(root.join("typed-prompts.json")));
        let server = &app.tmux.local;
        server.sync_clients(&["main".into()]).unwrap();
        tokio::time::timeout(READY, async {
            while !server.connected() { tokio::time::sleep(Duration::from_millis(20)).await; }
            crate::lists::refresh_server(&app, server).await;
            while matches!(gate::read(server, &pane, kind).await, Ok(Screen::Unknown) | Err(_)) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }).await.expect("native stand-in ready");
        Self { tm, app, pane, log, root }
    }

    pub(super) fn key(&self) -> String {
        self.app.tmux.local.key(&self.pane)
    }

    /// The pane's agent says by its hooks that it runs conversation `session`.
    pub(super) fn hooked(&self, kind: &str, session: &str) {
        self.app.hooks.apply(&self.key(), &json!({"agent": kind, "event": "SessionStart", "session": session}), std::time::Instant::now());
    }

    /// The pane's turn mark, as its agent's hook keeps it (cli/hookturn.rs).
    pub(super) fn marked(&self, value: &str) {
        self.tm.read(&["set-option", "-p", "-t", &self.pane, turnmark::OPTION, value]);
    }

    /// The pane's turn mark becomes `value` the moment tmux takes a paste.
    pub(super) fn marked_at_a_paste(&self, value: &str) {
        self.tm.read(&["set-hook", "-g", "after-paste-buffer", &format!("set-option -p -t {} {} '{value}'", self.pane, turnmark::OPTION)]);
    }

    /// terminumd's records of this server's hooks go, as with a restart or a host's link (links.rs).
    pub(super) fn forgotten(&self) {
        crate::links::forget(&self.app.hooks, "local");
        assert_eq!(self.app.hooks.heard(&self.key()), None);
    }

    /// A task linked to this pane, asked there by conversation "conv-1", which its hooks say runs there now.
    pub(super) fn asked_here(&self, kind: &str, extra: Value) -> (Task, String) {
        let (task, question) = asked_by(&self.app.tasks, &self.root, &self.key(), Some("conv-1"), extra);
        self.hooked(kind, "conv-1");
        (task, question)
    }

    pub(super) fn typed_nothing(&self) -> bool {
        std::fs::read_to_string(&self.log).unwrap_or_default().lines().all(|l| !l.starts_with("PROMPT:"))
    }

    pub(super) async fn press(&self, id: &str, body: Value) -> (StatusCode, Value) {
        self.call(Request::post(format!("/api/tasks/{id}/answer")).header("Content-Type", "application/json").body(Body::from(body.to_string())).unwrap()).await
    }

    /// Cancel of the answer kept for `id`.
    pub(super) async fn cancel(&self, id: &str) -> (StatusCode, Value) {
        self.call(Request::delete(format!("/api/tasks/{id}/answer")).body(Body::empty()).unwrap()).await
    }

    async fn call(&self, request: Request<Body>) -> (StatusCode, Value) {
        let response = crate::dispatcher::api::routes().with_state(self.app.clone()).oneshot(request).await.unwrap();
        let status = response.status();
        (status, serde_json::from_slice(&to_bytes(response.into_body(), 64_000).await.unwrap()).unwrap())
    }

    /// A press its session cannot take now: kept, then cancelled; why it did not go.
    pub(super) async fn kept(&self, id: &str, body: Value) -> String {
        let (status, said) = self.press(id, body).await;
        assert_eq!((status, &said["kept"]), (StatusCode::OK, &json!(true)), "{said}");
        assert_eq!(self.cancel(id).await.0, StatusCode::OK);
        said["why"].as_str().unwrap_or_default().to_string()
    }

    /// What the stand-in took as prompts, once `count` came.
    pub(super) async fn prompts(&self, count: usize) -> Vec<String> {
        tokio::time::timeout(READY, async {
            loop {
                let said: Vec<String> = std::fs::read_to_string(&self.log).unwrap_or_default().lines()
                    .filter_map(|l| l.strip_prefix("PROMPT:")).map(str::to_string).collect();
                if said.len() >= count { return said; }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }).await.expect("the stand-in took the prompt")
    }
}

impl Drop for Theirs {
    fn drop(&mut self) {
        self.app.tmux.local.disconnect();
        let _ = &self.tm;
    }
}
