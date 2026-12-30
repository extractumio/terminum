// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A mark as the store keeps it (terminum-boss.md AC-332): who may make, move and remove one, and which processes it holds.
//! With tmux and real processes: scripts/e2e_boss_expect.py.

use serde_json::json;

use super::call::chosen;
use super::left::Look;
use super::*;
use crate::boss::wakes::tests::{billing, ends, members, prompts, NOW, SEAT, SEVEN};
use crate::dispatcher::procs::parse;
use crate::inputs::now_ms;
use crate::tasks::cron::stamp;

/// A time `minutes` ahead, as a call names it.
fn ahead(minutes: i64) -> String {
    stamp(ops::now() + minutes * 60)
}

fn of(key: &str) -> Option<Of> {
    Some(Of { key: key.into(), title: "importer".into(), life: None })
}

async fn session(app: &crate::app::Shared, args: Value) -> Result<String, String> {
    expect(app, By::Session, None, of(SEVEN), &args, None).await
}

fn marks(app: &crate::app::Shared) -> Vec<Mark> {
    app.tasks.with(|tx| standing(tx, "b")).unwrap()
}

/// The journal's newest act: what, its session, its result.
fn told_last(app: &crate::app::Shared) -> (String, String, String) {
    app.tasks.with(|tx| tx.query_row("SELECT what, session, result FROM boss_journal WHERE kind = 'act' ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(sql)).unwrap()
}

#[tokio::test]
async fn ac332_a_session_makes_moves_and_removes_its_own_mark() {
    let app = billing("expect-own");
    let (until, later) = (ahead(60), ahead(120));
    let said = session(&app, json!({"what": "training\nrun 14", "until": until})).await.unwrap();
    let mark = marks(&app).remove(0);
    assert!(said.starts_with(&format!("Kept as mark {} until {until}, by its time alone: terminumd could not read this session's processes. Only that time's coming tells the project's Boss. The clock is terminum's, now ", mark.id)), "{said}");
    assert!(said.ends_with(&format!("expect {{mark: \"{0}\", until}} moves it, expect {{mark: \"{0}\", remove: \"yes\"}} removes it.", mark.id)), "{said}");
    assert_eq!((mark.what.as_str(), mark.title.as_str(), mark.by, stamp(mark.until)), ("training run 14", "importer", By::Session, until.clone()));
    assert_eq!(told_last(&app), ("Process expected".into(), "importer".into(), said.split_once(" Only that").unwrap().0.into()), "its project's Boss reads of it");
    assert_eq!(session(&app, json!({"mark": mark.id.to_string(), "until": later})).await.unwrap(), format!("Mark {} stands until {later}.", mark.id));
    assert_eq!(stamp(marks(&app)[0].until), later);
    assert_eq!(session(&app, json!({"mark": mark.id.to_string(), "remove": "yes"})).await.unwrap(), format!("Mark {} removed.", mark.id));
    assert!(marks(&app).is_empty());
    assert_eq!(session(&app, json!({"mark": mark.id.to_string(), "remove": "yes"})).await.unwrap_err(), format!("No mark {} stands in this session.", mark.id));
}

#[tokio::test]
async fn ac332_what_a_call_must_say() {
    let app = billing("expect-refused");
    for (args, why) in [
        (json!({"until": ahead(60)}), "what is required: what runs on, in a line.".to_string()),
        (json!({"what": "a".repeat(201), "until": ahead(60)}), "what is 201 characters, at most 200: say in a line what runs on.".into()),
        (json!({"what": "a run"}), "until is required: when it should be over, \"18:00\" or \"2027-01-04 12:00\".".into()),
        (json!({"what": "a run", "remove": "yes"}), "mark is required with remove: the number of the mark that leaves.".into()),
        (json!({"mark": "1"}), "mark goes with one of until, which moves it, and remove: \"yes\".".into()),
        (json!({"mark": "1", "until": ahead(5), "remove": "yes"}), "mark goes with one of until, which moves it, and remove: \"yes\".".into()),
        (json!({"mark": "1", "until": ahead(5), "what": "other"}), "mark goes with until, which moves it, or remove: another process, or other words, are a mark of their own.".into()),
    ] {
        assert_eq!(session(&app, args.clone()).await.unwrap_err(), why, "{args}");
    }
    let far = session(&app, json!({"what": "a run", "until": ahead(31 * 24 * 60)})).await.unwrap_err();
    assert!(far.starts_with("until is at most 30 days ahead, "), "{far}");
    assert!(session(&app, json!({"what": "a run", "until": "yesterday"})).await.unwrap_err().starts_with("until "));
    assert!(session(&app, json!({"what": "a run", "until": ahead(30 * 24 * 60 - 5)})).await.is_ok());
    let nobody = expect(&app, By::Session, None, of("tmux:local:t:%99"), &json!({"what": "a run", "until": ahead(60)}), None).await;
    assert_eq!(nobody.unwrap_err(), "Not kept: this session is in no project of terminum's, so nobody would read it. Go on without it.");
}

/// A session's agent changes its own marks alone; the Boss its project's.
#[tokio::test]
async fn ac332_one_changes_another_s_mark_only_as_its_boss() {
    let app = billing("expect-whose");
    let (theirs, payroll) = ("tmux:local:t:%8", "tmux:local:t:%5");
    app.tasks.with(|tx| members(tx, &[SEAT, SEVEN, theirs], &[payroll], NOW - 6000)).unwrap();
    session(&app, json!({"what": "a run", "until": ahead(60)})).await.unwrap();
    let id = marks(&app)[0].id;
    let by = async |by, project: Option<&str>, key: Option<&str>| expect(&app, by, project.map(str::to_string), key.and_then(of), &json!({"mark": id.to_string(), "until": ahead(90)}), None).await;
    for key in [theirs, payroll] {
        assert_eq!(by(By::Session, None, Some(key)).await.unwrap_err(), format!("No mark {id} stands in this session."));
    }
    assert_eq!(by(By::Boss, Some("p"), None).await.unwrap_err(), format!("No mark {id} stands there."));
    assert!(by(By::Boss, Some("b"), None).await.is_ok(), "a session's own mark is its Boss's to move");
    // the Boss's marks are of its project's sessions
    let boss = async |key: &str| expect(&app, By::Boss, Some("b".into()), of(key), &json!({"what": "a run", "until": ahead(60)}), None).await;
    assert!(boss(payroll).await.is_err());
    // named by the Boss, the pane is another session's by now
    let another = Of { life: Some(id + 1000), ..of(theirs).unwrap() };
    assert!(expect(&app, By::Boss, Some("b".into()), Some(another), &json!({"what": "a run", "until": ahead(60)}), None).await.is_err());
    let said = boss(theirs).await.unwrap();
    assert!(said.contains(" Only that time's coming tells you. "), "{said}");
    assert_eq!(app.tasks.with(|tx| list(tx, "b")).unwrap().iter().map(|m| m["by"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["session", "boss"]);
}

/// The turn a mark quiets.
fn quieted(app: &crate::app::Shared, id: i64) -> Option<String> {
    app.tasks.with(|tx| tx.query_row("SELECT turn FROM expected WHERE id = ?1", [id], |r| r.get(0)).map_err(sql)).unwrap()
}

#[tokio::test]
async fn ac332_a_mark_quiets_the_turn_it_was_made_in_and_the_boss_s_the_last_that_ended() {
    let app = billing("expect-turn");
    session(&app, json!({"what": "a run", "until": ahead(60)})).await.unwrap();
    let id = marks(&app)[0].id;
    assert_eq!(quieted(&app, id).as_deref(), Some("p1"));
    let boss = async |args: Value| expect(&app, By::Boss, Some("b".into()), of(SEVEN), &args, None).await.unwrap();
    boss(json!({"what": "early", "until": ahead(60)})).await;
    assert_eq!(quieted(&app, marks(&app)[1].id), None, "its turn runs yet");
    app.tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 6000)?;
        prompts(tx, SEVEN, "one", "p2", NOW - 5000)
    }).unwrap();
    // moved in a later turn by the session it is that turn's too; moved by the Boss it stays whose it was
    boss(json!({"mark": id.to_string(), "until": ahead(70)})).await;
    assert_eq!(quieted(&app, id).as_deref(), Some("p1"));
    session(&app, json!({"mark": id.to_string(), "until": ahead(80)})).await.unwrap();
    assert_eq!(quieted(&app, id).as_deref(), Some("p2"));
    app.tasks.with(|tx| ends(tx, "one", "p2", "ended", NOW - 4000)).unwrap();
    boss(json!({"what": "late", "until": ahead(60)})).await;
    assert_eq!(quieted(&app, marks(&app)[2].id).as_deref(), Some("p2"));
    // the conversation went on in a session of another project: its last turn there is none of %7's
    let there = "tmux:local:t:%5";
    app.tasks.with(|tx| {
        members(tx, &[SEAT, SEVEN], &[there], NOW - 3900)?;
        prompts(tx, there, "one", "p3", NOW - 3800)?;
        ends(tx, "one", "p3", "ended", NOW - 3700)
    }).unwrap();
    boss(json!({"what": "after it left", "until": ahead(60)})).await;
    assert_eq!(quieted(&app, marks(&app)[3].id), None);
}

#[tokio::test]
async fn ac332_a_mark_goes_by_the_owner_s_remove_and_with_its_session_s_project() {
    let app = billing("expect-goes");
    for _ in 0..2 {
        session(&app, json!({"what": "a run", "until": ahead(60)})).await.unwrap();
    }
    let ids: Vec<i64> = marks(&app).iter().map(|m| m.id).collect();
    app.tasks.with(|tx| {
        assert_eq!(removed(tx, "p", ids[0]).unwrap_err(), "That mark stands no more: its process ended, or it was removed.", "another project's page");
        removed(tx, "b", ids[0])
    }).unwrap();
    assert_eq!(told_last(&app).2, format!("Mark {}, removed by the owner.", ids[0]));
    app.tasks.with(|tx| left(tx, "p", 1).and_then(|()| left(tx, "b", marks_life(tx, ids[1])))).unwrap();
    assert!(marks(&app).is_empty());
    assert_eq!(told_last(&app).2, format!("Mark {}, removed: the session went to another project.", ids[1]));
}

fn marks_life(tx: &Transaction, id: i64) -> i64 {
    get(tx, id).unwrap().unwrap().life
}

/// One `ps` now of rows: pid, parent, group, user, seconds it has run, name.
fn look(rows: &[(u32, u32, u32, u32, u32, &str)]) -> Look {
    let line = |(pid, parent, group, user, age, name): &(u32, u32, u32, u32, u32, &str)| format!("{pid} {parent} {group} {user} S 0:02 1 {}:{:02} Thu Oct  8 16:17:25 2026 {name}\n", age / 60, age % 60);
    Look::new(parse(&rows.iter().map(line).collect::<String>()), now_ms(), [("%7".to_string(), "10".to_string())].into())
}

#[tokio::test]
async fn ac332_a_mark_holds_what_no_other_holds_or_what_is_named() {
    let app = billing("expect-holds");
    let look = look(&[(10, 1, 10, 501, 900, "zsh"), (20, 10, 20, 501, 890, "claude"), (30, 20, 30, 501, 300, "bash"), (31, 30, 30, 501, 300, "python3"), (40, 20, 40, 501, 200, "node"),
        (70, 1, 70, 501, 100, "trainer"), (80, 1, 80, 0, 100, "sshd")]);
    let pids = |held: Result<Vec<Held>, String>| held.map(|h| h.iter().map(|p| p.pid.clone()).collect::<Vec<_>>());
    let name = |pids: &[&str]| pids.iter().map(|p| (*p).to_string()).collect::<Vec<_>>();
    app.tasks.with(|tx| {
        let life: i64 = tx.query_row("SELECT id FROM session_lives WHERE pane_key = ?1", [SEVEN], |r| r.get(0)).map_err(sql)?;
        let number: i64 = tx.query_row("SELECT id FROM conversations WHERE session = 'one'", [], |r| r.get(0)).map_err(sql)?;
        tx.execute("DELETE FROM turn_times", []).map_err(sql)?;
        turned(tx, number, "p1", false, now_ms() - 400_000)?;
        let mark = |tx: &Transaction, by, named: Option<Vec<String>>| chosen(tx, &look, "10", ("b", life), by, named.as_deref());
        assert_eq!(pids(mark(tx, By::Session, None))?, ["30", "31", "40"]);
        let held = mark(tx, By::Session, Some(name(&["30"])))?;
        assert_eq!(pids(Ok(held.clone()))?, ["30", "31"], "with what runs under it");
        assert_eq!(named(&held).as_deref(), Some("python3 (pid 31)"), "the program, not its shell");
        tx.execute("INSERT INTO expected (project, life, title, what, until, by, procs, made_at) VALUES ('b', ?1, 't', 'w', 0, 'session', ?2, ?3)", (life, json!(held).to_string(), now_ms())).map_err(sql)?;
        assert_eq!(pids(mark(tx, By::Session, None))?, ["40"], "the rest is the next mark's");
        assert!(mark(tx, By::Boss, Some(name(&["31"]))).unwrap_err().contains(" is held by mark "));
        assert_eq!(mark(tx, By::Session, Some(name(&["31"]))).unwrap_err(), format!("Process 31 is held by mark {}: move that one, or remove it first.", tx.last_insert_rowid()));
        // one detached is named, by the session alone: the Boss marks what the agent left
        assert_eq!(pids(mark(tx, By::Session, Some(name(&["70", "40", "70"]))))?, ["40", "70"]);
        assert_eq!(mark(tx, By::Boss, Some(name(&["70"]))).unwrap_err(), "Process 70 is none that the session's agent left running: get_session names those.");
        assert_eq!(pids(mark(tx, By::Boss, Some(name(&["40"]))))?, ["40"]);
        assert_eq!(mark(tx, By::Session, Some(name(&["80"]))).unwrap_err(), "Process 80 is another user's: name one of your own.");
        Ok(())
    }).unwrap();
}
