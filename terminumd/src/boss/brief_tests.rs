// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! When a chapter's brief is owed, asked for and read (terminum-boss.md AC-320). What it says: roles/bosspast_tests.rs;
//! typed into a pane: scripts/e2e_boss.py.

use super::super::seat::Change;
use super::super::tests::{billing, now, press, started};
use super::*;
use crate::tasks::store::Store;

const PANE: &str = "tmux:local:t:%9";

fn running(tag: &str) -> Store {
    let s = billing(tag);
    press(&s, true).unwrap();
    assert!(started(&s, 1000));
    assert_eq!(now(&s).owed, None, "no conversation, no brief");
    assert!(s.with(|tx| seat::heard(tx, PANE, "s1", 1002)).unwrap());
    s
}

fn types(s: &Store, owed: &Owed, at: i64) -> Result<(), String> {
    s.with(|tx| typed(tx, "b", Some(PANE), owed, at))
}

#[test]
fn ac320_a_chapter_owes_its_brief_from_its_beginning() {
    let s = running("owed");
    let owed = now(&s).owed.unwrap();
    assert_eq!(owed, Owed { chapter: 1, tries: 0, typed: 0 });
    assert!(!owed.unread(2000), "not typed yet: a busy pane is no failure");
    assert_eq!(prompt(owed.chapter), "Your brief is brief_1. Read it whole with execute_tool(\"get_brief\", {\"id\": \"brief_1\"}) before anything else. Then say in at most three lines what is open, and wait.");
    types(&s, &owed, 2000).unwrap();
    let after = now(&s).owed.unwrap();
    assert_eq!(after, Owed { chapter: 1, tries: 1, typed: 2000 });
    assert!(!after.waited(2059, AGAIN_AFTER) && after.waited(2060, AGAIN_AFTER));
    assert!(!after.unread(2179) && after.unread(2180), "unread for three minutes, the owner is told");
    assert!(types(&s, &owed, 2001).is_err(), "one try is taken once");
    // a new conversation of the same agent is a chapter of its own, with its own brief
    assert!(s.with(|tx| seat::heard(tx, PANE, "s2", 3000)).unwrap());
    assert_eq!(now(&s).owed, Some(Owed { chapter: 2, tries: 0, typed: 0 }));
    assert!(types(&s, &after, 3001).is_err(), "the chapter before is over");
}

#[test]
fn ac320_a_prompt_that_never_reached_the_pane_costs_no_try() {
    let s = running("untyped");
    let owed = now(&s).owed.unwrap();
    s.with(|tx| not_typed(tx, &owed)).unwrap();
    assert_eq!(now(&s).owed, Some(owed.clone()), "refused before its try was taken");
    types(&s, &owed, 2000).unwrap();
    s.with(|tx| not_typed(tx, &owed)).unwrap();
    let after = now(&s).owed.unwrap();
    assert_eq!(after, Owed { chapter: 1, tries: 0, typed: 2000 });
    assert!(!after.waited(2059, AGAIN_AFTER), "a tmux that refuses is asked once a minute");
}

#[test]
fn ac320_no_prompt_is_typed_for_a_seat_that_is_off_or_elsewhere() {
    let s = running("elsewhere");
    let owed = now(&s).owed.unwrap();
    assert!(s.with(|tx| typed(tx, "b", Some("tmux:local:t:%4"), &owed, 2000)).is_err());
    press(&s, false).unwrap();
    assert_eq!(types(&s, &owed, 2000).unwrap_err(), "the brief is no more owed there");
}

#[test]
fn ac320_a_brief_is_its_own_chapter_s_alone() {
    let s = running("own");
    let read = |id: &'static str| s.with(|tx| kept(tx, "b", id, 5000, 0));
    let first = read("brief_1").unwrap_or_else(|e| panic!("{e}")).first;
    assert!(first.starts_with("You are Billing's Boss. This is conversation 1 at its seat, begun ") && first.contains("(turned on)"), "{first}");
    assert!(first.contains("The owner has not said whether a landing on this project's target reaches production: it counts as yes."));
    assert!(s.with(|tx| seat::heard(tx, PANE, "s2", 3000)).unwrap());
    for id in ["brief_1", "brief_", "2", "BRIEF_2", "brief_02"] {
        assert_eq!(read(id).err().as_deref(), Some("That is not this conversation's brief: yours is brief_2."), "{id}");
    }
    for (answer, says) in [(false, "does not reach production: the owner said so."), (true, "reaches production: the owner said so.")] {
        s.with(|tx| seat::change(tx, "b", &Change { production: Some(answer), ..Change::default() })).unwrap();
        assert!(read("brief_2").unwrap_or_else(|e| panic!("{e}")).first.contains(says));
    }
}
