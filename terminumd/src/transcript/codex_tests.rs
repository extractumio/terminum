// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum-boss.md AC-330 against Codex's rollouts, and which files are read as a transcript at all.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use serde_json::{json, Value};

use super::place;
use crate::files::{open_judged, Refused};
use super::rows::Which;
use super::tests::{at, budget, prompt, says, Lab, NOON, ONE, TWO};
use super::turns::{Conversation, Since, Source, Turns};
use super::Kind;

/// Made on the lab's own day, as Codex's threads name it.
pub const CHILD: &str = "01a2c1ab-ee00-7000-8000-000000000001";

struct Rollout(Vec<Value>);

impl Rollout {
    fn new(id: &str, more: Value) -> Rollout {
        let mut meta = json!({"id": id, "session_id": id, "cwd": "/work"});
        meta.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        Rollout(Vec::new()).line(0, "session_meta", meta)
    }

    fn line(mut self, s: i64, kind: &str, payload: Value) -> Rollout {
        self.0.push(json!({"timestamp": at(s), "ordinal": self.0.len(), "type": kind, "payload": payload}));
        self
    }

    fn event(self, s: i64, kind: &str, mut payload: Value) -> Rollout {
        payload["type"] = json!(kind);
        self.line(s, "event_msg", payload)
    }

    fn done(self, s: i64, item: Value) -> Rollout {
        self.event(s, "item_completed", json!({"item": item}))
    }

    fn turn(self, s: i64, id: &str, root: &str, text: &str) -> Rollout {
        self.event(s, "task_started", json!({"turn_id": id, "root_turn_id": root})).line(s, "world_state", json!({"text": "task_started ".repeat(50)}))
            .done(s, json!({"type": "UserMessage", "content": [{"type": "text", "text": text}]}))
            .line(s, "response_item", json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": text}]}))
    }

    fn says(self, s: i64, text: &str) -> Rollout {
        self.done(s, json!({"type": "AgentMessage", "content": [{"type": "Text", "text": text}], "phase": "final_answer"}))
    }
}

pub fn session(lab: &Lab) -> Source {
    let r = Rollout::new(ONE, json!({}))
        .turn(1, "t1", "t1", "Fix the importer")
        .line(2, "response_item", json!({"type": "custom_tool_call", "call_id": "k1", "name": "exec", "namespace": "functions", "input": "run(\"make test\")"}))
        .line(3, "response_item", json!({"type": "custom_tool_call_output", "call_id": "k1", "output": "red"}))
        .done(3, json!({"type": "CommandExecution", "command": ["/bin/bash", "-lc", "make test"], "aggregated_output": "1 failed", "exit_code": 2, "status": "failed"}))
        .done(4, json!({"type": "SubAgentActivity", "kind": "started", "agent_thread_id": CHILD, "agent_path": "/root/looker"}))
        .says(9, "Tests are red.")
        .event(9, "task_complete", json!({"turn_id": "t1", "duration_ms": 8000}))
        .event(20, "task_started", json!({"turn_id": "t2", "root_turn_id": "t2"}))
        .line(21, "compacted", json!({"message": "What was done so far"}))
        .event(21, "task_complete", json!({"turn_id": "t2"}))
        .turn(30, "t3", "t3", "Go on")
        .event(33, "turn_aborted", json!({"turn_id": "t3", "reason": "interrupted"}));
    lab.add(&lab.codex(ONE), &r.0);
    let child = Rollout::new(CHILD, json!({"session_id": ONE, "subagent_history_start_ordinal": 5}))
        .turn(1, "t1", "t1", "Fix the importer")
        .event(5, "task_started", json!({"turn_id": "c1", "root_turn_id": "t1"}))
        .line(5, "response_item", json!({"type": "agent_message", "content": [{"type": "input_text", "text": "Look at the importer"}, {"type": "encrypted_content", "encrypted_content": "zzz"}]}))
        .says(8, "It reads twice.");
    lab.add(&lab.codex(CHILD), &child.0);
    lab.source("codex", ONE)
}

/// `more` as CHILD's own lines, none of them copied of its parent's.
fn childs(more: Rollout) -> Vec<Value> {
    more.0.into_iter().map(|mut line| {
        line["ordinal"] = json!(100 + line["ordinal"].as_i64().unwrap());
        line
    }).collect()
}

fn turns(source: &Source) -> Turns {
    let budget = budget();
    Conversation::open(source, &budget).unwrap().turns(&Since::default(), 50, None).unwrap()
}

#[test]
fn ac330_codexs_turns_and_rows_with_its_subagents_own_part_alone() {
    let lab = Lab::new("codex");
    let source = session(&lab);
    let t = turns(&source);
    let of: Vec<_> = t.turns.iter().map(|t| (t.own.as_str(), t.prompt.as_str(), t.words.as_str(), t.calls, t.errors, t.cut)).collect();
    assert_eq!(of, [("t1", "Fix the importer", "Tests are red.", 1, 1, false), ("t2", "", "", 0, 0, false), ("t3", "Go on", "", 0, 0, true)]);
    assert_eq!((t.turns[0].ms, t.turns[0].subagents.values().map(String::as_str).collect::<Vec<_>>()), (Some(8000), vec!["/root/looker"]));

    let budget = budget();
    let c = Conversation::open(&source, &budget).unwrap();
    let r = c.rows(&Which { turn: t.turns[0].byte, ..Which::default() }, 100).unwrap().unwrap();
    let of: Vec<_> = r.rows.iter().map(|r| (r.kind, r.who.as_str(), r.tool.as_str(), r.text.as_str(), r.error)).collect();
    assert_eq!(of, [
        (Kind::Prompt, "", "", "Fix the importer", false),
        (Kind::ToolCall, "", "exec", "run(\"make test\")", false),
        (Kind::ToolResult, "", "exec", "red", false),
        (Kind::ToolResult, "", "command", "make test 1 failed exit code 2", true),
        (Kind::SubagentStart, "/root/looker", "", "Look at the importer", false),
        (Kind::SubagentEnd, "/root/looker", "", "It reads twice.", false),
        (Kind::Answer, "", "", "Tests are red.", false),
    ]);
    for row in &r.rows {
        assert_eq!(super::cut(&c.whole(&row.place, 0, 8000).unwrap().unwrap().text, 200), row.text);
    }
}

#[test]
fn ac330_a_rollout_codex_archived_is_still_read_and_a_strangers_thread_is_no_subagent() {
    let lab = Lab::new("codex-archive");
    let source = session(&lab);
    let archived = lab.dir.join("cx/archived_sessions");
    fs::create_dir_all(&archived).unwrap();
    fs::rename(lab.codex(ONE), archived.join(lab.codex(ONE).file_name().unwrap())).unwrap();
    assert_eq!(turns(&source).turns.len(), 3);

    fs::remove_file(lab.codex(CHILD)).unwrap();
    lab.add(&lab.codex(CHILD), &Rollout::new(CHILD, json!({"session_id": TWO})).turn(5, "t1", "t1", "Another's").0);
    let t = turns(&source);
    assert_eq!((t.turns[0].subagents.len(), t.turns[0].calls), (0, 1));
}

/// What opening conversation ONE at `path` says.
fn opened(lab: &Lab, path: PathBuf) -> Result<(), Refused> {
    place::transcript("claude", &path.display().to_string(), ONE, &lab.named()).map(drop)
}

#[test]
fn ac330_a_transcript_is_a_regular_file_of_its_own_name_in_its_agents_folder_wherever_a_link_leads() {
    let lab = Lab::new("place");
    let good = lab.claude(ONE);
    lab.add(&good, &[prompt(1, "p1", "Go"), says(2, "Done.", "end_turn")]);
    lab.add(&lab.claude(TWO), &[prompt(1, "p1", "Another project's")]);
    assert_eq!(opened(&lab, good.clone()), Ok(()));
    assert_eq!(opened(&lab, lab.dir.join("cfg/projects/-work/../-work").join(good.file_name().unwrap())), Ok(()), "judged where it leads");

    let outside = lab.dir.join("elsewhere");
    lab.add(&outside.join(good.file_name().unwrap()), &[prompt(1, "p1", "Outside")]);
    assert_eq!(opened(&lab, outside.join(good.file_name().unwrap())), Err(Refused::Outside));
    assert_eq!(opened(&lab, lab.dir.join("cfg/projects/-work/../../../elsewhere").join(good.file_name().unwrap())), Err(Refused::Outside));
    assert_eq!(opened(&lab, lab.claude(TWO)), Err(Refused::Outside), "another conversation's");

    // links under a good name: out of the folder, to another conversation's file, to its own
    let link = lab.dir.join("cfg/projects/-link");
    fs::create_dir_all(&link).unwrap();
    let named = link.join(good.file_name().unwrap());
    for (to, want) in [(outside.join(good.file_name().unwrap()), Err(Refused::Outside)), (lab.claude(TWO), Err(Refused::Outside)), (good.clone(), Ok(())), (lab.dir.join("none"), Err(Refused::Gone))] {
        let _ = fs::remove_file(&named);
        symlink(&to, &named).unwrap();
        assert_eq!(opened(&lab, named.clone()), want, "{to:?}");
    }
    // no regular file: a folder, a pipe no one writes to
    fs::remove_file(&named).unwrap();
    fs::create_dir(&named).unwrap();
    assert!(matches!(opened(&lab, named.clone()), Err(Refused::Unread(_))));
    fs::remove_dir(&named).unwrap();
    let c = std::ffi::CString::new(named.display().to_string()).unwrap();
    // SAFETY: a path of this test's own folder
    assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
    assert!(matches!(opened(&lab, named), Err(Refused::Unread(_))));
    // an ID that is none
    for id in ["", "..", "../../elsewhere/x", "11111111-1111-4111-8111-11111111111/"] {
        assert_eq!(place::transcript("claude", &good.display().to_string(), id, &lab.named()).err(), Some(Refused::Outside), "{id}");
    }
}

#[test]
fn ac330_a_subagents_file_is_its_own_conversations_and_no_link_out_of_it() {
    let lab = Lab::new("place-sub");
    lab.add(&lab.claude(ONE), &[prompt(1, "p1", "Go")]);
    lab.add(&lab.claude(TWO), &[prompt(1, "p1", "Another project's")]);
    let main = place::transcript("claude", &lab.claude(ONE).display().to_string(), ONE, &lab.named()).unwrap().real;
    let subs = lab.claude(ONE).with_extension("").join("subagents");
    lab.add(&subs.join("agent-good.jsonl"), &[prompt(1, "p1", "Mine")]);
    lab.add(&subs.join("workflows/wf_1/agent-deep.jsonl"), &[prompt(1, "p1", "Mine too")]);
    symlink(lab.claude(TWO), subs.join("agent-link.jsonl")).unwrap();
    assert_eq!(place::subagents(&main).into_iter().map(|(id, _)| id).collect::<Vec<_>>(), ["deep", "good"]);
    assert!(place::subagents(&main).iter().all(|(_, path)| place::subagent_at(&main, path).is_ok()));
    for path in [subs.join("agent-link.jsonl"), subs.join("agent-none.jsonl"), subs.join("../../x"), lab.claude(TWO)] {
        assert!(place::subagent_at(&main, &path).is_err(), "{path:?}");
    }
    // the whole folder a link to another conversation's: its files lie elsewhere
    let (theirs, mine) = (lab.claude(TWO).with_extension(""), lab.claude(TWO).with_extension("").join("subagents"));
    lab.add(&mine.join("agent-other.jsonl"), &[prompt(1, "p1", "Theirs")]);
    fs::remove_dir_all(lab.claude(ONE).with_extension("")).unwrap();
    symlink(theirs, lab.claude(ONE).with_extension("")).unwrap();
    assert_eq!(place::subagent_at(&main, &subs.join("agent-other.jsonl")).err(), Some(Refused::Outside));
}

#[test]
fn ac331_a_file_replaced_while_it_is_opened_is_judged_by_what_was_opened() {
    let lab = Lab::new("place-race");
    let (a, secret, link) = (lab.dir.join("a.txt"), lab.dir.join(".env"), lab.dir.join("link"));
    fs::write(&a, "fine").unwrap();
    fs::write(&secret, "KEY=1").unwrap();
    symlink(&a, &link).unwrap();
    let mut i = 0;
    // the link leads to the one, then the other, and the secret is saved anew each time, as an editor does
    crate::testutil::meanwhile(|| {
        let next = lab.dir.join("next");
        symlink(if i % 2 == 0 { &secret } else { &a }, &next).unwrap();
        fs::rename(&next, &link).unwrap();
        fs::write(lab.dir.join("env.new"), "KEY=1").unwrap();
        fs::rename(lab.dir.join("env.new"), &secret).unwrap();
        i += 1;
    }, || {
        let (mut read, mut refused) = (0, 0);
        for _ in 0..3000 {
            match open_judged(&link, |real| real.file_name().is_some_and(|n| n == "a.txt")) {
                Ok(mut o) => {
                    let mut text = String::new();
                    std::io::Read::read_to_string(&mut o.file, &mut text).unwrap();
                    assert_eq!(text, "fine");
                    read += 1;
                }
                Err(e) => refused += usize::from(e == Refused::Outside),
            }
        }
        assert!(read > 0 && refused > 0, "{read} read, {refused} refused");
    });
}

#[test]
fn ac330_the_folders_a_pool_agents_command_names() {
    assert_eq!(place::named_in("CLAUDE_CONFIG_DIR=~/two FOO=1 claude --model sonnet"), ["CLAUDE_CONFIG_DIR=~/two"]);
    assert_eq!(place::named_in("env CODEX_HOME=\"/x/y\" codex"), ["CODEX_HOME=/x/y"]);
    assert!(place::named_in("claude --settings a=b CLAUDE_CONFIG_DIR=").is_empty());
    assert_eq!(place::named_in("env 'CLAUDE_CONFIG_DIR=/srv/my dir' claude"), ["CLAUDE_CONFIG_DIR=/srv/my dir"], "the shell's words");
    for prompt in ["claude 'Explain CLAUDE_CONFIG_DIR=/srv/x here'", "claude 'CLAUDE_CONFIG_DIR=/srv/x'", "claude -p 'a;' CLAUDE_CONFIG_DIR=/srv/x"] {
        assert!(place::named_in(prompt).is_empty(), "a program's own words name no folder: {prompt}");
    }
    assert_eq!(place::named_in("cd ~/x && env -u FOO CODEX_HOME=/a CODEX_HOME=/b codex"), ["CODEX_HOME=/b"], "the last one holds");
    let home = crate::config::home();
    let two = fs::canonicalize(&home).unwrap();
    assert!(place::homes("claude", &["CLAUDE_CONFIG_DIR=~/".into(), "CODEX_HOME=/".into()]).contains(&two));
    assert!(!place::homes("claude", &["CODEX_HOME=/".into(), "CLAUDE_CONFIG_DIR=relative".into()]).contains(&PathBuf::from("/")));
    assert_eq!(NOON % 1000, 0);
}

#[test]
fn ac330_a_turn_that_only_began_is_the_next_readings() {
    let lab = Lab::new("codex-bare");
    let path = lab.codex(ONE);
    let r = Rollout::new(ONE, json!({})).turn(1, "t1", "t1", "Fix it").says(9, "Fixed.").event(9, "task_complete", json!({"turn_id": "t1"})).turn(20, "t2", "t2", "And the docs").says(29, "Written.");
    let began = r.0.iter().position(|l| l["payload"]["turn_id"] == "t2").unwrap();
    // read between Codex's word that a turn began and its first item
    lab.add(&path, &r.0[..=began]);
    let source = lab.source("codex", ONE);
    let budget = budget();
    let read = |since: &Since| Conversation::open(&source, &budget).unwrap().turns(since, 50, None).unwrap();
    let first = read(&Since::default());
    assert_eq!(first.turns.iter().map(|t| t.own.as_str()).collect::<Vec<_>>(), ["t1"]);
    lab.add(&path, &r.0[began + 1..]);
    let next = read(&super::tests::after(&first));
    assert_eq!(next.turns.iter().map(|t| (t.own.as_str(), t.prompt.as_str())).collect::<Vec<_>>(), [("t2", "And the docs")]);
    assert_eq!((next.again.len(), super::tests::last_words(&source, &Since::default()).0.as_str()), (0, "Written."));
}

#[test]
fn ac330_what_a_codex_subagent_says_late_is_of_its_turn_however_long_that_was() {
    let lab = Lab::new("codex-late");
    let source = session(&lab);
    let of_child = |s: i64, text: &str| childs(Rollout(Vec::new()).says(s, text));
    // more in the one turn than a look back would find its beginning in
    for i in 0..6 {
        lab.add(&lab.codex(CHILD), &of_child(8, &format!("{i} {}", "word ".repeat(200 << 10))));
    }
    let since = super::tests::after(&turns(&source));
    lab.add(&lab.codex(CHILD), &of_child(40, "One thing more."));
    let budget = budget();
    let t = Conversation::open(&source, &budget).unwrap().turns(&since, 50, None).unwrap();
    assert_eq!(t.again.iter().map(|t| (t.own.as_str(), t.added, t.prompt.as_str(), t.unplaced)).collect::<Vec<_>>(), [("t1", 1, "Fix the importer", false)]);
}

#[test]
fn ac330_a_codex_subagent_is_known_whatever_is_read_of_the_lines_that_name_it() {
    let lab = Lab::new("codex-named");
    let source = session(&lab);
    lab.add(&lab.codex(ONE), &Rollout(Vec::new()).turn(60, "t4", "t4", "Look again").says(61, "I ask.").says(70, "It still reads twice.").event(70, "task_complete", json!({"turn_id": "t4"})).0);
    lab.add(&lab.codex(CHILD), &childs(Rollout(Vec::new()).event(62, "task_started", json!({"turn_id": "c2", "root_turn_id": "t4"})).says(65, "Twice, still.")));
    let budget = budget();
    let c = Conversation::open(&source, &budget).unwrap();
    let all = c.turns(&Since::default(), 50, None).unwrap();
    let last = all.turns.last().unwrap();
    // from a time on, and from a turn on: the line that names it lies before both
    let time = Since { from: super::tests::NOON + 55_000, ..Since::default() };
    let turn = Since { places: [(String::new(), last.byte)].into(), ..Since::default() };
    for since in [time, turn] {
        let t = c.turns(&since, 50, None).unwrap();
        assert_eq!(t.turns.iter().map(|t| (t.own.as_str(), t.subagents.values().map(String::as_str).collect())).collect::<Vec<_>>(), [("t4", vec!["/root/looker"])], "{since:?}");
    }
    let texts = |which: Which| c.rows(&which, 100).unwrap().unwrap().rows.into_iter().map(|r| (r.who, r.text)).collect::<Vec<_>>();
    let rows = c.rows(&Which { turn: last.byte, ..Which::default() }, 100).unwrap().unwrap().rows;
    let of: Vec<_> = rows.iter().map(|r| (r.who.clone(), r.text.clone())).collect();
    assert_eq!(of.iter().map(|(_, text)| text.as_str()).collect::<Vec<_>>(), ["Look again", "I ask.", "Twice, still.", "It still reads twice."]);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(texts(Which { turn: last.byte, after: Some(row.place.clone()), ..Which::default() }), of[i + 1..], "after row {i}");
    }
    assert_eq!(texts(Which { turn: last.byte, agent: Some("/root/looker".into()), ..Which::default() }), [("/root/looker".to_string(), "Twice, still.".to_string())]);
}

#[test]
fn ac330_a_subagent_begun_in_another_projects_time_goes_by_its_id() {
    let lab = Lab::new("codex-foreign");
    let source = session(&lab);
    lab.add(&lab.codex(CHILD), &childs(Rollout(Vec::new()).event(62, "task_started", json!({"turn_id": "c2", "root_turn_id": "t4"})).says(65, "Twice, still.")));
    lab.add(&lab.codex(ONE), &Rollout(Vec::new()).turn(60, "t4", "t4", "Look again").says(70, "Done.").0);
    let begun = super::place::made_at(CHILD).unwrap();
    let names = |from: i64| {
        let t = turns(&Source { spans: vec![(from, i64::MAX)], ..source.clone() });
        t.turns.last().unwrap().subagents.values().cloned().collect::<Vec<_>>()
    };
    assert_eq!((names(begun), names(begun + 1)), (vec!["/root/looker".to_string()], vec![CHILD.to_string()]));
}

#[test]
fn ac330_a_subagent_asked_for_by_name_is_read_whatever_the_others_hold() {
    let lab = Lab::new("codex-one");
    let source = session(&lab);
    let other = CHILD.replace("0001", "0000");
    lab.add(&lab.codex(ONE), &Rollout(Vec::new()).turn(60, "t4", "t4", "Look again").done(61, json!({"type": "SubAgentActivity", "kind": "started", "agent_thread_id": other, "agent_path": "/root/first"})).says(70, "Done.").0);
    lab.add(&lab.codex(&other), &Rollout::new(&other, json!({"session_id": ONE})).event(62, "task_started", json!({"turn_id": "c2", "root_turn_id": "t4"})).says(65, &"word ".repeat(600 << 10)).0);
    let first = turns(&source).turns[0].byte;
    for agent in ["/root/looker", CHILD] {
        let budget = super::lines::Budget::new(1 << 20, std::time::Duration::from_secs(60));
        let r = Conversation::open(&source, &budget).unwrap().rows(&Which { turn: first, agent: Some(agent.into()), ..Which::default() }, 100).unwrap().unwrap();
        assert_eq!((r.rows.len(), r.partial), (2, false), "{agent}");
    }
}

/// A line that tells nothing, over half a megabyte long.
fn pad(s: i64) -> Value {
    json!({"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": format!("{s}").repeat(200 << 10)}]})
}

#[test]
fn ac330_a_turn_whose_first_item_came_late_is_found_from_a_time_between() {
    let lab = Lab::new("codex-slow");
    let source = session(&lab);
    let mut slow = Rollout(Vec::new()).event(100, "task_started", json!({"turn_id": "t5", "root_turn_id": "t5"}));
    for s in 101..111 {
        slow = slow.line(s, "response_item", pad(s));
    }
    let slow = slow.done(130, json!({"type": "UserMessage", "content": [{"type": "text", "text": "After the hooks"}]}));
    lab.add(&lab.codex(ONE), &slow.0);
    let budget = budget();
    let t = Conversation::open(&source, &budget).unwrap().turns(&Since { from: super::tests::NOON + 128_000, ..Since::default() }, 50, None).unwrap();
    assert_eq!(t.turns.iter().map(|t| t.prompt.as_str()).collect::<Vec<_>>(), ["After the hooks"]);
}

#[test]
fn ac330_a_codex_page_of_rows_knows_its_turn_and_tools_however_far_in_it_begins() {
    let lab = Lab::new("codex-far");
    let source = session(&lab);
    let mut far = Rollout(Vec::new()).turn(100, "t4", "t4", "Run it").line(101, "response_item", json!({"type": "function_call", "name": "exec", "call_id": "k1", "arguments": "make"}));
    for s in 102..112 {
        far = far.line(s, "response_item", pad(s));
    }
    far = far.says(120, "It runs.").line(121, "response_item", json!({"type": "function_call_output", "call_id": "k1", "output": "green"})).event(122, "task_complete", json!({"turn_id": "t4"}));
    lab.add(&lab.codex(ONE), &far.0);
    let all = turns(&source).turns;
    let (before, last) = (&all[all.len() - 2], &all[all.len() - 1]);
    let budget = budget();
    let c = Conversation::open(&source, &budget).unwrap();
    let rows = c.rows(&Which { turn: last.byte, ..Which::default() }, 100).unwrap().unwrap().rows;
    let says = rows.iter().find(|r| r.text == "It runs.").unwrap().place.clone();
    let after = |turn: u64| c.rows(&Which { turn, after: Some(says.clone()), ..Which::default() }, 100).unwrap().unwrap().rows.into_iter().map(|r| (r.tool, r.text)).collect::<Vec<_>>();
    assert_eq!(after(last.byte), [("exec".to_string(), "green".to_string())]);
    assert_eq!(after(before.byte), [], "a later turn's rows are not this one's");
}
