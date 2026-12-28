// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use serde_json::{json, Value};

use super::*;
use crate::plans::{Plan, Update};

const K: &str = "tmux:local:terminum:%3";
const T0: u64 = 1_800_000_000;

fn stop() -> Value {
    json!({"agent": "claude", "session": "s1", "event": "Stop", "stop_check": true})
}

fn with(k: &str) -> Value {
    let mut ev = stop();
    ev[k] = json!(true);
    ev
}

/// A plan of four items: two completed, `open` in progress, the rest pending.
fn planned(open: usize) -> Plans {
    let p = Plans::default();
    let items: Vec<Value> = (0..4).map(|n| json!({"text": format!("step {n}"),
        "status": if n < 2 { "completed" } else if n < 2 + open { "in_progress" } else { "pending" }})).collect();
    p.hook(K, "claude", Some("s1"), &json!({"op": "all", "items": items}), T0);
    p
}

fn asked(g: Gate) -> String {
    match g {
        Gate::Ask(text) => text,
        other => panic!("not asked: {other:?}"),
    }
}

// AC-97: the question is terminum's fixed words and the plan's numbers, never an item's text
#[test]
fn ac97_a_turn_ending_with_an_item_in_progress_is_asked_once_in_fixed_words() {
    let p = planned(1);
    let text = asked(p.stop(K, &stop(), false));
    assert!(text.starts_with("terminum: the plan of this session still shows 1 item in progress (2 of 4 completed) as your turn ends."), "{text}");
    for w in ["update_session_plan", "TaskUpdate / update_plan", "completed for what is finished", "blocked or pending", "stays in_progress", "do not repeat your report"] {
        assert!(text.contains(w), "{w}: {text}");
    }
    assert!(!text.contains("step"), "no item's words: {text}");
    assert!(crate::messages::injected(&text) && !crate::messages::injected("fix the tests"), "told from a human's prompt");
    assert!(asked(planned(2).stop(K, &stop(), false)).contains("2 items in progress (2 of 4 completed)"));
    // the agent goes on and ends its turn again: that Stop ends it, whatever the plan says
    assert_eq!(p.stop(K, &with("stop_active"), false), Gate::Pass);
    assert_eq!(p.stop(K, &stop(), false), Gate::Pass, "a plan it left as it was is not asked about twice");
    // sent again with the same step still at work (its work runs elsewhere): the same question is not put again
    p.mcp(K, "claude", Some("s1"), Update { doing: Some("the install runs".into()), ..Update::default() }, T0 + 300);
    assert_eq!(p.stop(K, &stop(), false), Gate::Pass, "asked about that step already");
    // another step at work as a turn ends is a new question
    p.hook(K, "claude", Some("s1"), &json!({"op": "all", "items": [{"text": "more", "status": "in_progress"}]}), T0 + 500);
    asked(p.stop(K, &stop(), false));
}

#[test]
fn ac97_a_turn_that_pauses_asks_or_has_no_step_at_work_ends_unasked() {
    for (why, ev) in [("it already goes on for a Stop hook", with("stop_active")), ("its own tasks still run", with("background")),
                      ("it ends asking the user", with("asks")),
                      ("a hook in the background cannot carry the words", json!({"agent": "claude", "session": "s1", "event": "Stop"})),
                      ("another session's late Stop", json!({"agent": "claude", "session": "s0", "event": "Stop", "stop_check": true})),
                      ("a subagent's", json!({"agent": "claude", "session": "s1", "event": "Stop", "stop_check": true, "sub": "a1"})),
                      ("another event", json!({"agent": "claude", "session": "s1", "event": "PostToolBatch", "stop_check": true}))] {
        assert_eq!(planned(1).stop(K, &ev, false), Gate::Pass, "{why}");
    }
    assert_eq!(planned(1).stop(K, &stop(), true), Gate::Pass, "its subagents still run");
    assert_eq!(planned(0).stop(K, &stop(), false), Gate::Pass, "pending items alone are the next request's");
    assert_eq!(Plans::default().stop(K, &stop(), false), Gate::Pass, "no plan");
    // a plan terminum's MCP tool stored before a hook named the session (Claude Code names none to it) is asked about too
    let mcp = Plans::default();
    mcp.mcp(K, "claude", None, Update { items: Some(vec![("report".into(), "in_progress".into())]), ..Update::default() }, T0);
    asked(mcp.stop(K, &stop(), false));
    let done = Plans::default();
    done.hook(K, "claude", Some("s1"), &json!({"op": "all", "items": [{"text": "a", "status": "completed"}, {"text": "b", "status": "blocked"}]}), T0);
    assert_eq!(done.stop(K, &stop(), false), Gate::Pass, "completed and blocked: closed");
}

// AC-97: a Stop held back for a question the agent never got ends the turn by the hook's second word
#[test]
fn ac97_a_question_that_did_not_reach_the_agent_ends_the_turn_after_all() {
    let p = planned(1);
    asked(p.stop(K, &stop(), false));
    assert_eq!(p.stop(K, &with("final"), false), Gate::Pass, "the held Stop is applied");
    assert_eq!(p.stop(K, &with("final"), false), Gate::Drop, "once");
    // a Stop that was applied at once is not applied again by a hook that missed its answer
    let q = planned(0);
    assert_eq!(q.stop(K, &stop(), false), Gate::Pass);
    assert_eq!(q.stop(K, &with("final"), false), Gate::Drop);
    // the hook gave up on a slow answer and its final came first: its own Stop, late, ends the turn unasked
    let r = planned(1);
    let (mut late, mut last) = (stop(), with("final"));
    (late["stop_id"], last["stop_id"]) = (json!("7-1"), json!("7-1"));
    assert_eq!(r.stop(K, &last, false), Gate::Drop);
    assert_eq!(r.stop(K, &late, false), Gate::Pass, "never held with no hook left to answer");
    asked(r.stop(K, &stop(), false));
    // the question is kept with the plan: a restart does not ask it again
    let back: Plan = serde_json::from_value(serde_json::to_value(&p.cur.lock()[K]).unwrap()).unwrap();
    assert_eq!(back.stop_asked, ["step 2"]);
    let old: Plan = serde_json::from_value(json!({"agent": "claude", "session": "s1", "items": [], "source": "tool", "incomplete": false, "title": null,
        "doing": null, "eta_at": null, "eta_given": null, "updated": 1, "turn_started": null, "reminded_at": null})).unwrap();
    assert!(old.stop_asked.is_empty(), "a plan an older terminumd saved");
}

// AC-97: a turn that went on for the question and was cut off ends by its held Stop, before what cut it off
#[test]
fn ac97_a_held_stop_ends_its_turn_when_the_turn_is_cut_off() {
    let ev = |event: &str, more: Value| {
        let mut v = json!({"agent": "claude", "session": "s1", "event": event});
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        v
    };
    let p = planned(1);
    assert_eq!(p.overtaken(K, &ev("UserPromptSubmit", json!({"prompt": "next"}))), None, "nothing held");
    let text = asked(p.stop(K, &stop(), false));
    for (event, more) in [("PreToolUse", json!({})), ("PostToolBatch", json!({})), ("UserPromptSubmit", json!({"prompt": text})),
                          ("UserPromptSubmit", json!({"prompt": "a subagent's", "sub": "a1"})), ("SubagentStop", json!({"sub": "a1"}))] {
        assert_eq!(p.overtaken(K, &ev(event, more)), None, "{event}: the turn goes on");
    }
    for (event, more) in [("UserPromptSubmit", json!({"prompt": "next"})), ("SessionEnd", json!({})), ("SessionStart", json!({})), ("Interrupt", json!({}))] {
        let held = p.overtaken(K, &ev(event, more)).unwrap_or_else(|| panic!("{event}"));
        assert_eq!((&held["event"], &held["final"], &held["session"]), (&json!("Stop"), &json!(true), &json!("s1")), "{event}");
    }
    let held = p.overtaken(K, &ev("SessionEnd", json!({}))).unwrap();
    assert_eq!(p.stop(K, &held, false), Gate::Pass, "applied as the turn's end");
    assert_eq!(p.overtaken(K, &ev("SessionEnd", json!({}))), None, "once");
    // a pane gone takes what was held with it
    let q = planned(1);
    asked(q.stop(K, &stop(), false));
    q.retain("tmux:local:terminum:", &[]);
    assert_eq!(q.overtaken(K, &ev("SessionEnd", json!({}))), None);
    // one with no plan leaves no record of a Stop its hook gave up on
    let bare = Plans::default();
    let mut last = with("final");
    last["stop_id"] = json!("7-1");
    bare.stop(K, &last, false);
    bare.retain("tmux:local:terminum:", &[]);
    assert!(bare.held.lock().is_empty());
}
