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

/// 137 kB of every task's fields was over a client's limit (AC-115): a page is short rows, and says what it is a part of.
#[test]
fn ac115_a_list_is_pages_of_short_rows_found_by_words() {
    let (s, dir) = fresh("tt-pages");
    let w = who(Some("api"));
    for n in 0..120 {
        let title = format!("Bug: the list loses its scroll on refresh, case {n} of a long title that an agent reads to tell tasks apart");
        s.with(|tx| ops::create(tx, HUMAN, NewTask { title, project: Some("api".into()), text: "the tree flickers".into(), ..Default::default() }, 1)).unwrap();
    }
    let page = |args: Value| call(&s, &dir, &w, "list_tasks", args).unwrap();
    let said = page(json!({}));
    assert_eq!(listed(&s, &dir, &w, json!({})).len(), 50, "the default page");
    assert!(said.ends_with("Tasks 1–50 of 120: page \"2\" for the next, or narrow them by query, status, severity or hours. execute_tool(\"get_task\", {id}) reads one."), "{said}");
    let rows: Value = serde_json::from_str(said.lines().nth(1).unwrap()).unwrap();
    let keys: Vec<&str> = rows[0].as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(keys, ["id", "owner", "severity", "status", "title", "updated_at"], "what tells it from the others; get_task has the rest");
    assert!(page(json!({"limit": "100"})).len() < 30_000, "the largest page fits a client's limit");
    let (second, third) = (listed(&s, &dir, &w, json!({"page": "2"})), page(json!({"page": "3"})));
    let first = listed(&s, &dir, &w, json!({}));
    assert!(second.len() == 50 && !second.iter().any(|id| first.contains(id)), "the next ones: {second:?} after {first:?}");
    assert!(third.ends_with("Tasks 101–120 of 120: narrow them by query, status, severity or hours. execute_tool(\"get_task\", {id}) reads one."), "{third}");
    assert!(page(json!({"page": "4"})).ends_with("\n[]\nNo page 4: 120 tasks in pages of 50."));
    for (bad, why) in [(json!({"limit": "101"}), "limit: a whole number from 1 to 100"), (json!({"limit": "0"}), "limit: a whole number from 1 to 100"), (json!({"page": "0"}), "page: a whole number from 1 to 1000000")] {
        assert_eq!(call(&s, &dir, &w, "list_tasks", bad).unwrap_err(), why);
    }
    // each word found on its own, in the title, the text or the ID; a parent and a session only where there are
    let odd = s.with(|tx| ops::create(tx, HUMAN, NewTask { title: "Debt: budget of the nightly run".into(), text: "over its limit".into(),
        project: Some("api".into()), session: Some(OTHER.into()), ..Default::default() }, 1)).unwrap().id;
    assert_eq!(listed(&s, &dir, &w, json!({"query": "nightly  over"})), std::slice::from_ref(&odd), "words of the title and the text, in any order");
    assert_eq!(listed(&s, &dir, &w, json!({"query": odd})), std::slice::from_ref(&odd), "by its ID");
    assert!(listed(&s, &dir, &w, json!({"query": "nightly absent"})).is_empty(), "every word must be found");
    assert_eq!(listed(&s, &dir, &w, json!({"query": "flickers", "limit": "3"})).len(), 3);
    let found = page(json!({"query": "nightly"}));
    assert!(found.contains("\"session\":") && found.lines().count() == 2, "all of them: nothing said under: {found}");
}
