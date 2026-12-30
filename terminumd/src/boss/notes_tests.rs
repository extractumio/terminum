// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's working state (terminum-boss.md AC-320); the calls: roles/bosspast_tests.rs.

use super::super::tests::billing;
use super::*;
use crate::tasks::store::Store;

/// 2026-12-29 14:00 by this machine's clock.
fn afternoon() -> i64 {
    unix("2026-12-29 14:00").unwrap()
}

fn note(s: &Store, text: &str, due: Option<&str>) -> Result<String, String> {
    s.with(|tx| keep(tx, "b", text, due, afternoon()))
}

fn standing(s: &Store) -> Vec<(String, String)> {
    let of = |v: &Value, f: &str| v[f].as_str().unwrap().to_string();
    s.with(|tx| list(tx, "b")).unwrap().iter().map(|n| (of(n, "id"), of(n, "text"))).collect()
}

#[test]
fn ac320_a_note_stands_with_its_due_until_it_is_removed() {
    let s = billing("notes");
    assert_eq!(note(&s, "Promised the owner a summary of BILL-40.", Some("18:00")).unwrap(), "Kept as note 1, due 2026-12-29 18:00.");
    assert_eq!(note(&s, "The importer is tried on Friday.", None).unwrap(), "Kept as note 2.");
    let all = s.with(|tx| list(tx, "b")).unwrap();
    assert_eq!(all, [json!({"id": "1", "text": "Promised the owner a summary of BILL-40.", "due": "2026-12-29 18:00", "at": "2026-12-29 14:00"}), json!({"id": "2", "text": "The importer is tried on Friday.", "at": "2026-12-29 14:00"})]);
    let remove = |id: &'static str| s.with(|tx| remove(tx, "b", id));
    assert_eq!(remove("1").unwrap(), "Note 1 removed.");
    for (id, no) in [("1", "No note 1 stands in your working state."), ("9", "No note 9 stands in your working state."), ("BILL-40", "remove is a note's ID, a number: your brief gives it."), ("", "remove is a note's ID, a number: your brief gives it.")] {
        assert_eq!(remove(id).unwrap_err(), no);
    }
    s.with(|tx| tx.execute("INSERT INTO boss_notes (project, text, at) VALUES ('h', 'There''s', 5)", []).map_err(sql)).unwrap();
    assert!(remove("3").is_err(), "another project's");
    assert_eq!(standing(&s), [("2".into(), "The importer is tried on Friday.".into())]);
}

#[test]
fn ac320_a_due_is_a_time_to_come_on_this_clock() {
    let due = |text: &str| due_at("due", text, afternoon()).map(stamp);
    for (given, is) in [("18:00", "2026-12-29 18:00"), ("9:30", "2026-12-30 09:30"), ("14:00", "2026-12-30 14:00"), ("2027-01-04 09:00", "2027-01-04 09:00"), (" 18:00 ", "2026-12-29 18:00")] {
        assert_eq!(due(given).as_deref(), Ok(is), "{given}");
    }
    for bad in ["", "tomorrow", "25:00", "2026-02-31 10:00", "2027-02-31 10:00", "2026-12-29 13:59", "2026-12-28 18:00", "18:00:00", "6 pm"] {
        assert!(due(bad).unwrap_err().ends_with("by terminum's clock, now 2026-12-29 14:00."), "{bad}");
    }
}

#[test]
fn ac320_over_2000_words_the_oldest_notes_leave_and_the_answer_says_which() {
    let s = billing("notes-full");
    let words = |n: usize| vec!["word"; n].join(" ");
    for _ in 0..4 {
        note(&s, &words(500), None).unwrap();
    }
    assert_eq!(standing(&s).len(), 4, "2000 words stand");
    assert_eq!(note(&s, &words(501), None).unwrap(), "Kept as note 5. Your working state holds 2000 words: the oldest left it, 2 in all: 1, 2.");
    assert_eq!(standing(&s).iter().map(|n| n.0.as_str()).collect::<Vec<_>>(), ["3", "4", "5"]);
    // one that could never stand pushes nothing out
    assert_eq!(note(&s, &words(2001), None).unwrap_err(), "A note of 2001 words: your working state holds 2000 in all.");
    assert!(note(&s, &"x".repeat(24_001), None).is_err(), "nor one without spaces");
    assert!(note(&s, " \n", None).is_err());
    assert_eq!(standing(&s).len(), 3);
    assert_eq!(note(&s, &words(2000), None).unwrap(), "Kept as note 6. Your working state holds 2000 words: the oldest left it, 3 in all: 3, 4, 5.");
}
