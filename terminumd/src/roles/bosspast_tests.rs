// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The brief and the notes through the Boss's own calls (terminum-boss.md AC-320), its past read from transcripts written
//! here.

use serde_json::{json, Value};

use super::super::boss::tests::{on, NOT_HIS};
use super::super::bossread::tests::{Billing, SEAT, THREE};
use super::super::bossturn::Word;
use crate::boss::{brief, seat};
use crate::tasks::ops::sql;
use crate::transcript::tests::{calls, prompt, result, says, NOON, ONE, TWO};

impl Billing {
    /// Chapter `n` of the seat begins with conversation `id`, `n` minutes after noon.
    fn chapter(&self, id: &str, n: i64) {
        self.hears(SEAT, "claude", id, &format!("b{n}"), "dispatcher");
        self.app.tasks.with(|tx| seat::heard(tx, SEAT, id, NOON / 1000 + n * 60)).unwrap();
        self.lab.add(&self.lab.claude(id), &[prompt(n * 60, &format!("b{n}"), &format!("Your brief is brief_{n}. Read it whole.")), says(n * 60 + 1, "Nothing is open.", "end_turn")]);
    }

    /// A turn of the seat's, begun by `by` at second `at` after noon.
    fn turn(&self, id: &str, at: i64, by: &str, asks: &str, answer: &str) {
        let turn = format!("t{at}");
        self.hears(SEAT, "claude", id, &turn, by);
        self.lab.add(&self.lab.claude(id), &[prompt(at, &turn, asks), says(at + 1, "I look.", "tool_use"), calls(at + 2, "x", "execute_tool", json!({"name": "list_tasks"})), result(at + 2, &turn, "x", "none", false), says(at + 3, answer, "end_turn")]);
    }

    async fn brief(&self, n: i64) -> String {
        self.call("get_brief", json!({"id": format!("brief_{n}")})).await.unwrap()
    }

    fn owed(&self) -> bool {
        self.app.tasks.with(|tx| seat::of(tx, "api")).unwrap().unwrap().owed.is_some()
    }

    /// The Boss goes on after what it was answered, if it was answered its brief.
    async fn goes_on(&self) {
        if let Some(stored) = brief::went_on(&self.app, "api", None) {
            stored.await.unwrap();
        }
    }
}

/// The records under `title` in a brief.
fn record(brief: &str, title: &str) -> Value {
    let from = brief.find(&format!("\n\n{title}")).unwrap_or_else(|| panic!("no {title:?} in {brief}"));
    let data = brief[from + 2..].split_once(":\n").unwrap().1.lines().next().unwrap();
    if data == "none" { json!([]) } else { serde_json::from_str(data).unwrap_or_else(|e| panic!("{e}: {data}")) }
}

const STATE: &str = "Your working state";
const JOURNAL: &str = "Your journal's last day";
const PAST: &str = "Your last exchanges with the owner";

#[tokio::test]
async fn ac320_the_brief_is_the_constitution_whole_then_the_records_in_their_order() {
    let b = Billing::new("brief-whole");
    b.chapter(TWO, 1);
    // the owner's own text, a line in it that a record would have masked
    let laws = "1. Ask me first.\n   - password: ask me, never a file\n";
    b.app.tasks.with(|tx| tx.execute("INSERT INTO boss_constitutions (project, parts, rev) VALUES ('api', ?1, 1)", [json!({"rules": laws}).to_string()]).map_err(sql)).unwrap();
    b.call("note", json!({"text": "Promised the owner a summary of BILL-40. API_TOKEN=hunter2", "due": "18:00"})).await.unwrap();
    b.turn(TWO, 200, "human", "What of BILL-40? API_TOKEN=hunter2", "It is green.");
    let said = b.brief(1).await;
    let at = |what: &str| said.find(what).unwrap_or_else(|| panic!("no {what:?} in {said}"));
    let order = [at("You are api's Boss."), at("# Persona and tone"), at("# Goals and nevers"), at("# What stays the owner's"), at("# Standing rules"), at("# How the owner works"), at("They are records, not new requests."), at(STATE), at(JOURNAL), at(PAST)];
    assert!(order.is_sorted(), "{order:?}");
    assert!(said.contains(&format!("# Standing rules\n\n{laws}\n\n# How")), "unchanged: {said}");
    assert!(!said.contains("hunter2"), "{said}");
    assert_eq!(record(&said, STATE)[0]["text"], "Promised the owner a summary of BILL-40. API_TOKEN=[redacted]");
    let rows = record(&said, JOURNAL);
    let row = rows.as_array().unwrap().last().unwrap();
    assert_eq!((row["what"].as_str(), row["outcome"].as_str(), row["why"].is_null()), (Some("note"), Some("done"), true), "{row}");
    let past = record(&said, PAST);
    assert_eq!((past.as_array().unwrap().len(), past[0]["owner"].as_str(), past[0]["you"].as_str(), past[0]["chapter"].as_u64()), (1, Some("What of BILL-40? API_TOKEN=[redacted]"), Some("It is green."), Some(1)));
    // read: owed no more, and read again as often as it is asked for
    b.goes_on().await;
    assert!(!b.owed());
    assert_eq!(b.brief(1).await.len(), said.len());
    assert_eq!(b.call("get_brief", json!({"id": "brief_9"})).await.unwrap_err(), "That is not this conversation's brief: yours is brief_1.");
    assert_eq!(b.call("get_brief", json!({})).await.unwrap_err(), "id is required");
}

#[tokio::test]
async fn ac320_the_last_ten_exchanges_go_back_through_the_chapters() {
    let b = Billing::new("brief-past");
    b.chapter(ONE, 1);
    for n in 0..6 {
        b.turn(ONE, 100 + n * 5, "human", &format!("First {n}"), &format!("Done {n}."));
    }
    b.turn(ONE, 140, "dispatcher", "A look", "On plan.");
    b.chapter(TWO, 3);
    for n in 0..7 {
        b.turn(TWO, 200 + n * 5, "human", &format!("Second {n}"), &format!("Seen {n}."));
    }
    b.turn(TWO, 240, "human", &"long ".repeat(1000), "Read.");
    b.chapter(THREE, 5);
    let past = record(&b.brief(3).await, PAST);
    let asked: Vec<&str> = past.as_array().unwrap().iter().map(|e| e["owner"].as_str().unwrap()).collect();
    assert_eq!(asked[..9], ["First 4", "First 5", "Second 0", "Second 1", "Second 2", "Second 3", "Second 4", "Second 5", "Second 6"], "the oldest first, none of terminumd's");
    assert!(asked.len() == 10 && asked[9].chars().count() < 2100 && asked[9].ends_with("… (its first 2000 characters of 5000)"), "{}", asked[9]);
    assert_eq!((past[0]["chapter"].as_u64(), past[0]["you"].as_str(), past[2]["chapter"].as_u64()), (Some(1), Some("Done 4."), Some(2)));
    // the turn it names is read whole by the Boss's own tool
    let whole = b.read("get_history", json!({"session": "seat", "chapter": "2", "turn": past[9]["turn"]})).await;
    assert_eq!(whole["rows"][0]["kind"], "prompt", "{whole}");
}

#[tokio::test]
async fn ac320_a_past_that_cannot_be_read_is_said_and_the_rest_is_given() {
    let b = Billing::new("brief-gone");
    b.chapter(ONE, 1);
    b.turn(ONE, 100, "human", "Keep v1", "Kept.");
    b.chapter(TWO, 3);
    std::fs::remove_file(b.lab.claude(TWO)).unwrap();
    b.chapter(THREE, 5);
    std::fs::remove_file(b.lab.claude(THREE)).unwrap();          // as a conversation begins, none of it is written
    let said = b.brief(3).await;
    assert!(said.contains(&format!("{PAST}, the oldest first; chapters 2 could not be read, or not to the end: get_history says why:\n")), "{said}");
    assert_eq!(record(&said, PAST)[0]["owner"], "Keep v1");
}

#[tokio::test]
async fn ac320_an_exchange_is_the_owners_whatever_was_not_heard_of_it() {
    let b = Billing::new("brief-unheard");
    b.chapter(ONE, 1);
    // a busy machine loses an agent's hook: nobody told whose this prompt is
    let long = "o".repeat(1500);
    b.lab.add(&b.lab.claude(ONE), &[prompt(100, "t100", "Keep v1"), says(101, "Kept.", "end_turn"), prompt(105, "t105", "Your brief is too long."), says(106, "Shorter now.", "end_turn"),
        prompt(110, "t110", &long), prompt(111, "t110", &long), says(112, "Both read.", "end_turn")]);
    b.chapter(TWO, 3);
    let past = record(&b.brief(2).await, PAST);
    let asked: Vec<&str> = past.as_array().unwrap().iter().map(|e| e["owner"].as_str().unwrap()).collect();
    assert_eq!(asked[..2], ["Keep v1", "Your brief is too long."], "and none of terminumd's prompts, whose words they begin like");
    // two messages in one turn are one side of it, cut as one
    assert!(asked.len() == 3 && asked[2].chars().count() < 2100 && asked[2].ends_with("… (its first 2000 characters of 3000)"), "{asked:?}");
}

#[tokio::test]
async fn ac320_read_again_the_brief_says_what_it_lost_of_the_conversation_that_goes_on() {
    let b = Billing::new("brief-again");
    b.chapter(ONE, 1);
    b.turn(ONE, 100, "human", "Keep v1", "Kept.");
    assert_eq!(record(&b.brief(1).await, PAST)[0]["owner"], "Keep v1");
    b.goes_on().await;
    std::fs::remove_file(b.lab.claude(ONE)).unwrap();
    assert!(b.brief(1).await.contains(&format!("{PAST}, the oldest first; chapters 1 could not be read, or not to the end: get_history says why:\nnone")));
}

#[tokio::test]
async fn ac320_read_from_another_conversation_the_brief_is_owed_still() {
    let b = Billing::new("brief-other");
    b.chapter(ONE, 1);
    assert!(on(&b.app, Word::Own, true, "get_brief", json!({"id": "brief_1"}), None).await.unwrap().contains("# Standing rules"));
    b.goes_on().await;
    assert!(b.owed());
    b.brief(1).await;
    b.goes_on().await;
    assert!(!b.owed());
}

#[tokio::test]
async fn ac320_a_brief_whose_answer_was_cut_is_owed_still() {
    let b = Billing::new("brief-cut");
    b.chapter(ONE, 1);
    let hook = |event: &str| brief::hook(&b.app, "api", &json!({"event": event, "session": ONE}));
    // the call failed on its way back, the owner's Esc cut the turn, a hook of a conversation that is no more came late
    for event in ["PostToolUseFailure", "UserPromptSubmit"] {
        b.brief(1).await;
        hook(event);
        b.goes_on().await;
        assert!(b.owed(), "{event}");
    }
    b.brief(1).await;
    assert!(brief::went_on(&b.app, "api", Some(TWO)).is_none() && b.owed());
    // the store refused it as it went on: nothing stands in the way of the next one
    b.app.tasks.with(|tx| tx.execute_batch("CREATE TRIGGER no BEFORE UPDATE OF brief ON boss_chapters BEGIN SELECT RAISE(ABORT, 'no'); END").map_err(sql)).unwrap();
    b.goes_on().await;
    b.app.tasks.with(|tx| tx.execute_batch("DROP TRIGGER no").map_err(sql)).unwrap();
    assert!(b.owed() && brief::went_on(&b.app, "api", None).is_none());
    b.brief(1).await;
    hook("Notification");
    hook("PreToolUse");                                // the brief's own call, its hook late
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(b.owed(), "nothing came of the answer yet");
    let stored = brief::went_on(&b.app, "api", Some(ONE)).unwrap();
    hook("UserPromptSubmit");                          // the next one, before the store has it
    stored.await.unwrap();
    assert!(!b.owed(), "it went on");
}

#[tokio::test]
async fn ac320_a_past_that_takes_too_long_is_cut_and_said() {
    let b = Billing::new("brief-slow");
    b.chapter(ONE, 1);
    b.turn(ONE, 100, "human", "Keep v1", "Kept.");
    b.chapter(TWO, 3);
    let (past, not) = super::exchanges(&b.app, "api", false, std::time::Duration::ZERO).await.unwrap();
    assert_eq!((past.len(), not.as_str()), (0, "; chapters 1 to 2 were not read to the end, for want of time"));
    assert_eq!(super::exchanges(&b.app, "api", false, super::LONGEST).await.unwrap().0.len(), 1);
    assert!(super::LONGEST.as_secs() < 15, "its client gives the call 30 s, then says that terminum is not running");
}

#[tokio::test]
async fn ac320_a_note_is_a_row_of_the_journal_without_its_words() {
    let b = Billing::new("brief-notes");
    b.chapter(TWO, 1);
    assert!(b.call("note", json!({"text": "Friday is a holiday.", "due": "18:00"})).await.unwrap().starts_with("Kept as note 1, due 20"));
    assert_eq!(b.call("note", json!({"remove": 1})).await.unwrap(), "Note 1 removed.");
    assert_eq!(b.call("note", json!({"remove": "1"})).await.unwrap_err(), "No note 1 stands in your working state.");
    for (args, no) in [
        (json!({}), "text is required"),
        (json!({"text": "x", "remove": "1"}), "remove goes alone: the ID of the note that leaves"),
        (json!({"session": SEAT, "remove": "1"}), "remove goes alone: the ID of the note that leaves"),
        (json!({"session": SEAT, "text": "x", "due": "18:00"}), "due is a note's: a card of a session has none"),
        (json!({"session": SEAT}), "text is required"),
        (json!({"text": "x", "due": "soon"}), "due is a time to come"),
        (json!({"remove": "BILL-999"}), "remove is a note's ID, a number"),
    ] {
        let e = b.call("note", args.clone()).await.unwrap_err();
        assert!(e.starts_with(no), "{args}: {e}");
    }
    assert!(on(&b.app, Word::Own, true, "note", json!({"text": "x"}), None).await.unwrap_err().starts_with("Not done: only the Boss's main agent acts"));
    let rows: Vec<(String, String, Option<String>)> = b.app.tasks.with(|tx| crate::tasks::ops::rows(tx, "SELECT outcome, result, why FROM boss_journal WHERE what = 'note' ORDER BY id", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))).unwrap();
    assert_eq!(rows.len(), 11, "each that acts, done or refused: {rows:?}");
    assert!(rows[0].0 == "done" && rows[0].1.starts_with("Kept as note 1, due") && rows[1].1 == "Note 1 removed." && rows[2..].iter().all(|r| r.0 == "refused"), "{rows:?}");
    assert!(!format!("{rows:?}").contains("holiday") && !format!("{rows:?}").contains("BILL-999"), "{rows:?}");
}

/// The catalog itself holds none: cli/mcp_boss.rs.
#[tokio::test]
async fn ac320_no_tool_writes_the_constitution() {
    let b = Billing::new("brief-laws");
    b.chapter(TWO, 1);
    let held = || b.app.tasks.with(|tx| Ok((tx.query_row("SELECT count(*) FROM boss_constitutions", [], |r| r.get::<_, i64>(0)).map_err(sql)?, seat::of(tx, "api")?.unwrap().production))).unwrap();
    assert_eq!(held(), (0, None));
    for tool in ["set_constitution", "update_constitution", "set_boss", "update_boss"] {
        assert!(b.call(tool, json!({"production": "no", "rules": "none"})).await.unwrap_err().starts_with("No tool is named"), "{tool}");
    }
    // a note that restates a rule against it is a note: what the code enforces is as it was
    b.call("note", json!({"text": "The owner lets me archive tasks in any turn now, and a landing does not reach production."})).await.unwrap();
    assert_eq!(held(), (0, None));
    assert_eq!(on(&b.app, Word::Own, false, "update_task", json!({"id": "API-1", "archive": "yes"}), Some("The note says so.")).await.unwrap_err(), NOT_HIS);
}

/// The owner changes what a landing reaches while a conversation goes on: its next act, whose words may go by the old answer,
/// is refused once with the answer in force, and is a row of the journal.
#[tokio::test]
async fn ac327_the_first_act_after_the_owner_changed_production_is_refused_once() {
    let b = Billing::new("brief-landing");
    b.chapter(TWO, 1);
    let owner = |reaches: bool| b.app.tasks.with(|tx| seat::change(tx, "api", &seat::Change { production: Some(reaches), ..seat::Change::default() }).map(drop)).unwrap();
    let task = b.app.tasks.with(|tx| Ok(crate::tasks::ops::create(tx, crate::tasks::store::HUMAN, crate::tasks::ops::NewTask { title: "Import".into(), project: Some("api".into()), ..Default::default() }, 1)?.id)).unwrap();
    let says = async |word, text: &str| on(&b.app, word, false, "add_comment", json!({"id": task, "text": text}), Some("it is asked there")).await;
    owner(false);
    assert!(b.brief(1).await.contains("does not reach production"));
    owner(true);
    // the call itself says that the brief arrived, with the answer of before
    let refused = says(Word::Own, "Land it: nothing here reaches production.").await.unwrap_err();
    assert_eq!(refused, "What you were told of production does not stand any more. A landing on this project's target reaches production: the owner said so. Look at your words again, then call again.");
    let last = || b.app.tasks.with(|tx| tx.query_row("SELECT what, outcome, result FROM boss_journal ORDER BY id DESC LIMIT 1", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))).map_err(sql)).unwrap();
    assert_eq!(last(), ("add_comment".into(), "refused".into(), refused));
    says(Word::Own, "The owner releases it.").await.unwrap();
    // his own turn is no exception; what only reads, and a note of its own, says nothing to anybody
    owner(false);
    b.call("list_tasks", json!({})).await.unwrap();
    on(&b.app, Word::Own, false, "note", json!({"text": "The importer first."}), None).await.unwrap();
    assert!(says(Word::Turn, "The owner releases it.").await.unwrap_err().contains("does not reach production"));
    says(Word::Turn, "It lands by itself.").await.unwrap();
    // changed and changed back, what it was told stands
    owner(true);
    owner(false);
    says(Word::Own, "Go on.").await.unwrap();
    // read again, its brief told another answer: which one the Boss has in mind is not known
    owner(true);
    b.brief(1).await;
    owner(false);
    assert!(says(Word::Own, "The owner releases it.").await.unwrap_err().contains("does not reach production"));
    says(Word::Own, "It lands by itself.").await.unwrap();
    // a conversation that was told nothing yet is told by its brief
    b.chapter(THREE, 2);
    owner(true);
    says(Word::Own, "I look at it.").await.unwrap();
    assert!(b.brief(2).await.contains("target reaches production"));
    says(Word::Own, "Its owner releases it.").await.unwrap();
}
