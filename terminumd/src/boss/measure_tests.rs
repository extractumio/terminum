// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What the Boss is judged by (terminum-boss.md AC-329): each number against a store filled by hand, on a clock of its own;
//! what the row counts (AC-328).

use std::time::Duration;

use super::super::spent::{self, grew};
use super::super::tests::{billing, now as seat_now, press};
use super::super::{journal, looks, row, seat, Boss};
use super::*;
use crate::tasks::ops::{self, NewTask};
use crate::tasks::store::{Store, DISPATCHER, HUMAN};

const NOW: i64 = 2_000_000_000;
const HOUR: i64 = 3600;
/// Ten days before: the Boss was turned on.
const ON: i64 = NOW - 10 * DAY;
const PANE: &str = "tmux:local:t:%1";

fn run(tx: &Transaction, statement: &str) -> Result<(), String> {
    tx.execute_batch(statement).map_err(sql)
}

/// Billing with its Boss on since ON.
fn judged(tag: &str) -> Store {
    let s = billing(&format!("measure-{tag}"));
    s.with(|tx| {
        run(tx, &format!("INSERT INTO boss_seats (project, state, first_on, counted_from, started_at) VALUES ('b', 'on', {ON}, {ON}, {ON})"))?;
        journal::seat(tx, "b", "Turned on", "by the owner", ON)
    }).unwrap();
    s
}

fn told(s: &Store) -> Value {
    s.with(|tx| numbers(tx, "b", NOW)).unwrap()
}

/// The two periods' numbers of `what`.
fn both(told: &Value, what: &str) -> [Value; 2] {
    [0, 1].map(|n| told["periods"][n][what].clone())
}

fn task(tx: &Transaction, title: &str, at: i64) -> Result<ops::Task, String> {
    ops::create(tx, HUMAN, NewTask { title: title.into(), project: Some("b".into()), ..Default::default() }, at)
}

#[test]
fn ac329_the_waits_for_a_human_of_each_period() {
    let s = judged("waits");
    s.with(|tx| {
        let stay = |title: &str, from: i64, to: Option<i64>| {
            let t = task(tx, title, ON - 40 * DAY)?;
            ops::move_to(tx, DISPATCHER, &t.id, "WAIT FOR HUMAN", from)?;
            if let Some(to) = to { ops::move_to(tx, HUMAN, &t.id, "IN PROGRESS", to)?; }
            Ok::<_, String>(t)
        };
        stay("long before", ON - 35 * DAY, Some(ON - 34 * DAY))?;
        stay("before", ON - 20 * DAY, Some(ON - 20 * DAY + 2 * HOUR))?;
        stay("over the turning on", ON - 5 * DAY, Some(ON + DAY))?;
        stay("nine days ago", NOW - 9 * DAY, Some(NOW - 9 * DAY + 4 * HOUR))?;
        let again = stay("twice", NOW - 2 * DAY, Some(NOW - 2 * DAY + HOUR / 2))?;
        ops::move_to(tx, DISPATCHER, &again.id, "WAIT FOR HUMAN", NOW - 26 * HOUR)?;
        let gone = stay("archived as it waited", NOW - 3 * DAY, None)?;
        ops::archive(tx, HUMAN, &gone.id, true, NOW - 3 * DAY + HOUR)?;
        // moved on in the archive, so nothing of it waits as it comes back
        let done = stay("archived, then done", ON - 60 * DAY, None)?;
        ops::archive(tx, HUMAN, &done.id, true, ON - 60 * DAY + 1)?;
        ops::move_to(tx, HUMAN, &done.id, "DONE", ON - 60 * DAY + 2)?;
        ops::archive(tx, HUMAN, &done.id, false, NOW - DAY)
    }).unwrap();
    let told = told(&s);
    let [week, month] = both(&told, "waits");
    assert_eq!(week, json!({"count": 3, "median": HOUR, "longest": 26 * HOUR, "over_day": 1, "since": null}), "one that goes on is as long as it is by now");
    assert_eq!(month, json!({"count": 5, "median": 4 * HOUR, "longest": 6 * DAY, "over_day": 2, "since": null}));
    assert_eq!(told["before"]["waits"], json!({"count": 2, "median": 5 * DAY, "longest": 5 * DAY, "over_day": 1, "since": null}), "up to the Boss's first day, no later");
    assert_eq!([0, 1].map(|n| told["periods"][n]["from"].as_i64().unwrap()), [NOW - 7 * DAY, ON], "no period begins before the Boss");
}

#[test]
fn ac329_a_task_brought_back_or_moved_here_as_it_waits_waits_anew() {
    let s = judged("anew");
    s.with(|tx| {
        let back = task(tx, "brought back", NOW - 6 * DAY)?;
        ops::move_to(tx, DISPATCHER, &back.id, "WAIT FOR HUMAN", NOW - 5 * DAY)?;
        ops::archive(tx, HUMAN, &back.id, true, NOW - 5 * DAY + HOUR)?;
        ops::archive(tx, HUMAN, &back.id, false, NOW - 25 * HOUR)
    }).unwrap();
    let [week, _] = both(&told(&s), "waits");
    assert_eq!(week, json!({"count": 2, "median": 25 * HOUR, "longest": 25 * HOUR, "over_day": 1, "since": NOW - 6 * DAY}), "the time in the archive is no wait");
    // another project's task, which waited there for a month, comes here
    let s = judged("moved");
    s.with(|tx| {
        let theirs = ops::create(tx, HUMAN, NewTask { title: "another's".into(), project: Some("n".into()), ..Default::default() }, ON - 40 * DAY)?;
        ops::move_to(tx, DISPATCHER, &theirs.id, "WAIT FOR HUMAN", ON - 30 * DAY)?;
        ops::change_project(tx, HUMAN, &theirs.id, "b", None, NOW - 26 * HOUR).map(drop)
    }).unwrap();
    let told = told(&s);
    assert_eq!(told["periods"][0]["waits"], json!({"count": 1, "median": 26 * HOUR, "longest": 26 * HOUR, "over_day": 1, "since": NOW - 26 * HOUR}), "it waits for this project's owner since it came");
    assert_eq!(told["before"]["waits"], Value::Null, "and says nothing of the time before");
}

/// As the board has it (terminum-kanban.md AC-112): a main task with a subtask open stands in TODO.
#[test]
fn ac329_a_main_task_waits_once_no_subtask_of_its_is_open() {
    let s = judged("family");
    s.with(|tx| {
        let up = task(tx, "main", NOW - 6 * DAY)?;
        let kid = |title: &str, at: i64| ops::create(tx, HUMAN, NewTask { title: title.into(), parent: Some(up.id.clone()), project: Some("b".into()), ..Default::default() }, at);
        let (first, second) = (kid("first", NOW - 6 * DAY)?, kid("second", NOW - 6 * DAY)?);
        ops::move_to(tx, DISPATCHER, &up.id, "WAIT FOR HUMAN", NOW - 5 * DAY)?;
        ops::move_to(tx, DISPATCHER, &first.id, "DONE", NOW - 4 * DAY)?;
        ops::archive(tx, HUMAN, &second.id, true, NOW - 3 * DAY)?;
        kid("third", NOW - 3 * DAY + HOUR)?;
        assert_eq!(waits::waits(tx, "b")?, [(NOW - 3 * DAY, Some(NOW - 3 * DAY + HOUR))]);
        ops::move_to(tx, HUMAN, &up.id, "DONE", NOW - DAY).map(drop)
    }).unwrap();
    assert_eq!(both(&told(&s), "waits")[0], json!({"count": 1, "median": HOUR, "longest": HOUR, "over_day": 0, "since": NOW - 6 * DAY}));
}

#[test]
fn ac329_a_number_with_no_source_is_none_and_never_a_zero() {
    let s = judged("sources");
    let empty = told(&s);
    for what in ["waits", "texts", "spent"] {
        assert_eq!(both(&empty, what), [Value::Null, Value::Null], "{what}: no task, no input log, no token told");
    }
    assert_eq!(empty["before"]["waits"], Value::Null);
    assert_eq!(empty["periods"][0]["looks"]["counted"], Value::Null, "no look: nothing to say of one");
    // each source began within the longer period
    s.with(|tx| {
        task(tx, "first", ON + DAY)?;
        run(tx, &format!("UPDATE boss_seats SET counted_from = {}; INSERT INTO inputs (at, ended, sender, component, kind, text, bytes, pane, version) VALUES ({at}, {at}, 'human', 'page', 'typed', 'ls', 2, 'x', '1')", ON + DAY, at = (ON + DAY) * 1000))?;
        grew(tx, "b", "s1", Totals { input: 10, output: 1, ..Totals::default() }, NOW - DAY)
    }).unwrap();
    let told = told(&s);
    for what in ["waits", "texts", "spent"] {
        let [week, month] = both(&told, what);
        assert_eq!((week["since"].clone(), month["since"].as_i64()), (Value::Null, Some(ON + DAY)), "{what}");
    }
    assert_eq!((told["periods"][1]["waits"]["count"].as_i64(), told["periods"][1]["waits"]["median"].clone()), (Some(0), Value::Null), "no wait is a count of none, with no length");
    assert_eq!(told["before"]["waits"], Value::Null, "the project had no board then");
    // the input log goes on, and holds nothing of the last week
    assert_eq!((told["periods"][0]["texts"].clone(), told["periods"][1]["texts"]["count"].as_i64()), (Value::Null, Some(0)));
    // one that never had a Boss
    assert_eq!(s.with(|tx| numbers(tx, "n", NOW)).unwrap(), json!({"on_since": null}));
}

#[test]
fn ac329_the_answers_and_those_the_owner_reversed() {
    let s = judged("answers");
    // called at `called`, taken by its agent at `given`; none: not yet, or never
    let answer = |called: i64, given: Option<i64>, how: Option<&'static str>| s.with(move |tx| {
        let t = task(tx, "asked", ON)?;
        let row = journal::open(tx, "b", &journal::New { kind: journal::ACT, what: "run_task", ..Default::default() }, called)?;
        tx.execute("INSERT INTO boss_answers (row, project, task, question, rule, given_at, reversed_at, how) VALUES (?1, 'b', ?2, 'q', 'r', ?3, ?4, ?5)", (row, t.key, given, how.map(|_| NOW), how)).map(drop).map_err(sql)
    }).unwrap();
    for (at, how) in [(NOW - 8 * DAY, None), (NOW - DAY, None), (NOW - DAY, Some("marked wrong")), (NOW - HOUR, None)] {
        answer(at, Some(at), how);
    }
    answer(NOW - 7 * DAY - HOUR, Some(NOW - 7 * DAY + HOUR), None);                 // kept, and typed two hours later
    answer(NOW - HOUR, None, None);
    answer(NOW - HOUR, None, Some("marked wrong"));                                 // called off before its run took it
    let counts = |count: i64, reversed: i64| json!({"count": count, "reversed": reversed, "few": count < 10, "since": null});
    assert_eq!(both(&told(&s), "answers"), [counts(4, 1), counts(5, 1)], "by when each was given; none whose words did not go in");
    (0..6).for_each(|_| answer(NOW - HOUR, Some(NOW - HOUR), None));
    assert_eq!(both(&told(&s), "answers"), [counts(10, 1), counts(11, 1)], "from ten on, a share");
    s.with(|tx| run(tx, &format!("UPDATE boss_seats SET counted_from = {}", NOW - 2 * DAY))).unwrap();
    assert_eq!(told(&s)["periods"][1]["answers"]["since"], NOW - 2 * DAY, "a Boss from before the update: when its answers were given was not noted");
}

#[test]
fn ac329_a_text_within_a_minute_of_a_human_s_key_in_its_pane() {
    let s = judged("texts");
    s.with(|tx| {
        ops::agent_named(tx, crate::inputs::BOSS.into(), "Boss")?;
        let mut add = tx.prepare("INSERT INTO inputs (at, ended, sender, component, kind, text, bytes, pane, project, version) VALUES (?1, ?2, ?3, ?4, ?5, 'x', 1, ?6, ?7, '1')").map_err(sql)?;
        let mut wrote = |at: i64, ended: i64, who: &str, kind: &str, pane: &str, project: &str| add.execute((at, ended, who, "c", kind, pane, project)).map(drop).map_err(sql);
        wrote((ON - DAY) * 1000, (ON - DAY) * 1000, HUMAN, "typed", "other", "b")?;
        // the one row a human left near each text: its first and last key, in ms before it, its kind and its pane; the text's project
        let near = [
            (70_000, 61_000, "typed", PANE, "b"),              // a minute went by since the last key
            (90_000, 59_000, "typed", PANE, "b"),              // a row that goes on into the minute: counts
            (100, 100, "paste", PANE, "b"),                    // counts
            (100, 100, "typed", "tmux:local:t:%2", "b"),       // another pane
            (100, 100, "prompt", PANE, "b"),                   // his press that terminumd typed for, no key
            (-100, -200, "typed", PANE, "b"),                  // after it
            (100, 100, "typed", PANE, "n"),                    // another project's Boss
        ];
        for (n, (from, to, kind, pane, project)) in near.into_iter().enumerate() {
            let at = (NOW - DAY) * 1000 + n as i64 * 600_000;
            wrote(at - from, at - to, HUMAN, kind, pane, "b")?;
            wrote(at, at, crate::inputs::BOSS, "prompt", PANE, project)?;
        }
        let at = (NOW - 8 * DAY) * 1000;
        wrote(at, at, crate::inputs::BOSS, "prompt", PANE, "b")?;
        // one a human's key kept out: tmux took nothing of it
        let at = (NOW - 2 * DAY) * 1000;
        wrote(at - 100, at - 100, HUMAN, "typed", PANE, "b")?;
        wrote(at, at, crate::inputs::BOSS, "prompt", PANE, "b")?;
        run(tx, &format!("UPDATE inputs SET bytes = 0 WHERE at = {at}"))
    }).unwrap();
    assert_eq!(both(&told(&s), "texts"), [json!({"count": 6, "at_a_key": 2, "since": null}), json!({"count": 7, "at_a_key": 2, "since": null})]);
    // a Boss from before the update: the rows written until then ended when the silence was noticed, no key's time
    s.with(|tx| run(tx, &format!("UPDATE boss_seats SET counted_from = {}", NOW - HOUR))).unwrap();
    assert_eq!(both(&told(&s), "texts"), [Value::Null, Value::Null], "nothing was logged since");
}

#[test]
fn ac329_the_tokens_of_a_look_and_of_a_day_and_their_share() {
    let s = judged("tokens");
    let t = |input, output, cache_write, cache_read| Totals { input, output, cache_write, cache_read, ..Totals::default() };
    s.with(|tx| {
        for (at, tokens) in [(NOW - 8 * DAY, Some(t(9, 1, 0, 0))), (NOW - DAY, Some(t(10, 100, 890, 40_000))), (NOW - HOUR, Some(t(20, 200, 1_781, 50_001))), (NOW - 60, None)] {
            looks::begun(tx, "b", ("s1", &at.to_string()), at)?;
            if let Some(t) = tokens {
                tx.execute("UPDATE boss_looks SET input = ?2, output = ?3, cache_write = ?4, cache_read = ?5 WHERE turn = ?1", (at.to_string(), t.input, t.output, t.cache_write, t.cache_read)).map_err(sql)?;
            }
        }
        // a conversation's total, as each turn's end tells it: what grew counts, once; an older reading come late, never
        grew(tx, "b", "s1", t(500, 500, 0, 9_000), NOW - 9 * DAY)?;
        grew(tx, "b", "s1", t(1_000, 1_000, 5_000, 90_000), NOW - 2 * DAY)?;
        grew(tx, "b", "s1", t(1_000, 1_000, 5_000, 90_000), NOW - 2 * DAY + 1)?;
        grew(tx, "b", "s1", t(900, 1_000, 5_000, 90_000), NOW - 2 * DAY + 2)?;
        grew(tx, "b", "s2", t(1_000, 0, 0, 0), NOW - DAY)?;
        run(tx, &format!("INSERT INTO runs (id, project, agent_id, agent_name, agent_color, kind, command, folder, state) VALUES ('r', 'b', 'a', 'Opus', 0, 'claude', 'claude', '/w', 'closed'), ('o', 'n', 'a', 'Opus', 0, 'claude', 'claude', '/w', 'closed');
            INSERT INTO usage (run, agent_id, at, input, output, cache_write, cache_read) VALUES ('r', 'a', {at}, 20000, 1000, 0, 7000000), ('o', 'a', {at}, 99999, 0, 0, 0), ('r', 'a', {}, 77777, 0, 0, 0)", ON - 1, at = NOW - DAY))
    }).unwrap();
    let told = told(&s);
    let [week, month] = both(&told, "looks");
    assert_eq!((week["count"].as_i64(), week["read"].as_i64(), week["counted"].as_i64(), week["cache_read"].as_i64()), (Some(3), Some(2), Some(1_501), Some(45_001)), "on average, of those whose tokens were read");
    assert_eq!((week["a_day"].as_f64(), month["a_day"].as_f64()), (Some(3.0 / 7.0), Some(0.4)), "over the days it was on");
    let [week, month] = both(&told, "spent");
    assert_eq!((week["count"].as_i64(), week["a_day"].as_f64(), week["share"].as_f64()), (Some(7_000), Some(1_000.0), Some(0.25)));
    assert_eq!((month["count"].as_i64(), month["a_day"].as_f64(), month["share"].as_f64()), (Some(8_000), Some(800.0), Some(8_000.0 / 29_000.0)), "none from before the Boss");
}

/// The owner purged the journal two days ago (AC-321), a look under way then: what went is not counted as none.
#[test]
fn ac329_looks_count_from_the_journal_s_last_purge() {
    let s = judged("purged");
    let purged = NOW - 2 * DAY;
    s.with(|tx| {
        looks::begun(tx, "b", ("s1", "before"), purged - HOUR)?;
        let row = journal::purging(tx, "b", purged)?;
        journal::done(tx, row, "Rows purged: 9.", None, purged)
    }).unwrap();
    assert_eq!(both(&told(&s), "looks"), [Value::Null, Value::Null], "nothing is known of the days before, and none came since");
    s.with(|tx| looks::begun(tx, "b", ("s1", "after"), NOW - HOUR)).unwrap();
    let told = told(&s);
    for looks in both(&told, "looks") {
        assert_eq!((looks["count"].as_i64(), looks["since"].as_i64(), looks["a_day"].as_f64()), (Some(1), Some(purged), Some(0.5)));
    }
    assert_eq!((told["periods"][0]["on"].as_i64(), told["periods"][1]["on"].as_i64()), (Some(7 * DAY), Some(10 * DAY)), "the presses stay, so the days it was on are known");
}

#[test]
fn ac329_a_day_s_numbers_count_the_time_it_was_on() {
    let span = Span { from: ON, to: NOW };
    assert_eq!(on_for(ON, &[(ON, true)], true, span), 10 * DAY);
    assert_eq!(on_for(ON, &[(ON, true), (ON + DAY, false), (ON + 4 * DAY, true)], true, span), 7 * DAY);
    assert_eq!(on_for(ON, &[(ON, true), (ON + DAY, false)], false, Span { from: NOW - 7 * DAY, to: NOW }), 0, "off all through the week");
    assert_eq!([true, false].map(|is_on| on_for(ON - 200 * DAY, &[], is_on, span)), [10 * DAY, 0], "its presses are older than the journal: it is what it is now");
    assert_eq!(on_for(ON - 200 * DAY, &[(ON + DAY, false)], false, span), DAY);
    assert_eq!((a_day(5, DAY - 1), a_day(5, DAY)), (None, Some(5.0)), "some hours say nothing of a day");
}

#[test]
fn ac329_its_days_begin_as_it_is_first_turned_on() {
    let s = billing("measure-first");
    let first = || s.with(|tx| tx.query_row("SELECT first_on, counted_from FROM boss_seats WHERE project = 'b'", [], |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, Option<i64>>(1)?))).map_err(sql)).unwrap();
    s.with(|tx| seat::change(tx, "b", &seat::Change { production: Some(false), ..Default::default() })).unwrap();
    assert_eq!((first(), s.with(|tx| numbers(tx, "b", NOW)).unwrap()), ((None, None), json!({"on_since": null})), "an answer alone turns nothing on");
    press(&s, true).unwrap();
    s.with(|tx| run(tx, "UPDATE boss_seats SET first_on = 5, counted_from = 6")).unwrap();
    press(&s, false).unwrap();
    press(&s, true).unwrap();
    assert_eq!(first(), (Some(5), Some(6)), "the first time alone");
}

/// The hook's report of a seat's pane is the Boss's; another pane's is a run's or nobody's.
#[tokio::test]
async fn ac329_a_seat_s_hook_tells_its_tokens() {
    let (_, app) = crate::testutil::app_with_tasks("measure-hook");
    app.tasks.with(|tx| run(tx, "INSERT INTO projects (id, name, color, dir, place) VALUES ('b', 'Billing', 1, '/w', 9)")).unwrap();
    let said = |total: u64| json!({"event": "Tokens", "session": "s1", "tokens": {"input": total, "output": 2, "cache_write": 0, "cache_read": 9}});
    assert!(!spent::heard(&app, PANE, &said(7)), "no seat's");
    app.boss.holds_pane(PANE, "b");
    assert!(spent::heard(&app, PANE, &json!({"event": "Tokens", "session": "s1", "tokens": null})), "a seat's, that could not be read");
    assert!(spent::heard(&app, PANE, &said(7)));
    let kept = || app.tasks.with(|tx| rows(tx, "SELECT project, conversation, input, output, cache_read FROM boss_usage", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, i64>(4)?)))).unwrap();
    for _ in 0..500 {
        if !kept().is_empty() { break }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(kept(), [("b".into(), "s1".into(), 7, 2, 9)]);
}

#[test]
fn ac328_the_row_counts_what_runs_what_landed_today_and_what_waits() {
    let s = billing("row-counts");
    let held = Boss::default();
    let shown = |now: i64| {
        let seats = s.with(seat::all).unwrap();
        held.took(&seats, &s.with(|tx| row::counted(tx, &seats, now)).unwrap());
        held.row("b").unwrap()
    };
    press(&s, true).unwrap();
    let at = ops::now();
    s.with(|tx| {
        let tasks: Vec<ops::Task> = ["a", "b", "c", "d", "e"].into_iter().map(|t| task(tx, t, at)).collect::<Result<_, _>>()?;
        for t in &tasks[..2] { ops::move_to(tx, HUMAN, &t.id, "IN PROGRESS", at)?; }
        for t in &tasks[2..4] { ops::move_to(tx, DISPATCHER, &t.id, "WAIT FOR HUMAN", at)?; }
        ops::archive(tx, HUMAN, &tasks[3].id, true, at)?;
        let other = ops::create(tx, HUMAN, NewTask { title: "another's".into(), project: Some("n".into()), ..Default::default() }, at)?;
        ops::move_to(tx, HUMAN, &other.id, "IN PROGRESS", at)?;
        run(tx, "INSERT INTO boss_cards (project, about, why_you, recommended, options, at) VALUES ('b', 'a', 'w', 'r', '[]', 1), ('n', 'a', 'w', 'r', '[]', 1);
            INSERT INTO boss_cards (project, about, why_you, recommended, options, at, answer, answered_at) VALUES ('b', 'a', 'w', 'r', '[]', 1, 'Yes', 2)")
    }).unwrap();
    // the seat is on its way, and says so: no counts beside it
    let starting = shown(at);
    assert_eq!((starting["says"].as_str(), starting["counts"].clone()), (Some("The Boss is starting"), Value::Null));
    let was = seat_now(&s);
    s.with(|tx| { seat::starting(tx, &was, "tmux:local:t:%9", "m1", &["claude".into()], "turned on", at)?; seat::heard(tx, "tmux:local:t:%9", "s1", at)?;
        run(tx, "UPDATE boss_seats SET begins_at = NULL; UPDATE boss_chapters SET brief = 'read'") }).unwrap();
    let row = shown(at);
    assert_eq!((row["says"].as_str(), row["counts"].clone()), (Some(""), json!({"run": 2, "landed": null, "waits": 2})), "with integration off nobody knows what landed");
    // since midnight and not in the last 24 hours, by the batch: a task landed twice, one that went to another project since
    let midnight: i64 = s.with(|tx| tx.query_row("SELECT unixepoch(?1, 'unixepoch', 'localtime', 'start of day', 'utc')", [at], |r| r.get(0)).map_err(sql)).unwrap();
    let late = midnight + 20 * HOUR;
    s.with(|tx| {
        for (batch, (title, of, times)) in [("twice", "b", vec![midnight, late]), ("at night", "b", vec![midnight - 1]), ("gone since", "b", vec![late]), ("theirs", "n", vec![late])].into_iter().enumerate() {
            let t = ops::create(tx, HUMAN, NewTask { title: title.into(), project: Some(of.into()), ..Default::default() }, midnight - DAY)?;
            tx.execute("INSERT INTO integration_batches (id, project, number, tasks, base_sha, state, created_at, ended_at) VALUES (?1, ?2, ?1, json_array(?3), 'x', 'landed', ?4, ?5)",
                (batch as i64 + 1, of, &t.key, midnight - DAY, times.last())).map_err(sql)?;
            for at in times { ops::log(tx, &t.key, DISPATCHER, "comment", "Landed.", Some(&json!({"left": "landed", "batch": batch + 1})), at)?; }
            if title == "gone since" { ops::change_project(tx, HUMAN, &t.id, "n", None, late + 1)?; }
        }
        Ok(())
    }).unwrap();
    assert_eq!(shown(late + 2)["counts"]["landed"], 2);
    assert_eq!(shown(midnight + 2 * DAY)["counts"]["landed"], Value::Null, "another day");
    s.with(|tx| run(tx, "UPDATE boss_seats SET missed = 'restarted'")).unwrap();
    let late = shown(at);
    assert!(late["says"].as_str().unwrap().starts_with("No look since ") && late["counts"].is_null(), "said instead: {late}");
    // several reasons at once: what needs a press first, a look missed before it, the owner's own draft last
    let of = |draft: bool| s.with(move |tx| Ok(row::row(&seat::of(tx, "b")?.unwrap(), false, draft, true, None))).unwrap();
    let (missed, long) = (of(true), "The Boss's conversation is long");
    assert!(missed["says"].as_str().unwrap().ends_with(&format!(" · {long}")) && missed["press"] == "restart", "{missed}");
    s.with(|tx| run(tx, "UPDATE boss_seats SET missed = NULL")).unwrap();
    assert_eq!((of(true)["says"].as_str().unwrap(), of(true)["press"].as_str()), (long, Some("restart")));
    press(&s, false).unwrap();
    assert_eq!(shown(at)["counts"], Value::Null, "an ending Boss counts nothing");
}
