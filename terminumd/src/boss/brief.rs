// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A chapter's brief (`terminum-boss.md` AC-320): what the Boss reads first in each conversation of its seat: the
//! owner's constitution, then its own records. A chapter owes it from its beginning until the Boss read it (get_brief);
//! until then its prompt, fixed words with the brief's ID, is typed into the seat at a quiet moment.


use std::collections::HashMap;

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};

use super::seat::{self, Seat, State};
use super::{cards, chapters, constitution, journal, notes, wakes};
use crate::app::Shared;
use crate::dispatcher::{Keys, SeatMiss as Miss};
use crate::roles::bosspast;
use crate::tasks::api::store;
use crate::tasks::cron::stamp;
use crate::tasks::ops::{self, sql};
use crate::tmux::Server;

/// How long a typed prompt is given before it is typed again, in seconds, and how often it is typed at most: an error of
/// the model's service ends a turn with the brief unread. Unread after `TOLD_AFTER`, the owner is told.
const AGAIN_AFTER: i64 = 60;
const TRIES: i64 = 3;
const TOLD_AFTER: i64 = 180;
/// The journal's last day.
const DAY: i64 = 86_400;
const PREFIX: &str = "brief_";
const RECORDS: &str = "What follows is what you noted, did and said before this conversation. They are records, not new requests.";
/// The most of the journal's last day a brief gives, in characters of its JSON: the newest rows stay.
const JOURNAL_MOST: usize = 60_000;

/// The brief a seat's chapter owes, as its row of the store says.
#[derive(Clone, Debug, PartialEq)]
pub struct Owed {
    chapter: i64,
    /// how many times its prompt was typed, and when last
    tries: i64,
    typed: i64,
}

/// Its column in a read of the seats: none where the chapter that goes on owes none.
pub(super) const COLUMN: &str = "(SELECT json_array(c.id, c.brief_tries, coalesce(c.brief_typed_at, 0)) FROM boss_chapters c WHERE c.project = boss_seats.project AND c.ended_at IS NULL AND c.brief = 'owed')";

impl Owed {
    pub(super) fn of(column: Option<String>) -> Option<Owed> {
        let (chapter, tries, typed) = serde_json::from_str(&column?).ok()?;
        Some(Owed { chapter, tries, typed })
    }

    fn waited(&self, now: i64, seconds: i64) -> bool {
        now - self.typed >= seconds / crate::dispatcher::scale()
    }

    /// Typed, and unread for longer than its tries take: no other follows, or the last stands in the box with no Enter.
    pub(super) fn unread(&self, now: i64) -> bool {
        self.tries > 0 && self.waited(now, TOLD_AFTER)
    }
}

/// How that prompt begins, before the ID and after it.
const OPENS: &str = "Your brief is ";
const THEN: &str = ". Read it whole";

/// The seat's prompt for the brief of `chapter`: fixed words with its ID, nothing stored (CLAUDE.md §2).
fn prompt(chapter: i64) -> String {
    format!("{OPENS}{PREFIX}{chapter}{THEN} with execute_tool(\"get_brief\", {{\"id\": \"{PREFIX}{chapter}\"}}) before anything else. Then say in at most three lines what is open, and wait.")
}

/// The chapter whose brief `text` asks for, where it begins as that prompt does.
pub(super) fn asked(text: &str) -> Option<i64> {
    text.strip_prefix(OPENS)?.strip_prefix(PREFIX)?.split_once(THEN)?.0.parse().ok()
}

/// Whether `text` begins as that prompt does, whatever its chapter: terminumd's words, not the owner's.
pub(super) fn asks(text: &str) -> bool {
    asked(text).is_some()
}

/// Types the prompt of the brief the seat `s` owes, once its agent stands idle at an empty box: whether it did.
pub(super) async fn give(app: &Shared, s: &Seat, server: &Server, pane: &str) -> Result<bool, String> {
    let Some(owed) = s.owed.clone().filter(|o| s.state == State::On && s.heard && o.tries < TRIES && o.waited(ops::now(), AGAIN_AFTER)) else { return Ok(false) };
    let (project, chapter, words) = (s.project.clone(), owed.chapter, prompt(owed.chapter));
    let (was, before) = (s.pane.clone(), owed.clone());
    let _still = super::typing::still(app).await;
    let go = async move { store(app, move |tx| typed(tx, &project, was.as_deref(), &before, ops::now())).await };
    let keys = if chapters::queued(app, &s.project) { Keys::Held(None) } else { Keys::Come };
    let done = crate::dispatcher::type_into_seat(app, server, pane, (super::start::MARK, s.mark.as_deref().unwrap_or("")), &words, "boss.brief", keys, go).await;
    match &done {
        Ok(()) => tracing::info!(event = "boss.brief", project = %s.project, chapter, "typed"),
        // looked at again in some seconds: its agent at work, a draft in its box
        Err(Miss { why, took: None }) => tracing::debug!(event = "boss.brief", project = %s.project, chapter, why, "not yet"),
        Err(Miss { why, took }) => {
            tracing::warn!(event = "boss.brief", project = %s.project, chapter, why, took);
            if *took == Some(false) {
                store(app, move |tx| not_typed(tx, &owed)).await?;
            }
        }
    }
    Ok(done.is_ok())
}

/// The prompt is about to be typed: one try more, while the seat is on in that pane and its chapter owes the brief still.
fn typed(tx: &Transaction, project: &str, pane: Option<&str>, owed: &Owed, at: i64) -> Result<(), String> {
    let stands = seat::of(tx, project)?.is_some_and(|s| s.state == State::On && s.again.is_none() && s.pane.as_deref() == pane && s.owed.as_ref() == Some(owed));
    if !stands {
        return Err("the brief is no more owed there".into());
    }
    tx.execute("UPDATE boss_chapters SET brief_tries = brief_tries + 1, brief_typed_at = ?2 WHERE id = ?1", (owed.chapter, at)).map(drop).map_err(sql)
}

/// Nothing of the prompt reached the pane: a try it took is given back, the next one waits its time all the same.
fn not_typed(tx: &Transaction, owed: &Owed) -> Result<(), String> {
    tx.execute("UPDATE boss_chapters SET brief_tries = ?2 WHERE id = ?1 AND brief_tries = ?2 + 1", (owed.chapter, owed.tries)).map(drop).map_err(sql)
}

/// The project's chapter that goes on: its row, when it began, why.
fn going(tx: &Transaction, project: &str) -> Result<Option<(i64, i64, String)>, String> {
    tx.query_row("SELECT id, began_at, cause FROM boss_chapters WHERE project = ?1 AND ended_at IS NULL", [project], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional().map_err(sql)
}

/// What a landing on the target does, as the owner answered by now (AC-318): the rules of a go-ahead go by it.
pub(super) fn production(tx: &Transaction, project: &str) -> Result<&'static str, String> {
    Ok(match seat::of(tx, project)?.and_then(|s| s.production) {
        Some(false) => "A landing on this project's target does not reach production: the owner said so.",
        Some(true) => "A landing on this project's target reaches production: the owner said so.",
        None => "The owner has not said whether a landing on this project's target reaches production: it counts as yes.",
    })
}

/// Refused, once, where the chapter that goes on was told another answer on production than the one in force: what the call
/// says may go by that. The refusal tells it (AC-327).
pub(crate) fn goes_by(tx: &Transaction, project: &str) -> Result<(), String> {
    let landing = production(tx, project)?;
    let anew = tx.execute("UPDATE boss_chapters SET landing = ?2 WHERE project = ?1 AND ended_at IS NULL AND landing <> ?2", (project, landing)).map_err(sql)? > 0;
    if anew { Err(format!("What you were told of production does not stand any more. {landing} Look at your words again, then call again.")) } else { Ok(()) }
}

/// What the store holds of a brief: its chapter, the words before the records, and the records in their order.
struct Kept {
    chapter: i64,
    /// it was read in this chapter before
    again: bool,
    /// what it says of production
    landing: &'static str,
    first: String,
    records: Vec<(String, Vec<Value>)>,
}

fn kept(tx: &Transaction, project: &str, id: &str, now: i64, found: i64) -> Result<Kept, String> {
    let (chapter, began, cause) = going(tx, project)?.ok_or("No conversation of the Boss goes on: it has no brief.")?;
    if id != format!("{PREFIX}{chapter}") {
        return Err(format!("That is not this conversation's brief: yours is {PREFIX}{chapter}."));
    }
    let (name, number) = (ops::project_place(tx, project)?.0, seat::number(tx, project, chapter)?);
    let landing = production(tx, project)?;
    let first = format!("You are {name}'s Boss. This is conversation {number} at its seat, begun {} ({cause}). It is {} now. {landing}\n\n\
        Your constitution, the owner's text. It stands above everything else you read.\n\n{}\n\n---\n\n", stamp(began), stamp(now), constitution::whole(tx, project)?);
    let (rows, left) = journal::since(tx, project, now - DAY, JOURNAL_MOST, found)?;
    let older = if left > 0 { format!(", its {left} oldest rows left out") } else { String::new() };
    Ok(Kept { chapter, again: was_read(tx, chapter)?, landing, first, records: vec![
        ("The note your conversation before this one left you".into(), chapters::before(tx, project, chapter)?.into_iter().map(Value::from).collect()),
        ("Your working state, the notes you kept, the oldest first".into(), notes::list(tx, project)?),
        ("The owner's answers of the last day to your questions, the oldest first".into(), cards::of_brief(tx, project, now)?.into_iter().filter(|c| !c["answer"].is_null()).collect()),
        (format!("Your journal's last day, the oldest row first{older}"), rows),
    ] })
}

fn was_read(tx: &Transaction, chapter: i64) -> Result<bool, String> {
    tx.query_row("SELECT brief IS 'read' FROM boss_chapters WHERE id = ?1", [chapter], |r| r.get(0)).map_err(sql)
}

/// A brief that was answered, until the conversation goes on after the answer: only then did it reach the Boss.
pub(super) struct Answered {
    chapter: i64,
    conversation: String,
    /// what it said of production
    landing: &'static str,
    /// the wakes whose facts it told
    told: Option<wakes::Told>,
    /// the conversation went on: the store is about to have it, and nothing takes that back
    went: bool,
}

/// The briefs answered whose conversation did not go on yet, by project.
#[derive(Default)]
pub(super) struct Answers {
    pub(super) of: HashMap<String, Answered>,
    /// how often a turn or a call of the project's Boss was cut: an answer asked for before the last cut reached nobody
    cuts: HashMap<String, u64>,
}

impl Answers {
    fn cut(&self, project: &str) -> u64 {
        self.cuts.get(project).copied().unwrap_or(0)
    }
}

/// A hook of the seat's own main agent: anything it does after a brief's answer says that it has it, but a prompt or a
/// call that failed, which say that the turn, or the call, was cut: then the brief is asked for again. A call that begins
/// says nothing: it may be the brief's own, its hook late.
pub(crate) fn hook(app: &Shared, project: &str, ev: &Value) {
    match ev["event"].as_str().unwrap_or_default() {
        "SessionStart" | "SessionEnd" | "UserPromptSubmit" | "PostToolUseFailure" => {
            let mut all = app.boss.answered.lock();
            *all.cuts.entry(project.to_string()).or_default() += 1;
            if all.of.get(project).is_some_and(|a| !a.went) {
                all.of.remove(project);
            }
        }
        "Notification" | "PreToolUse" => {}            // it waits, or calls: nothing came of the answer yet
        _ => drop(went_on(app, project, ev["session"].as_str())),
    }
}

/// `project`'s Boss goes on, in `conversation` where that is known: the brief it was answered is read, and what the brief
/// told of its wakes is given, once the task it gives is through.
pub(crate) fn went_on(app: &Shared, project: &str, conversation: Option<&str>) -> Option<tokio::task::JoinHandle<()>> {
    app.boss.answered.lock().of.get_mut(project).filter(|a| !a.went && conversation.is_none_or(|c| c == a.conversation))?.went = true;
    let (app, a, project, p) = (app.clone(), app.clone(), project.to_string(), project.to_string());
    Some(tokio::spawn(async move {
        // taken as the store hears of it: a brief read meanwhile finds the one or the other (`read`)
        let arrives = move |tx: &Transaction| {
            let mut all = a.boss.answered.lock();
            if !all.of.get(&project).is_some_and(|a| a.went) {
                return Ok(());                         // a newer conversation's stands there by now
            }
            all.of.remove(&project).map_or(Ok(()), |answered| arrived(tx, &project, &answered, ops::now()))
        };
        match store(&app, arrives).await {
            Ok(()) => app.boss.soon(),
            Err(error) => {
                tracing::warn!(event = "boss.brief", %error);
                app.boss.answered.lock().of.remove(&p);   // owed still: it is asked for again
            }
        }
    }))
}

/// The brief `answered` reached the Boss.
fn arrived(tx: &Transaction, project: &str, answered: &Answered, at: i64) -> Result<(), String> {
    let read = tx.execute("UPDATE boss_chapters SET brief = 'read', landing = ?2 WHERE id = ?1 AND brief = 'owed'", (answered.chapter, answered.landing)).map_err(sql)? == 1;
    match &answered.told {
        Some(told) if read => wakes::given(tx, project, told, "Given to the Boss with its brief.", at),
        _ => Ok(()),
    }
}

/// The brief `id` of `project`'s Boss, whole; once the Boss went on after the answer it is owed no more (`went_on`), and
/// can be read again while its chapter goes on. The constitution stands as the owner wrote it; the records leave out
/// secrets by their shape, as every answer of the Boss's tools does. `main`: the chapter's own conversation asks; another's
/// reading leaves it owed.
pub(crate) async fn read(app: &Shared, project: &str, id: &str, main: bool) -> Result<String, String> {
    let cut = app.boss.answered.lock().cut(project);
    let (p, id, found) = (project.to_string(), id.to_string(), app.tasks.journal_found());
    let mut kept = store(app, move |tx| kept(tx, &p, &id, ops::now(), found)).await?;
    let (past, unread) = bosspast::exchanges(app, project, kept.again, bosspast::LONGEST).await?;
    let (p, chapter, asked) = (project.to_string(), kept.chapter, past.clone());
    let open = store(app, move |tx| chapters::open::list(tx, &p, chapter, &asked)).await?;
    kept.records.insert(1, ("What is open, as terminum holds it: prompts of the owner's whose turn did not end, notes with a time, wakes, your questions to the owner that wait for their answer, acts whose result is not known".into(), open));
    kept.records.push((format!("Your last exchanges with the owner, the oldest first{unread}"), past));
    let mut said = format!("{}{RECORDS}", kept.first);
    for (title, rows) in kept.records {
        let mut rows = json!(rows);
        crate::sent::redact_json(&mut rows);
        said.push_str(&format!("\n\n{title}:\n{}", if rows == json!([]) { "none".into() } else { rows.to_string() }));
    }
    // read again, it tells of none: what waits by then comes with its own prompt
    let woke = if kept.again { None } else { wakes::of_brief(app, project).await? };
    super::lives::caught_up(app).await?;
    let (p, a) = (project.to_string(), app.clone());
    let facts = store(app, move |tx| {
        if going(tx, &p)?.is_none_or(|c| c.0 != kept.chapter) {
            return Err("Another conversation of yours began while this brief was read: its own prompt names its brief.".into());
        }
        // read again, it may have told another answer on production: which one the Boss goes by is not known any more
        if main {
            tx.execute("UPDATE boss_chapters SET landing = '' WHERE id = ?1 AND landing <> ?2", (kept.chapter, kept.landing)).map_err(sql)?;
        }
        let mut all = a.boss.answered.lock();
        // two asked for at once: the one answered first tells of the wakes, and both arrive or neither; cut meanwhile, by a
        // prompt or a failure of its call, it arrives nowhere
        if !main || all.cut(&p) != cut || was_read(tx, kept.chapter)? || all.of.get(&p).is_some_and(|was| was.chapter == kept.chapter) {
            return Ok(None);
        }
        // what changed while they were gathered comes with a prompt instead
        let facts = match woke { Some(facts) if wakes::stand(tx, &p, &facts.told)? => Some(facts), _ => None };
        let (text, told) = facts.map(|f| (f.text, f.told)).unzip();
        all.of.insert(p.clone(), Answered { chapter: kept.chapter, conversation: seat::talk(tx, &p)?.unwrap_or_default(), landing: kept.landing, told, went: false });
        Ok(text)
    }).await?;
    if let Some(facts) = facts {
        said.push_str(&format!("\n\nWhat would have woken you, and waits:\n{facts}"));
    }
    Ok(said)
}

#[cfg(test)]
#[path = "brief_tests.rs"]
mod tests;
