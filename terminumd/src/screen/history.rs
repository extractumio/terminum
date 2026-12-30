// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Absolute row numbers of a shown pane's history (AC-02, AS-04, AS-09, OQ-05). The page
//! numbers every row; tmux only says how many rows are above the screen (`history_size`).
//! While that grows, the screen's top is the count; once tmux drops the oldest rows at its
//! limit, a scroll is found by looking for the last frame's rows shifted up; a shrink (a
//! cleared scrollback) or a new width (tmux re-wrapped the history) starts the page anew.

/// What a frame means for the page's history.
#[derive(Debug, PartialEq)]
pub enum Step {
    /// send the history anew ("hist" reset) and a full screen
    Reset,
    /// rows `from..to` (absolute) scrolled off the screen: send them ("hist" append)
    Append { from: i64, to: i64 },
    /// nothing scrolled
    Same,
}

#[derive(Default)]
pub struct Numbering {
    /// absolute number of the screen's first row; None before the first frame
    top: Option<i64>,
    /// tmux's history_size at the last frame
    history: i64,
    width: usize,
    /// hashes of the last frame's rows (plain text), to find a scroll at tmux's limit
    rows: Vec<u64>,
}

/// Rows are matched by their text; a shift needs this many equal rows that are not blank.
const MIN_MATCH: usize = 2;
/// The screen's top rows that confirm one of tmux's counts at its limit.
const TOP_ROWS: usize = 6;

impl Numbering {
    pub fn top(&self) -> Option<i64> {
        self.top
    }

    /// tmux's history_size at the last frame: what the screen's top was counted from.
    pub fn history(&self) -> i64 {
        self.history
    }

    /// The last frame's screen rows (`hash` of their text), the first at `top`: where rows
    /// moved to is found by them when tmux's count cannot say (at its limit).
    pub fn screen(&self) -> &[u64] {
        &self.rows
    }

    /// The oldest row a page may load: what tmux still has, and at most `keep` rows back.
    pub fn oldest(&self, keep: i64) -> i64 {
        let top = self.top.unwrap_or(0);
        (top - self.history).max(top - keep)
    }

    /// Whether tmux has rows older than the page may load.
    pub fn truncated(&self, keep: i64) -> bool {
        self.oldest(keep) > self.top.unwrap_or(0) - self.history
    }

    /// Starts anew (a pane switch, a lost client): the next frame is a reset.
    pub fn forget(&mut self) {
        *self = Numbering::default();
    }

    /// The step for a frame with `history` rows above the screen, `width` columns and these
    /// screen rows (their plain text); `alt`: a full-screen program (its screen scrolls
    /// nothing into the history); `limit`: tmux's history-limit. At its limit tmux drops the
    /// oldest tenth at once, so the count falls by limit/10 while rows still scroll off.
    pub fn step(&mut self, history: i64, width: usize, rows: &[String], alt: bool, limit: i64) -> Step {
        let hashes: Vec<u64> = rows.iter().map(|r| hash(r)).collect();
        let step = match self.top {
            None => Step::Reset,
            Some(_) if width != self.width => Step::Reset,
            // a pane made taller takes as many rows back from the history at most: near the limit that count would pass for a trim
            Some(_) if (1..=rows.len() as i64 - self.rows.len() as i64).contains(&(self.history - history)) => Step::Reset,
            Some(top) => {
                let grown = history - self.history;
                let trim = (limit / 10).max(1);
                // After a trim tmux adds at least one row. Even a small increase
                // in this range can mean that a whole tenth also scrolled off.
                if !alt && limit > 0 && self.history <= limit && history > limit - trim && history <= limit {
                    let least = if grown < 0 { grown + trim } else { grown };
                    let confirmed = (least..rows.len() as i64).step_by(trim as usize).find(|&k| {
                        shift_is(&self.rows, &hashes, rows, k as usize)
                    });
                    // A redraw can erase the entire overlap. Skipping to the first
                    // count beyond the screen would duplicate a whole trimmed tenth.
                    match confirmed {
                        Some(0) => Step::Same,
                        Some(k) => Step::Append { from: top, to: top + k },
                        None if least == 0 => Step::Same,
                        None if least as usize >= rows.len() => Step::Append { from: top, to: top + least },
                        None => Step::Reset,
                    }
                } else if grown > 0 {
                    Step::Append { from: top, to: top + grown }
                } else if grown < 0 {
                    Step::Reset
                } else {
                    Step::Same
                }
            }
        };
        // the rows tmux dropped at its limit stay counted: top = dropped + history
        let dropped = self.top.map_or(0, |t| t - self.history);
        self.top = Some(match step {
            Step::Append { to, .. } => to,
            _ => dropped + history.max(0),
        });
        self.history = history;
        self.width = width;
        self.rows = hashes;
        step
    }
}

/// Whether the old rows from `k` on are the new rows from 0 on, judged by the top half of them
/// (`TOP_ROWS` at most) with enough non-blank ones: one of tmux's few counts is only confirmed, and the screen's
/// bottom is a coding agent's to redraw (its spinner, its input) while rows scroll off.
fn shift_is(old: &[u64], new: &[u64], text: &[String], k: usize) -> bool {
    let n = old.len().min(new.len());
    let m = n.saturating_sub(k).div_ceil(2).min(TOP_ROWS);
    // Blank rows cannot prove movement. They can still show that nothing changed.
    k < n && old[k..k + m] == new[..m]
        && (k == 0 || text[..m].iter().filter(|s| !s.trim().is_empty()).count() >= MIN_MATCH.min(m))
}

/// A row's plain text as the numbering knows it (its end's spaces aside).
pub fn hash(s: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    s.trim_end().hash(&mut h);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn growing_history_appends_the_rows_that_scrolled_off() {
        let mut n = Numbering::default();
        assert_eq!(n.step(100, 80, &rows(&["a", "b", "c"]), false, 0), Step::Reset);
        assert_eq!(n.top(), Some(100));
        assert_eq!(n.step(102, 80, &rows(&["c", "d", "e"]), false, 0), Step::Append { from: 100, to: 102 });
        assert_eq!(n.top(), Some(102));
        assert_eq!(n.step(102, 80, &rows(&["c", "d", "f"]), false, 0), Step::Same, "a row redrawn in place");
    }

    #[test]
    fn a_cleared_scrollback_or_a_new_width_starts_anew() {
        let mut n = Numbering::default();
        n.step(500, 80, &rows(&["a"]), false, 0);
        assert_eq!(n.step(0, 80, &rows(&["$"]), false, 0), Step::Reset, "clear-history");
        assert_eq!(n.top(), Some(0), "a cleared scrollback reuses the numbers (AC-32)");
        n.step(10, 80, &rows(&["x"]), false, 0);
        assert_eq!(n.step(12, 60, &rows(&["x"]), false, 0), Step::Reset, "a resize re-wraps the history (AS-09)");
    }

    #[test]
    fn at_the_limit_a_scroll_is_found_by_the_rows() {
        let mut n = Numbering::default();
        n.step(2000, 80, &rows(&["l1", "l2", "l3", "l4"]), false, 2000);
        assert_eq!(n.step(1802, 80, &rows(&["l3", "l4", "l5", "l6"]), false, 2000), Step::Append { from: 2000, to: 2002 });
        assert_eq!(n.step(1802, 80, &rows(&["l3", "l4", "l5", "l7"]), false, 2000), Step::Same, "redrawn in place");
        assert_eq!(n.step(1802, 80, &rows(&["x", "y", "z", "w"]), false, 2000), Step::Same, "a redraw: no guess, no reset");
        assert_eq!(n.oldest(10_000), 2002 - 1802);
        assert_eq!(n.oldest(1000), 2002 - 1000);
        assert!(n.truncated(1000) && !n.truncated(10_000));
    }

    #[test]
    fn a_trimmed_tenth_at_the_limit_is_a_scroll_not_a_reset() {
        let mut n = Numbering::default();
        n.step(1999, 80, &rows(&["a", "b"]), false, 2000);
        assert_eq!(n.step(2000, 80, &rows(&["b", "c"]), false, 2000), Step::Append { from: 1999, to: 2000 });
        // two more rows scroll off: tmux drops 200 before the first, so 2000 - 200 + 2
        assert_eq!(n.step(1802, 80, &rows(&["d", "e"]), false, 2000), Step::Append { from: 2000, to: 2002 });
        assert_eq!(n.top(), Some(2002));
        assert_eq!(n.step(1803, 80, &rows(&["e", "f"]), false, 2000), Step::Append { from: 2002, to: 2003 });
        assert_eq!(n.step(0, 80, &rows(&["$"]), false, 2000), Step::Reset, "a cleared scrollback still resets");
        // 24 rows scroll off a history at 81 of 100: tmux drops 10 once, ending at 95; the
        // screen (6 rows) cannot show it, so the candidate past the screen is taken (14 or 24:
        // the first such is 14 here, the screen's rows decide when they can)
        let mut n = Numbering::default();
        n.step(81, 80, &rows(&["a", "b", "c", "d", "e", "f"]), false, 100);
        assert!(matches!(n.step(95, 80, &rows(&["u", "v", "w", "x", "y", "z"]), false, 100), Step::Append { from: 81, .. }));
        let mut n = Numbering::default();
        n.step(99, 80, &rows(&["l1", "l2", "l3", "l4", "l5", "l6"]), false, 100);
        assert_eq!(n.step(93, 80, &rows(&["l5", "l6", "l7", "l8", "l9", "l10"]), false, 100), Step::Append { from: 99, to: 103 }, "4 rows: 99, 100, trim to 90, 91, 92, 93");
    }

    #[test]
    fn at_the_limit_a_scroll_under_a_redrawn_bottom_is_its_rows() {
        // a coding agent: two rows scroll off while its spinner below redraws; tmux drops a
        // tenth on the way, so 2 or 202 rows lead to 1801: the screen's top rows say 2
        let mut n = Numbering::default();
        n.step(1999, 80, &rows(&["a", "b", "c", "d", "e", "f", "g", "spin 1s"]), false, 2000);
        assert_eq!(n.step(1801, 80, &rows(&["c", "d", "e", "f", "g", "h", "i", "spin 2s"]), false, 2000), Step::Append { from: 1999, to: 2001 });
    }

    #[test]
    fn ac02_only_the_redrawn_spinner_overlaps_a_trim() {
        let mut n = Numbering::default();
        let mut before: Vec<_> = (962..1011).map(|i| format!("row {i}")).collect();
        before.push("spin 1010".into());
        let after: Vec<_> = (1011..1061).map(|i| format!("row {i}")).collect();
        n.step(961, 80, &before, false, 1000);
        assert_eq!(n.step(910, 80, &after, false, 1000), Step::Reset, "49 or 149: no matching row");
        assert_eq!(n.top(), Some(910));
        assert_eq!(n.step(911, 80, &after[1..], false, 1000), Step::Append { from: 910, to: 911 });
    }

    #[test]
    fn ac02_a_taller_pane_near_the_limit_takes_rows_back_not_a_trim() {
        let shown = |from: usize, to: usize| (from..to).map(|i| format!("row {i}")).collect::<Vec<_>>();
        let mut n = Numbering::default();
        n.step(943, 80, &shown(943, 991), false, 1000);
        assert_eq!(n.step(941, 80, &shown(941, 991), false, 1000), Step::Reset, "2 rows back, not 98 scrolled off");
        assert_eq!(n.top(), Some(941));
        assert_eq!(n.step(943, 80, &shown(943, 991), false, 1000), Step::Append { from: 941, to: 943 }, "shorter again");
        // taller while more rows were printed than came back: they scrolled off as ever
        assert_eq!(n.step(946, 80, &shown(946, 996), false, 1000), Step::Append { from: 943, to: 946 });
        // taller as a trim comes: 2 rows back, 4 printed, a tenth dropped; the rows say 2 scrolled off
        let mut n = Numbering::default();
        n.step(1000, 80, &shown(1000, 1048), false, 1000);
        assert_eq!(n.step(902, 80, &shown(1002, 1052), false, 1000), Step::Append { from: 1000, to: 1002 });
        assert_eq!(n.top(), Some(1002), "numbered on, its folds kept");
    }

    #[test]
    fn ac02_a_trim_can_leave_a_higher_count() {
        let mut n = Numbering::default();
        n.step(961, 80, &rows(&["a", "b", "c"]), false, 1000);
        assert_eq!(n.step(962, 80, &rows(&["b", "c", "d"]), false, 1000), Step::Append { from: 961, to: 962 });
        assert_eq!(n.step(963, 80, &rows(&["x", "y", "z"]), false, 1000), Step::Reset, "one row or 101");
        assert_eq!(n.step(900, 80, &rows(&["a", "b", "c"]), false, 1000), Step::Reset, "a trim leaves at least 901");
    }

    #[test]
    fn ac02_an_unchanged_count_needs_evidence_for_a_scroll() {
        let mut n = Numbering::default();
        let before = rows(&["a", "b", "c", "d", "e", "f"]);
        let after = rows(&["b", "c", "d", "e", "f", "g"]);
        n.step(1000, 80, &before, false, 1000);
        assert_eq!(n.step(1000, 80, &after, false, 1000), Step::Same);
        n.forget();
        let repeated = rows(&["yes", "yes", "yes", "yes", "yes", "yes"]);
        n.step(19, 80, &repeated, false, 20);
        assert_eq!(n.step(19, 80, &repeated, false, 20), Step::Same, "a repeated screen also matches a shift of two");
        n.forget();
        let sparse = rows(&["a", "", "", "", "a"]);
        n.step(39, 80, &sparse, false, 40);
        assert_eq!(n.step(39, 80, &sparse, false, 40), Step::Same, "a sparse screen also matches a shift of four");
        n.forget();
        n.step(20, 80, &before, false, 20);
        let shifted = rows(&["c", "d", "e", "f", "g", "h"]);
        assert_eq!(n.step(20, 80, &shifted, false, 20), Step::Append { from: 20, to: 22 });
    }

    #[test]
    fn a_full_screen_program_scrolls_nothing_into_the_history() {
        let mut n = Numbering::default();
        n.step(50, 80, &rows(&["a", "b", "c"]), true, 2000);
        assert_eq!(n.step(50, 80, &rows(&["b", "c", "d"]), true, 2000), Step::Same);
    }

    #[test]
    fn blank_rows_never_prove_a_scroll() {
        let mut n = Numbering::default();
        n.step(9, 80, &rows(&["", "", "", "x"]), false, 2000);
        assert_eq!(n.step(9, 80, &rows(&["", "", "x", ""]), false, 2000), Step::Same);
    }
}
