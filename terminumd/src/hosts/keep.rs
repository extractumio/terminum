// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Keeps a host's helper connected while its files or its agents are enabled and its control client is up
//! (AC-82, AC-99), and decides what a helper of another build may do (AC-84): updated where automatic updates
//! are on, else kept for its agents' link alone while that is up; Files needs this build's.

use std::time::Duration;

use super::{agents, deployment, link, tunnel};
use crate::app::Shared;
use tunnel::{Running, set};

const BACKOFF_MAX: u64 = 30;

/// The agents' link of a connection that ends, if it has one; a refusal's reason and back-off stay.
fn unlink(app: &Shared, host: &str) {
    if app.links.path(host).is_some() {
        app.links.stop(app, host);
        link::set_agents(app, host, "", false);
    }
}

/// What follows a connection that was served or ended.
enum Next {
    /// asked anew at once
    Again,
    /// its ssh ended by itself
    Closed,
    /// nothing to wait for: an attach, the settings (`deployment::due`) or the user starts it anew
    End,
}

pub(super) async fn keep(app: Shared, host: String) {
    let mut backoff = 1u64;
    loop {
        let files = || super::files_state(&app, &host).as_deref() == Some("enabled");
        let Some(recipe) = super::recipe_of(&app, &host).filter(|_| files() || link::wanted(&app, &host)) else { break };
        set(&app, &host, "connecting", &format!("connecting to {host}…"));
        let to = link::link_for(&app, &host, &recipe).await;
        let run = match tunnel::connect(&app, &host, &recipe, to.as_ref(), files()).await {
            Ok(run) => run,
            Err(e) => {
                tracing::warn!(event = "agent.failed", host, why = e);
                set(&app, &host, "down", &e);
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(BACKOFF_MAX);
                continue;
            }
        };
        backoff = 1;
        link::heard(&app, &host, run.said.as_ref());
        let next = if run.agent_id.is_empty() {
            unlink(&app, &host);
            set(&app, &host, "missing", "Agent missing");
            Next::End
        } else if tunnel::current(&run.agent_id) {
            serve(&app, &host, run).await
        } else {
            older(&app, &host, &recipe, run).await
        };
        match next {
            Next::Again => {}
            Next::Closed => {
                set(&app, &host, "down", &format!("{host}: connection closed"));
                tokio::time::sleep(Duration::from_secs(backoff)).await;
            }
            Next::End => return,
        }
    }
    app.tunnels.0.lock().remove(&host);
    crate::remote::register(&app, &host, None);
    app.links.stop(&app, &host);
}

/// This build's helper, until its ssh ends.
async fn serve(app: &Shared, host: &str, mut run: Running) -> Next {
    set(app, host, "up", "");
    agents::link_up(app, host);
    // -R refused: this connection (only this ssh) ends at the retry time, so a fixed
    // sshd brings agents back without waiting for Files' connection to break
    let again = link::closed_or_retry(run.child.wait(), tunnel::refused_retry(app, host), &mut run.stdin).await;
    if again {
        tracing::info!(event = "agent.link_retry", host);
        let _ = run.child.kill().await;
    }
    crate::remote::unregister(app, host, run.registered);
    unlink(app, host);
    if again { Next::Again } else { Next::Closed }
}

/// A helper of another build (AC-84): its agents' link stays while it is up, also beside an update;
/// one with no link up carries nothing and ends before the update.
async fn older(app: &Shared, host: &str, recipe: &[String], mut run: Running) -> Next {
    while run.said == Some(link::Said::Up) {
        if deployment::updatable(app, host) && update(app, host, recipe, Some(&mut run)).await {
            let _ = run.child.kill().await;
            unlink(app, host);
            return Next::Again;
        }
        tracing::info!(event = "agent.older_kept", host, helper = run.agent_id);
        set(app, host, "outdated", "Agent update available");
        let closed = async {
            tokio::select! {
                _ = run.child.wait() => true,
                () = deployment::until_updatable(app, host) => false,
            }
        };
        if link::telling(closed, &mut run.stdin).await {
            unlink(app, host);
            return Next::Closed;
        }
    }
    let _ = run.child.kill().await;
    drop(run);
    unlink(app, host);
    if deployment::updatable(app, host) && update(app, host, recipe, None).await {
        return Next::Again;
    }
    set(app, host, "outdated", "Agent update available");
    let failed = tunnel::update_failure(app, host).map(|(left, _)| left);
    let Some(retry) = failed.into_iter().chain(tunnel::refused_retry(app, host)).min() else { return Next::End };
    tokio::select! {
        () = tokio::time::sleep(retry) => {}
        () = deployment::until_updatable(app, host) => {}
    }
    Next::Again
}

/// This build's helper copied to the host, beside the `older` one's agents' link; whether it was.
async fn update(app: &Shared, host: &str, recipe: &[String], older: Option<&mut Running>) -> bool {
    set(app, host, "updating", &format!("updating the helper on {host}…"));
    // in the host's turn: no removal of the helper runs beside its copy
    let copy = app.helper_turns.hold(host, deployment::replace(app, host, recipe, true));
    tokio::pin!(copy);
    let mut copied = None;
    if let Some(run) = older {
        let first = async {
            tokio::select! {
                done = &mut copy => Some(done),
                _ = run.child.wait() => None,
            }
        };
        copied = link::telling(first, &mut run.stdin).await;
        if copied.is_none() {
            unlink(app, host);   // its ssh ended: nobody is told that link is up
        }
    }
    let copied = match copied {
        Some(done) => done,
        None => copy.await,
    };
    match &copied {
        Ok(()) => tracing::info!(event = "agent.updated", host, to = crate::agent::AGENT_ID),
        Err(e) => tracing::warn!(event = "agent.update_failed", host, why = e),
    }
    if copied.is_ok() || deployment::automatic(app) {
        tunnel::update_ended(app, host, copied.as_ref().err());   // turned off meanwhile: not a failure to wait after
    }
    copied.is_ok()
}
