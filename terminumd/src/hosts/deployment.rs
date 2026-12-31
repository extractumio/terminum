// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-83, AC-84. Permission belongs to the SSH recipe. An installed agent may
//! change build independently of the user's Files and coding progress choices.

use std::time::Duration;

use serde_json::{Value, json};

use super::{agents, link, tunnel};
use crate::app::Shared;

fn fingerprint(args: &impl serde::Serialize) -> String {
    crate::auth::crypto::sha256_hex(&serde_json::to_vec(args).expect("SSH arguments are JSON"))
}

/// A settings edit or a name reused for another destination must not carry
/// over either permission. Older records with no fingerprint keep their state.
pub fn check_target(rec: &mut Value) {
    if (rec["agentTarget"].is_string() || rec["files"] == "wanted") && rec["agentTarget"] != fingerprint(&rec["ssh"]) {
        reset(rec);
    }
}

pub(super) fn reset(rec: &mut Value) {
    if let Some(map) = rec.as_object_mut() {
        for key in ["agentTarget", "files", "agents", "helper"] {
            map.remove(key);
        }
    }
}

pub(super) fn bind(rec: &mut Value) {
    rec["agentTarget"] = json!(fingerprint(&rec["ssh"]));
}

pub(super) fn installed(rec: &mut Value) {
    bind(rec);
    rec["helper"] = json!(crate::agent::AGENT_ID);
}

pub(super) fn target(app: &Shared, host: &str) -> Option<String> {
    let server = app.tmux.host(host)?;
    let super::Link::Ssh { args, .. } = &server.link else { return None };
    Some(fingerprint(args))
}

/// Pin the exact destination approved by the page. Local CLI calls have no displayed target.
pub(super) fn pin(app: &Shared, host: &str, target: Option<&str>) -> Result<Vec<String>, String> {
    let recipe = super::recipe_of(app, host).ok_or_else(|| format!("{host} is not attached"))?;
    if target.is_some_and(|id| id != fingerprint(&recipe)) {
        return Err("The SSH destination changed. Open the host menu again.".into());
    }
    Ok(recipe)
}

/// Only the live, checked destination, never a pending replacement (AC-87).
pub(super) fn attached(app: &Shared, host: &str) -> Result<Vec<String>, String> {
    let Some(recipe) = super::recipe_of(app, host).filter(|_| app.tmux.host(host).is_some_and(|s| s.attached())) else {
        return Err(format!("{host} is not attached"));
    };
    if !app.looks.settings.read().hosts.get(host).is_some_and(|r| r["ssh"] == json!(recipe)) {
        return Err(agents::CHANGED.into());
    }
    Ok(recipe)
}

#[cfg(test)]
#[test]
fn ac83_a_decision_tracks_the_destination() {
    let mut unbound = json!({"ssh": ["devbox.example"], "files": "wanted"});
    check_target(&mut unbound);
    assert!(unbound["files"].is_null());
    for files in ["wanted", "enabled", "declined"] {
        let mut rec = json!({"ssh": ["devbox.example"], "files": files, "agents": "enabled", "helper": "dev"});
        bind(&mut rec);
        check_target(&mut rec);
        assert_eq!(rec["files"], files);
        rec["ssh"] = json!(["other.example"]);
        check_target(&mut rec);
        assert_eq!(rec, json!({"ssh": ["other.example"]}));
    }
}

/// The menu follows the live helper, including a helper shared with coding
/// agents alone. A stale record cannot prove the executable still exists.
pub fn shown(app: &Shared, host: &str) -> Value {
    let files = super::files_state(app, host);
    let managed = files.as_deref() == Some("enabled") || link::wanted(app, host);
    let state = tunnel::state(app, host);
    let status = match state.as_str() {
        "updating" | "enabling" => "busy",
        "failed" if files.as_deref() == Some("wanted") => "failed",
        _ if files.as_deref() == Some("wanted") => "busy",
        _ if managed => &state,
        _ if files.is_none() => "ask",
        _ => "absent",
    };
    let why = if status == "outdated" { Some(waits(app, host, files.as_deref() == Some("enabled") && !crate::remote::files_on(app, host))).filter(|w| !w.is_empty()) } else { tunnel::failed(app, host) };
    json!({"status": status, "target": target(app, host), "why": why})
}

/// Why an outdated helper is still there, and what is off until its update (AC-84).
fn waits(app: &Shared, host: &str, files: bool) -> String {
    let failed = update_error(app, host);
    let agents = link::agents_state(app, host) == link::WAITS;
    let off: Vec<&str> = [(files, "Files"), (agents, "coding agents' states, plans and order")].into_iter().filter_map(|(off, what)| off.then_some(what)).collect();
    let off = (!off.is_empty()).then(|| format!("Off until then: {}.", off.join("; ")));
    failed.into_iter().chain(off).collect::<Vec<_>>().join(" ")
}

pub(super) fn update_error(app: &Shared, host: &str) -> Option<String> {
    tunnel::update_failure(app, host).map(|(_, why)| format!("Could not update the helper on {host}: {}.", why.trim_end_matches('.')))
}

pub(super) fn automatic(app: &Shared) -> bool {
    app.looks.settings.read().auto_update_agents
}

/// Whether the host's helper, when it is of another build, is to be updated by itself now (AC-84).
pub(super) fn updatable(app: &Shared, host: &str) -> bool {
    automatic(app) && attached(app, host).is_ok() && tunnel::update_failure(app, host).is_none()
}

/// Until then: the setting turned on, the host attached, a failed update's wait over.
pub(super) async fn until_updatable(app: &Shared, host: &str) {
    while !updatable(app, host) {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// Whether a host whose connection ended for want of that is to be connected again.
pub(super) fn due(app: &Shared, host: &str) -> bool {
    tunnel::state(app, host) == "outdated" && updatable(app, host)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CopyMode {
    Automatic,
    Update,
    Restore,
    Install,
}

/// Called in the helper turn, after seeing another build or receiving
/// an explicit repair. Re-check the connection and permission after probing.
pub(super) async fn replace(app: &Shared, host: &str, recipe: &[String], mode: CopyMode) -> Result<(), String> {
    let check = || {
        if attached(app, host)? != recipe || !app.looks.settings.read().hosts.get(host).is_some_and(super::helper_used) {
            return Err(agents::CHANGED.to_string());
        }
        if mode == CopyMode::Automatic && !automatic(app) {
            return Err("Automatic agent updates are off".into());
        }
        Ok(())
    };
    check()?;
    let platform = tunnel::probe(recipe).await?.0?;
    check()?;
    tunnel::copy(recipe, platform, mode).await?;
    let mut saved = false;
    super::update(app, host, |r| {
        if r["ssh"] == json!(recipe) {
            installed(r);
            saved = true;
        }
    })?;
    if !saved {
        return Err(agents::CHANGED.into());
    }
    agents::after_update(app, host);
    Ok(())
}

pub(super) async fn manual(app: &Shared, host: &str, mode: CopyMode, target: Option<&str>) -> Result<(), String> {
    let recipe = pin(app, host, target)?;
    let (app, host) = (app.clone(), host.to_owned());
    super::to_its_end(async move {
        app.helper_turns.hold(&host, async {
            let state = tunnel::state(&app, &host);
            if (mode == CopyMode::Update && state != "outdated") || (mode == CopyMode::Restore && state != "missing") {
                return Err(tunnel::CHANGED.into());
            }
            let previous = tunnel::files_error(&app, &host).unwrap_or_default();
            tunnel::set(&app, &host, "updating", "");
            let result = replace(&app, &host, &recipe, mode).await;
            if result.is_ok() || result.as_ref().is_err_and(|e| e == tunnel::CHANGED) {
                // A different installation may have replaced the helper behind a live connection.
                link::changed(&app, &host);
            } else {
                // what its connection said meanwhile stays; one that ended is looked at again, by the settings of now
                if tunnel::state(&app, &host) == "updating" {
                    tunnel::set(&app, &host, &state, &previous);
                }
                tunnel::reconcile(&app, &host);
            }
            result
        }).await
    }).await
}
