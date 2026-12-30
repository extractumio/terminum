// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A start that failed (`terminum-dispatcher.md` AC-121, AC-122): why, said on its task with the screen's last rows.

use super::super::runs::{self, Phase, Run};
use super::super::{hooks, say, store, Cause};
use super::NO_FOLDER;
use crate::app::Shared;
use crate::tasks::ops;
use crate::tasks::store::DISPATCHER;
use crate::tmux::Server;

/// What tmux says of a pane that is gone.
pub(super) const NO_PANE: &str = "can't find pane";

pub(in crate::dispatcher) enum StartMiss<'a> {
    Exit(i32),
    Gone,
    Other(&'a str),
}

fn missing_codex_session<'a>(run: &'a Run, code: i32, rows: &[String]) -> Option<&'a str> {
    if run.kind != "codex" || code <= 0 {
        return None;
    }
    let id = run.agent_session.as_deref().filter(|id| hooks::good_id(id))?;
    let error = format!("ERROR: No saved session found with ID {id}");
    rows.iter().any(|row| {
        row.trim().strip_prefix(&error).is_some_and(|tail| tail.is_empty() || tail.starts_with(['.', ' ']))
    }).then_some(id)
}

/// Keep the conversation available for a retry. The exited pane stays open for inspection.
fn codex_resume_missing(tx: &rusqlite::Transaction, run: &mut Run, words: &str) -> Result<(), String> {
    let at = ops::now();
    for task in &run.open {
        if matches!(ops::get(tx, task)?.status.as_str(), "TODO" | "IN PROGRESS") {
            ops::move_to(tx, DISPATCHER, task, "WAIT FOR HUMAN", at)?;
        }
    }
    run.state = Phase::Closed;
    run.prompt = None;
    runs::save(tx, run)?;
    say(tx, run, words)
}

/// Report a start error with the screen's last rows, redacted; the window stays (AC-121, AC-122).
pub(in crate::dispatcher) async fn did_not_start(app: &Shared, r: &Run, at: Option<(&Server, &str)>, miss: StartMiss<'_>) {
    let (rows, miss) = match at {
        Some((s, pane)) => match s.run(format!("capture-pane -p -J -t {pane}")).await {
            Err(e) if e.contains(NO_PANE) && matches!(miss, StartMiss::Other(_)) => (Vec::new(), StartMiss::Gone),   // what it waited for went with its window
            read => (read.unwrap_or_default(), miss),
        },
        None => (Vec::new(), miss),
    };
    let tail: Vec<&str> = rows.iter().map(String::as_str).rev().skip_while(|l| l.trim().is_empty()).take(20).collect::<Vec<_>>().into_iter().rev().collect();
    let (exit, why) = match miss {
        StartMiss::Exit(NO_FOLDER) => (None, crate::tasks::failure::no_folder(&r.folder)),
        StartMiss::Exit(code) => (Some(code), format!("the program ended with exit {code}")),
        StartMiss::Gone => (None, crate::dispatcher::closed::start_lost(app, r)),
        StartMiss::Other(why) => (None, why.to_string()),
    };
    let shown = crate::sent::redact(&tail.join("\n"));
    let said = format!("{}{why}", crate::tasks::failure::DID_NOT_START);
    let words = if shown.is_empty() { said } else { format!("{said}\n\n```\n{shown}\n```") };
    if r.ad_hoc() {                                    // no task to say it on: the pages say it (AC-142)
        crate::dispatcher::acts::note(app, format!("{} did not start: {why}", r.kind));
    }
    let id = r.id.clone();
    let done = store(app, move |tx| {
        let mut now = runs::by_id(tx, &id)?;
        if !now.is_starting() {
            return Ok(());                            // its first hook or task tool accepted it while the screen was read
        }
        // its words reached no agent: no answer of the Boss's, and no human's last word where it was to go on
        crate::boss::answers::missed(tx, &id)?;
        crate::boss::led::missed(tx, &id)?;
        if let Some(session) = exit.and_then(|code| missing_codex_session(&now, code, &rows)) {
            let words = format!("Codex could not find saved conversation {session}. Restore it and press RUN to try again, or choose Run from scratch.");
            return codex_resume_missing(tx, &mut now, &words);
        }
        now.gone();
        // a review's agent may still take its prompt, and another look would start beside it: it is ended (terminum-supervisor.md AC-251)
        if now.review && exit.is_none() { now.state = Phase::Ending; }
        now.prompt = None;
        // Codex stores only a conversation carried into this run or confirmed by a prompt.
        if now.kind != "codex" {
            now.agent_session = None;
        }
        runs::save(tx, &now)?;
        crate::dispatcher::fail_start(tx, &now, Cause::NotStarted, &words)?;
        crate::tasks::schedules::start_failed(tx, &now.task, &words).map(drop)
    }).await;
    if let Err(e) = done {
        tracing::warn!(event = "dispatcher.start", error = %e);
    }
    crate::dispatcher::told_all(app, r);
}
