// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What the collector keeps in memory between beats, so a quiet beat takes no write turn (AC-217, AC-219).

use std::collections::HashMap;

use parking_lot::Mutex;

use super::{Checked, Measurements, Reading, Rule, impact::Source};

/// A quiet project's stored heartbeat and its time-based chores (outcome checks, the digest, charter dates, the
/// register's windows, counter retention) wait at most this long; the watchdog reads each beat from memory.
pub(super) const CHORES_EVERY: i64 = 300;

/// The rules whose readings only age with the clock between changes (AC-213).
pub(super) const AGED: [Rule; 3] = [Rule::WaitHuman, Rule::Starved, Rule::UserBugAge];

#[derive(Clone, Copy)]
pub(super) struct Beat {
    generation: i64,
    /// The time of the last pass that finished, whether it wrote or not.
    pub ran: i64,
    /// When an aged rule's reading next crosses one of its limits; none ahead: only a change runs them.
    pub aged_due: Option<i64>,
    /// When the last pass that wrote ran its chores.
    pub chores_at: i64,
}

#[derive(Default)]
pub(super) struct Beats(Mutex<HashMap<String, Beat>>);

impl Beats {
    /// This generation's memo; none after a restart or a switch, so the next pass does everything due.
    pub(super) fn get(&self, project: &str, generation: i64) -> Option<Beat> {
        self.0.lock().get(project).copied().filter(|b| b.generation == generation)
    }

    /// Records a finished pass at `at`: `aged_due` when it evaluated the aged rules, `wrote` when it ran its chores.
    pub(super) fn ran(&self, project: &str, generation: i64, at: i64, aged_due: Option<Option<i64>>, wrote: bool) {
        let mut beats = self.0.lock();
        let previous = beats.get(project).copied().filter(|b| b.generation == generation);
        let beat = Beat {
            generation,
            ran: previous.map_or(at, |b| b.ran.max(at)),
            aged_due: aged_due.unwrap_or_else(|| previous.and_then(|b| b.aged_due)),
            chores_at: if wrote { at } else { previous.map_or(i64::MIN, |b| b.chores_at) },
        };
        beats.insert(project.to_owned(), beat);
    }

    /// A wake (an owner's ruling, an incident press, a finding) makes every project's next pass run its chores.
    pub(super) fn chores_now(&self) {
        for beat in self.0.lock().values_mut() { beat.chores_at = i64::MIN; }
    }

    /// The later of the stored heartbeat and this generation's last pass in memory.
    pub(super) fn last_ok(&self, project: &str, generation: i64, stored: Option<i64>) -> Option<i64> {
        stored.max(self.get(project, generation).map(|b| b.ran))
    }
}

/// Whether a pass at `at` runs the chores: none in memory (a restart, a switch), a wake, or `CHORES_EVERY` since.
pub(super) fn chores_due(memo: Option<Beat>, at: i64) -> bool {
    memo.is_none_or(|m| at.saturating_sub(m.chores_at) >= CHORES_EVERY)
}

impl Measurements {
    /// Keeps the earliest time a reading left below its limit crosses it by age alone.
    pub(super) fn due_at(&mut self, at: i64) {
        self.due = Some(self.due.map_or(at, |due| due.min(at)));
    }
}

/// The first second after `at` at which an age that began at `since` exceeds `minutes`, if it is still ahead.
pub(super) fn crossing(since: i64, minutes: f64, at: i64) -> Option<i64> {
    let when = since.saturating_add((minutes * 60.0).floor() as i64).saturating_add(1);
    (when > at).then_some(when)
}

/// When one of `readings`' ages next crosses the detector's limit or a waiting P0 task's level hours (AC-213).
pub(super) fn next_crossing(readings: &[Reading], detector: &super::Detector, at: i64, hint: Option<i64>) -> Option<i64> {
    let (second, third) = detector.p0_hours.minutes();
    readings.iter().filter_map(|r| match r.source {
        Source::AgeSince(since) => r.limits(detector.threshold).map(|(_, limit)| (since, limit)),
        _ => None,
    }).flat_map(|(since, limit)| [limit, second, third].into_iter().filter_map(move |m| crossing(since, m, at)))
        .chain(hint).min()
}

/// The earliest crossing among an evaluation's aged rules; `None` when it evaluated none of them.
pub(super) fn aged_due(detectors: &[Checked]) -> Option<Option<i64>> {
    let aged: Vec<_> = detectors.iter().filter(|d| AGED.contains(&d.rule)).collect();
    (!aged.is_empty()).then(|| aged.iter().filter_map(|d| d.due).min())
}

#[cfg(test)]
#[path = "beat_tests.rs"]
mod tests;
