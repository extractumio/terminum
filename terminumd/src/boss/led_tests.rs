// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum-boss.md AC-327: terminumd's second line, by whose work a run is and what the owner said of production.

use super::*;
use crate::dispatcher::runs::{self, How, Run, Started};
use crate::tasks::ops::NewTask;
use crate::tasks::store::{Store, HUMAN};

fn store(name: &str) -> Store {
    let s = Store::open(crate::testutil::fresh_dir(name).join("kanban.sqlite"));
    s.with(|tx| {
        tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES ('api', 'api', 1, '/w', 0)", []).map_err(sql)?;
        crate::tasks::slugs::fill(tx)?;
        for user in ["boss:api", "manager:api:t"] {
            ops::agent_named(tx, user.into(), user)?;
        }
        Ok(())
    }).unwrap();
    s
}

fn run_of(tx: &Transaction, by: &str, led: bool, tasks: &[String]) -> Result<String, String> {
    let like = Run { agent_id: "a1".into(), agent_name: "Opus".into(), kind: "claude".into(), project: "api".into(), agent_session: Some("c1".into()), ..Default::default() };
    runs::add(tx, &like, tasks, Started { by, how: How::Run, led }, 6)
}

#[test]
fn ac327_a_prompt_of_the_boss_s_work_carries_the_second_line_unless_the_owner_said_no() {
    let s = store("led-line");
    s.with(|tx| {
        let made = |who: &str| ops::create(tx, who, NewTask { title: "t".into(), text: "b".into(), project: Some("api".into()), ..Default::default() }, 1).map(|t| t.key);
        let (his, the_boss_s) = (made(HUMAN)?, made("boss:api")?);
        let line = |id: &str| with_line(tx, "api", id, "Do it.");
        let own = run_of(tx, HUMAN, false, std::slice::from_ref(&his))?;
        for id in [run_of(tx, "boss:api", false, std::slice::from_ref(&his))?, run_of(tx, "manager:api:t", true, std::slice::from_ref(&his))?, run_of(tx, HUMAN, false, &[his.clone(), the_boss_s])?] {
            let said = line(&id)?;
            assert_eq!(said, "Do it.\n\nThis is no go-ahead to land: a landing here reaches production, and the owner decides.");
            assert_eq!(with_line(tx, "api", &id, &said)?, said, "said once");
        }
        assert_eq!(line(&own)?, "Do it.");
        // its session took a text of the Boss's: what Dispatcher types there next says it, until a human prompts
        told(tx, "api", Place { conversation: Some("c1"), pane: None }, None, 5)?;
        assert!(line(&own)?.ends_with(SECOND_LINE));
        prompted(tx, Place { conversation: Some("c1"), pane: None }, 6)?;
        assert_eq!(line(&own)?, "Do it.");
        let led = run_of(tx, "boss:api", false, &[his])?;
        for (production, says) in [("1", true), ("NULL", true), ("0", false)] {
            tx.execute(&format!("INSERT INTO boss_seats (project, state, production) VALUES ('api', 'on', {production}) ON CONFLICT DO UPDATE SET production = {production}"), []).map_err(sql)?;
            assert_eq!(line(&led)?.ends_with(SECOND_LINE), says, "production {production}");
        }
        Ok(())
    }).unwrap();
}

/// A row's number comes again once the row is gone: what takes one session's mark back takes no other's.
#[test]
fn ac327_a_mark_taken_back_late_is_no_other_session_s() {
    store("led-again").with(|tx| {
        let there = |conversation: &'static str| Place { conversation: Some(conversation), pane: None };
        let first = told(tx, "api", there("c1"), None, 5)?.unwrap();
        prompted(tx, there("c1"), 6)?;
        let second = told(tx, "api", there("c2"), None, 7)?.unwrap();
        unmarked(tx, &first)?;
        assert!(took(tx, there("c2"))?);
        unmarked(tx, &second)?;
        assert!(!took(tx, there("c2"))?);
        Ok(())
    }).unwrap();
}

/// A human's start that goes on in a conversation the Boss wrote to is their word there once the agent took it; one that is
/// missed was never heard.
#[test]
fn ac327_a_human_s_start_that_was_missed_leaves_the_boss_s_word_the_last() {
    store("led-missed").with(|tx| {
        let there = Place { conversation: Some("c1"), pane: None };
        let task = ops::create(tx, HUMAN, NewTask { title: "t".into(), project: Some("api".into()), ..Default::default() }, 1)?.key;
        let run = run_of(tx, HUMAN, false, &[task])?;
        told(tx, "api", there, None, 5)?;
        for heard in [false, true] {
            lifted(tx, there, 6)?;
            assert!(!took(tx, there)?, "their own start is not the Boss's work");
            if heard { taken(tx, Some("c1"))?; }
            missed(tx, &run)?;
            assert_eq!(took(tx, there)?, !heard, "heard {heard}");
        }
        Ok(())
    }).unwrap();
}
