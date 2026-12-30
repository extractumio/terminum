// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! When a mark's processes are over and when its time came (terminum-boss.md AC-332), by a clock of the test's own.

use super::*;
use crate::boss::expected::{self, expect, By, Of};
use crate::boss::wakes::tests::{billing, ends, waiting_kinds, SEVEN};
use crate::tasks::cron::stamp;
use crate::dispatcher::procs::parse;

/// The mark's time, in unix seconds, and when it was made.
const UNTIL: i64 = 1_800_000_000;
const MADE: i64 = (UNTIL - 3600) * 1000;

fn mark(held: &[(&str, i64)]) -> Mark {
    Mark { id: 3, project: "b".into(), life: 1, key: "tmux:local:t:%7".into(), title: "importer".into(), what: "training run 14".into(), until: UNTIL, by: By::Session, made: MADE, past: false, over: None, open: true,
        held: held.iter().map(|(pid, before)| Held { pid: (*pid).into(), start: MADE - before * 1000, name: "python3".into() }).collect() }
}

/// A reading at `at` (unix seconds) of processes: pid, seconds it has run.
fn look(at: i64, rows: &[(u32, i64)]) -> Look {
    let line = |(pid, age): &(u32, i64)| format!("{pid} 1 {pid} 501 S 0:02 1 {}:{:02} Thu Oct  8 16:17:25 2026 python3\n", age / 60, age % 60);
    Look::new(parse(&rows.iter().map(line).collect::<String>()), at * 1000, HashMap::new())
}

#[test]
fn ac332_a_mark_is_over_once_none_of_its_processes_is_left() {
    let mark = mark(&[("31", 60), ("32", 30)]);
    let at = |ago: i64| UNTIL - ago;
    assert_eq!(judged(&mark, Some(&look(at(600), &[(31, 3060), (32, 3030)])), at(590)), None);
    assert_eq!(judged(&mark, Some(&look(at(600), &[(32, 3030)])), at(590)), None, "the last of them counts");
    assert_eq!(judged(&mark, Some(&look(at(600), &[(77, 9000)])), at(590)), Some(Seen::Over(at(600) * 1000)));
    assert_eq!(judged(&mark, None, at(590)), None, "a machine that does not answer has ended none");
    // nor has one asked before the mark was made, which may not know its processes
    assert_eq!(judged(&mark, Some(&look(MADE / 1000 - 1, &[(77, 9000)])), at(590)), None);
    // the pid is another process's: that one started after the mark was made
    assert_eq!(judged(&mark, Some(&look(at(600), &[(31, 100), (32, 2900)])), at(590)), Some(Seen::Over(at(600) * 1000)));
}

#[test]
fn ac332_its_time_comes_once_and_says_what_still_runs() {
    let mut mark = mark(&[("31", 60), ("32", 30)]);
    let both = |at| look(at, &[(31, at - MADE / 1000 + 60), (32, at - MADE / 1000 + 30)]);
    assert_eq!(judged(&mark, Some(&both(UNTIL - 5)), UNTIL - 1), None);
    assert_eq!(judged(&mark, Some(&both(UNTIL - 5)), UNTIL + 1), None, "read before its time: it may have ended since");
    assert_eq!(judged(&mark, Some(&both(UNTIL)), UNTIL + 1), Some(Seen::Past(Ok("python3 (pid 31), python3 (pid 32)".into()))));
    assert_eq!(judged(&mark, None, UNTIL + 1), Some(Seen::Past(Err("its machine does not answer"))));
    // one that ended just before its time ended: its time wakes nobody
    assert_eq!(judged(&mark, Some(&look(UNTIL, &[])), UNTIL + 1), Some(Seen::Over(UNTIL * 1000)));
    mark.past = true;
    assert_eq!(judged(&mark, Some(&both(UNTIL + 60)), UNTIL + 61), None, "told once");
    assert_eq!(judged(&mark, Some(&look(UNTIL + 90, &[])), UNTIL + 91), Some(Seen::Over((UNTIL + 90) * 1000)), "and once more as its last process ends");
}

#[test]
fn ac332_one_kept_by_its_time_alone_has_only_its_time() {
    let mut mark = mark(&[]);
    assert_eq!(judged(&mark, Some(&look(UNTIL - 600, &[])), UNTIL - 590), None, "it holds none that could have ended");
    assert_eq!(judged(&mark, None, UNTIL), Some(Seen::Past(Err("it was kept by its time alone"))));
    mark.open = false;
    assert_eq!(judged(&mark, None, UNTIL), Some(Seen::Past(Err("it was kept by its time alone"))), "its session closed or not");
    mark.past = true;
    assert_eq!(judged(&mark, None, UNTIL + 5), Some(Seen::Done));
    mark.open = true;
    assert_eq!(judged(&mark, None, UNTIL + 5), None, "an open session's may be moved");
}

#[test]
fn ac332_an_older_reading_takes_no_newer_one_s_place() {
    let machines = Machines::default();
    let kept = || machines.0.lock()["m"].clone();
    machines.keep("m".into(), 20, Some(Arc::new(look(20, &[(31, 5)]))));
    machines.keep("m".into(), 10, None);
    assert!(kept().0 == 20 && kept().1.is_some(), "asked for first, answered last");
    machines.keep("m".into(), 30, None);
    assert!(kept().0 == 30 && kept().1.is_none());
}

/// However many a session has, a wake names the soonest; get_session them all.
#[test]
fn ac332_a_wake_names_a_few_of_many_marks() {
    let its = Its { marks: (0..40).map(|n| Mark { id: n, until: UNTIL - n, what: "w".repeat(200), ..mark(&[]) }).collect(), left: Vec::new() };
    let few = its.lines(Some(39), 5);
    assert_eq!((few.len(), few[5].as_str()), (6, "It has 34 more marks: get_session names them all."));
    assert!(few[0].starts_with("It expects a process, mark 38, ") && few.concat().chars().count() < 2_000, "{few:?}");
    assert_eq!(its.lines(None, usize::MAX).len(), 40);
}

#[tokio::test]
async fn ac332_what_became_of_a_mark_is_kept_with_its_wake() {
    let app = billing("expect-became");
    let args = json!({"what": "training run 14", "until": stamp(ops::now() + 3600)});
    expect(&app, By::Session, None, Some(Of { key: SEVEN.into(), title: "importer".into(), life: None }), &args, None).await.unwrap();
    app.tasks.with(|tx| {
        tx.execute("UPDATE boss_seats SET wakes_from = 0", []).map_err(sql)?;
        let was = standing(tx, "b")?.remove(0);
        // moved while its machine was read: the old time has nothing to say
        tx.execute("UPDATE expected SET until = until + 60", []).map_err(sql)?;
        became(tx, &was, &Seen::Past(Err("it was kept by its time alone")), was.until)?;
        assert_eq!((standing(tx, "b")?[0].past, waiting_kinds(tx, ops::now())?), (false, vec![]));
        let mark = standing(tx, "b")?.remove(0);
        became(tx, &mark, &Seen::Past(Err("it was kept by its time alone")), mark.until)?;
        assert_eq!((standing(tx, "b")?[0].past, waiting_kinds(tx, mark.until)?), (true, vec!["past".to_string()]));
        assert_eq!(expected::list(tx, "b")?[0]["past"], true, "and the mark stays until it is moved or removed");
        for _ in 0..2 { became(tx, &mark, &Seen::Over(mark.until * 1000 + 5000), mark.until + 5)?; }
        assert_eq!((standing(tx, "b")?.len(), waiting_kinds(tx, mark.until)?), (0, vec!["past".to_string(), "over".to_string()]), "once more as it ends");
        // one whose session closed goes from the list with its time, and what that woke still waits for the Boss
        tx.execute("UPDATE expected SET over_at = NULL", []).map_err(sql)?;
        became(tx, &mark, &Seen::Done, mark.until + 5)?;
        assert_eq!((standing(tx, "b")?.len(), waiting_kinds(tx, mark.until)?.len()), (0, 2));
        Ok(())
    }).unwrap();
}

/// What an agent left running keeps the look at 15 minutes and is named to the Boss until it is marked, and none of its
/// helpers is.
#[tokio::test]
async fn ac324_what_an_agent_left_running_is_activity_until_it_is_expected() {
    let app = billing("expect-active");
    let link = crate::tmux::server::Link::Local { tmux: "unused".into(), socket: "t".into(), conf: "/dev/null".into() };
    let server = app.tmux.attached_or("t", || Server::new("local", "t", link, Arc::default()));
    // %7's shell, its agent, the agent's MCP server, a command of its turn with its program
    let row = |pid: u32, parent: u32, group: u32, age: i64, name: &str| format!("{pid} {parent} {group} 501 S 0:02 1 {}:{:02} Thu Oct  8 16:17:25 2026 {name}\n", age / 60, age % 60);
    let ps = [row(10, 1, 10, 900, "zsh"), row(20, 10, 20, 890, "claude"), row(21, 20, 20, 889, "terminum"), row(30, 20, 30, 300, "bash"), row(31, 30, 30, 300, "python3")].concat();
    let read = || {
        let look = Look::new(parse(&ps), now_ms(), [("%7".to_string(), "10".to_string())].into());
        app.boss.machines.0.lock().insert(server.key(""), (now_ms(), Some(Arc::new(look))));
    };
    let now = ops::now();
    app.tasks.with(|tx| {
        tx.execute_batch(&format!("UPDATE session_stays SET began_at = 0; DELETE FROM turn_times; UPDATE boss_seats SET digest_at = {}", now - 15 * 60)).map_err(sql)?;
        let number: i64 = tx.query_row("SELECT id FROM conversations WHERE session = 'one'", [], |r| r.get(0)).map_err(sql)?;
        expected::turned(tx, number, "p1", false, (now - 400) * 1000)?;
        ends(tx, "one", "p1", "ended", now - 60)
    }).unwrap();
    *app.layout.write() = json!([{"items": [{"id": SEVEN, "agent": "claude", "title": "importer", "state": "done"}]}]);
    let due = async || crate::boss::looks::due(&app, &crate::boss::tests::now(&app.tasks)).await.unwrap().map(|s| s / 60);
    let life: i64 = app.tasks.with(|tx| tx.query_row("SELECT id FROM session_lives WHERE pane_key = ?1", [SEVEN], |r| r.get(0)).map_err(sql)).unwrap();
    let lines = async || of_sessions(&app, "b", vec![(SEVEN.into(), life)]).await.unwrap().remove(SEVEN).unwrap().lines(None, usize::MAX);
    read();
    assert_eq!(due().await, Some(15), "it runs on, unmarked");
    let told = lines().await;
    assert!(told.len() == 1 && told[0].starts_with("Its agent left running, with no mark: python3 (pid 31) for 5 min, 4 s of processor time used. "), "{told:?}");
    app.tasks.with(|tx| {
        let held: Vec<Held> = app.boss.machines.0.lock().values().next().unwrap().1.as_ref().unwrap().named_by("10", "30")?;
        tx.execute("INSERT INTO expected (project, life, title, what, until, by, procs, made_at) SELECT 'b', id, 't', 'run 14', ?1, 'boss', ?2, ?3 FROM session_lives WHERE pane_key = ?4", (now + 600, json!(held).to_string(), now_ms(), SEVEN)).map_err(sql)
    }).unwrap();
    assert_eq!(due().await, None, "it is expected");
    assert_eq!(lines().await, [format!("It expects a process, mark 1, “run 14”, until {}, made by you: python3 (pid 31).", stamp(now + 600))]);
}
