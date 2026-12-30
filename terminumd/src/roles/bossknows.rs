// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What the Boss learns of a session at one look (`terminum-boss.md` AC-330): get_session's facts, and its own card of it.

use rusqlite::OptionalExtension;
use serde_json::Value;

use super::bossasked::{asked, cursors, no_history, still, when, why, words, Asked, LastWords, SEAT};
use super::bossread::turns;
use super::{arg, Actor, DATA};
use crate::agentapi::plan_lines;
use crate::app::Shared;
use crate::boss::expected::{self, By, Of};
use crate::boss::{journal, lives, reports};
use crate::cli::commands::plural;
use crate::plans::{Details, Row};
use crate::tasks::api::store;
use crate::tasks::ops::{now, sql};
use crate::tasks::store::HUMAN;
use crate::tmux::agentstate::State;
use crate::inputs::now_ms;
use crate::transcript::turns::Since;

/// The words a card holds.
const CARD_WORDS: usize = 100;

/// get_session: where a session stands, from what terminumd keeps, one look at its transcript's end, and its screen.
pub(super) async fn session(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let (asked, known) = known(app, actor, args).await?;
    let (key, life) = (&asked.session.key, asked.session.life);
    let its = if asked.session.open {
        expected::of_sessions(app, &actor.project, vec![(key.clone(), life)]).await?.remove(key).unwrap_or_default()
    } else {
        expected::of_closed(app, &actor.project, life).await?
    };
    let its: String = its.lines(None, usize::MAX).into_iter().map(|line| format!("{line}\n")).collect();
    let Some((server, pane)) = app.tmux.resolve(key).filter(|_| asked.session.open) else {
        let end = if asked.session.open { "Its tmux server is not watched now.".to_string() } else { format!("Closed {}.", when(asked.session.ended_at)) };
        still(app, actor, args, asked).await?;
        return Ok(format!("{DATA}\n{end}\n{its}\n{known}"));
    };
    let project = actor.project.clone();
    let came = store(app, move |tx| lives::came_at(tx, &project, life)).await?;
    let state = state(app.hooks.working(key), app.hooks.ended_as(key), came.is_some());
    let shown = match came {
        Some(came) => since(app, key, came),
        // the screen last, and never in the way of the rest
        None => super::sessions::shown(app, key, &server, &pane, args).await.unwrap_or_else(|e| format!("Its screen: {e}")),
    };
    // its screen is of now: a session gone to another project meanwhile shows it nothing
    still(app, actor, args, asked).await?;
    Ok(format!("{DATA}\nState: {state}.\n{its}\n{known}{shown}"))
}

/// Where a session stands, by its agent's hooks. `moved`: it came from another project, of whose time what its agent
/// asked, or failed at, may be.
pub(super) fn state(working: bool, ended: Option<(State, String)>, moved: bool) -> String {
    let with = |words: &str, why: String| if why.is_empty() || moved { words.to_string() } else { format!("{words}: {why}") };
    match ended {
        _ if working => "at work".into(),
        Some((State::Waiting, why)) => with("waits for an answer", why),
        Some((State::Failed, why)) => with("its last turn failed", why),
        Some((State::Done, _)) => "idle, its turn ended".into(),
        Some((State::Working, _)) => "not known: its hooks have been silent since its turn began".into(),
        None => "not known: its hooks say nothing".into(),
    }
}

/// What is shown of a session that came from another project: nothing says which of its screen's lines are of before. Its
/// plan's items where all were given since, and of the rest, which may be older, nothing.
pub(super) fn since(app: &Shared, key: &str, came: i64) -> String {
    let now = crate::auth::store::unix_now();
    let given = app.plans.details_since(key, app.hooks.working(key), now, Some(came));
    let plan = given.map_or_else(|| "None since then.".into(), |d| plan_lines(&Details { title: None, row: Row { doing: None, ..d.row }, ..d }, now));
    format!("It came to your project from another one, {}: what it did before is not shown, nor its screen, which may still hold it. get_history reads what it did here.\n\nIts plan:\n{plan}", when(came))
}

/// note {session}: the Boss's card of a session, in place of the one before. `row`: the journal's, ended with it (AC-321).
pub(super) async fn note(app: &Shared, actor: &Actor, args: &Value, row: Option<i64>) -> Result<String, String> {
    let text = crate::sent::redact(arg(args, "text")?);
    if text.split_whitespace().count() > CARD_WORDS {
        return Err(format!("A card is at most {CARD_WORDS} words: what you would want to know of the session a month from now."));
    }
    if text.split(['\n', '\t']).any(crate::termtext::has_control) {
        return Err("Not kept: the text has control or invisible characters.".into());
    }
    let (project, args) = (actor.project.clone(), args.clone());
    let name = store(app, move |tx| {
        let asked = asked(tx, &project, &args)?;
        if args["session"] == SEAT {
            return Err("A card is of another session: a chapter has its own note.".into());
        }
        tx.execute("INSERT INTO boss_sessions (project, life, card, card_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO UPDATE SET card = ?3, card_at = ?4", (&project, asked.session.life, text, now_ms())).map_err(sql)?;
        if let Some(row) = row {
            journal::done(tx, row, "The Boss's card of it is kept.", None, now())?;
        }
        Ok(asked.name)
    }).await?;
    Ok(format!("Your card of {name} is kept: get_session gives it back."))
}

/// expect as the Boss has it (AC-332): on an open session named as it reads them, or on a mark by its number alone.
pub(super) async fn expect(app: &Shared, actor: &Actor, args: &Value, row: Option<i64>) -> Result<String, String> {
    let project = actor.project.clone();
    let session = if args["session"].is_string() {
        let (p, given) = (project.clone(), args.clone());
        let asked = store(app, move |tx| asked(tx, &p, &given)).await?;
        if asked.seat {
            return Err("A mark is of another session, not of your seat.".into());
        }
        if !asked.session.open {
            return Err(format!("Not kept: {} is closed.", asked.name));
        }
        Some(Of { title: crate::page::sent::title_of(app, &asked.session.key), life: Some(asked.session.life), key: asked.session.key })
    } else {
        None
    };
    expected::expect(app, By::Boss, Some(project), session, args, row).await
}

/// The last report the session gave the Boss (AC-334), read from its transcript now: none was asked, or it is of another
/// conversation than the ones asked for.
async fn report(app: &Shared, asked: &Asked, place: Option<reports::Place>) -> Option<String> {
    let place = place?;
    let source = asked.session.talks.iter().find(|t| t.number == place.conversation)?.clone();
    let head = format!("Its last report to you, {}", when(place.of.at));
    Some(match words(app, &asked.session.key, source, place.of).await {
        LastWords::Said(words) => format!("{head}:\n{}\n\n", words.lines().map(|line| format!("| {}", crate::termtext::clean(line, false))).collect::<Vec<_>>().join("\n")),
        LastWords::NotYet => format!("{head}: its transcript does not have it yet. It has within a minute.\n\n"),
        LastWords::None(why) => format!("{head}: {why}.\n\n"),
    })
}

/// What get_session says of a session's history: its last words and its last report, the Boss's card, what is new since the Boss read it.
async fn known(app: &Shared, actor: &Actor, args: &Value) -> Result<(Asked, String), String> {
    let project = actor.project.clone();
    let given = args.clone();
    let (asked, cursors, card, place) = store(app, move |tx| {
        let asked = asked(tx, &project, &given)?;
        let card: Option<(String, i64)> = tx.query_row("SELECT card, card_at FROM boss_sessions WHERE project = ?1 AND life = ?2 AND card IS NOT NULL", (&project, asked.session.life), |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
        let cursors = cursors(tx, &project, &asked)?;
        let place = reports::last(tx, &project, asked.session.life)?;
        Ok((asked, cursors, card, place))
    }).await?;
    let mut out = String::new();
    if let Some((text, at)) = &card {
        out.push_str(&format!("Your card of it, {}:\n{text}\n\n", when(*at)));
    }
    let list = asked.session.talks.iter().map(|t| (t.clone(), cursors.get(&t.number).map_or_else(Since::default, |c| c.since.clone()))).collect();
    let (reported, read) = tokio::join!(report(app, &asked, place), turns(app, &asked, list, None, 0));
    let reported = reported.unwrap_or_default();
    let read = match read {
        Ok(read) => read,
        Err(e) => {
            out.push_str(&format!("{}\n\n{reported}", no_history(&asked.name, &e)));
            return Ok((asked, out));
        }
    };
    // what cannot be read is said, and what the others say is not taken for all of it
    let last = read.last().is_some_and(|(_, t)| t.is_err());
    let alone = read.len() == 1;
    let mut good = Vec::new();
    for (r, t) in read {
        match t {
            Ok(t) => good.push((r.source.number, t)),
            Err(e) => {
                let name = if alone { asked.name.clone() } else { format!("c{} of {}", r.source.number, asked.name) };
                out.push_str(&format!("{}\n\n", no_history(&name, &why(&e))));
            }
        }
    }
    if good.is_empty() {
        out.push_str(&reported);
        return Ok((asked, out));
    }
    let numbers: Vec<(i64, Vec<String>)> = good.iter().map(|(n, t)| (*n, t.turns.iter().map(|t| t.own.clone()).collect())).collect();
    let senders = store(app, move |tx| lives::senders(tx, &numbers)).await?;
    let (mut n, mut human, mut errors, mut after, mut partial) = (0, 0, 0, 0, false);
    let (mut added, mut added_to) = (0, 0);
    for (number, t) in &good {
        partial |= t.partial;
        for turn in &t.turns {
            n += 1;
            errors += turn.errors;
            human += usize::from(senders[number].get(&turn.own).is_some_and(|s| s == HUMAN));
            after += usize::from(card.as_ref().is_some_and(|(_, at)| turn.at > *at));
        }
        added_to += t.again.len();
        for turn in &t.again {
            (added, errors) = (added + turn.added, errors + turn.errors);
        }
    }
    if let Some((words, at)) = good.iter().filter(|(_, t)| !t.words.is_empty()).map(|(_, t)| (&t.words, t.words_at)).max_by_key(|(_, at)| *at) {
        out.push_str(&format!("{}, {}:\n{words}\n\n", if last { "The last words of the last turn that could be read" } else { "Its last ended turn's last words" }, when(at)));
    }
    out.push_str(&reported);
    let since = if cursors.is_empty() { "In its history, none of it read by you yet" } else { "New since you read it" };
    let mut what = Vec::new();
    if n > 0 {
        what.push(format!("{}, {human} started by the human", plural(n, "turn")));
    }
    if added > 0 {
        what.push(format!("{} added to {} you read before", plural(added.into(), "item"), plural(added_to as u64, "turn")));
    }
    if what.is_empty() {
        out.push_str(&format!("{since}: nothing{}.\n\n", if partial { " in what one call reads" } else { "" }));
    } else {
        let card = if card.is_some() && n > 0 { format!("; {after} of the turns after the card was written") } else { String::new() };
        out.push_str(&format!("{since}: {}{}, {}{card}. get_history reads them.\n\n", if partial { "at least " } else { "" }, what.join(", "), plural(errors.into(), "tool error")));
    }
    Ok((asked, out))
}

#[cfg(test)]
#[path = "bossexpect_tests.rs"]
mod tests;
