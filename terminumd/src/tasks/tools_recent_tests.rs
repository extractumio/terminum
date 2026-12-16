// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! list_tasks by the hours since a task was made or changed (AC-115).

use super::*;

/// The IDs list_tasks answers for `args`, in its order.
fn listed(s: &Store, dir: &Path, w: &Who, args: Value) -> Vec<String> {
    let said = call(s, dir, w, "list_tasks", args).unwrap();
    let rows: Value = serde_json::from_str(said.lines().nth(1).unwrap()).unwrap();
    rows.as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().to_string()).collect()
}

#[test]
fn ac115_the_tasks_made_or_changed_in_the_last_hours_newest_first() {
    let (s, dir) = fresh("tt-recent");
    let w = who(Some("api"));
    let (finished, new, old) = (task(&s, "api", None), task(&s, "api", None), task(&s, "api", None));
    let now = ops::now();
    const HOUR: i64 = 3600;
    s.with(|tx| {
        for (id, made, changed, status) in [(&finished, 48, 1, "DONE"), (&new, 2, 2, "TODO"), (&old, 400, 170, "TODO")] {
            tx.execute("UPDATE tasks SET created_at = ?1, updated_at = ?2, status = ?3 WHERE slug = ?4", (now - made * HOUR, now - changed * HOUR, status, id)).map_err(ops::sql)?;
        }
        Ok(())
    }).unwrap();
    assert_eq!(listed(&s, &dir, &w, json!({"hours": "24"})), [finished.as_str(), new.as_str()], "the one changed last first");
    assert_eq!(listed(&s, &dir, &w, json!({"hours": "24", "hours_of": "created"})), [new.as_str()]);
    assert_eq!(listed(&s, &dir, &w, json!({"hours": "72", "hours_of": "created"})), [new.as_str(), finished.as_str()], "the newest made first");
    assert_eq!(listed(&s, &dir, &w, json!({"status": "DONE", "hours": "24", "hours_of": "updated"})), [finished.as_str()], "a day's finished tasks");
    assert_eq!(listed(&s, &dir, &w, json!({})).len(), 3, "no hours: every task, as before");
    // another project's stays out, whatever its time
    let theirs = task(&s, "web", None);
    assert!(!listed(&s, &dir, &w, json!({"hours": "24"})).contains(&theirs));
    for bad in ["0", "8761", "a day", "-1", "1.5"] {
        assert_eq!(call(&s, &dir, &w, "list_tasks", json!({"hours": bad})).unwrap_err(), "hours: a whole number from 1 to 8760");
    }

}
