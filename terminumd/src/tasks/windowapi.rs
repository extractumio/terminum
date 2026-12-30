// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A task's window as the page reads it (`terminum-kanban.md` AC-107, AC-199).

use axum::extract::{Path, State};
use axum::response::Response;
use serde_json::json;

use super::api::{answer, card, store, text_rev};
use super::{files, ops, query};
use crate::app::Shared;
use crate::dispatcher::runs;

/// A task's window: its fields, text, comments and history, files.
pub(super) async fn window(State(app): State<Shared>, Path(id): Path<String>) -> Response {
    let done = store(&app, move |tx| {
        let t = ops::get(tx, &id)?;
        let held = runs::holding(tx, &t.key)?.map(|r| r.names());
        let agent = runs::card_agents(tx, &[&t.key])?.remove(&t.key);
        let waits = crate::dispatcher::waits::on_cards(tx, &[&t.key])?.remove(&t.key);
        let kept = crate::dispatcher::answer::kept::on_cards(tx, &[&t.key])?.remove(&t.key);
        let kids = query::subtasks(tx, &t.key)?;
        let from = super::schedules::of_task(tx, &t.key)?.map(|s| json!({"key": s.key, "title": s.title}));
        let runs_on = (super::auto::agent_of(tx, &t.key)?, super::agents::starts_on(tx, &t)?.map(|a| json!({"id": a.id, "name": a.name})));
        let lists = super::attrs::lists_of(tx, &t.key)?;
        let active_question = super::choices::asked(tx, &t)?;
        let reports = crate::reports::inbox::of_task(tx, &t.key)?;
        let release = crate::integrate::held::of(tx, &t.key)?.map(|held| crate::integrate::held::mark(&held));
        let failure = super::failure::of(tx, &t)?;
        Ok((ops::text_of(tx, &id)?, ops::history(tx, &id)?, files::of_task(tx, &id)?, (held, waits, from, runs_on, lists), agent, kids, (t, reports, active_question, failure, kept, release)))
    }).await;
    answer(done.map(|(body, history, attached, (held, waits, from, runs_on, lists), agent, kids, (t, reports, active_question, failure, kept, release))| {
        let mut v = card(&app, &t);
        if let Some(failure) = failure {
            v["failure"] = failure;                   // why it failed, first in its window (AC-296)
        }
        v["reports"] = json!(reports);                // its reports, each opening in the Inbox's pane (terminum-reports.md AC-273)
        if let Some((question, options)) = active_question {
            v["asked"] = json!(question);         // what its keys answer (terminum-dispatcher.md AC-285)
            if options {
                v["active_question"] = json!(question);
            }
        }
        v["lists"] = lists;
        v["children"] = json!(kids);
        v["text_rev"] = json!(text_rev(&body));
        v["text"] = json!(body);
        let mut history = history;
        super::notify::marks(&mut history, &app.task_lines.waiting_comments(&t.id));   // each comment says whether its session was told (AC-209)
        super::folds::mark(&mut history);
        v["history"] = history;
        v["files"] = json!(attached);
        v["run_holds"] = json!(held);
        if let Some(wait) = waits { wait.mark(&mut v); }
        if let Some(why) = kept {
            v["answer_kept"] = json!(why);            // its answer waits for its session (terminum-dispatcher.md AC-285)
        }
        if let Some(release) = release {
            v["queue"] = release;                       // as on its card: held, and the commit its Release names (terminum-boss.md AC-327)
        }
        v["schedule"] = json!(from);
        let (chosen, starts_on) = runs_on;
        v["runs_on"] = json!(chosen);                 // the agent a human chose to run it (terminum-dispatcher.md AC-170)
        v["starts_on"] = json!(starts_on);            // the one Run starts it on at once, said before the press (AC-122)
        if let Some(agent) = agent {
            v["agent"] = agent;
        }
        v
    }))
}
