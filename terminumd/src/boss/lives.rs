// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Which of a machine's transcripts are a project's to read, and from when to when (`terminum-boss.md` AC-330): each
//! pane's time in each project, as the session list's projects are written, and each conversation's time in each pane, as
//! its agent's hooks say. A conversation is where it was heard last, so one resumed in another pane leaves the first.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::{OptionalExtension, Transaction};
use serde_json::Value;

use crate::app::Shared;
use crate::tasks::api::store;
use crate::tasks::ops::{rows, sql};
use crate::tasks::projects::Saved;
use crate::transcript::ask::now_ms;
use crate::transcript::place::named_in;
use crate::transcript::turns::Source;

/// What is known of a session stays this long after it closed.
pub const KEPT_MS: i64 = 30 * 86_400_000;
/// A resumed conversation's first prompt may be written this long before its hook is heard, and a new pane's agent may
/// speak this long before its project is written.
const EARLY_MS: i64 = 2000;

/// Who began a turn its agent began itself: a wakeup, a background task's end.
pub const ITS_OWN: &str = "agent";

/// A tmux server made again from its checkpoint: its keys' start, and its panes' old IDs with their new ones.
pub type Restored = (String, Vec<(String, String)>);

/// The panes' stays follow the projects about to be written, in that write's transaction: before it, while the store
/// still holds the servers as they were (`panes_moved`), and after it (`settled`).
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
    // one made again is another server too: its panes are told apart above
    for (prefix, identity) in saved.servers.iter().filter(|(prefix, _)| saved.restored.iter().all(|(made, _)| made != *prefix)) {
        let was: Option<String> = tx.query_row("SELECT terminum_id FROM servers WHERE start = ?1", [prefix], |r| r.get(0)).optional().map_err(sql)?;
        if was.is_some_and(|was| was != *identity) {
            for (id, _) in living(tx)?.into_iter().filter(|(_, key)| key.starts_with(prefix.as_str())) {
                tx.execute("UPDATE session_lives SET gone = 1 WHERE id = ?1", [id]).map_err(sql)?;
            }
        }
    }
    Ok(())
}

fn living(tx: &Transaction) -> Result<Vec<(i64, String)>, String> {
    rows(tx, "SELECT id, pane_key FROM session_lives WHERE gone = 0", [], |r| Ok((r.get(0)?, r.get(1)?)))
}

/// Ends the stays that are over and begins the new ones: nothing is written when nothing moved.
pub fn settled(tx: &Transaction, saved: &Saved, now: i64) -> Result<(), String> {
    let members = || saved.list.iter().flat_map(|p| p.members.iter().map(|key| (key.as_str(), p.id.as_str())));
    let of: HashMap<&str, &str> = members().collect();
    let open: Vec<(i64, i64, String, String, bool)> = rows(tx, "SELECT s.id, l.id, l.pane_key, s.project, l.gone FROM session_stays s JOIN session_lives l ON l.id = s.life WHERE s.ended_at IS NULL", [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
    let mut there: HashSet<&str> = HashSet::new();
    let mut moved = false;
    for (stay, life, key, project, gone) in &open {
        let now_in = of.get(key.as_str()).filter(|_| !gone);
        if now_in == Some(&project.as_str()) {
            there.insert(key);
            continue;
        }
        moved = true;
        tx.execute("UPDATE session_stays SET ended_at = ?2 WHERE id = ?1", (stay, now)).map_err(sql)?;
        if now_in.is_some() {
            left(tx, project, *life)?;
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
        tx.execute("INSERT INTO session_stays (life, project, began_at) VALUES (?1, ?2, ?3)", (life, project, from)).map_err(sql)?;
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

/// What closed before `then` goes.
fn forget(tx: &Transaction, then: i64) -> Result<(), String> {
    tx.execute("DELETE FROM session_lives WHERE NOT EXISTS (SELECT 1 FROM session_stays s WHERE s.life = session_lives.id AND (s.ended_at IS NULL OR s.ended_at >= ?1))", [then]).map_err(sql)?;
    of_no_pane(tx).map(drop)
}

/// A conversation goes with its last pane, but a Boss's own chapters: how many went.
pub fn of_no_pane(tx: &Transaction) -> Result<usize, String> {
    tx.execute("DELETE FROM conversations WHERE NOT EXISTS (SELECT 1 FROM conversation_runs r WHERE r.conversation = conversations.id AND r.life IS NOT NULL)
                AND NOT EXISTS (SELECT 1 FROM boss_chapters c WHERE c.session = conversations.session)", []).map_err(sql)
}

/// How a conversation comes to be heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Began {
    /// it starts with this session: a start, a clear
    Anew,
    /// it began before, here or elsewhere: a resume, or a copy of another
    Before,
    /// nobody said: its first event heard is a later one
    Unsaid,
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

/// A main agent's hook that names its conversation and its transcript: kept in the order the hooks came. `sender`: whose
/// its prompt is, unless the agent's own.
pub fn hook(app: &Shared, key: &str, ev: &Value, sender: &str) {
    let of = |k: &str| ev[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let (Some(agent), Some(session), Some(path), Some(event)) = (of("agent"), of("session"), of("transcript"), ev["event"].as_str()) else { return };
    let began = match (event, ev["source"].as_str()) {
        ("SessionStart", Some("startup" | "clear")) => Began::Anew,
        ("SessionStart", Some("resume" | "fork")) => Began::Before,
        ("SessionStart" | "UserPromptSubmit", _) => Began::Unsaid,
        _ => return,
    };
    let whose = if ev["own"] == true { ITS_OWN } else { sender };
    let turn = of("turn").filter(|_| event == "UserPromptSubmit").map(|turn| (turn, whose.to_string()));
    app.boss.talks.lock().push(Heard { key: key.into(), agent, session, path, began, turn, at: now_ms() });
    let app = app.clone();
    tokio::spawn(async move {
        let a = app.clone();
        // taken in the store's turn: two of these may come to it in any order
        let kept = store(&app, move |tx| std::mem::take(&mut *a.boss.talks.lock()).iter().try_for_each(|h| heard(tx, h))).await;
        if let Err(error) = kept {
            tracing::warn!(event = "boss.talks", %error);
        }
    });
}

/// Keeps where conversation `h` runs, and who began its turn.
pub fn heard(tx: &Transaction, h: &Heard) -> Result<(), String> {
    let life: Option<i64> = tx.query_row("SELECT l.id FROM session_lives l WHERE l.pane_key = ?1 AND l.gone = 0
        AND EXISTS (SELECT 1 FROM session_stays s WHERE s.life = l.id AND s.ended_at IS NULL)", [&h.key], |r| r.get(0)).optional().map_err(sql)?;
    let known: Option<i64> = tx.query_row("SELECT id FROM conversations WHERE agent = ?1 AND session = ?2", (&h.agent, &h.session), |r| r.get(0)).optional().map_err(sql)?;
    let number = match (known, life) {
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
    let run = match (last, h.began) {
        (Some(last), _) if last == life => None,
        (None, Began::Anew) => Some((0, None)),
        (None, Began::Unsaid) => Some((0, Some(h.at))),
        _ => Some((h.at - EARLY_MS, None)),
    };
    if let Some((from, heard)) = run {
        tx.execute("INSERT INTO conversation_runs (conversation, life, began_at, heard_at) VALUES (?1, ?2, ?3, ?4)", (number, life, from, heard)).map_err(sql)?;
    }
    if let (Some((turn, sender)), Some(_)) = (&h.turn, life) {
        tx.execute("INSERT INTO conversation_turns (conversation, turn, sender) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING", (number, turn, sender)).map_err(sql)?;
    }
    Ok(())
}

/// A session of a project, open or closed: its conversations in the order they came to its pane, each with its time there
/// that was the project's.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub life: i64,
    pub key: String,
    /// its tmux server is no more: its key names nothing, or another pane
    pub gone: bool,
    pub open: bool,
    /// when it closed, or left; 0 while open
    pub ended_at: i64,
    /// when it was the project's: [from, to)
    pub stays: Vec<(i64, i64)>,
    pub talks: Vec<Source>,
}

/// The sessions of `project`, open or closed after `since`, in the order they came.
pub fn sessions(tx: &Transaction, project: &str, since: i64) -> Result<Vec<Session>, String> {
    let mut all: BTreeMap<i64, Session> = BTreeMap::new();
    for (life, key, gone, from, to) in rows(tx, "SELECT l.id, l.pane_key, l.gone, s.began_at, s.ended_at FROM session_stays s JOIN session_lives l ON l.id = s.life WHERE s.project = ?1 ORDER BY s.id", [project],
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?, r.get::<_, i64>(3)?, r.get::<_, Option<i64>>(4)?)))? {
        let s = all.entry(life).or_insert(Session { life, key, gone, open: false, ended_at: 0, stays: Vec::new(), talks: Vec::new() });
        s.stays.push((from, to.unwrap_or(i64::MAX)));
        (s.open, s.ended_at) = (to.is_none(), to.unwrap_or(0));
    }
    all.retain(|_, s| s.open || s.ended_at >= since);
    let named = named(tx)?;
    let runs: Vec<(Source, Option<i64>, i64, Option<i64>)> = rows(tx, "SELECT c.id, c.agent, c.session, c.path, r.life, r.began_at, r.heard_at FROM conversation_runs r JOIN conversations c ON c.id = r.conversation
        WHERE c.id IN (SELECT r2.conversation FROM conversation_runs r2 JOIN session_stays s ON s.life = r2.life WHERE s.project = ?1) ORDER BY r.id", [project],
        |r| Ok((Source { number: r.get(0)?, agent: r.get(1)?, session: r.get(2)?, path: r.get(3)?, named: named.clone(), ..Source::default() }, r.get(4)?, r.get(5)?, r.get(6)?)))?;
    for (i, (talk, life, from, heard)) in runs.iter().enumerate() {
        let Some(session) = life.and_then(|l| all.get_mut(&l)) else { continue };
        let to = runs[i + 1..].iter().find(|next| next.0.number == talk.number).map_or(i64::MAX, |next| next.2);
        let spans = session.stays.iter().map(|(a, b)| (*from.max(a), to.min(*b))).filter(|(a, b)| a < b);
        match session.talks.iter_mut().find(|t| t.number == talk.number) {
            Some(known) => known.spans.extend(spans),
            None => session.talks.push(Source { spans: spans.collect(), heard: *heard, ..talk.clone() }),
        }
    }
    for s in all.values_mut() {
        s.talks.retain(|t| !t.spans.is_empty());
    }
    Ok(all.into_values().collect())
}

/// The agents' folders of their own that the pool's commands name.
pub fn named(tx: &Transaction) -> Result<Vec<String>, String> {
    let mut all: Vec<String> = rows(tx, "SELECT command FROM agents", [], |r| r.get::<_, String>(0))?.iter().flat_map(|c| named_in(c)).collect();
    all.sort();
    all.dedup();
    Ok(all)
}

/// The Boss's chapter `n` of `project`, the first being 1, and how many there are: its conversation, all of it its own.
pub fn chapter(tx: &Transaction, project: &str, n: usize) -> Result<(Option<Source>, usize), String> {
    let all: Vec<String> = rows(tx, "SELECT session FROM boss_chapters WHERE project = ?1 ORDER BY id", [project], |r| r.get(0))?;
    let Some(session) = n.checked_sub(1).and_then(|i| all.get(i)) else { return Ok((None, all.len())) };
    let named = named(tx)?;
    let source = tx.query_row("SELECT id, agent, session, path FROM conversations WHERE session = ?1", [session],
        |r| Ok(Source { number: r.get(0)?, agent: r.get(1)?, session: r.get(2)?, path: r.get(3)?, spans: vec![(0, i64::MAX)], named, ..Source::default() })).optional().map_err(sql)?;
    Ok((source, all.len()))
}

/// Who began each of `turns` of conversation `number`, where it was heard.
pub fn senders(tx: &Transaction, number: i64, turns: &[String]) -> Result<HashMap<String, String>, String> {
    let list = serde_json::json!(turns).to_string();
    Ok(rows(tx, "SELECT turn, sender FROM conversation_turns WHERE conversation = ?1 AND turn IN (SELECT value FROM json_each(?2))", (number, list), |r| Ok((r.get(0)?, r.get(1)?)))?.into_iter().collect())
}

#[cfg(test)]
#[path = "lives_tests.rs"]
mod tests;
