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

/// This build's helper copied to the host, the agents' link of the older one up meanwhile; whether it was.
async fn update(app: &Shared, host: &str, recipe: &[String], older: &mut Running) -> bool {
    set(app, host, "updating", &format!("updating the helper on {host}…"));
    // in the host's turn: no removal of the helper runs beside its copy
    let copied = app.helper_turns.hold(host, deployment::replace(app, host, recipe, true));
    let copied = link::telling(copied, &mut older.stdin).await;
    match &copied {
        Ok(()) => tracing::info!(event = "agent.updated", host, to = crate::agent::AGENT_ID),
        Err(e) => tracing::warn!(event = "agent.update_failed", host, why = e),
    }
    tunnel::update_ended(app, host, copied.as_ref().err());
    copied.is_ok()
}

pub(super) async fn keep(app: Shared, host: String) {
    let mut backoff = 1u64;
    loop {
        let files = || super::files_state(&app, &host).as_deref() == Some("enabled");
        let Some(recipe) = super::recipe_of(&app, &host).filter(|_| files() || link::wanted(&app, &host)) else { break };
        set(&app, &host, "connecting", &format!("connecting to {host}…"));
        let to = link::link_for(&app, &host, &recipe).await;
        let closed = match tunnel::connect(&app, &host, &recipe, to.as_ref(), files()).await {
            Err(e) => {
                tracing::warn!(event = "agent.failed", host, why = e);
                e
            }
            Ok(mut run) => {
                link::heard(&app, &host, run.said.as_ref());
                if run.agent_id.is_empty() {
                    unlink(&app, &host);
                    set(&app, &host, "missing", "Agent missing");
                    return;
                }
                let current = tunnel::current(&run.agent_id);
                let mut retry = None;
                if current {
                    set(&app, &host, "up", "");
                    agents::link_up(&app, &host);
                } else {
                    if deployment::updatable(&app, &host) && update(&app, &host, &recipe, &mut run).await {
                        let _ = run.child.kill().await;
                        unlink(&app, &host);
                        continue;
                    }
                    set(&app, &host, "outdated", "Agent update available");
                    retry = tunnel::update_failure(&app, &host).map(|(left, _)| left);
                }
                let retry = retry.into_iter().chain(tunnel::refused_retry(&app, &host)).min();
                if !current && run.said != Some(link::Said::Up) {
                    // nothing uses it: refused, or its link is of another protocol (runlink.rs `UP`)
                    let _ = run.child.kill().await;
                    drop(run);
                    unlink(&app, &host);
                    let Some(retry) = retry else { return };
                    tokio::time::sleep(retry).await;
                    continue;
                }
                backoff = 1;
                // -R refused, or an update that failed: this connection (only this ssh) ends when that is tried
                // again, so a fixed sshd brings agents back without waiting for Files' connection to break
                let again = link::closed_or_retry(run.child.wait(), retry, &mut run.stdin).await;
                if again {
                    tracing::info!(event = "agent.link_retry", host);
                    let _ = run.child.kill().await;
                }
                crate::remote::unregister(&app, &host, run.registered);
                unlink(&app, &host);
                if again {
                    continue;
                }
                format!("{host}: connection closed")
            }
        };
        set(&app, &host, "down", &closed);
        tokio::time::sleep(Duration::from_secs(backoff)).await;
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
    app.tunnels.0.lock().remove(&host);
    crate::remote::register(&app, &host, None);
    app.links.stop(&app, &host);
}
