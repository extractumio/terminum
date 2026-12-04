// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-237: what the Supervisor's rounds used in the last week, shown and never a limit.

use rusqlite::Transaction;
use serde::Serialize;

use crate::tasks::ops::rows;

use super::{WEEK, spend};

#[derive(Default, Serialize)]
pub(crate) struct Spending {
    pub tokens: u64,
    pub sampled_runs: usize,
    pub missing_rounds: usize,
    pub partial_rounds: usize,
    pub delayed_rounds: usize,
}

/// The last week's rounds: their tokens, and how many ended without a reading or with only part of one.
pub(crate) fn spending(tx: &Transaction, project: &str, at: i64) -> Result<Spending, String> {
    let mut used = std::collections::HashMap::<String, f64>::new();
    for report in spend::usage_reports(tx, project, at - WEEK + 1, at)? {
        *used.entry(report.run).or_default() += report.tokens;
    }
    let rounds = rows(tx, "SELECT run, ended_at IS NOT NULL, first_usage_at IS NOT NULL, final_usage_at IS NOT NULL, delayed_usage
        FROM supervisor_rounds WHERE project = ?1 AND (ended_at IS NULL OR ended_at > ?2 OR run IN
          (SELECT u.run FROM usage u JOIN runs r ON r.id = u.run WHERE r.project = ?1 AND u.at > ?2))",
        (project, at - WEEK), |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?, r.get::<_, bool>(2)?,
            r.get::<_, bool>(3)?, r.get::<_, bool>(4)?)))?;
    let mut out = Spending::default();
    for (run, ended, first, last, delayed) in rounds {
        let tokens = used.get(&run).copied();
        let sampled = first || tokens.is_some();
        out.tokens = out.tokens.saturating_add(tokens.unwrap_or(0.).clamp(0.0, i64::MAX as f64) as u64);
        out.sampled_runs += usize::from(sampled);
        out.missing_rounds += usize::from(ended && !sampled);
        out.partial_rounds += usize::from(ended && sampled && !last);
        out.delayed_rounds += usize::from(delayed);
    }
    Ok(out)
}
