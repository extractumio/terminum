// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-251: the runs of a project's Design reviewer. A due gate's review starts once its design is committed and a
//! place, a slot and the reviewer's limits allow; what stands in its way is said once and looked at again.

use std::path::PathBuf;
use std::time::Duration;

use rusqlite::Transaction;

use super::{api, auto, places, pool, runs::Run, store, usage, Held};
use crate::app::Shared;
use crate::http::off;
use crate::supervisor::design_gates::reviews::{self, Commits, Due};
use crate::supervisor::surfaces;
use crate::tasks::{agents::Agent, api::told, failure::{self, Cause}, integration_queue, ops::{now, Task}, store::DISPATCHER};

/// How often a due gate's tree and room are looked at.
pub(super) const LOOK: Duration = Duration::from_secs(15);

/// What keeps `agent` from starting a review of `task` now: its kind and its words.
pub(crate) fn no_review_room(tx: &Transaction, agent: &Agent, task: &Task, at: i64) -> Result<Option<(&'static str, String)>, String> {
    if let Some(why) = auto::over_limit(&usage::of_agents(tx, at)?, agent) {
        return Ok(Some(("limit", why)));
    }
    let full = api::no_room(tx, &pool::Slots::read(tx)?, agent, &task.project, (task, false), None)?;
    Ok(full.map(|full| ("slot", full.words)))
}

/// Looks at the due gates, one look at a time, off the beat that asked: a folder that hangs holds nothing else.
pub(super) fn look(app: &Shared) {
    let Some(held) = Held::take(app, |d| &d.pressing, "design reviews") else { return };
    let app = app.clone();
    tokio::spawn(async move {
        let a = app.clone();
        let due = off(move || a.tasks.snapshot(crate::tasks::store::SCHEMA_VERSION, |tx| reviews::due(tx, now()))).await;
        for gate in due.unwrap_or_else(|error| { tracing::warn!(event = "dispatcher.design_review", %error); Vec::new() }) {
            let id = gate.task.id.clone();
            if let Err(error) = review(&app, gate).await {
                tracing::warn!(event = "dispatcher.design_review", task = %id, %error);
            }
        }
        drop(held);
    });
}

/// Starts the review of `gate`, or says why it does not.
async fn review(app: &Shared, gate: Due) -> Result<(), String> {
    let id = gate.task.id.clone();
    let wanted = id.clone();
    let Some((gate, agent)) = store(app, move |tx| {
        let Some(gate) = reviews::still_due(tx, &wanted, now())? else { return Ok(None) };
        let agent = reviews::reviewer(tx, &gate.task.project)?;
        if agent.is_none() { reviews::unavailable(tx, &gate, "none", reviews::NONE, now())?; }
        Ok(agent.map(|agent| (gate, agent)))
    }).await? else {
        told(app, &id);
        return Ok(());
    };
    let Some(commits) = committed(app, &gate).await? else { return Ok(()) };
    let (project, chosen) = (gate.task.project.clone(), agent.id.clone());
    let place = async {
        let place = places::place(app, &project, Some(chosen)).await?;
        places::local(place.1.as_deref(), || format!("{} runs on another host, and a review reads this Mac's checkout.", place.0.name))?;
        Ok::<_, String>(place)
    }.await;
    let (wanted, folder) = (id.clone(), place.as_ref().map(|p| p.2.clone()).unwrap_or_default());
    let here = place.as_ref().map(|p| p.0.clone()).map_err(Clone::clone);
    // the place, the limits, the slot and the gate are judged anew with the write that takes them
    let started = store(app, move |tx| {
        let Some(gate) = reviews::still_due(tx, &wanted, now())? else { return Ok(None) };
        let agent = match here {
            Ok(agent) => agent,
            Err(why) => return reviews::unavailable(tx, &gate, "place", &why, now()).map(|_| None),
        };
        let current = reviews::reviewer(tx, &gate.task.project)?.is_some_and(|a| a.id == agent.id && a.line == agent.line);
        if !current { return Ok(None); }                 // chosen anew meanwhile: the next look starts on that one
        if let Some((kind, why)) = no_review_room(tx, &agent, &gate.task, now())? {
            return reviews::unavailable(tx, &gate, kind, &why, now()).map(|_| None);
        }
        let like = Run::of(&agent, None, folder, gate.task.project.clone(), None);
        reviews::start(tx, &gate, &agent, like, &commits, now()).map(Some)
    }).await?;
    told(app, &id);
    let (Some((card, run)), Ok((agent, _, dir, server))) = (started, place) else { return Ok(()) };
    told(app, &card);
    let start = places::Start { run, server, project: gate.task.project.clone(), dir, agent, grid: None };
    if let Err(why) = start.launch(app, std::slice::from_ref(&card)).await {
        let id = card.clone();
        store(app, move |tx| failure::fail(tx, DISPATCHER, &id, Cause::NotStarted, &format!("It did not start: {why}"), now())).await?;
    }
    told(app, &card);
    Ok(())
}

/// The design as git has it; none: its agent has not committed it whole yet. Of a change that cannot be undone the
/// given design is enough, before a line of it is written.
async fn committed(app: &Shared, gate: &Due) -> Result<Option<Commits>, String> {
    let (key, project, session) = (gate.task.key.clone(), gate.task.project.clone(), gate.task.session.clone());
    let queued = store(app, move |tx| Ok(integration_queue::entry_of(tx, &key)?.map(|e| e.commit))).await?;
    let tree: Option<PathBuf> = session.and_then(|key| {
        let layout = app.layout.read();
        crate::integrate::notices::tree_dir(crate::page::marks::find_item(&layout, &key)?)
    });
    let (a, first, submitted) = (app.clone(), gate.tier == 3, gate.submitted().map(str::to_string));
    let found = off(move || surfaces::design_of(&a.tasks, &project, queued.as_deref(), tree.as_deref(), submitted.as_deref())).await?;
    Ok((found.is_some() || first).then_some(found))
}
