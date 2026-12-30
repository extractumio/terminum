// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The owner's constitution as the store keeps it (terminum-boss.md AC-320); the tab: web/test/e2e_bossconstitution.mjs.

use super::super::tests::billing;
use super::*;
use crate::tasks::store::Store;

fn put(s: &Store, rev: i64, parts: &[(&str, &str)]) -> Result<(), String> {
    let parts = parts.iter().map(|(key, text)| (key.to_string(), text.to_string())).collect();
    s.with(|tx| save(tx, "b", Change { rev, parts }))
}

fn seen(s: &Store) -> Value {
    s.with(|tx| view(tx, "b")).unwrap()
}

fn part(s: &Store, key: &str) -> (String, bool) {
    let all = seen(s);
    let part = all["parts"].as_array().unwrap().iter().find(|p| p["key"] == key).unwrap();
    (part["text"].as_str().unwrap().into(), part["written"].as_bool().unwrap())
}

/// The project's charter, as its owner saved it or as a manager drafted it.
fn charter(s: &Store, drafted: bool, never: &str) {
    let pack = json!({"charter": {"mission": "Bills that are right.", "priorities": ["Refunds", "Speed"], "never": [never], "drafted_by_manager": drafted}});
    s.with(|tx| tx.execute("INSERT INTO supervisor_settings (project, revision, pack) VALUES ('b', 1, ?1) ON CONFLICT DO UPDATE SET pack = excluded.pack", [pack.to_string()]).map(drop).map_err(sql)).unwrap();
}

#[test]
fn ac320_five_parts_each_terminums_text_until_the_owner_writes_it() {
    let s = billing("laws");
    let all = seen(&s);
    let titles: Vec<&str> = all["parts"].as_array().unwrap().iter().map(|p| p["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Persona and tone", "Goals and nevers", "What stays the owner's", "Standing rules", "How the owner works"]);
    assert_eq!((all["rev"].as_i64(), all["most"].as_u64()), (Some(0), Some(6000)));
    assert!(all["words"].as_u64().unwrap() < 1500, "terminum's own text leaves the owner room: {}", all["words"]);
    put(&s, 0, &[("rules", "1. Ask me first.\n   Always.\n"), ("persona", "Kurz.")]).unwrap();
    assert_eq!(part(&s, "rules"), ("1. Ask me first.\n   Always.\n".into(), true), "as it was written, its spaces too");
    assert_eq!(part(&s, "works"), (texts::WORKS.into(), false));
    // one emptied goes back to terminum's text, the others stay
    put(&s, 1, &[("rules", " \n")]).unwrap();
    assert_eq!((part(&s, "rules"), part(&s, "persona")), ((texts::RULES.into(), false), ("Kurz.".into(), true)));
    let whole = s.with(|tx| whole(tx, "b")).unwrap();
    assert!(whole.starts_with("# Persona and tone\n\nKurz.\n\n# Goals and nevers\n\n") && whole.ends_with(&format!("# How the owner works\n\n{}", texts::WORKS)), "{whole}");
}

#[test]
fn ac320_the_default_rules_say_how_a_request_and_a_report_are_taken() {
    for words in ["Restate it in one line", "make its tasks and run them", "Object only where the work is costly to reverse or contradicts a priority: once", "with your evidence", "Then the owner decides",
        "about to give a go-ahead to land", "the session's plan or last words disagree", "counts tool errors", "did its checks run", "as your card of the session did", "a prompt of a human that the report does not speak of", "one search and one item",
        "the project's checks ran after the session's last change of a file and ended green", "If you find no such run, or only an older one, or two that disagree, give no go-ahead: ask the session to run them"] {
        assert!(texts::RULES.contains(words), "{words}");
    }
    for words in ["A release, a tag, a publication.", "A write to production.", "Reading a password, a key or another secret", "your own tools, limits, constitution or journal"] {
        assert!(texts::OWNERS.contains(words), "{words}");
    }
}

#[test]
fn ac320_the_goals_start_from_the_charter_the_owner_saved() {
    let s = billing("charter");
    assert_eq!(part(&s, "goals"), (texts::GOALS.into(), false));
    charter(&s, true, "Lose a refund");
    assert_eq!(part(&s, "goals").0, texts::GOALS, "a manager's draft is not the owner's");
    charter(&s, false, "Lose a refund");
    assert_eq!(part(&s, "goals"), ("Mission: Bills that are right.\n\nPriorities, the first before the next:\n1. Refunds\n2. Speed\n\nNever:\n- Lose a refund".into(), false));
    charter(&s, false, "Use API_TOKEN=hunter2 of staging");
    assert!(!part(&s, "goals").0.contains("hunter2"));
    put(&s, 0, &[("goals", "Mine.")]).unwrap();
    assert_eq!(part(&s, "goals"), ("Mine.".into(), true), "the owner's own words stand over the charter's");
}

#[test]
fn ac320_over_6000_words_nothing_is_kept_and_a_text_without_spaces_counts_too() {
    let s = billing("long");
    let room = 6000 - seen(&s)["words"].as_u64().unwrap() as usize + words(texts::WORKS);
    let text = |n: usize| "a ".repeat(n);
    let refused = put(&s, 0, &[("works", &text(room + 1))]).unwrap_err();
    assert_eq!(refused, "The constitution holds 6001 words: at most 6000 are kept.");
    assert_eq!(seen(&s)["rev"], 0, "nothing of it is kept");
    put(&s, 0, &[("works", &text(room))]).unwrap();
    assert_eq!(seen(&s)["words"], 6000);
    assert!(put(&s, 1, &[("works", &"語".repeat(80_000))]).unwrap_err().contains("at most 6000 are kept"));
}

#[test]
fn ac320_a_save_over_another_window_s_a_secret_and_a_part_that_is_none_are_refused() {
    let s = billing("refused");
    put(&s, 0, &[("works", "By night.")]).unwrap();
    assert!(put(&s, 0, &[("works", "By day.")]).unwrap_err().starts_with("The constitution was saved in another window meanwhile."));
    let e = put(&s, 1, &[("works", "By night.\nStaging: API_TOKEN=hunter2")]).unwrap_err();
    assert!(e.starts_with("How the owner works seems to hold a secret") && e.contains("API_TOKEN=[redacted]") && !e.contains("hunter2"), "{e}");
    assert!(put(&s, 1, &[("tools", "All of them")]).unwrap_err().contains("no part"));
    assert_eq!(part(&s, "works").0, "By night.");
    let none = |project: &'static str| s.with(|tx| save(tx, project, Change { rev: 0, parts: BTreeMap::new() }));
    assert!(none("default").is_err() && none("nowhere").is_err());
    // it goes with its project
    s.with(|tx| tx.execute_batch("DELETE FROM agents WHERE project = 'b'; DELETE FROM projects WHERE id = 'b';").map_err(sql)).unwrap();
    assert_eq!(s.with(|tx| tx.query_row("SELECT count(*) FROM boss_constitutions", [], |r| r.get::<_, i64>(0)).map_err(sql)).unwrap(), 0);
}
