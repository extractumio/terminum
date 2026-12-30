// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A pane's turn mark (terminum-dispatcher.md AC-285): the conversation its coding agent holds and whether that
//! conversation's turn is over, kept by the agent's own hook in the pane's tmux option `@terminum-turn`
//! (cli/hookturn.rs). It outlives terminumd and a host's link and goes with the pane, so the answer's gate still
//! knows both once terminumd's record of the hooks is gone, and a comment's notice (AC-209) that the agent has hooks.

use super::hookstate;
use crate::termtext::good_id;

pub const OPTION: &str = "@terminum-turn";
const WORKING: &str = "working";
/// Working, with a question put to the user beside the turn (terminum-boss.md AC-322): its end leaves that standing.
const ASKING: &str = "asking";
const OVER: &str = "over";
/// Over, its last message a question to the user (terminum-boss.md AC-322).
const ASKED: &str = "asked";
/// Over, as it failed (terminum-boss.md AC-323).
const FAILED: &str = "failed";
/// In a turn's place when the agent named none: such a turn is never over.
const NO_TURN: &str = "-";

/// What a pane's mark says: its agent's conversation, and whether its turn ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub agent: &'static str,
    pub session: String,
    /// "" when the agent named none
    pub turn: String,
    pub over: bool,
    /// it put a question to the user: it ended leaving one, or goes on beside one
    pub asks: bool,
    pub failed: bool,
}

/// Whether a mark may hold these words: IDs of an ID's shape, as the mark stands in tmux formats and commands, where
/// `#`, a quote, a comma or a space would be read as tmux's own; and no end of a turn that was not named.
fn fits(session: &str, turn: &str, over: bool) -> bool {
    good_id(session) && if turn == NO_TURN { !over } else { good_id(turn) }
}

/// The mark of `agent`'s conversation `session` in `turn` ("": it named none); None when the agent is not one with
/// hooks or the words do not fit.
pub fn value(agent: &str, session: &str, turn: &str, over: bool) -> Option<String> {
    let agent = hookstate::agent(agent)?;
    let turn = if turn.is_empty() { NO_TURN } else { turn };
    fits(session, turn, over).then(|| format!("{agent} {session} {turn} {}", if over { OVER } else { WORKING }))
}

/// The mark `working`, made by `value`, of a turn that put a question to the user and goes on.
pub fn asking(working: &str) -> String {
    with(working, ASKING)
}

/// The mark `over`, made by `value`, of a turn that ended leaving a question to the user.
pub fn asked(over: &str) -> String {
    with(over, ASKED)
}

/// And of one that failed.
pub fn failed(over: &str) -> String {
    with(over, FAILED)
}

fn with(mark: &str, state: &str) -> String {
    mark.rsplit_once(' ').map_or_else(String::new, |(turn, _)| format!("{turn} {state}"))
}

/// The tmux format that is true while the pane's mark names `agent`'s conversation `session`, whatever its turn.
pub fn names(agent: &str, session: &str) -> Option<String> {
    let agent = hookstate::agent(agent)?;
    good_id(session).then(|| format!("#{{m:{agent} {session} *,#{{{OPTION}}}}}"))
}

/// The tmux formats that are true while the pane's mark says a question, and that give this mark as of a turn that is not
/// over: it admits nothing any more.
pub fn in_doubt() -> (String, String) {
    let says = |state: &str| format!("#{{m:* {state},#{{{OPTION}}}}}");
    (format!("#{{||:{},{}}}", says(ASKING), says(ASKED)), format!("#{{s/ {ASKED}$/ {ASKING}/:{OPTION}}}"))
}

/// The tmux format that is true while the pane carries no mark.
pub fn none() -> String {
    format!("#{{==:#{{{OPTION}}},}}")
}

/// The tmux format that is true while the pane's mark is exactly `value`, one that `value` made or `parse` took.
pub fn is(value: &str) -> String {
    format!("#{{==:#{{{OPTION}}},{value}}}")
}

/// What `value`, the option as tmux gave it, says; None for anything `value` did not make.
pub fn parse(value: &str) -> Option<Mark> {
    let words: Vec<&str> = value.split(' ').collect();
    let [agent, session, turn, state] = words[..] else { return None };
    let agent = hookstate::agent(agent)?;
    let over = match state {
        OVER | ASKED | FAILED => true,
        WORKING | ASKING => false,
        _ => return None,
    };
    fits(session, turn, over).then(|| Mark { agent, session: session.to_string(), turn: if turn == NO_TURN { String::new() } else { turn.to_string() }, over, asks: matches!(state, ASKED | ASKING), failed: state == FAILED })
}

/// The mark `pane` carries, as tmux gives it ("": none); `parse` reads it.
pub async fn read(server: &super::Server, pane: &str) -> Result<String, String> {
    let said = server.run(format!("display -p -t {pane} '#{{{OPTION}}}'")).await?;
    Ok(said.first().map_or("", |line| line.trim()).to_string())
}

/// The tmux command that takes the mark off `pane`.
pub fn unset(pane: &str) -> String {
    format!("set-option -p -u -t {pane} {OPTION}")
}

/// Takes the mark off `pane`, whose program changed with no end said by its hooks (an agent killed): an agent
/// without hooks that runs there next is never taken for the conversation the mark named.
pub async fn take_off(server: &super::Server, pane: &str) {
    let _ = server.run(unset(pane)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ac285_a_mark_holds_only_words_tmux_reads_as_themselves() {
        assert_eq!(value("claude", "0a1b-22", "t-1", false).as_deref(), Some("claude 0a1b-22 t-1 working"));
        assert_eq!(value("codex", "s1", "", false).as_deref(), Some("codex s1 - working"));
        assert_eq!(value("codex", "s1", "", true), None, "a turn that was not named is never over");
        // an agent without hooks, a session or a turn tmux would read as a format, a command or two words
        for (agent, session, turn) in [("vim", "s1", "t1"), ("claude", "#(touch x)", "t1"), ("claude", "s1", "#{pane_id}"), ("claude", "s 1", "t1"),
                                       ("claude", "s1", "t,1"), ("claude", "s'1", "t1"), ("claude", "", "t1"), ("claude", "-s", "t1")] {
            assert_eq!(value(agent, session, turn, true), None, "{agent} {session} {turn}");
        }
        assert_eq!(names("claude", "#(touch x)"), None);
    }

    #[test]
    fn ac285_a_mark_is_read_back_only_as_it_was_written() {
        assert_eq!(parse("claude 0a1b-22 t-1 over"), Some(Mark { agent: "claude", session: "0a1b-22".into(), turn: "t-1".into(), over: true, asks: false, failed: false }));
        assert_eq!(asked("claude 0a1b-22 t-1 over"), "claude 0a1b-22 t-1 asked");
        assert_eq!(parse("claude 0a1b-22 t-1 asked"), Some(Mark { agent: "claude", session: "0a1b-22".into(), turn: "t-1".into(), over: true, asks: true, failed: false }));
        assert_eq!(failed("claude 0a1b-22 t-1 over"), "claude 0a1b-22 t-1 failed");
        assert_eq!(asking("codex s1 t-1 working"), "codex s1 t-1 asking");
        assert_eq!(parse("codex s1 t-1 asking"), Some(Mark { agent: "codex", session: "s1".into(), turn: "t-1".into(), over: false, asks: true, failed: false }));
        assert_eq!(parse("claude 0a1b-22 t-1 failed"), Some(Mark { agent: "claude", session: "0a1b-22".into(), turn: "t-1".into(), over: true, asks: false, failed: true }));
        assert_eq!(parse("codex s1 - working"), Some(Mark { agent: "codex", session: "s1".into(), turn: String::new(), over: false, asks: false, failed: false }));
        for other in ["", "claude s1 t1", "claude s1 t1 done", "vim s1 t1 over", "claude s1 t1 over more", "claude  s1 t1 over", "claude #(x) t1 over", "claude s1 - over", "claude s1 - failed"] {
            assert_eq!(parse(other), None, "{other:?}");
        }
    }
}
