// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-253: a change of the Supervisor's settings stands once among the decisions taken without the owner (AC-240),
//! whichever round proposes it, in whatever words.

use rusqlite::Transaction;
use serde_json::json;

use crate::{supervisor::{DAY, settings::RuleSettings, signals, taken}, tasks::ops::rows};

use super::{Change, Proposal, Submitted, rule, set, submitted};

/// What a change comes to, however it is written: what it asks for, and the check's settings after it but a mute's
/// words and hour. Two that share one are the same to the owner.
type Effect = [String; 2];

fn effect(change: &Proposal, next: &Option<RuleSettings>) -> Result<Effect, String> {
    let mut asked = serde_json::to_value(&change.action).map_err(|e| e.to_string())?;
    if let Some(action) = asked.as_object_mut() { action.retain(|field, _| !["what", "reason", "until"].contains(&field.as_str())); }
    if let Change::Mute { until, .. } = &change.action { asked["day"] = json!(until / DAY); }
    let sets = !matches!(change.action, Change::OwnerReview { .. } | Change::Engine { .. });
    let mute = next.as_ref().and_then(|config| config.mute.as_ref()).map(|mute| (mute.mode, mute.until / DAY));
    let after = set(rule(&change.detector)?, next);
    Ok([format!("{} {asked}", change.detector), if sets { format!("{} {}", change.detector, signals::encode(&(after.mode, after.window_days, after.threshold, &after.allocation, mute))?) } else { String::new() }])
}

fn same(a: &Effect, b: &Effect) -> bool { a[0] == b[0] || !a[1].is_empty() && a[1] == b[1] }

/// The changes listed among the decisions taken that the owner chose nothing on, newest first; one that cannot be read,
/// as of a check that is gone, is the same as none, so it stops neither a start nor a proposal.
fn undecided(tx: &Transaction, project: &str) -> Result<Vec<(Submitted, Effect)>, String> {
    let listed = rows(tx, "SELECT c.id, c.class, NULL, c.proposal, c.next FROM supervisor_taken k JOIN supervisor_config_changes c ON c.id = CAST(k.source AS INTEGER)
        WHERE k.project = ?1 AND k.kind = 'change' AND k.chosen_at IS NULL ORDER BY c.id DESC", [project],
        |r| Ok((submitted(r)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)))?;
    Ok(listed.into_iter().filter_map(|(listed, change, next)| {
        let (change, next) = (serde_json::from_str(&change).ok()?, serde_json::from_str(&next).ok()?);
        Some((listed, effect(&change, &next).ok()?))
    }).collect())
}

/// The same change listed already: two never stand there.
pub(super) fn same_as(tx: &Transaction, project: &str, change: &Proposal, next: &Option<RuleSettings>) -> Result<Option<Submitted>, String> {
    let wanted = effect(change, next)?;
    Ok(undecided(tx, project)?.into_iter().find(|(_, listed)| same(listed, &wanted)).map(|(listed, _)| listed))
}

/// Of the undecided changes an older terminum asked about more than once, the newest alone stays listed.
pub(in crate::supervisor) fn once(tx: &Transaction, project: &str) -> Result<(), String> {
    let mut seen: Vec<Effect> = Vec::new();
    for (listed, effect) in undecided(tx, project)? {
        if seen.iter().any(|newer| same(newer, &effect)) { taken::replaced(tx, project, taken::Kind::Change, &listed.change.to_string())?; }
        else { seen.push(effect); }
    }
    Ok(())
}
