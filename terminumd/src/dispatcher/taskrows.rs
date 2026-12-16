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
        let tasked = |all: &HashMap<String, LivePane>| all.iter().filter(|(_, p)| p.tasked).map(|(k, _)| k.clone()).collect::<HashSet<_>>();
        let mut held = self.panes.lock();
        if tasked(&held) != tasked(&panes) {
            self.rows_changed.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        *held = panes;
    }

    /// Whether pane `key` holds a run with tasks that Dispatcher has not let go of.
    fn runs_task(&self, key: &str) -> bool {
        self.panes.lock().get(key).is_some_and(|p| p.tasked)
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

/// The list is read again now when the panes of tasks' runs changed: a window opened, a run let go of.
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
/// on that pane, on its window's other panes (its agent's subagents) and on their quick shells.
pub fn mark(app: &Shared, groups: &mut [Value]) {
    let (mut windows, mut of) = (HashMap::new(), HashMap::new());
    let items = |groups: &[Value]| groups.iter().flat_map(|g| g["items"].as_array().into_iter().flatten()).cloned().collect::<Vec<_>>();
    let all = items(groups);
    for it in &all {
        if let (Some(key), Some(window)) = (it["id"].as_str().filter(|key| app.dispatcher.runs_task(key)), window_of(it)) {
            windows.insert(window, key);
        }
    }
    for it in &all {
        if let (Some(key), Some(run)) = (it["id"].as_str(), window_of(it).and_then(|w| windows.get(&w))) {
            of.insert(key, *run);
        }
    }
    for it in &all {
        if let (Some(key), Some(run)) = (it["id"].as_str(), it["quickOf"].as_str().and_then(|pane| of.get(pane).copied())) {
            of.insert(key, run);
        }
    }
    for it in groups.iter_mut().flat_map(|g| g["items"].as_array_mut().into_iter().flatten()) {
        let run = it["id"].as_str().and_then(|key| of.get(key)).map(|run| Value::String(run.to_string()));
        let Some(o) = it.as_object_mut() else { continue };
        match run {
            Some(run) => { o.insert("taskRun".into(), run); }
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

    #[test]
    fn ac305_the_list_is_read_again_when_the_task_runs_panes_change() {
        let d = Dispatcher::default();
        let pane = |tasked| LivePane { round_receipt: None, run: "r1".into(), project: "api".into(), tasked };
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
