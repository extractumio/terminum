// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss's answers in its owner's place (`terminum-boss.md` AC-326): to a question its agent marked operational, by
//! a line of the owner's Standing rules, whichever tool brings it. Code checks that the line is there, not that it fits.
//! One counts once it reached the agent, and until the owner decides otherwise: then the Boss acts there no more for a day.

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::led::Place;
use super::{constitution, journal, kept, seat};
use crate::dispatcher::{goes_with, runs, waits};
use crate::tasks::ops::{self, sql};
use crate::tasks::voice::Voice;

pub(crate) const OWNERS: &str = "This question is the owner's: prepare it with add_comment.";
const CHANGED: &str = "The question changed: read it again.";
const DECIDED: &str = "The owner decided here.";
/// Why the first prompt of a run is not typed any more.
pub(crate) const OVERRULED: &str = "the owner decided otherwise before it was typed";
/// How long nothing of the Boss's acts where its owner decided otherwise.
const DAY: i64 = 24 * 3600;

/// What a call of the Boss's answers, and by what.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Answer {
    /// the question's event, as the call names it
    question: String,
    rule: String,
    /// the call's row of the journal
    row: i64,
    /// the owner's own, which he dictated or confirmed: no rule bounds it, and nothing of it is the Boss's (AC-333)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    his: bool,
}

impl Answer {
    /// The answer `args` give, none where they name neither a question nor a rule.
    pub fn of(args: &Value, row: i64) -> Option<Answer> {
        let given = |name: &str| args[name].as_str().unwrap_or_default();
        // a rule may come as its line stands, with its number
        let (question, rule) = (one_line(given("question")), rule_of(given("rule")).unwrap_or_default());
        (!question.is_empty() || !rule.is_empty()).then_some(Answer { question, rule, row, his: false })
    }

    /// The owner's own word, whatever stands open where it goes.
    pub fn his() -> Answer {
        Answer { his: true, ..Answer::default() }
    }

    pub fn is_his(&self) -> bool {
        self.his
    }

    /// `words` as they stand on the task, the rule quoted under them.
    pub fn said(&self, words: &str) -> String {
        if self.his { return words.trim().into(); }
        format!("{}\n\nBy the standing rule: “{}”", words.trim(), self.rule)
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A line of the Standing rules as a call may name it: without its number or its bullet; a heading and a blank line are none.
fn rule_of(line: &str) -> Option<String> {
    let line = line.trim();
    let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
    let numbered = (digits.len() < line.len()).then(|| digits.strip_prefix(['.', ')'])).flatten();
    let bare = numbered.or_else(|| line.strip_prefix(['-', '*', '•'])).filter(|rest| rest.starts_with(char::is_whitespace)).unwrap_or(line);
    let bare = one_line(bare);
    (!bare.is_empty() && !bare.starts_with('#')).then_some(bare)
}

/// A question of a task that no human answered.
struct Open {
    question: String,
    /// its task's
    project: String,
    /// its agent marked it operational, and it does not ask for a finished result to be accepted, which closes a task
    operational: bool,
    /// a human's answer to it is kept, and goes once its session takes it (terminum-dispatcher.md AC-285)
    kept: bool,
    /// the Boss answered it once: what the owner overruled, or moved back to themselves, is theirs
    answered: bool,
}

/// An answer of the Boss's `a` reached its agent: its run did not end before it took the words.
const REACHED: &str = "NOT EXISTS (SELECT 1 FROM runs r WHERE r.id = a.run AND r.state IN ('gone', 'closed', 'left') AND r.prompt IS NOT NULL)";

/// The open questions of `tasks` (store keys), and those asked in `conversation`, by a task no longer linked to it too: in
/// WAIT FOR HUMAN, or failed with no answer.
fn open(tx: &Transaction, tasks: &[String], conversation: Option<&str>) -> Result<Vec<Open>, String> {
    let found = ops::rows(tx, &format!("SELECT t.slug, t.status, q.id, t.project, coalesce(json_extract(q.data, '$.question.kind') = 'operational' AND json_extract(q.data, '$.question.closes') IS NOT 1, 0),
            EXISTS (SELECT 1 FROM answer_waits k WHERE k.task = t.id), max(a.row) IS NOT NULL, coalesce(max(a.row IS NOT NULL AND a.reversed_at IS NULL), 0)
        FROM tasks t JOIN events q ON q.rowid = (SELECT max(e.rowid) FROM events e WHERE e.task = t.id AND e.kind = 'comment' AND json_extract(e.data, '$.questions') IS NOT NULL)
        LEFT JOIN boss_answers a ON a.task = t.id AND a.question = q.id AND {REACHED}
        WHERE t.status IN ('WAIT FOR HUMAN', 'FAILED') AND (t.id IN (SELECT value FROM json_each(?1))
            OR EXISTS (SELECT 1 FROM events e WHERE e.task = t.id AND json_extract(e.data, '$.asked_in') = ?2))
        GROUP BY t.id ORDER BY t.number"), (json!(tasks).to_string(), conversation), |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?,
        Open { question: r.get(2)?, project: r.get(3)?, operational: r.get(4)?, kept: r.get(5)?, answered: r.get(6)? }, r.get::<_, bool>(7)?)))?;
    let mut open = Vec::new();
    for (id, status, asked, stands) in found {
        let theirs = ops::answers(tx, &id)?.is_some_and(|said| !said.is_empty());
        // one the Boss answered, whose agent failed of something else since, asks nobody
        if asked.kept || !(theirs || status == "FAILED" && stands) {
            open.push(asked);
        }
    }
    Ok(open)
}

/// Whether the Boss's words may go to the tasks `ids`, with all their runs would bring, and into the session at `place`: a
/// question of the owner's stands in none, but the one `answer` is to, and the owner decided against it in none. His own
/// words go anywhere but over an answer a human gave.
pub(crate) fn may(tx: &Transaction, project: &str, ids: &[String], place: Place, answer: Option<&Answer>) -> Result<(), String> {
    let mut keys: Vec<String> = Vec::new();
    for id in ids {
        keys.extend(goes_with(tx, id)?.into_iter().map(|t| t.key));
    }
    let his = answer.is_some_and(Answer::is_his);
    if !his { acts(tx, &keys, place)?; }
    let open = open(tx, &keys, place.conversation)?;
    if open.iter().any(|q| q.kept) {
        return Err("A human answered this question: their answer goes in as soon as its session can take it.".into());
    }
    if his { return Ok(()) }
    let theirs = || if open.is_empty() { Ok(()) } else { Err(OWNERS.to_string()) };
    let Some(answer) = answer else { return theirs() };
    if answer.question.is_empty() {
        return theirs().and(Err("rule goes with question: the ID of the question it answers.".into()));
    }
    let asked = open.iter().find(|q| q.question == answer.question).ok_or(CHANGED)?;
    if open.len() > 1 || !asked.operational || asked.answered || asked.project != project || !constitution::rules(tx, project)?.lines().filter_map(rule_of).any(|rule| rule == answer.rule) {
        return Err(OWNERS.into());
    }
    Ok(())
}

/// Whether `answer`'s question was asked in `conversation`: an answer typed elsewhere reaches nobody who asked.
pub(super) fn asked_there(tx: &Transaction, answer: &Answer, conversation: &str) -> Result<(), String> {
    if answer.his || crate::tasks::choices::asked_in(tx, &answer.question)?.as_deref() == Some(conversation) { Ok(()) } else { Err("The question was asked in another session: answer it there, or with run_task.".into()) }
}

/// Refused while a day has not gone by since the owner decided otherwise, or prompted there, on one of the tasks `keys`, a
/// task of the run it was about among them, or in the session at `place`.
pub(crate) fn acts(tx: &Transaction, keys: &[String], place: Place) -> Result<(), String> {
    let decided: bool = tx.query_row("SELECT EXISTS (SELECT 1 FROM boss_answers a LEFT JOIN runs r ON r.id = a.run WHERE max(coalesce(a.reversed_at, 0), coalesce(a.prompted_at, 0)) > ?1
        AND (a.task IN (SELECT value FROM json_each(?2)) OR a.run IN (SELECT m.run FROM run_tasks m WHERE m.task IN (SELECT value FROM json_each(?2))) OR coalesce(r.agent_session, a.conversation) = ?3 OR coalesce(r.pane_key, a.session) = ?4))",
        (ops::now() - DAY, json!(keys).to_string(), place.conversation, place.pane), |r| r.get(0)).map_err(sql)?;
    if decided { Err(DECIDED.into()) } else { Ok(()) }
}

/// `answer` goes to its agent with run `run`: from here on it counts. It is given with it where the run is at work, else
/// once its agent takes its words (`took`).
pub(crate) fn given(tx: &Transaction, answer: &Answer, run: &str) -> Result<(), String> {
    if answer.his { return Ok(()) }
    let at_work = !runs::by_id(tx, run)?.is_starting();
    record(tx, answer, Some(run), Place::default(), at_work)?;
    met(tx, answer)
}

/// The agent of run `run` took its first words: what they answer is given.
pub(crate) fn took(tx: &Transaction, run: &str) -> Result<(), String> {
    tx.execute("UPDATE boss_answers SET given_at = ?2 WHERE run = ?1 AND given_at IS NULL", (run, ops::now())).map(drop).map_err(sql)
}

/// A human answered the question while the words of `answer` were on their way: theirs stands, as over any answer of the Boss's.
fn met(tx: &Transaction, answer: &Answer) -> Result<(), String> {
    let (key, id): (String, String) = tx.query_row("SELECT t.id, t.slug FROM events q JOIN tasks t ON t.id = q.task WHERE q.id = ?1", [&answer.question], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)?;
    match ops::answers(tx, &id)? {
        Some(said) if !said.is_empty() => commented(tx, &key, &said.join("\n\n"), ops::now()),
        _ => Ok(()),
    }
}

/// Whether the owner decided since run `run` was made, which did not take its first prompt yet, against what it was made for.
pub(crate) fn called_off(tx: &Transaction, run: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM runs WHERE id = ?1 AND overruled = 1 AND prompt IS NOT NULL)", [run], |r| r.get(0)).map_err(sql)
}

fn record(tx: &Transaction, answer: &Answer, run: Option<&str>, place: Place, given: bool) -> Result<(), String> {
    tx.execute("INSERT INTO boss_answers (row, project, task, question, rule, run, session, conversation, given_at)
        SELECT ?1, t.project, t.id, q.id, ?3, ?4, ?5, ?6, ?7 FROM events q JOIN tasks t ON t.id = q.task WHERE q.id = ?2",
        (answer.row, &answer.question, &answer.rule, run, place.pane, place.conversation, given.then(ops::now))).map(drop).map_err(sql)
}

/// Run `run`, still starting, ends there: what it was to answer is not answered.
pub(crate) fn missed(tx: &Transaction, run: &str) -> Result<(), String> {
    tx.execute("DELETE FROM boss_answers WHERE run = ?1 AND reversed_at IS NULL", [run]).map(drop).map_err(sql)
}

/// A text that answers went into its session: as a run's answer, a comment of the Boss's on the task, which goes on.
pub(super) fn typed(tx: &Transaction, text: &kept::Kept, answer: &Answer) -> Result<(), String> {
    if answer.his { return Ok(()) }
    let (user, at) = (seat::user(tx, &text.project)?.0, ops::now());
    record(tx, answer, None, Place { conversation: Some(&text.facts.conversation), pane: Some(&text.key) }, true)?;
    let task: String = tx.query_row("SELECT t.slug FROM events q JOIN tasks t ON t.id = q.task WHERE q.id = ?1", [&answer.question], |r| r.get(0)).map_err(sql)?;
    ops::comment_as(tx, &user, Some(Voice::Boss), &task, &answer.said(&text.text), at)?;
    // another task of the session may be the one in work: the words are there all the same
    if let Err(error) = ops::move_marked(tx, &user, &task, "IN PROGRESS", Some(("by_rule", "answered by a standing rule")), at) {
        tracing::info!(event = "boss.answer", task, %error);
    }
    met(tx, answer)
}

/// A human's words on task `key`, an answer to its last question as every comment of theirs is (AC-157): the Boss's is reversed.
pub(crate) fn commented(tx: &Transaction, key: &str, words: &str, at: i64) -> Result<(), String> {
    let done: bool = tx.query_row("SELECT status = 'DONE' FROM tasks WHERE id = ?1", [key], |r| r.get(0)).map_err(sql)?;
    if done { Ok(()) } else { overruled(tx, key, "answered by the owner", words, at) }
}

/// A human took task `key` out of DONE: so is the Boss's answer it was finished by.
pub(crate) fn reopened(tx: &Transaction, key: &str, at: i64) -> Result<(), String> {
    overruled(tx, key, "reopened by the owner", "Reopened.", at)
}

fn overruled(tx: &Transaction, key: &str, how: &str, words: &str, at: i64) -> Result<(), String> {
    let last = crate::tasks::comments::last_question(tx, key)?;
    let row: Option<(String, i64)> = tx.query_row(&format!("SELECT a.project, a.row FROM boss_answers a JOIN events q ON q.id = a.question
        WHERE a.task = ?1 AND q.rowid = ?2 AND a.reversed_at IS NULL AND {REACHED} ORDER BY a.row DESC LIMIT 1"), (key, last), |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
    row.map_or(Ok(()), |(project, row)| reverse(tx, &project, row, how, words, at))
}

/// A human prompted at `at` (unix ms) in `conversation`, where answers of the Boss's went. What the prompt is about terminumd
/// does not judge: no answer counts as reversed by it, and the Boss hears nothing of it; but it leaves the session and what it
/// answered there to them for a day, as if they had decided.
pub(super) fn prompted(tx: &Transaction, conversation: &str, at: i64) -> Result<(), String> {
    let given = ops::rows(tx, "SELECT a.project, a.row, a.task, q.rowid FROM boss_answers a JOIN tasks t ON t.id = a.task JOIN events q ON q.id = a.question LEFT JOIN runs r ON r.id = a.run
        WHERE coalesce(r.agent_session, a.conversation) = ?1 AND a.given_at <= ?2 AND a.reversed_at IS NULL AND t.status <> 'DONE'", (conversation, at / 1000),
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?)))?;
    for (project, row, task, question) in given {
        if crate::tasks::comments::last_question(tx, &task)? == Some(question) {
            tx.execute("UPDATE boss_answers SET prompted_at = ?2 WHERE row = ?1", (row, at / 1000)).map_err(sql)?;
            theirs(tx, &project, row, at / 1000)?;
        }
    }
    Ok(())
}

/// The owner's Wrong on `project`'s row of the journal.
pub(crate) fn wrong(tx: &Transaction, project: &str, row: i64, at: i64) -> Result<(), String> {
    let stands: bool = tx.query_row(&format!("SELECT EXISTS (SELECT 1 FROM boss_answers a WHERE a.row = ?1 AND a.project = ?2 AND a.reversed_at IS NULL AND {REACHED})"), (row, project), |r| r.get(0)).map_err(sql)?;
    if stands { reverse(tx, project, row, "marked wrong", "Wrong.", at) } else { Err("That row holds no answer of the Boss's that still stands.".into()) }
}

/// The answer of `row` no longer stands, `how` and in the owner's `words`, which reach the Boss as a remark on its row.
fn reverse(tx: &Transaction, project: &str, row: i64, how: &str, words: &str, at: i64) -> Result<(), String> {
    tx.execute("UPDATE boss_answers SET reversed_at = ?2, how = ?3 WHERE row = ?1", (row, at, how)).map_err(sql)?;
    journal::remark(tx, project, row, &journal::remark_of(words), at)?;
    theirs(tx, project, row, at)
}

/// What the Boss had set going where the answer of `row` went and has not happened yet is called off: the owner took it over.
fn theirs(tx: &Transaction, project: &str, row: i64, at: i64) -> Result<(), String> {
    let (task, run, session, conversation): (String, Option<String>, Option<String>, Option<String>) = tx.query_row("SELECT a.task, a.run, coalesce(r.pane_key, a.session), coalesce(r.agent_session, a.conversation)
        FROM boss_answers a LEFT JOIN runs r ON r.id = a.run WHERE a.row = ?1", [row], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(sql)?;
    let mut keys = vec![task];
    if let Some(run) = &run {
        for id in runs::by_id(tx, run)?.ids {
            keys.push(ops::key_of(tx, &id)?);
        }
    }
    let place = Place { conversation: conversation.as_deref(), pane: session.as_deref() };
    kept::decided(tx, project, &keys, place)?;
    super::acts::decided(tx, project, &keys, place, at)?;
    tx.execute("UPDATE runs SET overruled = 1 WHERE prompt IS NOT NULL AND (id = ?1 OR started_by GLOB 'boss:*'
        AND (agent_session = ?3 OR id IN (SELECT run FROM run_tasks WHERE task IN (SELECT value FROM json_each(?2)))))", (run, json!(keys).to_string(), place.conversation)).map_err(sql)?;
    waits::boss_called_off(tx, &keys, DECIDED)
}

/// How many answers `project`'s Boss gave from `from` up to `to`, each as its agent took it, and how many of them its owner
/// reversed.
pub(super) fn counted(tx: &Transaction, project: &str, from: i64, to: i64) -> Result<(i64, i64), String> {
    tx.query_row("SELECT count(*), count(a.reversed_at) FROM boss_answers a WHERE a.project = ?1 AND a.given_at >= ?2 AND a.given_at < ?3", (project, from, to), |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)
}

/// What the journal's rows of answers that reached their agent say beside their act, as SQL on `boss_journal`: the question,
/// the rule, and how it was reversed.
pub(super) fn of_row() -> String {
    format!("(SELECT json_object('question', substr(q.text, 1, 600), 'rule', a.rule, 'reversed', a.how) FROM boss_answers a LEFT JOIN events q ON q.id = a.question WHERE a.row = boss_journal.id AND {REACHED})")
}
