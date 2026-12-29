// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Tasks' rules (AC-105, AC-106, AC-107, AC-108, AC-112, AC-113).

use super::*;
use crate::tasks::moves::set_project;
use crate::tasks::query::{counts, list, Query};
use crate::tasks::store::{Store, DISPATCHER};

fn store(name: &str) -> Store {
    Store::open(crate::testutil::fresh_store_path(name))
}

fn new(s: &Store, title: &str, severity: &str) -> Task {
    s.with(|tx| create(tx, HUMAN, NewTask { title: title.into(), severity: Some(severity.into()), ..Default::default() }, 100)).unwrap()
}

fn column(s: &Store, status: &str) -> Vec<String> {
    s.with(|tx| list(tx, &Query { statuses: vec![status.into()], ..Default::default() })).unwrap().into_iter().map(|t| t.id).collect()
}

fn moved(s: &Store, id: &str, to: &str) -> Result<Task, String> {
    s.with(|tx| {
        move_to(tx, HUMAN, id, to, 200)?;
        get(tx, id)
    })
}

#[test]
fn ac106_a_new_task_stands_in_todo_with_its_defaults() {
    let s = store("t-new");
    let t = s.with(|tx| create(tx, HUMAN, NewTask { title: "  Fix the retry loop ".into(), text: "**why**".into(), ..Default::default() }, 100)).unwrap();
    assert_eq!((t.id.as_str(), t.title.as_str(), t.status.as_str(), t.severity.as_str(), t.project.as_str()), ("TASK-1", "Fix the retry loop", "TODO", "P2", "default"));
    assert_eq!(t.owner, HUMAN);
    assert_eq!(s.with(|tx| text_of(tx, "TASK-1")).unwrap(), "**why**");
    assert_eq!(new(&s, "next", "P1").id, "TASK-2", "numbers run on");
}

#[test]
fn ac106_what_is_refused_leaves_nothing() {
    let s = store("t-refused");
    let make = |title: String, text: String, severity: Option<String>, project: Option<String>| s.with(|tx| create(tx, HUMAN, NewTask { title, text, severity, project, ..Default::default() }, 1));
    assert_eq!(make("  ".into(), String::new(), None, None).unwrap_err(), "Title: 1–200 characters");
    assert_eq!(make("x".repeat(201), String::new(), None, None).unwrap_err(), "Title: 1–200 characters");
    assert!(make("é".repeat(200), String::new(), None, None).is_ok(), "characters, not bytes");
    assert_eq!(make("t".into(), "x".repeat((1 << 20) + 1), None, None).unwrap_err(), "Text: at most 1 MiB");
    assert_eq!(make("t".into(), String::new(), Some("P9".into()), None).unwrap_err(), "Severity: one of P0, P1, P2, P3");
    assert_eq!(make("t".into(), String::new(), None, Some("nope".into())).unwrap_err(), "That project is gone.");
    assert_eq!(column(&s, "TODO").len(), 1);
}

#[test]
fn ac105_a_column_reads_by_severity_new_on_top_of_its_own_and_by_hand_within() {
    let s = store("t-order");
    let t1 = new(&s, "one", "P1").id;
    let t2 = new(&s, "two", "P1").id;
    let t3 = new(&s, "three", "P0").id;
    assert_eq!(column(&s, "TODO"), [t3.clone(), t2.clone(), t1.clone()]);
    let t4 = new(&s, "four", "P1").id;
    assert_eq!(column(&s, "TODO"), [t3.clone(), t4.clone(), t2.clone(), t1.clone()], "new on top of the P1 cards");
    s.with(|tx| reorder(tx, &t1, Some(&t2), 300)).unwrap();
    assert_eq!(column(&s, "TODO"), [t3.clone(), t4.clone(), t1.clone(), t2.clone()], "dragged above T-2");
    s.with(|tx| reorder(tx, &t4, None, 300)).unwrap();
    assert_eq!(column(&s, "TODO"), [t3.clone(), t1.clone(), t2.clone(), t4.clone()], "dragged to the end of its severity");
    s.with(|tx| reorder(tx, &t2, Some(&t3), 300)).unwrap();
    assert_eq!(s.with(|tx| get(tx, &t2)).unwrap().severity, "P1", "dropped among P0 cards it stays P1");
    assert_eq!(column(&s, "TODO"), [t3, t2, t1, t4], "on top of the P1 cards");
}

#[test]
fn ac107_any_column_to_any_column_with_its_history() {
    let s = store("t-move");
    let id = new(&s, "t", "P2").id;
    for to in ["WAIT FOR HUMAN", "DONE", "TODO", "FAILED", "IN PROGRESS"] {
        assert_eq!(moved(&s, &id, to).unwrap().status, to);
    }
    assert_eq!(moved(&s, &id, "SOON").unwrap_err(), "Status: one of TODO, IN PROGRESS, WAIT FOR HUMAN, INTEGRATION, FAILED, DONE");
    let h = s.with(|tx| history(tx, &id)).unwrap();
    let lines: Vec<&str> = h.as_array().unwrap().iter().map(|e| e["text"].as_str().unwrap()).collect();
    let me = s.with(|tx| user_name(tx, HUMAN)).unwrap();
    assert_eq!(lines[1], format!("{me} moved it from TODO to WAIT FOR HUMAN"));
    assert_eq!(lines.len(), 6, "made, then five moves");
    s.with(|tx| move_to(tx, DISPATCHER, &id, "DONE", 300)).unwrap();
    assert_eq!(s.with(|tx| get(tx, &id)).unwrap().status, "DONE");
    let h = s.with(|tx| history(tx, &id)).unwrap();
    assert_eq!(h.as_array().unwrap().last().unwrap()["author_kind"], "system", "Dispatcher writes as itself");
}

#[test]
fn ac107_a_move_goes_on_top_of_its_severity_in_its_new_column() {
    let s = store("t-movetop");
    let a = new(&s, "a", "P2").id;
    let b = new(&s, "b", "P2").id;
    moved(&s, &a, "DONE").unwrap();
    moved(&s, &b, "DONE").unwrap();
    assert_eq!(column(&s, "DONE"), [b, a]);
}

#[test]
fn ac113_a_session_holds_one_task_in_progress() {
    let s = store("t-one");
    let (a, b) = (new(&s, "a", "P2").id, new(&s, "b", "P2").id);
    let key = "tmux:local:terminum:%7";
    s.with(|tx| link(tx, HUMAN, &a, Some(key), 1)).unwrap();
    s.with(|tx| link(tx, HUMAN, &b, Some(key), 1)).unwrap();
    moved(&s, &a, "IN PROGRESS").unwrap();
    assert_eq!(moved(&s, &b, "IN PROGRESS").unwrap_err(), format!("Session %7 already works on {a}. Finish or move {a} first."));
    assert_eq!(s.with(|tx| get(tx, &b)).unwrap().status, "TODO", "it stays where it was");
    moved(&s, &a, "DONE").unwrap();
    assert_eq!(moved(&s, &b, "IN PROGRESS").unwrap().status, "IN PROGRESS");
    let c = new(&s, "c", "P2").id;
    moved(&s, &c, "IN PROGRESS").unwrap();
    assert!(s.with(|tx| link(tx, HUMAN, &c, Some(key), 1)).is_err(), "nor by linking one in progress to it");
    assert_eq!(s.with(|tx| get(tx, &c)).unwrap().session, None);
    s.with(|tx| link(tx, HUMAN, &b, None, 1)).unwrap();
    assert_eq!(s.with(|tx| get(tx, &b)).unwrap().session, None);
}

#[test]
fn ac108_comments_and_who_may_change_them() {
    let s = store("t-comment");
    let id = new(&s, "t", "P2").id;
    let c = s.with(|tx| comment(tx, HUMAN, &id, "Use **v2**", 5)).unwrap();
    let agent = s.with(|tx| agent_user(tx, "claude", "api")).unwrap();
    let d = s.with(|tx| comment(tx, &agent, &id, "done", 6)).unwrap();
    assert_eq!(s.with(|tx| change_comment(tx, HUMAN, &id, &d, Some("rewritten"), 7)).unwrap_err(), "Only its human author can change a comment.");
    s.with(|tx| change_comment(tx, HUMAN, &id, &c, Some("Use v3"), 8)).unwrap();
    let h = s.with(|tx| history(tx, &id)).unwrap();
    let found = |event: &str| h.as_array().unwrap().iter().find(|e| e["id"] == event).unwrap().clone();
    assert_eq!(found(&c)["text"], "Use v3");
    assert_eq!(found(&d)["author_name"], "claude · api");
    assert!(h.as_array().unwrap().iter().any(|e| e["text"].as_str().is_some_and(|t| t.ends_with("changed a comment"))), "said in the history");
    s.with(|tx| change_comment(tx, HUMAN, &id, &c, None, 9)).unwrap();
    let h = s.with(|tx| history(tx, &id)).unwrap();
    assert_eq!(h.as_array().unwrap().iter().find(|e| e["id"] == c.as_str()).unwrap()["kind"], "deleted");
    assert_eq!(s.with(|tx| comment(tx, HUMAN, &id, &"x".repeat((256 << 10) + 1), 9)).unwrap_err(), "Comment: at most 256 KiB");
}

#[test]
fn ac109_a_text_can_be_purged() {
    let s = store("t-purge");
    let id = s.with(|tx| create(tx, HUMAN, NewTask { title: "t".into(), text: "secret".into(), ..Default::default() }, 1)).unwrap().id;
    s.with(|tx| purge_text(tx, HUMAN, &id, 2)).unwrap();
    assert_eq!(s.with(|tx| text_of(tx, &id)).unwrap(), "");
}

#[test]
fn ac112_one_level_of_subtasks_counted_on_the_parent_and_moved_with_it() {
    let s = store("t-subs");
    let up = new(&s, "up", "P1").id;
    let kid = s.with(|tx| create(tx, HUMAN, NewTask { title: "kid".into(), parent: Some(up.clone()), ..Default::default() }, 1)).unwrap();
    assert_eq!(kid.parent.as_deref(), Some(up.as_str()));
    let refused = s.with(|tx| create(tx, HUMAN, NewTask { title: "deep".into(), parent: Some(kid.id.clone()), ..Default::default() }, 1));
    assert_eq!(refused.unwrap_err(), "A subtask cannot have subtasks");
    moved(&s, &kid.id, "DONE").unwrap();
    let t = s.with(|tx| get(tx, &up)).unwrap();
    assert_eq!((t.subtasks_done, t.subtasks, t.status.as_str()), (1, 1, "TODO"), "the parent's status never changes by itself");
    assert_eq!(column(&s, "DONE"), vec![kid.id.clone()], "a card of its own in every column but TODO");
    let todo = s.with(|tx| create(tx, HUMAN, NewTask { title: "kid in todo".into(), parent: Some(up.clone()), ..Default::default() }, 1)).unwrap();
    assert_eq!(column(&s, "TODO"), vec![up.clone()], "in TODO only in its parent unless asked");
    let all = s.with(|tx| list(tx, &Query { statuses: vec!["TODO".into()], todo_subtasks: true, ..Default::default() })).unwrap();
    assert_eq!(all.len(), 2);
    let c = s.with(|tx| counts(tx, &Query::default())).unwrap();
    assert_eq!((c["TODO"].as_i64(), c["DONE"].as_i64()), (Some(1), Some(1)), "a head counts the cards it shows");
    s.with(|tx| archive(tx, HUMAN, &todo.id, true, 2)).unwrap();
    s.with(|tx| tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('web', 'web', 1, '', 0)", []).map_err(sql)).unwrap();
    s.with(|tx| set_project(tx, HUMAN, &up, "web", 2)).unwrap();
    assert_eq!(s.with(|tx| get(tx, &kid.id)).unwrap().project, "web");
    let asked = s.with(|tx| create(tx, HUMAN, NewTask { title: "kid2".into(), parent: Some(up.clone()), project: Some("default".into()), ..Default::default() }, 1)).unwrap();
    assert_eq!(asked.project, "web", "a subtask stands in its parent's project");
    s.with(|tx| link(tx, HUMAN, &asked.id, Some("tmux:local:t:%1"), 1)).unwrap();
    let refused = s.with(|tx| set_project(tx, HUMAN, &up, "default", 2));
    assert_eq!(refused.unwrap_err(), format!("{} has a session of its own: unlink it first.", asked.id));
}

#[test]
fn ac113_moving_across_projects_asks_can_unlink_and_sees_a_session_s_other_tasks() {
    let s = store("t-across");
    s.with(|tx| tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('web', 'web', 1, '', 0)", []).map_err(sql)).unwrap();
    let (a, b, free) = (new(&s, "a", "P2").id, new(&s, "b", "P2").id, new(&s, "free", "P2").id);
    let key = "tmux:local:terminum:%7";
    s.with(|tx| link(tx, HUMAN, &a, Some(key), 1)).unwrap();
    s.with(|tx| link(tx, HUMAN, &b, Some(key), 1)).unwrap();
    let moved = |id: &str, choice: Option<&str>| s.with(|tx| change_project(tx, HUMAN, id, "web", choice, 2));
    assert_eq!(moved(&a, None).unwrap(), ProjectMove::Ask);
    assert_eq!(s.with(|tx| get(tx, &a)).unwrap().project, "default", "nothing moved until it is answered");
    assert_eq!(moved(&a, Some("move")).unwrap_err(), format!("This session also holds {b}: unlink it, or move {b} first."));
    assert_eq!(moved(&a, Some("unlink")).unwrap(), ProjectMove::Done);
    let t = s.with(|tx| get(tx, &a)).unwrap();
    assert_eq!((t.project.as_str(), t.session.as_deref()), ("web", None));
    assert_eq!(moved(&b, Some("move")).unwrap(), ProjectMove::SessionFollows(key.to_string()), "alone in it now, the session goes too");
    assert_eq!(moved(&free, None).unwrap(), ProjectMove::Done, "no session, nothing to ask");
    assert_eq!(moved(&free, None).unwrap(), ProjectMove::Done, "already there");
}

/// AC-113 failure (D02): a task whose session could not follow goes back where it was the way
/// moves::move_back takes it, its subtasks too, and its session stays linked.
#[test]
fn ac113_a_task_whose_session_could_not_follow_goes_back() {
    let s = store("t-move-back");
    s.with(|tx| tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('web', 'web', 1, '', 0)", []).map_err(sql)).unwrap();
    let a = new(&s, "a", "P2").id;
    let key = "tmux:local:terminum:%8";
    s.with(|tx| link(tx, HUMAN, &a, Some(key), 1)).unwrap();
    assert_eq!(s.with(|tx| change_project(tx, HUMAN, &a, "web", Some("move"), 2)).unwrap(), ProjectMove::SessionFollows(key.to_string()));
    s.with(|tx| change_project(tx, HUMAN, &a, "default", Some("move"), 3)).unwrap();
    let t = s.with(|tx| get(tx, &a)).unwrap();
    assert_eq!((t.project.as_str(), t.session.as_deref()), ("default", Some(key)));
}

#[test]
fn ac111_filters_hold_together_and_count_columns() {
    let s = store("t-filter");
    s.with(|tx| tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('web', 'web', 1, '', 0)", []).map_err(sql)).unwrap();
    let a = new(&s, "Fix the retry 100%", "P0").id;
    new(&s, "other", "P1");
    let agent = s.with(|tx| agent_user(tx, "claude", "api")).unwrap();
    let w = s.with(|tx| create(tx, &agent, NewTask { title: "web one".into(), text: "retry here".into(), project: Some("web".into()), severity: Some("P1".into()), owner: Some(agent.clone()), by_agent: Some(10), ..Default::default() }, 1)).unwrap();
    let ids = |q: Query| s.with(|tx| list(tx, &q)).unwrap().into_iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(ids(Query { projects: vec!["web".into()], ..Default::default() }), vec![w.id.clone()]);
    assert_eq!(ids(Query { severities: vec!["P0".into()], ..Default::default() }), vec![a.clone()]);
    assert_eq!(ids(Query { owner: Some("agents".into()), ..Default::default() }), vec![w.id.clone()]);
    assert_eq!(ids(Query { text: Some("retry".into()), ..Default::default() }).len(), 2, "title or text");
    assert_eq!(ids(Query { text: Some("100%".into()), ..Default::default() }), vec![a.clone()], "a % is itself");
    assert_eq!(ids(Query { text: Some(w.id.clone()), ..Default::default() }), vec![w.id.clone()], "by its ID");
    assert_eq!(ids(Query { projects: vec!["default".into()], severities: vec!["P1".into()], ..Default::default() }).len(), 1);
    let c = s.with(|tx| counts(tx, &Query { severities: vec!["P1".into()], ..Default::default() })).unwrap();
    assert_eq!((c["TODO"].as_i64(), c["DONE"].as_i64()), (Some(2), Some(0)));
    assert_eq!(ids(Query { limit: 1, after: 1, ..Default::default() }).len(), 1, "a page");
}

#[test]
fn ac115_a_repeat_and_the_agents_limit() {
    let s = store("t-repeat");
    let a = new(&s, "Fix  the Retry loop.", "P2").id;
    use crate::tasks::query::repeat_of;
    assert_eq!(s.with(|tx| repeat_of(tx, "default", "fix the retry LOOP")).unwrap(), Some(a.clone()));
    assert_eq!(s.with(|tx| repeat_of(tx, "default", "another")).unwrap(), None);
    moved(&s, &a, "DONE").unwrap();
    assert_eq!(s.with(|tx| repeat_of(tx, "default", "fix the retry loop")).unwrap(), None, "only open ones");
}

/// An agent's create_task in the Default project under `open_most` (settings.json's agentOpenTasks).
fn by_agent(s: &Store, title: &str, open_most: i64) -> Result<Task, String> {
    let agent = s.with(|tx| agent_user(tx, "codex", "web")).unwrap();
    s.with(|tx| create(tx, &agent, NewTask { title: title.into(), by_agent: Some(open_most), ..Default::default() }, 1))
}

const AT_3: &str = "This project holds 3 open tasks by agents, the most settings.json's \"agentOpenTasks\" allows. Ask the user to close some, or to raise that limit.";

#[test]
fn ac115_the_agents_limit_as_configured_counts_only_their_open_tasks() {
    let s = store("t-agents-most");
    let made: Vec<String> = (0..3).map(|n| by_agent(&s, &format!("n{n}"), 3).unwrap().id).collect();
    assert_eq!(by_agent(&s, "over", 3).unwrap_err(), AT_3, "refused, naming the limit and where it is set");
    assert!(s.with(|tx| create(tx, HUMAN, NewTask { title: "a human's".into(), ..Default::default() }, 1)).is_ok(), "a human's task is never refused, nor counted");
    assert_eq!(by_agent(&s, "over", 3).unwrap_err(), AT_3);
    assert!(by_agent(&s, "a raised limit", 4).is_ok(), "the limit read at each call");
    assert_eq!(by_agent(&s, "over", 2).unwrap_err().split(',').next(), Some("This project holds 2 open tasks by agents"), "a lowered limit refuses new ones only");
    assert_eq!(column(&s, "TODO").len(), 5, "nothing closed or archived by it");
    moved(&s, &made[0], "DONE").unwrap();
    assert!(by_agent(&s, "after a DONE", 4).is_ok(), "a DONE task frees a place");
    s.with(|tx| archive(tx, HUMAN, &made[1], true, 2)).unwrap();
    assert!(by_agent(&s, "after an archive", 4).is_ok(), "an archived task frees a place");
}

#[test]
fn ac115_the_agents_limit_is_10000_by_default() {
    let s = store("t-agents-default");
    let most = crate::settings::Settings::default().agent_open_tasks;
    let one = by_agent(&s, "one", most).unwrap();
    // the rest copies of it, in one statement: the count reads only the tasks' rows
    s.with(|tx| tx.execute("WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?2)
        INSERT INTO tasks (id, number, project, title, body, status, severity, rank, owner, by_agent, updated_at, created_at)
        SELECT 'seed' || i, 100000 + i, project, 'seed ' || i, body, status, severity, rank, owner, by_agent, updated_at, created_at FROM tasks, n WHERE id = ?1",
        rusqlite::params![one.key, most - 1]).map_err(sql)).unwrap();
    let over = by_agent(&s, "over", most).unwrap_err();
    assert!(over.starts_with("This project holds 10000 open tasks by agents, the most settings.json's \"agentOpenTasks\" allows."), "{over}");
}

#[test]
fn ac113_a_link_follows_a_restore_and_drops_when_the_server_starts_anew() {
    use crate::tasks::projects::{links_dropped, links_restored};
    let s = store("t-links");
    let (a, b, c) = (new(&s, "a", "P2").id, new(&s, "b", "P2").id, new(&s, "c", "P2").id);
    let prefix = "tmux:local:terminum:";
    s.with(|tx| link(tx, HUMAN, &a, Some("tmux:local:terminum:%1"), 1)).unwrap();
    s.with(|tx| link(tx, HUMAN, &b, Some("tmux:local:terminum:%2"), 1)).unwrap();
    s.with(|tx| link(tx, HUMAN, &c, Some("tmux:devbox:default:%1"), 1)).unwrap();
    let session = |id: &str| s.with(|tx| get(tx, id)).unwrap().session;
    assert_eq!(s.with(|tx| links_restored(tx, prefix, &[("%1".into(), "%7".into())], 2)).unwrap(), 2);
    assert_eq!(session(&a).as_deref(), Some("tmux:local:terminum:%7"), "the restored pane");
    assert_eq!(session(&b), None, "not made again: dropped, never naming another pane");
    assert_eq!(session(&c).as_deref(), Some("tmux:devbox:default:%1"), "another server's stays");
    assert!(s.with(|tx| history(tx, &b)).unwrap().as_array().unwrap().iter().any(|e| e["text"] == "Its tmux server started anew: the session's link was dropped"));
    assert_eq!(s.with(|tx| links_dropped(tx, prefix, 3)).unwrap(), 1);
    assert_eq!(session(&a), None);
    assert_eq!(session(&c).as_deref(), Some("tmux:devbox:default:%1"));
}

#[test]
fn ac150_where_a_task_was_made_follows_a_restore_and_is_forgotten_when_the_server_starts_anew() {
    use crate::tasks::projects::{links_dropped, links_restored};
    use crate::tasks::query::{list, Query};
    let s = store("t-made-in");
    let made = |pane: &str| s.with(|tx| create(tx, HUMAN, NewTask { title: format!("made in {pane}"), made_in: Some(format!("tmux:local:terminum:{pane}")), ..Default::default() }, 1)).unwrap().id;
    let (a, _) = (made("%1"), made("%2"));
    let of = |pane: &str| s.with(|tx| list(tx, &Query { made_in: Some(format!("tmux:local:terminum:{pane}")), todo_subtasks: true, ..Default::default() })).unwrap().into_iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(of("%1"), std::slice::from_ref(&a));
    s.with(|tx| links_restored(tx, "tmux:local:terminum:", &[("%1".into(), "%7".into())], 2)).unwrap();
    assert_eq!((of("%7"), of("%1"), of("%2")), (vec![a.clone()], vec![], vec![]), "the restored pane's; one not made again forgets");
    s.with(|tx| links_dropped(tx, "tmux:local:terminum:", 3)).unwrap();
    assert!(of("%7").is_empty(), "a new pane of an old number counts none of them");
}

#[test]
fn ac174_a_run_s_pane_follows_a_restore_and_is_forgotten_when_the_server_starts_anew() {
    use crate::tasks::projects::{links_dropped, links_restored};
    let s = store("t-run-panes");
    let run = |id: &str, pane: &str| s.with(|tx| tx.execute("INSERT INTO runs (id, agent_id, kind, command, folder, pane_key, state) VALUES (?1, 'a', 'claude', 'claude', '/w', ?2, 'left')", (id, pane)).map(drop).map_err(sql)).unwrap();
    run("r1", "tmux:local:terminum:%1");
    run("r2", "tmux:local:terminum:%2");
    run("r3", "tmux:devbox:default:%1");
    let pane = |id: &str| s.with(|tx| tx.query_row("SELECT pane_key FROM runs WHERE id = ?1", [id], |r| r.get::<_, Option<String>>(0)).map_err(sql)).unwrap();
    s.with(|tx| links_restored(tx, "tmux:local:terminum:", &[("%1".into(), "%7".into())], 2)).unwrap();
    assert_eq!((pane("r1").as_deref(), pane("r2"), pane("r3").as_deref()), (Some("tmux:local:terminum:%7"), None, Some("tmux:devbox:default:%1")),
               "a worker's pane stays its run's; one not made again names none, so a human's pane of its number is no worker");
    s.with(|tx| links_dropped(tx, "tmux:local:terminum:", 3)).unwrap();
    assert_eq!((pane("r1"), pane("r3").as_deref()), (None, Some("tmux:devbox:default:%1")), "started anew: its numbers name other panes");
}

#[test]
fn ac113_a_task_in_progress_fails_when_its_session_closes() {
    use crate::dispatcher::closed::{session_closed, sessions_closed, Closers, SERVER_ANEW};
    use crate::tasks::projects::{links_dropped, links_restored};
    use std::collections::HashSet;
    let s = store("t-closed");
    let prefix = "tmux:local:terminum:";
    let task = |title: &str, pane: &str, status: &str| {
        let id = new(&s, title, "P2").id;
        s.with(|tx| link(tx, HUMAN, &id, Some(&format!("{prefix}{pane}")), 1)).unwrap();
        if status != "TODO" {
            moved(&s, &id, status).unwrap();
        }
        id
    };
    let key = |id: &str| s.with(|tx| get(tx, id)).unwrap().key;
    let (gone, live, waits, todo) = (task("gone", "%1", "IN PROGRESS"), task("live", "%2", "IN PROGRESS"), task("waits", "%3", "WAIT FOR HUMAN"), task("todo", "%4", "TODO"));
    let (held, far, batch, archived) = (task("held", "%5", "IN PROGRESS"), task("far", "%6", "IN PROGRESS"), task("batch", "%7", "IN PROGRESS"), task("archived", "%8", "IN PROGRESS"));
    let [far_key, archived_key, held_key, batch_key] = [&far, &archived, &held, &batch].map(|id| key(id));
    s.with(|tx| {
        tx.execute("UPDATE tasks SET session_key = 'tmux:devbox:default:%6' WHERE id = ?1", [&far_key]).map_err(sql)?;
        tx.execute("UPDATE tasks SET archived_at = 150 WHERE id = ?1", [&archived_key]).map_err(sql)?;
        // a Dispatcher run still at work on `held`: its walk decides (it may resume it, terminum-dispatcher.md AC-205)
        tx.execute("INSERT INTO runs (id, agent_id, kind, command, folder, pane_key, state) VALUES ('r1', 'a', 'claude', 'claude', '/w', 'tmux:local:terminum:%5', 'working')", []).map_err(sql)?;
        tx.execute("INSERT INTO run_tasks (run, task) VALUES ('r1', ?1)", [&held_key]).map_err(sql)?;
        // a live batch's integration task ends with its batch (terminum-integration.md AC-194)
        tx.execute("INSERT INTO integration_batches (project, number, task, tasks, base_sha, state, created_at) VALUES ('default', 1, ?1, '[]', 'x', 'checks', 5)", [&batch_key]).map(drop).map_err(sql)
    }).unwrap();
    let (every, nobody): (HashSet<String>, _) = ([format!("{prefix}%2")].into(), Closers::default());
    assert_eq!(s.with(|tx| sessions_closed(tx, prefix, &every, &nobody, 230)).unwrap(), 0, "moved within the minute: a list then may predate its pane");
    assert_eq!(s.with(|tx| sessions_closed(tx, prefix, &every, &nobody, 300)).unwrap(), 1);
    let status = |id: &str| s.with(|tx| get(tx, id)).unwrap().status;
    assert_eq!(status(&gone), "FAILED", "nobody works on it any more");
    let says = |id: &str, why: &str| s.with(|tx| history(tx, id)).unwrap().as_array().unwrap().iter().any(|e| e["text"] == why);
    assert!(says(&gone, &session_closed(None)), "its history says why");
    assert_eq!(s.with(|tx| get(tx, &gone)).unwrap().session.as_deref(), Some("tmux:local:terminum:%1"), "its link stays: the card says session closed");
    assert_eq!([&live, &waits, &todo, &held, &far, &batch, &archived].map(|id| status(id)),
               ["IN PROGRESS", "WAIT FOR HUMAN", "TODO", "IN PROGRESS", "IN PROGRESS", "IN PROGRESS", "IN PROGRESS"],
               "a live session's, a wait for a human, a task not begun, a Dispatcher run's, another server's, a batch's and an archived one stay");
    assert_eq!(s.with(|tx| sessions_closed(tx, prefix, &every, &nobody, 400)).unwrap(), 0, "once");
    // restored: a pane not made again is gone; a live batch's task never stops the others
    s.with(|tx| links_restored(tx, prefix, &[("%2".into(), "%12".into())], 500)).unwrap();
    assert_eq!((status(&live), status(&held)), ("IN PROGRESS".into(), "IN PROGRESS".into()), "the restored pane's stays, the run's is its walk's");
    // started anew: its sessions are gone too
    s.with(|tx| tx.execute("UPDATE runs SET state = 'closed'", []).map(drop).map_err(sql)).unwrap();
    s.with(|tx| links_dropped(tx, prefix, 600)).unwrap();
    assert_eq!([&live, &waits, &batch].map(|id| status(id)), ["FAILED", "WAIT FOR HUMAN", "IN PROGRESS"]);
    assert!(says(&live, SERVER_ANEW), "and why");
}
