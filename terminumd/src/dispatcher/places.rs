// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Where a run starts and its window opens (`terminum-dispatcher.md` AC-140, AC-142): a project's place, what
//! refuses it before any slot is asked, and + Session, with its first prompt (AC-204).

use std::collections::HashSet;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::response::Response;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use super::press::members;
use super::runs::{self, Phase, Run};
use super::{firstprompt, pool, start, store, Held};
use crate::app::Shared;
use crate::page::startsize::{self, Grid};
use crate::tasks::agents::{self, Agent};
use crate::tasks::api::answer;
use crate::tasks::ops;
pub(super) use crate::tasks::ops::no_folder;
use crate::tasks::store::DEFAULT_PROJECT;
use crate::tmux::{PaneState, Server};

/// Whether terminum's hooks are in place for `kind` on this Mac (AC-121).
pub(super) fn hooks_there(kind: &str) -> bool {
    if cfg!(test) || crate::config::test_store() {   // a test never asks the machine it runs on
        return true;
    }
    crate::cli::Ctx::from_env("terminumd").is_ok_and(|ctx| crate::cli::agentsetup::installed(&ctx, kind))
}

/// Whether `folder` stands on this Mac: off the async workers, as a stale mount can hang.
pub(super) async fn folder_there(folder: &str) -> bool {
    let path = std::path::PathBuf::from(crate::tasks::folder::folder_in(&crate::config::home().display().to_string(), folder));
    crate::http::off(move || Ok(path.is_dir())).await.unwrap_or(false)
}

pub(super) fn server_of(app: &Shared, host: Option<&str>) -> Result<Arc<Server>, String> {
    match host {
        None => Ok(app.tmux.local.clone()),
        Some(h) => app.tmux.host(h).filter(|s| s.connected()).ok_or_else(|| format!("The host {h} is out of reach.")),
    }
}

/// The longest a press waits for a linked pane's server to be read again.
const REREAD_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// A linked pane its server's list lacks may be newer than that list (an agent's take_task): that server is
/// read once more before the press judges it closed (AC-113). The press's judge of a linked pane: one whose
/// server was not read again in time stays Unread, never Closed by the older list.
pub(super) async fn linked_panes(app: &Shared, id: &str, also: &[String]) -> impl Fn(&str) -> PaneState + Send + 'static {
    let (ids, more) = (id.to_string(), also.to_vec());
    let keys = store(app, move |tx| Ok(members(tx, &ids, &more)?.into_iter().filter_map(|t| t.session).collect::<Vec<_>>())).await.unwrap_or_default();
    let mut late = HashSet::new();
    for key in keys.into_iter().filter(|k| app.tmux.pane_state(k) == PaneState::Closed) {
        let read = match app.tmux.resolve(&key) {
            Some((server, _)) => tokio::time::timeout(REREAD_WAIT, crate::lists::refresh_server(app, &server)).await.is_ok(),
            None => true,
        };
        if !read {
            late.insert(key);
        }
    }
    let a = app.clone();
    move |k: &str| if late.contains(k) { PaneState::Unread } else { a.tmux.pane_state(k) }
}

/// Where a run's pane is.
pub(super) fn pane_of(app: &Shared, r: &Run) -> Result<(Arc<Server>, String), String> {
    r.place(app).ok_or_else(|| "Its session is gone.".to_string())
}

/// A project's id and name for its sessions' place in the list; Default stands for none.
pub(super) fn project_named(app: &Shared, project: &str) -> Option<(String, String)> {
    if project == DEFAULT_PROJECT {
        return None;
    }
    app.projects.lock().list().iter().find(|p| p.id == project).map(|p| (p.id.clone(), p.name.clone()))
}

/// AC-291: a Supervisor run's pane identity checks are this Mac's.
pub(super) const SUPERVISOR_LOCAL: &str = "Supervisor investigations need a local pool agent for pane identity checks.";

/// AC-291: a run that must be on this Mac refuses a host, the project's or its agent's, with `why`.
pub(super) fn local(host: Option<&str>, why: impl FnOnce() -> String) -> Result<(), String> {
    if host.is_some() { Err(why()) } else { Ok(()) }
}

/// Why nothing starts where no agent is named: a caller with no tool that lists the pool (a Boss's own turn) learns it here.
fn unnamed(tx: &rusqlite::Transaction, project: &str) -> String {
    match agents::of_project(tx, project) {
        Ok(all) if !all.is_empty() => format!("Name an agent of the project's pool: {}.", all.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")),
        Ok(_) => "No agents yet: add one first.".into(),
        Err(e) => e,
    }
}

/// Where `agent` would start in `project`, and what refuses it before any slot is asked (AC-140): no folder, no such
/// agent, a host's link down, a folder or hooks not there.
pub(super) async fn place(app: &Shared, project: &str, agent: Option<String>) -> Result<(Agent, Option<String>, String, Arc<Server>), String> {
    let (pid, places) = (project.to_string(), crate::hosts::place::all(app));
    let (a, host, dir) = store(app, move |tx| {
        let (name, host, dir) = ops::project_place(tx, &pid)?;
        no_folder(&name, &dir)?;
        let a = agents::chosen(tx, agent.as_deref().ok_or_else(|| unnamed(tx, &pid))?, &pid)?;
        // its own host's folder, else the project's place (AC-291)
        let (host, dir) = crate::hosts::place::agent_place(&places, &a, &pid, (host, dir))?;
        Ok((a, host, dir))
    }).await?;
    let server = server_of(app, host.as_deref())?;
    if let Some(host) = &host {
        let state = crate::hosts::link::agents_state(app, host);
        if state == "off" {
            return Err(format!("Run terminum hooks install on {host} first"));
        }
        if !state.starts_with("up") {
            return Err(format!("The link to {host}'s agents is not up: {state}"));
        }
    } else {
        if !folder_there(&dir).await {
            return Err(format!("The folder {dir} does not exist on this Mac"));
        }
        let kind = a.kind.clone();
        if !crate::http::off(move || Ok(hooks_there(&kind))).await.unwrap_or(false) {
            return Err("Run terminum hooks install first: Dispatcher cannot follow the agent without them.".to_string());
        }
    }
    Ok((a, host, dir, server))
}

#[derive(Deserialize)]
pub(super) struct AdHoc {
    agent: String,
    /// the human's first prompt, typed once (AC-204); none: nothing is typed (AC-142)
    #[serde(default)]
    prompt: Option<String>,
    /// files the human added for it (`/api/task-files`, no task's): their paths go into the prompt, on this Mac only
    #[serde(default)]
    files: Vec<String>,
    /// the columns and rows of the terminal the pressing browser last held: the window starts at them (AC-13)
    #[serde(default)]
    grid: Option<[u64; 2]>,
}

/// A project's agent with no task, + Session's (AC-142), the human's from its first box; with a prompt, that typed
/// once first (AC-204). `typed` says whether it went in, `why` what missed: the session stays either way.
pub(super) async fn ad_hoc(State(app): State<Shared>, Path(project): Path<String>, Json(body): Json<AdHoc>) -> Response {
    answer(session(&app, &project, body).await)
}

pub(super) async fn session(app: &Shared, project: &str, body: AdHoc) -> Result<Value, String> {
    let (a, host, dir, server) = place(app, project, Some(body.agent)).await?;
    let prompt = firstprompt::asked(app, body.prompt.as_deref(), &body.files, host.is_some()).await?;
    let (ag, p, f) = (a.clone(), project.to_string(), dir.clone());
    let run = store(app, move |tx| {
        if let Some(full) = pool::check(tx, Some(&ag), &p, None)? {
            return Err(full.words);
        }
        runs::add(tx, &Run::of(&ag, host, f, p, None), &[], runs::Started::of(runs::How::Session), ops::now())
    }).await?;
    let grid = body.grid.and_then(|[cols, rows]| startsize::named(cols, rows));
    let start = Start { run, server, project: project.into(), dir, agent: a, grid };
    match prompt {
        Some(text) => start.open(app, text, firstprompt::Scope::Human).await,
        None => Ok(json!({"key": start.launch(app, &[]).await?, "run": start.run})),
    }
}

/// A run just added and where its window opens.
pub(super) struct Start {
    pub run: String,
    pub server: Arc<Server>,
    pub project: String,
    pub dir: String,
    pub agent: Agent,
    /// the grid its window starts at (AC-13); none: tmux's own
    pub grid: Grid,
}

impl Start {
    /// Its window opened at its place and watched; one that does not open closes its run. Its key.
    pub(super) async fn launch(&self, app: &Shared, tasks: &[String]) -> Result<String, String> {
        let key = open_run(app, self, tasks, firstprompt::Scope::Human).await?;
        start::watch(app, &self.run);
        Ok(key)
    }

    /// Its window opened and `text` typed there once as its first prompt (AC-204, AC-234).
    pub(super) async fn open(self, app: &Shared, text: String, scope: firstprompt::Scope) -> Result<Value, String> {
        // Keep the request's claim through the only first-prompt attempt, even if its page disconnects.
        let hold = Held::take(app, |d| &d.starting, &self.run).ok_or("Its start is already watched.")?;
        let app = app.clone();
        tokio::spawn(async move {
            let key = open_run(&app, &self, &[], scope).await?;
            let run = self.run;
            let typed = firstprompt::type_once(&app, &run, &text, scope).await;
            if typed.is_err() && matches!(scope, firstprompt::Scope::Supervisor) {
                let id = run.clone();
                store(&app, move |tx| runs::change(tx, &id, |r| r.state = Phase::Left).map(drop)).await?;
                app.dispatcher.release_pane(&key, &run);
            } else {
                drop(hold);
                start::watch(&app, &run);
            }
            Ok(json!({"run": run, "key": key, "typed": typed.is_ok(), "why": typed.err()}))
        }).await.map_err(|e| format!("The session stopped while opening: {e}"))?
    }
}

/// The window of a run just added, opened at its place, not yet watched; one that does not open closes its run.
async fn open_run(app: &Shared, s: &Start, tasks: &[String], scope: firstprompt::Scope) -> Result<String, String> {
    let named = project_named(app, &s.project);
    let opening = start::Opening { server: &s.server, project: named.as_ref().map(|(i, n)| (i.as_str(), n.as_str())), folder: &s.dir, command: &s.agent.line, run: &s.run, tasks,
        program: &s.agent.kind, agent: &s.agent.id, grid: s.grid };
    let opened = match scope {
        firstprompt::Scope::Human => start::open(app, opening).await,
        firstprompt::Scope::Supervisor => start::open_supervisor(app, opening).await,
    };
    if let Err(why) = &opened {
        let (r, why) = (s.run.clone(), why.clone());
        let _ = store(app, move |tx| {
            let r = runs::change(tx, &r, |now| now.state = Phase::Closed)?;
            r.ids.iter().try_for_each(|id| super::fire::not_opened(tx, id, &why))
        }).await;
    }
    opened
}
