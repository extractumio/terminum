// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-217, AC-219, AC-213: the collector's memo between beats, and when an aged reading next crosses a limit.

use super::*;
use crate::supervisor::{Detector, Evidence};

const AT: i64 = 1_000_000;

fn aged(since: i64) -> Reading {
    Reading::new("task", "bug", "open_bug_minutes", (AT - since) as f64 / 60.0, vec![Evidence::Tasks("bug".into())], Source::AgeSince(since))
}

#[test]
fn ac219_the_memo_keeps_the_latest_pass_of_its_own_generation() {
    let beats = Beats::default();
    assert_eq!(beats.last_ok("p", 1, Some(AT - 60)), Some(AT - 60), "no pass in memory: the stored heartbeat");
    beats.ran("p", 1, AT, Some(Some(AT + 90)), true);
    beats.ran("p", 1, AT + 10, None, false);
    let beat = beats.get("p", 1).unwrap();
    assert_eq!((beat.ran, beat.aged_due, beat.chores_at), (AT + 10, Some(AT + 90), AT), "a quiet pass keeps the due time and chores");
    assert_eq!(beats.last_ok("p", 1, Some(AT)), Some(AT + 10));
    assert!(beats.get("p", 2).is_none(), "a new generation starts with everything due");
    assert_eq!(beats.last_ok("p", 2, None), None);
    beats.ran("p", 1, AT + 20, Some(None), false);
    assert_eq!(beats.get("p", 1).unwrap().aged_due, None, "no crossing ahead: only a change runs the aged rules");
}

#[test]
fn ac213_an_aged_reading_is_due_when_it_crosses_the_limit_or_a_p0_level() {
    let detector = Detector::for_rule(Rule::UserBugAge);   // 1440 minutes; P0 levels at 24 and 48 hours
    let since = AT - super::super::DAY + 120;
    assert_eq!(next_crossing(&[aged(since)], &detector, AT, None), Some(AT + 121), "the limit, a second past it");
    assert_eq!(next_crossing(&[aged(since - 3600)], &detector, AT, None), Some(since - 3600 + 2 * super::super::DAY + 1),
        "past the limit and the level-2 hours, the level-3 hours are next");
    assert_eq!(next_crossing(&[aged(since)], &detector, AT, Some(AT + 5)), Some(AT + 5), "a query's own hint counts");
    assert_eq!(next_crossing(&[], &detector, AT, None), None);
    assert_eq!(crossing(AT, 1.0, AT + 60), Some(AT + 61));
    assert_eq!(crossing(AT, 1.0, AT + 61), None, "already crossed");
}
