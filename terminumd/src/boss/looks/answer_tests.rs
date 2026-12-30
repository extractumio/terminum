// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A look's answer and its tokens, read from a transcript as Claude Code writes one (terminum-boss.md AC-324).

use serde_json::{json, Value};

use super::super::super::wakes::tests::{billing, over as ended, prompts, SEAT};
use super::super::{begun, going};
use super::*;
use crate::boss::{lives::End, seat};
use crate::transcript::tests::{at, calls, prompt, result, says, Lab, NOON, ONE};

fn spent(mut line: Value, id: &str, [input, read, write, output]: [i64; 4]) -> Value {
    line["message"]["id"] = json!(id);
    line["message"]["usage"] = json!({"input_tokens": input, "cache_read_input_tokens": read, "cache_creation_input_tokens": write, "output_tokens": output});
    line
}

fn over_line(s: i64) -> Value {
    json!({"isSidechain": false, "type": "system", "subtype": "turn_duration", "durationMs": 900, "timestamp": at(s), "uuid": format!("d-{s}")})
}

fn source(lab: &Lab) -> Source {
    Source { number: 1, agent: "claude".into(), session: ONE.into(), path: lab.claude(ONE).display().to_string(), spans: vec![(0, i64::MAX)], named: vec![format!("CLAUDE_CONFIG_DIR={}", lab.dir.join("cfg").display())], clock: 0 }
}

/// Three turns: the brief's, a quiet look's, one that acts.
fn three(lab: &Lab) {
    lab.add(&lab.claude(ONE), &[
        prompt(1, "p1", "Your brief is brief_1."), spent(says(2, "Nothing is open.", "end_turn"), "m1", [900, 0, 9000, 40]), over_line(2),
        prompt(100, "p2", "Look."), spent(says(101, "On", "end_turn"), "m2", [3, 9000, 120, 1]), spent(says(101, "On plan.", "end_turn"), "m2", [3, 9000, 120, 6]), over_line(101),
        prompt(200, "p3", "Look."), spent(calls(201, "t1", "mcp__terminum__execute_tool", json!({"name": "send_to_session"})), "m3", [3, 9120, 130, 80]),
        result(202, "p3", "t1", "Typed.", false), spent(says(203, "Told %7 to go on.", "end_turn"), "m4", [2, 9250, 90, 20]),
    ]);
}

#[test]
fn ac324_a_look_s_answer_and_its_tokens_are_its_own_turn_s() {
    let lab = Lab::new("look-answer");
    three(&lab);
    let noon = NOON / 1000;
    let quiet = said(&source(&lab), "p2", noon + 100).unwrap();
    assert_eq!((answer(&quiet), quiet.calls), (ON_PLAN.into(), 0));
    let t = quiet.tokens.unwrap();
    assert_eq!((t.input, t.cache_read, t.cache_write, t.output), (3, 9000, 120, 6), "one message in two lines is one");
    let acts = said(&source(&lab), "p3", noon + 200).unwrap();
    let t = acts.tokens.as_ref().unwrap();
    assert_eq!((answer(&acts), acts.calls, t.cache_read, t.output), ("Told %7 to go on.".into(), 1, 18_370, 100));
    assert_eq!(said(&source(&lab), "p9", noon + 300), None);
    // its last lines are not written yet
    lab.add(&lab.claude(ONE), &[prompt(300, "p4", "Look.")]);
    assert_eq!(said(&source(&lab), "p4", noon + 300), None);
    // Esc stopped it before its model said anything, and another after that: the transcript alone says so
    lab.add(&lab.claude(ONE), &[prompt(300, "p4", "[Request interrupted by user]"), prompt(301, "p5", "Look.")]);
    let none = said(&source(&lab), "p4", noon + 300).unwrap();
    assert_eq!((none.cut, none.tokens), (true, None));
    lab.add(&lab.claude(ONE), &[spent(calls(301, "t2", "mcp__terminum__execute_tool", json!({"name": "note"})), "m5", [2, 9400, 60, 30]), prompt(302, "p5", "[Request interrupted by user]")]);
    let cut = said(&source(&lab), "p5", noon + 300).unwrap();
    assert_eq!((cut.cut, cut.tokens.unwrap().output, cut.at), (true, 30, noon + 301));
    assert!(!acts.cut);
}

#[test]
fn ac324_on_plan_is_that_alone_with_no_tool_called() {
    let of = |words: &str, calls| Said { words: words.into(), calls, tokens: None, cut: false, at: 0 };
    for quiet in ["on plan", "On plan.", "\"on plan\"", "**On plan**"] { assert_eq!(answer(&of(quiet, 0)), ON_PLAN); }
    for other in [of("on plan, but %7 asks", 0), of("Not on plan", 0), of("Told %7.", 1)] { assert_eq!(answer(&other), other.words); }
    assert_eq!([1, 3].map(|calls| answer(&of("On plan.", calls))), ["on plan, after 1 tool call", "on plan, after 3 tool calls"]);
}

#[tokio::test]
async fn ac324_the_row_ends_with_its_turn_and_holds_its_tokens() {
    let app = billing("look-kept");
    let now = ops::now();
    let row = || app.tasks.with(|tx| journal::page(tx, "b", journal::Show::All, None, 0)).unwrap().0.remove(0);
    let (look, over_at) = app.tasks.with(|tx| {
        prompts(tx, SEAT, "boss", "p7", now - 20)?;
        begun(tx, "b", ("boss", "p7"), now - 20)?;
        let look = seat_look(tx)?.unwrap();
        assert!(asked(tx, look)?.over.is_none(), "its turn runs");
        // what it did in that turn, then its end
        journal::seat(tx, "b", "x", "y", now - 15)?;
        let act = journal::open(tx, "b", &journal::New { kind: journal::ACT, what: "note", look: going(tx, "b")?, ..journal::New::default() }, now - 14)?;
        journal::done(tx, act, "Kept.", None, now - 14)?;
        ended(tx, "boss", End::Turn("p7".into(), "ended"), now - 10)?;
        // another turn's act, before the look's answer is read
        assert_eq!(going(tx, "b")?, None);
        prompts(tx, SEAT, "boss", "p8", now - 8)?;
        let o = asked(tx, look)?;
        assert!(o.over == Some(("ended".into(), now - 10)) && o.source.is_some(), "a later turn changes nothing of it");
        kept(tx, &o, Some(&Said { words: "On plan.".into(), calls: 0, tokens: Some(SPENT), cut: false, at: now - 10 }))?;
        let later = journal::open(tx, "b", &journal::New { kind: journal::ACT, what: "add_comment", look: going(tx, "b")?, ..journal::New::default() }, now - 5)?;
        journal::done(tx, later, "", None, now - 5)?;
        Ok((look, o.over.unwrap().1))
    }).unwrap();
    let all = app.tasks.with(|tx| journal::page(tx, "b", journal::Show::All, None, 0)).unwrap().0;
    let of = |what: &str| all.iter().find(|r| r["what"] == what).unwrap().clone();
    let one = of("Look");
    assert_eq!((one["id"].clone(), one["kind"].clone(), one["outcome"].clone(), one["result"].clone()), (json!(look), json!("look"), json!("done"), json!("on plan")));
    assert_eq!(one["tokens"], json!({"input": 3, "cache_read": 9000, "cache_write": 120, "output": 6}));
    assert_eq!((of("note")["look"].clone(), of("add_comment")["look"].clone(), of("x")["look"].clone()), (json!(now - 20), Value::Null, Value::Null), "an act of its turn is under it");
    assert_eq!(app.tasks.with(|tx| journal::page(tx, "b", journal::Show::Plan, None, 0)).unwrap().0.len(), 1);
    assert_eq!((over_at, app.tasks.with(seat_look)), (now - 10, Ok(None)));
    // a turn that failed, and one whose transcript nobody can read
    for (how, words) in [("failed", "Its turn failed."), ("ended", "Its answer and its tokens could not be read from the agent's transcript.")] {
        app.tasks.with(|tx| {
            prompts(tx, SEAT, "boss", how, now)?;
            begun(tx, "b", ("boss", how), now)?;
            ended(tx, "boss", End::Turn(how.into(), if how == "failed" { "failed" } else { "ended" }), now)?;
            let look = seat_look(tx)?.unwrap();
            kept(tx, &asked(tx, look)?, None)
        }).unwrap();
        assert_eq!((row()["result"].clone(), row()["tokens"].clone()), (json!(words), Value::Null));
    }
}

const SPENT: Totals = Totals { input: 3, output: 6, cache_write: 120, cache_read: 9000, cache_write_1h: 0 };

#[tokio::test]
async fn ac324_a_look_that_was_stopped_says_so_and_keeps_its_tokens() {
    let app = billing("look-cut");
    let now = ops::now();
    let row = || app.tasks.with(|tx| journal::page(tx, "b", journal::Show::All, None, 0)).unwrap().0.remove(0);
    let look = |turn: &str| app.tasks.with(|tx| { prompts(tx, SEAT, "boss", turn, now - 20)?; begun(tx, "b", ("boss", turn), now - 20)?; asked(tx, seat_look(tx)?.unwrap()) }).unwrap();
    let cut = Said { words: "The importer".into(), calls: 1, tokens: Some(SPENT), cut: true, at: now - 12 };
    // Esc: no hook says so, its transcript does
    let one = look("p7");
    assert_eq!(one.over, None);
    app.tasks.with(|tx| kept(tx, &one, Some(&cut))).unwrap();
    let said = row();
    assert_eq!((said["outcome"].clone(), said["result"].clone(), said["tokens"]["cache_read"].clone()), (json!("refused"), json!("Its turn was stopped before its answer."), json!(9000)));
    // before its model said anything: it has no tokens, and an end
    let early = look("p6");
    app.tasks.with(|tx| kept(tx, &early, Some(&Said { words: String::new(), calls: 0, tokens: None, cut: true, at: now - 12 }))).unwrap();
    assert_eq!((row()["outcome"].clone(), row()["tokens"].clone(), app.tasks.with(seat_look)), (json!("refused"), Value::Null, Ok(None)));
    // the owner's prompt went into its turn: nothing of its own can be read, or it reads as one that ended
    look("p8");
    let other = app.tasks.with(|tx| { prompts(tx, SEAT, "boss", "p9", now - 5)?; asked(tx, seat_look(tx)?.unwrap()) }).unwrap();
    assert_eq!((other.over.clone(), app.tasks.with(|tx| going(tx, "b"))), (Some(("cut".into(), now - 5)), Ok(None)), "what is done next is not its");
    app.tasks.with(|tx| kept(tx, &other, None)).unwrap();
    assert_eq!((row()["result"].clone(), row()["tokens"].clone()), (json!("Its turn was stopped before its answer."), Value::Null));
    look("p10");
    let other = app.tasks.with(|tx| { prompts(tx, SEAT, "boss", "p11", now - 5)?; asked(tx, seat_look(tx)?.unwrap()) }).unwrap();
    app.tasks.with(|tx| kept(tx, &other, Some(&Said { words: "The importer".into(), calls: 1, tokens: Some(SPENT), cut: false, at: now - 12 }))).unwrap();
    assert_eq!((row()["result"].clone(), row()["tokens"]["output"].clone()), (json!("Its turn was stopped before its answer."), json!(6)));
}

fn seat_look(tx: &Transaction) -> Result<Option<i64>, String> {
    Ok(seat::of(tx, "b")?.unwrap().look)
}
