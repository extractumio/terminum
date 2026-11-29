// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-210: a worker supplies a dependency, and the project's existing dispatch grant starts it.
use super::*;
use crate::dispatcher::waits;
use crate::tasks::attrs::{link, Link};

#[test]
fn ac210_only_a_current_eligible_prerequisite_gets_a_direct_start_in_either_mode() {
    store("direct-prerequisite").with(|tx| {
        let parent = task(tx, "Cleanup after the fix", "P2");
        let fix = task(tx, "Fix repeated cards", "P1");
        let unrelated = task(tx, "Other urgent work", "P0");
        let wait = || waits::add_after(tx, &parent, "a", "api", &serde_json::json!({}),
            std::slice::from_ref(&fix.key), NOW);
        wait()?;
        for mode in [auto::ORDER, auto::AGENT] {
            tx.execute("UPDATE projects SET auto_mode = ?1 WHERE id = 'api'", [mode]).map_err(sql)?;
            let Due::Prerequisite(pick) = decide(tx, "api", NOW)? else { panic!("no direct start in {mode}") };
            assert_eq!((&pick.task.id, pick.task.waiter.as_ref()), (&fix.id, Some(&parent.id)));
        }
        let Due::Prerequisite(pick) = decide(tx, "api", NOW)? else { panic!("no prerequisite") };
        let family = std::slice::from_ref(&fix);
        assert!(pick.admits(tx, family, NOW)?);
        assert!(pick.failed(tx, crate::dispatcher::prerequisite::PREPARING, NOW)?.is_none());
        assert!(setting(tx).on, "a concurrent press keeps the project enabled");
        waits::remove(tx, &parent.key)?;
        assert!(!pick.admits(tx, family, NOW)?, "cancellation before admission");
        wait()?;
        tx.execute("UPDATE projects SET auto_on = 0 WHERE id = 'api'", []).map_err(sql)?;
        assert!(!pick.admits(tx, family, NOW)?);
        assert_eq!(decide(tx, "api", NOW)?, Due::Nothing);
        tx.execute("UPDATE projects SET auto_on = 1 WHERE id = 'api'", []).map_err(sql)?;
        pick.record(tx, NOW + 1)?;
        assert_eq!(auto::started_in_day(tx, "api", NOW)?, 1);
        assert!(!pick.admits(tx, family, NOW)?, "another press cannot admit the same prerequisite");
        auto::not_started(tx, &fix.key, None)?;
        link(tx, HUMAN, &fix.key, &Link { list: "blocked_by", task: &unrelated.id, reason: None, remove: false }, NOW)?;
        assert!(!pick.admits(tx, family, NOW)?, "the prerequisite acquired a blocker");
        assert!(auto::candidates(tx, "api", &setting(tx), NOW, Some(&fix.id))?.is_empty());
        link(tx, HUMAN, &fix.key, &Link { list: "blocked_by", task: &unrelated.id, reason: None, remove: true }, NOW)?;
        waits::add(tx, &unrelated, "b", "api", &serde_json::json!({"also": [fix.id]}), NOW)?;
        assert!(!pick.admits(tx, family, NOW)?, "another queued press carries the prerequisite");
        waits::remove(tx, &unrelated.key)?;
        ops::move_to(tx, HUMAN, &unrelated.id, "DONE", NOW)?;
        link(tx, HUMAN, &fix.key, &Link { list: "blocked_by", task: &unrelated.id, reason: None, remove: false }, NOW)?;
        ops::archive(tx, HUMAN, &unrelated.id, true, NOW)?;
        assert!(pick.admits(tx, family, NOW)?, "archiving completed work leaves its dependents eligible");
        Ok(())
    }).unwrap();
}
