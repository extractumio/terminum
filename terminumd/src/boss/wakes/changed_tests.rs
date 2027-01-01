// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What changed between an event, its wake and its facts (terminum-boss.md AC-323): another project, another conversation,
//! another turn, another wait; and what a text holds of the longest.

use super::*;
use crate::boss::{brief, typing};
use crate::tmux::turnmark;

/// A task of `project`, on the row of session %7 where `linked`.
fn task(tx: &Transaction, project: &str, title: &str, linked: bool) -> Result<String, String> {
    let id = ops::create(tx, HUMAN, NewTask { title: title.into(), text: "body".into(), project: Some(project.into()), ..Default::default() }, NOW)?.id;
    if linked {
        tx.execute("UPDATE tasks SET session_key = ?2 WHERE slug = ?1", [id.as_str(), SEVEN]).map_err(sql)?;
    }
    Ok(id)
}

fn all_of(wakes: &[Wake]) -> Told {
    Told { wakes: wakes.iter().map(|w| w.id).collect(), ..Told::default() }
}

/// A wake of %7's subagent "s1", silent for twenty minutes in the conversation in front.
fn silent(tx: &Transaction) -> Result<(), String> {
    let (conversation, stay): (i64, i64) = tx.query_row("SELECT c.id, s.id FROM conversations c, session_stays s JOIN session_lives l ON l.id = s.life WHERE l.pane_key = ?1 AND c.session = 'one'", [SEVEN], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)?;
    let sub = |silent| crate::tmux::hookstate::subs::SubsSeen { session: "one".into(), main: None, all: vec![crate::tmux::hookstate::subs::SubSeen { id: "s1".into(), kind: "Explore".into(), silent: std::time::Duration::from_secs(silent), tool: false }] };
    (0..=40u64).try_for_each(|n| quiet::counted(tx, "b", &quiet::Session { conversation, stay, key: SEVEN.into(), seen: Some(sub(n * 30)), busy: Some(false) }, "Parser", NOW + n as i64 * 30))
}

#[tokio::test]
async fn ac323_a_task_of_another_project_is_not_told_and_many_are_counted() {
    let app = billing("wakes-tasks");
    let (wakes, ids) = app.tasks.with(|tx| {
        task(tx, "p", "Payroll's own secret", true)?;
        let ids = (0..70).map(|n| task(tx, "b", &format!("{n} {}", "😀".repeat(150)), true)).collect::<Result<Vec<_>, _>>()?;
        silent(tx)?;
        assert_eq!(tx.query_row("SELECT task FROM boss_journal WHERE kind = 'wake'", [], |r| r.get::<_, String>(0)).map_err(sql)?, ids[0]);
        Ok((standing(tx, "b", NOW + 1200)?, ids))
    }).unwrap();
    let facts = facts::compose(&app, "b", wakes, facts::OF_A_PROMPT).await.unwrap().unwrap();
    assert!(facts.text.contains(&format!("Its tasks: {} “0 ", ids[0])) && facts.text.contains(&format!("{} “4 ", ids[4])) && facts.text.contains(" and 65 more.") && !facts.text.contains("Payroll"), "{}", facts.text);
    assert!(facts.text.encode_utf16().count() < facts::OF_A_PROMPT);
}

#[tokio::test]
async fn ac323_what_was_gathered_is_told_only_while_it_stands() {
    let app = billing("wakes-stand");
    app.tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        raised(tx, NOW)?;
        let told = all_of(&waiting(tx, "b")?);
        assert!(stand(tx, "b", &told)?);
        members(tx, &[SEAT], &[SEVEN], NOW + 1)?;
        assert!(!stand(tx, "b", &told)?, "it is Payroll's now: what was read of it may be that one's");
        members(tx, &[SEAT, SEVEN], &[], NOW + 2)?;
        prompts(tx, SEVEN, "one", "p2", NOW + 3)?;
        ends(tx, "one", "p2", "ended", NOW + 4)?;
        raised(tx, NOW + 400)?;
        let told = all_of(&standing(tx, "b", NOW + 400)?);
        assert!(stand(tx, "b", &told)?);
        prompts(tx, SEVEN, "two", "q1", NOW + 401)?;
        assert!(!stand(tx, "b", &told)?, "another conversation is in front");
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac323_a_conversation_back_in_its_pane_is_in_front_again() {
    let app = billing("wakes-back");
    app.tasks.with(|tx| {
        prompts(tx, SEVEN, "two", "q1", NOW - 600)?;
        ends(tx, "two", "q1", "ended", NOW - 590)?;
        assert_eq!(turns_due(tx, NOW)?, ["q1"]);
        for turn in ["p2", "p3"] { prompts(tx, SEVEN, "one", turn, NOW - 500)?; }
        ends(tx, "one", "p3", "ended", NOW - 400)?;
        assert_eq!(turns_due(tx, NOW)?, ["p3"]);
        let runs: i64 = tx.query_row("SELECT count(*) FROM conversation_runs r JOIN conversations c ON c.id = r.conversation WHERE c.session = 'one'", [], |r| r.get(0)).map_err(sql)?;
        assert_eq!(runs, 2, "one a time in front");
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac323_a_turn_begun_while_terminumd_was_down_ends_the_one_before() {
    let app = billing("wakes-begun");
    app.tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        assert_eq!(turns_due(tx, NOW)?, ["p1"]);
        Ok(())
    }).unwrap();
    let mark = turnmark::value("claude", "one", "p2", false).unwrap();
    lives::marked(&app, &[("%7".into(), String::new(), String::new(), mark.clone())]);
    lives::caught_up(&app).await.unwrap();
    app.tasks.with(|tx| {
        assert_eq!(turns_due(tx, NOW)?, [""; 0], "p2 runs");
        over(tx, "one", End::Begun("p1".into()), NOW)?;
        ends(tx, "one", "p2", "ended", NOW - 350)?;
        over(tx, "one", End::Begun("p2".into()), NOW)?;
        assert_eq!(turns_due(tx, NOW)?, ["p2"], "an old mark opens none again");
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac323_a_task_that_waits_anew_is_told_by_its_own_wake_alone() {
    let app = billing("wakes-anew");
    let first = app.tasks.with(|tx| {
        let id = task(tx, "b", "Pay twice", false)?;
        ops::move_to(tx, HUMAN, &id, "WAIT FOR HUMAN", NOW + 1)?;
        asks(tx, NOW - 8900, NOW + 2)?;
        let first = standing(tx, "b", NOW + 2)?;
        ops::move_to(tx, HUMAN, &id, "TODO", NOW + 3)?;
        ops::move_to(tx, HUMAN, &id, "WAIT FOR HUMAN", NOW + 4)?;
        assert!(!stand(tx, "b", &all_of(&first))?);
        Ok(first)
    }).unwrap();
    assert_eq!(facts::compose(&app, "b", first, facts::OF_A_PROMPT).await.unwrap(), None);
}

#[tokio::test]
async fn ac323_a_remark_outlives_its_row() {
    let app = billing("wakes-old");
    let wakes = app.tasks.with(|tx| {
        let now = ops::now();
        let row = journal::open(tx, "b", &New { kind: "act", what: "add_comment", session: Some("Parser"), ..New::default() }, now - 180 * 86400 - 5)?;
        journal::remark(tx, "b", row, "Never pay twice", now - 60)?;
        assert_eq!(journal::prune(tx)?, 1);
        assert!(!there(tx, "SELECT EXISTS (SELECT 1 FROM boss_remarks)", [])?);
        standing(tx, "b", now)
    }).unwrap();
    let facts = facts::compose(&app, "b", wakes, facts::OF_A_PROMPT).await.unwrap().unwrap();
    assert!(facts.text.contains("of your journal (add_comment, Parser):\nNever pay twice"), "{}", facts.text);
}

#[tokio::test]
async fn ac323_a_subagent_that_ended_since_the_last_look_is_not_told_of() {
    let app = billing("wakes-ended");
    let (now, ev) = (std::time::Instant::now(), |event: &str, more: Value| {
        let mut e = json!({"agent": "claude", "session": "one", "turn": "p1", "event": event});
        e.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        e
    });
    app.hooks.apply(SEVEN, &ev("UserPromptSubmit", json!({"prompt": "go"})), now);
    app.hooks.apply(SEVEN, &ev("SubagentStart", json!({"sub": "s1", "subtype": "Explore"})), now);
    let compose = || async {
        let wakes = app.tasks.with(|tx| waiting(tx, "b")).unwrap();
        facts::compose(&app, "b", wakes, facts::OF_A_PROMPT).await.unwrap().map(|f| f.text)
    };
    app.tasks.with(silent).unwrap();
    let text = compose().await.unwrap();
    assert!(text.contains("waits for 1 subagent, silent and idle: “Explore” for 20 minutes"), "{text}");
    app.hooks.apply(SEVEN, &ev("SubagentStop", json!({"sub": "s1", "subtype": "Explore"})), now);
    assert_eq!(compose().await, None);
}

#[tokio::test]
async fn ac323_a_press_waits_until_what_is_typed_into_the_seat_is_sent() {
    let app = billing("wakes-press");
    let again = || app.tasks.with(|tx| seat::of(tx, "b")).unwrap().unwrap().again.is_some();
    let typing = typing::still(&app).await;
    let press = tokio::spawn(crate::boss::api::restart(axum::extract::State(app.clone()), axum::extract::Path("b".into())));
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!press.is_finished() && !again());
    drop(typing);
    press.await.unwrap();
    assert!(again());
}

#[tokio::test]
async fn ac323_times_are_compared_as_they_were_kept() {
    let app = billing("wakes-times");
    app.tasks.with(|tx| {
        let day = 86_400_000;
        let typed = |tx: &Transaction, at: i64| {
            tx.execute("DELETE FROM inputs", []).map_err(sql)?;
            tx.execute("INSERT INTO inputs (at, ended, sender, component, kind, text, bytes, pane, version) VALUES (?1, ?1, ?2, 'page', 'keys', 'x', 1, ?3, '1')", (at, HUMAN, SEVEN)).map_err(sql)?;
            find::typed(tx, SEVEN, NOW * 1000 - 300_000)
        };
        assert_eq!((typed(tx, NOW * 1000 - day)?, typed(tx, NOW * 1000 - 301_000)?, typed(tx, NOW * 1000 - 299_000)?), (false, false, true));
        // its end and its move within one second: it was Billing's
        lives::ended(tx, &Over { agent: "claude".into(), session: "one".into(), end: End::Turn("p1".into(), "ended"), running: Vec::new(), at: NOW * 1000 - 400_900 })?;
        lives::settled(tx, &Saved { list: vec![
            Project { id: "b".into(), name: "b".into(), color: 0, host: None, dir: "/w".into(), members: vec![SEAT.into()] },
            Project { id: "p".into(), name: "p".into(), color: 0, host: None, dir: "/w".into(), members: vec![SEVEN.into()] },
        ], ..Saved::default() }, NOW * 1000 - 400_100)?;
        assert!(find::ended(tx, "p", "", NOW - 8900, NOW)?.is_empty());
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac323_the_oldest_event_goes_first_however_late_it_is_found() {
    let app = billing("wakes-order");
    app.tasks.with(|tx| {
        let row = journal::open(tx, "b", &New { kind: "act", what: "add_comment", ..New::default() }, NOW)?;
        journal::remark(tx, "b", row, "third", NOW + 180)?;
        let id = task(tx, "b", "Second", false)?;
        ops::move_to(tx, HUMAN, &id, "WAIT FOR HUMAN", NOW + 120)?;
        asks(tx, NOW - 8900, NOW + 240)?;
        ends(tx, "one", "p1", "ended", NOW - 240)?;
        raised(tx, NOW + 240)?;
        assert_eq!(waiting(tx, "b")?.iter().map(|w| (w.kind, w.at - NOW)).collect::<Vec<_>>(), [(Kind::Turn, 60), (Kind::Asks, 120), (Kind::Remark, 180)]);
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac323_two_that_read_the_brief_at_once_are_told_once() {
    let app = billing("wakes-twice");
    let id = app.tasks.with(|tx| {
        tx.execute("UPDATE boss_chapters SET brief = 'owed'", []).map_err(sql)?;
        let row = journal::open(tx, "b", &New { kind: "act", what: "add_comment", ..New::default() }, NOW)?;
        journal::remark(tx, "b", row, "Never pay twice", NOW)?;
        tx.query_row("SELECT 'brief_' || id FROM boss_chapters", [], |r| r.get::<_, String>(0)).map_err(sql)
    }).unwrap();
    let (one, two) = tokio::join!(brief::read(&app, "b", &id, true), brief::read(&app, "b", &id, true));
    let told = [one.unwrap(), two.unwrap()].iter().filter(|b| b.contains("\nNever pay twice")).count();
    assert_eq!((told, app.tasks.with(states).unwrap()), (1, vec!["waiting".to_string()]), "until it went on after the answer");
    brief::went_on(&app, "b", Some("boss")).unwrap().await.unwrap();
    assert_eq!(app.tasks.with(states).unwrap(), ["given"]);
}

#[tokio::test]
async fn ac323_a_brief_read_too_late_tells_of_no_wake_and_counts_for_nothing() {
    for (case, left) in [("taken", "read"), ("cut", "owed")] {
        let app = billing(&format!("wakes-late-brief-{case}"));
        let id = app.tasks.with(|tx| {
            tx.execute("UPDATE boss_chapters SET brief = 'owed'", []).map_err(sql)?;
            let row = journal::open(tx, "b", &New { kind: "act", what: "add_comment", ..New::default() }, NOW)?;
            journal::remark(tx, "b", row, "Never pay twice", NOW)?;
            tx.query_row("SELECT 'brief_' || id FROM boss_chapters", [], |r| r.get::<_, String>(0)).map_err(sql)
        }).unwrap();
        // it has gathered what it tells, and waits for the hooks' turn, held by a thread of the test's
        let (a, (free, wait), (has, had)) = (app.clone(), std::sync::mpsc::channel::<()>(), std::sync::mpsc::channel::<()>());
        let holds = std::thread::spawn(move || { let _turn = a.boss.hearing.lock(); has.send(()).unwrap(); wait.recv().unwrap(); });
        had.recv().unwrap();
        let a = app.clone();
        let reads = tokio::spawn(async move { brief::read(&a, "b", &id, true).await.unwrap() });
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        if case == "taken" {
            // another's answer arrives meanwhile
            app.tasks.with(|tx| tx.execute("UPDATE boss_chapters SET brief = 'read'", []).map(drop).map_err(sql)).unwrap();
        } else {
            // the owner's Esc cut the call, and his prompt follows
            ["PostToolUseFailure", "UserPromptSubmit"].iter().for_each(|event| brief::hook(&app, "b", &json!({"event": event, "session": "boss"})));
        }
        free.send(()).unwrap();
        assert!(!reads.await.unwrap().contains("\nNever pay twice"), "{case}");
        holds.join().unwrap();
        assert!(app.boss.answered.lock().of.is_empty() && brief::went_on(&app, "b", None).is_none(), "{case}: nothing waits to arrive");
        assert_eq!(app.tasks.with(|tx| tx.query_row("SELECT brief FROM boss_chapters", [], |r| r.get::<_, String>(0)).map_err(sql)).unwrap(), left, "{case}");
    }
}

#[tokio::test]
async fn ac323_a_long_line_is_whole_while_there_is_room_and_said_to_be_cut_when_not() {
    let app = billing("wakes-long");
    let asked = |text: String| {
        let app = app.clone();
        async move {
            let wakes = app.tasks.with(|tx| {
                tx.execute("DELETE FROM boss_wakes", []).map_err(sql)?;
                let id = ops::create(tx, HUMAN, NewTask { title: "Pay".into(), text: "body".into(), project: Some("b".into()), ..Default::default() }, NOW)?;
                let one = |n: usize| json!({"recommended": "a", "options": [{"id": "a", "label": format!("{n} {}", "😀".repeat(200))}, {"id": "b", "label": "No"}]});
                crate::tasks::comments::wait_for_owner(tx, HUMAN, &id, &text, &json!({"kind": "strategic", "decisions": (0..2).map(one).collect::<Vec<_>>()}), NOW + 1)?;
                asks(tx, NOW - 8900, NOW + 2)?;
                standing(tx, "b", NOW + 3)
            }).unwrap();
            facts::compose(&app, "b", wakes, facts::OF_A_PROMPT).await.unwrap().unwrap().text
        }
    };
    let whole = asked(format!("{} but only once", "Pay ".repeat(120))).await;
    assert!(whole.contains(" but only once") && whole.contains("\nThe question:\n"), "{whole}");
    let cut = asked("😀".repeat(6000)).await;
    assert!(cut.contains("The question, cut (get_task ") && cut.contains(" gives it whole):") && cut.contains("| b: No\n| 😀"), "{cut}");
    assert!((facts::OF_A_PROMPT - 1000..=facts::OF_A_PROMPT).contains(&cut.encode_utf16().count()), "{}", cut.encode_utf16().count());
}

#[tokio::test]
async fn ac323_a_manual_check_is_the_owners_even_when_operational() {
    let app = billing("wakes-check");
    let wakes = app.tasks.with(|tx| {
        let id = task(tx, "b", "Check the first tap", false)?;
        crate::tasks::comments::wait_for_owner(tx, crate::tasks::store::DISPATCHER, &ops::get(tx, &id)?,
            "Check the first tap", &json!({"kind": "operational", "closes": "yes"}), NOW)?;
        asks(tx, NOW - 8900, NOW + 2)?;
        waiting(tx, "b")
    }).unwrap();
    let facts = facts::compose(&app, "b", wakes, facts::OF_A_PROMPT).await.unwrap().unwrap();
    assert!(facts.text.contains("Only the owner can check") && !facts.text.contains("answer it with run_task"), "{}", facts.text);
}
