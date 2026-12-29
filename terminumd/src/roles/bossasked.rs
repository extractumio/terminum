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
use crate::transcript::Kind;

/// The name the seat's own past is read by.
pub(super) const SEAT: &str = "seat";
pub(super) const NO_TRANSCRIPT: &str = "its agent reports no transcript";
/// Of an Agent of another build.
pub(super) const OTHER_ANSWER: &str = "its host answered something else";

/// A session named in a call: one of the project's, or a chapter of the seat's.
pub(super) struct Asked {
    /// as the caller named it
    pub name: String,
    pub session: Session,
    /// the seat's own, whose Dispatcher is terminumd itself
    pub seat: bool,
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

/// The session `args` names, open or closed in the last 30 days: by its full name, its pane's number where one alone has
/// it, or a conversation's (c41) of it; "seat" with a chapter's number: the Boss's own past.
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

/// What of its sessions is the project's at this moment: one may move, or its conversation go on elsewhere, while its
/// transcript is read.
pub(super) struct Own(pub Vec<Session>);

impl Own {
    pub(super) fn now(tx: &Transaction, project: &str) -> Result<Own, String> {
        lives::sessions(tx, project, i64::MIN).map(Own)
    }

    /// Whether what happened `at` in conversation `number` is the project's.
    pub(super) fn sees(&self, number: i64, at: i64) -> bool {
        self.0.iter().flat_map(|s| &s.talks).any(|t| t.number == number && t.sees(at))
    }

    /// Refuses what was read of `asked` once that is not the project's as it was.
    pub(super) fn holds(&self, asked: &Asked) -> Result<(), String> {
        let spans = |number: i64| self.0.iter().flat_map(|s| &s.talks).filter(move |t| t.number == number).flat_map(|t| &t.spans);
        let same = self.0.iter().any(|s| s.life == asked.session.life && s.stays == asked.session.stays)
            // of a conversation that ran in several panes, each time lies in one of them
            && asked.session.talks.iter().all(|t| t.spans.iter().all(|read| {
                let mut to = read.0;
                let mut all: Vec<_> = spans(t.number).collect();
                all.sort_unstable();
                all.iter().for_each(|s| if s.0 <= to { to = to.max(s.1) });
                to >= read.1
            }));
        if same { Ok(()) } else { Err(format!("{} moved, closed or went on in another pane while it was read: ask again.", asked.name)) }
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
}

/// The Boss's cursors in a session's conversations, by their numbers.
pub(super) fn cursors(tx: &Transaction, project: &str, life: i64) -> Result<HashMap<i64, Cursor>, String> {
    let all: Vec<(i64, String, i64)> = rows(tx, "SELECT conversation, place, at FROM boss_reads WHERE project = ?1 AND life = ?2", (project, life), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(all.into_iter().map(|(n, place, at)| (n, Cursor { since: Since { again: true, ..serde_json::from_str(&place).unwrap_or_default() }, at })).collect())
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

/// What was read of `asked` is given only while that is still the project's.
pub(super) async fn still(app: &Shared, actor: &Actor, asked: Asked) -> Result<Asked, String> {
    let project = actor.project.clone();
    store(app, move |tx| Own::now(tx, &project)?.holds(&asked).map(|()| asked)).await
}

/// Of an ID whose line is not there, or not the project's to read: the two are said alike.
pub(super) fn gone(id: &str) -> String {
    format!("{id} is not there: its transcript changed, or it is of a time the session was not your project's.")
}
