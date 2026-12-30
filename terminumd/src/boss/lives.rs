// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Which of a machine's transcripts are a project's to read, and from when to when (`terminum-boss.md` AC-330): each
//! pane's time in each project, as the session list's projects are written, and each conversation's time in each pane, as
//! its agent's hooks say. A conversation is where it was heard last, so one resumed in another pane leaves the first.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{OptionalExtension, Transaction};
use serde_json::Value;

use super::{chapters, led};
use crate::app::Shared;
use crate::http::off;
use crate::tasks::ops::{rows, sql};
use crate::tasks::projects::Saved;
use crate::tasks::store::HUMAN;
use crate::inputs::now_ms;
use crate::transcript::place::named_in;
use crate::transcript::turns::Source;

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
    for table in ["boss_reads", "boss_sessions"] {
        tx.execute(&format!("DELETE FROM {table} WHERE project = ?1 AND life = ?2"), (project, life)).map_err(sql)?;
    }
    Ok(())
}

/// What closed before `then` goes, but the panes of a Boss's own chapters.
fn forget(tx: &Transaction, then: i64) -> Result<(), String> {
    tx.execute("DELETE FROM session_lives WHERE NOT EXISTS (SELECT 1 FROM session_stays s WHERE s.life = session_lives.id AND (s.ended_at IS NULL OR s.ended_at >= ?1))
                AND NOT EXISTS (SELECT 1 FROM conversation_runs r JOIN conversations v ON v.id = r.conversation JOIN boss_chapters c ON c.session = v.session WHERE r.life = session_lives.id)", [then]).map_err(sql)?;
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
    /// a human's prompt went into this conversation, in this pane, then (unix ms)
    Prompted(String, String, i64),
    /// a seat's own agent, of the conversation there
    Seat(chapters::Heard),
}

/// A main agent's hook that names its conversation and its transcript: kept in the order the hooks came. `sender`: whose
/// its prompt is, unless the agent's own.
pub fn hook(app: &Shared, key: &str, ev: &Value, sender: &str) {
    let of = |k: &str| ev[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    if ev["event"] == "SessionEnd" {
        return over(app, of("agent"), of("session"), End::Agent);
    }
    // whose a prompt is, terminumd knows once it has heard its own again: until then none is said to be a human's
    let humans = sender == HUMAN && ev["event"] == "UserPromptSubmit" && ev["own"] != true && app.dispatcher.later.settled()
        && !ev["prompt"].as_str().unwrap_or_default().starts_with(super::typing::FIRST_LINE);
    if humans && let Some(session) = of("session") {
        push(app, Said::Prompted(session, key.into(), now_ms()));
    }
    let (Some(agent), Some(session), Some(path), Some(event)) = (of("agent"), of("session"), of("transcript"), ev["event"].as_str()) else { return };
    let began = match (event, ev["source"].as_str()) {
        ("SessionStart", Some("startup" | "clear")) => Began::Anew,
        ("SessionStart" | "UserPromptSubmit", _) => Began::Before,
        _ => return,
    };
    let whose = if ev["own"] == true { ITS_OWN } else { sender };
    let turn = of("turn").filter(|_| event == "UserPromptSubmit").map(|turn| (turn, whose.to_string()));
    push(app, Said::Heard(Heard { key: key.into(), agent, session, path, began, turn, at: now_ms() }));
}

/// Pane `key`'s main agent ended its turn, on its hooks' word or as its screen shows no subagent at work any more.
pub fn turn_ended(app: &Shared, key: &str) {
    if let Some((agent, session, turn, how)) = app.hooks.turn_ended(key) {
        over(app, Some(agent.into()), Some(session), End::Turn(turn, how));
    }
}

fn over(app: &Shared, agent: Option<String>, session: Option<String>, end: End) {
    if let (Some(agent), Some(session)) = (agent, session) {
        push(app, Said::Over(Over { agent, session, end, at: now_ms() }));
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
                Said::Prompted(session, key, at) => led::prompted(tx, led::Place { conversation: Some(session), pane: Some(key) }, *at),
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
            let end = if m.over { End::Turn(m.turn, if m.asks { "asks" } else { "ended" }) } else { End::Begun(m.turn) };
            over(app, Some(m.agent.into()), Some(m.session), end);
        }
    }
}

/// Conversation `number` is at `turn` since `at` (unix ms), which ended as `how` says.
fn turned(tx: &Transaction, number: i64, turn: &str, how: Option<&str>, at: i64) -> Result<(), String> {
    tx.execute("INSERT INTO last_turns (conversation, turn, how, at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO UPDATE SET turn = ?2, how = ?3, at = ?4", (number, turn, how, at)).map_err(sql)?;
    super::looks::turned(tx, number, turn, how, at)
}

/// The turn of conversation `number` ended, or (no `how`) runs unheard: said once, and nothing where a later one was heard
/// to begin.
fn turn_stands(tx: &Transaction, number: i64, turn: &str, how: Option<&str>, at: i64) -> Result<(), String> {
    let last: Option<(String, bool)> = tx.query_row("SELECT turn, how IS NOT NULL FROM last_turns WHERE conversation = ?1", [number], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
    let heard = || tx.query_row("SELECT EXISTS (SELECT 1 FROM conversation_turns WHERE conversation = ?1 AND turn = ?2)", (number, turn), |r| r.get::<_, bool>(0)).map_err(sql);
    let stands = match &last {
        Some((last, ended)) if last == turn => !ended && how.is_some(),
        // one whose beginning was not heard is newer than the last heard of
        Some(_) => !heard()?,
        None => true,
    };
    if stands { turned(tx, number, turn, how, at) } else { Ok(()) }
}

/// The number of the conversation `agent` calls `session`.
fn number(tx: &Transaction, agent: &str, session: &str) -> Result<Option<i64>, String> {
    tx.query_row("SELECT id FROM conversations WHERE agent = ?1 AND session = ?2", (agent, session), |r| r.get(0)).optional().map_err(sql)
}

/// Keeps what ended in a conversation that is known; with its agent, its turn and its subagents' clocks are over.
pub fn ended(tx: &Transaction, o: &Over) -> Result<(), String> {
    let Some(number) = number(tx, &o.agent, &o.session)? else { return Ok(()) };
    match &o.end {
        End::Turn(turn, how) => turn_stands(tx, number, turn, Some(how), o.at),
        End::Begun(turn) => turn_stands(tx, number, turn, None, o.at),
        End::Agent => ["last_turns", "quiet_subs"].iter().try_for_each(|table| tx.execute(&format!("DELETE FROM {table} WHERE conversation = ?1"), [number]).map(drop).map_err(sql)),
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
        turned(tx, number, turn, None, h.at)?;
    }
    Ok(())
}

/// A session of a project, open or closed: its conversations in the order they came to its pane, each with its time there
/// that was the project's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub life: i64,
    pub key: String,
    /// its tmux server is no more: its key names nothing, or another pane
    pub gone: bool,
    pub open: bool,
    /// when it closed, or left; 0 while open
    pub ended_at: i64,
    pub stays: Vec<Stay>,
    pub talks: Vec<Source>,
}

/// A time a session was the project's, [from, to), and its pane's key then.
#[derive(Clone, Debug, PartialEq)]
pub struct Stay {
    pub key: String,
    pub from: i64,
    pub to: i64,
}

impl Stay {
    /// Whether pane `key` was, at `at`, this one.
    pub fn holds(&self, key: &str, at: i64) -> bool {
        self.key == key && (self.from..self.to).contains(&at)
    }
}

impl Session {
    /// Whether what was read of it as it was then is still the project's, and its own: `now` is the same a moment later.
    pub fn stands(&self, now: &Session) -> bool {
        self.life == now.life && self.stays == now.stays
            && self.talks.iter().all(|t| now.talks.iter().any(|n| n.number == t.number && n.spans == t.spans))
    }

    /// What it did from `at` on.
    pub fn after(mut self, at: i64) -> Session {
        self.stays.iter_mut().for_each(|s| s.from = s.from.max(at));
        self.stays.retain(|s| s.from < s.to);
        for t in &mut self.talks {
            t.spans.iter_mut().for_each(|s| s.0 = s.0.max(at));
            t.spans.retain(|s| s.0 < s.1);
        }
        self.talks.retain(|t| !t.spans.is_empty());
        self
    }

    /// Whether conversation `id` was in it at `at`.
    pub fn held(&self, id: &str, at: i64) -> bool {
        self.talks.iter().any(|t| t.session == id && t.spans.iter().any(|(from, to)| (*from..*to).contains(&at)))
    }
}

/// The sessions of `project`, open or closed after `since`, in the order they came.
pub fn sessions(tx: &Transaction, project: &str, since: i64) -> Result<Vec<Session>, String> {
    let mut all: BTreeMap<i64, Session> = BTreeMap::new();
    for (life, key, gone, then, from, to) in rows(tx, "SELECT l.id, l.pane_key, l.gone, s.pane_key, s.began_at, s.ended_at FROM session_stays s JOIN session_lives l ON l.id = s.life WHERE s.project = ?1 ORDER BY s.id", [project],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get::<_, String>(3)?, r.get::<_, i64>(4)?, r.get::<_, Option<i64>>(5)?)))? {
        let s = all.entry(life).or_insert(Session { life, key, gone, ..Session::default() });
        s.stays.push(Stay { key: then, from, to: to.unwrap_or(i64::MAX) });
        (s.open, s.ended_at) = (to.is_none(), to.unwrap_or(0));
    }
    all.retain(|_, s| s.open || s.ended_at >= since);
    let named = named(tx)?;
    let runs: Vec<(Source, Option<i64>, i64)> = rows(tx, "SELECT c.id, c.agent, c.session, c.path, r.life, r.began_at FROM conversation_runs r JOIN conversations c ON c.id = r.conversation
        WHERE c.id IN (SELECT r2.conversation FROM conversation_runs r2 JOIN session_stays s ON s.life = r2.life WHERE s.project = ?1) ORDER BY r.id", [project],
        |r| Ok((Source { number: r.get(0)?, agent: r.get(1)?, session: r.get(2)?, path: r.get(3)?, named: named.clone(), ..Source::default() }, r.get(4)?, r.get(5)?)))?;
    for (i, (talk, life, from)) in runs.iter().enumerate() {
        let Some(session) = life.and_then(|l| all.get_mut(&l)) else { continue };
        let to = runs[i + 1..].iter().find(|next| next.0.number == talk.number).map_or(i64::MAX, |next| next.2);
        let spans = session.stays.iter().map(|s| ((*from).max(s.from), to.min(s.to))).filter(|(a, b)| a < b);
        let i = session.talks.iter().position(|t| t.number == talk.number).unwrap_or_else(|| {
            session.talks.push(talk.clone());
            session.talks.len() - 1
        });
        session.talks[i].spans.extend(spans);
    }
    for s in all.values_mut() {
        s.talks.iter_mut().for_each(|t| joined(&mut t.spans));
        s.talks.retain(|t| !t.spans.is_empty());
    }
    Ok(all.into_values().collect())
}

/// Times in their order, those that meet as one: its pane's key alone changed between.
fn joined(spans: &mut Vec<(i64, i64)>) {
    spans.sort_unstable();
    spans.dedup_by(|next, last| {
        let meets = next.0 <= last.1;
        if meets {
            last.1 = last.1.max(next.1);
        }
        meets
    });
}

/// Of `all`, the session conversation `is` ran in last, with that conversation alone: its time in any of them.
pub fn holding(all: Vec<Session>, is: impl Fn(&Source) -> bool) -> Option<Session> {
    let mut held: Vec<Session> = all.into_iter().filter(|s| s.talks.iter().any(&is)).collect();
    let mut spans: Vec<(i64, i64)> = held.iter().flat_map(|s| s.talks.iter().filter(|t| is(t)).flat_map(|t| t.spans.clone())).collect();
    joined(&mut spans);
    let last = held.iter().enumerate().max_by_key(|(_, s)| s.talks.iter().filter(|t| is(t)).filter_map(|t| t.spans.last()).max().copied()).map(|(i, _)| i)?;
    let mut session = held.swap_remove(last);
    session.talks.retain(is);
    session.talks[0].spans = spans;
    Some(session)
}

/// Claude Code's conversation `session`, all of it.
pub fn talk(tx: &Transaction, session: &str) -> Result<Option<Source>, String> {
    let named = named(tx)?;
    tx.query_row("SELECT id, agent, session, path FROM conversations WHERE agent = 'claude' AND session = ?1", [session],
        |r| Ok(Source { number: r.get(0)?, agent: r.get(1)?, session: r.get(2)?, path: r.get(3)?, named, spans: vec![(0, i64::MAX)], ..Source::default() })).optional().map_err(sql)
}

/// When session `life` came to `project` last, where it was another's before, one deleted since too.
pub fn came_at(tx: &Transaction, project: &str, life: i64) -> Result<Option<i64>, String> {
    tx.query_row("SELECT MIN(began_at) FROM session_stays WHERE life = ?1 AND project = ?2
        AND began_at >= (SELECT MAX(ended_at) FROM session_stays WHERE life = ?1 AND project IS NOT ?2)", (life, project), |r| r.get(0)).map_err(sql)
}

/// The agents' folders of their own that the pool's commands name.
pub fn named(tx: &Transaction) -> Result<Vec<String>, String> {
    let mut all: Vec<String> = rows(tx, "SELECT command FROM agents", [], |r| r.get::<_, String>(0))?.iter().flat_map(|c| named_in(c)).collect();
    all.sort();
    all.dedup();
    Ok(all)
}

/// The Boss's chapters of `project`, the first first: each its conversation, and from when to when it was the chapter.
pub fn chapters(tx: &Transaction, project: &str) -> Result<Vec<(String, i64, i64)>, String> {
    rows(tx, "SELECT session, began_at, ended_at FROM boss_chapters WHERE project = ?1 ORDER BY id", [project],
        |r| Ok((r.get(0)?, r.get::<_, i64>(1)? * 1000, r.get::<_, Option<i64>>(2)?.map_or(i64::MAX, |at| at * 1000 + 999))))
}

/// The Boss's chapter `n` of `project`, the first being 1, and how many there are: its conversation, while it was that and
/// ran in the project.
pub fn chapter(tx: &Transaction, project: &str, n: usize) -> Result<(Option<Session>, usize), String> {
    let all = chapters(tx, project)?;
    let Some((session, from, to)) = n.checked_sub(1).and_then(|i| all.get(i)).cloned() else { return Ok((None, all.len())) };
    let from = from - EARLY_MS;
    // one resumed in the seat, or taken out of it, was elsewhere before or after
    let held = holding(sessions(tx, project, i64::MIN)?, |t| t.session == session).map(|mut held| {
        let spans = &mut held.talks[0].spans;
        spans.iter_mut().for_each(|s| *s = (s.0.max(from), s.1.min(to)));
        spans.retain(|s| s.0 < s.1);
        held
    });
    Ok((held.filter(|h| !h.talks[0].spans.is_empty()), all.len()))
}

/// Who began each of these turns, by their conversation's number, where it was heard.
pub fn senders(tx: &Transaction, asked: &[(i64, Vec<String>)]) -> Result<HashMap<i64, HashMap<String, String>>, String> {
    asked.iter().map(|(number, turns)| {
        let list = serde_json::json!(turns).to_string();
        let of = rows(tx, "SELECT turn, sender FROM conversation_turns WHERE conversation = ?1 AND turn IN (SELECT value FROM json_each(?2))", (number, list), |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok((*number, of.into_iter().collect()))
    }).collect()
}

#[cfg(test)]
#[path = "lives_tests.rs"]
mod tests;
