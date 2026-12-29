// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Keeps a host's helper connected while its files or its agents are enabled and its control client is up
//! (AC-82, AC-99), and decides what a helper of another build may do (AC-84): updated where automatic updates
//! are on, else its agents' link is kept when it speaks this link's protocol; Files needs this build's.

use std::time::{Duration, Instant};

use super::{agents, deployment, link, tunnel};
use crate::app::Shared;
use tunnel::set;

const BACKOFF_MAX: u64 = 30;
/// A failed update is tried again after this long (AC-84 failure).
const UPDATE_RETRY: Duration = Duration::from_secs(600);

/// The agents' link ends; `why` is their state until it is asked for again.
fn unlink(app: &Shared, host: &str, why: &str) {
    app.links.stop(app, host);
    link::set_agents(app, host, why, false);
}

pub(super) async fn keep(app: Shared, host: String) {
    let mut backoff = 1u64;
    // an automatic update that failed: when, and the note shown until it is tried again
    let mut failed: Option<(Instant, String)> = None;
    loop {
        let enabled = super::files_state(&app, &host).as_deref() == Some("enabled") || link::wanted(&app, &host);
        let Some(recipe) = super::recipe_of(&app, &host).filter(|_| enabled) else { break };
        set(&app, &host, "connecting", &format!("connecting to {host}…"));
        let to = link::link_for(&app, &host, &recipe).await;
        let files = super::files_state(&app, &host).as_deref() == Some("enabled");
        let got = tunnel::connect(&app, &host, &recipe, to.as_ref(), files).await;
        if let Ok(run) = &got {
            link::heard(&app, &host, run.said.as_ref());
        }
        let automatic = deployment::automatic(&app);
        failed = failed.filter(|(at, _)| automatic && at.elapsed() < UPDATE_RETRY);
        let left = failed.as_ref().map(|(at, _)| UPDATE_RETRY.saturating_sub(at.elapsed()));
        let wait = match got {
            Ok(mut run) if run.agent_id.is_empty() => {
                let _ = run.child.kill().await;
                if to.is_some() {
                    unlink(&app, &host, "waits for Install agent");
                }
                set(&app, &host, "missing", "Agent missing");
                return;
            }
            Ok(mut run) if !run.current() && automatic && failed.is_none() && deployment::attached(&app, &host).is_ok() => {
                let _ = run.child.kill().await;
                if to.is_some() {
                    unlink(&app, &host, "");
                }
                set(&app, &host, "updating", &format!("updating the helper on {host}…"));
                // in the host's turn: no removal of the helper runs beside its copy
                match app.helper_turns.hold(&host, deployment::replace(&app, &host, &recipe, true)).await {
                    Ok(()) => {
                        tracing::info!(event = "agent.updated", host, to = crate::agent::AGENT_ID);
                        tunnel::mark_updated(&app, &host);
                    }
                    Err(e) => {
                        tracing::warn!(event = "agent.update_failed", host, why = e);
                        failed = Some((Instant::now(), format!("Could not update the helper on {host}: {e}")));
                    }
                }
                Duration::ZERO
            }
            Ok(mut run) if !run.current() && !link::served(&app, &host, to.is_some(), run.said.as_ref()) => {
                let _ = run.child.kill().await;
                if to.is_some() {
                    unlink(&app, &host, "waits for Update agent");
                }
                let Some((_, why)) = &failed else {
                    set(&app, &host, "outdated", "Agent update available");
                    return;
                };
                set(&app, &host, "down", why);
                left.unwrap_or_default()
            }
            Ok(mut run) => {
                if run.current() {
                    set(&app, &host, "up", "");
                    agents::link_up(&app, &host);
                } else {
                    tracing::info!(event = "agent.older_kept", host, helper = run.agent_id);
                    let (state, note) = failed.as_ref().map_or(("outdated", "Agent update available"), |(_, why)| ("down", why.as_str()));
                    set(&app, &host, state, note);
                }
                backoff = 1;
                // -R refused, or an update that failed: this connection (only this ssh) ends when that is tried
                // again, so a fixed sshd brings agents back without waiting for Files' connection to break
                let retry = [tunnel::refused_retry(&app, &host), left].into_iter().flatten().min();
                let again = link::closed_or_retry(run.child.wait(), retry, &mut run.stdin).await;
                if again {
                    tracing::info!(event = "agent.link_retry", host);
                    let _ = run.child.kill().await;
                }
                crate::remote::unregister(&app, &host, run.registered);
                if to.is_some() && app.links.path(&host).is_some() {
                    unlink(&app, &host, "");
                }
                if again {
                    Duration::ZERO
                } else {
                    set(&app, &host, "down", &format!("{host}: connection closed"));
                    Duration::from_secs(backoff)
                }
            }
            Err(e) => {
                tracing::warn!(event = "agent.failed", host, why = e);
                set(&app, &host, "down", &e);
                Duration::from_secs(backoff)
            }
        };
        tokio::time::sleep(wait).await;
        backoff = (backoff * 2).min(BACKOFF_MAX);
    }
    app.tunnels.0.lock().remove(&host);
    crate::remote::register(&app, &host, None);
    app.links.stop(&app, &host);
}
