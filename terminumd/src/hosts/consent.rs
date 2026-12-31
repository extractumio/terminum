// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A host's Files set up or turned off (AC-83): the enable requested by --files or
//! at the user's Enable, and the user's No thanks and Remove, which it never undoes. An enable or a removal
//! runs for seconds to minutes over ssh, in the host's turn at its helper (turns.rs); a later
//! decision (another page, `terminum hosts`) wins, and a later Enable joins the one running.
//! Each long one records its result only while it is still the host's last decision, judged
//! under settings.json's write lock, where No thanks and Remove record theirs too. A host is
//! "enabling" exactly while its Enable runs, so every end of an enable leaves it.

use std::collections::HashMap;

use parking_lot::Mutex;
use serde_json::{Map, Value};
use tokio::sync::watch;

use crate::app::Shared;

/// Said by an enable a later No thanks or Remove overtook.
const OVERTAKEN: &str = "No thanks or Remove came for this host meanwhile; nothing was recorded";

/// The Files operation a host's last decision started, while it runs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Decision {
    Enable,
    Remove,
}

/// Said to an Enable that joined one that ended without a result.
const STOPPED: &str = "the setup running was stopped; try again";

/// An enable's result once it ended, for the Enables that joined it.
type Outcome = Option<Result<(), String>>;

/// What an Enable does.
enum Start {
    /// runs, with its ticket and where its result goes
    Run(u64, watch::Sender<Outcome>),
    /// keeps the enable running going and takes its result
    Join(watch::Receiver<Outcome>),
    /// refused while a removal runs or waits: the user asked for the helper to go
    Refused,
}

/// A host's last decision.
struct Last {
    ticket: u64,
    /// an Enable's: where its result comes; none: a removal
    result: Option<watch::Receiver<Outcome>>,
}

impl Last {
    fn decision(&self) -> Decision {
        if self.result.is_some() { Decision::Enable } else { Decision::Remove }
    }
}

#[derive(Default)]
struct Table {
    issued: u64,
    last: HashMap<String, Last>,
}

impl Table {
    fn issue(&mut self, host: &str, result: Option<watch::Receiver<Outcome>>) -> u64 {
        self.issued += 1;
        self.last.insert(host.to_string(), Last { ticket: self.issued, result });
        self.issued
    }
}

/// The decisions running, by host: an operation's end takes only its own.
#[derive(Default)]
pub struct Decisions(Mutex<Table>);

impl Decisions {
    fn enable(&self, host: &str) -> Start {
        let mut t = self.0.lock();
        match t.last.get(host).map(|l| &l.result) {
            Some(None) => Start::Refused,
            Some(Some(result)) => Start::Join(result.clone()),
            None => {
                let (to, result) = watch::channel(None);
                Start::Run(t.issue(host, Some(result)), to)
            }
        }
    }

    fn remove(&self, host: &str) -> u64 {
        self.0.lock().issue(host, None)
    }

    pub(super) fn is(&self, host: &str, d: Decision) -> bool {
        self.0.lock().last.get(host).is_some_and(|l| l.decision() == d)
    }

    /// The operation of `ticket` ended: its decision goes, unless a later one replaced it;
    /// whether it was still the last.
    fn done(&self, host: &str, ticket: u64) -> bool {
        let mut t = self.0.lock();
        let last = t.last.get(host).is_some_and(|l| l.ticket == ticket);
        if last {
            t.last.remove(host);
        }
        last
    }

    /// No thanks, the host removed: whatever runs
    /// stops at its next step.
    pub(super) fn withdraw(&self, host: &str) {
        self.0.lock().last.remove(host);
    }
}

/// `files` recorded as the host's last decision (No thanks); whether Files was enabled.
fn record(decisions: &Decisions, h: &mut Map<String, Value>, host: &str, files: Option<&str>) -> bool {
    let Some(r) = h.get_mut(host) else { return false };
    decisions.withdraw(host);
    super::deployment::bind(r);
    std::mem::replace(&mut r["files"], files.map_or(Value::Null, Value::from)) == "enabled"
}

/// Records `files` for `host` (No thanks); whether Files was enabled.
pub fn decline(app: &Shared, host: &str, target: Option<&str>) -> Result<bool, String> {
    let recipe = super::deployment::pin(app, host, target)?;
    let mut was = Err(super::agents::CHANGED.to_string());
    super::save(app, |h| {
        if h.get(host).is_some_and(|r| r["ssh"] == Value::from(recipe.as_slice())) {
            was = Ok(record(&app.hosts.decisions, h, host, Some("declined")));
        }
    })?;
    was
}

/// An enable's steps that reach the host or settings.json, over the recipe read at its start.
trait Steps {
    /// The host's platform, or why it has no helper.
    async fn probe(&self) -> Result<&'static str, String>;
    /// This build's helper for `platform` copied.
    async fn copy(&self, platform: &'static str) -> Result<(), String>;
    /// A trial connection through the forward, answered by this build's helper.
    async fn trial(&self) -> Result<(), String>;
    fn save(&self, f: &mut dyn FnMut(&mut Map<String, Value>)) -> Result<(), String>;
    /// The helper copied for nothing taken off the host again, unless Files or agents use it.
    async fn discard(&self);
    fn recipe(&self) -> &[String];
}

/// Enable (AC-83) after the user's click or tick: "files": "enabled" and the helper's build
/// recorded only while Enable is still the last decision and the recipe the one it started with;
/// a step after a later No thanks or Remove is not taken, the first neither when one came while
/// the enable waited for its turn. An enable that fails after its copy leaves no helper behind.
async fn enable_with(steps: &impl Steps, decisions: &Decisions, host: &str) -> Result<(), String> {
    let still = || if decisions.is(host, Decision::Enable) { Ok(()) } else { Err(OVERTAKEN.to_string()) };
    still()?;
    let platform = steps.probe().await?;
    still()?;
    steps.copy(platform).await?;
    let recorded = async {
        still()?;
        steps.trial().await?;
        still()?;
        let mut result = Err(format!("{host} changed while it was set up"));
        steps.save(&mut |h| {
            if let Some(r) = h.get_mut(host).filter(|r| r["ssh"] == Value::from(steps.recipe())) {
                result = still().map(|()| {
                    super::deployment::installed(r);
                    r["files"] = Value::from("enabled");
                });
            }
        })?;
        result
    }.await;
    if recorded.is_err() {
        steps.discard().await;
    }
    recorded
}

/// The result of the enable running, for an Enable that joined it.
async fn joined(mut result: watch::Receiver<Outcome>) -> Result<(), String> {
    match result.wait_for(Option::is_some).await {
        Ok(got) => got.clone().unwrap_or_else(|| Err(STOPPED.into())),
        Err(_) => Err(STOPPED.into()),
    }
}

/// Enable (AC-83), in the host's turn at its helper: the platform, the copy, a first connection;
/// then "files": "enabled", unless a later decision came, and its agents by themselves (AC-99).
/// An Enable while one runs joins it and gets its result. It runs to its end whoever asked goes.
pub async fn enable(app: &Shared, host: &str, requested_at_add: bool, target: Option<&str>) -> Result<(), String> {
    if app.tmux.host(host).is_some_and(|s| matches!(*s.status.lock(), crate::tmux::server::Status::Off)) {
        return Err(format!("Could not enable {host}: it is off; turn it on first"));
    }
    let recipe = super::deployment::pin(app, host, target)?;
    let (app, host) = (app.clone(), host.to_string());
    super::to_its_end(async move { enable_now(&app, &host, recipe, requested_at_add).await }).await
}

async fn enable_now(app: &Shared, host: &str, recipe: Vec<String>, requested_at_add: bool) -> Result<(), String> {
    if requested_at_add && super::files_state(app, host).as_deref() != Some("wanted") {
        return Err(OVERTAKEN.into());
    }
    let decisions = &app.hosts.decisions;
    let (ticket, to) = match decisions.enable(host) {
        Start::Run(ticket, to) => (ticket, to),
        // the setup by itself and a click together, or a click again: one runs
        Start::Join(result) => return joined(result).await,
        Start::Refused => return Err(format!("Could not enable {host}: its helper is being removed; try again when that ends")),
    };
    crate::lists::host_changed(app, host);
    let result = app.helper_turns.hold(host, async {
        if super::deployment::attached(app, host)? != recipe {
            return Err(super::agents::CHANGED.into());
        }
        enable_with(&Live { app, host, recipe }, decisions, host).await
    }).await.map_err(|e| format!("Could not enable {host}: {e}"));
    decisions.done(host, ticket);
    crate::lists::host_changed(app, host);
    if result.is_ok() {
        super::link::changed(app, host);
    }
    let _ = to.send(Some(result.clone()));
    result
}

/// The running terminumd's enable steps for `host`.
struct Live<'a> {
    app: &'a Shared,
    host: &'a str,
    recipe: Vec<String>,
}

impl Steps for Live<'_> {
    async fn probe(&self) -> Result<&'static str, String> {
        super::tunnel::probe(&self.recipe).await?.0
    }
    async fn copy(&self, platform: &'static str) -> Result<(), String> {
        if super::deployment::attached(self.app, self.host)? != self.recipe {
            return Err(super::agents::CHANGED.into());
        }
        super::tunnel::copy(&self.recipe, platform, super::deployment::CopyMode::Install).await
    }
    async fn trial(&self) -> Result<(), String> {
        super::tunnel::trial(self.app, self.host, &self.recipe).await
    }
    fn save(&self, f: &mut dyn FnMut(&mut Map<String, Value>)) -> Result<(), String> {
        super::save(self.app, f)
    }
    async fn discard(&self) {
        let used = super::files_state(self.app, self.host).as_deref() == Some("enabled") || super::link::wanted(self.app, self.host);
        if !used && let Err(why) = super::tunnel::remove_helper(&self.recipe).await {
            tracing::warn!(event = "agent.discard_failed", host = self.host, why);
        }
    }
    fn recipe(&self) -> &[String] {
        &self.recipe
    }
}

/// "Remove helper from <host>" (AC-83), in the host's turn at its helper: while agents are on
/// they keep the helper and only Files goes; else no connection starts while it is removed. At
/// its end "files" is "declined", so nothing sets it up again by itself, unless a later decision
/// came; when it fails, Files stays enabled and connects again. It runs to its end whoever asked goes.
pub async fn remove(app: &Shared, host: &str, target: Option<&str>) -> Result<(), String> {
    let recipe = super::deployment::pin(app, host, target)?;
    let (app, host) = (app.clone(), host.to_string());
    super::to_its_end(async move { remove_now(&app, &host, recipe).await }).await
}

async fn remove_now(app: &Shared, host: &str, recipe: Vec<String>) -> Result<(), String> {
    let decisions = &app.hosts.decisions;
    let ticket = decisions.remove(host);
    let result = app.helper_turns.hold(host, async {
        // judged in its turn: no agents on or off runs beside it
        if super::recipe_of(app, host).as_ref() != Some(&recipe) {
            return Err(super::agents::CHANGED.into());
        }
        let kept = super::link::wanted(app, host);
        if !kept {
            super::tunnel::stop(app, host);
            super::tunnel::remove_helper(&recipe).await.map_err(|e| format!("Could not remove the helper from {host}: {e}"))?;
        }
        super::update(app, host, |r| {
            if r["ssh"] == Value::from(recipe.as_slice()) && decisions.done(host, ticket) {
                r["files"] = Value::from("declined");
            }
        })?;
        if kept {
            super::link::changed(app, host);
        }
        Ok(())
    }).await;
    // where the save's check never ran: a failure, the host's record gone
    decisions.done(host, ticket);
    if result.is_err() {
        super::tunnel::reconcile(app, host);
    }
    result
}

#[cfg(test)]
#[path = "consent_tests.rs"]
mod tests;
