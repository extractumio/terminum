// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-241: one ordinary task comment for each qualifying signal and task.

use rusqlite::{OptionalExtension, Transaction};

use crate::dispatcher::runs::STILL;
use crate::tasks::{comments, ops::{self, rows, sql}};

use super::{Signal, holds::{self, Hold}, incidents, outcomes, problem_text::{number, words as plain}, signals::{self, State}};

/// Tasks to tell after commit, each with the comment whose notice goes to its linked agent, if any (AC-241).
pub(crate) type Nudges = Vec<(String, Option<String>)>;

/// A task the comment goes on: `worked` when it is the signal's own subject and a session is linked to it, so the
/// signal's incident is that session's to hear of. A task only a hold names is not what the incident is about.
struct On { key: String, slug: String, worked: bool }

/// A signal's tasks: its subject's open tasks, then any task one of its holds in effect names, whatever its status.
fn tasks(tx: &Transaction, s: &Signal, held: &[Hold]) -> Result<Vec<On>, String> {
    let subject = match s.subject_kind.as_str() {
        "session" => s.subject_id.split_once('/').map(|(_, id)| id),       // `<agent>/<conversation>` (samples.rs)
        "task" => Some(s.subject_id.as_str()),
        _ => None,
    };
    let mut found = match subject {
        None => Vec::new(),
        Some(subject) => rows(tx, &format!("SELECT t.id, t.slug, t.session_key IS NOT NULL FROM tasks t WHERE t.project = ?1 AND t.archived_at IS NULL
            AND t.status NOT IN ('DONE', 'FAILED') AND (
                (?2 = 'task' AND (t.id = ?3 OR t.slug = ?3)) OR (?2 = 'session' AND EXISTS (
                    SELECT 1 FROM runs r JOIN run_tasks rt ON rt.run = r.id WHERE rt.task = t.id AND r.project = ?1
                      AND {STILL} AND (r.pane_key = ?3 OR r.agent_session = ?3) AND r.pane_key = t.session_key)))"),
            (&s.project, &s.subject_kind, subject), |r| Ok(On { key: r.get(0)?, slug: r.get(1)?, worked: r.get(2)? }))?,
    };
    for slug in held.iter().filter_map(|h| h.task.as_ref()) {
        if found.iter().any(|on| &on.slug == slug) { continue; }
        found.push(tx.query_row("SELECT id, slug, session_key IS NOT NULL AND ?2 = 'task' AND ?3 IN (id, slug) FROM tasks WHERE id = ?1",
            (ops::key_of(tx, slug)?, &s.subject_kind, &s.subject_id),
            |r| Ok(On { key: r.get(0)?, slug: r.get(1)?, worked: r.get(2)? })).map_err(sql)?);
    }
    Ok(found)
}

fn drifts(s: &Signal) -> bool {
    matches!(s.detector.as_str(), "drift.loop" | "drift.diff_outlier" | "drift.stale_plan")
}

/// Starts the comment's paragraph of a known problem, which leaves it with the problem.
const PROBLEM: &str = "\n\nRegister problem ";

/// The comment's words for one task, by its reasons.
fn words(s: &Signal, problem: Option<&(i64, String)>, held: &[&Hold], incident: Option<&str>) -> String {
    let mut lead = Vec::new();
    if !held.is_empty() {
        let labels: Vec<_> = held.iter().map(|h| h.label).collect();
        lead.push(format!("Supervisor held this work: {}.", labels.join("; ")));
    }
    lead.extend(incident.map(str::to_string));
    if lead.is_empty() {
        lead.push(if problem.is_some() { "Supervisor identified a known problem on this task." }
            else { "Supervisor detected drift in this session." }.into());
    }
    let mut words = format!("{}\n\n{} measured {} against a baseline of {} (threshold {}). Signal `{}`.",
        lead.join("\n\n"), plain(&s.metric), number(s.measure.value), number(s.measure.baseline), number(s.measure.threshold), s.fingerprint);
    if let Some((id, cause)) = problem {
        words.push_str(&format!("{PROBLEM}{id}. Recorded hypothesis: {cause}"));
    }
    if drifts(s) || incident.is_some() { words.push_str("\n\nReassess the work and ask the owner if a decision is needed."); }
    for h in held {
        words.push_str(&format!("\n\nUndo hold {}: {}.", h.id, h.undo));
    }
    words
}

/// Writes or updates each task's one comment. An added comment's notice always goes; an updated one's only for news:
/// a hold (`updates`), an incident it did not name yet or its first judged reason, never a repeat (AC-241). A comment for an incident
/// alone is no decision to judge: its signal often outlives it (money stays spent), and two wrong nudges would open
/// the breaker that keeps the rule's critical alerts from the owner (AC-247). It also keeps the numbers it came with:
/// each rewrite is a store change that makes the next pass due, so one that grows with the clock would never end (AC-217).
fn comment(tx: &Transaction, s: &Signal, updates: bool, at: i64) -> Result<Nudges, String> {
    if s.level == 0 || !matches!(s.state, State::New | State::Raised | State::Recurred) {
        return Ok(Vec::new());
    }
    let problem: Option<(i64, String)> = tx.query_row("SELECT p.id, p.hypothesis
        FROM supervisor_problem_signals y JOIN supervisor_problems p ON p.id = y.problem
        WHERE y.fingerprint = ?1 AND p.project = ?2 AND p.state IN ('confirmed', 'fix_in_work', 'watching', 'recurred')",
        (&s.fingerprint, &s.project), |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
    let held: Vec<Hold> = holds::list(tx, &s.project)?.into_iter().filter(|h| h.signal == s.fingerprint).collect();
    let open = incidents::open_incident_of(tx, &s.fingerprint)?;
    let mut written = Vec::new();
    for On { key, slug: task, worked } in tasks(tx, s, &held)? {
        let on: Vec<&Hold> = held.iter().filter(|h| h.task.is_none() || h.task.as_deref() == Some(&task)).collect();
        let incident = open.filter(|_| worked).map(|id| format!("Supervisor opened critical incident {id} on this task."));
        let decision = !on.is_empty() || problem.is_some() || drifts(s);
        if !decision && incident.is_none() { continue; }
        let words = words(s, problem.as_ref(), &on, incident.as_deref());
        let current: Option<(String, String)> = tx.query_row("SELECT e.id, e.text FROM supervisor_nudges n
            JOIN events e ON e.id = n.event WHERE n.fingerprint = ?1 AND n.task = ?2",
            (&s.fingerprint, &key), |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
        let (event, news) = if let Some((event, said)) = current {
            let alone = |i: &String| said.starts_with(i) && !said.contains(PROBLEM);
            if said == words || (!decision && incident.as_ref().is_some_and(alone)) { continue; }
            tx.execute("UPDATE events SET text = ?2, edited_at = ?3 WHERE id = ?1", (&event, &words, at)).map_err(sql)?;
            let news = updates || incident.is_some_and(|i| !said.contains(&i))
                || (decision && outcomes::find(tx, &s.project, outcomes::Kind::Nudge, &event)?.is_none());
            (event, news)
        } else {
            let author = crate::roles::supervisor::author(tx, &s.project)?;
            let event = comments::comment(tx, &author, &task, &words, at)?;
            tx.execute("INSERT INTO supervisor_nudges VALUES (?1, ?2, ?3)", (&s.fingerprint, &key, &event)).map_err(sql)?;
            (event, true)
        };
        if decision {
            outcomes::record(tx, s, outcomes::Kind::Nudge, &event, &key, "", at)?;
        }
        written.push((task, news.then_some(event)));
    }
    Ok(written)
}

/// An applied hold's comments (AC-241): its signal's one comment on each task, added or updated, with its notice.
pub(super) fn held(tx: &Transaction, s: &Signal, at: i64) -> Result<Nudges, String> {
    comment(tx, s, true, at)
}

/// The comments of a pass. An incident counts whatever the measured scores: a round's escalation raised it (AC-213).
pub(super) fn collected(tx: &Transaction, project: &str, evaluation: i64, at: i64) -> Result<Nudges, String> {
    let ids = rows(tx, "SELECT s.fingerprint FROM supervisor_signals s WHERE s.project = ?1 AND s.last_seen = ?2
        AND (coalesce(max(json_extract(s.scores, '$.impact'), json_extract(s.scores, '$.blast'),
            json_extract(s.scores, '$.reversibility')), 0) >= 1
          AND (s.detector IN ('drift.loop','drift.diff_outlier','drift.stale_plan')
            OR EXISTS (SELECT 1 FROM supervisor_holds h WHERE h.fingerprint = s.fingerprint AND h.shadow = 0
                AND h.released_at IS NULL)
            OR EXISTS (SELECT 1 FROM supervisor_problem_signals y WHERE y.fingerprint = s.fingerprint))
          OR s.subject_kind IN ('task','session') AND EXISTS (SELECT 1 FROM supervisor_incident_signals m JOIN supervisor_incidents i ON i.id = m.incident
                WHERE m.fingerprint = s.fingerprint AND i.closed_at IS NULL))",
        (project, evaluation), |r| r.get::<_, String>(0))?;
    let mut added = Vec::new();
    if ids.is_empty() { return Ok(added); }
    let saved = super::settings::read(tx, project)?.settings;
    let attach = super::attach::read(tx, project)?;
    let weekly = super::config_lifecycle::on_weekly(tx, project)?;
    for id in ids {
        let signal = signals::get(tx, project, &id)?;
        if let Ok(rule) = super::Rule::named(&signal.detector)
            && super::config_lifecycle::mode(&saved, attach.as_ref(), &saved.detector(rule), &weekly, at) != super::Mode::Live
        {
            continue;
        }
        added.extend(comment(tx, &signal, false, at)?);
    }
    Ok(added)
}
