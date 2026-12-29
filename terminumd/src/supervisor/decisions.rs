// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-240: a round's choice grounded in a register problem and its recorded evidence, a passed charter date and
//! drifting sessions. Each is decided by changing nothing and listed for the owner (`taken`).

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{dispatcher::plan, tasks::{comments, ops::{self, rows, sql}}};

use super::{flow, problem_text::{signal_link, task_link}, register, signals, taken::{self, Done, words::{self, Choosing, Drifting}}};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind { FixOptions, StandingRule, Budget, DesignSignoff, Hold, OpenBreaker, Routine }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proposal {
    problem: i64,
    kind: Kind,
    why: String,
    recommend_why: String,
    waiting: String,
    recommended: String,
    options: Vec<OptionLabel>,
    /// A standing rule's: the event ID of one asking of the recurring question it ends.
    #[serde(default)]
    recurring: Option<String>,
}

/// `work`: whether choosing it leaves work to do.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OptionLabel { id: String, label: String, work: bool }

/// A proposal's words and options as kept in `choices`; those of an older terminum hold no `work` and no words apart.
#[derive(Deserialize, Serialize)]
pub(super) struct Kept {
    pub recommended: String,
    pub options: Vec<KeptOption>,
    /// Why that one.
    #[serde(default)]
    pub because: String,
    /// The cost of waiting, in words.
    #[serde(default)]
    pub waiting: String,
}

/// `work`: whether it leaves work to do, unknown for one an older terminum kept.
#[derive(Deserialize, Serialize)]
pub(super) struct KeptOption { pub id: String, pub label: String, #[serde(default)] pub work: Option<bool> }

fn prose(text: &str) -> Result<String, String> {
    let clean = crate::plans::rules::clean_with(text, false);
    if clean.is_empty() || clean.chars().count() > 600 {
        return Err("Give each decision explanation in 1–600 characters.".into());
    }
    Ok(clean)
}

pub(super) fn propose(tx: &Transaction, project: &str, run: Option<&str>, draft: Proposal, at: i64) -> Result<Value, String> {
    let p = register::get(tx, project, draft.problem, at)?;
    let scope: Option<String> = tx.query_row("SELECT fingerprint FROM supervisor_rounds
        WHERE run = ?1 AND project = ?2 AND failure IS NULL",
        (run, project), |r| r.get(0)).optional().map_err(sql)?;
    if !p.active() || !p.yardstick.iter().any(|y| Some(&y.fingerprint) == scope.as_ref()) {
        return Err("A decision requires this round's signal on an open register problem.".into());
    }
    if draft.options.len() < 2 { return Err("Give at least two options.".into()); }
    // a question's rules for IDs and labels hold here too (AC-230)
    let labels = draft.options.iter().map(|o| json!({"id": o.id, "label": o.label})).collect::<Vec<_>>();
    comments::normalized_question(&json!({"kind": "strategic", "recommended": draft.recommended, "options": labels}))?;
    let (why, because, waiting) = (prose(&draft.why)?, prose(&draft.recommend_why)?, prose(&draft.waiting)?);
    let options = draft.options.into_iter().map(|o| Ok(KeptOption { label: prose(&o.label)?, id: o.id, work: Some(o.work) }))
        .collect::<Result<Vec<_>, String>>()?;
    let mut words = vec![why.as_str(), &because, &waiting];
    words.extend(options.iter().map(|o| o.label.as_str()));
    taken::plain::check(&words)?;
    let choices = Kept { recommended: draft.recommended, options, because, waiting };
    let kind = serde_json::to_value(draft.kind).map_err(|e| e.to_string())?;
    let kind = kind.as_str().ok_or("Unknown decision kind.")?;
    let mut evidence = Vec::new();
    for yardstick in &p.yardstick {
        let s = signals::get(tx, project, &yardstick.fingerprint)?;
        evidence.push((s.fingerprint, s.evidence));
    }
    evidence.sort_by(|a, b| a.0.cmp(&b.0));
    let recurring = match (matches!(draft.kind, Kind::StandingRule), draft.recurring) {
        (true, Some(event)) => {
            let asking = flow::events(event.clone());
            if !evidence.iter().any(|(_, ids)| ids.contains(&asking)) {
                return Err("Name a question event from this problem's signal evidence.".into());
            }
            Some(recurring_question(tx, project, &event, at)?)
        }
        (true, None) => return Err("A standing rule names the recurring question it ends: give recurring, the event ID of one asking.".into()),
        (false, Some(_)) => return Err("Only a standing rule names a recurring question.".into()),
        (false, None) => None,
    };
    // The recurring question joins the hash only where named, so other kinds keep their recorded identities.
    let encoded = match &recurring {
        Some(question) => serde_json::to_vec(&(&evidence, question)),
        None => serde_json::to_vec(&evidence),
    }.map_err(|e| e.to_string())?;
    let hash = crate::auth::crypto::sha256_hex(&encoded);
    let previous: Option<i64> = tx.query_row("SELECT id FROM supervisor_decisions d WHERE problem = ?1 AND kind = ?2 AND evidence = ?3
        AND (d.published OR d.source_run = ?4 OR EXISTS (
            SELECT 1 FROM supervisor_rounds q WHERE q.run = d.source_run AND q.failure IS NULL AND q.finding IS NOT NULL))",
        (p.id, kind, &hash, run), |r| r.get(0)).optional().map_err(sql)?;
    if let Some(id) = previous {
        return Ok(json!({"decision": id, "already_recorded": true}));
    }
    let id: i64 = tx.query_row("INSERT INTO supervisor_decisions (project, problem, kind, evidence, question, source_run, choices, recurring)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
        ON CONFLICT (problem, kind, evidence) DO UPDATE SET question = excluded.question,
            source_run = excluded.source_run, choices = excluded.choices RETURNING id",
        (project, p.id, kind, &hash, &why, run, signals::encode(&choices)?, recurring), |r| r.get(0)).map_err(sql)?;
    Ok(json!({"decision": id, "recorded": true, "awaiting_finding": true}))
}

/// The text of a question asked in this project more than once, by one asking's event ID.
fn recurring_question(tx: &Transaction, project: &str, event: &str, at: i64) -> Result<String, String> {
    let events = flow::project_events();
    let text: String = tx.query_row(&format!("{events} SELECT text FROM project_events WHERE id = ?3 AND {} AND text IS NOT NULL",
        flow::ASKED), (project, at, event), |r| r.get(0)).optional().map_err(sql)?
        .ok_or("No question with that event ID in this project.")?;
    let askings: i64 = tx.query_row(&format!("{events} SELECT count(*) FROM (SELECT 1 FROM project_events
        WHERE text = ?3 AND {} LIMIT 2)", flow::ASKED), (project, at, &text), |r| r.get(0)).map_err(sql)?;
    if askings < 2 { return Err("That question was asked once. A standing rule ends a recurring question.".into()); }
    Ok(text)
}

/// Lists each choice whose finding was accepted.
pub(super) fn advance(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    if !register::advisor_enabled(tx, project)? { return Ok(()); }
    let ready = rows(tx, "SELECT d.id, d.source_run FROM supervisor_decisions d JOIN supervisor_rounds q ON q.run = d.source_run
        WHERE d.project = ?1 AND q.project = d.project AND NOT d.published
            AND q.finding IS NOT NULL AND q.failure IS NULL ORDER BY d.id LIMIT 20",
        [project], |r| Ok((r.get::<_, i64>(0)?, format!("{}:{}", r.get::<_, i64>(0)?, r.get::<_, String>(1)?))))?;
    for (id, source) in ready {
        tx.execute("UPDATE supervisor_decisions SET published = 1 WHERE id = ?1", [id]).map_err(sql)?;
        // one whose problem closed meanwhile too, its entry saying so: what was found is not lost
        let card = card(tx, project, &source, at)?.ok_or("The choice just read is gone.")?;
        taken::put(tx, project, taken::Kind::Choice, &source, &card, at)?;
    }
    Ok(())
}

/// The choice an entry's `source` names, `<id>:<run>`: a number alone is given again once its round is dropped with its
/// host's runs.
const CHOICE: &str = "d.project = ?1 AND d.id = CAST(?2 AS INTEGER) AND d.id || ':' || d.source_run = ?2";

/// The words of the choice `source` names, for the Supervisor screen; none: it was dropped.
pub(super) fn card(tx: &Transaction, project: &str, source: &str, at: i64) -> Result<Option<taken::Card>, String> {
    let found = tx.query_row(&format!("SELECT d.problem, d.kind, d.question, d.choices, d.recurring,
            (SELECT fingerprint FROM supervisor_rounds WHERE run = d.source_run)
        FROM supervisor_decisions d WHERE {CHOICE}"), (project, source), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?,
            r.get::<_, String>(2)?, signals::decode::<Kept>(r, 3)?, r.get::<_, Option<String>>(4)?, r.get::<_, Option<String>>(5)?))).optional().map_err(sql)?;
    let Some((problem, kind, why, kept, question, link)) = found else { return Ok(None) };
    let p = register::get(tx, project, problem, at)?;
    // an older terminum kept the whole question here
    let why = why.strip_prefix("Why you are needed:\n").and_then(|text| text.split_once("\n\n")).map_or(why.as_str(), |(why, _)| why);
    let fix = open_fix(tx, &p)?.map(|task| task.id);
    let choosing = Choosing { kind: &kind, problem: &p.title, why, kept: &kept, fix, question: question.as_deref(), link: link.map(|found| signal_link(project, &found)) };
    Ok(Some(words::choice(&choosing, at)))
}

/// The problem's newest fix task still to be done on the board.
fn open_fix(tx: &Transaction, p: &register::Problem) -> Result<Option<ops::Task>, String> {
    for id in p.tasks.iter().rev() {
        let task = ops::get(tx, id)?;
        if task.archived_at.is_none() && !plan::finished(&task.status) { return Ok(Some(task)); }
    }
    Ok(None)
}

/// Why the choice `source` names has nothing left to choose, if it has not.
pub(super) fn gone(tx: &Transaction, project: &str, source: &str) -> Result<Option<String>, String> {
    let found = tx.query_row(&format!("SELECT p.state, EXISTS (SELECT 1 FROM supervisor_decisions n WHERE n.problem = d.problem AND n.kind = d.kind
            AND n.published AND n.id > d.id)
        FROM supervisor_decisions d JOIN supervisor_problems p ON p.id = d.problem WHERE {CHOICE}"), (project, source),
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))).optional().map_err(sql)?;
    Ok(found.and_then(|(state, newer)| if register::is_active(&state) { newer.then(|| "A newer choice on the same problem replaced it.".into()) }
        else { Some("The problem it was about is closed.".into()) }))
}

/// The owner's choice of `option`: kept with the problem, where the next investigation reads it. One that leaves work
/// goes, as the owner's word, to the problem's open fix task, or to a new one, which nothing starts by itself (AC-238).
pub(super) fn choose(tx: &Transaction, project: &str, source: &str, option: &str, at: i64) -> Result<Done, String> {
    let (id, problem, kept) = tx.query_row(&format!("SELECT d.id, d.problem, d.choices FROM supervisor_decisions d WHERE {CHOICE}"), (project, source),
        |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, signals::decode::<Kept>(r, 2)?))).map_err(sql)?;
    let option = kept.options.iter().find(|o| o.id == option).ok_or("That choice has no such option.")?;
    let p = register::get(tx, project, problem, at)?;
    register::event(tx, problem, at, &p.state, &format!("The owner chose: {}", option.label))?;
    if option.work != Some(true) {
        let left = if option.work.is_some() { "Nothing else was left to do." } else { "No task was made for it." };
        return Ok(Done { came: format!("Kept with the problem. {left}"), ..Done::default() });
    }
    let (task, made) = match open_fix(tx, &p)? {
        Some(task) => (task, false),
        None => (ops::get(tx, &super::fix_tasks::make(tx, project, &p, at)?)?, true),
    };
    let comment = comments::from_screen(tx, &task.id, &format!("My choice, made on the Supervisor screen: {}", option.label), id, at)?;
    let went = if made { format!("{} was made for it, in TODO.", task_link(&task.id)) } else { format!("Your choice is on {}, the task for the fix.", task_link(&task.id)) };
    Ok(Done { came: format!("{went} {}", words::STARTS), task: Some(task), comment: Some(comment) })
}

pub(super) fn charter_due(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    let charter = super::settings::read(tx, project)?.settings.charter;
    for (field, due) in [("priorities", charter.priority_review_at), ("allocation", charter.allocation_review_at)] {
        let Some(due) = due.filter(|due| *due <= at) else { continue };
        taken::put(tx, project, taken::Kind::Charter, &format!("{field}:{due}"), &words::charter(project, field, due), at)?;
    }
    Ok(())
}

/// The sessions above their drift threshold whatever their impact (hook counters size none), listed once: a set inside
/// one listed before adds nothing, one with a session more replaces it. Reading their conversations is the owner's to
/// start: only the counters' subjects and figures are used. A session whose counters carry no figure is named, never counted.
pub(super) fn drift(tx: &Transaction, project: &str, at: i64) -> Result<(), String> {
    if !register::advisor_enabled(tx, project)? { return Ok(()); }
    let figure = |path: &str| format!("CASE WHEN json_type(measure, '{path}') IN ('integer', 'real') THEN json_extract(measure, '{path}') END");
    let (value, threshold) = (figure("$.value"), figure("$.threshold"));
    // max() picks each session's row with the largest excess; one without figures has none.
    let readings = rows(tx, &format!("SELECT subject_id, metric, {value}, {threshold}, max({value} - {threshold}) AS excess
        FROM supervisor_signals WHERE project = ?1 AND detector IN ('drift.loop', 'drift.subagents') AND subject_kind = 'session'
        AND state IN ('new','raised','recurred') AND last_seen >= ?2
        GROUP BY subject_id ORDER BY excess IS NULL, excess DESC, subject_id LIMIT 12"), (project, at - super::WEEK),
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Option<f64>>(2)?, r.get::<_, Option<f64>>(3)?)))?;
    let name = |session: &str| crate::plans::rules::clean_with(session, false);
    let (mut sessions, mut drifting, mut unknown) = (Vec::new(), Vec::new(), Vec::new());
    for (session, metric, value, limit) in readings {
        match (value, limit) {
            (Some(value), Some(limit)) if value > limit => {
                sessions.push(session.clone());
                drifting.push(Drifting { session, task: None, metric, value, limit });
            }
            (Some(_), Some(_)) => {}
            _ => unknown.push(name(&session)),
        }
    }
    if sessions.is_empty() { return Ok(()); }
    sessions.sort();
    let mut inside = Vec::new();
    for source in taken::sources(tx, project, taken::Kind::Drift)? {
        let Ok(listed) = serde_json::from_str::<Vec<String>>(&source) else { continue };
        if sessions.iter().all(|session| listed.contains(session)) { return Ok(()); }
        if listed.iter().all(|session| sessions.contains(session)) { inside.push(source); }
    }
    for source in inside { taken::replaced(tx, project, taken::Kind::Drift, &source)?; }
    // the task each worked on, read only now, for a set not listed yet
    for one in &mut drifting {
        // `<agent>/<conversation>` (samples.rs)
        one.task = tx.query_row("SELECT t.slug FROM runs r JOIN run_tasks m ON m.run = r.id JOIN tasks t ON t.id = m.task
            WHERE r.agent_session = ?1 AND t.project = ?2 ORDER BY r.rowid DESC LIMIT 1",
            (one.session.split_once('/').map_or("", |(_, id)| id), project), |r| r.get(0)).optional().map_err(sql)?;
        one.session = name(&one.session);
    }
    taken::put(tx, project, taken::Kind::Drift, &signals::encode(&sessions)?, &words::drift(&drifting, &unknown), at)
}
