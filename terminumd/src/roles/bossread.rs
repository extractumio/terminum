// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss reads its project's sessions (`terminum-boss.md` AC-330): what a session did since it last read it, one turn,
//! one item. Nothing here types, starts or changes a session; what a
//! transcript says is asked of the machine that holds it (transcript/ask.rs) and answered as data.

use std::collections::{BTreeMap, HashMap};

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Map, Value};

use super::{arg, opt, Actor, DATA};
use crate::app::Shared;
use crate::boss::lives::{self, Session, ITS_OWN, KEPT_MS};
use crate::inputs::MANAGER;
use crate::tasks::api::store;
use crate::tasks::ops::{rows, sql};
use crate::tasks::store::{DISPATCHER, HUMAN};
use crate::transcript::ask::{now_ms, Answer, Ask, Reading, Request};
use crate::transcript::place::Refused;
use crate::transcript::rows::{Place, Which};
use crate::transcript::turns::{Since, Source, Turn, Turns};
use crate::transcript::Kind;

/// The turns, rows and characters of an item that one call gives.
const TURNS: usize = 50;
const ROWS: usize = 100;
const PAGE: usize = 8000;
/// The name the seat's own past is read by.
pub(super) const SEAT: &str = "seat";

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
    let host = host_of(key);
    let request = Request::new(ask);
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

/// `at` (unix ms) as this machine's clock reads it.
pub(super) fn when(at: i64) -> String {
    crate::tasks::cron::stamp(at.div_euclid(1000))
}

fn lasted(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}

/// The session `args` names, open or closed in the last 30 days: by its full name, its pane's number where one alone has
/// it, or a conversation's (c41) of it; "seat" with a chapter's number: the Boss's own past.
pub(super) fn asked(tx: &Transaction, project: &str, args: &Value) -> Result<Asked, String> {
    let name = arg(args, "session")?.to_string();
    if name == SEAT {
        let n = super::number(args, "chapter", 1..=1_000_000)?.unwrap_or(0) as usize;
        let (talk, all) = lives::chapter(tx, project, n)?;
        let Some(talk) = talk else {
            return Err(if (1..=all).contains(&n) { format!("No history for chapter {n}: its agent reports no transcript.") } else { format!("chapter is required: the Boss's chapters are 1 to {all}.") });
        };
        let (life, key) = tx.query_row("SELECT l.id, l.pane_key FROM conversation_runs r JOIN session_lives l ON l.id = r.life WHERE r.conversation = ?1 ORDER BY r.id DESC LIMIT 1", [talk.number],
            |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?.unwrap_or((0, String::new()));
        return Ok(Asked { name: format!("chapter {n}"), session: Session { life, key, gone: false, open: false, ended_at: 0, stays: vec![(0, i64::MAX)], talks: vec![talk] }, seat: true });
    }
    let mut all = lives::sessions(tx, project, now_ms() - KEPT_MS)?;
    let number = name.strip_prefix('c').and_then(|n| n.parse::<i64>().ok());
    if let Some(number) = number {
        all.iter_mut().for_each(|s| s.talks.retain(|t| t.number == number));
        all.retain(|s| !s.talks.is_empty());
        all.sort_by_key(|s| s.open);
    } else {
        all.retain(|s| !s.gone && (s.key == name || s.key.strip_suffix(name.as_str()).is_some_and(|rest| name.starts_with('%') && rest.ends_with(':'))));
        if all.len() > 1 {
            return Err(format!("{name} is a pane of {} servers: name it in full, as list_sessions does.", all.len()));
        }
    }
    let session = all.pop().ok_or_else(|| format!("{name} is outside your project."))?;
    let seat = crate::boss::seat::in_pane(tx, &session.key)?.is_some();
    Ok(Asked { name, session, seat })
}

/// Of a turn, an item or a typed message: its conversation in the session asked for.
fn talk<'a>(asked: &'a Asked, id: &str) -> Result<(&'a Source, Place), String> {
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

/// The Boss's cursors in a session's conversations.
pub(super) fn cursors(tx: &Transaction, project: &str, life: i64) -> Result<HashMap<i64, (Since, i64)>, String> {
    let all: Vec<(i64, String, i64)> = rows(tx, "SELECT conversation, place, at FROM boss_reads WHERE project = ?1 AND life = ?2", (project, life), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(all.into_iter().map(|(n, place, at)| (n, (Since { again: true, ..serde_json::from_str(&place).unwrap_or_default() }, at))).collect())
}

/// The readings of a session's conversations, each from what `since` says; only the last heard of may be at work.
pub(super) fn readings(app: &Shared, asked: &Asked, mut since: impl FnMut(&Source) -> Option<Since>) -> Vec<Reading> {
    let running = app.hooks.turn_at_work(&asked.session.key).filter(|_| asked.session.open);
    let now_in = app.hooks.session(&asked.session.key).map(|(_, session)| session);
    asked.session.talks.iter().filter_map(|t| {
        let running = running.clone().filter(|_| now_in.as_deref().is_some_and(|s| s == t.session));
        Some(Reading { since: since(t)?, running, source: t.clone() })
    }).collect()
}

pub(super) async fn turns(app: &Shared, asked: &Asked, readings: Vec<Reading>, most: usize) -> Result<Vec<Result<Turns, Refused>>, String> {
    if readings.is_empty() {
        return Err("its agent reports no transcript".into());
    }
    match read(app, &asked.session.key, Ask::Turns(readings, most)).await? {
        Answer::Turns(all) => Ok(all),
        _ => Err("its host answered something else".into()),
    }
}

/// Who began a turn, in the words of an answer.
fn began(sender: Option<&String>, by_itself: bool, seat: bool) -> &'static str {
    match sender.map(String::as_str) {
        Some(ITS_OWN) => "the agent itself",
        Some(HUMAN) => "the human",
        Some(MANAGER) => "a manager",
        Some(DISPATCHER) if seat => "terminumd",
        Some(DISPATCHER) => "Dispatcher",
        _ if by_itself => "the agent itself",
        _ => "not known",
    }
}

fn turn_json(number: i64, t: &Turn, sender: Option<&String>, seat: bool) -> Value {
    let ran = t.ms.unwrap_or(t.last_at - t.at);
    let mut v = json!({"turn": Place { byte: t.byte, ..Place::default() }.id(number), "when": when(t.at), "ran": lasted(ran), "by": began(sender, t.by_itself, seat),
        "prompt": t.prompt, "last_words": t.words, "tool_calls": t.calls, "tool_errors": t.errors, "subagents": t.subagents});
    let state = if !t.ended { "still running" } else if t.cut { "interrupted" } else { "" };
    v["state"] = json!(state);
    v["added_to"] = json!((t.added > 0).then(|| format!("{} items since you read it", t.added)));
    kept(v)
}

/// A row without what is empty: an answer is read by a model.
pub(super) fn kept(v: Value) -> Value {
    let Value::Object(all) = v else { return v };
    Value::Object(all.into_iter().filter(|(_, v)| !(v.is_null() || *v == json!("") || *v == json!([]) || *v == json!(0) || *v == json!(false))).collect::<Map<_, _>>())
}

pub(super) fn data(v: &Value) -> String {
    format!("{DATA}\n{v}")
}

/// get_history: a session's turns, or one turn's rows.
pub(super) async fn history(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    if opt(args, "turn").is_some() {
        return turn_rows(app, actor, args).await;
    }
    // one call at a time moves a cursor: two would give the same turns, or keep the older place
    let _one = app.boss.reading.lock().await;
    let (project, given) = (actor.project.clone(), args.clone());
    let (asked, cursors, page) = store(app, move |tx| {
        let asked = asked(tx, &project, &given)?;
        let page: Option<String> = tx.query_row("SELECT page FROM boss_sessions WHERE project = ?1 AND life = ?2", (&project, asked.session.life), |r| r.get(0)).optional().map_err(sql)?.flatten();
        let cursors = cursors(tx, &project, asked.session.life)?;
        Ok((asked, cursors, page))
    }).await?;
    let from = opt(args, "from");
    let list = match from {
        None => readings(app, &asked, |t| Some(cursors.get(&t.number).map_or_else(|| Since { again: true, ..Since::default() }, |c| c.0.clone()))),
        Some("start") => readings(app, &asked, |_| Some(Since::default())),
        Some("last") => {
            let page: BTreeMap<i64, Since> = page.and_then(|p| serde_json::from_str(&p).ok()).ok_or_else(|| format!("You were given no page of {} yet.", asked.name))?;
            readings(app, &asked, |t| page.get(&t.number).cloned())
        }
        Some(id) if id.contains('@') => {
            let (first, place) = talk(&asked, id)?;
            let (first, byte) = (first.number, place.byte);
            let mut reached = false;
            readings(app, &asked, |t| {
                reached |= t.number == first;
                reached.then(|| if t.number == first { Since { places: [(String::new(), byte)].into(), ..Since::default() } } else { Since::default() })
            })
        }
        Some(at) => {
            let from = time("from", at)?;
            readings(app, &asked, |_| Some(Since { from, ..Since::default() }))
        }
    };
    let no = |e: String| format!("No history for {}: {e}.", asked.name);
    let read = turns(app, &asked, list.clone(), TURNS).await.map_err(no)?;
    if let ([Err(e)], false) = (&read[..], cursors.contains_key(&list[0].source.number)) {
        return Err(no(why(e)));
    }
    let said = Said::of(&list, &read, &cursors);
    let numbers: Vec<(i64, Vec<String>)> = said.given.iter().map(|(n, turns)| (*n, turns.iter().map(|t| t.own.clone()).collect())).collect();
    let (project, life, moved, page) = (actor.project.clone(), asked.session.life, said.moved.clone().filter(|_| from.is_none()), said.page.clone());
    let senders = store(app, move |tx| {
        if let Some(moved) = moved.filter(|_| life != 0) {
            for (number, place) in moved {
                keep(tx, &project, life, number, place)?;
            }
            if let Some(page) = page {
                tx.execute("INSERT INTO boss_sessions (project, life, page) VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET page = ?3", (&project, life, page)).map_err(sql)?;
            }
        }
        numbers.iter().map(|(n, turns)| Ok((*n, lives::senders(tx, *n, turns)?))).collect::<Result<HashMap<_, _>, String>>()
    }).await?;
    let list: Vec<Value> = said.given.iter().flat_map(|(n, turns)| turns.iter().map(|t| turn_json(*n, t, senders[n].get(&t.own), asked.seat))).collect();
    Ok(data(&kept(json!({"session": asked.name, "turns": list, "remain": said.remain, "next": if from.is_some() { said.next } else { None },
        "nothing_new": list.is_empty() && said.says.is_empty(), "says": said.says}))))
}

/// The cursor in a conversation as it is to be, none where its transcript went.
type Moved = Vec<(i64, Option<(String, i64)>)>;

/// One answer's turns out of what each conversation gave.
struct Said {
    given: Vec<(i64, Vec<Turn>)>,
    remain: String,
    next: Option<String>,
    says: Vec<String>,
    moved: Option<Moved>,
    /// what "last" reads again (JSON)
    page: Option<String>,
}

impl Said {
    fn of(list: &[Reading], read: &[Result<Turns, Refused>], cursors: &HashMap<i64, (Since, i64)>) -> Said {
        let mut out = Said { given: Vec::new(), remain: String::new(), next: None, says: Vec::new(), moved: None, page: None };
        let (mut remain, mut partial, mut unread) = (0, false, 0);
        let (mut moved, mut page) = (Vec::new(), BTreeMap::new());
        for (r, turns) in list.iter().zip(read) {
            let number = r.source.number;
            let cursor = cursors.get(&number);
            let turns = match turns {
                Ok(turns) => turns,
                Err(e) => {
                    out.says.push(match cursor {
                        Some((_, at)) if *e == Refused::Gone => {
                            moved.push((number, None));
                            format!("c{number}: its transcript is gone. What it holds after {} is lost.", when(*at))
                        }
                        _ => format!("c{number}: {}.", why(e)),
                    });
                    continue;
                }
            };
            if turns.lost && let Some((_, at)) = cursor {
                out.says.push(format!("c{number}: its transcript no longer holds the turn you read last. What came after {} may be lost: this goes on from the oldest turn kept.", when(*at)));
            }
            if turns.hidden {
                let from = r.source.spans.iter().map(|s| s.0).min().unwrap_or(0);
                out.says.push(format!("c{number}: what is of another time than the session's own in your project{} is not shown.", if from > 0 { format!(", since {},", when(from)) } else { String::new() }));
            }
            let mut given = turns.again.clone();
            given.extend(turns.turns[..turns.given].iter().cloned());
            if !given.is_empty() {
                page.insert(number, Since { until: turns.places.get("").copied(), ..r.since.clone() });
                out.given.push((number, given));
            }
            if let Some(t) = turns.turns.get(turns.given) {
                out.next.get_or_insert(Place { byte: t.byte, ..Place::default() }.id(number));
            }
            remain += turns.turns.len() - turns.given;
            (partial, unread) = (partial || turns.partial, unread + turns.unread);
            let at = turns.turns[..turns.given].iter().filter(|t| t.ended).map(|t| t.last_at).max().or(cursor.map(|c| c.1)).unwrap_or(0);
            let place = Since { places: turns.places.clone(), turn: turns.turn.clone(), ..Since::default() };
            moved.push((number, Some((json!(place).to_string(), at))));
        }
        out.remain = match (remain, partial) {
            (0, false) => String::new(),
            (0, true) => "more, not read yet: call again".into(),
            (n, true) => format!("at least {n} turns: call again"),
            (n, false) => format!("{n} turns: call again"),
        };
        if unread > 0 {
            out.says.push(format!("{unread} lines could not be read: broken, or over 16 MB."));
        }
        out.page = (!page.is_empty()).then(|| json!(page).to_string());
        out.moved = Some(moved);
        out
    }
}

fn keep(tx: &Transaction, project: &str, life: i64, number: i64, place: Option<(String, i64)>) -> Result<(), String> {
    match place {
        Some((place, at)) => tx.execute("INSERT INTO boss_reads (project, life, conversation, place, at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO UPDATE SET place = ?4, at = ?5", (project, life, number, place, at)),
        None => tx.execute("DELETE FROM boss_reads WHERE project = ?1 AND life = ?2 AND conversation = ?3", (project, life, number)),
    }.map(drop).map_err(sql)
}

/// The kinds a call narrows to: their names, apart by commas or spaces.
pub(super) fn kinds(args: &Value) -> Result<Vec<Kind>, String> {
    opt(args, "kinds").map_or(Ok(Vec::new()), |list| list.split([',', ' ']).filter(|k| !k.is_empty()).map(|k| {
        serde_json::from_value(json!(k)).map_err(|_| format!("kinds: of prompt, answer, tool_call, tool_result, subagent_start, subagent_end, compaction; not {k:?}"))
    }).collect())
}

async fn one(app: &Shared, actor: &Actor, args: &Value) -> Result<Asked, String> {
    let (project, args) = (actor.project.clone(), args.clone());
    store(app, move |tx| asked(tx, &project, &args)).await
}

async fn turn_rows(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let turn = arg(args, "turn")?;
    let asked = one(app, actor, args).await?;
    let (source, place) = talk(&asked, turn)?;
    let after = opt(args, "after").map(|id| talk(&asked, id)).transpose()?;
    if after.as_ref().is_some_and(|(of, _)| of.number != source.number) || !place.sub.is_empty() {
        return Err(format!("after: an item of {turn}."));
    }
    let which = Which { turn: place.byte, kinds: kinds(args)?, agent: opt(args, "agent").map(str::to_string), after: after.map(|(_, place)| place) };
    let no = |e: String| format!("No history for {}: {e}.", asked.name);
    let Answer::Rows(read) = read(app, &asked.session.key, Ask::Rows(source.clone(), which, ROWS)).await.map_err(no)? else { return Err(no("its host answered something else".into())) };
    let Some(read) = read.map_err(|e| no(why(&e)))? else { return Err(gone(turn)) };
    let rows: Vec<Value> = read.rows.iter().map(|r| row_json(source.number, r)).collect();
    let after = read.rows.last().filter(|_| read.more > 0).map(|r| r.place.id(source.number));
    Ok(data(&kept(json!({"turn": turn, "rows": rows, "remain": read.more, "after": after, "says": read.partial.then_some("The turn is longer than one call reads: these are the rows of its beginning.")}))))
}

fn row_json(number: i64, r: &crate::transcript::rows::Row) -> Value {
    kept(json!({"item": r.place.id(number), "when": crate::tasks::cron::stamp_seconds(r.at.div_euclid(1000)), "who": r.who, "kind": r.kind, "tool": r.tool, "error": r.error, "text": r.text, "size": r.size}))
}

/// Of an ID whose line is not there, or not the project's to read: the two are said alike.
fn gone(id: &str) -> String {
    format!("{id} is not there: its transcript changed, or it is of a time the session was not your project's.")
}

/// get_item: one item whole, a page at a time.
pub(super) async fn item(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let id = arg(args, "item")?;
    let page = super::number(args, "after", 0..=1_000_000)?.unwrap_or(0) as usize;
    if let Some(n) = id.strip_prefix('m').and_then(|n| n.parse::<i64>().ok()) {
        return super::bossfind::typed_item(app, actor, n, page * PAGE, PAGE).await;
    }
    let asked = one(app, actor, args).await?;
    let (source, place) = talk(&asked, id)?;
    let no = |e: String| format!("No history for {}: {e}.", asked.name);
    let Answer::Item(read) = read(app, &asked.session.key, Ask::Item(source.clone(), place, page * PAGE, PAGE)).await.map_err(no)? else { return Err(no("its host answered something else".into())) };
    let i = read.map_err(|e| no(why(&e)))?.ok_or_else(|| gone(id))?;
    Ok(data(&paged(json!({"item": id, "when": crate::tasks::cron::stamp_seconds(i.at.div_euclid(1000)), "who": i.who, "kind": i.kind, "tool": i.tool, "error": i.error}), &i.text, i.size, page)))
}

/// An item's answer with its page of text: which page it is, and how to go on.
pub(super) fn paged(mut v: Value, text: &str, size: usize, page: usize) -> Value {
    let pages = size.div_ceil(PAGE).max(1);
    v["size"] = json!(size);
    if pages > 1 {
        v["page"] = json!(format!("{} of {pages}", page + 1));
        v["after"] = json!((page + 1 < pages).then(|| (page + 1).to_string()));
    }
    v["text"] = json!(text);
    kept(v)
}

#[cfg(test)]
#[path = "bossread_tests.rs"]
pub(super) mod tests;
