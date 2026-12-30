// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What the Boss's reading tools share (`terminum-boss.md` AC-330): the session, the turn and the time a call names, the
//! machine its transcripts are asked of, and how an answer is said.

use std::collections::HashMap;

use rusqlite::Transaction;
use serde_json::{json, Map, Value};

use super::{arg, opt, Actor, DATA};
use crate::app::Shared;
use crate::boss::lives::{self, Session, KEPT_MS};
use crate::files::Refused;
use crate::inputs::now_ms;
use crate::tasks::api::store;
use crate::tasks::ops::rows;
use crate::transcript::ask::{Answer, Ask, Request};
use crate::transcript::rows::Place;
use crate::transcript::turns::{Since, Source};
use crate::transcript::words::Of;
use crate::transcript::Kind;

/// The name the seat's own past is read by.
pub(super) const SEAT: &str = "seat";
pub(super) const NO_TRANSCRIPT: &str = "its agent reports no transcript";
/// Of an Agent of another build.
pub(super) const OTHER_ANSWER: &str = "its host answered something else";

/// A session named in a call: one of the project's, or a chapter of the seat's.
#[derive(Clone)]
pub(super) struct Asked {
    /// as the caller named it
    pub name: String,
    pub session: Session,
    /// the seat's own, whose Dispatcher is terminumd itself
    pub seat: bool,
}

impl Asked {
    /// The conversation it was asked for by.
    pub fn number(&self) -> Option<i64> {
        self.name.strip_prefix('c').and_then(|n| n.parse().ok())
    }
}

/// The machine pane `key` runs on: this one for a chapter whose pane is no more, as a seat is always here.
pub(super) fn host_of(key: &str) -> &str {
    crate::tmux::parse_key(key).map_or("local", |(host, ..)| host)
}

/// What of a machine's transcripts `ask` names, read where pane `key` runs.
pub(super) async fn read(app: &Shared, key: &str, ask: Ask) -> Result<Answer, String> {
    asks(app, key, Request::new(ask)).await
}

pub(super) async fn asks(app: &Shared, key: &str, request: Request) -> Result<Answer, String> {
    let host = host_of(key);
    if host == "local" {
        return crate::http::off(move || Ok(request.answer())).await;
    }
    crate::remote::transcript(app, host, &request).await.map_err(|error| {
        tracing::info!(event = "boss.host_silent", host, %error);
        format!("its host {host} does not answer: {error}")
    })
}

/// What was read of a turn's last words.
#[derive(Debug, PartialEq)]
pub(crate) enum LastWords {
    Said(String),
    /// not there, or not whole: its agent may write them a moment after its hook
    NotYet,
    /// the transcript has none, or was not read: this says which
    None(String),
}

/// How long after a turn's end its words may come yet, ms.
const WRITTEN: i64 = 60_000;

/// The last words of the turn `of` that ended in `source`'s conversation, read where pane `key` runs.
pub(crate) async fn words(app: &Shared, key: &str, source: Source, of: Of) -> LastWords {
    let late = crate::inputs::now_ms() - of.at >= WRITTEN / crate::dispatcher::scale();
    let said = match read(app, key, Ask::Words(source, of)).await {
        Ok(Answer::Words(said)) => said.map_err(|e| (why(&e), matches!(e, Refused::Outside))),
        Ok(_) => Err((OTHER_ANSWER.into(), true)),
        Err(error) => Err((error, false)),
    };
    match said {
        Ok(Some(words)) if words.last || late => LastWords::Said(words.text),
        Err((why, stays)) if stays || late => LastWords::None(why),
        Ok(None) if late => LastWords::None("its transcript has none of that turn".into()),
        _ => LastWords::NotYet,
    }
}

/// Why a transcript was not read, after its session's or conversation's name.
pub(super) fn why(r: &Refused) -> String {
    match r {
        Refused::Gone => "its transcript is not there: its agent has written none yet, or removed it".into(),
        Refused::Outside => "its transcript lies outside its agent's own folder".into(),
        Refused::Unread(e) => format!("its transcript could not be read: {e}"),
    }
}

/// Why nothing is said of the history of `name`, a session or a conversation.
pub(super) fn no_history(name: &str, why: &str) -> String {
    format!("No history for {name}: {why}.")
}

/// `at` (unix ms) as this machine's clock reads it.
pub(super) fn when(at: i64) -> String {
    crate::tasks::cron::stamp(at.div_euclid(1000))
}

/// The same with its second.
pub(super) fn when_exact(at: i64) -> String {
    crate::tasks::cron::stamp_seconds(at.div_euclid(1000))
}

/// The session `args` names, open or closed in the last 30 days: by its full name, its pane's number where one alone, or one
/// open one, has it, or a conversation's (c41) of it; "seat" with a chapter's number: the Boss's own past.
pub(super) fn asked(tx: &Transaction, project: &str, args: &Value) -> Result<Asked, String> {
    let name = arg(args, "session")?.to_string();
    if name == SEAT {
        let n = super::number(args, "chapter", 1..=1_000_000)?.unwrap_or(0) as usize;
        let (session, all) = lives::chapter(tx, project, n)?;
        let Some(session) = session else {
            return Err(if (1..=all).contains(&n) { no_history(&format!("chapter {n}"), NO_TRANSCRIPT) } else { format!("chapter is required: the Boss's chapters are 1 to {all}.") });
        };
        return Ok(Asked { name: format!("chapter {n}"), session: Session { open: false, ..session }, seat: true });
    }
    let mut all = lives::sessions(tx, project, now_ms() - KEPT_MS)?;
    if let Some(number) = name.strip_prefix('c').and_then(|n| n.parse::<i64>().ok()) {
        all = lives::holding(all, |t| t.number == number).into_iter().collect();
    } else {
        all.retain(|s| !s.gone && (s.key == name || s.key.strip_suffix(name.as_str()).is_some_and(|rest| name.starts_with('%') && rest.ends_with(':'))));
        if all.iter().filter(|s| s.open).count() == 1 {
            all.retain(|s| s.open);                          // closed ones of that number are named by their conversation
        }
        if all.len() > 1 {
            return Err(format!("{name} is a pane of {} servers: name it in full, as list_sessions does.", all.len()));
        }
    }
    let session = all.pop().ok_or_else(|| format!("{name} is outside your project."))?;
    let seat = is_seat(tx, &session)?;
    Ok(Asked { name, session, seat })
}

/// Whether the pane of `s` is a Boss's seat, not only one of its number.
pub(super) fn is_seat(tx: &Transaction, s: &Session) -> Result<bool, String> {
    Ok(!s.gone && crate::boss::seat::in_pane(tx, &s.key)?.is_some())
}

/// Says that what was read of `name` is not what it is now: one may move, close, or its conversation go on elsewhere, while
/// its transcript is read.
pub(super) fn moved(name: &str) -> String {
    format!("{name} moved, closed or went on in another pane while it was read: ask again.")
}

/// Refuses what was read of `was`, that `args` named, once that is not the project's as it was.
pub(super) fn stands(tx: &Transaction, project: &str, args: &Value, was: &Asked) -> Result<(), String> {
    match asked(tx, project, args) {
        Ok(now) if was.session.stands(&now.session) => Ok(()),
        _ => Err(moved(&was.name)),
    }
}

/// Of a turn, an item or a typed message: its conversation in the session asked for.
pub(super) fn talk<'a>(asked: &'a Asked, id: &str) -> Result<(&'a Source, Place), String> {
    let (number, place) = Place::of_id(id).ok_or_else(|| format!("{id:?} is no turn's or item's ID: get_history and search_history give them."))?;
    let talk = asked.session.talks.iter().find(|t| t.number == number).ok_or_else(|| format!("{id} is not of {}.", asked.name))?;
    Ok((talk, place))
}

/// A time as a call gives it: how long ago (24h, 90m, 7d), or this machine's day, or day and minute.
pub(super) fn time(field: &str, s: &str) -> Result<i64, String> {
    let bad = || format!("{field}: how long ago (90m, 24h, 7d), or a time (2026-12-28, 2026-12-28 14:00)");
    if let Some((n, unit)) = s.char_indices().last().and_then(|(i, c)| Some((s[..i].parse::<i64>().ok().filter(|n| (0..=100_000).contains(n))?, c))) {
        let ms = match unit { 'm' => 60_000, 'h' => 3_600_000, 'd' => 86_400_000, 'w' => 7 * 86_400_000, _ => 0 };
        if ms > 0 {
            return Ok(now_ms() - n * ms);
        }
    }
    crate::tasks::cron::unix(s).map(|t| t * 1000).ok_or_else(bad)
}

/// How far the Boss read a conversation, and when the last ended turn it was given was over.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Cursor {
    pub since: Since,
    pub at: i64,
    /// when the Boss was there
    pub read_at: i64,
}

impl Cursor {
    /// How far the main agent's transcript was read.
    pub fn main(&self) -> u64 {
        self.since.places.get("").copied().unwrap_or(0)
    }

    /// The least far of two panes' cursors, in each file: what one passed over as not its own, the other may have to give.
    fn least(self, other: Cursor) -> Cursor {
        let (mut on, mut far) = if other.main() < self.main() { (other, self) } else { (self, other) };
        on.read_at = on.read_at.min(far.read_at);
        on.since.places.retain(|sub, at| {
            let Some(its) = far.since.places.get(sub) else { return false };
            if its < at {
                *at = *its;
                match far.since.within.remove(sub) {
                    Some(turn) => on.since.within.insert(sub.clone(), turn),
                    None => on.since.within.remove(sub),
                };
            }
            true
        });
        on
    }
}

/// The Boss's cursors in the conversations of pane `life`, by their numbers.
pub(super) fn cursors_in(tx: &Transaction, project: &str, life: i64) -> Result<HashMap<i64, Cursor>, String> {
    let all: Vec<(i64, String, i64, i64)> = rows(tx, "SELECT conversation, place, at, read_at FROM boss_reads WHERE project = ?1 AND life = ?2", (project, life), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    Ok(all.into_iter().map(|(n, place, at, read_at)| (n, Cursor { since: Since { again: true, ..serde_json::from_str(&place).unwrap_or_default() }, at, read_at })).collect())
}

/// The cursors a reading of `asked` begins at. One asked for by its number ran in several `panes`, each with its own: the
/// least far of theirs in each file, so that nothing is passed over that was read in none.
pub(super) fn cursors(tx: &Transaction, project: &str, asked: &Asked) -> Result<HashMap<i64, Cursor>, String> {
    let Some(number) = asked.number() else { return cursors_in(tx, project, asked.session.life) };
    let (mut least, mut unread): (Option<Cursor>, Option<i64>) = (None, None);
    for (life, heard) in panes(tx, project, number)? {
        match cursors_in(tx, project, life)?.remove(&number) {
            Some(c) => least = Some(match least { Some(l) => l.least(c), None => c }),
            None => unread = Some(unread.map_or(heard, |at| at.min(heard))),
        }
    }
    // what was read of one pane was read past the lines of another it had come to by then
    Ok(least.filter(|c| unread.is_none_or(|heard| heard >= c.read_at)).map(|c| (number, c)).into_iter().collect())
}

/// The panes of `project` conversation `number` ran in, and when that was first heard.
pub(super) fn panes(tx: &Transaction, project: &str, number: i64) -> Result<Vec<(i64, i64)>, String> {
    rows(tx, "SELECT r.life, MIN(r.heard_at) FROM conversation_runs r WHERE r.conversation = ?2 AND EXISTS (SELECT 1 FROM session_stays s WHERE s.life = r.life AND s.project = ?1) GROUP BY r.life", (project, number), |r| Ok((r.get(0)?, r.get(1)?)))
}

/// A row without what is empty: an answer is read by a model.
pub(super) fn kept(v: Value) -> Value {
    let Value::Object(all) = v else { return v };
    Value::Object(all.into_iter().filter(|(_, v)| !(v.is_null() || *v == json!("") || *v == json!([]) || *v == json!(0) || *v == json!(false))).collect::<Map<_, _>>())
}

pub(super) fn data(v: &Value) -> String {
    format!("{DATA}\n{v}")
}

/// The kinds a call narrows to: their names, apart by commas or spaces.
pub(super) fn kinds(args: &Value) -> Result<Vec<Kind>, String> {
    opt(args, "kinds").map_or(Ok(Vec::new()), |list| list.split([',', ' ']).filter(|k| !k.is_empty()).map(|k| {
        serde_json::from_value(json!(k)).map_err(|_| format!("kinds: of prompt, answer, tool_call, tool_result, subagent_start, subagent_end, compaction; not {k:?}"))
    }).collect())
}

pub(super) async fn one(app: &Shared, actor: &Actor, args: &Value) -> Result<Asked, String> {
    let (project, args) = (actor.project.clone(), args.clone());
    store(app, move |tx| asked(tx, &project, &args)).await
}

/// What was read of `asked`, that `args` named, is given only while that is still the project's.
pub(super) async fn still(app: &Shared, actor: &Actor, args: &Value, asked: Asked) -> Result<Asked, String> {
    let (project, args) = (actor.project.clone(), args.clone());
    lives::caught_up(app).await?;
    store(app, move |tx| stands(tx, &project, &args, &asked).map(|()| asked)).await
}

/// Of an ID whose line is not there, or not the project's to read: the two are said alike.
pub(super) fn gone(id: &str) -> String {
    format!("{id} is not there: its transcript changed, or it is of a time the session was not your project's.")
}
