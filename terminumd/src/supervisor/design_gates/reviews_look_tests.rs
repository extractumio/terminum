// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-251: Dispatcher's look at the due gates, read as it reads them: through a snapshot, which refuses every write.

use super::*;
use super::tests::*;
use crate::supervisor::{SCHEMA, engine_tests::{Fixture, NOW, OTHER}, surfaces::Tier};
use crate::tasks::store::HUMAN;

/// The tasks a look at `at` answers.
fn look(f: &Fixture, at: i64) -> Vec<String> {
    f.store.snapshot(SCHEMA, |tx| Ok(due_ids(tx, at))).unwrap()
}

/// A due design of another project, whose own reviewer is free: its task's ID.
fn beside(f: &Fixture) -> String {
    f.agent("critic");
    f.write("UPDATE agents SET project = ?1, at_once = 4, week_limit = NULL WHERE id = 'critic'", [OTHER]);
    f.write("INSERT INTO project_supervisor (project,enabled,generation,enabled_at) VALUES (?1,1,1,?2)", (OTHER, NOW));
    f.store.with(|tx| {
        settings::write(tx, OTHER, 0, serde_json::from_value(json!({"tiers": {"design": "critic"}, "charter": {"surfaces": {"t2": ["api/**"]}}})).unwrap(), false)?;
        Ok(gated_in(tx, OTHER, "Change its route", Tier::T2, &[FILE]).id)
    }).unwrap()
}

/// Whatever keeps the reviewer from one design (`keep`, of `kind`), the look names it until its agent heard why, and names
/// the other project's with it.
fn holds_back_no_other(kind: &str, keep: fn(&Fixture, &Task)) {
    let at = LATE + 3 * RETRY;
    let f = project(&format!("look-{kind}"), true);
    let other = beside(&f);
    let t = f.store.with(|tx| Ok(gated(tx, "Change the route", Tier::T2, &[FILE]))).unwrap();
    keep(&f, &t);
    let found = look(&f, at);
    assert!(found.len() == 2 && [&other, &t.id].iter().all(|id| found.contains(id)), "its agent is to hear why, and the other's review starts: {found:?}");
    f.store.with(|tx| {
        let gate = get(tx, &t.key)?.unwrap();
        assert_eq!(free(tx, &gate, &t, at)?.map(drop).unwrap_err().0, kind);
        assert!(matches!(still_due(tx, &t.id, at)?, Found::Told));
        assert_eq!(told(tx, &t, "unavailable").len(), 1);
        Ok(())
    }).unwrap();
    assert_eq!(look(&f, at + 30), [other], "heard, then quiet");
}

#[test]
fn ac251_the_look_writes_nothing_where_the_reviewer_was_taken_away() {
    holds_back_no_other("none", |f, _| f.store.with(|tx| settings::forget_reviewer(tx, "reviewer")).unwrap());
}

/// Its agent heard it in its first notice.
#[test]
fn ac251_the_look_writes_nothing_where_no_reviewer_was_ever_chosen() {
    let f = project("look-first", false);
    let other = beside(&f);
    f.store.with(|tx| Ok(gated(tx, "Change the route", Tier::T2, &[FILE]))).unwrap();
    assert_eq!(look(&f, LATE), [other]);
}

#[test]
fn ac251_the_look_writes_nothing_where_both_looks_are_used() {
    holds_back_no_other("used", |f, t| f.store.with(|tx| {
        for at in [LATE, LATE + RETRY] {
            let (card, _) = begin(tx, t, at);
            failure::fail(tx, HUMAN, &card.id, Cause::TurnFailed, "Its turn failed", at)?;
        }
        Ok(())
    }).unwrap());
}

#[test]
fn ac251_the_look_writes_nothing_where_no_slot_is_free() {
    holds_back_no_other("slot", |f, _| {
        f.write("UPDATE agents SET at_once = 1 WHERE id = 'reviewer'", []);
        f.store.with(|tx| { begin(tx, &gated(tx, "Its one slot", Tier::T2, &[FILE]), LATE); Ok(()) }).unwrap();
    });
}

#[test]
fn ac251_the_look_writes_nothing_where_the_limit_is_reached() {
    holds_back_no_other("limit", |f, _| {
        f.write("UPDATE agents SET week_limit = 1 WHERE id = 'reviewer'", []);
        f.task("spent", None, "P2", "DONE", LATE);
        f.run("spent", "run-spent", "reviewer", LATE);
        f.cost("run-spent", LATE, 2_000_000);
    });
}

/// What terminum kept of one design, or of one project's settings, cannot be read: those alone fail, by their tasks' IDs.
#[test]
fn ac251_a_design_that_cannot_be_looked_at_holds_back_no_other() {
    for broken in ["UPDATE supervisor_design_gates SET scope = '[' WHERE project = 'default'", "UPDATE supervisor_settings SET pack = '{\"tiers\": 1}' WHERE project = 'default'"] {
        let f = project("look-broken", true);
        let other = beside(&f);
        let t = f.store.with(|tx| Ok(gated(tx, "Change the route", Tier::T2, &[FILE]))).unwrap();
        f.write(broken, []);
        let found = f.store.snapshot(SCHEMA, |tx| due(tx, LATE)).unwrap();
        assert_eq!(found.due, [other], "{broken}");
        assert!(matches!(found.failed.as_slice(), [(id, why)] if *id == t.id && !why.is_empty()), "{broken}: {:?}", found.failed);
    }
}
