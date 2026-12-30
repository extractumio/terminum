// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The integration queue's engine (`terminum-integration.md`): batches built, checked and published by terminumd,
//! one batch in work on the machine at a time and one published batch's After or Cleanup beside it, a step each beat
//! off the async workers.

pub mod agent;
pub mod batch;
pub mod column;
mod copied;
mod early;
pub mod engine;
pub mod git;
pub(crate) mod held;
pub mod keys;
pub mod notices;
mod retry_notes;
pub mod runner;
mod red_recheck;
pub(crate) mod red_target;
pub mod stages;
pub mod store;
pub mod tail;
mod trees;

#[cfg(test)]
mod retry_live_tests;

use std::time::Duration;

use crate::app::Shared;
use crate::tmux::server::Link;

/// How often the engine looks; a test gives it a beat of its own (`TM_TEST_INTEGRATION_BEAT`, seconds).
const BEAT: Duration = Duration::from_secs(10);
/// How many beats between two walks over the trees in work (AC-192).
const WALK_EVERY: u32 = 6;

/// The engine's loop: a step each beat; a failed step is said and the next beat tries again.
pub async fn run(app: Shared) {
    if app.cfg.agent {
        return;
    }
    let Link::Local { tmux, socket, conf } = &app.tmux.local.link else { return };
    let runner = std::sync::Arc::new(runner::Tmux { tmux: tmux.clone(), socket: socket.clone(), conf: conf.clone() });
    // notices from the first look on reach sessions; older ones stand as comments (AC-192)
    let mut last: Option<i64> = None;
    let mut beat = 0u32;
    let every = crate::dispatcher::of_test("TM_TEST_INTEGRATION_BEAT").map_or(BEAT, |s| Duration::from_secs(s as u64));
    loop {
        let (store, r) = (app.tasks.clone(), runner.clone());
        match tokio::task::spawn_blocking(move || engine::step(&store, r.as_ref(), &crate::config::tm_home(), crate::tasks::ops::now())).await {
            Ok(Err(e)) => tracing::warn!(event = "integration.step", error = %e),
            Err(e) => tracing::error!(event = "integration.panic", error = %e),
            Ok(Ok(())) => {}
        }
        start_agents(&app).await;
        if beat.is_multiple_of(WALK_EVERY) {
            walk(&app).await;
        }
        beat = beat.wrapping_add(1);
        deliver(&app, &mut last).await;
        crate::page::projects::broadcast(&app);
        tokio::time::sleep(every).await;
    }
}

/// Each red batch's integration agent started on its task, with its budget (AC-194); a press refused leaves the
/// batch to a human, saying why.
async fn start_agents(app: &Shared) {
    use crate::tasks::api::store;
    let Ok(true) = crate::tasks::api::snapshot(app, |tx| Ok(!agent::wanted(tx)?.is_empty())).await else { return };
    let Ok(wanted) = store(app, |tx| agent::take_wanted(tx, crate::tasks::ops::now())).await else { return };
    for (batch, id, who) in wanted {
        if let Err(why) = crate::dispatcher::press_integration(app, &id, &who).await {
            let _ = store(app, move |tx| {
                let b = store::by_id(tx, batch)?;
                store::wait_for_human(tx, &b, &format!("Batch {}'s integration agent did not start: {why}", b.number), crate::tasks::ops::now())
            }).await;
        }
    }
}

/// The queue's new notices handed to their tasks' sessions (AC-192): a task returned to a run of Dispatcher's gets the
/// gate's fixed words while its agent idles; every other notice waits for its session's next hook. A session that
/// never takes one leaves it standing as its comment. Until where to start is read, nothing goes: no old notice is
/// ever typed again.
async fn deliver(app: &Shared, last: &mut Option<i64>) {
    let Some(after) = *last else {
        *last = crate::tasks::api::snapshot(app, notices::last).await.ok();
        return;
    };
    let Ok((new, read)) = crate::tasks::api::snapshot(app, move |tx| notices::since(tx, after)).await else { return };
    *last = Some(read);
    for n in new {
        if let Some(words) = notices::gate_words(&n) && crate::dispatcher::tell_task_run(app, &n.task, words).await {
            continue;
        }
        if let Some(key) = &n.session && crate::tasks::tell::push(app, key, &n.id, notices::hook_line(&n)) {
            tracing::info!(event = "integration.notice", task = %n.id, "the oldest line waiting for its session went: at most 20 wait");
        }
    }
}

/// The trees of tasks with a session, newest first, those in work compared: the folder its agent works in, as its hooks
/// said, else its session's, on this Mac; with every session's folder, which names a tree with no task; compared off
/// the async workers.
async fn walk(app: &Shared) {
    let Ok(tasks) = crate::tasks::api::snapshot(app, |tx| crate::tasks::ops::rows(tx, "SELECT t.id, t.slug, t.project, t.session_key, t.status = 'IN PROGRESS' FROM tasks t
        WHERE (EXISTS (SELECT 1 FROM project_integration i WHERE i.project = t.project AND i.is_on)
          OR EXISTS (SELECT 1 FROM project_supervisor p WHERE p.project = t.project AND p.enabled))
          AND t.status != 'DONE' AND t.session_key IS NOT NULL AND t.archived_at IS NULL
        ORDER BY t.updated_at DESC", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, bool>(4)?)))).await else { return };
    let (trees, sessions): (Vec<notices::Tree>, Vec<_>) = {
        let layout = app.layout.read();
        let trees = tasks.into_iter().filter_map(|(task, id, project, key, working)| {
            let dir = notices::tree_dir(crate::page::marks::find_item(&layout, &key)?)?;
            Some(notices::Tree { task, id, project, dir, session: key, working })
        }).collect();
        // every session's folders on this Mac, to name a tree with no task by the session in it
        let groups = layout.as_array().map_or(&[][..], |a| a.as_slice());
        let sessions = groups.iter().flat_map(|g| {
            let name = g["label"].as_str().unwrap_or_default().to_string();
            g["items"].as_array().into_iter().flatten().filter_map(move |it| Some((notices::tree_dir(it)?, name.clone())))
        }).collect();
        (trees, sessions)
    };
    let store = app.tasks.clone();
    match tokio::task::spawn_blocking(move || {
        let at = crate::tasks::ops::now();
        if let Err(error) = crate::supervisor::surfaces::observe_trees(&store, &trees, at) {
            tracing::warn!(event = "supervisor.design_walk", %error);
        }
        notices::walk(&store, &crate::config::tm_home(), &trees, &sessions, at)
    }).await {
        Ok(Err(e)) => tracing::warn!(event = "integration.walk", error = %e),
        Err(e) => tracing::error!(event = "integration.panic", error = %e),
        Ok(Ok(())) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[tokio::test]
    async fn ac186_an_idle_beat_refreshes_the_board_while_a_board_edit_holds_the_writer() {
        let (_root, app) = crate::testutil::app_with_tasks("idle-integration");
        let (_, mut page) = app.pages.add(Default::default(), String::new(), app.recorder.clone()).unwrap();
        let store = app.tasks.clone();
        let (ready, locked) = tokio::sync::oneshot::channel();
        let (release, hold) = mpsc::channel::<()>();
        let writer = tokio::task::spawn_blocking(move || store.with(|_| {
            ready.send(()).unwrap();
            let _ = hold.recv();
            Ok(())
        }));
        locked.await.unwrap();

        let beat = async {
            tokio::select! {
                _ = run(app.clone()) => panic!("integration loop exited before its first board refresh"),
                frame = page.recv() => {
                    let frame: serde_json::Value = serde_json::from_str(&frame.unwrap()).unwrap();
                    assert_eq!(frame["t"], "projects");
                }
            }
            // Later beats read the events since their cursor, including while an edit is open.
            let mut last = Some(0);
            deliver(&app, &mut last).await;
        };
        let refreshed = tokio::time::timeout(Duration::from_secs(5), beat).await;
        drop(release);
        writer.await.unwrap().unwrap();
        refreshed.expect("the idle integration loop waited for the board writer");
    }
}
