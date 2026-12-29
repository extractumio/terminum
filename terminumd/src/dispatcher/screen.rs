// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a coding agent's screen says to the typing gate (`terminum-dispatcher.md` §9, AS-125): read
//! from `capture-pane -e`, as only the colors tell a placeholder from a draft. It fails closed: what
//! it does not know is not empty, so a new version's changed screen delays words and never types.

use crate::screen::sgr::{only_applied, parse_line, Style, FAINT};
use crate::tmux::agentstate::is_rule;

#[derive(Clone, Debug, PartialEq)]
pub enum Screen {
    /// A known input box with nothing in it.
    Empty,
    /// A box with this in it: a draft, or what was pasted.
    Holds(String),
    /// The agent's own question stands where the box was: a folder's trust, an update, a login.
    Asks,
    /// Nothing it knows.
    Unknown,
}

/// A row as text: all of it, and what is at full strength: dim is a placeholder or ghost text, no one's words.
struct Row {
    text: String,
    strong: String,
}

fn row_of(raw: &str) -> Row {
    let (mut text, mut strong, mut style, mut link) = (String::new(), String::new(), Style::default(), None);
    parse_line(raw, &mut style, &mut link, |c, st, _| {
        text.push(c);
        if st.flags & FAINT == 0 {
            strong.push(c);
        }
    });
    Row { text, strong }
}

/// A choice or its footer: what a question that replaces the box shows, in both agents. `small`: also in small letters
/// alone, where no box was found first, whose draft could say them.
fn is_question(rows: &[Row], small: bool) -> bool {
    const SAID: [&str; 5] = ["Enter to confirm", "Esc to cancel", "enter continue", "esc skip", "Press Enter to continue"];
    rows.iter().any(|r| SAID.iter().any(|s| r.text.contains(s) || small && r.text.contains(&s.to_lowercase())))
        || rows.iter().any(|r| {
            let t = r.text.trim_start().trim_start_matches(['\u{276f}', '\u{203a}']).trim_start();
            r.text.trim_start().starts_with(['\u{276f}', '\u{203a}']) && t.starts_with(|c: char| c.is_ascii_digit()) && t.contains(". ")
        })
}

/// Claude Code's box: a rule, `❯ ` and what is typed, a rule; empty holds only its cursor's reverse
/// cell, or a suggestion in dim (with no terminal focus, neither shows its cursor).
fn claude(rows: &[Row]) -> Screen {
    if let Some(bottom) = rows.iter().rposition(|r| is_rule(&r.text))
        && let Some(top) = rows[..bottom].iter().rposition(|r| is_rule(&r.text))
        && rows[top + 1].text.trim_start().starts_with('\u{276f}') {
        let first = rows[top + 1].strong.trim_start().trim_start_matches('\u{276f}');
        let typed: Vec<&str> = std::iter::once(first).chain(rows[top + 2..bottom].iter().map(|r| r.strong.as_str())).map(|r| r.trim_matches(|c: char| c.is_whitespace() || c == '\u{a0}')).filter(|r| !r.is_empty()).collect();
        return if typed.is_empty() { Screen::Empty } else { Screen::Holds(typed.join(" ")) };
    }
    if is_question(rows, true) { Screen::Asks } else { Screen::Unknown }
}

/// Codex's start starfield (Codex 0.172, AS-125) read as blanks: its one-dot Braille cells are no one's words.
fn unstar(r: &Row) -> Row {
    let blank = |s: &str| s.chars().map(|c| if ('\u{2800}'..='\u{28ff}').contains(&c) && (c as u32 & 0xff).count_ones() == 1 { ' ' } else { c }).collect();
    Row { text: blank(&r.text), strong: blank(&r.strong) }
}

/// Codex's composer: `› ` and, empty, its placeholder in dim.
fn codex(rows: &[Row]) -> Screen {
    const PLACEHOLDER: &str = "Ask Codex to do anything";
    if is_question(rows, false) {
        return Screen::Asks;
    }
    let Some(at) = rows.iter().rposition(|r| r.text.trim_start().starts_with('\u{203a}')) else { return Screen::Unknown };
    fn after_mark(s: &str) -> &str {
        s.trim_start().trim_start_matches('\u{203a}').trim()
    }
    let typed = after_mark(&rows[at].text);
    if typed == PLACEHOLDER && after_mark(&rows[at].strong).is_empty() {
        return Screen::Empty;
    }
    let more: Vec<&str> = rows[at + 1..].iter().map(|r| r.text.trim()).take_while(|r| !r.is_empty()).collect();
    if typed.is_empty() && more.is_empty() {
        return Screen::Unknown;
    }
    Screen::Holds(std::iter::once(typed).chain(more).collect::<Vec<_>>().join(" "))
}

/// The screen of `kind`'s agent, as `capture-pane -e -p` gave it.
pub fn read(kind: &str, raw: &[String]) -> Screen {
    if !raw.iter().all(|r| only_applied(r)) {
        return Screen::Unknown;
    }
    let rows: Vec<Row> = raw.iter().map(|r| row_of(r)).collect();
    match kind {
        "claude" => claude(&rows),
        "codex" => codex(&rows.iter().map(unstar).collect::<Vec<_>>()),
        _ => Screen::Unknown,
    }
}

/// Whether the screen says "esc to interrupt" anywhere, as an agent at work does in its status line, whatever
/// that line's first words are (Codex names what it reasons about there); an agent's own text may say it too.
pub fn says_interrupt(raw: &[String]) -> bool {
    let text: Vec<String> = raw.iter().map(|raw| row_of(raw).text).collect();
    text.join(" ").split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase().contains("esc to interrupt")
}

/// Whether `kind`'s screen shows an empty box and no turn at work (no status saying "esc to interrupt").
pub fn interrupt_ready(kind: &str, raw: &[String]) -> bool {
    if read(kind, raw) != Screen::Empty {
        return false;
    }
    let rows: Vec<String> = raw.iter().map(|raw| row_of(raw).text).collect();
    let Some(prompt) = rows.iter().rposition(|row| row.trim_start().starts_with(['❯', '›'])) else { return false };
    let boundary = rows[..prompt].iter().rposition(|row| is_rule(row)).unwrap_or(prompt);
    let end = rows[..boundary].iter().rposition(|row| !row.trim().is_empty()).map_or(0, |index| index + 1);
    let start = rows[..end].iter().rposition(|row| row.trim().is_empty()).map_or(0, |index| index + 1);
    let before = rows[start..end].join(" ");
    let status = before.trim_start().starts_with(|ch: char| matches!(ch, '✢'..='✽' | '⠀'..='⣿' | '*'))
        || before.trim_start().trim_start_matches(['•', '·']).trim_start().starts_with("Working (");
    let text = format!("{} {}", if status { before } else { String::new() }, rows[prompt + 1..].join(" "));
    !text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase().contains("esc to interrupt")
}

/// Whether `screen` shows `text` was pasted: its first words, or the agent's fold of a long paste.
pub fn shows(screen: &Screen, text: &str) -> bool {
    let Screen::Holds(held) = screen else { return false };
    let squeeze = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let first: String = squeeze(text.lines().find(|l| !l.trim().is_empty()).unwrap_or("")).chars().take(20).collect();
    held.contains("[Pasted") || (!first.is_empty() && squeeze(held).contains(&first))
}

#[cfg(test)]
#[path = "screen_tests.rs"]
mod tests;
