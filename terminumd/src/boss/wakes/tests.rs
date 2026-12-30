// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What wakes a Boss and how its facts reach it (terminum-boss.md AC-323), as the store and the hooks decide it; with
//! tmux and a seat: scripts/e2e_boss_wakes.py.

use rusqlite::Transaction;
use serde_json::{json, Value};

use super::*;
use crate::app::Shared;
use crate::boss::lives::{self, Began, End, Heard, Over};
use crate::boss::seat::{self, Change};
use crate::page::projects::Project;
use crate::tasks::ops::NewTask;
use crate::tasks::projects::Saved;
use crate::tasks::store::HUMAN;

pub(in crate::boss) const SEAT: &str = "tmux:local:t:%9";
pub(in crate::boss) const SEVEN: &str = "tmux:local:t:%7";
pub(in crate::boss) const NOW: i64 = 1_800_000_000;

/// Billing's Boss in %9 and its session %7, whose conversation "one" is in front, all there since long.
pub(in crate::boss) fn billing(tag: &str) -> Shared {
    let (_, app) = crate::testutil::app_with_tasks(tag);
    app.tasks.with(|tx| {
        tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('b', 'Billing', 1, '/w', 0), ('p', 'Payroll', 2, '/w', 1)", []).map_err(sql)?;
        crate::tasks::slugs::fill(tx)?;
        tx.execute("INSERT INTO agents (id, project, name, kind, command, effort, color, at_once) VALUES ('a', 'b', 'Opus', 'claude', 'claude', '', 0, 2)", []).map_err(sql)?;
        members(tx, &[SEAT, SEVEN], &[], NOW - 9000)?;
        seat::change(tx, "b", &Change { on: Some(true), agent: Some("a".into()), ..Change::default() })?;
        let seat = seat::of(tx, "b")?.unwrap();
        seat::starting(tx, &seat, SEAT, "mark", &["claude".into()], "turned on", NOW - 8000)?;
        seat::heard(tx, SEAT, "boss", NOW - 8000)?;
        tx.execute("UPDATE boss_chapters SET brief = 'read'", []).map_err(sql)?;
        tx.execute("UPDATE boss_seats SET begins_at = NULL", []).map_err(sql)?;
        turned_on(tx, "b", NOW - 8000)?;
        prompts(tx, SEVEN, "one", "p1", NOW - 7000)
    }).unwrap();
    app
}

pub(in crate::boss) fn members(tx: &Transaction, b: &[&str], p: &[&str], at: i64) -> Result<(), String> {
    let project = |id: &str, members: &[&str]| Project { id: id.into(), name: id.into(), color: 0, host: None, dir: "/w".into(), members: members.iter().map(|m| (*m).to_string()).collect() };
    lives::settled(tx, &Saved { list: vec![project("b", b), project("p", p)], ..Saved::default() }, at * 1000)
}

pub(in crate::boss) fn prompts(tx: &Transaction, key: &str, session: &str, turn: &str, at: i64) -> Result<(), String> {
    lives::heard(tx, &Heard { key: key.into(), agent: "claude".into(), session: session.into(), path: format!("/t/{session}"), began: Began::Before, turn: Some((turn.into(), "human".into())), at: at * 1000 })
}

pub(in crate::boss) fn over(tx: &Transaction, session: &str, end: End, at: i64) -> Result<(), String> {
    lives::ended(tx, &Over { agent: "claude".into(), session: session.into(), end, running: Vec::new(), at: at * 1000 })
}

pub(in crate::boss) fn ends(tx: &Transaction, session: &str, turn: &str, how: &'static str, at: i64) -> Result<(), String> {
    over(tx, session, End::Turn(turn.into(), how), at)
}

/// A task of Billing's that waits with `question` for its owner: its ID, and the question's.
pub(in crate::boss) fn asks_human(tx: &Transaction, question: &str) -> Result<(String, String), String> {
    let t = ops::create(tx, HUMAN, NewTask { title: question.into(), project: Some("b".into()), ..Default::default() }, NOW)?;
    let event = ops::log(tx, &t.key, crate::tasks::store::DISPATCHER, "comment", question, Some(&json!({"questions": true, "question": {"kind": "operational"}})), ops::now())?;
    ops::move_to(tx, crate::tasks::store::DISPATCHER, &t.id, "WAIT FOR HUMAN", ops::now())?;
    Ok((t.id, event))
}

/// The end of one and the same turn wakes the Boss, which is told of it: whether it was news.
pub(in crate::boss) fn told_turn(tx: &Transaction) -> Result<bool, String> {
    let event = Event { kind: Kind::Turn, of: "1:p1".into(), stay: None, session: Some("api".into()), task: None, data: json!({"words": "a screen's last lines"}), at: NOW };
    let news = raise(tx, "b", &event, ops::now())?;
    if news { end(tx, one_of(tx, "turn")?, "given", "Given to the Boss with a prompt.", ops::now())?; }
    Ok(news)
}

fn one_of(tx: &Transaction, kind: &str) -> Result<i64, String> {
    tx.query_row("SELECT id FROM boss_wakes WHERE kind = ?1", [kind], |r| r.get(0)).map_err(sql)
}

/// What the wakes that wait hold to tell.
pub(in crate::boss) fn words_waiting(tx: &Transaction) -> Result<String, String> {
    Ok(waiting(tx, "b")?.iter().map(|w| w.data.to_string()).collect())
}

/// The kinds of the wakes that wait and still have their cause.
pub(in crate::boss) fn waiting_kinds(tx: &Transaction, at: i64) -> Result<Vec<String>, String> {
    Ok(standing(tx, "b", at)?.iter().map(|w| w.kind.word().to_string()).collect())
}

fn turns_due(tx: &Transaction, now: i64) -> Result<Vec<String>, String> {
    Ok(find::ended(tx, "b", SEAT, NOW - 8900, now)?.into_iter().map(|e| e.turn).collect())
}

/// Raises the wake of each turn that is due at `now`: how many.
fn raised(tx: &Transaction, now: i64) -> Result<usize, String> {
    let due = find::ended(tx, "b", SEAT, NOW - 8900, now)?;
    for e in &due {
        raise(tx, "b", &e.event("Parser".into(), None), now)?;
    }
    Ok(due.len())
}

/// Raises the wake of each task that waits since `from`.
fn asks(tx: &Transaction, from: i64, now: i64) -> Result<(), String> {
    find::asked(tx, "b", from)?.iter().try_for_each(|e| raise(tx, "b", e, now).map(drop))
}

fn other(tx: &Transaction, n: i64, at: i64) -> Result<bool, String> {
    raise(tx, "b", &Event { kind: Kind::Remark, of: format!("x{n}"), stay: None, session: None, task: None, data: json!({}), at }, at)?;
    tx.execute("UPDATE boss_wakes SET kind = 'turn', data = '{}' WHERE about = ?1", [format!("remark:x{n}")]).map(|n| n == 1).map_err(sql)
}

fn states(tx: &Transaction) -> Result<Vec<String>, String> {
    ops::rows(tx, "SELECT state FROM boss_wakes ORDER BY id", [], |r| r.get(0))
}

/// The journal's rows of wakes: what, and its end.
fn journal_rows(tx: &Transaction) -> Result<Vec<(String, String)>, String> {
    ops::rows(tx, "SELECT what, coalesce(outcome || ' ' || result, 'open') FROM boss_journal WHERE kind = 'wake' ORDER BY id", [], |r| Ok((r.get(0)?, r.get(1)?)))
}

#[tokio::test]
async fn ac323_a_turn_s_end_wakes_once_after_five_minutes() {
    let app = billing("wakes-turn");
    app.tasks.with(|tx| {
        assert_eq!(turns_due(tx, NOW)?, [""; 0], "it runs");
        ends(tx, "one", "p1", "asks", NOW - 400)?;
        assert_eq!(turns_due(tx, NOW - 101)?, [""; 0], "not five minutes yet");
        assert_eq!(turns_due(tx, NOW - 100)?, ["p1"]);
        assert_eq!((raised(tx, NOW)?, raised(tx, NOW)?), (1, 0), "one wake for one end");
        // told of, and long ago: it is no news again
        given(tx, "b", &Told { wakes: vec![waiting(tx, "b")?[0].id], ..Told::default() }, "Given.", NOW)?;
        assert_eq!((raised(tx, NOW + 300_000)?, journal_rows(tx)?), (0, vec![("Turn ended".into(), "done Given.".into())]));
        // the seat's own turn is none
        prompts(tx, SEAT, "boss", "s1", NOW - 500)?;
        ends(tx, "boss", "s1", "ended", NOW - 400)?;
        assert_eq!(turns_due(tx, NOW)?, [""; 0]);
        // one over before the seat was turned on
        prompts(tx, SEVEN, "one", "p2", NOW - 9400)?;
        ends(tx, "one", "p2", "ended", NOW - 9300)?;
        assert_eq!(turns_due(tx, NOW)?, [""; 0]);
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac323_an_end_heard_late_or_never_begun_is_put_in_its_place() {
    let app = billing("wakes-late");
    app.tasks.with(|tx| {
        let last = |tx: &Transaction| tx.query_row("SELECT turn, how, at FROM last_turns", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, i64>(2)?))).map_err(sql);
        prompts(tx, SEVEN, "one", "p2", NOW - 600)?;
        ends(tx, "one", "p1", "ended", NOW - 599)?;
        assert_eq!(last(tx)?, ("p2".into(), None, (NOW - 600) * 1000), "a later turn has begun");
        ends(tx, "one", "p2", "ended", NOW - 500)?;
        ends(tx, "one", "p2", "asks", NOW - 100)?;
        assert_eq!(last(tx)?, ("p2".into(), Some("ended".into()), (NOW - 500) * 1000), "the pane's mark says again what the hooks said");
        ends(tx, "one", "p3", "asks", NOW - 50)?;
        assert_eq!(last(tx)?, ("p3".into(), Some("asks".into()), (NOW - 50) * 1000), "it began while terminumd was down");
        over(tx, "one", End::Agent, NOW)?;
        assert!(last(tx).is_err(), "its agent ended: no turn waits for anybody");
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac323_a_session_that_left_takes_its_wakes_and_turns_with_it() {
    let app = billing("wakes-left");
    app.tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        members(tx, &[SEAT], &[SEVEN], NOW - 200)?;
        assert_eq!(turns_due(tx, NOW)?, [""; 0], "it is Payroll's now");
        assert!(find::ended(tx, "p", "", NOW - 8900, NOW)?.is_empty(), "and its end was Billing's");
        members(tx, &[SEAT, SEVEN], &[], NOW - 100)?;
        assert_eq!(turns_due(tx, NOW)?, [""; 0], "back again: that end is of the time before");
        prompts(tx, SEVEN, "one", "p2", NOW + 10)?;
        ends(tx, "one", "p2", "ended", NOW + 20)?;
        assert_eq!(raised(tx, NOW + 400)?, 1);
        assert_eq!(standing(tx, "b", NOW + 400)?.len(), 1);
        members(tx, &[SEAT], &[SEVEN], NOW + 500)?;
        assert_eq!((standing(tx, "b", NOW + 500)?.len(), journal_rows(tx)?[0].1.clone()), (0, "refused Not given: the session closed, left the project, or began another conversation.".into()));
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac323_a_new_turn_or_an_answered_task_ends_its_wake() {
    let app = billing("wakes-passed");
    app.tasks.with(|tx| {
        ends(tx, "one", "p1", "ended", NOW - 400)?;
        raised(tx, NOW)?;
        prompts(tx, SEVEN, "one", "p2", NOW + 1)?;
        assert!(standing(tx, "b", NOW + 2)?.is_empty());
        let id = ops::create(tx, HUMAN, NewTask { title: "Pay twice".into(), text: "body".into(), project: Some("b".into()), ..Default::default() }, NOW)?.id;
        asks(tx, NOW - 8900, NOW)?;
        assert!(standing(tx, "b", NOW)?.is_empty(), "it waits for nobody");
        ops::move_to(tx, HUMAN, &id, "WAIT FOR HUMAN", NOW + 3)?;
        for _ in 0..2 { asks(tx, NOW - 8900, NOW + 4)?; }
        assert_eq!(standing(tx, "b", NOW + 4)?.iter().map(|w| w.kind).collect::<Vec<_>>(), [Kind::Asks], "once");
        // out and in again: the first entry is history, the second is news
        ops::move_to(tx, HUMAN, &id, "TODO", NOW + 5)?;
        ops::move_to(tx, HUMAN, &id, "WAIT FOR HUMAN", NOW + 5)?;
        asks(tx, NOW - 8900, NOW + 6)?;
        assert_eq!((standing(tx, "b", NOW + 6)?.len(), states(tx)?), (1, vec!["gone".into(), "gone".into(), "waiting".to_string()]));
        // one that waited before the seat was turned on is no news
        asks(tx, NOW + 60, NOW + 60)?;
        assert_eq!(states(tx)?.len(), 3);
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac323_behind_a_draft_the_owner_s_words_and_the_ten_oldest_stay() {
    let app = billing("wakes-draft");
    app.tasks.with(|tx| {
        for n in 0..13 { assert!(other(tx, n, NOW + n)?); }
        let row = journal::open(tx, "b", &New { kind: "act", what: "add_comment", ..New::default() }, NOW)?;
        for text in ["first", "second"] { journal::remark(tx, "b", row, text, NOW + 20)?; }
        for _ in 0..2 { behind_a_draft(tx, "b", NOW + 30)?; }
        let stay = waiting(tx, "b")?;
        assert_eq!((stay.len(), stay.iter().filter(|w| w.kind.owners()).count()), (12, 2));
        assert_eq!(left_out(tx, "b")?.0, 3);
        // a later wake said how many: one row counts them, and no other does
        let told = Told { wakes: stay.iter().map(|w| w.id).collect(), left: left_out(tx, "b")?.1, digest: None };
        given(tx, "b", &told, "Given.", NOW + 40)?;
        assert_eq!((left_out(tx, "b")?.0, waiting(tx, "b")?.len()), (0, 0));
        assert_eq!(journal_rows(tx)?.last().unwrap(), &("Wakes left out".into(), "done 3 left out behind the owner's draft: the Boss was told how many.".into()));
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac323_a_new_chapter_keeps_the_last_quarter_of_an_hour_and_every_remark() {
    let app = billing("wakes-chapter");
    app.tasks.with(|tx| {
        other(tx, 1, NOW - 901)?;
        other(tx, 2, NOW - 899)?;
        let row = journal::open(tx, "b", &New { kind: "act", what: "add_comment", ..New::default() }, NOW - 5000)?;
        journal::remark(tx, "b", row, "why so late", NOW - 5000)?;
        assert!(seat::heard(tx, SEAT, "boss2", NOW)?);
        assert_eq!(states(tx)?, ["gone", "waiting", "waiting"]);
        // turned off, a remark is kept all the same; with its project deleted, there is no Boss to hear it
        seat::change(tx, "b", &Change { on: Some(false), ..Change::default() })?;
        journal::remark(tx, "b", row, "and this", NOW + 1)?;
        assert_eq!(states(tx)?.len(), 4);
        tx.execute("UPDATE boss_seats SET state = 'off'", []).map_err(sql)?;
        crate::tasks::projects::move_tasks_to_default(tx, "b", "Billing", NOW)?;
        tx.execute("DELETE FROM projects WHERE id = 'b'", []).map_err(sql)?;
        journal::remark(tx, "b", row, "and this", NOW + 2)?;
        assert!(states(tx)?.is_empty());
        Ok(())
    }).unwrap();
}

/// A look at %7's one subagent: seconds since its last event, whether a tool of its runs, whether its processes work.
fn clock(idle: i64, began: i64, looked: i64) -> quiet::Clock {
    quiet::Clock { sub: "s".into(), kind: "Explore".into(), idle, began, looked, told: false }
}

#[test]
fn ac323_only_seen_idle_silence_counts() {
    let mut c = clock(0, 0, 0);
    for at in 1..=40 { c.look(Some((at * 30, false)), Some(false), at * 30); }
    assert_eq!((c.idle, c.began), (1200, 0));
    let after = |heard, busy, at| { let mut c = clock(600, 0, 600); c.look(heard, busy, at); (c.idle, c.began) };
    assert_eq!(after(Some((10, false)), Some(false), 630), (0, 630), "it spoke since the last look");
    assert_eq!(after(Some((300, true)), Some(false), 630), (0, 630), "a tool of its runs");
    assert_eq!(after(Some((630, false)), Some(true), 630), (0, 630), "its processes work");
    assert_eq!(after(Some((630, false)), None, 630), (600, 0), "nobody knows whether they do");
    assert_eq!(after(None, Some(false), 630), (630, 0), "terminumd started again: the clock goes on");
    assert_eq!(after(None, Some(false), 9000), (600, 0), "the time terminumd was down is not seen");
    let mut told = quiet::Clock { told: true, ..clock(1200, 0, 1200) };
    told.look(Some((1230, false)), Some(true), 1230);
    assert!(told.told, "the pane's other work is not the subagent's word");
    told.look(Some((5, false)), Some(false), 1260);
    assert_eq!((told.told, told.idle), (false, 0), "its own is");
}

#[tokio::test]
async fn ac323_silent_subagents_wake_once_in_any_session() {
    let app = billing("wakes-subs");
    let t0 = std::time::Instant::now();
    let ev = |event: &str, more: Value| {
        let mut e = json!({"agent": "claude", "session": "one", "turn": "p1", "event": event});
        e.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        e
    };
    let hours = |h: u64| t0 + std::time::Duration::from_secs(h * 3600);
    app.hooks.apply(SEVEN, &ev("UserPromptSubmit", json!({"prompt": "go"})), t0);
    app.hooks.apply(SEVEN, &ev("SubagentStart", json!({"sub": "s1", "subtype": "Explore"})), t0);
    app.hooks.apply(SEVEN, &ev("SubagentStart", json!({"sub": "s2", "subtype": "general-purpose"})), t0);
    app.hooks.apply(SEVEN, &ev("PreToolUse", json!({"sub": "s2", "tool": "Bash"})), t0);
    let seen = app.hooks.subs(SEVEN, hours(1)).unwrap();
    assert_eq!(seen.all.iter().map(|s| (s.kind.as_str(), s.tool, s.silent.as_secs())).collect::<Vec<_>>(), [("Explore", false, 3600), ("general-purpose", true, 3600)]);
    assert_eq!(seen.main.map(|m| m.as_secs()), Some(3600));
    app.tasks.with(|tx| {
        let (conversation, stay): (i64, i64) = tx.query_row("SELECT c.id, s.id FROM conversations c, session_stays s JOIN session_lives l ON l.id = s.life WHERE l.pane_key = ?1", [SEVEN], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)?;
        let look = |at: i64, seen: Option<crate::tmux::hookstate::subs::SubsSeen>| {
            quiet::counted(tx, "b", &quiet::Session { conversation, stay, key: SEVEN.into(), seen, busy: Some(false) }, "Parser", at)
        };
        for n in 0..=40 { look(NOW + n * 30, Some(seen.clone()))?; }
        let wakes = standing(tx, "b", NOW + 1200)?;
        let silent: Vec<(String, i64)> = quiet::still(tx, &wakes[0].data)?.into_iter().map(|s| (s.kind, s.idle)).collect();
        assert_eq!((wakes.len(), silent), (1, vec![("Explore".into(), 1200)]), "the one with a tool under way is at work");
        // terminumd starts again: the wake that waits stands, and comes once
        for n in 41..=60 { look(NOW + n * 30, None)?; }
        assert_eq!(standing(tx, "b", NOW + 1800)?.len(), 1);
        // it ended: nothing is left to tell
        look(NOW + 1830, Some(crate::tmux::hookstate::subs::SubsSeen { all: Vec::new(), ..seen.clone() }))?;
        assert!(standing(tx, "b", NOW + 1830)?.is_empty());
        // its agent ended, whose end no event of its subagents tells: their clocks go too
        look(NOW + 1860, Some(seen.clone()))?;
        let clocks = || tx.query_row("SELECT count(*) FROM quiet_subs", [], |r| r.get::<_, i64>(0)).map_err(sql);
        assert_eq!(clocks()?, 2);
        over(tx, "one", End::Agent, NOW + 1870)?;
        assert_eq!(clocks()?, 0);
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn ac323_facts_go_once_to_the_prompt_terminumd_typed_and_are_owed_until_printed() {
    let app = billing("wakes-hand");
    let wake = app.tasks.with(|tx| { other(tx, 1, NOW)?; Ok(waiting(tx, "b")?[0].id) }).unwrap();
    let offer = |number| {
        let facts = Facts { text: "facts".into(), told: Told { wakes: vec![wake], ..Told::default() } };
        app.boss.offers.lock().insert(SEAT.into(), give::Offer { number, project: "b".into(), conversation: "boss".into(), words: give::WORDS, facts, handed: None });
    };
    app.boss.holds_pane(SEAT, "b");
    let hears = |text: &str, session: &str| {
        let ev = json!({"pane": SEAT.rsplit(':').next(), "event": "UserPromptSubmit", "prompt": text, "session": session});
        app.boss.turns.heard(SEAT, &ev, std::time::Instant::now());
        handed(&app, SEAT, &ev)
    };
    let prompt = |text: &str, session: &str| { app.boss.turns.types(SEAT, give::WORDS); hears(text, session) };
    offer(1);
    assert_eq!(prompt("and what of Billing?", "boss"), None, "the owner's prompt carries none");
    assert_eq!(prompt(give::WORDS, "boss"), None, "and the offer is over");
    offer(2);
    assert_eq!(prompt(give::WORDS, "another"), None);
    offer(4);
    assert_eq!(hears(give::WORDS, "boss"), None, "the owner's own words, though the same (AC-333)");
    offer(3);
    assert_eq!(prompt(give::WORDS, "boss"), Some(("facts".into(), 3)));
    assert_eq!(prompt(give::WORDS, "boss"), None, "once");
    assert!(!heard(&app, SEAT, 2) && !heard(&app, SEVEN, 3));
    assert_eq!(app.tasks.with(states).unwrap(), ["waiting"], "not printed: owed");
    assert!(heard(&app, SEAT, 3) && !heard(&app, SEAT, 3));
    for _ in 0..200 {
        if app.tasks.with(states).unwrap() == ["given"] { return; }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("its receipt was not kept");
}

#[test]
fn ac323_the_words_carry_nothing_and_are_told_from_the_owner_s() {
    assert!(ours(give::WORDS) && !ours("terminum: something in your project"));
    assert!(!give::WORDS.contains(['\n', '#', '%']) && !crate::dispatcher::has_stray(give::WORDS));
}

/// AC-333: a card whose call will not run wakes the Boss with the card's number and which of the two it was.
#[tokio::test]
async fn ac333_a_declined_card_and_a_late_one_are_told_apart() {
    let app = billing("wakes-cards");
    let wakes = app.tasks.with(|tx| {
        not_run(tx, "b", 4, "The nightly run is red.", Kind::Declined, NOW)?;
        not_run(tx, "b", 5, "Archive the old ones.", Kind::Late, NOW)?;
        waiting(tx, "b")
    }).unwrap();
    let text = facts::compose(&app, "b", wakes, facts::OF_A_PROMPT).await.unwrap().unwrap().text;
    assert!(text.contains(&format!("The owner declined, {}, your card 4 (The nightly run is red.): its call was not run.", stamp(NOW))), "{text}");
    assert!(text.contains("7 days passed with no press on your card 5 (Archive the old ones.): its call was not run."), "{text}");
}

#[tokio::test]
async fn ac323_a_question_is_told_with_its_kind_options_and_the_recommended() {
    let app = billing("wakes-facts");
    let question = json!({"kind": "strategic", "recommended": "b", "options": [{"id": "a", "label": "Pay twice"}, {"id": "b", "label": "Pay once"}]});
    let wakes = app.tasks.with(|tx| {
        let id = ops::create(tx, HUMAN, NewTask { title: "Pay twice".into(), text: "body".into(), project: Some("b".into()), ..Default::default() }, NOW)?;
        crate::tasks::comments::wait_for_owner(tx, HUMAN, &id, "Which of them?\nIt matters.", &question, NOW + 1)?;
        asks(tx, NOW - 8900, NOW + 2)?;
        let row = journal::open(tx, "b", &New { kind: "act", what: "add_comment", task: Some(&id.id), ..New::default() }, NOW)?;
        journal::remark(tx, "b", row, "Never pay twice", NOW + 3)?;
        standing(tx, "b", NOW + 4)
    }).unwrap();
    let facts = facts::compose(&app, "b", wakes, facts::OF_A_PROMPT).await.unwrap().unwrap();
    let at = |words: &str| facts.text.find(words).unwrap_or_else(|| panic!("{words}: {}", facts.text));
    assert_eq!(facts.told.wakes.len(), 2);
    assert!(at("“Pay twice” waits for a human since") < at("Its question is strategic.") && at("Recommended: b.") < at("| b: Pay once") && at("| It matters.") < at("The owner's own words"));
    assert!(at("(add_comment, W-1)") < at("\nNever pay twice"));
}

#[path = "changed_tests.rs"]
mod changed;

#[tokio::test]
async fn ac324_a_look_typed_waits_its_tries_out_and_only_the_conversation_that_got_it_took_it() {
    let app = billing("wakes-look");
    let look = Told { digest: Some(looks::Shown { look: true, fires: Vec::new() }), ..Told::default() };
    app.tasks.with(|tx| {
        let read = |tx: &Transaction| seat::of(tx, "b").map(Option::unwrap);
        let was = read(tx)?;
        for (n, at) in [(1, NOW), (2, NOW + 60)] {
            assert_eq!(give::typed(tx, &was, &look, at)?, "boss");
            assert_eq!(read(tx)?.looked, (n, at), "kept over a restart of terminumd");
        }
        give::not_typed(tx, "b", &look)?;
        assert_eq!(read(tx)?.looked.0, 1);
        // a digest came with a wake since the beat read the seat
        given(tx, "b", &Told { digest: Some(looks::Shown { look: false, fires: Vec::new() }), ..Told::default() }, "Given.", NOW + 70)?;
        assert_eq!((read(tx)?.looked.0, give::typed(tx, &was, &look, NOW + 80).is_err()), (0, true));
        // printed as another conversation began: neither the look nor the wake is taken
        other(tx, 1, NOW)?;
        let both = Told { wakes: vec![waiting(tx, "b")?[0].id], ..look.clone() };
        assert!(seat::heard(tx, SEAT, "boss2", NOW + 90)?);
        give::printed(tx, "b", &both, ("boss", "p1"), NOW + 90)?;
        assert_eq!((states(tx)?, read(tx)?.look, read(tx)?.digest), (vec!["waiting".to_string()], None, NOW + 70));
        give::printed(tx, "b", &both, ("boss2", "p2"), NOW + 95)?;
        let after = read(tx)?;
        assert!(states(tx)? == ["given"] && after.look.is_some() && after.digest == NOW + 95);
        Ok(())
    }).unwrap();
}
