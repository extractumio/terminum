// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss reads its project's sessions (terminum-boss.md AC-330) through its own calls, against transcripts written here.

use std::collections::HashMap;

use serde_json::{json, Value};

use super::super::boss::{run, Call};
use super::super::bossasked::{asked, cursors, stands, Asked, Cursor};
use super::super::tests::app;
use super::super::DATA;
use crate::app::Shared;
use crate::boss::lives::{self, Began, Heard};
use crate::boss::seat::{self, Change};
use crate::page::projects::Project;
use crate::tasks::ops::sql;
use crate::tasks::projects::{write, Saved};
use crate::transcript::ask::Reading;
use crate::transcript::turns::{Since, Source, Turn, Turns};
use crate::transcript::tests::{calls, prompt, result, says, side, Lab, NOON, ONE, TWO};

pub const SEAT: &str = "tmux:local:t:%9";
pub const SEVEN: &str = "tmux:local:t:%7";
const FAR: &str = "tmux:local:t:%8";
pub const THREE: &str = "33333333-3333-4333-8333-333333333333";

/// api's Boss in %9, api's session %7 and web's %8, and the agents' own folders in a lab.
pub struct Billing {
    pub app: Shared,
    pub lab: Lab,
}

impl Billing {
    pub fn new(tag: &str) -> Billing {
        let (app, _) = app(tag);
        let lab = Lab::new(tag);
        let named = lab.named().join(" ");
        let b = Billing { app, lab };
        b.app.tasks.with(|tx| tx.execute("UPDATE agents SET command = ?1 || ' claude' WHERE id = 'a1'", [named]).map(drop).map_err(sql)).unwrap();
        b.put(&[SEAT, SEVEN], &[FAR]);
        b.app.tasks.with(|tx| {
            seat::change(tx, "api", &Change { on: Some(true), agent: Some("a1".into()), ..Change::default() })?;
            let seat = seat::of(tx, "api")?.unwrap();
            assert!(seat::starting(tx, &seat, SEAT, "mark", &["claude".into()], "turned on", 5)?.is_some());
            Ok(())
        }).unwrap();
        b
    }

    /// The projects' sessions as the session list has them now.
    pub fn put(&self, api: &[&str], web: &[&str]) {
        let project = |id: &str, members: &[&str]| Project { id: id.into(), name: id.into(), color: 1, host: None, dir: self.lab.dir.join("repo").display().to_string(), members: members.iter().map(|m| (*m).to_string()).collect() };
        self.app.tasks.with(|tx| write(tx, &Saved { list: vec![project("api", api), project("web", web)], ..Saved::default() })).unwrap();
    }

    /// A hook of `key`'s agent: its conversation, and whose turn `turn` is.
    pub fn hears(&self, key: &str, agent: &str, session: &str, turn: &str, sender: &str) {
        let path = if agent == "codex" { self.lab.codex(session) } else { self.lab.claude(session) };
        let h = Heard { key: key.into(), agent: agent.into(), session: session.into(), path: path.display().to_string(), began: Began::Anew, turn: Some((turn.into(), sender.into())), at: 1 };
        self.app.tasks.with(|tx| lives::heard(tx, &h)).unwrap();
        // the transcripts here were written on their own day, not as the pane opened
        self.app.tasks.with(|tx| tx.execute("UPDATE session_stays SET began_at = 0 WHERE ended_at IS NULL AND life IN (SELECT id FROM session_lives WHERE pane_key = ?1)", [key]).map(drop).map_err(sql)).unwrap();
    }

    pub async fn call(&self, tool: &str, args: Value) -> Result<String, String> {
        run(&self.app, Call { key: SEAT.into(), project: "api".into(), other: false, word: crate::roles::bossturn::Word::Own, tool: tool.into(), args, why: None }).await
    }

    /// An answer's data.
    pub async fn read(&self, tool: &str, args: Value) -> Value {
        let said = self.call(tool, args.clone()).await.unwrap_or_else(|e| panic!("{tool} {args}: {e}"));
        serde_json::from_str(said.strip_prefix(DATA).unwrap_or_else(|| panic!("{said}")).trim_start()).unwrap()
    }

    /// Two turns of %7's: the human's, red; Dispatcher's, green.
    pub fn two(&self) {
        self.hears(SEVEN, "claude", ONE, "p1", "human");
        self.hears(SEVEN, "claude", ONE, "p2", "dispatcher");
        self.lab.add(&self.lab.claude(ONE), &[
            prompt(1, "p1", "Fix the importer. API_TOKEN=hunter2 is staging's"), says(2, "I look.", "tool_use"),
            calls(3, "t1", "Bash", json!({"command": "make test", "env": {"DB_PASSWORD": "swordfish"}})), result(4, "p1", "t1", &format!("exit 2\n{}", "refund row lost\n".repeat(900)), true), says(5, "Tests are red.", "end_turn"),
            prompt(60, "p2", "Try again"), says(61, "Green now: the refund is counted once.", "end_turn"),
        ]);
    }
}

fn field<'a>(v: &'a Value, list: &str, f: &str) -> Vec<&'a str> {
    v[list].as_array().map(|l| l.iter().map(|t| t[f].as_str().unwrap_or("")).collect()).unwrap_or_default()
}

#[tokio::test]
async fn ac330_the_cursor_is_the_bosss_and_gives_no_turn_twice() {
    let b = Billing::new("read-cursor");
    b.two();
    let first = b.read("get_history", json!({"session": "%7"})).await;
    assert_eq!(field(&first, "turns", "by"), ["the human", "Dispatcher"]);
    assert_eq!(field(&first, "turns", "last_words"), ["Tests are red.", "Green now: the refund is counted once."]);
    let t = &first["turns"][0];
    assert_eq!((t["prompt"].as_str(), t["tool_calls"].as_u64(), t["tool_errors"].as_u64(), t["ran"].as_str()), (Some("Fix the importer. API_TOKEN=[redacted] is staging's"), Some(1), Some(1), Some("4s")));
    assert!(!first.to_string().contains("hunter2") && first["remain"].is_null(), "{first}");
    let nothing = b.read("get_history", json!({"session": SEVEN})).await;
    assert_eq!((nothing["turns"].is_null(), nothing["nothing_new"].as_bool()), (true, Some(true)), "by its full name the same session");
    // an answer that never came is read again, the cursor where it was
    let last = b.read("get_history", json!({"session": "%7", "from": "last"})).await;
    assert_eq!(last["turns"], first["turns"]);
    b.lab.add(&b.lab.claude(ONE), &[prompt(120, "p3", "And the docs"), says(121, "Written.", "end_turn")]);
    assert_eq!(b.read("get_history", json!({"session": "%7", "from": "last"})).await["turns"], first["turns"], "the page given last, and nothing after it");
    let from = b.read("get_history", json!({"session": "c1", "from": t["turn"]})).await;
    assert_eq!(field(&from, "turns", "prompt").len(), 3);
    assert_eq!(field(&b.read("get_history", json!({"session": "%7", "from": "start"})).await, "turns", "prompt").len(), 3);
    assert_eq!(field(&b.read("get_history", json!({"session": "%7", "from": "2026-12-28"})).await, "turns", "prompt").len(), 3);
    assert!(b.read("get_history", json!({"session": "%7", "from": "2027-01-02"})).await["turns"].is_null());
    let new = b.read("get_history", json!({"session": "%7"})).await;
    assert_eq!((field(&new, "turns", "prompt"), field(&new, "turns", "by")), (vec!["And the docs"], vec!["not known"]), "reading elsewhere moved nothing");
    for (args, no) in [(json!({"session": "%7", "from": "yesterday"}), "from: how long ago"), (json!({"session": "%7", "from": "c9@0"}), "c9@0 is not of %7."), (json!({"session": "%7", "turn": "x"}), "is no turn's or item's ID")] {
        let e = b.call("get_history", args).await.unwrap_err();
        assert!(e.contains(no), "{e}");
    }
}

#[tokio::test]
async fn ac330_one_turns_rows_and_one_item_a_page_at_a_time() {
    let b = Billing::new("read-rows");
    b.two();
    let turn = b.read("get_history", json!({"session": "%7", "from": "start"})).await["turns"][0]["turn"].clone();
    let rows = b.read("get_history", json!({"session": "%7", "turn": turn})).await;
    assert_eq!(field(&rows, "rows", "kind"), ["prompt", "answer", "tool_call", "tool_result", "answer"]);
    assert!(!rows.to_string().contains("hunter2") && !rows.to_string().contains("swordfish"), "{rows}");
    let errors = b.read("get_history", json!({"session": "%7", "turn": turn, "kinds": "tool_result, tool_call"})).await;
    assert_eq!((field(&errors, "rows", "kind"), errors["rows"][1]["error"].as_bool()), (vec!["tool_call", "tool_result"], Some(true)));
    let item = errors["rows"][1]["item"].clone();
    let one = b.read("get_item", json!({"session": "%7", "item": item})).await;
    assert_eq!((one["page"].as_str(), one["after"].as_str(), one["text"].as_str().unwrap().len()), (Some("1 of 2"), Some("1"), 8000));
    let two = b.read("get_item", json!({"session": "%7", "item": item, "after": "1"})).await;
    assert_eq!((two["page"].as_str(), two["after"].is_null()), (Some("2 of 2"), true));
    assert_eq!(one["size"].as_u64().unwrap() as usize, 8000 + two["text"].as_str().unwrap().chars().count());
    assert!(b.call("get_history", json!({"session": "%7", "turn": turn, "kinds": "thought"})).await.unwrap_err().starts_with("kinds: of prompt"));
    for id in ["c1@3", "c1@99999999", "c1/a1b2@0"] {
        let e = b.call("get_item", json!({"session": "%7", "item": id})).await.unwrap_err();
        assert!(e.contains(&format!("{id} is not there")) || e.starts_with("No history for %7"), "{id}: {e}");
    }
}

#[tokio::test]
async fn ac330_each_conversation_of_a_pane_has_a_cursor() {
    let b = Billing::new("read-two");
    b.two();
    b.read("get_history", json!({"session": "%7"})).await;
    b.hears(SEVEN, "claude", TWO, "q1", "manager");
    b.lab.add(&b.lab.claude(TWO), &[prompt(200, "q1", "After the clear"), says(201, "Here.", "end_turn")]);
    let new = b.read("get_history", json!({"session": "%7"})).await;
    assert_eq!((field(&new, "turns", "prompt"), field(&new, "turns", "by"), new["turns"][0]["turn"].as_str()), (vec!["After the clear"], vec!["a manager"], Some("c2@0")));
    assert_eq!(field(&b.read("get_history", json!({"session": "%7", "from": "start"})).await, "turns", "prompt").len(), 3, "in their order");
    assert_eq!(field(&b.read("get_history", json!({"session": "c2", "from": "start"})).await, "turns", "prompt"), ["After the clear"], "one alone, by its number");
}

#[tokio::test]
async fn ac330_what_cannot_be_read_is_said() {
    let b = Billing::new("read-fails");
    let history = |session: &'static str| b.call("get_history", json!({"session": session}));
    assert_eq!(history("%7").await.unwrap_err(), "No history for %7: its agent reports no transcript.");
    for other in ["%8", FAR, "%99", "c5", "7", "billing"] {
        assert_eq!(b.call("get_history", json!({"session": other})).await.unwrap_err(), format!("{other} is outside your project."));
        assert_eq!(b.call("get_session", json!({"session": other})).await.unwrap_err(), format!("{other} is outside your project."));
        assert_eq!(b.call("search_history", json!({"session": other, "query": "x"})).await.unwrap_err(), format!("{other} is outside your project."));
        assert_eq!(b.call("note", json!({"session": other, "text": "x"})).await.unwrap_err(), format!("{other} is outside your project."));
    }
    // web's own conversation, by its number and by an item's ID
    b.hears(FAR, "claude", TWO, "q1", "human");
    b.lab.add(&b.lab.claude(TWO), &[prompt(1, "q1", "web's secret plan")]);
    b.two();
    assert_eq!(history("c1").await.unwrap_err(), "c1 is outside your project.");
    assert_eq!(b.call("get_item", json!({"session": "%7", "item": "c1@0"})).await.unwrap_err(), "c1@0 is not of %7.");
    // read, then gone, as after its agent cleaned its old sessions
    b.read("get_history", json!({"session": "%7"})).await;
    std::fs::remove_file(b.lab.claude(ONE)).unwrap();
    let lost = b.read("get_history", json!({"session": "%7"})).await;
    let says = lost["says"][0].as_str().unwrap();
    assert!(says.starts_with("c2: its transcript is gone. What it holds after 2026-12-29 ") && says.ends_with(" is lost."), "{says}");
    assert_eq!(history("%7").await.unwrap_err(), "No history for %7: its transcript is not there: its agent has written none yet, or removed it.", "said once with what was lost");
    // named outside the agents' own folders
    let out = b.lab.dir.join(format!("{THREE}.jsonl"));
    b.lab.add(&out, &[prompt(1, "p", "not an agent's file")]);
    b.app.tasks.with(|tx| lives::heard(tx, &Heard { key: SEVEN.into(), agent: "claude".into(), session: THREE.into(), path: out.display().to_string(), began: Began::Anew, turn: None, at: 1 })).unwrap();
    assert_eq!(history("c3").await.unwrap_err(), "No history for c3: its transcript lies outside its agent's own folder.");
    let known = b.call("get_session", json!({"session": "%7"})).await.unwrap();
    assert!(known.contains("No history for %7: its transcript ") && known.contains("Its plan:") || known.contains("Its tmux server"), "{known}");
}

#[tokio::test]
async fn ac330_a_session_gone_to_another_project_is_the_bosss_no_more() {
    let b = Billing::new("read-moved");
    b.two();
    b.read("get_history", json!({"session": "%7"})).await;
    b.call("note", json!({"session": "%7", "text": "BILL-12"})).await.unwrap();
    b.put(&[SEAT], &[SEVEN, FAR]);
    // what it did as api's stays api's to read, under its conversation's name; what it does now is web's
    let mut later = prompt(1, "p9", "web's now");
    later["timestamp"] = json!("2099-12-29T12:00:00.000Z");
    b.lab.add(&b.lab.claude(ONE), &[later]);
    let old = b.read("get_history", json!({"session": "c1"})).await;
    assert_eq!(field(&old, "turns", "last_words"), ["Tests are red.", "Green now: the refund is counted once."], "{old}");
    assert!(old["says"][0].as_str().unwrap().contains("of another time than the session's own in your project"), "{old}");
    let known = b.call("get_session", json!({"session": "%7"})).await.unwrap();
    assert!(known.contains("Closed ") && !known.contains("BILL-12"), "{known}");
    assert!(b.read("search_history", json!({"query": "web's"})).await["rows"].is_null());
}

#[tokio::test]
async fn ac330_what_is_known_of_a_session_at_one_look() {
    let b = Billing::new("read-known");
    b.two();
    let known = |s: &'static str| b.call("get_session", json!({"session": s}));
    let first = known("%7").await.unwrap();
    assert!(first.contains("In its history, none of it read by you yet: 2 turns, 1 started by the human, 1 tool error. get_history reads them."), "{first}");
    assert!(first.contains("last words, 2026-12-29 ") && first.contains("\nGreen now: the refund is counted once.\n"), "{first}");
    let said = b.call("note", json!({"session": "%7", "text": "BILL-12, importer v2. Watch: the dry run."})).await.unwrap();
    assert_eq!(said, "Your card of %7 is kept: get_session gives it back.");
    b.app.tasks.with(|tx| tx.execute("UPDATE boss_sessions SET card_at = ?1", [NOON + 30_000]).map(drop).map_err(sql)).unwrap();
    let second = known("%7").await.unwrap();
    assert!(second.contains("BILL-12, importer v2. Watch: the dry run.") && second.contains("1 tool error; 1 of the turns after the card was written."), "{second}");
    // a subagent went on after its main agent's turn had ended, and failed at something
    let sub = b.lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl");
    b.read("get_history", json!({"session": "%7"})).await;
    b.lab.add(&sub, &side(vec![result(90, "p1", "s", "no such file", true)]));
    let added = known("%7").await.unwrap();
    assert!(added.contains("New since you read it: 1 item added to 1 turn you read before, 1 tool error. get_history reads them."), "{added}");
    let once_more = b.read("get_history", json!({"session": "%7"})).await;
    let t = &once_more["turns"][0];
    assert_eq!((field(&once_more, "turns", "prompt").len(), t["prompt"].as_str(), t["tool_errors"].as_u64(), t["ran"].is_null()), (1, Some("Fix the importer. API_TOKEN=[redacted] is staging's"), Some(1), true));
    assert!(t["added_to"].as_str().unwrap().starts_with("1 item since you read it, the last 2026-12-29 "), "{t}");
    let third = known("%7").await.unwrap();
    assert!(third.contains("New since you read it: nothing.") && third.contains("Green now: the refund is counted once."), "its last words stay known: {third}");
    // a new card in place of the old; too long, with keys in it, or of a chapter: none
    b.call("note", json!({"session": "%7", "text": "Done. TOKEN=abc123"})).await.unwrap();
    let card = known("%7").await.unwrap();
    assert!(card.contains("Done. TOKEN=[redacted]") && !card.contains("BILL-12"), "{card}");
    assert!(b.call("note", json!({"session": "%7", "text": "word ".repeat(101)})).await.unwrap_err().starts_with("A card is at most 100 words"));
    assert!(b.call("note", json!({"session": "%7", "text": "a\u{1b}[31mb"})).await.is_err());
    assert_eq!(run(&b.app, Call { key: SEAT.into(), project: "api".into(), other: true, word: crate::roles::bossturn::Word::Own, tool: "note".into(), args: json!({"session": "%7", "text": "x"}), why: None }).await.unwrap_err(), "Not done: only the Boss's main agent acts on the project, not a subagent. Report to it instead.");
}

#[tokio::test]
async fn ac330_the_bosss_own_past_is_read_as_a_session() {
    let b = Billing::new("read-seat");
    b.two();
    for (id, turn, n) in [(TWO, "s1", 1), (THREE, "s2", 2)] {
        b.hears(SEAT, "claude", id, turn, "dispatcher");
        b.app.tasks.with(|tx| seat::heard(tx, SEAT, id, NOON / 1000 + n * 10)).unwrap();
        b.lab.add(&b.lab.claude(id), &[prompt(n * 10, turn, "Look."), says(n * 10 + 1, &format!("Chapter {n} saw the refund."), "end_turn")]);
    }
    // the first chapter's conversation, taken up elsewhere once the second had begun, is no chapter's there
    b.lab.add(&b.lab.claude(TWO), &[prompt(60, "s9", "The refund, elsewhere")]);
    let past = b.read("get_history", json!({"session": "seat", "chapter": "1"})).await;
    assert_eq!((past["session"].as_str(), field(&past, "turns", "last_words"), field(&past, "turns", "by")), (Some("chapter 1"), vec!["Chapter 1 saw the refund."], vec!["terminumd"]));
    assert!(past["says"][0].as_str().unwrap().contains("of another time than the session's own"), "{past}");
    assert_eq!(b.read("get_history", json!({"session": "seat", "chapter": "1"})).await["nothing_new"], json!(true), "a chapter has a cursor as any session has");
    assert_eq!(b.call("get_history", json!({"session": "seat"})).await.unwrap_err(), "chapter is required: the Boss's chapters are 1 to 2.");
    assert_eq!(b.call("get_history", json!({"session": "seat", "chapter": "3"})).await.unwrap_err(), "chapter is required: the Boss's chapters are 1 to 2.");
    let found = b.read("search_history", json!({"query": "refund", "session": "seat", "chapter": "2"})).await;
    assert_eq!((found["found"].as_u64(), found["rows"][0]["lines"].as_str()), (Some(1), Some("Chapter 2 saw the refund.")));
    let all = b.read("search_history", json!({"query": "refund"})).await;
    assert!(!all.to_string().contains("Chapter"), "a search over the project leaves the Boss's own out: {all}");
}

#[tokio::test]
async fn ac330_a_cursor_moves_only_where_it_stood_as_the_reading_began() {
    let b = Billing::new("read-raced");
    b.two();
    let args = json!({"session": "%7"});
    let was = || b.app.tasks.with(|tx| {
        let now = asked(tx, "api", &args)?;
        let cursors = cursors(tx, "api", &now)?;
        Ok((now, cursors))
    }).unwrap();
    let moved = |n: u64| vec![(1, Some(Cursor { since: Since { places: [(String::new(), n)].into(), ..Since::default() }, at: 5, read_at: 5 }))];
    let first = was();
    let go = |was: &(Asked, HashMap<i64, Cursor>), n| b.app.tasks.with(|tx| {
        stands(tx, "api", &args, &was.0)?;
        super::moves(tx, "api", &was.0, &was.1, moved(n), super::Page::new())
    });
    go(&first, 10).unwrap();
    // another call read it meanwhile
    assert_eq!(go(&first, 20).unwrap_err(), "%7 was read by another call while it was read: ask again.");
    let second = was();
    // it went to another project and came back: what was read is of a time that is no more the project's
    b.put(&[SEAT], &[SEVEN, FAR]);
    assert_eq!(go(&second, 30).unwrap_err(), "%7 moved, closed or went on in another pane while it was read: ask again.");
    b.put(&[SEAT, SEVEN], &[FAR]);
    assert!(go(&second, 30).is_err());
    assert_eq!(b.app.tasks.with(|tx| tx.query_row("SELECT count(*) FROM boss_reads", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap(), 0, "the cursor went with it");
}

#[tokio::test]
async fn ac330_a_conversation_that_cannot_be_read_is_said_beside_those_that_can() {
    let b = Billing::new("read-half");
    b.two();
    b.hears(SEVEN, "claude", TWO, "q1", "human");
    let known = b.call("get_session", json!({"session": "%7"})).await.unwrap();
    assert!(known.contains("No history for c2 of %7: its transcript is not there") && known.contains("The last words of the last turn that could be read, 2026-12-29 "), "{known}");
}

#[tokio::test]
async fn ac330_a_session_that_came_from_another_project_shows_no_plan_and_no_screen_of_before() {
    let b = Billing::new("read-came");
    let now = crate::auth::store::unix_now();
    let shown = |came: u64| super::super::bossknows::since(&b.app, SEVEN, came as i64 * 1000);
    let plan = |step: &str, at: u64| {
        let update = crate::plans::Update { items: Some(vec![(step.to_string(), "in_progress".to_string())]), doing: (at < now).then(|| "web's own doing".into()), ..Default::default() };
        assert!(b.app.plans.mcp(SEVEN, "claude", Some(ONE), update, at));
    };
    plan("web's own step", now - 9);
    let said = shown(now - 5);
    assert!(said.starts_with("It came to your project from another one, ") && said.ends_with("Its plan:\nNone since then."), "{said}");
    plan("Billing's step", now);
    let said = shown(now - 5);
    assert!(said.contains("Billing's step") && !said.contains("web's own"), "{said}");
    // a plan of its agent's tool, whose items come one by one: a change of one leaves the others as old as they were
    let op = |op: Value, at: u64| b.app.plans.hook(SEVEN, "claude", Some(ONE), &op, at);
    op(json!({"op": "add", "id": "1", "text": "web's own step"}), now - 9);
    for change in [json!({"op": "set", "id": "1", "status": "completed"}), json!({"op": "set", "id": "9", "status": "completed"}), json!({"op": "add", "id": "2", "text": "one more"})] {
        op(change, now);
        assert!(shown(now - 5).ends_with("Its plan:\nNone since then."));
    }
    op(json!({"op": "all", "items": [{"text": "All anew", "status": "pending"}]}), now);
    assert!(shown(now - 5).contains("All anew"));
}

#[tokio::test]
async fn ac330_the_page_given_as_a_transcript_was_found_changed_is_the_same_once_more() {
    let b = Billing::new("read-anew");
    b.two();
    b.lab.add(&b.lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl"), &side(vec![prompt(3, "p1", "Look")]));
    b.read("get_history", json!({"session": "%7"})).await;
    std::fs::remove_file(b.lab.claude(ONE)).unwrap();
    b.lab.add(&b.lab.claude(ONE), &[prompt(300, "p8", "Anew"), says(301, "Kept.", "end_turn")]);
    let anew = b.read("get_history", json!({"session": "%7"})).await;
    assert_eq!(field(&anew, "turns", "prompt"), ["Anew"]);
    assert!(anew["says"][0].as_str().unwrap().contains("no longer holds the turn you read last"), "{anew}");
    assert_eq!(b.read("get_history", json!({"session": "%7", "from": "last"})).await["turns"], anew["turns"]);
}

#[test]
fn ac330_a_reading_from_a_place_that_was_cut_short_says_where_it_goes_on() {
    let turn = |byte: u64| Turn { byte, own: format!("p{byte}"), items: 1, ended: true, ..Turn::default() };
    let read = |t: Turns| (Reading { source: Source { number: 4, ..Source::default() }, ..Reading::default() }, Ok(t));
    let cut = Turns { turns: vec![turn(0), turn(50)], given: 2, partial: true, places: [(String::new(), 900)].into(), ..Turns::default() };
    let said = super::Said::of(&[read(cut)], &HashMap::new());
    assert_eq!((said.next.as_deref(), said.remain.as_str()), (Some("c4@900"), "more, not read yet: call again"));
    // where turns are left over, at the first of them
    let more = Turns { turns: vec![turn(0), turn(50)], given: 1, partial: true, places: [(String::new(), 900)].into(), ..Turns::default() };
    assert_eq!(super::Said::of(&[read(more)], &HashMap::new()).next.as_deref(), Some("c4@50"));
}

#[tokio::test]
async fn ac330_a_conversation_resumed_in_another_of_the_projects_panes_is_one_by_its_number() {
    let b = Billing::new("read-resumed");
    b.two();
    let ten = "tmux:local:t:%10";
    b.put(&[SEAT, ten], &[FAR]);
    let now = crate::inputs::now_ms();
    let h = Heard { key: ten.into(), agent: "claude".into(), session: ONE.into(), path: b.lab.claude(ONE).display().to_string(), began: Began::Before, turn: Some(("p5".into(), "human".into())), at: now };
    b.app.tasks.with(|tx| lives::heard(tx, &h)).unwrap();
    let mut later = prompt(1, "p5", "Go on here");
    later["timestamp"] = json!("2099-12-29T12:00:00.000Z");
    b.lab.add(&b.lab.claude(ONE), &[later]);
    assert_eq!(field(&b.read("get_history", json!({"session": "%10", "from": "start"})).await, "turns", "prompt"), ["Go on here"]);
    assert_eq!(field(&b.read("get_history", json!({"session": "c1", "from": "start"})).await, "turns", "prompt").len(), 3, "in both panes, the closed one's with it");
}

#[tokio::test]
async fn ac330_the_cursor_of_a_conversation_named_alone_is_of_all_its_panes() {
    let ten = "tmux:local:t:%10";
    for first in ["c1", "%10", "%7"] {
        let b = Billing::new(&format!("read-panes-{}", first.trim_start_matches('%')));
        b.two();
        let reads = |session: &str| { let args = json!({"session": session}); async { b.read("get_history", args).await } };
        let prompts = |v: Value| field(&v, "turns", "prompt").into_iter().map(str::to_string).collect::<Vec<_>>();
        if first == "c1" {
            assert_eq!(prompts(reads("c1").await).len(), 2);
        }
        b.put(&[SEAT, SEVEN, ten], &[FAR]);
        let now = crate::inputs::now_ms();
        let h = Heard { key: ten.into(), agent: "claude".into(), session: ONE.into(), path: b.lab.claude(ONE).display().to_string(), began: Began::Before, turn: Some(("p5".into(), "human".into())), at: now };
        b.app.tasks.with(|tx| lives::heard(tx, &h)).unwrap();
        let mut later = prompt(1, "p5", "Go on here");
        later["timestamp"] = json!("2099-12-29T12:00:00.000Z");
        b.lab.add(&b.lab.claude(ONE), &[later]);
        if first == "%7" {
            // read as the first pane's once it had gone on in the other: past the lines of that one, unread
            assert_eq!(prompts(reads("%7").await).len(), 2);
            assert!(prompts(reads("c1").await).contains(&"Go on here".to_string()));
            continue;
        }
        assert_eq!(prompts(reads(first).await), ["Go on here"], "read before: only what came since, whatever pane it came in");
        // what was read under its number was read as either pane's; what was read as one pane's leaves the other's unread
        assert_eq!(prompts(reads("%7").await).len(), if first == "c1" { 0 } else { 2 });
        assert_eq!(prompts(reads("%10").await).len(), 0);
        // an item a subagent added late to a turn read before is given once, under either name
        reads("c1").await;
        let sub = b.lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl");
        b.lab.add(&sub, &side(vec![calls(90, "s1", "Read", json!({})), result(91, "p2", "s1", "none", false)]));
        assert!(reads("c1").await["turns"][0]["added_to"].is_string());
        assert_eq!(reads("c1").await["nothing_new"], json!(true));
        // one that came in the second pane's time is not the first's, and is not passed over for having been read there
        let mut late = side(vec![result(93, "p5", "s2", "none", false)]);
        late[0]["timestamp"] = json!("2099-12-29T12:00:01.000Z");
        b.lab.add(&sub, &late);
        assert_eq!(reads("%7").await["nothing_new"], json!(true));
        assert_eq!(prompts(reads("c1").await), ["Go on here"]);
        assert_eq!(reads("c1").await["nothing_new"], json!(true));
    }
}

#[tokio::test]
async fn ac330_a_panes_number_names_the_open_one_of_those_that_had_it() {
    let b = Billing::new("read-number");
    b.two();
    let other = "tmux:local:u:%7";
    b.put(&[SEAT, SEVEN, other], &[FAR]);
    assert_eq!(b.call("get_history", json!({"session": "%7"})).await.unwrap_err(), "%7 is a pane of 2 servers: name it in full, as list_sessions does.");
    b.put(&[SEAT, SEVEN], &[FAR]);
    assert_eq!(b.read("get_history", json!({"session": "%7"})).await["turns"].as_array().unwrap().len(), 2);
}

#[test]
fn ac330_a_moved_sessions_state_is_told_without_its_agents_words() {
    use super::super::bossknows::state;
    use crate::tmux::agentstate::State;
    let asks = || Some((State::Waiting, "Pay the salaries now?".to_string()));
    assert_eq!(state(false, asks(), false), "waits for an answer: Pay the salaries now?");
    assert_eq!(state(false, asks(), true), "waits for an answer");
    assert_eq!(state(false, Some((State::Failed, "the payroll file".into())), true), "its last turn failed");
    assert_eq!(state(true, asks(), false), "at work");
}

#[tokio::test]
async fn ac321_a_card_is_a_row_of_the_journal_without_its_words_and_reading_is_none() {
    let b = Billing::new("read-journal");
    b.two();
    *b.app.layout.write() = json!([{"items": [{"id": SEVEN, "title": "importer"}]}]);
    let card = |other: bool, text: &str| Call { key: SEAT.into(), project: "api".into(), other, word: crate::roles::bossturn::Word::Own, tool: "note".into(), args: json!({"session": "%7", "text": text}), why: None };
    run(&b.app, card(false, "Skipped the dry run.")).await.unwrap();
    run(&b.app, card(true, "Of a subagent.")).await.unwrap_err();
    run(&b.app, card(false, &"word ".repeat(101))).await.unwrap_err();
    for (tool, args) in [("get_history", json!({"session": "%7"})), ("search_history", json!({"query": "refund"})), ("get_session", json!({"session": "%7"})), ("list_files", json!({"path": "none"}))] {
        let _ = b.call(tool, args).await;
    }
    let rows = b.app.tasks.with(|tx| crate::tasks::ops::rows(tx, "SELECT what, session, outcome, result, lasting FROM boss_journal WHERE kind = 'act' ORDER BY id", [],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, bool>(4)?)))).unwrap();
    let of = |outcome: &str| ("note".to_string(), Some("importer".to_string()), outcome.to_string());
    assert_eq!(rows.iter().map(|r| (r.0.clone(), r.1.clone(), r.2.clone())).collect::<Vec<_>>(), [of("done"), of("refused"), of("refused")], "{rows:?}");
    assert_eq!((rows[0].3.as_str(), rows[0].4), ("The Boss's card of it is kept.", false));
    assert!(!format!("{rows:?}").contains("dry run") && !format!("{rows:?}").contains("Of a subagent"), "{rows:?}");
}
