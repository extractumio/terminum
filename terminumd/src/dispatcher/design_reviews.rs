// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-251: the runs of a project's Design reviewer. A due gate's review starts once its design is committed and a
//! place, a slot and the reviewer's limits allow; what stands in its way is said once and looked at again.

use std::path::PathBuf;
use std::time::Duration;

use rusqlite::Transaction;

use super::{api, auto, places, pool, runs::Run, store, usage, Held};
use crate::app::Shared;
use crate::http::off;
use crate::supervisor::design_gates::reviews::{self, Commits, Due, Found};
use crate::supervisor::surfaces;
use crate::tasks::{agents::Agent, api::told, failure::Cause, integration_queue, ops::{now, Task}};

/// How often the due gates are looked at: each look reads its task's tree with git.
pub(super) const LOOK: Duration = Duration::from_secs(30);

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
        for id in due.unwrap_or_else(|error| { tracing::warn!(event = "dispatcher.design_review", %error); Vec::new() }) {
            if let Err(error) = review(&app, &id).await {
                tracing::warn!(event = "dispatcher.design_review", task = %id, %error);
            }
        }
        drop(held);
    });
}

/// Starts the review of `id`'s design, or says why none starts.
async fn review(app: &Shared, id: &str) -> Result<(), String> {
    let wanted = id.to_string();
    let (gate, agent) = match store(app, move |tx| reviews::still_due(tx, &wanted, now())).await? {
        Found::Ready(gate, agent) => (gate, agent),
        Found::Told => { told(app, id); return Ok(()); }
        Found::Nothing => return Ok(()),
    };
    let Some(commits) = committed(app, &gate).await? else { return Ok(()) };
    let project = gate.task.project.clone();
    let place = async {
        let place = places::place(app, &project, Some(agent.id)).await?;
        places::local(place.1.as_deref(), || format!("{} runs on another host, and a review reads this Mac's checkout.", place.0.name))?;
        Ok::<_, String>(place)
    }.await;
    let (wanted, folder) = (id.to_string(), place.as_ref().map(|p| p.2.clone()).unwrap_or_default());
    let here = place.as_ref().map(|p| p.0.clone()).map_err(Clone::clone);
    // the gate, the choice, the limits and the slot are judged anew with the write that takes them
    let (found, started) = store(app, move |tx| {
        let (gate, agent) = match reviews::still_due(tx, &wanted, now())? {
            Found::Ready(gate, agent) => (gate, agent),
            other => return Ok((other, None)),
        };
        match here {
            Err(why) => Ok((reviews::unavailable(tx, &gate, "place", &why, now())?, None)),
            // chosen anew meanwhile: the next look starts on that one
            Ok(here) if here.id != agent.id || here.line != agent.line => Ok((Found::Nothing, None)),
            Ok(agent) => {
                let like = Run::of(&agent, None, folder, gate.task.project.clone(), None);
                Ok((Found::Told, Some(reviews::start(tx, &gate, &agent, like, &commits, now())?)))
            }
        }
    }).await?;
    if matches!(found, Found::Told) { told(app, id); }
    let (Some((card, run)), Ok((agent, _, dir, server))) = (started, place) else { return Ok(()) };
    told(app, &card);
    let start = places::Start { run, server, project, dir, agent, grid: None };
    if let Err(why) = start.launch(app, std::slice::from_ref(&card)).await {
        let id = card.clone();
        store(app, move |tx| super::fail_one(tx, &id, Cause::NotStarted, &format!("It did not start: {why}"))).await?;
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
    let (a, first, submitted) = (app.clone(), gate.design_first(), gate.submitted().map(str::to_string));
    let found = off(move || surfaces::design_of(&a.tasks, &project, queued.as_deref(), tree.as_deref(), submitted.as_deref())).await?;
    Ok((found.is_some() || first).then_some(found))
}
