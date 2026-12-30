// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a mark of an expected process does to the wakes (terminum-boss.md AC-332): the turn that left it wakes nobody while
//! the mark is there, its end and its time each wake once.

use super::tests::{billing, ends, members, over, prompts, waiting_kinds, NOW, SEAT, SEVEN};
use super::*;
use crate::boss::expected;
use crate::boss::lives::{self, End};
use crate::tmux::turnmark;

fn life(tx: &Transaction) -> i64 {
    tx.query_row("SELECT id FROM session_lives WHERE pane_key = ?1", [SEVEN], |r| r.get(0)).unwrap()
}

/// A mark of %7's that quiets turn `turn` of its conversation "one".
fn mark(tx: &Transaction, turn: &str) -> i64 {
    tx.execute("INSERT INTO expected (project, life, title, what, until, by, procs, made_at, conversation, turn)
        VALUES ('b', ?1, 'importer', 'the dev server', ?2, 'session', '[]', ?3, (SELECT id FROM conversations WHERE session = 'one'), ?4)", (life(tx), NOW + 600, NOW * 1000, turn)).unwrap();
    tx.last_insert_rowid()
}

/// The turns whose end is a wake's at NOW, raised.
fn raised(tx: &Transaction) -> Result<Vec<String>, String> {
    let due = find::ended(tx, "b", SEAT, NOW - 8900, NOW)?;
    due.iter().try_for_each(|e| raise(tx, "b", &e.event("importer".into(), None), NOW).map(drop))?;
    Ok(due.into_iter().map(|e| e.turn).collect())
}

/// The journal's wakes: what, the session, the result.
fn told(tx: &Transaction) -> Result<Vec<[Option<String>; 3]>, String> {
    ops::rows(tx, "SELECT what, session, result FROM boss_journal WHERE kind = 'wake' ORDER BY id", [], |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?]))
}

#[tokio::test]
async fn ac332_the_end_of_a_turn_that_left_what_is_expected_wakes_nobody_while_its_mark_is_there() {
    let app = billing("wakes-marked");
    app.tasks.with(|tx| {
        let first = mark(tx, "p1");
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        assert_eq!(raised(tx)?, [""; 0]);
        assert!(find::over(tx, "b", SEAT)?[0].expects);
        // its process over, that turn's end is no news either: the process's own end was
        tx.execute("UPDATE expected SET over_at = 1", []).map_err(sql)?;
        assert_eq!(raised(tx)?, [""; 0]);
        assert!(!find::over(tx, "b", SEAT)?[0].expects, "but nothing is expected now");
        tx.execute("UPDATE expected SET over_at = NULL", []).map_err(sql)?;
        expected::removed(tx, "b", first)?;
        assert_eq!(raised(tx)?, ["p1"], "its mark removed, it is watched as any");
        // the Boss's mark comes after the wake was raised: that one has nothing to tell, until the mark is removed too
        let second = mark(tx, "p1");
        assert_eq!(waiting_kinds(tx, NOW)?, [""; 0]);
        assert_eq!(told(tx)?, [["Turn ended", "importer", "Not given: what the turn left running is expected."].map(|s| Some(s.to_string()))]);
        assert_eq!(raised(tx)?, [""; 0]);
        expected::removed(tx, "b", second)?;
        assert_eq!((raised(tx)?, waiting_kinds(tx, NOW)?), (vec!["p1".to_string()], vec!["turn".to_string()]));
        given(tx, "b", &Told { wakes: vec![waiting(tx, "b")?[0].id], ..Told::default() }, "Given.", NOW)?;
        // one the Boss was told of is no news again, whatever becomes of a mark
        let third = mark(tx, "p1");
        expected::removed(tx, "b", third)?;
        assert_eq!(raised(tx)?, [""; 0]);
        // the next turn is no mark's
        mark(tx, "p1");
        prompts(tx, SEVEN, "one", "p2", NOW - 390)?;
        ends(tx, "one", "p2", "ended", NOW - 380)?;
        assert_eq!(raised(tx)?, ["p2"]);
        Ok(())
    }).unwrap();
}

/// A mark is one session's, in one project: the same turn in another's quiets nothing there.
#[tokio::test]
async fn ac332_a_mark_of_another_session_quiets_no_turn_here() {
    for change in ["project = 'p'", "life = (SELECT id FROM session_lives WHERE pane_key = 'tmux:local:t:%9')"] {
        let app = billing("wakes-marked-else");
        app.tasks.with(|tx| {
            mark(tx, "p1");
            ends(tx, "one", "p1", "ended", NOW - 400)?;
            assert_eq!(tx.execute(&format!("UPDATE expected SET {change}"), []).map_err(sql)?, 1);
            assert_eq!((raised(tx)?, waiting_kinds(tx, NOW)?), (vec!["p1".to_string()], vec!["turn".to_string()]), "{change}");
            Ok(())
        }).unwrap();
    }
}

#[tokio::test]
async fn ac332_a_turn_that_asked_or_failed_wakes_with_a_mark_too() {
    for how in ["asks", "failed"] {
        let app = billing(&format!("wakes-marked-{how}"));
        app.tasks.with(|tx| {
            mark(tx, "p1");
            ends(tx, "one", "p1", how, NOW - 400)?;
            assert_eq!((raised(tx)?, waiting_kinds(tx, NOW)?), (vec!["p1".to_string()], vec!["turn".to_string()]), "{how}");
            Ok(())
        }).unwrap();
    }
}

/// A turn that failed while terminumd was down is known by its pane's mark: what it left expected quiets it not.
#[tokio::test]
async fn ac332_a_turn_that_failed_while_terminumd_was_down_wakes_all_the_same() {
    for failed in [false, true] {
        let app = billing("wakes-marked-down");
        app.tasks.with(|tx| {
            mark(tx, "p1");
            // its mark is read by this machine's clock, which is behind NOW
            tx.execute("UPDATE session_stays SET began_at = 0", []).map(drop).map_err(sql)
        }).unwrap();
        let over = turnmark::value("claude", "one", "p1", true).unwrap();
        lives::marked(&app, &[("%7".into(), String::new(), String::new(), if failed { turnmark::failed(&over) } else { over })]);
        lives::caught_up(&app).await.unwrap();
        let ended = app.tasks.with(|tx| find::over(tx, "b", SEAT)).unwrap();
        assert_eq!(ended.iter().map(|e| (e.how.as_str(), e.quiet)).collect::<Vec<_>>(), [if failed { ("failed", false) } else { ("ended", true) }]);
    }
}

#[tokio::test]
async fn ac332_an_end_and_a_time_are_told_whatever_became_of_the_session_but_not_once_it_is_another_project_s() {
    let app = billing("wakes-expected");
    app.tasks.with(|tx| {
        let (life, id) = (life(tx), mark(tx, "p1"));
        let past = |tx: &Transaction, until: i64| expected(tx, "b", (life, "importer"), Kind::Past, format!("{id}:{until}"), json!({"mark": id, "until": until}), until);
        let ended = |tx: &Transaction| expected(tx, "b", (life, "importer"), Kind::Over, id.to_string(), json!({"mark": id}), NOW);
        // a time from before the Boss was turned on is no news
        past(tx, NOW - 9000)?;
        assert_eq!(waiting_kinds(tx, NOW)?, [""; 0]);
        for _ in 0..2 { past(tx, NOW + 600)?; }
        assert_eq!(waiting_kinds(tx, NOW)?, ["past"], "once");
        // its mark moved, that time has nothing to tell
        tx.execute("UPDATE expected SET until = ?1", [NOW + 900]).map_err(sql)?;
        assert_eq!(waiting_kinds(tx, NOW)?, [""; 0]);
        past(tx, NOW + 900)?;
        for _ in 0..2 { ended(tx)?; }
        assert_eq!(waiting_kinds(tx, NOW)?, ["over", "past"]);
        // its conversation goes on, its agent ends, its pane closes
        prompts(tx, SEVEN, "one", "p2", NOW)?;
        over(tx, "one", End::Agent, NOW)?;
        members(tx, &[SEAT], &[], NOW)?;
        assert_eq!(waiting_kinds(tx, NOW)?, ["over", "past"]);
        assert_eq!(told(tx)?.last().unwrap()[0].as_deref(), Some("Expected process ended"));
        Ok(())
    }).unwrap();
    let app = billing("wakes-expected-gone");
    app.tasks.with(|tx| {
        let (life, id) = (life(tx), mark(tx, "p1"));
        expected(tx, "b", (life, "importer"), Kind::Over, id.to_string(), json!({"mark": id}), NOW)?;
        members(tx, &[SEAT], &[SEVEN], NOW)?;
        assert_eq!(waiting_kinds(tx, NOW)?, [""; 0], "Payroll's now");
        assert_eq!(told(tx)?[0][2].as_deref(), Some("Not given: the session went to another project."));
        Ok(())
    }).unwrap();
}
