// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss reads its project's sessions (`terminum-boss.md` AC-330): what a session did since it last read it, one turn,
//! one item. Nothing here types, starts or changes a session; what a transcript says is asked of the machine that holds it
//! (transcript/ask.rs) and answered as data.

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use super::bossasked::{asked, asks, cursors, cursors_in, data, gone, kept, kinds, no_history, one, panes, read, stands, still, talk, time, when, when_exact, why, Asked, Cursor, NO_TRANSCRIPT, OTHER_ANSWER};
use super::{arg, opt, Actor};
use crate::app::Shared;
use crate::boss::lives::{self, ITS_OWN};
use crate::boss::reports::REPORT;
use crate::files::Refused;
use crate::inputs::{now_ms, BOSS, MANAGER};
use crate::tasks::api::store;
use crate::tasks::ops::sql;
use crate::tasks::store::{DISPATCHER, HUMAN};
use crate::transcript::ask::{Answer, Ask, Reading, Request, TIME};
use crate::transcript::rows::{Place, Row, Which};
use crate::transcript::turns::{Since, Source, Turn, Turns};

/// The turns, rows and characters of an item that one call gives.
const TURNS: usize = 50;
const ROWS: usize = 100;
const PAGE: usize = 8000;

fn lasted(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}

/// The conversation at work in a session's pane and its turn, "" where its agent names none, as its hooks say.
fn at_work(app: &Shared, asked: &Asked) -> Option<(String, String)> {
    let turn = app.hooks.turn_at_work(&asked.session.key).filter(|_| asked.session.open)?;
    Some((app.hooks.session(&asked.session.key)?.1, turn))
}

/// The turns of each conversation of `list` since its place, at most `most` of all. `was`: what was at work in each as they
/// were read before, where the same are read again. Refused where that changes as fast as they are read.
pub(super) async fn turns(app: &Shared, asked: &Asked, list: Vec<(Source, Since)>, was: Option<&Page>, most: usize) -> Result<Vec<(Reading, Result<Turns, Refused>)>, String> {
    if list.is_empty() {
        return Err(NO_TRANSCRIPT.into());
    }
    let mut list: Vec<Reading> = list.into_iter().map(|(source, since)| Reading { source, since, running: None }).collect();
    let mut work = at_work(app, asked);
    let began = Instant::now();
    for again in [true, false] {
        for r in &mut list {
            r.running = match was {
                Some(page) => page.get(&r.source.number).and_then(|p| p.1.clone()),
                None => work.as_ref().filter(|w| w.0 == r.source.session).map(|w| w.1.clone()),
            };
        }
        let request = Request { time: TIME.saturating_sub(began.elapsed()), ..Request::new(Ask::Turns(list.clone(), most)) };
        let Answer::Turns(read) = asks(app, &asked.session.key, request).await? else { return Err(OTHER_ANSWER.into()) };
        // a turn that began, or ended, while they were read: whether the last one read is over was not known
        let now = at_work(app, asked);
        if was.is_some() || now == work {
            return Ok(list.into_iter().zip(read).collect());
        }
        if !again || began.elapsed() > TIME / 2 {
            break;
        }
        work = now;
    }
    Err("its agent began or ended a turn while it was read: ask again".into())
}

/// Who began a turn, in the words of an answer.
fn began(sender: Option<&String>, by_itself: bool, seat: bool) -> &'static str {
    match sender.map(String::as_str) {
        Some(ITS_OWN) => "the agent itself",
        Some(HUMAN) => "the human",
        Some(MANAGER) => "a manager",
        Some(BOSS) => "you, the Boss",
        Some(REPORT) => "you, the Boss, asking for a report",
        Some(DISPATCHER) if seat => "terminumd",
        Some(DISPATCHER) => "Dispatcher",
        _ if by_itself => "the agent itself",
        _ => "not known",
    }
}

fn turn_json(number: i64, t: &Turn, sender: Option<&String>, seat: bool) -> Value {
    let mut v = json!({"turn": (!t.unplaced).then(|| Place { byte: t.byte, ..Place::default() }.id(number)), "when": when(t.at), "by": began(sender, t.by_itself, seat),
        "prompt": t.prompt, "last_words": t.words, "tool_calls": t.calls, "tool_errors": t.errors, "subagents": t.subagents});
    if t.added > 0 {
        let far = if t.unplaced { ", to a turn too far back to be found" } else { "" };
        v["added_to"] = json!(format!("{} since you read it, the last {}{far}: the counts are of that alone", crate::cli::commands::plural(t.added.into(), "item"), when(t.last_at)));
        return kept(v);
    }
    v["ran"] = json!(lasted(t.ms.unwrap_or(t.last_at - t.at)));
    v["state"] = json!(if !t.ended { "still running" } else if t.cut { "interrupted" } else { "" });
    kept(v)
}

/// get_history: a session's turns, or one turn's rows.
pub(super) async fn history(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    if opt(args, "turn").is_some() {
        return turn_rows(app, actor, args).await;
    }
    let (project, given) = (actor.project.clone(), args.clone());
    let (asked, cursors, page) = store(app, move |tx| {
        let asked = asked(tx, &project, &given)?;
        let page: Option<String> = tx.query_row("SELECT page FROM boss_sessions WHERE project = ?1 AND life = ?2", (&project, asked.session.life), |r| r.get(0)).optional().map_err(sql)?.flatten();
        let cursors = cursors(tx, &project, &asked)?;
        Ok((asked, cursors, page))
    }).await?;
    let from = opt(args, "from");
    let mut was: Option<Page> = None;
    let talks = asked.session.talks.iter();
    let list: Vec<(Source, Since)> = match from {
        None => talks.map(|t| (t.clone(), cursors.get(&t.number).map_or_else(|| Since { again: true, ..Since::default() }, |c| c.since.clone()))).collect(),
        Some("start") => talks.map(|t| (t.clone(), Since::default())).collect(),
        Some("last") => {
            let page: Page = page.and_then(|p| serde_json::from_str(&p).ok()).ok_or_else(|| format!("You were given no page of {} yet.", asked.name))?;
            let page = was.insert(page);
            talks.filter_map(|t| Some((t.clone(), page.get(&t.number)?.0.clone()))).collect()
        }
        // that conversation from that turn on, and those that came after it
        Some(id) if id.contains('@') => {
            let (from, place) = talk(&asked, id)?;
            let there = |t: &Source| t.number == from.number;
            talks.skip_while(|t| !there(t)).map(|t| (t.clone(), Since { places: there(t).then(|| (String::new(), place.byte)).into_iter().collect(), ..Since::default() })).collect()
        }
        Some(at) => {
            let from = time("from", at)?;
            talks.map(|t| (t.clone(), Since { from, ..Since::default() })).collect()
        }
    };
    let no = |e: String| no_history(&asked.name, &e);
    let read = turns(app, &asked, list, was.as_ref(), TURNS).await.map_err(no)?;
    if let [(r, Err(e))] = &read[..] && !cursors.contains_key(&r.source.number) {
        return Err(no(why(e)));
    }
    let said = Said::of(&read, &cursors);
    let numbers: Vec<(i64, Vec<String>)> = said.given.iter().map(|(n, turns)| (*n, turns.iter().map(|t| t.own.clone()).collect())).collect();
    let (project, given, moved, page, keeps) = (actor.project.clone(), args.clone(), said.moved, said.page, from.is_none());
    lives::caught_up(app).await?;
    let (asked, senders) = store(app, move |tx| {
        stands(tx, &project, &given, &asked)?;
        if keeps {
            moves(tx, &project, &asked, &cursors, moved, page)?;
        }
        let senders = lives::senders(tx, &numbers)?;
        Ok((asked, senders))
    }).await?;
    let list: Vec<Value> = said.given.iter().flat_map(|(n, turns)| turns.iter().map(|t| turn_json(*n, t, senders[n].get(&t.own), asked.seat))).collect();
    Ok(data(&kept(json!({"session": asked.name, "turns": list, "remain": said.remain, "next": said.next.filter(|_| !keeps),
        "nothing_new": list.is_empty() && said.says.is_empty(), "says": said.says}))))
}

/// The cursor in a conversation as it is to be, none where its transcript went.
type Moved = Vec<(i64, Option<Cursor>)>;
/// How each conversation of a page was read, to be read so again: since where, and the turn at work in it then.
type Page = BTreeMap<i64, (Since, Option<String>)>;

/// The cursors of `asked` go where `moved` says, and `page` is what "last" reads: unless another call of the same Boss's
/// moved them, from what they `were`, while its transcripts were read.
fn moves(tx: &Transaction, project: &str, asked: &Asked, were: &HashMap<i64, Cursor>, moved: Moved, page: Page) -> Result<(), String> {
    let life = asked.session.life;
    if cursors(tx, project, asked)? != *were {
        return Err(format!("{} was read by another call while it was read: ask again.", asked.name));
    }
    for (number, place) in moved {
        // one read by its number was read as it ran in each of its panes; where one was read further, it stays so
        let lives = if asked.number() == Some(number) { panes(tx, project, number)?.into_iter().map(|(life, _)| life).collect() } else { vec![life] };
        let read = were.get(&number).map_or(0, Cursor::main).max(place.as_ref().map_or(0, Cursor::main));
        for life in lives {
            match &place {
                Some(_) if cursors_in(tx, project, life)?.get(&number).is_some_and(|c| c.main() > read) => Ok(0),
                Some(c) => tx.execute("INSERT INTO boss_reads (project, life, conversation, place, at, read_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT DO UPDATE SET place = ?4, at = ?5, read_at = ?6", (project, life, number, json!(c.since).to_string(), c.at, c.read_at)),
                None => tx.execute("DELETE FROM boss_reads WHERE project = ?1 AND life = ?2 AND conversation = ?3", (project, life, number)),
            }.map_err(sql)?;
        }
    }
    if !page.is_empty() {
        tx.execute("INSERT INTO boss_sessions (project, life, page) VALUES (?1, ?2, ?3) ON CONFLICT DO UPDATE SET page = ?3", (project, life, json!(page).to_string())).map_err(sql)?;
    }
    Ok(())
}

/// One answer's turns out of what each conversation gave.
#[derive(Default)]
struct Said {
    given: Vec<(i64, Vec<Turn>)>,
    remain: String,
    next: Option<String>,
    says: Vec<String>,
    moved: Moved,
    page: Page,
}

impl Said {
    fn of(read: &[(Reading, Result<Turns, Refused>)], cursors: &HashMap<i64, Cursor>) -> Said {
        let mut out = Said::default();
        let (mut remain, mut partial, mut unread) = (0, false, 0);
        for (r, turns) in read {
            let number = r.source.number;
            let cursor = cursors.get(&number);
            let turns = match turns {
                Ok(turns) => turns,
                Err(e) => {
                    out.says.push(match cursor {
                        Some(c) if *e == Refused::Gone => {
                            out.moved.push((number, None));
                            format!("c{number}: its transcript is gone. What it holds after {} is lost.", when(c.at))
                        }
                        _ => format!("c{number}: {}.", why(e)),
                    });
                    continue;
                }
            };
            if turns.lost && let Some(Cursor { at, .. }) = cursor {
                out.says.push(format!("c{number}: its transcript no longer holds the turn you read last. What came after {} may be lost: this goes on from the oldest turn kept.", when(*at)));
            }
            if turns.hidden {
                let from = r.source.spans.iter().map(|s| s.0).min().unwrap_or(0);
                out.says.push(format!("c{number}: what is of another time than the session's own in your project{} is not shown.", if from > 0 { format!(", since {},", when(from)) } else { String::new() }));
            }
            let new = &turns.turns[..turns.given.min(turns.turns.len())];
            let given: Vec<Turn> = turns.again.iter().take(turns.again_given).chain(new).cloned().collect();
            if !given.is_empty() {
                let since = if turns.lost { Since { from: r.since.from, ..Since::default() } } else { r.since.clone() };
                out.page.insert(number, (Since { until: turns.until.clone(), ..since }, r.running.clone()));
                out.given.push((number, given));
            }
            // where the page ends, or the reading did
            let on = turns.turns.get(turns.given).map(|t| t.byte).or(turns.places.get("").copied().filter(|_| turns.partial));
            if let Some(byte) = on {
                out.next.get_or_insert(Place { byte, ..Place::default() }.id(number));
            }
            remain += (turns.turns.len() - new.len()) + turns.again.len().saturating_sub(turns.again_given);
            (partial, unread) = (partial || turns.partial, unread + turns.unread);
            let at = new.iter().filter(|t| t.ended).map(|t| t.last_at).max().or(cursor.map(|c| c.at)).unwrap_or(0);
            let since = Since { places: turns.places.clone(), within: turns.within.clone(), turn: turns.turn.clone(), ..Since::default() };
            out.moved.push((number, Some(Cursor { since, at, read_at: now_ms() })));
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
        out
    }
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
    let no = |e: String| no_history(&asked.name, &e);
    let Answer::Rows(read) = read(app, &asked.session.key, Ask::Rows(source.clone(), which, ROWS)).await.map_err(no)? else { return Err(no(OTHER_ANSWER.into())) };
    let Some(read) = read.map_err(|e| no(why(&e)))? else { return Err(gone(turn)) };
    let number = source.number;
    still(app, actor, args, asked).await?;
    let rows: Vec<Value> = read.rows.iter().map(|r| row_json(number, r)).collect();
    let after = read.next.as_ref().map(|p| p.id(number));
    Ok(data(&kept(json!({"turn": turn, "rows": rows, "remain": read.more, "after": after, "says": read.partial.then_some("The turn is longer than one call reads: these are its main agent's rows as far as that went, and not all of its subagents'. agent reads one alone.")}))))
}

fn row_json(number: i64, r: &Row) -> Value {
    kept(json!({"item": r.place.id(number), "when": when_exact(r.at), "who": r.who, "kind": r.kind, "tool": r.tool, "error": r.error, "text": r.text, "size": r.size}))
}

/// get_item: one item whole, a page at a time.
pub(super) async fn item(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let id = arg(args, "item")?;
    let page = super::number(args, "after", 0..=1_000_000)?.unwrap_or(0) as usize;
    if let Some(n) = id.strip_prefix('m').and_then(|n| n.parse::<i64>().ok()) {
        return super::bossfind::typed_item(app, actor, n, page, PAGE).await;
    }
    let asked = one(app, actor, args).await?;
    let (source, place) = talk(&asked, id)?;
    let no = |e: String| no_history(&asked.name, &e);
    let Answer::Item(read) = read(app, &asked.session.key, Ask::Item(source.clone(), place, page * PAGE, PAGE)).await.map_err(no)? else { return Err(no(OTHER_ANSWER.into())) };
    let row = read.map_err(|e| no(why(&e)))?.ok_or_else(|| gone(id))?;
    let number = source.number;
    still(app, actor, args, asked).await?;
    Ok(data(&paged(row_json(number, &row), page)))
}

/// An item's row with a page of its text: which page it is, and how to go on.
pub(super) fn paged(mut v: Value, page: usize) -> Value {
    let pages = (v["size"].as_u64().unwrap_or(0) as usize).div_ceil(PAGE);
    if pages > 1 {
        v["page"] = json!(format!("{} of {pages}", page + 1));
        v["after"] = json!((page + 1 < pages).then(|| (page + 1).to_string()));
    }
    kept(v)
}

#[cfg(test)]
#[path = "bossread_tests.rs"]
pub(super) mod tests;
