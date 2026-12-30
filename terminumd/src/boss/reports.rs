// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A Boss's request for a report (`terminum-boss.md` AC-334), as the store keeps it: one a session, open from terminumd's
//! typing of it until the turn it began ended, or something closed it before; either wakes the Boss, which is told which.

use std::collections::HashSet;

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::kept::Kept;
use super::lives::{self, Said, ITS_OWN};
use super::wakes;
use crate::app::Shared;
use crate::dispatcher::{same_prompt, scale, Missed};
use crate::inputs::now_ms;
use crate::tasks::api::{snapshot, store};
use crate::tasks::ops::{rows, sql};
use crate::transcript::words::Of;

/// What terminumd types, under the first line of every text of the Boss's.
pub(crate) const WORDS: &str = "Report in at most 8 lines: the task, what is done, what is left, what blocks you, your next step. Do nothing else in this turn.";
/// Whose the turn is that such a request begins.
pub(crate) const REPORT: &str = "report";
/// A request with no end closes after as long, ms.
const OPEN: i64 = 30 * 60_000;

/// How a request closed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum End {
    Given,
    Failed,
    /// a new prompt came into the session
    Prompted,
    /// its agent's conversation ended, or its session closed
    Gone,
    /// 30 minutes passed
    Late,
}

/// An open request.
#[derive(Clone, Debug)]
pub(super) struct Open {
    pub life: i64,
    pub key: String,
    pub project: String,
    pub conversation: i64,
    pub title: String,
    pub at: i64,
    pub turn: Option<String>,
    /// when its prompt's hook came
    began: Option<i64>,
    held: Option<i64>,
    goes_on: bool,
    /// the background work that ran as it was asked, by the agent's own IDs
    before: String,
    /// nobody is told of it
    silent: bool,
}

/// Where a report stands: in this conversation's transcript, that turn's words.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Place {
    pub conversation: i64,
    #[serde(flatten)]
    pub of: Of,
}

const OPENS: &str = "SELECT a.life, l.pane_key, a.project, a.conversation, a.title, a.asked_at, a.turn, a.began_at, a.held_at, a.goes_on, a.before, a.silent
    FROM boss_asks a JOIN session_lives l ON l.id = a.life";

fn of_row(r: &rusqlite::Row) -> rusqlite::Result<Open> {
    Ok(Open { life: r.get(0)?, key: r.get(1)?, project: r.get(2)?, conversation: r.get(3)?, title: r.get(4)?, at: r.get(5)?, turn: r.get(6)?, began: r.get(7)?, held: r.get(8)?, goes_on: r.get(9)?, before: r.get(10)?, silent: r.get(11)? })
}

/// Whether a report is asked of the session in pane `key`, and `project`'s Boss was not told of its end yet.
pub(crate) fn asked(tx: &Transaction, project: &str, key: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM session_lives l WHERE l.pane_key = ?2 AND l.gone = 0 AND (EXISTS (SELECT 1 FROM boss_asks a WHERE a.life = l.id AND a.silent = 0)
        OR EXISTS (SELECT 1 FROM boss_wakes w JOIN session_stays s ON s.id = w.stay WHERE w.project = ?1 AND w.kind = 'report' AND w.state = 'waiting' AND s.life = l.id)))",
        (project, key), |r| r.get(0)).map_err(sql)
}

/// Whether the last turn of the conversation its agent calls `session` ended asking something, by the hooks of any time:
/// a question that a Codex asks beside its turn (`request_user_input_async`) stands on no mark of its pane.
pub(crate) fn asks(tx: &Transaction, session: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM last_turns t JOIN conversations c ON c.id = t.conversation WHERE c.session = ?1 AND t.how = 'asks')", [session], |r| r.get(0)).map_err(sql)
}

/// The words are about to go into the session of `text`, or, `begun`, their Enter: the request is open, or still is.
pub(crate) fn stands(tx: &Transaction, text: &Kept, begun: bool) -> Result<Result<(), Missed>, String> {
    let life = "(SELECT life FROM session_stays WHERE id = ?1)";
    if asks(tx, &text.facts.conversation)? {
        return Ok(Err(Missed::question()));
    }
    if begun {
        let open = tx.query_row(&format!("SELECT EXISTS (SELECT 1 FROM boss_asks WHERE life = {life})"), [text.facts.stay], |r| r.get::<_, bool>(0)).map_err(sql)?;
        return Ok(if open { Ok(()) } else { Err(Missed::CalledOff("another prompt came first".into())) });
    }
    // one asked of it in another pane, where it was before, and one that nobody waits for
    for before in rows(tx, &format!("{OPENS} JOIN conversations c ON c.id = a.conversation WHERE c.session = ?2 AND a.life <> {life} OR a.life = {life} AND a.silent = 1"), (text.facts.stay, &text.facts.conversation), of_row)? {
        close(tx, &before, End::Gone, false, now_ms())?;
    }
    let made = tx.execute(&format!("INSERT INTO boss_asks (life, project, conversation, title, asked_at, before)
        SELECT {life}, ?2, c.id, ?3, ?4, coalesce((SELECT t.background FROM last_turns t WHERE t.conversation = c.id), '[]') FROM conversations c WHERE c.session = ?5 AND EXISTS (SELECT 1 FROM conversation_runs r WHERE r.conversation = c.id AND r.life = {life}) LIMIT 1"),
        (text.facts.stay, &text.project, &text.title, now_ms(), &text.facts.conversation)).map_err(sql)?;
    Ok(if made == 1 { Ok(()) } else { Err(Missed::NotNow("terminumd has not heard yet which conversation it holds".into())) })
}

/// Nothing of the request was typed into the session of `text`: it was never made.
pub(super) fn untyped(tx: &Transaction, text: &Kept) -> Result<(), String> {
    tx.execute("DELETE FROM boss_asks WHERE turn IS NULL AND life = (SELECT life FROM session_stays WHERE id = ?1)", [text.facts.stay]).map(drop).map_err(sql)
}

/// Whether hook `ev` of pane `key` is the prompt of a request that waits for it: terminumd's words, by the request that
/// the store holds, so also over a restart between their Enter and this.
pub(crate) async fn answers(app: &Shared, key: &str, ev: &Value) -> bool {
    let words = |prompt: &str| [false, true].iter().any(|reaches| same_prompt(&super::typing::worded(WORDS, *reaches), prompt));
    if ev["event"] != "UserPromptSubmit" || !ev["sub"].as_str().unwrap_or_default().is_empty() || !ev["prompt"].as_str().is_some_and(words) {
        return false;
    }
    let (key, session) = (key.to_string(), ev["session"].as_str().unwrap_or_default().to_string());
    store(app, move |tx| tx.query_row("SELECT EXISTS (SELECT 1 FROM boss_asks a JOIN session_lives l ON l.id = a.life JOIN conversations c ON c.id = a.conversation
        WHERE l.pane_key = ?1 AND l.gone = 0 AND c.session = ?2 AND a.turn IS NULL)", (key, session), |r| r.get(0)).map_err(sql)).await.unwrap_or_else(|error| {
        tracing::error!(event = "boss.report_prompt", %error);
        false
    })
}

/// The owner turned `project`'s Boss off: nobody waits for its reports, and those asked are no work of a run's still.
pub(super) fn turned_off(tx: &Transaction, project: &str) -> Result<(), String> {
    tx.execute("UPDATE boss_asks SET silent = 1 WHERE project = ?1", [project]).map(drop).map_err(sql)
}

/// Session `life` left `project`: its Boss is not told of it any more.
pub(super) fn left(tx: &Transaction, project: &str, life: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_asks SET silent = 1 WHERE project = ?1 AND life = ?2", (project, life)).map(drop).map_err(sql)
}

fn open(tx: &Transaction, conversation: i64) -> Result<Option<Open>, String> {
    tx.query_row(&format!("{OPENS} WHERE a.conversation = ?1"), [conversation], of_row).optional().map_err(sql)
}

/// The plan's question held the end of `turn` in `conversation` back `at` (unix ms), and its agent goes on to answer that
/// (terminum-agents.md AC-97): the first question counts, as a second one asks of what was said since.
pub(super) fn held(tx: &Transaction, conversation: i64, turn: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_asks SET held_at = coalesce(held_at, ?3) WHERE conversation = ?1 AND turn = ?2", (conversation, turn, at)).map(drop).map_err(sql)
}

/// `conversation` is at `turn` since `at` (unix ms), which ended as `how` says and left `running` in the background: a
/// request there takes its turn, gets its end by that turn's, or is closed by another prompt's.
pub(super) fn turned(tx: &Transaction, conversation: i64, turn: &str, how: Option<&str>, running: &[String], at: i64) -> Result<(), String> {
    let Some(open) = open(tx, conversation)? else { return Ok(()) };
    if open.turn.as_deref() == Some(turn) {
        let Some(how) = how else { return Ok(()) };
        let before: HashSet<String> = serde_json::from_str(&open.before).unwrap_or_default();
        if how != "failed" && running.iter().any(|id| !before.contains(id)) {
            // work of its own runs on: the turn the agent begins as that ends is the report's too
            return tx.execute("UPDATE boss_asks SET goes_on = 1 WHERE life = ?1", [open.life]).map(drop).map_err(sql);
        }
        return close(tx, &open, if how == "failed" { End::Failed } else { End::Given }, how == "asks", at);
    }
    let by: Option<String> = tx.query_row("SELECT sender FROM conversation_turns WHERE conversation = ?1 AND turn = ?2", (conversation, turn), |r| r.get(0)).optional().map_err(sql)?;
    let takes = |tx: &Transaction| tx.execute("UPDATE boss_asks SET turn = ?2, began_at = coalesce(began_at, ?3), held_at = NULL, goes_on = 0 WHERE life = ?1", (open.life, turn, at)).map(drop).map_err(sql);
    match (by.as_deref(), &open.turn) {
        (Some(REPORT), None) => takes(tx),
        // the end of a turn of before, or one its agent began as the words came: they wait behind it
        (_, None) if how.is_some() => Ok(()),
        (Some(ITS_OWN), None) => Ok(()),
        // its background work ended, and the agent goes on by itself
        (Some(ITS_OWN), Some(_)) if open.goes_on => takes(tx),
        // begun by its pane's mark alone, whose hook comes before its event: whose it is, that says
        (None, turn) if how.is_none() && (turn.is_none() || open.goes_on) => Ok(()),
        _ => close(tx, &open, End::Prompted, false, at),
    }
}

/// The agent of `conversation` ended it at `at`.
pub(super) fn gone(tx: &Transaction, conversation: i64, at: i64) -> Result<(), String> {
    open(tx, conversation)?.map_or(Ok(()), |open| close(tx, &open, End::Gone, false, at))
}

fn close(tx: &Transaction, open: &Open, how: End, asks: bool, at: i64) -> Result<(), String> {
    tx.execute("DELETE FROM boss_asks WHERE life = ?1", [open.life]).map_err(sql)?;
    if let Some(began) = open.began {
        crate::dispatcher::reported(tx, &open.key, began, at)?;     // the time it took is no work of a run's
    }
    if open.silent {
        return Ok(());
    }
    let place = open.turn.clone().map(|turn| Place { conversation: open.conversation, of: Of { turn, at, until: open.held } });
    if how == End::Given && let Some(place) = &place {
        tx.execute("INSERT INTO boss_sessions (project, life, report) VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET report = ?3", (&open.project, open.life, json!(place).to_string())).map_err(sql)?;
    }
    wakes::reported(tx, open, matches!(how, End::Given | End::Failed), json!({"how": how, "asks": asks, "place": place, "asked": open.at, "title": open.title}), at)
}

/// The open requests that no hook closes, and how each is over: its session closed, or holds another conversation now, or
/// that one went on in another pane, or 30 minutes passed.
fn over(tx: &Transaction, now: i64) -> Result<Vec<(Open, End)>, String> {
    rows(tx, OPENS, [], of_row)?.into_iter().filter_map(|open| {
        let there = tx.query_row("SELECT EXISTS (SELECT 1 FROM session_stays s JOIN session_lives l ON l.id = s.life WHERE s.life = ?1 AND s.ended_at IS NULL AND l.gone = 0)
            AND ?2 IS (SELECT conversation FROM conversation_runs WHERE life = ?1 ORDER BY id DESC LIMIT 1)
            AND ?1 IS (SELECT life FROM conversation_runs WHERE conversation = ?2 ORDER BY id DESC LIMIT 1)", (open.life, open.conversation), |r| r.get::<_, bool>(0)).map_err(sql);
        match there {
            Err(error) => Some(Err(error)),
            Ok(false) => Some(Ok((open, End::Gone))),
            Ok(true) => (now - open.at >= OPEN / scale()).then_some(Ok((open, End::Late))),
        }
    }).collect()
}

fn pass(tx: &Transaction, now: i64) -> Result<(), String> {
    over(tx, now)?.iter().try_for_each(|(open, how)| close(tx, open, *how, false, now))
}

/// The beat's look at every open request: one over with no hook's word is closed. Whether one is open still.
pub(super) async fn look(app: &Shared) -> Result<bool, String> {
    let open = |tx: &Transaction| rows(tx, "SELECT l.pane_key, c.agent, c.session, a.turn FROM boss_asks a JOIN session_lives l ON l.id = a.life JOIN conversations c ON c.id = a.conversation", [],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?)));
    let opens = snapshot(app, open).await?;
    if opens.is_empty() {
        return Ok(false);
    }
    // Codex has no hook for a failure: its screen's is that turn's end
    for (key, agent, session, turn) in opens {
        if let Some(turn) = turn.filter(|_| crate::dispatcher::failed_there(app, &key)) {
            lives::push(app, Said::Over(lives::Over { agent, session, end: lives::End::Turn(turn, "failed"), running: Vec::new(), at: now_ms() }));
        }
    }
    lives::caught_up(app).await?;
    if !snapshot(app, |tx| over(tx, now_ms())).await?.is_empty() {
        store(app, |tx| pass(tx, now_ms())).await?;
    }
    Ok(!snapshot(app, open).await?.is_empty())
}

/// Whether the own turn `turn`, which the agent of `session` began, goes on with a report that its first turn gave not whole.
pub(crate) fn goes_on(tx: &Transaction, project: &str, (agent, session): (&str, &str), turn: &str) -> Result<bool, String> {
    let conversation: Option<(i64, bool)> = tx.query_row("SELECT id, EXISTS (SELECT 1 FROM boss_asks a WHERE a.conversation = c.id AND a.goes_on = 1) FROM conversations c WHERE agent = ?1 AND session = ?2", (agent, session), |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
    conversation.map_or(Ok(false), |(id, waits)| Ok(waits || holds(tx, project, id, turn)?))
}

/// Whether the end of `turn` in `conversation` is a report's own: its request waits for it, or told the Boss of it.
pub(super) fn holds(tx: &Transaction, project: &str, conversation: i64, turn: &str) -> Result<bool, String> {
    let open: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM boss_asks WHERE conversation = ?1 AND turn = ?2)", (conversation, turn), |r| r.get(0)).map_err(sql)?;
    Ok(open || wakes::told_of_report(tx, project, conversation, turn)?)
}

/// Where the last report of session `life` stands, for `project`'s Boss.
pub(crate) fn last(tx: &Transaction, project: &str, life: i64) -> Result<Option<Place>, String> {
    let kept: Option<String> = tx.query_row("SELECT report FROM boss_sessions WHERE project = ?1 AND life = ?2", (project, life), |r| r.get(0)).optional().map_err(sql)?.flatten();
    Ok(kept.and_then(|kept| serde_json::from_str(&kept).ok()))
}

/// The session in stay `stay` answered a text of `project`'s Boss, which is woken for it at once.
pub(super) fn answered(tx: &Transaction, project: &str, stay: i64) -> Result<(), String> {
    tx.execute("INSERT INTO boss_sessions (project, life, replies) SELECT ?1, life, 1 FROM session_stays WHERE id = ?2 ON CONFLICT DO UPDATE SET replies = replies + 1", (project, stay)).map(drop).map_err(sql)
}

/// A human's prompt went into pane `key`: its answers to the Boss count anew.
pub(super) fn prompted(tx: &Transaction, key: &str) -> Result<(), String> {
    tx.execute("UPDATE boss_sessions SET replies = 0 WHERE replies > 0 AND life IN (SELECT id FROM session_lives WHERE pane_key = ?1 AND gone = 0)", [key]).map(drop).map_err(sql)
}

/// The plan's question held this Stop back: what the agent said until now is its report, if it gave one.
pub(crate) fn stop_held(app: &Shared, ev: &Value) {
    let of = |name: &str| ev[name].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    if let (Some(agent), Some(session), Some(turn)) = (of("agent"), of("session"), of("turn")) {
        lives::push(app, Said::Held(agent, session, turn, now_ms()));
    }
}

#[cfg(test)]
#[path = "reports_tests.rs"]
mod tests;
