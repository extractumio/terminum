// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Folds of a pane's history (AC-32): an edit's diff, a long command and a long output of a
//! coding agent's tools, rows of encoded data and nearly equal lines; and what never folds.
//! Ported from iterm-enhancer's test_web_fold.py, case for case.

use super::*;
use serde_json::json;

const B64: &str = "iVBORw0KGgoAAAANSUhEUgAAALgAAABQCAQAAAAALXejAAAAAmJLR0QA/4ePzL8AAAAHdElNRQfqCR0J";

fn rows<S: AsRef<str>>(lines: &[S]) -> Vec<(String, bool)> {
    lines.iter().map(|t| (t.as_ref().to_string(), true)).collect()
}

fn spans(found: &[RowFold]) -> Vec<(usize, usize, String)> {
    found.iter().map(|f| (f.from, f.to, f.label.clone())).collect()
}

fn one(a: usize, b: usize, label: &str) -> Vec<(usize, usize, String)> {
    vec![(a, b, label.to_string())]
}

fn cat(parts: &[&[String]]) -> Vec<String> {
    parts.iter().flat_map(|p| p.iter().cloned()).collect()
}

fn s(texts: &[&str]) -> Vec<String> {
    texts.iter().map(|t| t.to_string()).collect()
}

#[test]
fn an_edit_diff_folds_under_its_line() {
    let diff: Vec<String> = (1..13).map(|k| format!("      {k} {}  line {k}", if k % 2 == 1 { '+' } else { '-' })).collect();
    let r = rows(&cat(&[&s(&["⏺ Update(src/app.ts)", "  ⎿  Updated src/app.ts with 6 additions and 6 removals"]), &diff, &s(&["", "⏺ Done."])]));
    assert_eq!(spans(&folds(&r, true)), one(2, 13, "⋯ 12 lines of diff"));
    let short = rows(&["⏺ Update(a.ts)", "  ⎿  Updated a.ts with 1 addition", "      1 +  x", "      2    y", "", "⏺ ok"]);
    assert_eq!(folds(&short, true), vec![], "a short diff stays");
}

#[test]
fn a_tools_output_with_blank_lines_its_long_command_and_blank_runs_fold() {
    let mut script = s(&["#!/usr/bin/env bash", "# Pure bundle-identity selector.", "set -euo pipefail", "",
        "CANONICAL_BUNDLE_ID=\"app.iqtz.iquantize\"", "", "is_iquantize_bundle_id() {",
        "  local bundle_id=\"$1\"", "}", "", "select_iquantize_bundle_id() {"]);
    script.extend((0..20).map(|k| format!("  step {k}")));
    script.push("}".into());
    let body: Vec<String> = script[1..].iter().map(|t| if t.is_empty() { String::new() } else { format!("     {t}") }).collect();
    let r = rows(&cat(&[
        &s(&["⏺ iPhone 14 Pro is connected.", "",
            "⏺ Bash(cat apps/iquantize/scripts/select-ipad7-bundle-id.sh | head -60; xcrun devicectl device info",
            "      apps --device 3EB72D0B | grep -i iquantize | head)"]),
        &[format!("  ⎿  {}", script[0])], &body,
        &s(&["", "⏺ Bash(S=/private/tmp/claude-501/scratchpad; DEV=3EB72D0B; ok=0; for i in $(seq 1 120); do",
            "      if xcrun devicectl device info apps --device $DEV > $S/iphone-apps.txt 2>&1; then ok=1;",
            "      break; fi; sleep 10; done; if [ $ok = 0 ]; then echo TIMEOUT; exit 3; fi; echo unlocked;",
            "      grep -o -E app.iqtz $S/iphone-apps.txt | sort -u; ./deploy-ipad7.sh > $S/deploy.log 2>&1;",
            "      echo deploy exit=$?)", "", "", "", "", "",
            "  ⎿  exit=1", "     ERROR: The developer disk image could not be mounted.",
            "", "", "", "", "", "", "", "", "", "", "⏺ The iPhone is locked."]),
    ]));
    let found = spans(&folds(&r, true));
    let out = found.iter().find(|f| f.2.contains("of output")).expect("an output fold");
    assert_eq!(r[out.0 - 3].0, "  ⎿  #!/usr/bin/env bash", "its line and the output's first 2 lines stay: a summary");
    assert_eq!(out.1, 3 + 1 + script.len() - 1, "to the output's last line, over its blank lines");
    let at = |t: &str| r.iter().position(|(x, _)| x == t).unwrap();
    let cmd = (at("      break; fi; sleep 10; done; if [ $ok = 0 ]; then echo TIMEOUT; exit 3; fi; echo unlocked;"),
        at("      echo deploy exit=$?)"), "⋯ 3 more lines of the command".to_string());
    assert!(found.contains(&cmd), "{found:?}");
    let blanks: Vec<&str> = found.iter().filter(|f| f.2.ends_with("blank lines")).map(|f| f.2.as_str()).collect();
    assert_eq!(blanks, ["⋯ 5 blank lines", "⋯ 10 blank lines"], "{found:?}");
}

fn enc(texts: &[String]) -> Vec<Value> {
    texts.iter().map(|t| if t.is_empty() { json!({"r": [], "e": true}) } else { json!({"r": [[t, null, null, 0]], "e": true}) }).collect()
}

#[test]
fn an_output_scrolling_in_at_a_blank_line_folds_whole() {
    let words: Vec<&str> = "build test lint pack sign push tag note mail sync copy move link wipe load save scan sort plot read".split(' ').collect();
    let mut script = vec!["#!/bin/sh".to_string()];
    script.extend(words.iter().map(|w| format!("{w} --all")));
    script.push(String::new());
    script.extend(words.iter().map(|w| format!("echo {w} done")));
    let body: Vec<String> = script[1..].iter().map(|t| if t.is_empty() { String::new() } else { format!("     {t}") }).collect();
    let lines = enc(&cat(&[&s(&["⏺ Bash(cat run.sh)"]), &[format!("  ⎿  {}", script[0])], &body, &s(&["", "⏺ Ran."])]));
    let mut h = History::new(100000);
    let cut = 2 + 21; // the history ends on the script's blank line
    h.take(0, lines[..cut].to_vec(), false);
    let first = h.scan(SCAN_EVERY, None, &[]);
    h.take(cut as i64, lines[cut..].to_vec(), false);
    let later: Vec<(i64, i64)> = h.scan(2.0 * SCAN_EVERY, None, &[]).iter().map(|f| (f.n, f.to)).collect();
    assert_eq!((first, later), (vec![], vec![(4, script.len() as i64)]));
}

#[test]
fn blank_rows_fold_only_before_an_agents_next_line() {
    let boxes = rows(&["╭ ask ╮", "", "", "", "╭ ask ╮", "", "", "", "╭ ask ╮", "", "", "", "╭ ask ╮", "", "", "", "╭ ask ╮", "", "", "", "╭ ask ╮", "⏺ Done."]);
    let labels: Vec<String> = folds(&boxes, true).into_iter().map(|f| f.label).collect();
    assert_eq!(labels, ["⋯ 5 more copies of this line"], "the copies, not the blank rows");
    let linux = rows(&["● Bash(ls)", "  ⎿  a", "", "", "", "● Done."]);
    assert_eq!(spans(&folds(&linux, true)), one(2, 4, "⋯ 3 blank lines"), "before Claude Code's dot on Linux too");
    let file = rows(&["$ cat a.py", "import os", "", "", "", "def main():", "    pass", "$ "]);
    assert_eq!(folds(&file, true), vec![], "a file's own blank lines stay");
}

#[test]
fn a_written_file_and_a_long_command_and_output() {
    let body: Vec<String> = (1..10).map(|k| format!("       {k} text")).collect();
    let r = rows(&cat(&[&s(&["⏺ Write(notes.md)", "  ⎿  Wrote 9 lines to notes.md"]), &body, &s(&["", "⏺ Done."])]));
    assert_eq!(spans(&folds(&r, true)), one(2, 10, "⋯ 9 lines of the file"));
    let lines: Vec<String> = (0..10).map(|k| format!("      line {k}")).collect();
    let cmd = rows(&cat(&[&s(&["⏺ Bash(python3 - <<'EOF'"]), &lines, &s(&["      EOF)", "  ⎿  done", ""])]));
    assert_eq!(spans(&folds(&cmd, true)), one(2, 11, "⋯ 10 more lines of the command"));
    let cc: Vec<String> = (0..30).map(|k| format!("     cc file{k}.c -o file{k}.o")).collect();
    let out = rows(&cat(&[&s(&["⏺ Bash(make)", "  ⎿  cc a.c"]), &cc, &s(&["", "⏺ Built."])]));
    assert_eq!(spans(&folds(&out, true)), one(4, 31, "⋯ 28 more lines of output"));
}

/// AC-32: Claude Code blinks a running tool's dot (600 ms "⏺", 600 ms a space): its command
/// folds alike in both phases, so the fold does not come and go; indented text that only looks
/// like a call, with no tool result after it, never folds as a command.
#[test]
fn a_running_tools_command_folds_with_its_dot_blinked_off() {
    let run = |dot: &str| rows(&[format!("{dot} Bash(D=/tmp/x; make build > $D/build.log 2>&1; echo \"rc=$?\"; grep -E \"^(warning|error)\" \\"),
        "      $D/build.log | head -3; tail -2 $D/build.log; make install > $D/install.log".into(),
        "      2>&1; echo \"install rc=$?\"; grep -v \"^$\" $D/install.log | tail".into(),
        "      -3)".into(), "  ⎿  build rc=0".into(), "     (4m 10s · timeout 10m)".into()]);
    let want = one(2, 3, "⋯ 2 more lines of the command");
    assert_eq!(spans(&folds(&run("⏺"), true)), want);
    assert_eq!(spans(&folds(&run("●"), true)), want, "Claude Code's dot on Linux");
    assert_eq!(spans(&folds(&run(" "), true)), want, "the dot blinked off");
    let mut gap = run(" ");
    gap.insert(4, (String::new(), true));
    assert_eq!(spans(&folds(&gap, true)), want, "a blank row before its result");
    let call = rows(&["  printf(a,", "      b,", "      c,", "      d);", "done"]);
    assert_eq!(folds(&call, true), vec![], "no tool result after it: not a command");
}

#[test]
fn rows_tmux_wrapped_are_one_line() {
    let mut r = vec![("⏺ Update(a.ts)".to_string(), true), ("  ⎿  Updated a.ts with 7 additions".to_string(), true)];
    for k in 0..7 {
        r.push((format!("      {k} +  a long line that iTerm wrapped at the"), false));
        r.push(("width of the window".to_string(), true));
    }
    r.extend([(String::new(), true), ("⏺ Done.".to_string(), true)]);
    assert_eq!(spans(&folds(&r, true)), one(2, 15, "⋯ 7 lines of diff"));
}

#[test]
fn blobs_and_nearly_equal_lines() {
    let r = rows(&cat(&[&s(&["  --logo: url('data:image/png;base64,iVBOR"]), &vec![B64.to_string(); 100], &s(&["  ggg==');"])]));
    assert_eq!(spans(&folds(&r, true)), one(1, 100, "⋯ 7.8 KB of base64 · 100 lines"));
    let files: Vec<String> = (0..40).map(|k| format!("  vpatch/src/file{k}.py")).collect();
    for mark in ["⏺", "●", "•"] {
        let listing = rows(&cat(&[&[format!("{mark} The files I changed:")], &files, &s(&["", "⏺ Done."])]));
        assert_eq!(spans(&folds(&listing, true)), one(4, 38, "⋯ 35 similar lines"), "{mark}");
    }
    // a blank line between the mark's line and the list: still the agent's
    let apart = rows(&cat(&[&s(&["⏺ The files I changed:", ""]), &files, &s(&["", "⏺ Done."])]));
    assert_eq!(spans(&folds(&apart, true)), one(5, 39, "⋯ 35 similar lines"));
}

#[test]
fn what_a_shell_printed_is_never_one_of_many() {
    // AC-32: a listing, a log, a file a shell's command printed for its user stays whole
    let files: Vec<String> = (0..40).map(|k| format!("vpatch/src/file{k}.py")).collect();
    let listing = rows(&cat(&[&s(&["$ ls"]), &files, &s(&["$ "])]));
    assert_eq!(folds(&listing, true), vec![], "a listing");
    // a file whose lines stand in, under a prompt: no agent's mark above them
    let items: Vec<String> = (0..40).map(|k| format!("  - name: item{k}")).collect();
    let yaml = rows(&cat(&[&s(&["$ cat a.yaml", "items:"]), &items, &s(&["$ "])]));
    assert_eq!(folds(&yaml, true), vec![], "an indented file");
    // after an agent's message ended: a line from the first column that is not its mark
    let after = rows(&cat(&[&s(&["⏺ Done.", "", "❯ ! ls"]), &items, &s(&["$ "])]));
    assert_eq!(folds(&after, true), vec![], "after an agent's message");
    // lines standing in at the top of a page of the history: whose they are is not known
    let top = rows(&cat(&[&items, &s(&["", "⏺ Done."])]));
    assert_eq!(folds(&top, true), vec![], "the mark is not among the lines");
}

#[test]
fn a_long_base64_line_tmux_wrapped_folds_its_rows_of_data() {
    let mut r = vec![("  --logo: url('data:image/png;base64,iVBOR".to_string(), false)];
    r.extend(vec![(B64.to_string(), false); 120]);
    r.extend([("ggg==');".to_string(), true), ("}".to_string(), true)]);
    assert_eq!(spans(&folds(&r, true)), one(1, 120, "⋯ 9.4 KB of base64 · 120 lines"));
}

/// `n` rows of base64, each its own (equal rows are copies of one line, another rule).
fn data(n: usize) -> Vec<String> {
    (0..n).map(|k| format!("{}{k:04}", &B64[4..])).collect()
}

#[test]
fn a_key_a_certificate_and_a_list_of_hashes_stay_whole() {
    // AC-32: what a shell's `cat` printed is read and copied as it is, under 100 rows of data
    let short = rows(&cat(&[&s(&["$ cat a.pem", "-----BEGIN CERTIFICATE-----"]), &data(5), &s(&["-----END CERTIFICATE-----", "$ "])]));
    assert_eq!(folds(&short, true), vec![], "5 rows of base64");
    // 99 rows: not data yet, and never "similar lines" either (each row's shape is the same)
    let long = rows(&cat(&[&s(&["-----BEGIN CERTIFICATE-----"]), &data(99), &s(&["-----END CERTIFICATE-----", "$ "])]));
    assert_eq!(folds(&long, true), vec![], "99 rows of base64");
    let hashes: Vec<String> = (0..40).map(|k| format!("{k:02x}9f86d081884c7d659a2feaa0c55ad015a3bf4f1b")).collect();
    let log = rows(&cat(&[&s(&["$ git rev-list HEAD"]), &hashes, &s(&["$ "])]));
    assert_eq!(folds(&log, true), vec![], "40 rows of hex");
    // rows of data after a line of one long word (its shape a data row's, were data rows shaped)
    let token = rows(&cat(&[&s(&["0123456789abcdef01234567"]), &data(30), &s(&["$ "])]));
    assert_eq!(folds(&token, true), vec![], "data after a token");
    // one line tmux wrapped over 30 rows is one line of data
    let mut wrapped: Vec<(String, bool)> = data(30).into_iter().map(|t| (t, false)).collect();
    wrapped.extend([("ggg==".to_string(), true), ("$ ".to_string(), true)]);
    assert_eq!(folds(&wrapped, true), vec![], "a wrapped line");
}

#[test]
fn a_line_that_says_something_failed_is_never_one_of_many() {
    let mut log = s(&["⏺ The log says:"]);
    log.extend((0..12).map(|k| format!("  GET /api/item/{k} 200 {k}ms")));
    log.push("  GET /api/item/12 500 error".into());
    log.extend((13..40).map(|k| format!("  GET /api/item/{k} 200 3ms")));
    log.push("$ ".into());
    let found = folds(&rows(&log), true);
    assert!(!found.is_empty() && found.iter().all(|f| !(f.from <= 13 && 13 <= f.to)), "{found:?}");
}

#[test]
fn an_input_box_redrawn_into_the_history_folds_to_one_copy() {
    let rule = format!("{} @critic-rebound ─", "─".repeat(30));
    let r = rows(&[
        "Done.", &rule, &rule, "-", &rule, "", &rule, &rule, &rule, "-", &rule, "What is sound", "",
    ]);
    assert_eq!(spans(&folds(&r, true)), one(2, 10, "⋯ 6 more copies of this line"));
    let few = rows(&["build", "ok", "build", "ok", "build", "done"]);
    assert_eq!(folds(&few, true), vec![], "three copies stay");
}

#[test]
fn what_does_not_fold() {
    let nine: Vec<String> = (0..9).map(|k| format!("      {k} +  x")).collect();
    let unfinished = rows(&cat(&[&s(&["⏺ Update(a.ts)", "  ⎿  Updated a.ts with 9 additions"]), &nine]));
    assert_eq!(folds(&unfinished, true), vec![], "it may go on after the last row");
    let items: Vec<String> = (0..30).map(|k| format!("  - item {k}")).collect();
    let prose = rows(&cat(&[&s(&["⏺ Here is what I changed:"]), &items, &s(&[""])]));
    assert_eq!(folds(&prose, true).len(), 1, "a long list of nearly equal lines folds");
    let talk = rows(&["⏺ First paragraph of the answer.", "  Second line of it.", "", "⏺ Another message.", ""]);
    assert_eq!(folds(&talk, true), vec![]);
    let rule = rows(&cat(&[&vec!["=".repeat(60); 5], &s(&["end"])]));
    assert!(folds(&rule, true).iter().all(|f| !f.label.contains("base64")), "a rule is not data");
}

#[test]
fn text_of_an_encoded_line() {
    assert_eq!(text_of(&json!({"r": [["ab", null, null, 0], [["漢", "", "x"], 3, null, 1]], "e": true})), "ab漢x");
}

#[test]
fn shapes_follow_pythons_patterns() {
    assert_eq!(shape("vpatch/src/file12.py"), "vpatch/p");
    assert_eq!(shape("a/b/c~"), "a/p~");
    assert_eq!(shape("~ /x"), "~ /x");
    assert_eq!(shape("~/x"), "/p");
    assert_eq!(shape(&format!("  {B64} ")), B64, "a row of data is itself");
    assert_eq!(shape("  x\t\t 12  y "), "x 0 y");
    assert_eq!(shape(".../errors.js"), ".../errors.js!.../errors.js");
    assert_eq!(shape("FAILED 3"), "FAILED 0!FAILED 0");
    assert_eq!(shape("x /a//b /c/d/~e/"), "x /p /p/~e/");
    assert_eq!(shape("//"), "//");
    assert_eq!(shape("a~~/b-c/d@e+f.g"), "a/p");
    assert_eq!(shape("ı ſ İ x\u{1c} y"), "ı ſ İ x y");
    let sizes: Vec<String> = [1280, 1075, 3277, 1587, 2816].into_iter().map(size_of).collect();
    assert_eq!(sizes, ["1.2 KB", "1.0 KB", "3.2 KB", "1.5 KB", "2.8 KB"], "rounded as Python rounds");
}

fn diff() -> Vec<String> {
    let mut d = s(&["⏺ Update(src/app.ts)", "  ⎿  Updated src/app.ts with 6 additions and 6 removals"]);
    d.extend((0..12).map(|k| format!("      {k} +  line {k}")));
    d.extend(s(&["", "⏺ Done."]));
    d
}

fn fold(n: i64, to: i64, label: &str) -> Fold {
    Fold { n, to, label: label.to_string() }
}

#[test]
fn a_bulk_load_sends_no_folded_line_and_tells_the_fold() {
    let mut h = History::new(10000);
    let (lines, found) = h.take(100, enc(&diff()), true);
    assert_eq!(found, vec![fold(102, 113, "⋯ 12 lines of diff")]);
    let nulls: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.is_null()).map(|(i, _)| i).collect();
    assert_eq!(nulls, (2..14).collect::<Vec<_>>());
    assert!(h.told(102, 113));
    assert!(h.told(104, 110), "a part of it (its top may have been dropped)");
    assert!(!h.told(100, 113), "nothing outside it");
    let (_, found) = h.take(100, enc(&diff()), true);
    assert_eq!(found, vec![], "a fold is told once");
}

#[test]
fn lines_that_scrolled_off_are_sent_and_folded_by_a_later_look() {
    let mut h = History::new(10000);
    for (k, line) in enc(&diff()).into_iter().enumerate() {
        // one at a time, as the screen scrolls
        let (sent, found) = h.take(500 + k as i64, vec![line.clone()], false);
        assert_eq!((sent, found), (vec![line], vec![]));
    }
    assert!(h.due(SCAN_EVERY));
    assert_eq!(h.scan(SCAN_EVERY, None, &[]), vec![fold(502, 513, "⋯ 12 lines of diff")]);
    assert!(!h.due(SCAN_EVERY + 0.1), "nothing new since");
}

/// The lines `texts` as a page loads them: the newest 1000, then older pages, newest first.
fn in_pages(h: &mut History, texts: &[String]) -> Vec<Value> {
    let listing = enc(texts);
    let mut first = listing.len() - 1000;
    let mut out = h.take(first as i64, listing[first..].to_vec(), true).0;
    while first > 0 {
        let a = first.saturating_sub(1000);
        let mut older = h.take(a as i64, listing[a..first].to_vec(), true).0;
        older.extend(out);
        (out, first) = (older, a);
    }
    out
}

#[test]
fn an_agents_long_list_loaded_in_pages_folds_from_its_mark() {
    let mut texts = s(&["⏺ The files:"]);
    texts.extend((0..4500).map(|k| format!("  vpatch/ws/pkg{k}/lib/file{k}.js")));
    texts.extend(s(&["  vpatch/ws/x/errors.js", "", "⏺ Done."]));
    let mut h = History::new(10000);
    let out = in_pages(&mut h, &texts);
    // the pages loaded before the one with the mark: whose lines they are was not known
    assert!(out[..504].iter().filter(|l| l.is_null()).count() > 490, "the page with the mark folds");
    assert!(out[504..].iter().all(|l| !l.is_null()), "the newer pages stay as they were sent");
    assert!(h.told(10, 1400), "a fold may be asked for");
    assert!(!h.told(0, 1400), "but not lines outside it");
}

#[test]
fn a_shells_long_listing_loaded_in_pages_stays_whole() {
    let mut texts = s(&["$ ls -R"]);
    texts.extend((0..4500).map(|k| format!("vpatch/ws/pkg{k}/lib/file{k}.js")));
    texts.extend(s(&["vpatch/ws/x/errors.js", "$ "]));
    let mut h = History::new(10000);
    assert!(in_pages(&mut h, &texts).iter().all(|l| !l.is_null()));
}

#[test]
fn it_keeps_only_what_the_page_keeps() {
    let mut h = History::new(100);
    h.take(0, enc(&vec!["x".to_string(); 3000]), false);
    assert!(h.known() <= 100 + 1000);
}

/// The stream's unfold check (mirror.py's MirrorTest): only lines of a fold told, a part of one.
#[test]
fn only_a_told_fold_or_a_part_of_it_may_be_unfolded() {
    let mut h = History::new(10000);
    let (lines, found) = h.take(0, enc(&cat(&[&s(&["$ make"]), &diff(), &s(&["$ "])])), true);
    assert_eq!(found, vec![fold(3, 14, "⋯ 12 lines of diff")]);
    assert_eq!(lines.iter().filter(|l| l.is_null()).count(), 12);
    assert!(!h.told(1, 5), "not a fold it was told of");
    assert!(h.told(3, 14) && h.told(6, 14), "the fold, or its part whose top was dropped");
    assert!(!h.told(0, 14), "more than the fold");
}

#[test]
fn codexs_tool_output_folds_to_a_summary_too() {
    let mut lines = vec!["• Ran cargo test".to_string(), "  └ running 403 tests".to_string()];
    lines.extend((0..30).map(|k| format!("    test t{k} ... ok")));
    lines.extend(["".to_string(), "• All 403 pass.".to_string()]);
    let r = rows(&lines);
    let found = spans(&folds(&r, true));
    assert_eq!(found, one(4, 31, "⋯ 28 more lines of output"), "the command, its first output line and 2 more stay");
}

/// AC-32: a tool's long output on the screen folds as it would in the history, but never on a
/// full-screen program's rows, nor around the cursor.
#[test]
fn a_tool_output_on_the_screen_folds_too() {
    let out: Vec<String> = (1..=12).map(|i| format!("     line {i}")).collect();
    let texts = cat(&[&s(&["⏺ Bash(ls -l)", "  ⎿  total 12"]), &out, &s(&["", "⏺ Done.", "> "])]);
    let hard = vec![true; texts.len()];
    let f = on_screen(&texts, &hard, Some(texts.len() - 1), false);
    let first = f.as_array().unwrap().first().cloned().unwrap_or_default();
    assert!(first[0].as_u64() == Some(4) && first[2].as_str().is_some_and(|l| l.starts_with('⋯')), "{f}");
    assert_eq!(on_screen(&texts, &hard, None, true), serde_json::json!([]), "a full-screen program's rows stay");
    assert_eq!(on_screen(&texts, &hard, Some(6), false), serde_json::json!([]), "the cursor's rows stay");
}

/// A tool's output that scrolled off whole, the next tool's ⏺ still on the screen: it folds at
/// once, the screen read after the history; one going on onto the screen waits; with rows
/// missing between the two (a gap) the screen is not read.
#[test]
fn an_output_in_the_history_folds_while_the_next_call_is_on_the_screen() {
    let out: Vec<String> = (0..12).map(|i| format!("     {i}: line")).collect();
    let block = cat(&[&s(&["⏺ Bash(grep -n x a.rs)", "  ⎿  first: line"]), &out, &s(&[""])]);
    let screen = ["⏺ Bash(sed -n 1,9p b.rs)", "  ⎿  next"].map(|t| (t, true));
    let fresh = || { let mut h = History::new(100000); h.take(0, enc(&block), false); h };
    let last = block.len() as i64 - 1;
    let alone = fresh().scan(SCAN_EVERY, None, &[]);
    let gap = fresh().scan(SCAN_EVERY, Some(last + 2), &screen);
    let read = fresh().scan(SCAN_EVERY, Some(last + 1), &screen);
    assert_eq!((alone, gap), (vec![], vec![]), "without the screen it waits for the next ⏺");
    assert_eq!(read, vec![fold(4, 13, "⋯ 10 more lines of output")]);
    // the output goes on onto the screen: no fold yet (never a part of it)
    let mut h = History::new(100000);
    h.take(0, enc(&block[..8]), false);
    let rest: Vec<(&str, bool)> = block[8..].iter().map(|t| (t.as_str(), true)).chain(screen).collect();
    assert_eq!(h.scan(SCAN_EVERY, Some(8), &rest), vec![]);
}
