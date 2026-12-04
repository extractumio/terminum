// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-217, AC-219, AC-213: the collector's memo between beats, and when an age next crosses a limit.

use super::*;

const AT: i64 = 1_000_000;

#[test]
fn ac219_the_memo_keeps_the_latest_pass_of_its_own_generation() {
    let beats = Beats::default();
    assert_eq!(beats.last_ok("p", 1, Some(AT - 60)), Some(AT - 60), "no pass in memory: the stored heartbeat");
    beats.ran("p", 1, AT, Some(AT + 90), true);
    beats.ran("p", 1, AT + 10, Some(AT + 90), false);
    let beat = beats.get("p", 1).unwrap();
    assert_eq!((beat.ran, beat.aged_due, beat.chores_at), (AT + 10, Some(AT + 90), AT), "a quiet pass keeps its chores time");
    assert_eq!(beats.last_ok("p", 1, Some(AT)), Some(AT + 10));
    assert!(beats.get("p", 2).is_none(), "a new generation starts with everything due");
    assert!(!chores_due(Some(beat), AT + CHORES_EVERY - 1) && chores_due(Some(beat), AT + CHORES_EVERY) && chores_due(None, AT));
    beats.chores_now();
    assert!(chores_due(beats.get("p", 1), AT + 20), "a wake makes the chores due");
    beats.keep(&[]);
    assert!(beats.get("p", 1).is_none(), "a project switched off is forgotten");
}

#[test]
fn ac213_an_age_is_due_the_second_after_it_exceeds_its_limit() {
    assert_eq!(crossing(AT, 1.0, AT + 60), Some(AT + 61));
    assert_eq!(crossing(AT, 1.0, AT + 61), None, "already crossed");
    let mut m = Measurements::default();
    m.due_at(Some(AT + 5));
    m.due_at(None);
    m.due_at(Some(AT + 3));
    assert_eq!(m.due, Some(AT + 3), "the earliest crossing");
}
