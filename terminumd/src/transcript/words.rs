// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What an agent said last in one turn, known by the ID its hooks gave it, and how large its conversation stands
//! (`terminum-boss.md` AC-334).

use std::io;

use serde::{Deserialize, Serialize};

use super::ask::SAME_CLOCK_MS;
use super::turns::Conversation;
use super::{Kind, Said};

/// The characters of them given.
const MOST: usize = 2000;

/// The turn asked for, by terminumd's clock (unix ms).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Of {
    pub turn: String,
    /// when its end was heard: its beginning is looked for backwards from there
    pub at: i64,
    /// what it said later does not count
    pub until: Option<i64>,
}

/// What the main agent said last in a turn, redacted, line by line as it said it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Words {
    pub text: String,
    /// nothing of the turn stands after them: before its end is written, what stands last is a tool's
    pub last: bool,
}

impl Conversation<'_> {
    /// The last words of turn `of`; none where the transcript has none of it.
    pub(super) fn words_of(&self, of: &Of) -> io::Result<Option<Words>> {
        let Some(from) = self.find_turn(&of.turn, of.at)? else { return Ok(None) };
        // also where the line that begins the turn after it cannot be read
        let until = of.until.unwrap_or(of.at + SAME_CLOCK_MS);
        let mut words: Option<(String, bool)> = None;
        let read = self.each(&self.main.file, false, "", from, None, |_, said| {
            for one in said {
                match one {
                    Said::Turn(turn) if turn != of.turn => return false,
                    Said::Item(i) if i.at > until || !self.source.sees(i.at) => {}
                    Said::Item(i) if i.kind == Kind::Answer => words = Some((i.text, true)),
                    Said::Item(_) => if let Some((_, last)) = &mut words { *last = false },
                    _ => {}
                }
            }
            true
        })?;
        if !read.whole {
            return Err(io::Error::other("the turn is too long to be read at once"));
        }
        Ok(words.map(|(text, last)| {
            let text = crate::sent::redact(&text);
            Words { text: crate::inputs::text::cut_marked(text.trim(), MOST), last }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{at, budget, calls, prompt, result, says, Lab, NOON, ONE};
    use super::super::turns::{Conversation, Source};
    use super::*;
    use serde_json::json;

    fn words(source: &Source, turn: &str, until: Option<i64>) -> Option<Words> {
        let budget = budget();
        Conversation::open(source, &budget).unwrap().words_of(&Of { turn: turn.into(), at: NOON + 65_000, until: until.map(|s| NOON + s * 1000) }).unwrap()
    }

    #[test]
    fn ac334_a_turn_s_last_words_are_its_own_line_by_line_and_redacted() {
        let lab = Lab::new("turn-words");
        lab.add(&lab.claude(ONE), &[
            prompt(1, "p1", "Fix the importer"), says(5, "Tests are red.", "end_turn"),
            prompt(60, "p2", "Report"), says(61, "I look.", "tool_use"), calls(62, "t1", "Bash", json!({"command": "git log"})), result(63, "p2", "t1", "3 commits", false),
            says(64, "Task: BILL-12\nDone: the importer, API_TOKEN=hunter2\nLeft: docs", "end_turn"),
            says(66, "All steps are marked.", "end_turn"),
            prompt(120, "p3", "And the docs"), says(121, "Written.", "end_turn"),
        ]);
        let source = lab.source("claude", ONE);
        assert_eq!(words(&source, "p2", Some(65)), Some(Words { text: "Task: BILL-12\nDone: the importer, API_TOKEN=[redacted]\nLeft: docs".into(), last: true }), "what it said to the plan's question later is no report");
        assert_eq!(words(&source, "p2", None).unwrap().text, "All steps are marked.");
        assert_eq!(words(&source, "p1", None).unwrap().text, "Tests are red.", "never a later turn's");
        assert_eq!((words(&source, "p9", None), words(&source, "p2", Some(60))), (None, None), "none of it is there yet");
        lab.add(&lab.claude(ONE), &[prompt(200, "p4", "Report"), says(201, &"long ".repeat(900), "end_turn")]);
        let budget = budget();
        let long = Conversation::open(&source, &budget).unwrap().words_of(&Of { turn: "p4".into(), at: NOON + 202_000, until: None }).unwrap().unwrap().text;
        assert_eq!((long.chars().count(), long.ends_with('…')), (MOST, true));
        // its end is not written yet: what stands last is a tool's
        lab.add(&lab.claude(ONE), &[prompt(300, "p5", "Report"), says(301, "I look.", "tool_use"), calls(302, "t2", "Bash", json!({"command": "git log"})), result(303, "p5", "t2", "3 commits", false)]);
        let of = Of { turn: "p5".into(), at: NOON + 304_000, until: None };
        let read = |source: &Source| Conversation::open(source, &budget).unwrap().words_of(&of).unwrap().unwrap();
        assert_eq!(read(&source), Words { text: "I look.".into(), last: false });
        lab.add(&lab.claude(ONE), &[says(304, "Left: docs", "end_turn")]);
        assert_eq!(read(&source), Words { text: "Left: docs".into(), last: true });
    }

    /// The next turn's first line cannot be read: what is said after it is not taken for the report's.
    #[test]
    fn ac334_a_later_turn_whose_beginning_cannot_be_read_gives_no_words_to_it() {
        let lab = Lab::new("turn-torn");
        lab.add(&lab.claude(ONE), &[prompt(60, "p2", "Report"), says(64, "Left: docs", "end_turn")]);
        lab.raw(&lab.claude(ONE), "{\"type\": \"user\", torn\n");
        lab.add(&lab.claude(ONE), &[says(121, "Written.", "end_turn")]);
        assert_eq!(words(&lab.source("claude", ONE), "p2", None), Some(Words { text: "Left: docs".into(), last: true }));
    }

    /// Two clocks nearer than a second and a half are taken for one: what was said before the cut by either counts.
    #[test]
    fn ac334_the_cut_leaves_room_for_another_machine_s_clock() {
        use super::super::ask::{Ask, Request};
        let source = Source { agent: "claude".into(), session: ONE.into(), ..Source::default() };
        let cut = |until| {
            let Ask::Words(_, of) = Request::new(Ask::Words(source.clone(), Of { turn: "p2".into(), at: NOON, until })).received().ask else { panic!() };
            of.until
        };
        assert_eq!((cut(Some(NOON)), cut(None)), (Some(NOON + 1500), None));
    }

    #[test]
    fn ac334_codex_names_its_turns_in_its_log() {
        let lab = Lab::new("codex-words");
        let line = |s: i64, kind: &str, payload: serde_json::Value| json!({"timestamp": at(s), "type": kind, "payload": payload});
        let done = |s: i64, who: &str, kind: &str, text: &str| line(s, "event_msg", json!({"type": "item_completed", "item": {"type": who, "content": [{"type": kind, "text": text}]}}));
        let turn = |s: i64, what: &str, id: &str| line(s, "event_msg", json!({"type": what, "turn_id": id, "root_turn_id": id}));
        lab.add(&lab.codex(ONE), &[
            line(0, "session_meta", json!({"id": ONE, "session_id": ONE, "cwd": "/work"})),
            turn(1, "task_started", "t1"), done(1, "UserMessage", "text", "Fix it"), done(3, "AgentMessage", "Text", "Fixed."), turn(3, "task_complete", "t1"),
            turn(60, "task_started", "t2"), done(60, "UserMessage", "text", "Report"), done(62, "AgentMessage", "Text", "Task: BILL-12\nLeft: docs"), turn(62, "task_complete", "t2"),
        ]);
        let source = lab.source("codex", ONE);
        assert_eq!(words(&source, "t2", None).unwrap().text, "Task: BILL-12\nLeft: docs");
        assert_eq!(words(&source, "t1", None).unwrap().text, "Fixed.");
    }
}
