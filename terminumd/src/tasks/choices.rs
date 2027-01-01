// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Recorded choices on an agent's question and a human's answer (AC-230, AC-157).

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{api, comments, ops::{sql, Task}, store::HUMAN};
use crate::app::Shared;

pub(crate) const OPTIONS_MOST: usize = 12;
pub(crate) const ID_MOST: usize = 32;
pub(crate) const LABEL_MOST: usize = 240;
/// The most numbered questions a question records options for.
pub(crate) const DECISIONS_MOST: usize = 9;
pub(crate) const KINDS: [&str; 2] = ["operational", "strategic"];
const STALE: &str = "That question is no longer waiting for an answer.";

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    id: String,
    label: String,
}

/// One numbered question's options and the one recommended.
#[derive(Serialize)]
pub(super) struct Decision {
    options: Vec<Choice>,
    recommended: String,
}

/// What a question records (AC-230): its kind, and its one decision's options at the top, or several `decisions`, one
/// per numbered question.
#[derive(Serialize)]
pub(super) struct Question {
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    options: Vec<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    recommended: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    decisions: Vec<Decision>,
    /// It asks the human to check a finished result: Accept and close makes the task DONE, no agent run (AC-285).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    closes: bool,
}

impl Question {
    /// How many decisions it records options for.
    pub(super) fn decided(&self) -> usize {
        if self.decisions.is_empty() { usize::from(!self.options.is_empty()) } else { self.decisions.len() }
    }
}

pub(crate) fn option_id(id: &str) -> bool {
    id.len() <= ID_MOST && id.as_bytes().first().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
        && crate::sent::redact(id) == id
}

/// One decision's options and recommendation as given, checked; none with no options and no recommendation.
fn decision(options: &Value, recommended: &Value) -> Result<Option<Decision>, String> {
    let options: Vec<Choice> = match options {
        Value::Null => Vec::new(),
        Value::Array(list) if list.len() <= OPTIONS_MOST => Vec::deserialize(options)
            .map_err(|_| "Each option must have a string id and label.")?,
        _ => return Err(format!("options must be an array of up to {OPTIONS_MOST} options.")),
    };
    let recommended = match recommended {
        Value::Null => None,
        Value::String(id) if options.iter().any(|o| &o.id == id) => Some(id.clone()),
        _ => return Err("recommended must be an ID of a listed option.".into()),
    };
    if options.is_empty() {
        return Ok(None);
    }
    let Some(recommended) = recommended else { return Err(NEEDS.into()) };
    let mut checked: Vec<Choice> = Vec::with_capacity(options.len());
    for mut option in options {
        if !option_id(&option.id) {
            return Err(format!("Option IDs must be 1–{ID_MOST} characters, starting with a lowercase letter or digit and using only lowercase letters, digits, hyphens or underscores."));
        }
        if option.label.trim().chars().take(LABEL_MOST + 1).count() > LABEL_MOST {
            return Err(format!("Option labels must be 1–{LABEL_MOST} characters."));
        }
        if option.label.chars().any(crate::termtext::stray) {
            return Err("Option labels must be plain, single-line text.".into());
        }
        option.label = crate::plans::rules::clean_with(&option.label, false);
        if option.label.is_empty() || option.label.chars().count() > LABEL_MOST {
            return Err(format!("Option labels must be 1–{LABEL_MOST} characters."));
        }
        if checked.iter().any(|c| c.id == option.id || c.label == option.label) {
            return Err("Option IDs and labels must be distinct.".into());
        }
        checked.push(option);
    }
    Ok(Some(Decision { options: checked, recommended }))
}

const NEEDS: &str = "Questions with options require kind and recommended.";

pub(super) fn question(args: &Value) -> Result<Option<Question>, String> {
    let kind = match &args["kind"] {
        Value::Null => None,
        Value::String(kind) if KINDS.contains(&kind.as_str()) => Some(kind.clone()),
        _ => return Err("kind must be operational or strategic.".into()),
    };
    let closes = match &args["closes"] {
        Value::Null => false,
        Value::String(yes) if yes == "yes" => true,
        _ => return Err("closes: \"yes\" or left out.".into()),
    };
    // a finished result to check is one decision, taken by Accept and close or answered in words: no options
    if closes && ["options", "recommended", "decisions"].iter().any(|f| !args[*f].is_null()) {
        return Err("closes goes without options, recommended or decisions: the human checks the result and closes the task.".into());
    }
    let mut decisions = match &args["decisions"] {
        Value::Null => decision(&args["options"], &args["recommended"])?.into_iter().collect(),
        _ if !args["options"].is_null() || !args["recommended"].is_null() =>
            return Err("Give options and recommended for one question, or decisions for several, not both.".into()),
        Value::Array(list) if !list.is_empty() && list.len() <= DECISIONS_MOST => {
            let mut out = Vec::with_capacity(list.len());
            for (n, d) in list.iter().enumerate().map(|(i, d)| (i + 1, d)) {
                let lacks = || format!("decisions: question {n} needs options and recommended, alone.");
                if !d.as_object().is_some_and(|o| o.keys().all(|k| k == "options" || k == "recommended")) {
                    return Err(lacks());
                }
                out.push(decision(&d["options"], &d["recommended"]).map_err(|e| format!("decisions: question {n}: {e}"))?.ok_or_else(lacks)?);
            }
            out
        }
        _ => return Err(format!("decisions must be an array of 1 to {DECISIONS_MOST} questions' options.")),
    };
    if !decisions.is_empty() && kind.is_none() {
        return Err(NEEDS.into());
    }
    // one decision keeps the shape every reader of a choice knows: its options at the top
    let (options, recommended) = if decisions.len() == 1 {
        let d = decisions.remove(0);
        (d.options, Some(d.recommended))
    } else {
        Default::default()
    };
    Ok((kind.is_some() || closes || !options.is_empty() || !decisions.is_empty()).then_some(Question { kind, options, recommended, decisions, closes }))
}

/// The options of `questions` checked against its numbered questions (AC-230): with options, each numbered question
/// has its own, in order, so none is left to answer in words alone.
pub(super) fn fits(questions: &str, recorded: Option<&Question>) -> Result<(), String> {
    let decided = recorded.map_or(0, Question::decided);
    let numbered = super::closeout::numbered(questions);
    if decided == 0 || decided == numbered.max(1) {
        return Ok(());
    }
    Err(format!("Not asked: Recommended numbers {numbered} questions (lines starting \"1. \", \"2. \") and options are given for {decided}. Number only the questions, list a question's options with \"-\", and give decisions: one {{options, recommended}} per numbered question, in order; or leave options out for an answer in words."))
}

/// `args`' options checked against the numbered questions of `questions`, as `fits` checks an agent's (AC-230).
pub(crate) fn fit(questions: &str, args: &Value) -> Result<(), String> {
    fits(questions, question(args)?.as_ref())
}

/// The decisions of a question as recorded, each with its options: its list, else itself where it has options.
pub(crate) fn each(question: &Value) -> Vec<&Value> {
    match question["decisions"].as_array() {
        Some(list) => list.iter().collect(),
        None => question["options"].is_array().then_some(question).into_iter().collect(),
    }
}

/// Each decision of `question` as recorded: its option IDs and its recommended one, in order; none without options.
fn decisions(tx: &Transaction, question: &str) -> Result<Vec<(Vec<String>, String)>, String> {
    let data: Option<String> = tx.query_row("SELECT json_extract(data, '$.question') FROM events WHERE id = ?1", [question], |r| r.get(0))
        .optional().map_err(sql)?.flatten();
    let Some(q) = data.and_then(|d| serde_json::from_str::<Value>(&d).ok()) else { return Ok(Vec::new()) };
    let one = |d: &Value| -> Option<(Vec<String>, String)> {
        let ids = d["options"].as_array()?.iter().filter_map(|o| o["id"].as_str().map(String::from)).collect();
        Some((ids, d["recommended"].as_str()?.to_string()))
    };
    Ok(each(&q).into_iter().filter_map(one).collect())
}

/// A later event that ends a question (AC-285). The question's move into WAIT FOR HUMAN does not.
pub(crate) const ENDS: &str = "(n.kind IN ('project', 'answer') OR (n.kind = 'move' AND json_extract(n.data, '$.to') <> 'WAIT FOR HUMAN'))";

/// The question the task still waits on (terminum-dispatcher.md AC-157, AC-285): its agent's last questions, the
/// task in WAIT FOR HUMAN since, neither moved nor answered by a key; its event, and whether it recorded options.
pub(super) fn asked(tx: &Transaction, t: &Task) -> Result<Option<(String, bool)>, String> {
    if t.status != "WAIT FOR HUMAN" || t.archived_at.is_some() {
        return Ok(None);
    }
    let Some(row) = comments::last_question(tx, &t.key)? else { return Ok(None) };
    tx.query_row(&format!("SELECT id, coalesce(json_type(data, '$.question.options') = 'array' OR json_type(data, '$.question.decisions') = 'array', 0) FROM events
        WHERE rowid = ?2 AND NOT EXISTS (SELECT 1 FROM events n WHERE n.task = ?1 AND n.rowid > ?2 AND {ENDS})"),
        (&t.key, row), |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)
}

/// The question the task still waits on, with recorded options or not (terminum-dispatcher.md AC-285).
pub(crate) fn waiting(tx: &Transaction, t: &Task) -> Result<Option<String>, String> {
    Ok(asked(tx, t)?.map(|(id, _)| id))
}

/// `question` still waits, else the refusal every answer to it says (AC-230, AC-285).
pub(crate) fn still_waits(tx: &Transaction, t: &Task, question: &str) -> Result<(), String> {
    if waiting(tx, t)?.as_deref() == Some(question) { Ok(()) } else { Err(STALE.into()) }
}

/// The conversation that asked `question`, when its hooks said it.
pub(crate) fn asked_in(tx: &Transaction, question: &str) -> Result<Option<String>, String> {
    tx.query_row("SELECT json_extract(data, '$.asked_in') FROM events WHERE id = ?1", [question], |r| r.get(0))
        .optional().map(Option::flatten).map_err(sql)
}

/// Whether `question` asked the human to check a finished result (ask_human's closes, AC-285).
pub(crate) fn closes(tx: &Transaction, question: &str) -> Result<bool, String> {
    tx.query_row("SELECT coalesce(json_extract(data, '$.question.closes'), 0) FROM events WHERE id = ?1", [question], |r| r.get(0))
        .optional().map(|c| c.unwrap_or(false)).map_err(sql)
}

/// Who asked `question`.
pub(crate) fn asker(tx: &Transaction, question: &str) -> Result<Option<String>, String> {
    tx.query_row("SELECT author FROM events WHERE id = ?1", [question], |r| r.get(0)).optional().map_err(sql)
}

/// Its recommended options, one per decision, when `question` recorded options (AC-230).
pub(crate) fn recommended(tx: &Transaction, question: &str) -> Result<Option<Vec<String>>, String> {
    let all: Vec<String> = decisions(tx, question)?.into_iter().map(|(_, recommended)| recommended).collect();
    Ok((!all.is_empty()).then_some(all))
}

/// `picks`, an option for each decision of `question` of `t` in order, kept as the human's comment, the question judged
/// waiting by the caller: a press that went with them (terminum-dispatcher.md AC-285). Its event, and whether it is new.
pub(crate) fn record(tx: &Transaction, t: &Task, question: &str, picks: &[String], at: i64) -> Result<(String, bool), String> {
    let decisions = decisions(tx, question)?;
    if decisions.len() > 1 && picks.len() != decisions.len() {
        return Err(format!("Choose an option for each of its {} questions.", decisions.len()));
    }
    if decisions.is_empty() || decisions.len() != picks.len() || decisions.iter().zip(picks).any(|((ids, _), pick)| !ids.contains(pick)) {
        return Err("That option is not on the question.".into());
    }
    // a question's earlier choice, as a list of one or more
    let previous: Option<(String, String)> = tx.query_row("SELECT id, coalesce(json_extract(data, '$.choice.options'),
        json_array(json_extract(data, '$.choice.option'))) FROM events WHERE task = ?1 AND kind = 'comment'
        AND json_extract(data, '$.choice.question') = ?2", (&t.key, question), |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
    if let Some((event, before)) = previous {
        return if serde_json::from_str::<Vec<String>>(&before).is_ok_and(|before| before == picks) { Ok((event, false)) } else { Err("An option was already chosen for this question.".into()) };
    }
    // The ordinary RUN and comment notice paths can carry these words. Only the validated IDs come from the agent.
    let (text, data) = match picks {
        [option] => (format!("Selected option: {option}."), json!({"choice": {"question": question, "option": option}})),
        _ => {
            let followed = decisions.iter().zip(picks).all(|((_, recommended), pick)| recommended == pick);
            (format!("Selected options: {}.", listed(picks)),
             json!({"choice": {"question": question, "options": picks, "recommended": followed}}))
        }
    };
    let event = comments::comment_with(tx, HUMAN, &t.id, &text, Some(&data), at)?;
    Ok((event, true))
}

/// Several questions' picks, numbered as the questions are: "1. keep; 2. drop".
pub(crate) fn listed(picks: &[String]) -> String {
    picks.iter().enumerate().map(|(n, pick)| format!("{}. {pick}", n + 1)).collect::<Vec<_>>().join("; ")
}

/// A choice newly recorded on task `id`: its session hears of it, every page, and the Supervisor reads it (AC-230).
pub(crate) fn announce(app: &Shared, id: &str, event: &str) {
    super::notify::comment_added(app, id, event, None);
    api::told(app, id);
    app.supervisor.wake();
}

#[cfg(test)]
#[path = "choices_tests.rs"]
mod tests;
