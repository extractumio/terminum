// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-251: the runs of a project's Design reviewer. A due gate's review starts once its design is committed and a
//! place, a slot and the reviewer's limits allow; what stands in its way is said once and looked at again.

use std::path::PathBuf;
use std::time::Duration;

use rusqlite::Transaction;

use super::{api, auto, places, pool, runs::Run, store, usage, Held};
use crate::app::Shared;
use crate::http::off;
use crate::supervisor::design_gates::reviews::{self, Due, Found};
use crate::supervisor::surfaces::{self, Committed};
use crate::tasks::{agents::Agent, api::told, failure::Cause, integration_queue, ops::{now, Task}};

/// How often the due gates are looked at: each look reads its task's tree with git.
pub(super) const LOOK: Duration = Duration::from_secs(30);

/// Whether `r` is a review whose card is over: its first prompt is not typed, and none it had already counts as taken.
pub(super) fn called_off(r: &Run) -> bool { r.review && r.open.is_empty() }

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
    let commits = match committed(app, &gate).await {
        // of a change that cannot be undone the given design is enough, before a line of it is written
        Ok(None) | Err(_) if gate.design_first() => Ok(None),
        Ok(None) => return Ok(()),                     // its agent has not committed it whole yet
        found => found,
    };
    let project = gate.task.project.clone();
    let place = async {
        let place = places::place(app, &project, Some(agent.id)).await?;
        places::local(place.1.as_deref(), || format!("{} runs on another host, and a review reads this Mac's checkout.", place.0.name))?;
        Ok::<_, String>(place)
    }.await;
    let (wanted, folder) = (id.to_string(), place.as_ref().map(|p| p.2.clone()).unwrap_or_default());
    let here = commits.and_then(|commits| place.as_ref().map(|p| (p.0.clone(), commits)).map_err(Clone::clone));
    let submitted = gate.submitted().map(str::to_string);
    // the gate, the choice, the limits and the slot are judged anew with the write that takes them
    let (found, started) = store(app, move |tx| {
        let (gate, agent) = match reviews::still_due(tx, &wanted, now())? {
            Found::Ready(gate, agent) => (gate, agent),
            other => return Ok((other, None)),
        };
        match here {
            Err(why) => Ok((reviews::unavailable(tx, &gate, "place", &why, now())?, None)),
            // its agent chosen or changed anew, its commit another by now: the next look starts from that
            Ok((here, commits)) if (&here.id, &here.line, &here.host) != (&agent.id, &agent.line, &agent.host)
                || gate.submitted() != submitted.as_deref() || !gate.held_by(commits.as_ref()) => Ok((Found::Nothing, None)),
            Ok((_, commits)) => {
                let like = Run::of(&agent, None, folder, gate.task.project.clone(), None);
                Ok((Found::Told, Some(reviews::start(tx, &gate, &agent, like, commits.as_ref(), now())?)))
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

/// The design as git has it; none: no commit holds it whole.
async fn committed(app: &Shared, gate: &Due) -> Result<Option<Committed>, String> {
    let (key, project, session) = (gate.task.key.clone(), gate.task.project.clone(), gate.task.session.clone());
    let queued = store(app, move |tx| Ok(integration_queue::entry_of(tx, &key)?.map(|e| e.commit))).await?;
    let tree: Option<PathBuf> = session.and_then(|key| {
        let layout = app.layout.read();
        crate::integrate::notices::tree_dir(crate::page::marks::find_item(&layout, &key)?)
    });
    let (a, scope, submitted) = (app.clone(), gate.scope().to_vec(), gate.submitted().map(str::to_string));
    off(move || surfaces::design_of(&a.tasks, &project, &scope, queued.as_deref(), tree.as_deref(), submitted.as_deref())).await
        .map_err(|why| format!("its commits could not be read: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatcher::{runs::{self, How, Phase, Started}, start::{did_not_start, StartMiss}};
    use crate::tasks::{ops::{self, NewTask}, store::HUMAN};

    /// Its agent may still take its prompt: it is ended before another look starts, and its card asks nobody.
    #[tokio::test]
    async fn ac251_a_review_whose_start_is_missed_is_ended() {
        let (_root, app) = crate::testutil::app_with_tasks("review-miss");
        let (card, run) = store(&app, |tx| {
            let card = ops::create(tx, HUMAN, NewTask { title: "Review the design for API-1".into(), ..NewTask::default() }, now())?;
            ops::move_to(tx, HUMAN, &card.id, "IN PROGRESS", now())?;
            let like = Run { state: Phase::Typed, prompt: Some("x".into()), project: card.project.clone(), ..Run::default() };
            let run = runs::add(tx, &like, std::slice::from_ref(&card.key), Started::of(How::Review), now())?;
            Ok((card.id, runs::by_id(tx, &run)?))
        }).await.unwrap();
        did_not_start(&app, &run, None, StartMiss::Other("the prompt was not taken in 30 s")).await;
        let (card, run) = store(&app, move |tx| Ok((ops::get(tx, &card)?, runs::by_id(tx, &run.id)?))).await.unwrap();
        assert_eq!((card.status.as_str(), card.archived_at.is_some(), run.state), ("FAILED", true, Phase::Ending));
    }
}
