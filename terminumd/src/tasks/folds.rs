// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Which lines of a task's history its window folds: its session's turn ends said again and again
//! (terminum-kanban.md AC-136), the many tasks its session made (terminum-dispatcher.md AC-166). Marked as the window
//! reads them, so lines kept before fold too; the store and `get_task` keep every line whole.

use serde_json::{json, Value};

use super::{closeout, tell};

/// This many of the tasks a session made are named before the rest is counted.
const NAMED: usize = 10;

/// A turn's end with the task open gets `turn_end`; a line naming more than `NAMED` tasks gets `brief`, its words up
/// to the last one named, and `more`, how many it leaves out.
pub fn mark(history: &mut Value) {
    for r in history.as_array_mut().into_iter().flatten().filter(|r| r["kind"] == "told") {
        let text = r["text"].as_str().unwrap_or_default();
        if matches!(text, tell::STOPPED | tell::STOPPED_IN_BACKGROUND) {
            r["turn_end"] = json!(true);
        } else if let Some((words, more)) = brief(text) {
            r["brief"] = json!(words);
            r["more"] = json!(more);
        }
    }
}

fn brief(text: &str) -> Option<(String, usize)> {
    let ids: Vec<&str> = text.strip_prefix(closeout::MADE)?.split(", ").collect();
    (ids.len() > NAMED).then(|| (format!("{}{}", closeout::MADE, ids[..NAMED].join(", ")), ids.len() - NAMED))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked(kind: &str, text: &str) -> Value {
        let mut h = json!([{"kind": kind, "text": text}]);
        mark(&mut h);
        h[0].take()
    }

    fn made(n: usize) -> String {
        closeout::made_words(&(1..=n).map(|i| format!("API-{i}")).collect::<Vec<_>>())
    }

    #[test]
    fn ac136_a_turn_s_end_is_marked_and_no_other_line() {
        for text in [tell::STOPPED, tell::STOPPED_IN_BACKGROUND] {
            assert_eq!(marked("told", text)["turn_end"], true);
            assert_eq!(marked("comment", text)["turn_end"], Value::Null, "a comment's words are its author's");
        }
        for text in ["The agent stopped: rate_limit", "The agent's session ended with this task open", "Told the session"] {
            assert_eq!(marked("told", text), json!({"kind": "told", "text": text}));
        }
    }

    #[test]
    fn ac166_many_tasks_made_are_named_in_brief_the_line_kept_whole() {
        let r = marked("told", &made(121));
        assert_eq!(r["brief"], "Tasks made in its session: API-1, API-2, API-3, API-4, API-5, API-6, API-7, API-8, API-9, API-10");
        assert_eq!((&r["more"], &r["text"]), (&json!(111), &json!(made(121))));
        assert_eq!(marked("told", &made(11))["more"], 1);
        assert_eq!(marked("told", &made(10))["more"], Value::Null, "ten are named");
        assert_eq!(marked("comment", &made(121))["more"], Value::Null);
    }

    /// The window's own answer holds the marks, on lines as the store keeps them; what an agent reads has none.
    #[tokio::test]
    async fn ac149_the_windows_answer_is_marked_and_the_history_agents_read_is_not() {
        use crate::tasks::{ops, store::DISPATCHER, store::HUMAN, windowapi};
        use axum::extract::{Path, State};
        let (_root, app) = crate::testutil::app_with_tasks("folds-window");
        let (id, kept) = app.tasks.with(|tx| {
            let t = ops::create(tx, HUMAN, ops::NewTask { title: "a".into(), ..Default::default() }, 1)?;
            for text in [tell::STOPPED, &made(121)] {
                ops::log(tx, &t.key, DISPATCHER, "told", text, None, 2)?;
            }
            let kept = ops::history(tx, &t.id)?;
            Ok((t.id, kept))
        }).unwrap();
        let body = axum::body::to_bytes(windowapi::window(State(app), Path(id)).await.into_body(), usize::MAX).await.unwrap();
        let read: Value = serde_json::from_slice(&body).unwrap();
        let of = |h: &Value| h.as_array().unwrap().iter().filter(|r| r["kind"] == "told").map(|r| (r["turn_end"].clone(), r["more"].clone(), r["text"].clone())).collect::<Vec<_>>();
        assert_eq!(of(&read["history"]), [(json!(true), Value::Null, json!(tell::STOPPED)), (Value::Null, json!(111), json!(made(121)))]);
        assert_eq!(of(&kept), [(Value::Null, Value::Null, json!(tell::STOPPED)), (Value::Null, Value::Null, json!(made(121)))]);
    }
}
