// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! expect, by a session's own agent or by its project's Boss (`terminum-boss.md` AC-332): makes a mark, moves it, removes it.

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use super::left::{Held, Look};
use super::{drop_it, get, named, of_session, told, turns, watch, Mark, REMOVED};
use crate::app::Shared;
use crate::boss::{journal, lives, notes};
use crate::inputs::now_ms;
use crate::roles::{number, opt};
use crate::tasks::api::store;
use crate::tasks::cron::stamp;
use crate::tasks::ops::{self, sql};

/// How far ahead a mark's time may be, in seconds, and the most characters of what is expected.
const AHEAD: i64 = 30 * 24 * 3600;
const WHAT: usize = 200;

const NO_PROJECT: &str = "Not kept: this session is in no project of terminum's, so nobody would read it. Go on without it.";

/// Whose call makes a mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum By {
    /// the main agent of the session itself
    Session,
    /// the Boss of its project
    Boss,
}

impl By {
    pub(super) fn of(word: &str) -> By {
        if word == "boss" { By::Boss } else { By::Session }
    }

    pub(super) fn word(self) -> &'static str {
        match self { By::Session => "session", By::Boss => "boss" }
    }

    pub(super) fn whose(self) -> &'static str {
        match self { By::Session => "the session", By::Boss => "you" }
    }
}

/// The session a call is on.
pub(crate) struct Of {
    /// its pane
    pub key: String,
    pub title: String,
    /// its number, where the caller knows it: the pane may have another's meanwhile
    pub life: Option<i64>,
}

/// expect of `by`, on `session`; none: the call names a mark alone. `project`: the Boss's. `row`: its row of the journal,
/// ended with the call (AC-321).
pub(crate) async fn expect(app: &Shared, by: By, project: Option<String>, session: Option<Of>, args: &Value, row: Option<i64>) -> Result<String, String> {
    let now = ops::now();
    if let Some(id) = number(args, "mark", 1..=i64::MAX)? {
        let change = Change::of(args, now)?;
        lives::caught_up(app).await?;                              // the turn a session moves its mark in
        return store(app, move |tx| {
            let life = session.as_ref().map(|of| place(tx, &of.key)).transpose()?.flatten();
            changed(tx, (by, project.as_deref(), life), id, &change, row, now)
        }).await;
    }
    if opt(args, "remove").is_some() {
        return Err("mark is required with remove: the number of the mark that leaves.".into());
    }
    let what = crate::sent::redact(&journal::line(args["what"].as_str().unwrap_or_default(), usize::MAX));
    match what.chars().count() {
        0 => return Err("what is required: what runs on, in a line.".into()),
        1..=WHAT => {}
        most => return Err(format!("what is {most} characters, at most {WHAT}: say in a line what runs on.")),
    }
    let until = until(args, now)?;
    let of = session.ok_or("session is required: the session whose process it is, as list_sessions names it.")?;
    let pids: Option<Vec<String>> = args["pids"].as_array().map(|all| all.iter().map(|pid| pid.as_str().map_or_else(|| pid.to_string(), str::to_string)).collect());
    lives::caught_up(app).await?;
    let (of, was) = store(app, move |tx| stands(tx, &of, project.as_deref(), by).map(|was| (of, was))).await?;
    let (look, pane) = match app.tmux.resolve(&of.key) {
        // a host's own call has its link's few seconds, whatever its `ps` takes
        Some((server, pane)) if by == By::Session && !server.is_local() => (tokio::time::timeout(crate::links::REQUEST_MOST / 2, watch::seen(app, &server, now_ms())).await.unwrap_or(None), pane),
        Some((server, pane)) => (watch::seen(app, &server, now_ms()).await, pane),
        None => (None, String::new()),
    };
    store(app, move |tx| {
        // what was seen is that session's, at that turn
        if stands(tx, &of, Some(&was.1), by).ok().as_ref() != Some(&was) {
            return Err(MOVED.into());
        }
        let (life, there, turn) = was;
        let root = look.as_ref().and_then(|look| Some((look.as_ref(), look.roots.get(&pane)?.as_str())));
        let held = match root {
            Some((look, root)) => chosen(tx, look, root, (&there, life), by, pids.as_deref())?,
            None => Vec::new(),
        };
        let (conversation, turn) = turn.unzip();
        tx.execute("INSERT INTO expected (project, life, title, what, until, by, procs, made_at, conversation, turn) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            (&there, life, journal::line(&of.title, WHAT), &what, until, by.word(), json!(held).to_string(), now_ms(), conversation, turn)).map_err(sql)?;
        let id = tx.last_insert_rowid();
        let kept = match named(&held) {
            Some(runs) => format!("Kept as mark {id} until {}: it holds {runs}.", stamp(until)),
            None => format!("Kept as mark {id} until {}, by its time alone: {}.", stamp(until), if root.is_some() { "no process that was left running after a turn was found" } else { "terminumd could not read this session's processes" }),
        };
        ended(tx, &get(tx, id)?.ok_or("The mark was not kept: call expect again.")?, by, "Process expected", &kept, row, now)?;
        let tells = if held.is_empty() { "Only that time's coming tells" } else { "The end of the last of them, and that time's coming, each tell" };
        let whom = if by == By::Boss { "you" } else { "the project's Boss" };
        Ok(format!("{kept} {tells} {whom}. The clock is terminum's, now {}. expect {{mark: \"{id}\", until}} moves it, expect {{mark: \"{id}\", remove: \"yes\"}} removes it.", stamp(now)))
    }).await
}

fn until(args: &Value, now: i64) -> Result<i64, String> {
    let until = notes::due_at("until", opt(args, "until").ok_or("until is required: when it should be over, \"18:00\" or \"2027-01-04 12:00\".")?, now)?;
    if until - now > AHEAD { Err(format!("until is at most 30 days ahead, {}: move the mark when that comes.", stamp(now + AHEAD))) } else { Ok(until) }
}

const MOVED: &str = "Not kept: the session closed, moved or went on to another turn meanwhile. Call expect again.";

/// A turn: its conversation's number, and its own name.
type Turn = (i64, String);

/// The session `of` a call in `project` (none: the one it is in), its project, and the turn a mark of `by` quiets there now.
fn stands(tx: &Transaction, of: &Of, project: Option<&str>, by: By) -> Result<(i64, String, Option<Turn>), String> {
    let (life, there) = place(tx, &of.key)?.filter(|(life, there)| project.is_none_or(|p| p == there) && of.life.is_none_or(|l| l == *life)).ok_or(NO_PROJECT)?;
    let turn = quiets(tx, life, by)?;
    Ok((life, there, turn))
}

/// The session in pane `key`, and the project it is in.
fn place(tx: &Transaction, key: &str) -> Result<Option<(i64, String)>, String> {
    tx.query_row("SELECT l.id, s.project FROM session_stays s JOIN session_lives l ON l.id = s.life WHERE l.pane_key = ?1 AND l.gone = 0 AND s.ended_at IS NULL AND s.project IS NOT NULL", [key],
        |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)
}

/// The processes a new mark of session `life` in `project` holds: those of `pids`, or all its agent left, that no other
/// mark of it holds.
pub(super) fn chosen(tx: &Transaction, look: &Look, root: &str, (project, life): (&str, i64), by: By, pids: Option<&[String]>) -> Result<Vec<Held>, String> {
    let marks = of_session(tx, project, life)?;
    let holder = |p: &Held| marks.iter().find(|m| m.held.iter().any(|h| h.pid == p.pid && look.runs(h)));
    let left = look.left(root, &turns(tx, project, life)?, &marks.iter().flat_map(|m| &m.held).collect::<Vec<_>>());
    let Some(pids) = pids else {
        return Ok(left.into_iter().flat_map(|l| l.all).collect());
    };
    let mut held: Vec<Held> = Vec::new();
    for pid in pids {
        let named = look.named_by(root, pid)?;
        if let Some(mark) = holder(&named[0]) {
            return Err(format!("Process {pid} is held by mark {}: move that one, or remove it first.", mark.id));
        }
        if by == By::Boss && !left.iter().any(|l| l.all.iter().any(|p| p.pid == *pid)) {
            return Err(format!("Process {pid} is none that the session's agent left running: get_session names those."));
        }
        held.extend(named.into_iter().filter(|p| holder(p).is_none()));
    }
    held.sort_by(|a, b| (a.start, &a.pid).cmp(&(b.start, &b.pid)));
    held.dedup_by(|a, b| a.pid == b.pid);
    Ok(held)
}

/// The turn a mark of session `life` quiets: the one its own agent makes it in; the Boss marks what the last one left. None of
/// a conversation that went on in another session.
fn quiets(tx: &Transaction, life: i64, by: By) -> Result<Option<Turn>, String> {
    tx.query_row("SELECT t.conversation, t.turn FROM last_turns t JOIN conversation_runs r ON r.conversation = t.conversation WHERE r.id = (SELECT max(id) FROM conversation_runs WHERE life = ?1)
        AND NOT EXISTS (SELECT 1 FROM conversation_runs o WHERE o.conversation = r.conversation AND o.id > r.id) AND (t.how IS NULL) = ?2", (life, by == By::Session), |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)
}

/// What a call does to a mark that stands.
enum Change {
    Until(i64),
    Remove,
}

impl Change {
    fn of(args: &Value, now: i64) -> Result<Change, String> {
        match (opt(args, "until").is_some(), opt(args, "remove")) {
            _ if ["what", "pids"].iter().any(|name| !args[*name].is_null()) => Err("mark goes with until, which moves it, or remove: another process, or other words, are a mark of their own.".into()),
            (true, None) => until(args, now).map(Change::Until),
            (false, Some("yes")) => Ok(Change::Remove),
            _ => Err("mark goes with one of until, which moves it, and remove: \"yes\".".into()),
        }
    }
}

/// `by` changes mark `id`, a session's own agent one of its session `life`, the Boss one of its `project`.
fn changed(tx: &Transaction, (by, project, life): (By, Option<&str>, Option<(i64, String)>), id: i64, change: &Change, row: Option<i64>, now: i64) -> Result<String, String> {
    let its = |m: &Mark| project.is_none_or(|p| p == m.project) && life.as_ref().map_or(by == By::Boss, |(life, _)| *life == m.life);
    let mark = get(tx, id)?.filter(its).ok_or_else(|| format!("No mark {id} stands {}.", if by == By::Boss { "there" } else { "in this session" }))?;
    if let Some(over) = mark.over {
        return Err(format!("Mark {id} ended {}: its process is over.", stamp(over / 1000)));
    }
    let (what, words) = match change {
        Change::Remove => {
            drop_it(tx, &mark)?;
            (REMOVED, format!("Mark {id} removed."))
        }
        Change::Until(until) => {
            // moved in a turn of the session's own, it is what that turn leaves too
            let (conversation, turn) = (if by == By::Session { quiets(tx, mark.life, by)? } else { None }).unzip();
            tx.execute("UPDATE expected SET until = ?2, past_at = NULL, conversation = coalesce(?3, conversation), turn = coalesce(?4, turn) WHERE id = ?1", (id, until, conversation, turn)).map_err(sql)?;
            ("Expected process: mark moved", format!("Mark {id} stands until {}.", stamp(*until)))
        }
    };
    ended(tx, &mark, by, what, &words, row, now)?;
    Ok(words)
}

/// The call's end in the journal: in the Boss's own `row`, else in one of `mark`'s.
fn ended(tx: &Transaction, mark: &Mark, by: By, what: &str, words: &str, row: Option<i64>, now: i64) -> Result<(), String> {
    match (by, row) {
        (By::Boss, Some(row)) => journal::done(tx, row, words, None, now),
        (By::Boss, None) => Ok(()),
        (By::Session, _) => told(tx, mark, what, words, now),
    }
}
