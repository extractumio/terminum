// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Which rows of the session list are sessions of tasks' runs (AC-305): a page lists them only when Settings'
//! "Show task sessions" is on, or while it shows one of them.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::{Dispatcher, LivePane};
use crate::app::Shared;

impl Dispatcher {
    /// The panes the live runs hold, as just read; the list is read again when those of tasks' runs changed.
    pub(super) fn hold_panes(&self, panes: HashMap<String, LivePane>) {
        let lacks = |a: &HashMap<String, LivePane>, b: &HashMap<String, LivePane>| a.iter().any(|(k, p)| p.tasked && !b.get(k).is_some_and(|q| q.tasked));
        let mut held = self.panes.lock();
        if lacks(&held, &panes) || lacks(&panes, &held) {
            self.rows_differ();
        }
        *held = panes;
    }
}

/// The live runs' panes, read once before the first list is told: a page never lists a task's session because
/// terminumd started a moment ago.
pub async fn read_first(app: &Shared) {
    if app.cfg.agent {
        return;
    }
    let a = app.clone();
    if let Err(e) = crate::tasks::api::store(app, move |tx| a.dispatcher.read_runs(tx).map(drop)).await {
        tracing::warn!(event = "dispatcher.rows", error = %e);
    }
}

/// The list is read again now when its rows' marks changed: a task's run's window opened or was let go of, a manager's session came or went.
pub(super) fn told(app: &Shared) {
    if app.dispatcher.rows_changed() {
        app.dirty.notify_one();
    }
}

/// An item's tmux server, its key without the pane, and its window there: window IDs are a server's own.
fn window_of(it: &Value) -> Option<(&str, &str)> {
    Some((it["id"].as_str()?.rsplit_once(':')?.0, it["window"].as_str()?))
}

/// The list's rows of the sessions Dispatcher runs tasks in say so (AC-305): `taskRun`, the key of the run's pane,
/// on that pane, on its window's other panes (its agent's subagents) and on their quick shells; and `review`, on the pane
/// of one that reviews a design: no human is asked for it (terminum-supervisor.md AC-251).
pub fn mark(app: &Shared, groups: &mut [Value]) {
    let mut of: HashMap<String, String> = HashMap::new();
    let reviews: HashSet<String>;
    {
        let panes = app.dispatcher.panes.lock();
        reviews = panes.iter().filter(|(_, p)| p.review).map(|(key, _)| key.clone()).collect();
        let items: Vec<&Value> = groups.iter().flat_map(|g| g["items"].as_array().into_iter().flatten()).collect();
        let windows: HashMap<(&str, &str), &str> = items.iter().filter_map(|it| {
            let key = it["id"].as_str().filter(|key| panes.get(*key).is_some_and(|p| p.tasked))?;
            Some((window_of(it)?, key))
        }).collect();
        for it in &items {
            if let (Some(key), Some(run)) = (it["id"].as_str(), window_of(it).and_then(|w| windows.get(&w))) {
                of.insert(key.to_string(), run.to_string());
            }
        }
        for it in &items {
            if let (Some(key), Some(run)) = (it["id"].as_str(), it["quickOf"].as_str().and_then(|pane| of.get(pane).cloned())) {
                of.insert(key.to_string(), run);
            }
        }
    }
    for it in groups.iter_mut().flat_map(|g| g["items"].as_array_mut().into_iter().flatten()) {
        let run = it["id"].as_str().and_then(|key| of.get(key)).cloned();
        let review = run.as_ref().is_some_and(|key| reviews.contains(key));
        let Some(o) = it.as_object_mut() else { continue };
        if review { o.insert("review".into(), true.into()); } else { o.remove("review"); }
        match run {
            Some(run) => { o.insert("taskRun".into(), run.into()); }
            None => { o.remove("taskRun"); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const RUN: &str = "tmux:local:t:%7";

    fn rows(app: &Shared, items: Value) -> Value {
        let mut groups = vec![json!({"items": items})];
        mark(app, &mut groups);
        groups[0]["items"].clone()
    }

    #[tokio::test]
    async fn ac305_a_task_run_s_window_and_its_quick_shells_say_whose_they_are() {
        let (_root, app) = crate::testutil::app("taskrows");
        app.dispatcher.track_pane(RUN, "r1", "api", true);
        app.dispatcher.track_pane("tmux:local:t:%9", "r2", "api", false);       // + Session's, a Supervisor round's
        let got = rows(&app, json!([
            {"id": RUN, "window": "@3"},
            {"id": "tmux:local:t:%8", "window": "@3"},                           // its agent's subagent
            {"id": "tmux:local:t:%12", "window": "@6", "quickOf": "tmux:local:t:%8"},
            {"id": "tmux:local:t:%9", "window": "@4"},
            {"id": "tmux:local:other:%7", "window": "@3"},                       // another server's window of that ID
            {"id": "tmux:local:t:%10", "window": "@5", "taskRun": "tmux:local:t:%10"},   // let go of since the last list
        ]));
        let marks: Vec<Value> = got.as_array().unwrap().iter().map(|it| it["taskRun"].clone()).collect();
        assert_eq!(marks, vec![json!(RUN), json!(RUN), json!(RUN), Value::Null, Value::Null, Value::Null]);
    }

    #[tokio::test]
    async fn ac251_a_design_review_s_panes_say_that_no_human_is_asked() {
        let (_root, app) = crate::testutil::app("reviewrows");
        let pane = |review| LivePane { round_receipt: None, run: "r1".into(), project: "api".into(), tasked: true, review };
        app.dispatcher.hold_panes(HashMap::from([(RUN.to_string(), pane(true)), ("tmux:local:t:%9".to_string(), pane(false))]));
        let got = rows(&app, json!([{"id": RUN, "window": "@3"}, {"id": "tmux:local:t:%8", "window": "@3"}, {"id": "tmux:local:t:%9", "window": "@4"},
            {"id": "tmux:local:t:%10", "window": "@5", "review": true}]));
        let marks: Vec<Value> = got.as_array().unwrap().iter().map(|it| it["review"].clone()).collect();
        assert_eq!(marks, vec![json!(true), json!(true), Value::Null, Value::Null], "its subagents' panes too; one let go of no more");
    }

    #[test]
    fn ac305_the_list_is_read_again_when_the_task_runs_panes_change() {
        let d = Dispatcher::default();
        let pane = |tasked| LivePane { round_receipt: None, run: "r1".into(), project: "api".into(), tasked, review: false };
        d.hold_panes(HashMap::from([("a".to_string(), pane(false))]));
        assert!(!d.rows_changed(), "a session with no task changes no row");
        d.hold_panes(HashMap::from([("a".to_string(), pane(false)), ("b".to_string(), pane(true))]));
        assert!(d.rows_changed() && !d.rows_changed(), "a task's run opened: once");
        d.hold_panes(HashMap::from([("a".to_string(), pane(false)), ("b".to_string(), pane(true))]));
        assert!(!d.rows_changed(), "the same panes");
        d.hold_panes(HashMap::from([("a".to_string(), pane(false))]));
        assert!(d.rows_changed(), "let go of, or closed");
    }
}
