// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The owner's purge of the journal (terminum-boss.md AC-321): what goes, what stays and still works, and that a signed-in
//! page alone reaches it. What Measure says after one: measure_tests.rs; on a live terminumd: scripts/e2e_boss_journal.py.

use axum::body::Body;
use axum::http::Request;
use axum::Router;
use tower::ServiceExt;

use super::super::answers::{self, Answer};
use super::super::journal::{done, open, page, remark, seat as event, New, Show, ACT, LOOK};
use super::super::led::Place;
use super::super::wakes::tests::{asks_human, billing, told_turn, words_waiting, NOW, SEAT, SEVEN};
use super::super::{acts, cards, looks, wakes};
use super::*;
use crate::roles::boss::Call;
use crate::roles::bossturn::Word;
use crate::tasks::ops::sql;

const PURGE: &str = "journal/purge";
const PLACE: Place = Place { conversation: Some("one"), pane: Some(SEVEN) };

/// An act of `project`'s Boss, done.
fn act(tx: &Transaction, project: &str, why: &str) -> Result<i64, String> {
    let row = open(tx, project, &New { kind: ACT, what: "add_comment", why: Some(why), ..New::default() }, ops::now())?;
    done(tx, row, "Comment kept on BILL-1.", None, ops::now()).map(|()| row)
}

fn rows(tx: &Transaction, project: &str) -> Result<Vec<(i64, String)>, String> {
    Ok(page(tx, project, Show::All, None, 0)?.0.iter().map(|r| (r["id"].as_i64().unwrap(), r["what"].as_str().unwrap().to_string())).collect())
}

fn ids(tx: &Transaction) -> Result<Vec<i64>, String> {
    Ok(rows(tx, "b")?.into_iter().map(|(id, _)| id).collect())
}

fn sure(w: &Weighed) -> Confirmed {
    Confirmed { last: w.last, which: w.which.clone() }
}

/// The owner reads what would go and confirms it.
fn purged(tx: &Transaction, project: &str) -> Result<Weighed, String> {
    let w = weigh(tx, project, None)?;
    purge(tx, project, &sure(&w), ops::now())
}

fn one<T: rusqlite::types::FromSql>(tx: &Transaction, query: &str) -> Result<T, String> {
    tx.query_row(query, [], |r| r.get(0)).map_err(sql)
}

#[tokio::test]
async fn ac321_what_the_owner_confirmed_goes_and_the_purge_is_a_row_no_purge_takes() {
    let app = billing("purge-goes");
    app.tasks.with(|tx| {
        let (first, other) = (act(tx, "b", "TOKEN is in it")?, act(tx, "p", "another project's")?);
        looks::begun(tx, "b", ("boss", "t1"), NOW)?;
        looks::cut(tx, "b", NOW)?;
        remark(tx, "b", first, "Not again.", ops::now())?;
        let w = weigh(tx, "b", None)?;
        // Turned on stays, and the start that tmux has not answered, and the remark's wake
        assert_eq!((w.rows, w.stay, w.until.is_some()), (2, 3, true), "{:?}", rows(tx, "b")?);
        let later = act(tx, "b", "made since he was asked")?;
        for wrong in [Confirmed { which: "1".into(), ..sure(&w) }, Confirmed { last: later, ..sure(&w) }] {
            assert_eq!(purge(tx, "b", &wrong, ops::now()).unwrap_err(), "The journal changed since you were asked. Nothing was purged.");
        }
        assert!(ids(tx)?.contains(&first));
        assert_eq!(purge(tx, "b", &sure(&w), ops::now())?, w);
        let left = page(tx, "b", Show::All, None, 0)?.0;
        assert!(left.iter().all(|r| r["id"] != first && r["kind"] != LOOK) && left.iter().any(|r| r["id"] == later), "{left:?}");
        let said = &left[0];
        assert_eq!((said["what"].as_str(), said["why"].as_str(), said["outcome"].as_str(), said["lasting"].as_bool()), (Some("Journal purged"), Some("by the owner"), Some("done"), Some(true)));
        let result = said["result"].as_str().unwrap();
        assert!(result.starts_with("Rows purged: 2, the newest of ") && result.ends_with(". Rows that stayed: 3."), "{result}");
        assert_eq!((one::<i64>(tx, "SELECT count(*) FROM boss_remarks")?, one::<i64>(tx, "SELECT count(*) FROM boss_looks")?), (0, 0));
        assert_eq!(rows(tx, "p")?.len(), 1, "another project's row {other} stands");
        // the next one takes the later act alone; then nothing can go
        assert_eq!(purged(tx, "b")?.rows, 1);
        assert_eq!(rows(tx, "b")?.iter().filter(|(_, what)| what == "Journal purged").count(), 2);
        assert_eq!(purged(tx, "b").unwrap_err(), "No row of this journal can go.");
        assert_eq!(page(tx, "b", Show::Seat, None, 0)?.0.iter().filter(|r| r["kind"] == "purge").count(), 2);
        Ok(())
    }).unwrap();
}

/// A remark kept in another tab since the question is no part of what was confirmed.
#[tokio::test]
async fn ac321_a_remark_made_since_he_was_asked_holds_the_purge() {
    let app = billing("purge-remark");
    app.tasks.with(|tx| {
        let row = act(tx, "b", "x")?;
        remark(tx, "b", row, "One.", ops::now())?;
        let asked = weigh(tx, "b", None)?;
        remark(tx, "b", row, "Two.", ops::now())?;
        assert!(purge(tx, "b", &sure(&asked), ops::now()).unwrap_err().starts_with("The journal changed"));
        assert_eq!(one::<i64>(tx, "SELECT count(*) FROM boss_remarks")?, 2);
        let anew = weigh(tx, "b", Some(asked.last))?;
        purge(tx, "b", &sure(&anew), ops::now()).map(drop)
    }).unwrap();
}

/// Two pages ask; the first's purge and an act's end leave as many rows to go for the second, but others.
#[tokio::test]
async fn ac321_as_many_other_rows_are_not_what_was_confirmed() {
    let app = billing("purge-same-count");
    app.tasks.with(|tx| {
        act(tx, "b", "seen by both")?;
        let going = open(tx, "b", &New { kind: ACT, what: "run_task", ..New::default() }, ops::now())?;
        let (one, two) = (weigh(tx, "b", None)?, weigh(tx, "b", None)?);
        purge(tx, "b", &sure(&one), ops::now())?;
        done(tx, going, "Started.", None, ops::now())?;
        assert_eq!(weigh(tx, "b", Some(two.last))?.rows, two.rows, "as many");
        assert!(purge(tx, "b", &sure(&two), ops::now()).unwrap_err().starts_with("The journal changed"));
        assert!(ids(tx)?.contains(&going));
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac321_the_store_lets_rows_go_only_while_a_purge_is_open() {
    let app = billing("purge-door");
    let refused = |statement: &str| app.tasks.with(|tx| tx.execute(statement, []).map_err(sql)).unwrap_err();
    app.tasks.with(|tx| { let row = act(tx, "b", "x")?; act(tx, "p", "x")?; remark(tx, "b", row, "Seen.", ops::now())?; purged(tx, "b")?; act(tx, "b", "after") }).unwrap();
    for statement in ["DELETE FROM boss_journal WHERE project = 'b'", "DELETE FROM boss_journal WHERE kind = 'purge'", "UPDATE boss_journal SET result = 'Rows purged: 0' WHERE kind = 'purge'"] {
        assert!(refused(statement).contains("Boss's journal"), "{statement}");
    }
    // an open purge lets go neither another project's row, nor one made after it, nor an earlier purge
    app.tasks.with(|tx| {
        journal::purging(tx, "b", ops::now())?;
        let later = act(tx, "b", "later")?;
        for which in ["project = 'p'".to_string(), format!("id = {later}"), "kind = 'purge'".into()] {
            assert!(tx.execute(&format!("DELETE FROM boss_journal WHERE {which}"), []).is_err(), "{which}");
        }
        Err::<(), _>("nothing of it is kept".to_string())
    }).unwrap_err();
    // one that fails halfway leaves every row and no open door
    let was = app.tasks.with(|tx| { tx.execute_batch("CREATE TRIGGER broken BEFORE DELETE ON boss_journal BEGIN SELECT RAISE(ABORT, 'the disk is full'); END").map_err(sql)?; remark(tx, "b", one(tx, "SELECT max(id) FROM boss_journal WHERE kind = 'act' AND project = 'b'")?, "Kept.", ops::now())?; rows(tx, "b") }).unwrap();
    assert!(app.tasks.with(|tx| purged(tx, "b")).unwrap_err().contains("the disk is full"));
    app.tasks.with(|tx| {
        assert_eq!((rows(tx, "b")?, one::<i64>(tx, "SELECT count(*) FROM boss_remarks")?), (was, 1));
        tx.execute_batch("DROP TRIGGER broken").map_err(sql)
    }).unwrap();
    assert!(refused("DELETE FROM boss_journal").contains("is kept 180 days") && refused("DELETE FROM boss_remarks").contains("is kept as long as its row"));
}

#[tokio::test]
async fn ac321_a_purge_leaves_what_something_depends_on() {
    let app = billing("purge-leaves");
    let answer = |question: &str, row: i64| Answer::of(&json!({"question": question, "rule": "Land what is green."}), row).unwrap();
    app.tasks.with(|tx| {
        // a call under way; an answer given; one a kept text holds; one a queued run holds; a card that asks
        let running = open(tx, "b", &New { kind: ACT, what: "run_task", ..New::default() }, ops::now())?;
        let (task, question) = asks_human(tx, "Land it?")?;
        let (queued, second) = asks_human(tx, "Wait for it?")?;
        // the first given in a look's turn, the look over; another look, of which nothing stays
        looks::begun(tx, "b", ("boss", "t0"), NOW)?;
        looks::cut(tx, "b", NOW)?;
        looks::begun(tx, "b", ("boss", "t1"), NOW)?;
        let look = one::<i64>(tx, "SELECT max(row) FROM boss_looks")?;
        let given = open(tx, "b", &New { kind: ACT, what: "run_task", look: Some(look), ..New::default() }, ops::now())?;
        done(tx, given, "Answered.", None, ops::now())?;
        looks::cut(tx, "b", NOW)?;
        let (kept, waits) = (act(tx, "b", "kept")?, act(tx, "b", "waits")?);
        tx.execute("INSERT INTO boss_answers (row, project, task, question, rule, session, conversation, given_at) VALUES (?1, 'b', ?2, ?3, 'Land what is green.', ?4, 'one', ?5)", (given, ops::key_of(tx, &task)?, &question, SEVEN, ops::now())).map_err(sql)?;
        tx.execute("INSERT INTO boss_texts (pane_key, project, title, text, reason, facts, at, answer) VALUES (?1, 'b', 'api', 'Yes.', 'x', '{}', ?2, ?3)", (SEVEN, ops::now(), json!(answer(&second, kept)).to_string())).map_err(sql)?;
        tx.execute("INSERT INTO run_waits (task, agent_id, project, status, body, at) VALUES (?1, 'a', 'b', 'TODO', ?2, 1)", (ops::key_of(tx, &queued)?, json!({"by_rule": answer(&second, waits), "manager": "boss:b"}).to_string())).map_err(sql)?;
        tx.execute("INSERT INTO run_waits (task, agent_id, project, status, body, at) VALUES (?1, 'a', 'b', 'TODO', 'not json', 1)", [ops::key_of(tx, &task)?]).map_err(sql)?;
        tx.execute("INSERT INTO boss_cards (project, about, why_you, recommended, options, at) VALUES ('b', 'Refunds', 'You decide.', 'Down.', '[]', ?1)", [ops::now()]).map_err(sql)?;
        // a call he confirmed, whose card is still to say how it ended
        let confirmed = act(tx, "b", "confirmed")?;
        tx.execute("INSERT INTO boss_cards (project, about, why_you, recommended, options, at, answer, act, how, row) VALUES ('b', 'Archive', 'x', 'x', '[]', 1, 'Confirmed.', '{}', 'confirmed', ?1)", [confirmed]).map_err(sql)?;
        // the wake of a turn was told; that of a remark waits, and its row goes
        let gone = act(tx, "b", "goes")?;
        remark(tx, "b", gone, "Ask me first.", ops::now())?;
        told_turn(tx)?;
        let waiting: Vec<String> = wakes::owed(tx, "b")?.iter().map(|w| w["wake"].as_str().unwrap().into()).collect();

        let w = purged(tx, "b")?;
        tx.execute("DELETE FROM run_waits WHERE body = 'not json'", []).map_err(sql)?;   // it stops no purge; the queue's own reads are not this test's
        let left = ids(tx)?;
        for (what, row) in [("a call under way", running), ("an answer given", given), ("a kept text's", kept), ("a queued run's", waits), ("a confirmed call's", confirmed), ("the look an answer was given in", look)] {
            assert!(left.contains(&row), "{what}: {:?}", rows(tx, "b")?);
        }
        assert!(!left.contains(&gone) && w.rows == 3, "{w:?}, {:?}", rows(tx, "b")?);
        assert!(rows(tx, "b")?.iter().any(|(_, what)| what == "Turned on"));

        // each goes on as it would have
        assert_eq!(wakes::owed(tx, "b")?.iter().map(|w| w["wake"].as_str().unwrap().to_string()).collect::<Vec<_>>(), waiting, "the owner's remark is still to be told");
        assert!(words_waiting(tx)?.contains("Ask me first."), "in his words");
        assert!(!told_turn(tx)?, "an event told of wakes nobody again");
        assert_eq!(one::<i64>(tx, "SELECT count(*) FROM boss_wakes WHERE state = 'given' AND data <> '{}'")?, 0, "what a told wake said goes with its row");
        done(tx, running, "Started.", None, ops::now())?;
        tx.execute("INSERT INTO boss_answers (row, project, task, question, rule) VALUES (?1, 'b', ?3, ?4, 'r'), (?2, 'b', ?3, ?4, 'r')", (kept, waits, ops::key_of(tx, &queued)?, &second)).map_err(sql)?;
        acts::ran(tx, confirmed, "BILL-1 is archived.")?;
        let cards = cards::list(tx, "b", 0)?;
        assert_eq!((cards.len(), cards[0]["about"].as_str(), cards[1]["act"]["outcome"].as_str(), cards[1]["act"]["result"].as_str()), (2, Some("Refunds"), Some("done"), Some("BILL-1 is archived.")), "an open card needs no row");
        answers::wrong(tx, "b", given, ops::now())?;
        let day = |tx: &Transaction| answers::acts(tx, &[ops::key_of(tx, &task)?], PLACE);
        assert!(day(tx).is_err(), "reversed: the Boss does nothing there for a day");
        purged(tx, "b")?;
        assert!(day(tx).is_err() && ids(tx)?.contains(&given), "nor after another purge");
        assert_eq!(answers::counted(tx, "b", 0, i64::MAX)?, (1, 1), "Measure counts it still");
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac321_a_deleted_project_s_journal_is_named_and_purged_but_for_its_name() {
    let app = billing("purge-deleted");
    app.tasks.with(|tx| {
        assert_eq!(deleted(tx)?, [] as [Value; 0]);
        act(tx, "b", "x")?;
        act(tx, "older", "of a project deleted before its name was kept")?;
        tx.execute("UPDATE boss_seats SET state = 'off'", []).map_err(sql)?;
        for (id, name) in [("b", "Billing"), ("p", "Payroll")] {
            crate::tasks::projects::move_tasks_to_default(tx, id, name, ops::now())?;
            tx.execute("DELETE FROM projects WHERE id = ?1", [id]).map_err(sql)?;
        }
        let names = |tx: &Transaction| Ok::<_, String>(deleted(tx)?.iter().map(|d| (d["id"].as_str().unwrap().to_string(), d["name"].as_str().map(str::to_string))).collect::<Vec<_>>());
        let mut named = names(tx)?;
        named.sort();
        assert_eq!(named, [("b".into(), Some("Billing".into())), ("older".into(), None)], "Payroll had no journal");
        // nothing comes to an end there any more: a row with none goes too
        event(tx, "b", "Seat ended", "x", ops::now())?;
        open(tx, "b", &New { kind: "wake", what: "Turn ended", ..New::default() }, ops::now())?;
        purged(tx, "b")?;
        assert_eq!(rows(tx, "b")?.into_iter().map(|(_, what)| what).collect::<Vec<_>>(), ["Journal purged", "Project deleted", "Turned on"]);
        assert!(names(tx)?.contains(&("b".into(), Some("Billing".into()))), "its name stands while a row does");
        Ok(())
    }).unwrap();
    let (secret, host) = (app.signins.create("test").unwrap(), format!("127.0.0.1:{}", app.cfg.port));
    for to in ["journal", "measure"] {
        let (status, said) = asked(crate::routes::pages(app.clone()), ("GET", to), &Value::Null, &[("host", &host), ("x-tm-session", &secret)]).await;
        let said: Value = serde_json::from_str(&said).unwrap();
        assert_eq!((status, said["name"].as_str(), said["gone"].as_bool()), (200, Some("Billing"), Some(true)), "{to}: {said}");
    }
}

/// What `router` answers to `method` on `to` of the Boss's routes, with `body` and these `headers`.
async fn asked(router: Router, (method, to): (&str, &str), body: &Value, headers: &[(&str, &str)]) -> (u16, String) {
    let mut request = Request::builder().method(method).uri(format!("/api/task-projects/b/boss/{to}")).header("content-type", "application/json");
    for (name, value) in headers { request = request.header(*name, *value); }
    let said = router.oneshot(request.body(Body::from(body.to_string())).unwrap()).await.unwrap();
    let status = said.status().as_u16();
    (status, String::from_utf8_lossy(&axum::body::to_bytes(said.into_body(), usize::MAX).await.unwrap()).into_owned())
}

#[tokio::test]
async fn ac321_no_tool_token_or_socket_reaches_the_purge() {
    let app = billing("purge-ways");
    let (w, token) = app.tasks.with(|tx| { act(tx, "b", "x")?; Ok((weigh(tx, "b", None)?, crate::roles::tokens::add(tx, "ops", "manager", "b", None, ops::now())?)) }).unwrap();
    let (body, stands) = (json!({"last": w.last, "which": w.which}), || app.tasks.with(|tx| weigh(tx, "b", None)).unwrap() == w);
    let (secret, host) = (app.signins.create("test").unwrap(), format!("127.0.0.1:{}", app.cfg.port));
    let (host, origin) = (host.as_str(), format!("http://{host}"));
    let page = || crate::routes::pages(app.clone());
    // the page's listener: no sign-in, an agent's token for one, another site's page
    for headers in [vec![("host", host)], vec![("host", host), ("x-tm-session", &token)], vec![("host", host), ("authorization", &token)], vec![("host", host), ("x-tm-session", &secret), ("origin", "https://evil.example")]] {
        for method in ["GET", "POST"] {
            let (status, said) = asked(page(), (method, PURGE), &body, &headers).await;
            assert!([401, 403].contains(&status), "{method} {headers:?}: {status} {said}");
        }
    }
    // terminumd's command socket, which every agent of the user's can open, and a host's Agent: no such route
    let agent = || crate::routes::agent(crate::app::FileState::new(&crate::config::Env::read(0, "terminum")), "t".into());
    for (what, router, headers) in [("the socket", crate::sock::routes(app.clone()), vec![]), ("the Agent", agent(), vec![("host", crate::agent::HOST), ("x-tm-token", "t")])] {
        for method in ["GET", "POST"] {
            assert_eq!(asked(router.clone(), (method, PURGE), &body, &headers).await.0, 404, "{method} {what}");
        }
    }
    // a tool of no role (cli/mcp_meta_tests.rs reads their lists; a manager's session, a worker's and its token: roles/tests.rs):
    // called with a manager's token, by a session, by the Boss in its owner's own turn. Nothing outside boss/ sees `purge`.
    for tool in ["purge_journal", "purge", PURGE] {
        let boss = Call { key: SEAT.into(), project: "b".into(), other: false, word: Word::Turn, tool: tool.into(), args: body.clone(), why: Some("x".into()) };
        assert!(crate::roles::by_token(&app, &json!({"token": token, "tool": tool, "args": body})).await.is_err(), "a token: {tool}");
        assert!(crate::roles::in_pane(&app, SEVEN, true, false, tool, &body).await.is_err(), "a session: {tool}");
        assert!(crate::roles::boss::run(&app, boss).await.is_err(), "the Boss: {tool}");
    }
    assert!(stands(), "nothing went");
    // the signed-in page
    let mine = [("host", host), ("x-tm-session", secret.as_str()), ("origin", origin.as_str())];
    assert_eq!(asked(page(), ("GET", PURGE), &Value::Null, &mine).await, (200, json!(w).to_string()));
    assert_eq!(asked(page(), ("POST", PURGE), &body, &mine).await, (200, json!(w).to_string()));
    assert!(!stands());
    let (status, said) = asked(page(), ("POST", PURGE), &body, &mine).await;
    assert!(status == 400 && said.contains("The journal changed since you were asked"), "{status} {said}");
}
