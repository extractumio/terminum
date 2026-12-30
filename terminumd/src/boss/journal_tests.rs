// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The journal's rows (terminum-boss.md AC-321): what the store refuses to do with one, what the panel reads, the
//! seat's events. The calls' rows: roles/boss_journal_tests.rs; a later migration: tasks/store_journal_tests.rs.

use super::super::seat::{self, Change};
use super::super::tests::{billing, now, press, started};
use super::*;
use crate::tasks::store::Store;

const OLD: i64 = 181 * 86_400;

fn written(s: &Store, kind: &'static str, what: &'static str, at: i64, ends: Option<(Outcome, &'static str)>) -> i64 {
    s.with(|tx| {
        let row = open(tx, "b", &New { kind, what, why: Some("it is due"), lasting: true, ..New::default() }, at)?;
        if let Some((outcome, words)) = ends {
            assert!(end(tx, row, outcome, words, None, at)?);
        }
        Ok(row)
    }).unwrap()
}

fn shown(s: &Store, show: Show) -> Vec<Value> {
    s.with(|tx| page(tx, "b", show, None, 0)).unwrap().0
}

#[test]
fn ac321_the_store_itself_changes_and_deletes_no_row() {
    let s = billing("sealed");
    let at = ops::now();
    let ended = written(&s, ACT, "add_comment", at, Some((Outcome::Done, "Comment kept on BILL-1.")));
    let open = written(&s, ACT, "run_task", at - 179 * 86_400, None);
    s.with(|tx| remark(tx, "b", ended, "Not again.", at)).unwrap();
    for (statement, why) in [
        (format!("UPDATE boss_journal SET result = 'nothing' WHERE id = {ended}"), "is not changed"),
        (format!("UPDATE boss_journal SET outcome = NULL WHERE id = {ended}"), "is not changed"),
        (format!("UPDATE boss_journal SET why = 'x' WHERE id = {open}"), "is not changed"),
        (format!("UPDATE boss_journal SET why = 'x', outcome = 'done' WHERE id = {open}"), "is not changed"),
        (format!("UPDATE boss_journal SET at = 0, outcome = 'done' WHERE id = {open}"), "is not changed"),
        (format!("INSERT OR REPLACE INTO boss_journal (id, project, at, kind, what) VALUES ({ended}, 'b', 0, 'act', 'x')"), "is not changed"),
        (format!("DELETE FROM boss_journal WHERE id = {ended}"), "is kept 180 days"),
        ("DELETE FROM boss_journal".into(), "is kept 180 days"),
        (format!("INSERT OR REPLACE INTO boss_remarks (id, row, text, at) SELECT id, {ended}, 'Well done.', at FROM boss_remarks"), "is not changed"),
        ("UPDATE boss_remarks SET text = 'Again.'".into(), "is not changed"),
        ("DELETE FROM boss_remarks".into(), "is kept as long as its row"),
    ] {
        assert!(s.with(|tx| tx.execute(&statement, []).map_err(sql)).unwrap_err().contains(why), "{statement}");
    }
    // an end is taken once, by the row still open
    s.with(|tx| {
        assert!(!end(tx, ended, Outcome::Refused, "no", None, at)?);
        assert!(end(tx, open, Outcome::Refused, "The task is gone.", Some("BILL-2"), at)?, "and the task it made");
        assert!(done(tx, open, "again", None, at).is_err(), "an act whose row has ended is not kept");
        Ok(())
    }).unwrap();
    let row = &shown(&s, Show::Acts)[0];
    assert_eq!((row["outcome"].as_str(), row["task"].as_str(), row["lasting"].as_bool()), (Some("refused"), Some("BILL-2"), Some(false)), "what was refused has nothing to undo");
}

#[test]
fn ac321_rows_are_kept_180_days_and_go_with_their_remarks() {
    let s = billing("kept");
    let at = ops::now();
    let old = written(&s, ACT, "add_comment", at - OLD, Some((Outcome::Done, "Comment kept on BILL-1.")));
    let cut = written(&s, ACT, "run_task", at - OLD, None);
    let young = written(&s, ACT, "add_comment", at - 179 * 86_400, Some((Outcome::Done, "Comment kept on BILL-1.")));
    for row in [old, cut, young] {
        s.with(|tx| remark(tx, "b", row, "Seen.", at)).unwrap();
    }
    assert_eq!(s.with(prune).unwrap(), 2);
    let left: Vec<i64> = shown(&s, Show::Acts).iter().map(|r| r["id"].as_i64().unwrap()).collect();
    assert_eq!(left, [young]);
    assert_eq!(s.with(|tx| tx.query_row("SELECT count(*) FROM boss_remarks", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap(), 1);
    assert_eq!(s.with(prune).unwrap(), 0);
    // an answer taken back within the last day still keeps the Boss off its task, however old it is
    let task = s.with(|tx| Ok(ops::create(tx, crate::tasks::store::HUMAN, crate::tasks::ops::NewTask { title: "Ship".into(), project: Some("b".into()), ..Default::default() }, at)?.key)).unwrap();
    let answers = [at - 60, at - 2 * 86_400].map(|back| {
        let row = written(&s, ACT, "run_task", at - OLD, Some((Outcome::Done, "Answered.")));
        s.with(|tx| tx.execute("INSERT INTO boss_answers (row, project, task, question, rule, reversed_at) VALUES (?1, 'b', ?2, 'q', 'r', ?3)", (row, &task, back)).map_err(sql)).unwrap();
        row
    });
    assert_eq!(s.with(prune).unwrap(), 1);
    assert!(shown(&s, Show::Acts).iter().any(|r| r["id"] == answers[0]) && !shown(&s, Show::Acts).iter().any(|r| r["id"] == answers[1]));
    // the name of a project deleted goes with the last of its rows
    let named = |s: &Store| s.with(|tx| last_name(tx, "b")).unwrap();
    s.with(|tx| deleted(tx, "b", "Billing", at - OLD)).unwrap();
    s.with(|tx| tx.execute("UPDATE boss_answers SET reversed_at = 1", []).map_err(sql)).unwrap();
    assert_eq!((s.with(prune).unwrap(), named(&s)), (1, Some("Billing".into())), "a row of 179 days is there still");
}

#[test]
fn ac321_the_seat_s_own_life_is_rows() {
    let s = billing("life");
    let look = |f: &dyn Fn(&Transaction, &seat::Seat)| s.with(|tx| { f(tx, &seat::of(tx, "b")?.unwrap()); Ok(()) }).unwrap();
    press(&s, true).unwrap();
    assert!(started(&s, 10));
    look(&|tx, was| assert_eq!(seat::failed(tx, was, "its agent ended with exit 1", 20), Ok(Some(false))));
    assert!(started(&s, 30));
    look(&|tx, was| assert_eq!(seat::failed(tx, was, "its agent ended with exit 1", 40), Ok(Some(false))));
    look(&|tx, was| assert_eq!(seat::failed(tx, was, "its agent ended with exit 2: You have hit your weekly limit", 41), Ok(Some(true))));
    s.with(|tx| seat::restart(tx, "b")).unwrap();
    let stale = now(&s);
    assert!(started(&s, 50));
    assert!(s.with(|tx| seat::starting(tx, &stale, "k", "m", &[], "x", 60)).unwrap().is_none(), "a start judged on another seat is none");
    press(&s, false).unwrap();
    press(&s, false).unwrap();
    s.with(|tx| { seat::off(tx, "b", false, 70)?; seat::off(tx, "b", false, 71) }).unwrap();
    // the answers of the tab are no event of the seat's life
    s.with(|tx| seat::change(tx, "b", &Change { production: Some(true), ..Change::default() })).unwrap();
    let mut rows: Vec<String> = shown(&s, Show::Seat).iter().map(|r| format!("{}: {}", r["what"].as_str().unwrap(), r["why"].as_str().unwrap())).collect();
    rows.reverse();
    assert_eq!(rows, ["Turned on: by the owner", "Seat started: turned on", "Start failed: its agent ended with exit 1", "Seat restarted: its agent exited",
        "Start failed: its agent ended with exit 1", "Third start failed, no other follows: its agent ended with exit 2: You have hit your weekly limit", "Restart pressed: by the owner",
        "Seat restarted: restarted by the owner", "Turned off: by the owner", "Seat ended: its agent ended"]);
    // a start ends with tmux's answer (boss/start.rs), so none is said to be made before it is; the other events are whole
    let open: Vec<bool> = shown(&s, Show::Seat).iter().map(|r| r["outcome"] == "running").collect();
    assert_eq!(open, [false, false, true, false, false, false, true, false, true, false], "newest first");
    // its project's end takes none of them
    s.with(|tx| {
        crate::tasks::projects::move_tasks_to_default(tx, "b", "Billing", 80)?;
        tx.execute("DELETE FROM projects WHERE id = 'b'", []).map_err(sql)
    }).unwrap();
    let ends = shown(&s, Show::Seat);
    assert_eq!((ends.len(), ends[0]["what"].as_str(), ends[0]["result"].as_str()), (11, Some("Project deleted"), Some("Billing")), "its last row names it");
}

#[test]
fn ac321_the_panel_reads_by_filter_and_page() {
    let s = billing("page");
    let at = ops::now();
    written(&s, "wake", "Prompt", at, Some((Outcome::Done, "1 message")));
    let plan = written(&s, "look", "Look", at, Some((Outcome::Done, ON_PLAN)));
    let acted = written(&s, "look", "Look", at, Some((Outcome::Done, "1 act")));
    let lost = written(&s, ACT, "run_task", at, None);
    let runs = written(&s, ACT, "run_task", at, None);
    s.with(|tx| { seat(tx, "b", "Seat ended", "its agent ended", at)?; seat(tx, "n", "Seat ended", "another project's", at) }).unwrap();
    let ids = |show: Show| shown(&s, show).iter().map(|r| r["id"].as_i64().unwrap()).collect::<Vec<_>>();
    assert_eq!((ids(Show::Acts), ids(Show::Plan)), (vec![runs, lost], vec![plan]));
    assert_eq!((ids(Show::Wakes).len(), ids(Show::Seat).len()), (1, 1));
    let all = ids(Show::All);
    assert!(all.len() == 6 && all.contains(&acted) && all.is_sorted_by(|a, b| a > b), "newest first, one project's: {all:?}");
    let outcomes: Vec<Value> = s.with(|tx| page(tx, "b", Show::Acts, None, lost)).unwrap().0.iter().map(|r| r["outcome"].clone()).collect();
    assert_eq!(outcomes, [json!("running"), json!("unknown")], "a call opened before terminumd started has no end to come");
    for _ in 0..PAGE {
        written(&s, ACT, "add_comment", at, None);
    }
    let of = |before: Option<i64>| s.with(|tx| page(tx, "b", Show::Acts, before, at)).unwrap();
    let (first, more) = of(None);
    let (second, end) = of(first.last().unwrap()["id"].as_i64());
    assert_eq!((first.len(), more, second.len(), end), (PAGE, true, 2, false));
}

#[test]
fn ac321_the_owner_s_remark_is_kept_with_its_row() {
    let s = billing("remark");
    let at = ops::now();
    let row = written(&s, ACT, "update_task", at, Some((Outcome::Done, "BILL-1 is changed.")));
    let say = |project: &'static str, row: i64, text: &str| { let text = text.to_string(); s.with(move |tx| remark(tx, project, row, &text, at)) };
    say("b", row, "  P2 was right,\nsee \"the plan\".  ").unwrap();
    let kept = say("b", row, &"\u{1F600}".repeat(REMARK_MOST)).unwrap();
    assert_eq!(shown(&s, Show::Acts)[0]["remarks"], json!([{"id": 1, "text": "P2 was right,\nsee \"the plan\".", "at": at}, kept]));
    for (project, row, text) in [("b", row, " \n "), ("b", row, "x".repeat(REMARK_MOST + 1).as_str()), ("n", row, "Another project's."), ("b", row + 100, "No such row.")] {
        assert!(say(project, row, text).is_err(), "{project} {row}");
    }
    assert_eq!(shown(&s, Show::Acts)[0]["remarks"].as_array().unwrap().len(), 2);
}

#[test]
fn ac321_a_row_s_text_is_one_line_of_a_bound_with_no_secret() {
    let s = billing("text");
    let long = format!("The owner asked\u{7} for it.\nTOKEN=alpha123 {}", "x".repeat(400));
    s.with(|tx| {
        let row = open(tx, "b", &New { kind: ACT, what: "send_to_session", session: Some("api TOKEN=beta456"), why: Some(&long), typed: Some("Go on.\nSecond line."), lasting: true, ..New::default() }, 5)?;
        end(tx, row, Outcome::Done, &format!("Typed.\n\n{long}"), None, 5)
    }).unwrap();
    let row = shown(&s, Show::All).remove(0);
    let (why, result) = (row["why"].as_str().unwrap(), row["result"].as_str().unwrap());
    assert!(why.starts_with("The owner asked for it. TOKEN=[redacted] xxx") && why.chars().count() == 300, "{why}");
    assert!(result.starts_with("Typed. The owner asked for it. TOKEN=[redacted] xxx") && result.chars().count() == RESULT_MOST, "{result}");
    assert_eq!(row["session"].as_str(), Some("api TOKEN=[redacted]"));
    assert_eq!((row["typed"].as_str(), row["lasting"].as_bool()), (Some("Go on.\nSecond line."), Some(true)), "what is typed is kept as it was");
}
