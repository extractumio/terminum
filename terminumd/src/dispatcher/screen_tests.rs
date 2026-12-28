// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
// Screens as measured on Claude Code 2.1.319 and Codex 0.166 (AS-125), with `capture-pane -e`.
use super::*;

fn rows(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
}
const RULE: &str = "\u{1b}[37m────────────────────────────────────────";

fn claude_box(inner: &str) -> Vec<String> {
    rows(&format!("  Claude Code\n\n{RULE}\n{inner}\n{RULE}\n  ⏵⏵ don't ask on (shift+tab to cycle)"))
}

#[test]
fn as125_claude_empty_is_its_cursor_cell_alone() {
    assert_eq!(read("claude", &claude_box("\u{1b}[39m❯\u{a0}\u{1b}[7m \u{1b}[0m")), Screen::Empty);
}

#[test]
fn as125_claude_its_suggestion_in_dim_is_no_one_s_words() {
    // as measured with no terminal focus: no cursor's cell, every word its own dim run
    let ghost = "\u{1b}[39m❯\u{a0}\u{1b}[2mTry\u{1b}[0m \u{1b}[2m\"how\u{1b}[0m \u{1b}[2mdoes\u{1b}[0m \u{1b}[2m<filepath>\u{1b}[0m \u{1b}[2mwork?\"\u{1b}[0m";
    assert_eq!(read("claude", &claude_box(ghost)), Screen::Empty);
    assert_eq!(read("claude", &claude_box("\u{1b}[39m❯\u{a0}")), Screen::Empty, "nothing at all");
}

#[test]
fn as125_ac153_a_link_on_the_screen_is_text_another_escape_is_not_known() {
    // as measured on Claude Code 2.1.319: a notice's address is an OSC 8 link
    let mut screen = claude_box("\u{1b}[39m❯\u{a0}\u{1b}[7m \u{1b}[0m");
    screen.insert(1, "\u{1b}]8;id=awv1;https://example.com/docs\u{1b}\\https://example.com/docs\u{1b}]8;;\u{1b}\\".into());
    assert_eq!(read("claude", &screen), Screen::Empty);
    screen.insert(1, "\u{1b}]8;;https://example.com\u{7}ended by BEL\u{1b}]8;;\u{7}".into());
    assert_eq!(read("claude", &screen), Screen::Empty, "a link ended by BEL too");
    let open = claude_box("\u{1b}[39m❯\u{a0}\u{1b}]8;;https://example.com a draft after a link never closed");
    assert_eq!(read("claude", &open), Screen::Unknown, "a link never closed hides the rest: not known");
    screen.insert(1, "\u{1b}[2Jcleared".into());
    assert_eq!(read("claude", &screen), Screen::Unknown, "fails closed on anything else");
    let held = claude_box("\u{1b}[39m❯\u{a0}\u{1b}]8;;https://example.com\u{1b}\\see this\u{1b}]8;;\u{1b}\\");
    assert_eq!(read("claude", &held), Screen::Holds("see this".into()), "a link typed in the box is a draft");
}

#[test]
fn as125_claude_a_draft_is_not_empty() {
    assert_eq!(read("claude", &claude_box("\u{1b}[39m❯\u{a0}a draft not sent\u{1b}[7m \u{1b}[0m")), Screen::Holds("a draft not sent".into()));
    assert_eq!(read("claude", &claude_box("\u{1b}[39m❯\u{a0}/")), Screen::Holds("/".into()));
    assert_eq!(read("claude", &claude_box("\u{1b}[39m❯\u{a0}my draft\u{1b}[2m ghost\u{1b}[0m")), Screen::Holds("my draft".into()), "a draft beside a ghost");
}

#[test]
fn as125_a_draft_in_a_colour_of_its_own_is_a_draft() {
    assert_eq!(read("claude", &claude_box("\u{1b}[39m❯\u{a0}\u{1b}[38;2;200;100;2mmy draft\u{1b}[0m")), Screen::Holds("my draft".into()), "a 2 in a colour is no dim");
}

#[test]
fn as125_claude_a_multi_line_draft_is_held() {
    let screen = rows(&format!("{RULE}\n\u{1b}[39m❯\u{a0}pasted line one\n  pasted line two\n{RULE}"));
    assert_eq!(read("claude", &screen), Screen::Holds("pasted line one pasted line two".into()));
}

#[test]
fn as125_claude_its_trust_question_asks_and_never_reads_as_a_box() {
    let trust = rows(" Accessing workspace:\n\n /private/tmp\n\n ❯ No, exit\n   Yes, I trust this folder\n\n Enter to confirm · Esc to cancel");
    assert_eq!(read("claude", &trust), Screen::Asks);
    // as Claude Code 2.1.358 draws it: a rule above, its footer in small letters
    let trust = rows(&format!("{}\n Trust this folder?\n │ /private/tmp\n Files here can run code without asking. Learn more\n\n ❯ No, exit\n   Yes, I trust this folder\n\n enter to confirm · esc to cancel", "─".repeat(100)));
    assert_eq!(read("claude", &trust), Screen::Asks);
    let numbered = rows(" Do you want to proceed?\n ❯ 1. Yes\n   2. No");
    assert_eq!(read("claude", &numbered), Screen::Asks);
}

/// A draft's words are no footer: a pane that holds one is never closed.
#[test]
fn as125_a_draft_that_names_a_key_is_held() {
    let codex = rows("\u{1b}[1m›\u{1b}[0m say enter to confirm, esc to cancel\n\n  ? for shortcuts");
    assert_eq!(read("codex", &codex), Screen::Holds("say enter to confirm, esc to cancel".into()));
    let claude = rows(&format!("{RULE}\n\u{1b}[39m❯\u{a0}say enter to confirm\n{RULE}"));
    assert_eq!(read("claude", &claude), Screen::Holds("say enter to confirm".into()));
}

#[test]
fn as125_codex_empty_is_its_placeholder_in_dim() {
    let screen = rows("\u{1b}[2m╭──────╮\u{1b}[0m\n\n\u{1b}[1m›\u{1b}[0m \u{1b}[2mAsk Codex to do anything\u{1b}[0m\n\n  ? for shortcuts");
    assert_eq!(read("codex", &screen), Screen::Empty);
}

#[test]
fn ac138_interrupt_waits_for_the_foreground_turn_but_not_background_agents() {
    for (kind, mut screen) in [
        ("claude", claude_box("\u{1b}[39m❯\u{a0}\u{1b}[7m \u{1b}[0m")),
        ("codex", rows("\u{1b}[1m›\u{1b}[0m \u{1b}[2mAsk Codex to do anything\u{1b}[0m\n\n ? for shortcuts")),
    ] {
        assert!(interrupt_ready(kind, &screen));
        screen.insert(0, "The status says esc to interrupt".into());
        assert!(interrupt_ready(kind, &screen), "old conversation text is not the current status");
        screen.insert(0, "• The status says esc to interrupt".into());
        assert!(interrupt_ready(kind, &screen), "a Codex transcript bullet is not its working status");
        screen.push("Working (Esc to interrupt)".into());
        assert!(!interrupt_ready(kind, &screen));
        screen.pop();
        screen.push("Working (\u{1b}[2mEsc\u{1b}[0m to".into());
        screen.push("interrupt)".into());
        assert!(!interrupt_ready(kind, &screen));
        screen.pop();
        screen.pop();
        screen.push("2 local agents".into());
        assert!(interrupt_ready(kind, &screen), "the stop instruction asks the agent to stop its background agents");
    }
    assert!(!interrupt_ready("claude", &claude_box("❯ a draft")));
    assert!(!interrupt_ready("codex", &rows("An unknown screen")));
    assert!(!interrupt_ready("codex", &rows("Enter to confirm · Esc to cancel")));
    let mut working = claude_box("❯ ");
    working.insert(2, "✻ Thinking… (12s · esc to interrupt)".into());
    assert!(!interrupt_ready("claude", &working));
    let codex_working = rows("• Working (3s • esc to interrupt)\n\n\u{1b}[1m›\u{1b}[0m \u{1b}[2mAsk Codex to do anything\u{1b}[0m\n\n ? for shortcuts");
    assert!(!interrupt_ready("codex", &codex_working));
}

/// Codex 0.172's box mid-starfield, as `capture-pane -e` gave it with a terminal background known (TERM-1291):
/// one-dot Braille cells in grey at full strength above, inside and below the box, the placeholder in dim.
fn codex_starfield(inner: &str) -> Vec<String> {
    const STAR: &str = "\u{1b}[38;2;108;108;108m\u{2808}\u{1b}[39m";
    rows(&format!("\u{1b}[48;2;57;57;57m      {STAR}\n\u{1b}[1m\u{203a}\u{1b}[0m{STAR}{inner}\u{1b}[0m   {STAR}\n        {STAR}\n\u{1b}[49m  \u{1b}[1m?\u{1b}[0m for shortcuts"))
}

#[test]
fn ac204_codex_starfield_is_no_one_s_words() {
    let empty = codex_starfield("\u{1b}[2m\u{1b}[39mAsk Codex to do anything");
    assert_eq!(read("codex", &empty), Screen::Empty, "its placeholder in dim among stars: the first prompt goes in");
    assert!(interrupt_ready("codex", &empty), "a row of stars above the box is no working status");
    let pasted = codex_starfield("\u{1b}[39mReply with the single word OK.");
    assert_eq!(read("codex", &pasted), Screen::Holds("Reply with the single word OK.".into()), "a draft among stars is the draft alone");
    assert!(shows(&read("codex", &pasted), "Reply with the single word OK. Do nothing else."), "a paste shows while the stars still move");
    assert_eq!(read("codex", &rows("\u{1b}[1m\u{203a}\u{1b}[0m \u{28ff}\u{2803}")), Screen::Holds("\u{28ff}\u{2803}".into()), "Braille of more dots is words");
}

#[test]
fn as125_codex_the_same_words_typed_are_a_draft() {
    let screen = rows("\u{1b}[1m›\u{1b}[0m Ask Codex to do anything\n\n  ? for shortcuts");
    assert_eq!(read("codex", &screen), Screen::Holds("Ask Codex to do anything".into()));
}

#[test]
fn as125_codex_its_update_dialog_asks() {
    let screen = rows("  Update available · 0.166.0 → 0.167.0\n\n› 1. Update now (runs `npm install -g @openai/codex`)\n  2. Skip\n  3. Skip until next version\n\n  enter continue · esc skip");
    assert_eq!(read("codex", &screen), Screen::Asks);
}

#[test]
fn as125_what_it_does_not_know_is_not_empty() {
    assert_eq!(read("claude", &rows("$ ls\nfile")), Screen::Unknown);
    assert_eq!(read("codex", &rows("$ ls\nfile")), Screen::Unknown);
    assert_eq!(read("gemini", &claude_box("❯ ")), Screen::Unknown);
    assert_eq!(read("claude", &rows("\u{1b}]8;;x\u{7}link")), Screen::Unknown, "an escape it does not know");
}

#[test]
fn as125_a_paste_shows_by_its_first_words_or_its_fold() {
    assert!(shows(&Screen::Holds("The human ran task T-12: Fix the retry".into()), "The human ran task T-12: Fix the retry loop\nmore"));
    assert!(shows(&Screen::Holds("[Pasted text #1 +40 lines]".into()), "anything long"));
    assert!(!shows(&Screen::Holds("another draft".into()), "The human ran task"));
    assert!(!shows(&Screen::Empty, "The human ran task"));
    assert!(!shows(&Screen::Asks, "The human ran task"));
}
