// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-251: the design a task's agent gives and the verdicts on it, each a record of its gate and a comment on the task.

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::tasks::{ops::{self, NewTask, Task, sql}, tools::Who};
use crate::supervisor::{register, surfaces::Change};
use super::{BRIEF, Gate, author, get, reviews, words};

/// The most of one field, in bytes.
const FIELD_MOST: usize = 1600;

/// A task's design as its agent gave it: a shared contract's may be the note alone.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(in crate::supervisor) struct Brief {
    design_note: String,
    migration: String,
    rollback: String,
    paths: String,
}

impl Brief {
    pub(super) fn files(&self) -> Vec<String> {
        self.paths.lines().map(str::trim).filter(|p| !p.is_empty()).map(str::to_string).collect()
    }

    fn parts(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [("What changes", self.design_note.as_str()), ("What happens to what exists already", &self.migration), ("How to go back", &self.rollback)]
            .into_iter().filter(|(_, text)| !text.is_empty())
    }

    /// Its parts under their names, for its task's comment and its reviewer.
    pub(super) fn said(&self) -> String {
        self.parts().map(|(name, text)| format!("{name}:\n{text}")).collect::<Vec<_>>().join("\n\n")
    }

    /// The same for the owner, each part a quote of the agent's.
    pub(super) fn shown(&self) -> String {
        self.parts().map(|(name, text)| format!("{name}, in its agent's words:\n{}", words::quoted(text))).collect::<Vec<_>>().join("\n\n")
    }
}

/// A verdict as recorded.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(in crate::supervisor) struct Record {
    verdict: String,
    pub(super) compatibility: String,
    /// what a verdict of changes_requested asks for
    items: String,
    /// advice the author rejected, with its reasons
    rejected_advice: String,
    /// who reviewed, where the task's own session records another's review
    reviewer: String,
}

pub(super) struct Verdict {
    /// the user who recorded it
    by: String,
    pub approved: bool,
    /// the reviewer's name
    pub reviewer: String,
    pub scope: Vec<String>,
    pub at: i64,
    pub record: Record,
}

/// The newest verdict on `gate`'s design at `tier` or above.
pub(super) fn newest(tx: &Transaction, gate: &Gate, tier: u8) -> Result<Option<Verdict>, String> {
    let row: Option<(String, String, String, String, String, i64)> = tx.query_row("SELECT r.verdict, r.author, u.name, r.scope, r.record, r.at FROM supervisor_design_records r
        JOIN users u ON u.id = r.author WHERE r.task = ?1 AND r.role = 'architecture' AND r.tier >= ?2", (&gate.key, tier),
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).optional().map_err(sql)?;
    row.map(|(verdict, by, name, scope, record, at)| {
        let record: Record = serde_json::from_str(&record).map_err(|e| e.to_string())?;
        Ok(Verdict { by, at, approved: verdict == "approved", reviewer: if record.reviewer.is_empty() { name } else { record.reviewer.clone() },
            scope: serde_json::from_str(&scope).map_err(|e| e.to_string())?, record })
    }).transpose()
}

/// The verdict that stands: an approval of fewer files than the task changes by now stands no more.
pub(super) fn standing(tx: &Transaction, gate: &Gate) -> Result<Option<Verdict>, String> {
    Ok(newest(tx, gate, gate.tier)?.filter(|v| !v.approved || gate.scope.iter().all(|p| v.scope.contains(p))))
}

fn clean(text: &str) -> String { crate::plans::rules::clean(text).trim().to_owned() }

/// `text` as kept, `field` named in what refuses it; `needed`: it may not be empty.
fn prose(text: &str, field: &str, needed: bool) -> Result<String, String> {
    let text = clean(text);
    if text.len() > FIELD_MOST || needed && text.is_empty() {
        return Err(format!("Give {field} in 1–{FIELD_MOST} bytes."));
    }
    Ok(text)
}

/// A design given, or given anew after a review asked for changes or the change grew: what its agent hears.
pub(in crate::supervisor) fn brief(tx: &Transaction, task: &Task, by: &str, draft: &Brief, at: i64) -> Result<String, String> {
    let gate = marked(tx, task)?;
    let whole = gate.tier == 3;
    let design = Brief { design_note: prose(&draft.design_note, "design_note", true)?,
        migration: prose(&draft.migration, "migration (what happens to existing data and older versions)", whole)?,
        rollback: prose(&draft.rollback, "rollback (how to go back)", whole)?,
        paths: prose(&draft.paths, "paths (each file the design changes, one a line)", whole)? };
    let files: Vec<Change> = design.files().into_iter().map(|path| Change { path, added: false }).collect();
    if files.iter().any(|f| f.path.split('/').any(|part| part.is_empty() || part == "." || part == "..") || f.path.contains(['*', '?'])) {
        return Err("Use exact repository-relative paths, one per line.".into());
    }
    let lacking: Vec<String> = gate.scope.iter().filter(|p| whole && !design.files().contains(p)).cloned().collect();
    if !lacking.is_empty() { return Err(format!("{} also changes {}: add them to paths, and say in design_note what changes there.", task.id, words::files(&lacking))); }
    if gate.status == "escalated" { return Err("This design was approved and waits for the owner's sign-off: their answer comes as a comment on the task.".into()); }
    if let Some(card) = reviews::live(tx, &gate)? { return Err(format!("A review of this design runs now, in {}: wait for its verdict, a comment on the task.", card.id)); }
    let verdict = standing(tx, &gate)?;
    let covers = design.files().iter().all(|p| verdict.as_ref().is_some_and(|v| v.scope.contains(p)));
    if verdict.as_ref().is_some_and(|v| v.approved) && (gate.tier == 2 || covers) {
        return Err("This design is reviewed and approved: go on with it. A change of more such files opens its review again.".into());
    }
    // what stood before is answered by the new design: the next look judges that
    tx.execute("DELETE FROM supervisor_design_records WHERE task = ?1", [&task.key]).map_err(sql)?;
    let encoded = serde_json::to_string(&design).map_err(|e| e.to_string())?;
    tx.execute("UPDATE supervisor_design_gates SET brief = ?2, deadline = ?3, status = 'waiting', owner_question = NULL, blocker = NULL,
        opened = iif(?4, ?3, opened) WHERE task = ?1", (&task.key, encoded, at, super::signed(tx, &gate)?)).map_err(sql)?;
    ops::comment(tx, by, &task.id, &format!("Design note\n\n{}{}", design.said(), words::listed("\n\nFiles it changes:\n", &design.files())), at)?;
    let gate = marked(tx, task)?;
    Ok(format!("Your design is kept as a comment on {}. {}", task.id, reviews::next(tx, &gate, task, at)?))
}

/// The gate of `task`, or why there is none to answer.
fn marked(tx: &Transaction, task: &Task) -> Result<Gate, String> {
    get(tx, &task.key)?.filter(|gate| gate.project == task.project)
        .ok_or_else(|| "The Supervisor has not marked this task for a design review: nothing is asked of it.".into())
}

/// A verdict recorded by user `by` from session `key`: the project's reviewer's own run, another session, or the task's
/// own, which records another agent's review of a shared contract by name.
pub(in crate::supervisor) fn record(tx: &Transaction, task: &Task, by: &str, key: &str, draft: &Record, at: i64) -> Result<(String, Vec<String>), String> {
    let gate = marked(tx, task)?;
    let look = match reviews::of_session(tx, key)? {
        Some(card) => Some(reviews::look(tx, &gate, &card)?.ok_or("This review is over: its verdict is no longer needed. End your turn.")?),
        None if task.status == "DONE" => return Err("The task is DONE: its design is reviewed no more.".into()),
        None => None,
    };
    let approved = match draft.verdict.as_str() {
        "approved" => true,
        "changes_requested" => false,
        _ => return Err("Choose verdict approved or changes_requested.".into()),
    };
    let own = look.is_none() && (task.session.as_deref() == Some(key) || task.owner == by);
    if own && gate.tier == 3 {
        return Err(format!("The change of {} cannot be undone once it lands: its review must be recorded by another agent, from a session other than the one that does the work.", task.id));
    }
    let mut kept = Record { verdict: draft.verdict.clone(), compatibility: prose(&draft.compatibility, "compatibility", true)?,
        items: prose(&draft.items, "items (what to change and why, one a line)", !approved)?,
        rejected_advice: prose(&draft.rejected_advice, "rejected_advice", false)?, reviewer: String::new() };
    if own {
        kept.reviewer = prose(&draft.reviewer, "reviewer: the agent other than you that reviewed the design", true)?.lines().next().unwrap_or_default().chars().take(80).collect();
    }
    let advice = kept.rejected_advice.as_str();
    if !advice.is_empty() && advice != "None" && !advice.lines().all(|l| l.split_once('|').is_some_and(|(a, why)| !a.trim().is_empty() && !why.trim().is_empty())) {
        return Err("Write each rejected suggestion as advice | reason, or enter None.".into());
    }
    if gate.tier == 3 && look.is_none() {
        if gate.status != "waiting" { return Err("This design's review is complete: a new design is given by request_design_review.".into()); }
        if gate.brief.is_none() { return Err("The design comes first: its agent gives it by request_design_review.".into()); }
        if newest(tx, &gate, 3)?.is_some_and(|v| v.by != by) { return Err("A verdict on this design stands: its agent answers it with a new design first.".into()); }
    }
    if task.status == "DONE" { super::landed_before(tx, &gate, task, at)?; }
    // what the reviewer saw, whatever the task changed since
    let (tier, scope) = match &look {
        Some(look) => (look.tier, look.paths.clone()),
        None => (gate.tier, if gate.tier == 3 { gate.brief.as_ref().map(Brief::files).unwrap_or_default() } else { gate.scope.clone() }),
    };
    let encoded = serde_json::to_string(&kept).map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO supervisor_design_records (task, role, author, verdict, record, at, tier, scope)
        VALUES (?1,'architecture',?2,?3,?4,?5,?6,?7) ON CONFLICT(task, role) DO UPDATE SET author=excluded.author,
        verdict=excluded.verdict, record=excluded.record, at=excluded.at, tier=excluded.tier, scope=excluded.scope",
        rusqlite::params![task.key, by, kept.verdict, encoded, at, tier, json!(scope).to_string()]).map_err(sql)?;
    let name = if own { kept.reviewer.clone() } else { ops::user_name(tx, by)? };
    ops::comment(tx, by, &task.id, &said(&kept, &name, own), at)?;
    let mut changed = vec![task.id.clone()];
    match &look {
        Some(look) => {
            reviews::done(tx, by, &look.card, at)?;
            changed.push(look.card.id.clone());
        }
        None => reviews::end(tx, &gate, &format!("{name} reviewed the design meanwhile."), at)?,
    }
    if task.status == "DONE" {
        let mut text = format!("Your review is kept on {}.", task.id);
        if !approved {
            let made = follow_up(tx, task, by, &name, &kept.items, at)?;
            text = format!("{text} It has landed, so your items are a task of their own, {made}.");
            changed.push(made);
        }
        return Ok((format!("{text} End your turn."), changed));
    }
    if own {
        let next = if approved { "Go on with the design." } else { "Fix each item or reject it with a reason, then record the next verdict." };
        return Ok((format!("The review by {name} is kept on {}. {next}", task.id), changed));
    }
    let text = if approved { words::approved(&task.id, tier, &name, &gate.scope.iter().filter(|p| !scope.contains(p)).cloned().collect::<Vec<_>>()) } else { words::changes(&task.id, tier, &name, reviews::left(tx, &gate)?) };
    ops::notice(tx, &author(tx, &gate.project)?, &task.id, &text, json!({"design_gate": if approved { "approved" } else { "changes" }}), at)?;
    Ok((format!("Your review is kept on {} and its agent is told.{}", task.id, if look.is_some() { " End your turn." } else { "" }), changed))
}

/// A verdict as its task's comment says it.
fn said(r: &Record, name: &str, own: bool) -> String {
    let mut parts = vec![format!("Design review by {name}{}: {}.", if own { ", recorded by the task's own agent" } else { "" }, r.verdict.replace('_', " "))];
    for (title, text) in [("Items", &r.items), ("Existing data, older versions and callers", &r.compatibility), ("Advice rejected, with reasons", &r.rejected_advice)] {
        if !text.is_empty() { parts.push(format!("{title}:\n{text}")); }
    }
    parts.join("\n\n")
}

/// The one task of what a review still asks of work that landed meanwhile, made in the reviewer's name.
fn follow_up(tx: &Transaction, task: &Task, by: &str, name: &str, items: &str, at: i64) -> Result<String, String> {
    let (title, text) = words::follow_up(&task.id, name, items);
    let made = ops::create(tx, by, NewTask { title, text, project: Some(task.project.clone()), severity: Some("P2".into()),
        // an agent's words, as RUN then says of them; no limit of open tasks loses a verdict
        by_agent: Some(i64::MAX), ..NewTask::default() }, at)?;
    ops::log(tx, &task.key, by, "told", &format!("What the design review still asks for is {}.", made.id), Some(&json!({"design_gate": "follow_up", "made": made.id})), at)?;
    Ok(made.id)
}

pub(crate) fn task_tool(tx: &Transaction, task: &Task, who: &Who, tool: &str, value: &Value, at: i64) -> Result<(String, Vec<String>), String> {
    if who.project.as_deref() != Some(&task.project) || !register::advisor_enabled(tx, &task.project)? {
        return Err("The task needs a Supervisor design gate in this session's project.".into());
    }
    if task.archived_at.is_some() || task.status == "FAILED" { return Err("The task is closed.".into()); }
    let by = crate::tasks::tools::author(tx, who)?;
    if tool == BRIEF {
        if task.status == "DONE" { return Err("The task is closed.".into()); }
        let draft = serde_json::from_value(value.clone()).map_err(|_| "Give design_note, migration, rollback and paths as text.")?;
        return Ok((brief(tx, task, &by, &draft, at)?, vec![task.id.clone()]));
    }
    let draft = serde_json::from_value(value.clone()).map_err(|_| "Give verdict, compatibility, items, rejected_advice and reviewer as text.")?;
    record(tx, task, &by, &who.key, &draft, at)
}
