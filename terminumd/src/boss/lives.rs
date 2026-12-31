// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Which of a machine's transcripts are a project's to read, and from when to when (`terminum-boss.md` AC-330): each
//! pane's time in each project, as the session list's projects are written, and each conversation's time in each pane, as
//! its agent's hooks say. A conversation is where it was heard last, so one resumed in another pane leaves the first.

use std::collections::{HashMap, HashSet};

use rusqlite::{OptionalExtension, Transaction};
use serde_json::Value;

use super::{answers, chapters, expected, led, reports};
use crate::app::Shared;
use crate::dispatcher::digest;
use crate::http::off;
use crate::tasks::ops::{rows, sql};
use crate::tasks::projects::Saved;
use crate::tasks::store::HUMAN;
use crate::inputs::now_ms;

mod sessions;
pub use sessions::{came_at, chapter, chapters, holding, named, senders, sessions, talk, Session};

/// What is known of a session stays this long after it closed.
pub const KEPT_MS: i64 = 30 * 86_400_000;
/// A resumed conversation's first prompt may be written this long before its hook is heard, and a new pane's agent may
/// speak this long before its project is written.
const EARLY_MS: i64 = 2000;

/// Who began a turn its agent began itself: a wakeup, a background task's end.
pub const ITS_OWN: &str = "agent";

/// A tmux server made again from its checkpoint: its keys' start, and its panes' old IDs with their new ones; none where
/// it was started anew, which gives its old numbers to other panes.
pub type Restored = (String, Vec<(String, String)>);

/// The panes' stays follow the projects about to be written, in that write's transaction: the panes' new keys before it,
/// their projects after it (`settled`).
pub fn panes_moved(tx: &Transaction, saved: &Saved) -> Result<(), String> {
    for (prefix, panes) in &saved.restored {
        for (id, key) in living(tx)?.into_iter().filter(|(_, key)| key.starts_with(prefix.as_str())) {
            // through a key no pane has: two panes may take each other's number
            let new = panes.iter().find(|(old, _)| key[prefix.len()..] == *old).map(|(_, new)| format!("\n{prefix}{new}"));
            match new {
                Some(new) => tx.execute("UPDATE session_lives SET pane_key = ?2 WHERE id = ?1", (id, new)),
                None => tx.execute("UPDATE session_lives SET gone = 1 WHERE id = ?1", [id]),
            }.map_err(sql)?;
        }
        tx.execute("UPDATE session_lives SET pane_key = substr(pane_key, 2) WHERE pane_key LIKE char(10) || '%'", []).map_err(sql)?;
    }
    Ok(())
}

fn living(tx: &Transaction) -> Result<Vec<(i64, String)>, String> {
    rows(tx, "SELECT id, pane_key FROM session_lives WHERE gone = 0", [], |r| Ok((r.get(0)?, r.get(1)?)))
}

/// The stay of the session in pane `key` in the project it is in now.
pub fn stay(tx: &Transaction, key: &str) -> Result<Option<i64>, String> {
    tx.query_row("SELECT s.id FROM session_stays s JOIN session_lives l ON l.id = s.life WHERE l.pane_key = ?1 AND l.gone = 0 AND s.ended_at IS NULL", [key], |r| r.get(0)).optional().map_err(sql)
}

/// Ends the stays that are over and begins the new ones: nothing is written when nothing moved.
pub fn settled(tx: &Transaction, saved: &Saved, now: i64) -> Result<(), String> {
    let members = || saved.list.iter().flat_map(|p| p.members.iter().map(|key| (key.as_str(), p.id.as_str())));
    let of: HashMap<&str, &str> = members().collect();
    let open: Vec<(i64, i64, String, Option<String>, bool, bool)> = rows(tx, "SELECT s.id, l.id, l.pane_key, s.project, l.gone, s.pane_key = l.pane_key FROM session_stays s JOIN session_lives l ON l.id = s.life WHERE s.ended_at IS NULL", [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?;
    let mut there: HashSet<&str> = HashSet::new();
    let mut moved = false;
    for (stay, life, key, project, gone, same) in &open {
        let now_in = of.get(key.as_str()).filter(|_| !gone);
        if now_in.copied() == project.as_deref() && now_in.is_some() && *same {
            there.insert(key);
            continue;
        }
        moved = true;
        tx.execute("UPDATE session_stays SET ended_at = ?2 WHERE id = ?1", (stay, now)).map_err(sql)?;
        if let Some(was) = project.as_deref().filter(|was| now_in.is_some_and(|now_in| now_in != was)) {
            left(tx, was, *life)?;
        }
    }
    for (key, project) in members().filter(|(key, _)| !there.contains(key)) {
        moved = true;
        let life: Option<(i64, Option<String>)> = tx.query_row("SELECT id, project FROM session_lives WHERE pane_key = ?1 AND gone = 0", [key], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
        let mut from = now - EARLY_MS;
        let life = match life {
            Some((id, was)) => {
                from = now;
                // out of every project for a while, then in another: it left the first for this one
                if let Some(was) = was.filter(|was| *was != project) {
                    left(tx, &was, id)?;
                }
                tx.execute("UPDATE session_lives SET project = ?2 WHERE id = ?1", (id, project)).map_err(sql)?;
                id
            }
            None => {
                tx.execute("INSERT INTO session_lives (pane_key, project) VALUES (?1, ?2)", (key, project)).map_err(sql)?;
                tx.last_insert_rowid()
            }
        };
        tx.execute("INSERT INTO session_stays (life, project, pane_key, began_at) VALUES (?1, ?2, ?3, ?4)", (life, project, key, from)).map_err(sql)?;
    }
    if moved { forget(tx, now - KEPT_MS) } else { Ok(()) }
}

/// What `project`'s Boss kept of a session goes as it leaves for another project.
fn left(tx: &Transaction, project: &str, life: i64) -> Result<(), String> {
    reports::left(tx, project, life)?;
    expected::left(tx, project, life)?;
    for table in ["boss_reads", "boss_sessions"] {
        tx.execute(&format!("DELETE FROM {table} WHERE project = ?1 AND life = ?2"), (project, life)).map_err(sql)?;
    }
    Ok(())
}

/// What closed before `then` goes, but the panes of a Boss's own chapters, and what left a process running that is expected
/// yet, or was over since.
fn forget(tx: &Transaction, then: i64) -> Result<(), String> {
    tx.execute("DELETE FROM session_lives WHERE NOT EXISTS (SELECT 1 FROM session_stays s WHERE s.life = session_lives.id AND (s.ended_at IS NULL OR s.ended_at >= ?1))
                AND NOT EXISTS (SELECT 1 FROM conversation_runs r JOIN conversations v ON v.id = r.conversation JOIN boss_chapters c ON c.session = v.session WHERE r.life = session_lives.id)
                AND NOT EXISTS (SELECT 1 FROM expected e WHERE e.life = session_lives.id AND (e.over_at IS NULL OR e.over_at >= ?1))", [then]).map_err(sql)?;
    of_no_pane(tx).map(drop)
}

/// A conversation goes with its last pane: how many went.
pub fn of_no_pane(tx: &Transaction) -> Result<usize, String> {
    tx.execute("DELETE FROM conversations WHERE NOT EXISTS (SELECT 1 FROM conversation_runs r WHERE r.conversation = conversations.id AND r.life IS NOT NULL)", []).map_err(sql)
}

/// How a conversation comes to be heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Began {
    /// it starts with this session: a start, a clear
    Anew,
    /// it began before, nobody knows where: a resume, a copy of another, one whose start was not heard. What it holds
    /// from before is nobody's
    Before,
}

/// A main agent's hook, as much as is kept of it.
#[derive(Clone, Debug)]
pub struct Heard {
    pub key: String,
    pub agent: String,
    pub session: String,
    pub path: String,
    pub began: Began,
    /// the turn a prompt begins, and whose it is
    pub turn: Option<(String, String)>,
    pub at: i64,
}

/// What ended in a conversation (AC-323).
#[derive(Clone, Debug)]
pub struct Over {
    pub agent: String,
    pub session: String,
    pub end: End,
    /// the background work its turn left, by the agent's own IDs
    pub running: Vec<String>,
    pub at: i64,
}

#[derive(Clone, Debug)]
pub enum End {
    /// its main agent's turn, and how: "asks", "failed" or "ended"
    Turn(String, &'static str),
    /// none, as this turn runs, whose beginning no hook was heard to say
    Begun(String),
    /// its agent
    Agent,
}

/// What the hooks said, in the order they came.
#[derive(Clone, Debug)]
pub enum Said {
    Heard(Heard),
    Over(Over),
    /// a human's prompt went into a conversation
    Prompted(Prompted),
    /// a seat's own agent, of the conversation there
    Seat(chapters::Heard),
    /// the end of this turn, in this agent's conversation, was held back then: of a report's alone it is kept
    Held(String, String, String, i64),
}

/// A prompt that is none terminumd knows it typed.
#[derive(Clone, Debug)]
pub struct Prompted {
    session: String,
    key: String,
    /// unix ms
    at: i64,
    /// a human's, and not one typed by a terminumd whose words are not known any more
    surely: bool,
    /// it begins with the Boss's first line: its `digest`, by which it is the Boss's or a human's who quoted that
    quotes: Option<String>,
}

/// A main agent's hook that names its conversation and its transcript: kept in the order the hooks came. `sender`: whose
/// its prompt is, unless the agent's own.
pub fn hook(app: &Shared, key: &str, ev: &Value, sender: &str) {
    let of = |k: &str| ev[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    if ev["event"] == "SessionEnd" {
        return over(app, of("agent"), of("session"), End::Agent, Vec::new());
    }
    // where nothing says what was typed before terminumd started, no prompt of its first minute is surely a human's
    let (surely, prompt) = (app.sent.typed.known() || app.dispatcher.later.settled(), ev["prompt"].as_str().unwrap_or_default());
    let quotes = prompt.starts_with(super::typing::FIRST_LINE).then(|| digest(prompt));
    let humans = sender == HUMAN && ev["event"] == "UserPromptSubmit" && ev["own"] != true && (surely || quotes.is_none());
    if humans && let Some(session) = of("session") {
        push(app, Said::Prompted(Prompted { session, key: key.into(), at: now_ms(), surely, quotes }));
    }
    let (Some(agent), Some(session), Some(path), Some(event)) = (of("agent"), of("session"), of("transcript"), ev["event"].as_str()) else { return };
    let began = match (event, ev["source"].as_str()) {
        ("SessionStart", Some("startup" | "clear")) => Began::Anew,
        ("SessionStart" | "UserPromptSubmit", _) => Began::Before,
        _ => return,
    };
    let whose = if ev["own"] == true { ITS_OWN } else if ev["report"] == true { reports::REPORT } else { sender };
    let turn = of("turn").filter(|_| event == "UserPromptSubmit").map(|turn| (turn, whose.to_string()));
    push(app, Said::Heard(Heard { key: key.into(), agent, session, path, began, turn, at: now_ms() }));
}

/// Pane `key`'s main agent ended its turn, on its hooks' word or as its screen shows no subagent at work any more.
pub fn turn_ended(app: &Shared, key: &str) {
    if let Some((agent, session, turn, how)) = app.hooks.turn_ended(key) {
        over(app, Some(agent.into()), Some(session), End::Turn(turn, how), app.hooks.left_running(key));
    }
}

fn over(app: &Shared, agent: Option<String>, session: Option<String>, end: End, running: Vec<String>) {
    if let (Some(agent), Some(session)) = (agent, session) {
        push(app, Said::Over(Over { agent, session, end, running, at: now_ms() }));
    }
}

pub(super) fn push(app: &Shared, said: Said) {
    app.boss.talks.lock().push(said);
    let app = app.clone();
    tokio::spawn(async move { caught_up(&app).await });
}

/// The store has what the hooks said until now, in their order: one at a time writes them, and they wait in the queue
/// until it has. Nothing is told of a session before that.
pub async fn caught_up(app: &Shared) -> Result<(), String> {
    let app = app.clone();
    // to its end, whoever asked and went away
    off(move || {
        let _turn = app.boss.hearing.lock();
        let said = app.boss.talks.lock().clone();
        if !said.is_empty() {
            let mut seats = Vec::new();
            let kept = |tx: &Transaction| said.iter().try_for_each(|s| match s {
                Said::Seat(h) => chapters::of_hook(tx, h).map(|did| if did { seats.push(h) }),
                Said::Heard(h) => heard(tx, h),
                Said::Over(o) => ended(tx, o),
                Said::Prompted(p) => {
                    if p.surely && !p.quotes.as_ref().map_or(Ok(false), |words| led::said(tx, &p.session, words))? {
                        led::prompted(tx, led::Place { conversation: Some(&p.session), pane: Some(&p.key) }, p.at)?;
                        answers::prompted(tx, &p.session, p.at)?;
                    }
                    reports::prompted(tx, &p.key)
                }
                Said::Held(agent, session, turn, at) => number(tx, agent, session)?.map_or(Ok(()), |number| reports::held(tx, number, turn, *at)),
            });
            app.tasks.with(kept).inspect_err(|error| tracing::warn!(event = "boss.talks", %error))?;
            app.boss.talks.lock().drain(..said.len());
            seats.iter().for_each(|h| if let chapters::Said::Taken(id) = h.said { chapters::taken(&app, &h.project, id) });
            if !seats.is_empty() {
                app.boss.soon();
            }
        }
        Ok(())
    }).await
}

/// The turns of this machine's `panes` that ended, or began, while terminumd was not there to hear it, by the mark their
/// agent's hook left on the pane (tmux/turnmark.rs): one its hooks have spoken for since is theirs.
pub fn marked(app: &Shared, panes: &[super::Pane]) {
    for (pane, .., mark) in panes.iter().filter(|p| !p.3.is_empty()) {
        let key = app.tmux.local.key(pane);
        if app.boss.holds(&key) && let Some(m) = crate::tmux::turnmark::parse(mark) {
            app.boss.turns.read(&key, &m);
        }
        if app.hooks.heard(&key).is_some_and(|(_, over)| over.is_some()) || app.boss.marks.lock().insert(key.clone(), mark.clone()).as_ref() == Some(mark) {
            continue;
        }
        if let Some(m) = crate::tmux::turnmark::parse(mark) {
            let end = if m.over { End::Turn(m.turn, if m.asks { "asks" } else if m.failed { "failed" } else { "ended" }) } else { End::Begun(m.turn) };
            over(app, Some(m.agent.into()), Some(m.session), end, Vec::new());
        }
    }
}

/// Conversation `number` is at `turn` since `at` (unix ms), which ended as `how` says and left `running`: what the turn
/// before it left is known until then.
fn turned(tx: &Transaction, number: i64, turn: &str, how: Option<&str>, running: &[String], at: i64) -> Result<(), String> {
    tx.execute("INSERT INTO last_turns (conversation, turn, how, at, background) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO UPDATE SET turn = ?2, how = ?3, at = ?4, background = iif(?3 IS NULL, background, ?5)",
        (number, turn, how, at, serde_json::json!(running).to_string())).map_err(sql)?;
    tx.execute("UPDATE conversations SET turned_at = ?2 WHERE id = ?1", (number, at)).map_err(sql)?;
    reports::turned(tx, number, turn, how, running, at)?;
    expected::turned(tx, number, turn, how.is_some(), at)?;
    super::looks::turned(tx, number, turn, how, at)
}

/// The turn of conversation `number` ended, or (no `how`) runs unheard: said once, and nothing where a later one was heard
/// to begin.
fn turn_stands(tx: &Transaction, number: i64, turn: &str, how: Option<&str>, o: &Over) -> Result<(), String> {
    let last: Option<(String, bool)> = tx.query_row("SELECT turn, how IS NOT NULL FROM last_turns WHERE conversation = ?1", [number], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
    let heard = || tx.query_row("SELECT EXISTS (SELECT 1 FROM conversation_turns WHERE conversation = ?1 AND turn = ?2)", (number, turn), |r| r.get::<_, bool>(0)).map_err(sql);
    let stands = match &last {
        Some((last, ended)) if last == turn => !ended && how.is_some(),
        // one whose beginning was not heard is newer than the last heard of
        Some(_) => !heard()?,
        None => true,
    };
    if stands { turned(tx, number, turn, how, &o.running, o.at) } else { Ok(()) }
}

/// Whether `turn` of the conversation its agent calls `session` was heard to begin.
fn began(tx: &Transaction, session: &str, turn: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM conversation_turns t JOIN conversations c ON c.id = t.conversation WHERE c.session = ?1 AND t.turn = ?2)", (session, turn), |r| r.get(0)).map_err(sql)
}

/// Whether `turn` is the last heard of in the conversation its agent calls `session`.
fn is_last(tx: &Transaction, session: &str, turn: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM last_turns t JOIN conversations c ON c.id = t.conversation WHERE c.session = ?1 AND t.turn = ?2)", (session, turn), |r| r.get(0)).map_err(sql)
}

/// Whether the last turn of the conversation its agent calls `session` ended asking something, by the hooks of any time.
/// `turn`: the one its pane is at, where that is known. As in `turn_stands`, one whose beginning was not heard is newer:
/// it left that question behind.
pub(crate) fn asks(tx: &Transaction, session: &str, turn: Option<&str>) -> Result<bool, String> {
    let asked: Option<String> = tx.query_row("SELECT t.turn FROM last_turns t JOIN conversations c ON c.id = t.conversation WHERE c.session = ?1 AND t.how = 'asks'", [session], |r| r.get(0)).optional().map_err(sql)?;
    match (asked, turn) {
        (Some(asked), Some(turn)) if asked != turn => began(tx, session, turn),
        (asked, _) => Ok(asked.is_some()),
    }
}

/// The turn a pane that holds conversation `session` is at, and whether a question of its agent's stands there: by the
/// record of its hooks, `heard`, by its mark, `marked`, each a turn and whether it asks, and by the store.
pub(crate) fn stands_at(tx: &Transaction, session: &str, heard: (Option<String>, bool), marked: (Option<String>, bool)) -> Result<(Option<String>, bool), String> {
    let (turn, asks) = match (&heard.0, &marked.0) {
        // tmux did not take the mark of the newer one: not where the mark's is the last heard to begin, for a terminumd that
        // started since may first hear the end of one before it, come late
        (Some(last), Some(other)) if last != other && began(tx, session, other)? && !(is_last(tx, session, other)? && began(tx, session, last)?) => heard,
        // the mark's is newer, and left the question before it behind, if that one was heard to begin
        (Some(last), Some(other)) if last != other => {
            let asks = marked.1 || heard.1 && !began(tx, session, last)?;
            (marked.0, asks)
        }
        _ => (heard.0.or(marked.0), heard.1 || marked.1),
    };
    let asks = asks || self::asks(tx, session, turn.as_deref())?;
    Ok((turn, asks))
}

/// The number of the conversation `agent` calls `session`.
fn number(tx: &Transaction, agent: &str, session: &str) -> Result<Option<i64>, String> {
    tx.query_row("SELECT id FROM conversations WHERE agent = ?1 AND session = ?2", (agent, session), |r| r.get(0)).optional().map_err(sql)
}

/// Keeps what ended in a conversation that is known; with its agent, its turn and its subagents' clocks are over.
pub fn ended(tx: &Transaction, o: &Over) -> Result<(), String> {
    let Some(number) = number(tx, &o.agent, &o.session)? else { return Ok(()) };
    match &o.end {
        End::Turn(turn, how) => turn_stands(tx, number, turn, Some(how), o),
        End::Begun(turn) => turn_stands(tx, number, turn, None, o),
        End::Agent => {
            reports::gone(tx, number, o.at)?;
            expected::gone(tx, number, o.at)?;
            ["last_turns", "quiet_subs"].iter().try_for_each(|table| tx.execute(&format!("DELETE FROM {table} WHERE conversation = ?1"), [number]).map(drop).map_err(sql))
        }
    }
}

/// Keeps where conversation `h` runs, and who began its turn.
pub fn heard(tx: &Transaction, h: &Heard) -> Result<(), String> {
    let life: Option<i64> = tx.query_row("SELECT l.id FROM session_lives l WHERE l.pane_key = ?1 AND l.gone = 0
        AND EXISTS (SELECT 1 FROM session_stays s WHERE s.life = l.id AND s.ended_at IS NULL)", [&h.key], |r| r.get(0)).optional().map_err(sql)?;
    let number = match (number(tx, &h.agent, &h.session)?, life) {
        (None, None) => return Ok(()),                       // no project's, and none knew it
        (Some(number), _) => {
            tx.execute("UPDATE conversations SET path = ?2 WHERE id = ?1 AND path <> ?2", (number, &h.path)).map_err(sql)?;
            number
        }
        (None, Some(_)) => {
            tx.execute("INSERT INTO conversations (agent, session, path) VALUES (?1, ?2, ?3)", (&h.agent, &h.session, &h.path)).map_err(sql)?;
            tx.last_insert_rowid()
        }
    };
    let last: Option<Option<i64>> = tx.query_row("SELECT life FROM conversation_runs WHERE conversation = ?1 ORDER BY id DESC LIMIT 1", [number], |r| r.get(0)).optional().map_err(sql)?;
    // back in a pane that held another meanwhile, it is in front there again
    let front: Option<i64> = tx.query_row("SELECT conversation FROM conversation_runs WHERE life = ?1 ORDER BY id DESC LIMIT 1", [life], |r| r.get(0)).optional().map_err(sql)?;
    if last != Some(life) || life.is_some() && front != Some(number) {
        let from = match last {
            None if h.began == Began::Anew => 0,
            // resumed out of another pane, heard before its first prompt: what it said until then was said there
            Some(Some(_)) if h.turn.is_none() => h.at,
            _ => h.at - EARLY_MS,
        };
        tx.execute("INSERT INTO conversation_runs (conversation, life, began_at, heard_at) VALUES (?1, ?2, ?3, ?4)", (number, life, from, h.at)).map_err(sql)?;
    }
    if let (Some((turn, sender)), Some(_)) = (&h.turn, life) {
        tx.execute("INSERT INTO conversation_turns (conversation, turn, sender) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING", (number, turn, sender)).map_err(sql)?;
        turned(tx, number, turn, None, &[], h.at)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "lives_tests.rs"]
mod tests;
