// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-251: the design gates. A task that changes what other parts rely on needs a review of its design by another agent;
//! one that changes what cannot be undone, the owner's sign-off after it. No review asks a human: what holds one up
//! is said on the task, to its agent and on the Supervisor screen. Its records are records.rs's, the project's reviewer's
//! runs reviews.rs's, the words words.rs's.

mod records;
pub(crate) mod reviews;
pub(crate) mod words;

use rusqlite::{OptionalExtension, Transaction};
use serde_json::{Value, json};

use crate::integrate::store::slug;
use crate::tasks::{comments, failure::Cause, ops::{self, NewTask, Task, rows, sql}, store::HUMAN};
pub(super) use records::Brief;
use records::{Verdict, standing};
pub(crate) use records::task_tool;
#[cfg(test)]
pub(super) use records::{Record, brief, record};
use super::{settings, surfaces::Match};

pub(crate) const RECORD: &str = "record_design_review";
pub(crate) const BRIEF: &str = "request_design_review";
/// How long a task's agent has to have its design reviewed before the project's reviewer looks.
pub(super) const TIME_LIMIT: i64 = 20 * 60;
/// The sign-off's options: the owner's approval, and what their written answer comes to.
const APPROVES: &str = "approve";
pub(crate) const ASKS_CHANGES: &str = "revise";
/// The mark of a task's comment that a change lacks its review: `arch.review_missing` counts it.
pub(super) const REVIEW_MISSING: &str = "review_missing";

pub(super) struct Gate {
    pub key: String,
    pub project: String,
    pub tier: u8,
    pub brief: Option<Brief>,
    /// the card in work for it: a review's, or the owner's sign-off once `question` is set
    pub blocker: Option<String>,
    pub question: Option<String>,
    pub status: String,
    pub opened: i64,
    pub deadline: i64,
    /// the gated files of its task's diff; none while only its text said so
    pub scope: Vec<String>,
    /// the commit Verify refused last: a design whose session's tree is not known is read from it
    pub submitted: Option<String>,
}

/// Keeps the `commit` Verify refused as the gate's evidence.
pub(super) fn keep_submitted(tx: &Transaction, key: &str, commit: &str) -> Result<(), String> {
    tx.execute("UPDATE supervisor_design_gates SET evidence = ?2 WHERE task = ?1", (key, commit)).map(drop).map_err(sql)
}

pub(super) fn get(tx: &Transaction, key: &str) -> Result<Option<Gate>, String> {
    let row = tx.query_row("SELECT task, project, tier, brief, blocker, owner_question, status, opened, deadline, scope, evidence
        FROM supervisor_design_gates WHERE task = ?1", [key], |r| Ok((Gate {
        key: r.get(0)?, project: r.get(1)?, tier: r.get(2)?, brief: None, blocker: r.get(4)?, question: r.get(5)?,
        status: r.get(6)?, opened: r.get(7)?, deadline: r.get(8)?, scope: Vec::new(),
        submitted: Some(r.get::<_, String>(10)?).filter(|commit| crate::integrate::git::is_commit(commit)),
    }, r.get::<_, Option<String>>(3)?, r.get::<_, String>(9)?))).optional().map_err(sql)?;
    row.map(|(gate, brief, scope)| Ok(Gate {
        brief: brief.map(|b| serde_json::from_str(&b)).transpose().map_err(|e| e.to_string())?,
        scope: serde_json::from_str(&scope).map_err(|e| e.to_string())?, ..gate
    })).transpose()
}

pub(crate) fn created(tx: &Transaction, author: &str, task: &Task, text: &str, at: i64) -> Result<(), String> {
    if task.status != "TODO" || author.starts_with("supervisor:") || !super::register::advisor_enabled(tx, &task.project)? {
        return Ok(());
    }
    let map = settings::read(tx, &task.project)?.settings.charter.surfaces;
    if let Some(hit) = map.text_match(&task.title, text) {
        observe(tx, task, hit, false, at)?;
    }
    Ok(())
}

/// What a task's diff, or at its creation its text, says it changes. A diff settles what the text only suggested; else
/// the higher tier a task reached stays. Files beyond the approved design open its gate again.
pub(super) fn observe(tx: &Transaction, task: &Task, hit: Match, from_diff: bool, at: i64) -> Result<(), String> {
    let mut old = get(tx, &task.key)?;
    if let Some(moved) = old.take_if(|old| old.project != task.project) {
        close(tx, &moved, "Its task moved to another project.", at)?;
        tx.execute("DELETE FROM supervisor_design_records WHERE task = ?1", [&task.key]).map_err(sql)?;
        tx.execute("DELETE FROM supervisor_design_gates WHERE task = ?1", [&task.key]).map_err(sql)?;
    }
    let tier = hit.tier.number();
    let scope = serde_json::to_string(&hit.paths).map_err(|e| e.to_string())?;
    let deadline = if tier == 2 { at + TIME_LIMIT } else { 0 };
    match &old {
        None => {
            tx.execute("INSERT INTO supervisor_design_gates (task, project, tier, evidence, existing_review, opened, deadline, scope)
                VALUES (?1, ?2, ?3, '', ?4, ?5, ?6, ?7)", rusqlite::params![task.key, task.project, tier, hit.existing_review, at, deadline, scope]).map_err(sql)?;
        }
        Some(old) => {
            if !from_diff && tier <= old.tier { return Ok(()); }
            let guessed = old.scope.is_empty() && old.brief.is_none();
            if tier > old.tier || tier < old.tier && guessed {
                // another kind of design: a review of the old one no longer answers for it
                reviews::end(tx, old, "The task's change needs another review by now.", at)?;
                tx.execute("UPDATE supervisor_design_gates SET tier = ?2, existing_review = ?3, opened = ?4, deadline = ?5, scope = ?6,
                    brief = NULL, owner_question = NULL, blocker = NULL, status = 'waiting' WHERE task = ?1",
                    rusqlite::params![task.key, tier, hit.existing_review, at, deadline, scope]).map_err(sql)?;
            } else {
                tx.execute("UPDATE supervisor_design_gates SET existing_review = ?2, scope = ?3 WHERE task = ?1",
                    rusqlite::params![task.key, hit.existing_review, scope]).map_err(sql)?;
                let now = get(tx, &task.key)?.ok_or("Missing design gate.")?;
                let signed = signed(tx, &now)?;
                if now.status == "closed" && !(standing(tx, &now)?.is_some_and(|v| v.approved) && (now.tier == 2 || signed)) {
                    // taken up again before its design was settled, or grown since; what the owner signed stays theirs
                    tx.execute("UPDATE supervisor_design_gates SET status = 'waiting', deadline = ?2, blocker = iif(?3, blocker, NULL),
                        owner_question = iif(?3, owner_question, NULL) WHERE task = ?1", (&task.key, deadline, signed)).map_err(sql)?;
                }
            }
        }
    }
    let gate = get(tx, &task.key)?.ok_or("Missing design gate.")?;
    tell_first(tx, &gate, task, at)
}

/// The agent is told once what its change calls for; of a design to give first, again when its diff names files the
/// design it gave does not.
fn tell_first(tx: &Transaction, gate: &Gate, task: &Task, at: i64) -> Result<(), String> {
    let reviewer = reviews::reviewer(tx, &gate.project)?.map(|a| a.name);
    let named = reviewer.as_deref();
    let (kind, of, text) = if gate.tier == 2 {
        ("wanted", "diff".into(), words::wanted(&task.id, &gate.scope, named))
    } else {
        let (given, lacking) = (gate.brief.is_some(), gate.uncovered());
        if given && lacking.is_empty() { return Ok(()); }
        let of = if given { json!(lacking).to_string() } else if lacking.is_empty() { "text".into() } else { "diff".into() };
        ("design_first", of, words::design_first(&task.id, &lacking, named))
    };
    let (by, once) = (author(tx, &gate.project)?, format!("{kind}: {of}"));
    if ops::noticed(tx, &by, &task.key, "design_of", &once)? { return Ok(()); }
    let mut data = json!({"design_gate": kind, "design_of": once});
    if reviewer.is_none() { data["unavailable"] = json!(reviews::once("none", gate)); }
    ops::notice(tx, &by, &task.id, &text, data, at).map(drop)
}

pub(super) fn author(tx: &Transaction, project: &str) -> Result<String, String> {
    crate::roles::supervisor::author(tx, project)
}

/// The card a gate points at.
#[derive(Clone)]
struct Card { key: String, id: String, open: bool, review: bool }

fn card_of(tx: &Transaction, gate: &Gate) -> Result<Option<Card>, String> {
    tx.query_row(&format!("SELECT id, slug, status NOT IN ('DONE', 'FAILED') AND archived_at IS NULL, {} FROM tasks t WHERE id = ?1 AND project = ?2", reviews::IS_CARD),
        (&gate.blocker, &gate.project), |r| Ok(Card { key: r.get(0)?, id: r.get(1)?, open: r.get(2)?, review: r.get(3)? })).optional().map_err(sql)
}

impl Gate {
    /// The gated files its given design does not name.
    fn uncovered(&self) -> Vec<String> {
        let given = self.brief.as_ref().map(Brief::files).unwrap_or_default();
        self.scope.iter().filter(|p| !given.contains(p)).cloned().collect()
    }
}

/// Closes the gate and what is still open for it: a review ends with `why`, a sign-off is no longer asked.
fn close(tx: &Transaction, gate: &Gate, why: &str, at: i64) -> Result<(), String> {
    if gate.status == "closed" { return Ok(()); }
    reviews::end(tx, gate, why, at)?;
    if let Some(card) = card_of(tx, gate)?.filter(|c| c.open) {
        ops::move_to(tx, &author(tx, &gate.project)?, &card.id, "DONE", at)?;
    }
    tx.execute("UPDATE supervisor_design_gates SET status = 'closed' WHERE task = ?1", [&gate.key]).map(drop).map_err(sql)
}

/// What a submitted change lacks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Missing { Design, Review(u8), Files(u8), Owner }

impl Missing {
    pub fn words(self) -> &'static str {
        match self {
            Self::Design => "its design: what changes, what happens to existing data and how to go back",
            Self::Review(_) => "an approved design review",
            Self::Files(_) => "a design review of the files it changes by now",
            Self::Owner => "the owner's sign-off",
        }
    }
}

/// What `gate`'s design lacks for a change of `paths`.
pub(super) fn missing(tx: &Transaction, gate: &Gate, paths: &[String]) -> Result<Option<Missing>, String> {
    let tier = gate.tier;
    if tier == 3 && gate.brief.is_none() { return Ok(Some(Missing::Design)); }
    let Some(verdict) = records::newest(tx, gate, tier)?.filter(|v| v.approved) else { return Ok(Some(Missing::Review(tier))) };
    if paths.iter().any(|p| !verdict.scope.contains(p)) { return Ok(Some(Missing::Files(tier))); }
    Ok((tier == 3 && !signed(tx, gate)?).then_some(Missing::Owner))
}

/// What Verify answers a change that lacks `missing`; a review it lacks starts now: what was submitted is written whole.
pub(super) fn refused(tx: &Transaction, gate: &Gate, task: &Task, missing: Missing, paths: &[String], at: i64) -> Result<String, String> {
    let next = match missing {
        Missing::Owner => words::OWNER_HAS_IT.to_string(),
        Missing::Design | Missing::Files(3) => format!("Now {}.", words::give_design(&task.id)),
        _ if gate.tier == 3 && !gate.uncovered().is_empty() => format!("Its design does not name them all. Now {}.", words::give_design(&task.id)),
        _ if standing(tx, gate)?.is_some_and(|v| !v.approved) => format!("The last review asked for changes: make them, or reject them with your reasons. {}", words::second_look(&task.id, gate.tier)),
        _ => {
            tx.execute("UPDATE supervisor_design_gates SET deadline = min(deadline, ?2) WHERE task = ?1", (&gate.key, at)).map_err(sql)?;
            format!("{} Integrate again once it is approved.", reviews::next(tx, gate, task, at)?)
        }
    };
    Ok(words::verify(&task.id, paths, missing, &next))
}

/// The owner's own answer to the sign-off question.
fn choice(tx: &Transaction, gate: &Gate) -> Result<Option<String>, String> {
    tx.query_row("SELECT json_extract(data, '$.choice.option') FROM events WHERE task = ?1 AND kind = 'comment' AND author = ?2
        AND json_extract(data, '$.choice.question') = ?3", (&gate.blocker, HUMAN, &gate.question), |r| r.get(0)).optional().map_err(sql)
}

/// Whether the owner approved the design.
pub(super) fn signed(tx: &Transaction, gate: &Gate) -> Result<bool, String> {
    Ok(choice(tx, gate)?.as_deref() == Some(APPROVES))
}

/// Whether `question` is `card`'s open sign-off, whose written answer asks for changes (terminum-dispatcher.md AC-285).
pub(crate) fn asks_sign_off(tx: &Transaction, card: &str, question: &str) -> Result<bool, String> {
    tx.query_row("SELECT EXISTS (SELECT 1 FROM supervisor_design_gates WHERE blocker = ?1 AND owner_question = ?2 AND status = 'escalated')",
        (card, question), |r| r.get(0)).map_err(sql)
}

/// What an open gate comes to next.
enum Step {
    /// a card of an older terminum that asked a human for the review
    Legacy(Card),
    /// its task failed, left the board or moved
    Over,
    /// a review's session is gone with no verdict
    Lost(Card),
    /// its task is DONE without what the design needed
    Landed(Missing),
    Close,
    /// the Supervisor or its map is off: no review runs
    Off,
    /// an approved design the owner signs off
    Ask(Verdict),
    /// the change grew beyond the design the owner was asked about
    Outgrown,
    Signed,
    SentBack,
}

fn step(tx: &Transaction, gate: &Gate, task: &Task) -> Result<Option<Step>, String> {
    let card = card_of(tx, gate)?;
    if gate.question.is_none() && let Some(old) = card.as_ref().filter(|c| !c.review) {
        return Ok(Some(Step::Legacy(old.clone())));
    }
    if task.status == "FAILED" || task.archived_at.is_some() || task.project != gate.project { return Ok(Some(Step::Over)); }
    let signing = gate.question.is_some();
    let open = card.as_ref().is_some_and(|c| c.open);
    let live = card.filter(|c| c.review && c.open);
    if let Some(card) = &live && !reviews::runs(tx, &card.key)? {
        return Ok(live.map(Step::Lost));
    }
    if task.status == "DONE" {
        if gate.scope.is_empty() { return Ok(Some(Step::Close)); }
        let missing = missing(tx, gate, &gate.scope)?;
        return Ok(match missing {
            Some(m) if !reviews::landed_said(tx, &gate.key)? => Some(Step::Landed(m)),
            _ => live.is_none().then_some(Step::Close),
        });
    }
    let approved = standing(tx, gate)?.filter(|v| v.approved);
    if live.is_none() && !signing && approved.is_none() { return Ok(None); }
    if !on(tx, &gate.project)? { return Ok(live.map(|_| Step::Off)); }
    if signing {
        return Ok(match choice(tx, gate)?.as_deref() {
            Some(answer) if answer != APPROVES => Some(Step::SentBack),
            // one signed before it grew waits for its new design; one still asked about is taken back
            _ if approved.is_none() => (gate.status == "escalated").then_some(Step::Outgrown),
            Some(_) => Some(Step::Signed),
            None => (!open).then_some(Step::SentBack),
        });
    }
    Ok(approved.and_then(|v| match gate.tier {
        2 => Some(Step::Close),
        _ => gate.brief.is_some().then_some(Step::Ask(v)),
    }))
}

/// Whether the project's Supervisor watches its surface map.
fn on(tx: &Transaction, project: &str) -> Result<bool, String> {
    Ok(super::register::advisor_enabled(tx, project)? && settings::read(tx, project)?.settings.charter.surfaces.enabled())
}

/// The open gates and their tasks, of one project or of all, those of what cannot be undone first: of tasks at work or
/// over, and those with a card. Of a task nobody works on nothing is due, however many there are.
fn open(tx: &Transaction, project: Option<&str>) -> Result<Vec<(Gate, Task)>, String> {
    open_each(tx, project)?.into_iter().map(|(_, found)| found).collect()
}

/// An open gate and its task, or why they cannot be read.
type Read = Result<(Gate, Task), String>;

/// `open`'s, each by its task's ID, one that cannot be read among them.
fn open_each(tx: &Transaction, project: Option<&str>) -> Result<Vec<(String, Read)>, String> {
    let read = |key: &str, id: &str| Ok((get(tx, key)?.ok_or("Missing design gate.")?, ops::get(tx, id)?));
    Ok(rows(tx, "SELECT g.task, t.slug FROM supervisor_design_gates g JOIN tasks t ON t.id = g.task
        WHERE g.status <> 'closed' AND (?1 IS NULL OR g.project = ?1)
          AND (t.status NOT IN ('TODO', 'WAIT FOR HUMAN') OR t.archived_at IS NOT NULL OR t.project <> g.project OR g.blocker IS NOT NULL
            OR EXISTS (SELECT 1 FROM supervisor_design_records r WHERE r.task = g.task))
        ORDER BY g.tier DESC, g.opened", [project], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .into_iter().map(|(key, id)| { let found = read(&key, &id); (id, found) }).collect())
}

/// The gates of a project's tasks not DONE, as kept, by task key.
pub(super) fn known(tx: &Transaction, project: &str) -> Result<std::collections::HashMap<String, String>, String> {
    Ok(rows(tx, "SELECT g.task, g.status || ' ' || g.tier || ' ' || g.scope FROM supervisor_design_gates g JOIN tasks t ON t.id = g.task
        WHERE g.project = ?1 AND t.status <> 'DONE'", [project], |r| Ok((r.get(0)?, r.get(1)?)))?.into_iter().collect())
}

pub(crate) fn due(tx: &Transaction) -> Result<bool, String> {
    if reviews::to_end(tx)? { return Ok(true); }
    for (gate, task) in open(tx, None)? {
        if step(tx, &gate, &task)?.is_some() { return Ok(true); }
    }
    Ok(false)
}

/// Moves each open gate on; answers the tasks it changed.
pub(crate) fn advance(tx: &Transaction, at: i64) -> Result<Vec<String>, String> {
    let mut changed = reviews::ending(tx)?;
    for (gate, task) in open(tx, None)? {
        let Some(step) = step(tx, &gate, &task)? else { continue };
        let by = author(tx, &gate.project)?;
        let tell = |kind: &str, text: String| ops::notice(tx, &by, &task.id, &text, json!({"design_gate": kind}), at).map(drop);
        match step {
            Step::Legacy(card) => {
                if card.open {
                    ops::log(tx, &card.key, &by, "told", "No human is needed for this review: the project's Design reviewer looks at the design, or its agent arranges it.", None, at)?;
                    ops::move_to(tx, &by, &card.id, "DONE", at)?;
                }
                tx.execute("UPDATE supervisor_design_gates SET blocker = NULL, status = 'waiting' WHERE task = ?1", [&gate.key]).map_err(sql)?;
                changed.push(card.id);
            }
            Step::Over => close(tx, &gate, "Its task is over.", at)?,
            Step::Off => reviews::end(tx, &gate, "The project's Supervisor or its Surface map was turned off.", at)?,
            Step::Close => close(tx, &gate, "Its verdict is no longer needed.", at)?,
            Step::Lost(card) => {
                crate::tasks::failure::fail(tx, &by, &card.id, Cause::Interrupted, "Its session ended without a verdict.", at)?;
                changed.push(card.id);
            }
            Step::Landed(missing) => say_landed(tx, &gate, &task, missing, at)?,
            Step::Ask(verdict) => changed.push(ask_owner(tx, &gate, &task, &verdict, at)?),
            Step::Outgrown => {
                if let Some(card) = card_of(tx, &gate)?.filter(|c| c.open) {
                    ops::log(tx, &card.key, &by, "told", &words::outgrown(&task.id), None, at)?;
                    ops::move_to(tx, &by, &card.id, "DONE", at)?;
                    changed.push(card.id);
                }
                tx.execute("UPDATE supervisor_design_gates SET owner_question = NULL, blocker = NULL, status = 'waiting' WHERE task = ?1", [&gate.key]).map_err(sql)?;
            }
            Step::Signed => {
                close(tx, &gate, "", at)?;
                tell("signed", words::signed(&task.id))?;
            }
            Step::SentBack => {
                let card = slug(tx, gate.blocker.as_deref().unwrap_or_default())?;
                close(tx, &gate, "", at)?;
                // a new design is reviewed from its start
                tx.execute("DELETE FROM supervisor_design_records WHERE task = ?1", [&gate.key]).map_err(sql)?;
                tx.execute("UPDATE supervisor_design_gates SET brief = NULL, owner_question = NULL, blocker = NULL, status = 'waiting', opened = ?2, deadline = 0
                    WHERE task = ?1", (&gate.key, at)).map_err(sql)?;
                tell("sent_back", words::sent_back(&task.id, &card))?;
                changed.push(card);
            }
        }
        changed.push(task.id);
    }
    Ok(changed)
}

/// Says and counts that `task` is DONE without what its design needed, as it stood then.
fn say_landed(tx: &Transaction, gate: &Gate, task: &Task, missing: Missing, at: i64) -> Result<(), String> {
    let lacks = words::landed_without(&task.id, &gate.scope, missing.words());
    let text = format!("{lacks} {}", reviews::state(tx, gate, task, at)?);
    ops::log(tx, &gate.key, &author(tx, &gate.project)?, "comment", &text, Some(&json!({"design_gate": REVIEW_MISSING, "landed": true, "lacks": lacks})), at).map(drop)
}

/// The same before a verdict that comes later than the task's DONE is kept: an approval then hides no landing.
fn landed_before(tx: &Transaction, gate: &Gate, task: &Task, at: i64) -> Result<(), String> {
    if gate.scope.is_empty() || reviews::landed_said(tx, &gate.key)? { return Ok(()); }
    missing(tx, gate, &gate.scope)?.map_or(Ok(()), |missing| say_landed(tx, gate, task, missing, at))
}

/// The owner's sign-off, on a card of its own: one that had a run would turn the answer into another.
fn ask_owner(tx: &Transaction, gate: &Gate, task: &Task, verdict: &Verdict, at: i64) -> Result<String, String> {
    let by = author(tx, &gate.project)?;
    let brief = gate.brief.as_ref().ok_or("A sign-off needs the design.")?;
    let card = ops::create(tx, &by, NewTask { title: format!("Decide on the design of {}", task.id),
        text: format!("The owner's sign-off of a change that cannot be undone: the design of {}, reviewed and approved by {}. The question is a comment here.", task.id, verdict.reviewer),
        project: Some(gate.project.clone()), severity: Some(task.severity.clone()), ..NewTask::default() }, at)?;
    super::task_policy::mark_card(tx, &card)?;
    let paths = brief.files();
    let text = words::sign_off(&words::SignOff { id: &task.id, title: &task.title, brief, paths: &paths,
        reviewer: &verdict.reviewer, compatibility: &verdict.record.compatibility });
    let choices: Value = json!({"kind": "strategic", "recommended": ASKS_CHANGES,
        "options": [{"id": APPROVES, "label": words::APPROVE}, {"id": ASKS_CHANGES, "label": words::REVISE}]});
    let question = comments::wait_for_owner(tx, &by, &card, &text, &choices, at)?;
    tx.execute("UPDATE supervisor_design_gates SET status = 'escalated', blocker = ?2, owner_question = ?3 WHERE task = ?1",
        (&gate.key, &card.key, &question)).map_err(sql)?;
    Ok(card.id)
}
