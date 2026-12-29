// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum-boss.md AC-330 against transcripts written here, line by line as both agents write them.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use super::lines::Budget;
use super::rows::{Place, Rows, Which};
use super::turns::{Conversation, Since, Source, Turns};
use super::Kind;
use crate::files::Refused;

pub const ONE: &str = "11111111-1111-4111-8111-111111111111";
pub const TWO: &str = "22222222-2222-4222-8222-222222222222";
/// 2026-12-29T12:00:00Z
pub const NOON: i64 = 1_798_545_600_000;

/// An agent's folder of its own, with transcripts in it; gone with it.
pub struct Lab {
    pub dir: PathBuf,
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub fn at(second: i64) -> String {
    format!("2026-12-29T{:02}:{:02}:{:02}.000Z", 12 + second / 3600, second / 60 % 60, second % 60)
}

impl Lab {
    pub fn new(tag: &str) -> Lab {
        let dir = crate::testutil::temp_root().join(format!("transcript-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("cfg/projects/-work")).unwrap();
        fs::create_dir_all(dir.join("cx/sessions/2026/12/29")).unwrap();
        Lab { dir: fs::canonicalize(dir).unwrap() }
    }

    pub fn claude(&self, id: &str) -> PathBuf {
        self.dir.join(format!("cfg/projects/-work/{id}.jsonl"))
    }

    pub fn codex(&self, id: &str) -> PathBuf {
        self.dir.join(format!("cx/sessions/2026/12/29/rollout-2026-12-29T12-00-00-{id}.jsonl"))
    }

    pub fn add(&self, path: &Path, lines: &[Value]) {
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        self.raw(path, &text);
    }

    pub fn raw(&self, path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::OpenOptions::new().create(true).append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
    }

    pub fn source(&self, agent: &str, id: &str) -> Source {
        let path = if agent == "codex" { self.codex(id) } else { self.claude(id) };
        Source { number: 7, agent: agent.into(), session: id.into(), path: path.display().to_string(), spans: vec![(0, i64::MAX)], named: self.named(), ..Source::default() }
    }

    pub fn named(&self) -> Vec<String> {
        vec![format!("CLAUDE_CONFIG_DIR={}/cfg", self.dir.display()), format!("CODEX_HOME={}/cx", self.dir.display())]
    }
}

pub fn budget() -> Budget {
    Budget::new(200 << 20, Duration::from_secs(60))
}

/// The last words of all and when they were said, as get_session asks for them.
pub fn last_words(source: &Source, since: &Since) -> (String, i64) {
    let budget = budget();
    let t = Conversation::open(source, &budget).unwrap().turns(since, 0, None).unwrap();
    (t.words, t.words_at)
}

pub fn turns(source: &Source, since: &Since, running: Option<&str>) -> Turns {
    let budget = budget();
    Conversation::open(source, &budget).unwrap().turns(since, 50, running).unwrap()
}

/// The cursor a reading left.
pub fn after(t: &Turns) -> Since {
    Since { places: t.places.clone(), within: t.within.clone(), turn: t.turn.clone(), again: true, ..Since::default() }
}

pub fn rows(source: &Source, which: &Which) -> Rows {
    let budget = budget();
    Conversation::open(source, &budget).unwrap().rows(which, 100).unwrap().unwrap()
}

// Claude Code's lines

pub fn prompt(s: i64, turn: &str, text: &str) -> Value {
    json!({"parentUuid": null, "isSidechain": false, "promptId": turn, "type": "user", "message": {"role": "user", "content": text}, "uuid": format!("u-{turn}-{s}"), "timestamp": at(s), "origin": {"kind": "human"}, "promptSource": "typed"})
}

pub fn says(s: i64, text: &str, stop: &str) -> Value {
    json!({"isSidechain": false, "type": "assistant", "message": {"role": "assistant", "model": "claude-sonnet-5-6", "content": [{"type": "text", "text": text}], "stop_reason": stop}, "uuid": format!("a-{s}"), "timestamp": at(s)})
}

pub fn calls(s: i64, id: &str, tool: &str, input: Value) -> Value {
    json!({"isSidechain": false, "type": "assistant", "message": {"role": "assistant", "model": "claude-sonnet-5-6", "content": [{"type": "tool_use", "id": id, "name": tool, "input": input}], "stop_reason": "tool_use"}, "uuid": format!("c-{s}"), "timestamp": at(s)})
}

pub fn result(s: i64, turn: &str, id: &str, text: &str, error: bool) -> Value {
    json!({"isSidechain": false, "promptId": turn, "type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": id, "content": text, "is_error": error}]}, "uuid": format!("r-{s}"), "timestamp": at(s)})
}

fn over(s: i64, ms: i64) -> Value {
    json!({"isSidechain": false, "type": "system", "subtype": "turn_duration", "durationMs": ms, "timestamp": at(s), "uuid": format!("d-{s}")})
}

/// The same lines as a subagent's file has them.
pub fn side(mut lines: Vec<Value>) -> Vec<Value> {
    for l in &mut lines {
        l["isSidechain"] = json!(true);
        l["agentId"] = json!("a1b2");
    }
    lines
}

pub fn two_turns(lab: &Lab) -> Source {
    lab.add(&lab.claude(ONE), &[
        json!({"type": "queue-operation", "operation": "enqueue", "timestamp": at(0), "content": "Fix the importer"}),
        prompt(1, "p1", "Fix the importer"),
        says(2, "I look.", "tool_use"),
        calls(3, "t1", "Bash", json!({"command": "make test"})),
        result(4, "p1", "t1", "exit 2", true),
        says(5, "Tests are red.", "end_turn"),
        over(5, 4000),
        json!({"type": "last-prompt", "lastPrompt": "Fix the importer"}),
        prompt(60, "p2", "Try again"),
        says(61, "Green now.", "end_turn"),
        over(61, 1500),
    ]);
    lab.source("claude", ONE)
}

#[test]
fn ac330_claude_codes_turns_say_who_asked_what_and_how_it_ended() {
    let lab = Lab::new("claude-turns");
    let source = two_turns(&lab);
    let t = turns(&source, &Since::default(), None);
    assert_eq!((t.turns.len(), t.given, t.lost, t.partial, t.unread), (2, 2, false, false, 0));
    let first = &t.turns[0];
    assert_eq!((first.own.as_str(), first.prompt.as_str(), first.words.as_str()), ("p1", "Fix the importer", "Tests are red."));
    assert_eq!((first.at, first.last_at, first.ms), (NOON + 1000, NOON + 5000, Some(4000)));
    assert_eq!((first.calls, first.errors, first.items, first.ended, first.cut, first.by_itself), (1, 1, 5, true, false, false));
    assert_eq!(last_words(&source, &Since::default()), ("Green now.".to_string(), NOON + 61_000));
}

#[test]
fn ac330_what_claude_code_writes_for_itself_is_no_prompt_of_a_humans_nor_a_turn() {
    let lab = Lab::new("claude-own");
    let command = |s, text: &str| { let mut p = prompt(s, "", text); p.as_object_mut().unwrap().remove("promptId"); p };
    let mut caveat = command(1, "<local-command-caveat>Caveat: these lines are the program's</local-command-caveat>");
    caveat["isMeta"] = json!(true);
    let mut note = prompt(20, "p3", "<task-notification>\n<task-id>x</task-id>\n</task-notification>");
    (note["origin"], note["promptSource"]) = (json!({"kind": "task-notification"}), json!("system"));
    let mut expansion = prompt(30, "p4", "The skill's long text");
    expansion["isMeta"] = json!(true);
    let mut summary = prompt(40, "p5", "This session continues another: what was done");
    summary["isCompactSummary"] = json!(true);
    lab.add(&lab.claude(ONE), &[
        caveat,
        command(1, "<command-name>/clear</command-name>\n<command-message>clear</command-message>\n<command-args></command-args>"),
        command(1, "<local-command-stdout></local-command-stdout>"),
        prompt(10, "p2", "<bash-input>git status</bash-input>"),
        prompt(10, "p2", "<bash-stdout>clean</bash-stdout><bash-stderr></bash-stderr>"),
        note, says(21, "The agent is done.", "end_turn"),
        prompt(30, "p4", "<command-message>ship</command-message>\n<command-name>/ship</command-name>\n<command-args>it now</command-args>"),
        expansion, says(31, "Shipped.", "end_turn"),
        json!({"type": "system", "subtype": "compact_boundary", "timestamp": at(40), "uuid": "b"}),
        summary,
        prompt(40, "p5", "<command-name>/compact</command-name>"),
        prompt(40, "p5", "<local-command-stdout>Compacted</local-command-stdout>"),
    ]);
    let source = lab.source("claude", ONE);
    let t = turns(&source, &Since::default(), None);
    let of: Vec<_> = t.turns.iter().map(|t| (t.prompt.as_str(), t.by_itself, t.ended)).collect();
    assert_eq!(of, [("!git status", false, true), ("<task-notification> <task-id>x</task-id> </task-notification>", true, true), ("/ship it now", false, true), ("/compact", false, true)], "{of:?}");
    let kinds: Vec<Kind> = rows(&source, &Which { turn: t.turns[3].byte, ..Which::default() }).rows.iter().map(|r| r.kind).collect();
    assert_eq!(kinds, [Kind::Compaction, Kind::Prompt]);
}

#[test]
fn ac330_a_message_typed_while_tools_run_and_an_interrupt_belong_to_the_turn() {
    let lab = Lab::new("claude-steer");
    let mut cut = prompt(6, "p1", "");
    cut["message"]["content"] = json!([{"type": "text", "text": "[Request interrupted by user for tool use]"}]);
    lab.add(&lab.claude(ONE), &[
        prompt(1, "p1", "Build it"),
        calls(2, "t1", "Bash", json!({"command": "make"})),
        result(3, "p1", "t1", "ok", false),
        json!({"isSidechain": false, "type": "attachment", "attachment": {"type": "queued_command", "prompt": "And the docs", "commandMode": "prompt", "origin": {"kind": "human"}}, "uuid": "q", "timestamp": at(3)}),
        calls(5, "t2", "Bash", json!({"command": "make docs"})),
        cut,
    ]);
    let source = lab.source("claude", ONE);
    let t = turns(&source, &Since::default(), None);
    assert_eq!((t.turns.len(), t.turns[0].cut, t.turns[0].prompt.as_str()), (1, true, "Build it"));
    let r = rows(&source, &Which { turn: t.turns[0].byte, kinds: vec![Kind::Prompt], ..Which::default() });
    assert_eq!(r.rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["Build it", "And the docs"]);
}

#[test]
fn ac330_the_cursor_gives_no_turn_twice_and_waits_for_a_running_one_and_a_line_half_written() {
    let lab = Lab::new("cursor");
    let source = two_turns(&lab);
    let first = turns(&source, &Since::default(), None);
    let none = turns(&source, &after(&first), None);
    assert_eq!((none.turns.len(), none.again.len(), &none.places, last_words(&source, &after(&first)).0.as_str()), (0, 0, &first.places, "Green now."));

    // a prompt whose line is only half there, then whole, its turn at work
    let line = prompt(120, "p3", "Now the docs").to_string();
    lab.raw(&lab.claude(ONE), &line[..40]);
    assert_eq!(turns(&source, &after(&first), Some("p3")).turns.len(), 0);
    lab.raw(&lab.claude(ONE), &format!("{}\n", &line[40..]));
    let running = turns(&source, &after(&first), Some("p3"));
    assert_eq!((running.turns.len(), running.turns[0].ended, running.turn.clone().unwrap().1), (1, false, "p2".to_string()));
    // what its lines say of an end is not believed while its hooks say it works: a Stop may be held back
    lab.add(&lab.claude(ONE), &[says(121, "Written.", "end_turn")]);
    let still = turns(&source, &after(&running), Some("p3"));
    assert!(!still.turns[0].ended && still.places == running.places);
    let ended = turns(&source, &after(&still), None);
    assert_eq!((ended.turns.len(), ended.turns[0].ended, ended.turns[0].words.as_str(), ended.turn.clone().unwrap().1), (1, true, "Written.", "p3".to_string()));
    assert_eq!(turns(&source, &after(&ended), None).turns.len(), 0);
}

#[test]
fn ac330_what_is_added_to_a_turn_already_read_gives_it_once_more() {
    let lab = Lab::new("added");
    let source = two_turns(&lab);
    let sub = lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl");
    lab.raw(&sub.with_extension("meta.json"), r#"{"agentType": "Explore", "description": "Look at the importer"}"#);
    lab.add(&sub, &side(vec![prompt(3, "p1", "Look around"), calls(4, "s1", "Read", json!({"file_path": "a.rs"}))]));
    let first = turns(&source, &Since::default(), None);
    assert_eq!((first.turns[0].calls, first.turns[0].subagents.values().next().map(String::as_str)), (2, Some("Look at the importer")));

    lab.add(&sub, &side(vec![result(70, "p1", "s1", "no such file", true), says(71, "It is not there.", "end_turn")]));
    let more = turns(&source, &after(&first), None);
    assert_eq!((more.turns.len(), more.again.len()), (0, 1));
    let turn = &more.again[0];
    assert_eq!((turn.own.as_str(), turn.added, turn.errors, turn.calls, turn.prompt.as_str()), ("p1", 2, 1, 0, "Fix the importer"), "the counts of what was added alone");
    assert_eq!((turn.byte, turn.at, turn.last_at, turn.unplaced), (first.turns[0].byte, NOON + 1000, NOON + 71_000, false));
    let none = turns(&source, &after(&more), None);
    assert_eq!((none.turns.len(), none.again.len()), (0, 0));

    let turn = Which { turn: first.turns[0].byte, ..Which::default() };
    let kinds: Vec<_> = rows(&source, &turn).rows.iter().map(|r| (r.kind, r.who.clone())).filter(|(_, who)| !who.is_empty()).collect();
    let who = "Look at the importer".to_string();
    assert_eq!(kinds, [(Kind::SubagentStart, who.clone()), (Kind::ToolCall, who.clone()), (Kind::ToolResult, who.clone()), (Kind::SubagentEnd, who.clone())]);
    assert_eq!(rows(&source, &Which { agent: Some(who), ..turn.clone() }).rows.len(), 4);
    assert!(rows(&source, &Which { agent: Some("main".into()), ..turn }).rows.iter().all(|r| r.who.is_empty()));
}

#[test]
fn ac330_a_page_takes_the_cursor_past_its_own_turns_alone_their_subagents_lines_with_them() {
    let lab = Lab::new("pages");
    let path = lab.claude(ONE);
    let sub = path.with_extension("").join("subagents/agent-a1b2.jsonl");
    for i in 0..5 {
        let id = format!("p{i}");
        lab.add(&path, &[prompt(i * 10, &id, "Go"), says(i * 10 + 5, "Done", "end_turn")]);
        lab.add(&sub, &side(vec![prompt(i * 10 + 1, &id, "Look"), calls(i * 10 + 2, "s", "Read", json!({}))]));
    }
    let source = lab.source("claude", ONE);
    let budget = budget();
    let page = |since: &Since| Conversation::open(&source, &budget).unwrap().turns(since, 2, None).unwrap();
    let (mut since, mut seen) = (Since::default(), Vec::new());
    for left in [5, 3, 1, 0] {
        let t = page(&since);
        assert_eq!((t.turns.len(), t.again.len()), (left, 0));
        seen.extend(t.turns[..t.given].iter().map(|t| (t.own.clone(), t.calls)));
        since = after(&t);
    }
    assert_eq!(seen, (0..5).map(|i| (format!("p{i}"), 1)).collect::<Vec<_>>());
}

#[test]
fn ac330_a_transcript_written_anew_is_read_from_its_oldest_turn_and_says_so() {
    let lab = Lab::new("lost");
    let source = two_turns(&lab);
    let sub = lab.claude(ONE).with_extension("").join("subagents/agent-a1b2.jsonl");
    lab.add(&sub, &side(vec![prompt(3, "p1", "Look")]));
    let read = after(&turns(&source, &Since::default(), None));
    fs::write(lab.claude(ONE), "").unwrap();
    lab.add(&lab.claude(ONE), &[prompt(500, "p9", "Anew"), says(501, "Yes.", "end_turn")]);
    lab.add(&sub, &side(vec![result(4, "p1", "s1", "late", false)]));
    let t = turns(&source, &read, None);
    assert_eq!((t.lost, t.turns.len(), t.turns[0].own.as_str(), t.again.len()), (true, 1, "p9", 0), "nothing is said of turns it holds no more");
    fs::remove_file(lab.claude(ONE)).unwrap();
    assert_eq!(Conversation::open(&source, &budget()).err(), Some(Refused::Gone));
}

#[test]
fn ac330_a_session_that_moved_shows_its_time_in_the_project_alone() {
    let lab = Lab::new("moved");
    let source = Source { spans: vec![(NOON + 30_000, NOON + 90_000)], ..two_turns(&lab) };
    lab.add(&lab.claude(ONE), &[prompt(100, "p3", "Elsewhere again"), says(101, "Done.", "end_turn")]);
    let t = turns(&source, &Since::default(), None);
    assert_eq!(t.turns.iter().map(|t| t.own.as_str()).collect::<Vec<_>>(), ["p2"]);
    let budget = budget();
    let c = Conversation::open(&source, &budget).unwrap();
    assert!(c.rows(&Which::default(), 100).unwrap().is_none(), "a turn of before, by its place");
    let whole = turns(&Source { spans: vec![(0, i64::MAX)], ..source.clone() }, &Since::default(), None);
    for (t, seen) in whole.turns.iter().zip([false, true, false]) {
        let place = Place { byte: t.byte, ..Place::default() };
        assert_eq!(c.whole(&place, 0, 100).unwrap().is_some(), seen, "{}", t.own);
    }
}

#[test]
fn ac330_broken_and_over_long_lines_are_passed_over_and_counted() {
    let lab = Lab::new("long");
    let path = lab.claude(ONE);
    lab.add(&path, &[prompt(1, "p1", "Go")]);
    lab.raw(&path, "{\"type\":\"user\",broken\n\n");
    lab.raw(&path, &format!("{}\n", calls(2, "t", "Write", json!({"content": "x".repeat(super::lines::LINE_MOST)}))));
    lab.add(&path, &[calls(3, "u", "Write", json!({"content": "y".repeat(3 << 20)})), says(4, "Done.", "end_turn")]);
    let source = lab.source("claude", ONE);
    let t = turns(&source, &Since::default(), None);
    assert_eq!((t.turns.len(), t.unread, t.turns[0].calls, t.turns[0].words.as_str()), (1, 2, 1, "Done."));
    let r = rows(&source, &Which { turn: 0, kinds: vec![Kind::ToolCall], ..Which::default() });
    assert_eq!((r.rows.len(), r.rows[0].size > 3 << 20, r.rows[0].text.chars().count()), (1, true, 201));
}

#[test]
fn ac330_a_reading_past_its_budget_says_so_and_goes_on_from_there() {
    let lab = Lab::new("budget");
    let path = lab.claude(ONE);
    for i in 0..40 {
        lab.add(&path, &[prompt(i * 10, &format!("p{i}"), "Go"), says(i * 10 + 5, &"word ".repeat(200), "end_turn")]);
    }
    let source = lab.source("claude", ONE);
    let (mut since, mut seen, mut calls) = (Since::default(), Vec::new(), 0);
    loop {
        let small = Budget::new(8000, Duration::from_secs(60));
        let t = Conversation::open(&source, &small).unwrap().turns(&since, 50, None).unwrap();
        seen.extend(t.turns.iter().take(t.given).filter(|t| t.ended).map(|t| t.own.clone()));
        since = after(&t);
        calls += 1;
        if !t.partial || calls > 60 { break }
    }
    assert!(calls > 3, "{calls}");
    assert_eq!(seen, (0..40).map(|i| format!("p{i}")).collect::<Vec<_>>());
}

#[test]
fn ac330_an_item_is_redacted_whole_before_it_is_cut_and_its_id_goes_there_and_back() {
    let lab = Lab::new("item");
    let secret = ["ghp", "0123456789abcdef0123456789"].join("_");
    let long = format!("{} {secret} end", "x".repeat(190));
    lab.add(&lab.claude(ONE), &[
        prompt(1, "p1", &long),
        calls(2, "t1", "mcp__db__open", json!({"env": {"DB_PASSWORD": "hunter2 and more"}, "note": "a \"b\" c"})),
        result(3, "p1", "t1", &"line\n".repeat(4000), false),
    ]);
    let source = lab.source("claude", ONE);
    let r = rows(&source, &Which::default());
    assert!(r.rows.iter().all(|r| !r.text.contains("ghp") && !r.text.contains("hunter2")), "{r:?}");
    assert_eq!((r.rows[1].tool.as_str(), r.rows[2].tool.as_str(), r.rows[2].size), ("mcp__db__open", "mcp__db__open", 20_000));
    let id = r.rows[1].place.id(7);
    let (number, place) = Place::of_id(&id).unwrap();
    assert_eq!((number, &place), (7, &r.rows[1].place));
    let budget = budget();
    let c = Conversation::open(&source, &budget).unwrap();
    let whole = c.whole(&place, 0, 8000).unwrap().unwrap();
    assert_eq!(serde_json::from_str::<Value>(&whole.text).unwrap(), json!({"env": {"DB_PASSWORD": "[redacted]"}, "note": "a \"b\" c"}));
    let page = c.whole(&r.rows[2].place, 16_000, 8000).unwrap().unwrap();
    assert_eq!((page.size, page.text.chars().count()), (20_000, 4000));
    // a place inside a line, past the end, or of a subagent there is not
    for place in [Place { byte: place.byte + 1, ..place.clone() }, Place { byte: 1 << 40, ..Place::default() }, Place { n: 3, ..place.clone() }] {
        assert!(c.whole(&place, 0, 10).unwrap().is_none(), "{place:?}");
    }
    assert!(c.whole(&Place { sub: "zz".into(), ..Place::default() }, 0, 10).is_err());
    for odd in ["", "7@1", "c7", "c7@", "c7@-1", "c7@1.x", "c7/../x@1", "c7/a b@1", "cx@1", "c7@99999999999999999999999"] {
        assert!(Place::of_id(odd).is_none(), "{odd}");
    }
}

#[test]
fn ac330_times_and_excerpts() {
    let ms = |s: &str| super::millis(&json!(s));
    assert_eq!([ms("1970-01-01T00:00:01Z"), ms("2026-12-29T12:00:00.5Z"), ms("2024-02-29T23:59:59.123456Z"), ms("2026-12-29T14:00:00+02:00")], [1000, NOON + 500, 1_709_251_199_123, NOON]);
    for odd in ["", "2026-12-29", "2026-13-29T12:00:00Z", "2026-12-29 12:00:00Z", "ééééééééééééééééééééZ"] {
        assert_eq!(ms(odd), 0, "{odd}");
    }
    assert_eq!(super::cut("  one\n two  three ", 100), "one two three");
    assert_eq!(super::cut("one two", 5), "one t…");
    assert_eq!(super::cut("ééééé", 3), "ééé…");
}
