// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A day in WAIT FOR HUMAN with no answer fails the task (AC-294).

use super::*;
use crate::tasks::ops::{sql, NewTask, Task};
use crate::tasks::store::Store;
use serde_json::json;

const ASKED: i64 = 1_000;

fn store(name: &str) -> Store {
    Store::open(crate::testutil::fresh_dir(name).join("kanban.sqlite"))
}

fn asked(tx: &Transaction, title: &str, parent: Option<&str>, at: i64) -> Task {
    let t = ops::create(tx, HUMAN, NewTask { title: title.into(), parent: parent.map(str::to_string), ..Default::default() }, at).unwrap();
    crate::tasks::comments::wait_for_owner(tx, DISPATCHER, &t, crate::tasks::closeout::ASKED, &json!({}), at).unwrap();
    t
}

fn status(tx: &Transaction, t: &Task) -> String {
    ops::get(tx, &t.id).unwrap().status
}

#[test]
fn ac294_unanswered_for_a_day_it_fails_and_says_why() {
    store("unanswered-day").with(|tx| {
        let (old, young) = (asked(tx, "old", None, ASKED), asked(tx, "young", None, ASKED + 60));
        assert_eq!(due(tx, ASKED + AFTER - 1)?, Vec::<String>::new(), "not yet");
        assert_eq!(due(tx, ASKED + AFTER)?, vec![old.id.clone()]);
        assert_eq!((status(tx, &old).as_str(), status(tx, &young).as_str()), ("FAILED", "WAIT FOR HUMAN"));
        let history = ops::history(tx, &old.id)?.to_string();
        assert!(history.contains("Dispatcher moved it from WAIT FOR HUMAN to FAILED") && history.contains("No answer in 24 hours."), "{history}");
        assert!(history.contains("only you know which API"), "what it asked stays on it");
        assert_eq!(due(tx, ASKED + AFTER)?, Vec::<String>::new(), "once");
        Ok(())
    }).unwrap();
}

#[test]
fn ac294_a_question_a_human_s_word_and_a_return_from_the_archive_start_the_day_again() {
    store("unanswered-again").with(|tx| {
        let [again, back, said, agent] = ["asks again", "archived", "the human commented", "an agent commented"].map(|title| asked(tx, title, None, ASKED));
        let later = ASKED + AFTER - 60;
        ops::questions(tx, DISPATCHER, &again.id, crate::tasks::closeout::ASKED, later)?;
        ops::archive(tx, HUMAN, &back.id, true, later)?;
        ops::comment(tx, HUMAN, &said.id, "I will check it tomorrow", later)?;
        ops::comment(tx, DISPATCHER, &agent.id, "a note, no one's answer", later)?;
        assert_eq!(due(tx, ASKED + AFTER)?, vec![agent.id.clone()], "only the one no human said a word on");
        ops::archive(tx, HUMAN, &back.id, false, later + 30)?;
        assert_eq!(due(tx, later + AFTER)?, vec![again.id.clone(), said.id.clone()]);
        assert_eq!(due(tx, later + 30 + AFTER)?, vec![back.id.clone()]);
        Ok(())
    }).unwrap();
}

#[test]
fn ac294_an_answer_queued_for_its_agent_waits_for_no_human() {
    store("unanswered-queued").with(|tx| {
        tx.execute("INSERT INTO agents (id, project, name, kind, command, color, at_once) VALUES ('a', 'default', 'Smith', 'claude', 'claude', 0, 1)", []).map_err(sql)?;
        let (main, member) = (asked(tx, "answered", None, ASKED), asked(tx, "goes with it", None, ASKED));
        crate::dispatcher::waits::add(tx, &main, "a", "default", &json!({"also": [member.id]}), ASKED + 60)?;
        assert_eq!(due(tx, ASKED + 3 * AFTER)?, Vec::<String>::new(), "it waits for its agent's room (AC-169)");
        crate::dispatcher::waits::remove(tx, &main.key)?;
        assert_eq!(due(tx, ASKED + 3 * AFTER)?, vec![main.id.clone(), member.id.clone()], "the wait called off: unanswered again");
        Ok(())
    }).unwrap();
}

#[test]
fn ac294_a_batch_s_integration_task_ends_with_its_batch() {
    store("unanswered-batch").with(|tx| {
        let t = asked(tx, "Integration batch 7", None, ASKED);
        tx.execute("INSERT INTO integration_batches (project, number, task, tasks, base_sha, state, created_at) VALUES ('default', 7, ?1, '[]', 'x', 'after failed', 5)", [&t.key]).map_err(sql)?;
        assert_eq!(due(tx, ASKED + 3 * AFTER)?, Vec::<String>::new(), "its keys decide (terminum-integration.md AC-194)");
        tx.execute("UPDATE integration_batches SET state = 'ended' WHERE task = ?1", [&t.key]).map_err(sql)?;
        assert_eq!(due(tx, ASKED + 3 * AFTER)?, vec![t.id.clone()]);
        Ok(())
    }).unwrap();
}

#[test]
fn ac294_a_subtask_and_its_main_task_each_have_their_own_day() {
    store("unanswered-family").with(|tx| {
        let main = asked(tx, "main", None, ASKED + 600);
        let sub = asked(tx, "sub", Some(&main.id), ASKED);
        let other = ops::create(tx, HUMAN, NewTask { title: "in progress".into(), parent: Some(main.id.clone()), ..Default::default() }, ASKED)?;
        ops::move_to(tx, HUMAN, &other.id, "IN PROGRESS", ASKED)?;
        assert_eq!(due(tx, ASKED + AFTER)?, vec![sub.id.clone()]);
        assert_eq!((status(tx, &main).as_str(), status(tx, &other).as_str()), ("WAIT FOR HUMAN", "IN PROGRESS"), "only what waited its day");
        assert_eq!(due(tx, ASKED + 600 + AFTER)?, vec![main.id.clone()]);
        Ok(())
    }).unwrap();
}

#[test]
fn ac294_its_run_s_conversation_stays_for_run() {
    use crate::dispatcher::runs::{self, Phase, Run};
    store("unanswered-run").with(|tx| {
        let t = asked(tx, "asked in a run", None, ASKED);
        let like = Run { agent_id: "a".into(), kind: "claude".into(), command: "claude".into(), folder: "/srv".into(), project: "default".into(), ..Default::default() };
        let run = runs::add(tx, &like, std::slice::from_ref(&t.key), Default::default(), ASKED)?;
        runs::change(tx, &run, |r| { r.state = Phase::Closed; r.asked = true; r.agent_session = Some("conv-1".into()); })?;
        assert_eq!(due(tx, ASKED + AFTER)?, vec![t.id.clone()]);
        let last = runs::last_of(tx, &t.key)?.expect("its run");
        assert_eq!((last.status.as_str(), last.agent_session.as_deref()), ("FAILED", Some("conv-1")), "RUN resumes this conversation (AC-122)");
        Ok(())
    }).unwrap();
}

#[test]
fn ac294_an_agent_waiting_in_its_window_keeps_its_task() {
    use crate::dispatcher::runs::{self, Phase, Run};
    store("unanswered-window").with(|tx| {
        let t = asked(tx, "asks in its window", None, ASKED);
        let like = Run { agent_id: "a".into(), kind: "claude".into(), command: "claude".into(), folder: "/srv".into(), project: "default".into(), ..Default::default() };
        let run = runs::add(tx, &like, std::slice::from_ref(&t.key), Default::default(), ASKED)?;
        runs::change(tx, &run, |r| r.wait_moved = true)?;
        assert_eq!(due(tx, ASKED + 3 * AFTER)?, Vec::<String>::new(), "its run lives and holds its slot (AC-124)");
        runs::change(tx, &run, |r| r.state = Phase::Closed)?;
        assert_eq!(due(tx, ASKED + 3 * AFTER)?, vec![t.id.clone()], "its window gone, it waits as any");
        Ok(())
    }).unwrap();
}

#[test]
fn ac294_a_task_the_supervisor_asked_on_is_its_screen_s() {
    store("unanswered-supervisor").with(|tx| {
        let supervisor = crate::roles::supervisor::author(tx, "default")?;
        let (card, later) = (asked(tx, "Supervisor configuration decision", None, ASKED), asked(tx, "an agent asks after it", None, ASKED));
        for t in [&card, &later] {
            ops::questions(tx, &supervisor, &t.id, crate::tasks::closeout::ASKED, ASKED)?;
        }
        ops::questions(tx, DISPATCHER, &later.id, crate::tasks::closeout::ASKED, ASKED + 1)?;
        assert_eq!(due(tx, ASKED + 3 * AFTER)?, vec![later.id.clone()], "only its newest question says whose it is (terminum-supervisor.md AC-240)");
        Ok(())
    }).unwrap();
}

#[test]
fn ac157_run_s_prompts_say_what_an_agent_settles_itself_and_the_day_a_question_has() {
    let words = crate::tasks::closeout::ask_only!();
    for prompt in [super::super::press::ASK, super::super::press::ASK_TOGETHER] {
        assert!(prompt.contains(words), "{prompt}");
    }
}

/// A task whose agent asked only that the human check its finished result (ask_human's closes, AC-285).
fn to_check(tx: &Transaction, title: &str, at: i64) -> Task {
    let t = ops::create(tx, HUMAN, NewTask { title: title.into(), ..Default::default() }, at).unwrap();
    crate::tasks::comments::wait_for_owner(tx, DISPATCHER, &t, crate::tasks::closeout::ASKED, &json!({"closes": "yes"}), at).unwrap();
    t
}

#[test]
fn ac294_a_result_left_unchecked_for_a_day_stands_and_a_finished_task_never_fails() {
    use crate::dispatcher::runs::{self, Run};
    store("unanswered-closes").with(|tx| {
        let checked = to_check(tx, "landed, asks for a look", ASKED);
        let done = ops::create(tx, HUMAN, NewTask { title: "finished".into(), ..Default::default() }, ASKED)?;
        ops::move_to(tx, HUMAN, &done.id, "DONE", ASKED)?;
        // one whose run's subtask is open: Accept and close would be refused, so it fails as any
        let main = to_check(tx, "main, its subtask open", ASKED);
        let sub = ops::create(tx, HUMAN, NewTask { title: "sub".into(), parent: Some(main.id.clone()), ..Default::default() }, ASKED)?;
        let like = Run { agent_id: "a".into(), kind: "claude".into(), command: "claude".into(), folder: "/srv".into(), project: "default".into(), ..Default::default() };
        runs::add(tx, &like, &[main.key.clone(), sub.key.clone()], Default::default(), ASKED)?;
        assert_eq!(due(tx, ASKED + AFTER - 1)?, Vec::<String>::new(), "not yet");
        assert_eq!(due(tx, ASKED + AFTER)?, vec![checked.id.clone(), main.id.clone()]);
        assert_eq!((status(tx, &checked).as_str(), status(tx, &done).as_str(), status(tx, &main).as_str()), ("DONE", "DONE", "FAILED"));
        let history = ops::history(tx, &checked.id)?.to_string();
        assert!(history.contains(STANDS) && !history.contains(WORDS), "{history}");
        assert_eq!(due(tx, ASKED + 3 * AFTER)?, Vec::<String>::new(), "a DONE task is never failed by this clock");
        Ok(())
    }).unwrap();
}
