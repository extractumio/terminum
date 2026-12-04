// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A result is kept only in its sections (AC-123).

use super::*;

fn call_raw(s: &Store, dir: &Path, w: &Who, args: Value) -> String {
    run(s, dir, w, "finish_task", &args).map(|(t, _)| t).unwrap()
}

#[test]
fn ac123_a_result_is_kept_only_in_its_sections() {
    let (s, dir) = fresh("tt-sections");
    let w = who(Some("api"));
    let id = task(&s, "api", Some(KEY));
    let bare = call_raw(&s, &dir, &w, json!({"id": id, "result": "Outcome: done\nDone: the fix"}));
    assert_eq!(bare, closeout::missing_words(&id, "TODO", &["Checked", "Not done", "Needs a human", "New tasks", "Tasks changed", "Issues and discoveries", "Further recommendations"]));
    let history = s.with(|tx| ops::history(tx, &id)).unwrap();
    let comments: Vec<_> = history.as_array().unwrap().iter().filter(|e| e["kind"] == "comment").map(|e| &e["text"]).collect();
    assert_eq!(comments, ["Outcome: done\nDone: the fix"]);
    assert_eq!(s.with(|tx| ops::get(tx, &id)).unwrap().status, "TODO");
    assert!(s.with(|tx| Ok(crate::dispatcher::runs::card_marks(tx, &[ops::get(tx, &id)?.key.as_str()])?.is_empty())).unwrap());
    let markdown = closeout::SECTIONS.iter().map(|(name, _)| format!("## {name}\nNone")).collect::<Vec<_>>().join("\n");
    assert_eq!(call_raw(&s, &dir, &w, json!({"id": id, "result": markdown})), format!("{id} is DONE, with your result."), "Markdown headings count too");
}

#[test]
fn ac123_work_its_outcome_says_is_not_done_is_no_done() {
    let (s, dir) = fresh("tt-notdone");
    let w = who(Some("api"));
    let id = task(&s, "api", Some(KEY));
    let partly = closed_out("Outcome: Partly done, committed on fix/x");
    assert_eq!(call_raw(&s, &dir, &w, json!({"id": id, "result": partly})), closeout::not_done_words(&id, "TODO"));
    let (status, comments) = s.with(|tx| Ok((ops::get(tx, &id)?.status, ops::history(tx, &id)?.as_array().unwrap().iter().filter(|e| e["kind"] == "comment").count()))).unwrap();
    assert_eq!((status.as_str(), comments), ("TODO", 1), "its words a comment, the task where it was: never DONE");
    let done = closed_out("Outcome: Done, merged");
    assert_eq!(call_raw(&s, &dir, &w, json!({"id": id, "result": done})), format!("{id} is DONE, with your result."));
    let history = s.with(|tx| ops::history(tx, &id)).unwrap();
    let comments: Vec<_> = history.as_array().unwrap().iter().filter(|e| e["kind"] == "comment").collect();
    assert_eq!(comments[0]["text"], partly);
    assert_eq!(comments[1]["text"], closed_out("## Outcome\nDone, merged"));
}

#[test]
fn ac123_a_section_is_a_heading_line_and_a_schedule_has_its_own_form() {
    for (before, after) in [("", ": x"), ("**", ":** x"), ("### ", ""), ("__", "__\nx"), ("- **", ":** x"), ("1. ", ": x"), ("2) ", ""), ("> ", ":"), ("= ", ":")] {
        let r = closeout::SECTIONS.iter().map(|(n, _)| format!("{before}{}{after}", n.to_uppercase())).collect::<Vec<_>>().join("\n");
        let lacks = closeout::missing(&r, &closeout::SECTIONS);
        assert_eq!(lacks.is_empty(), before != "= ", "{r}: {lacks:?}");
    }
    assert_eq!(closeout::missing("Not done: x\nDone by hand\nThe Outcome: y", &closeout::SECTIONS[..3]), ["Outcome", "Done", "Checked"], "a heading starts its line and ends at its name");
    assert!(closeout::missing("Outcome: ok\nSummary: s\nDetails: d\nFor the human: nothing", &closeout::SCHEDULED).is_empty());
}

#[test]
fn ac166_a_result_whose_headings_exceed_the_comment_limit_stays_open() {
    let (s, dir) = fresh("tt-result-size");
    let id = task(&s, "api", Some(KEY));
    let mut result = closed_out("Outcome: Done");
    result.push_str(&"x".repeat(ops::COMMENT_MOST - result.len()));
    let err = run(&s, &dir, &who(Some("api")), "finish_task", &json!({"id": id, "result": result})).unwrap_err();
    assert_eq!(err, "Comment: at most 256 KiB");
    let history = s.with(|tx| ops::history(tx, &id)).unwrap();
    assert!(history.as_array().unwrap().iter().all(|e| e["kind"] != "comment"));
    assert_eq!(s.with(|tx| ops::get(tx, &id)).unwrap().status, "TODO");
}
