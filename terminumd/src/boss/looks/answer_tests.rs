// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A look's answer and its tokens, read from a transcript as Claude Code writes one (terminum-boss.md AC-324).

use serde_json::{json, Value};

use super::super::super::wakes::tests::{billing, over as ended, prompts, SEAT};
use super::super::{taken, Shown};
use super::*;
use crate::boss::lives::End;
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
    assert_eq!((answer(&quiet), quiet.calls), (ON_PLAN, 0));
    let t = quiet.tokens;
    assert_eq!((t.input, t.cache_read, t.cache_write, t.output), (3, 9000, 120, 6), "one message in two lines is one");
    let acts = said(&source(&lab), "p3", noon + 200).unwrap();
    assert_eq!((answer(&acts), acts.calls, acts.tokens.cache_read, acts.tokens.output), ("Told %7 to go on.", 1, 18_370, 100));
    assert_eq!(said(&source(&lab), "p9", noon + 300), None);
    // its last lines are not written yet
    lab.add(&lab.claude(ONE), &[prompt(300, "p4", "Look.")]);
    assert_eq!(said(&source(&lab), "p4", noon + 300), None);
}

#[test]
fn ac324_on_plan_is_that_alone_with_no_tool_called() {
    let of = |words: &str, calls| Said { words: words.into(), calls, tokens: Totals::default() };
    for quiet in ["on plan", "On plan.", "\"on plan\"", "**On plan**"] { assert_eq!(answer(&of(quiet, 0)), ON_PLAN); }
    for other in [of("on plan", 1), of("on plan, but %7 asks", 0), of("Not on plan", 0)] { assert_eq!(answer(&other), other.words); }
}

#[tokio::test]
async fn ac324_the_row_ends_with_its_turn_and_holds_its_tokens() {
    let app = billing("look-kept");
    let now = ops::now();
    let row = || app.tasks.with(|tx| journal::page(tx, "b", journal::Show::All, None, 0)).unwrap().0.remove(0);
    let (look, over_at) = app.tasks.with(|tx| {
        prompts(tx, SEAT, "boss", "p7", now - 20)?;
        taken(tx, "b", &Shown { look: true, fires: Vec::new() }, ("boss", "p7"), now - 20)?;
        let look = tx.query_row("SELECT look FROM boss_seats", [], |r| r.get::<_, i64>(0)).map_err(sql)?;
        assert!(over(tx, "b", look)?.is_none(), "its turn runs");
        // what it did in that turn, then its end
        journal::seat(tx, "b", "x", "y", now - 15)?;
        let act = journal::open(tx, "b", &journal::New { kind: journal::ACT, what: "note", ..journal::New::default() }, now - 14)?;
        journal::done(tx, act, "Kept.", None, now - 14)?;
        ended(tx, "boss", End::Turn("p7".into(), "ended"), now - 10)?;
        let o = over(tx, "b", look)?.expect("its turn is over");
        assert!(!o.failed && o.at == now - 10 && o.source.is_some());
        kept(tx, "b", &o, Some(&Said { words: "On plan.".into(), calls: 0, tokens: Totals { input: 3, output: 6, cache_write: 120, cache_read: 9000, ..Totals::default() } }))?;
        let later = journal::open(tx, "b", &journal::New { kind: journal::ACT, what: "add_comment", ..journal::New::default() }, now - 5)?;
        journal::done(tx, later, "", None, now - 5)?;
        Ok((look, o.at))
    }).unwrap();
    let all = app.tasks.with(|tx| journal::page(tx, "b", journal::Show::All, None, 0)).unwrap().0;
    let of = |what: &str| all.iter().find(|r| r["what"] == what).unwrap().clone();
    let one = of("Look");
    assert_eq!((one["id"].clone(), one["kind"].clone(), one["outcome"].clone(), one["result"].clone()), (json!(look), json!("look"), json!("done"), json!("on plan")));
    assert_eq!(one["tokens"], json!({"input": 3, "cache_read": 9000, "cache_write": 120, "output": 6}));
    assert_eq!((of("note")["look"].clone(), of("add_comment")["look"].clone(), of("x")["look"].clone()), (json!(now - 20), Value::Null, Value::Null), "an act of its turn is under it");
    assert_eq!(app.tasks.with(|tx| journal::page(tx, "b", journal::Show::Plan, None, 0)).unwrap().0.len(), 1);
    assert_eq!((over_at, app.tasks.with(|tx| seat_look(tx))), (now - 10, Ok(None)));
    // a turn that failed, and one whose transcript nobody can read
    for (how, words) in [("failed", "Its turn failed."), ("ended", "Its answer and its tokens could not be read from the agent's transcript.")] {
        app.tasks.with(|tx| {
            prompts(tx, SEAT, "boss", how, now)?;
            taken(tx, "b", &Shown { look: true, fires: Vec::new() }, ("boss", how), now)?;
            ended(tx, "boss", End::Turn(how.into(), if how == "failed" { "failed" } else { "ended" }), now)?;
            let look = seat_look(tx)?.unwrap();
            kept(tx, "b", &over(tx, "b", look)?.unwrap(), None)
        }).unwrap();
        assert_eq!((row()["result"].clone(), row()["tokens"].clone()), (json!(words), Value::Null));
    }
}

fn seat_look(tx: &Transaction) -> Result<Option<i64>, String> {
    tx.query_row("SELECT look FROM boss_seats", [], |r| r.get(0)).map_err(sql)
}
