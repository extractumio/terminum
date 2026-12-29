// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! AC-240: every question the Supervisor has for its owner, made by its own code, held to one set of rules.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::{Act, Done, Entry, Kind, page, plain};
use crate::supervisor::{DAY, Rule, WEEK, breakers::{self, Wanted}, communications_tests::{choice, confirmed, seed}, config_tests::{engine, filed, fixture, tune, with_failures},
    decisions, engine_tests::{Fixture, NOW, OTHER, PROJECT}, holds, register, settings, signals};
use crate::tasks::ops::{self, sql};

pub(super) fn entries(f: &Fixture) -> Vec<Entry> {
    f.store.with(|tx| Ok(page(tx, PROJECT, None, NOW)?.entries)).unwrap()
}

/// A press as the page sends it, with what it said the key does.
pub(in crate::supervisor) fn press(tx: &rusqlite::Transaction, project: &str, id: i64, key: &str, at: i64) -> Result<Option<Done>, String> {
    let next = page(tx, PROJECT, None, at)?.entries.into_iter().find(|e| e.id == id)
        .and_then(|e| e.card.keys.into_iter().find(|k| k.id == key)).map(|k| k.next).unwrap_or_default();
    super::press(tx, project, id, key, &next, at)
}

pub(super) fn count(f: &Fixture, query: &str) -> i64 {
    f.store.with(|tx| tx.query_row(query, [], |r| r.get(0)).map_err(sql)).unwrap()
}

/// A round `run` on signal `key` whose finding was accepted.
pub(super) fn round(f: &Fixture, key: &str, run: &str) {
    f.run("work", run, "agent", NOW);
    f.write("INSERT INTO supervisor_rounds (id, run, project, generation, fingerprint, signal_revision, case_file, deadline, finding, ended_at)
        VALUES (?1, ?1, ?2, 1, ?3, 1, '{}', ?4, '{}', ?4)", (run, PROJECT, key, NOW + 600));
}

/// What a newcomer meets in one entry, held to AC-240: what happened, what was decided and what that means, and keys
/// that each say what they do next, in words alone.
pub(super) fn held(entry: &Entry) {
    let card = &entry.card;
    let mut words = vec![&card.title, &card.happened, &card.decided];
    for key in &card.keys { words.extend([&key.label, &key.next]); }
    words.extend(entry.chosen.iter().chain(&entry.came).chain(&entry.gone));
    let whole = words.iter().map(|w| w.as_str()).collect::<Vec<_>>().join("\n");
    for text in words {
        assert!(!text.trim().is_empty(), "{whole}");
        assert_eq!(plain::check_markdown(text), Ok(()), "{text}\n\n{whole}");
    }
    assert!(card.title.chars().count() <= 200 && !card.title.contains("Supervisor"), "a title says what it is about: {}", card.title);
    assert!(card.happened.ends_with(['.', ')', '”', '?']) || card.happened.contains("\n- "), "{whole}");
    assert!(card.decided.ends_with(['.', '”']), "{whole}");
    if entry.chosen.is_none() && entry.gone.is_none() {
        assert!(!card.keys.is_empty(), "no key: {whole}");
        assert!(card.keys.iter().all(|key| key.next.ends_with('.')), "a key says what happens next: {whole}");
    }
    println!("{}\n\n  {}\n\n  {}\n{}\n", card.title, card.happened, card.decided,
        card.keys.iter().map(|k| format!("  [{}{}] {}", k.label, if k.recommended { ", recommended" } else { "" }, k.next)).collect::<Vec<_>>().join("\n"));
}

/// Each `Kind`, made by the code that makes it. A new kind has no case here and does not compile.
fn make(f: &Fixture, kind: Kind) {
    match kind {
        Kind::Change => f.store.with(|tx| {
            // an open breaker makes every change of its check the owner's
            for (id, rule) in [(800, Rule::FailedRepeat), (801, Rule::PriorityChurn)] {
                tx.execute("INSERT INTO supervisor_actions (id, project, detector, response, kind, source, fingerprint, target, at)
                    VALUES (?1, ?2, ?3, 'R5', 'alert', ?3, '', '', ?4)", (id, PROJECT, rule.id(), NOW)).map_err(sql)?;
                tx.execute("INSERT INTO supervisor_breakers (project, detector, response, opened_at, opened_by, config) VALUES (?1, ?2, 'R5', ?3, ?4, 'null')",
                    (PROJECT, rule.id(), NOW, id)).map_err(sql)?;
            }
            let changes = [tune(2.5), json!({"detector":"owner.priority_churn","action":{"operation":"enable"}}), json!({"detector":"flow.failed_repeat","action":{"operation":"tune","window_days":14}}),
                json!({"detector":"flow.failed_repeat","action":{"operation":"remove"}}),
                json!({"detector":"flow.failed_repeat","action":{"operation":"mute","mode":"off","reason":"The nightly checks repeat it","until":NOW + 20 * DAY}}),
                json!({"detector":"flow.failed_repeat","action":{"operation":"mute","mode":"digest","reason":"See flow.failed_repeat","until":NOW + 30 * DAY}}),
                json!({"detector":"flow.failed_repeat","action":{"operation":"mute","mode":"shadow","reason":"Quiet","until":NOW + 40 * DAY}}),
                json!({"detector":"owner.priority_churn","action":{"operation":"owner_review","target":"charter"}}),
                json!({"detector":"flow.failed_repeat","action":{"operation":"owner_review","target":"page"}}),
                json!({"detector":"arch.surface_touched","action":{"operation":"owner_review","target":"surface_map"}}),
                engine("query"), engine("tool"), engine("probe_kind"), engine("recorded_field")];
            for (n, change) in changes.iter().enumerate() {
                let done = serde_json::to_value(filed(tx, &format!("round-{n}"), change, NOW)?).unwrap();
                assert!(done["decided"].as_str().is_some_and(|words| words.starts_with("Not made")) && done["task"].is_null(), "{change}: {done}");
            }
            Ok(())
        }).unwrap(),
        Kind::Paused => {
            f.write("INSERT INTO supervisor_actions (id, project, detector, response, kind, source, fingerprint, target, at)
                VALUES (900, ?1, 'drift.diff_outlier', 'R4', 'alert', 'fixture', '', '', ?2)", (PROJECT, NOW));
            f.write("INSERT INTO supervisor_breakers (project, detector, response, opened_at, opened_by, config)
                VALUES (?1, 'drift.diff_outlier', 'R4', ?2, 900, 'null')", (PROJECT, NOW));
            f.store.with(|tx| {
                let s = signals::get(tx, PROJECT, "high")?;
                for (n, wanted) in Wanted::ALL.into_iter().enumerate() {
                    let reason = if n == 0 { "It repeats the same failing step" } else { "Signal 0123456789abcdef0123" };
                    let target = if matches!(wanted, Wanted::Hold(holds::Kind::PauseDispatch | holds::Kind::PauseIntegration) | Wanted::Alert) { "" } else { "work" };
                    for _ in 0..2 { assert!(breakers::divert_rule(tx, &s, "R4", wanted, target, reason, NOW)?, "{wanted:?}"); }
                }
                assert!(!breakers::divert_rule(tx, &s, "R5", Wanted::Alert, "", "", NOW)?, "another rule keeps its authority");
                tx.execute("INSERT INTO supervisor_outcomes VALUES (900, 0, ?1, 'wrong', 'The owner marked this alert wrong.')", [NOW]).map_err(sql)?;
                breakers::divert_rule(tx, &s, "R4", Wanted::Run, "gone", "", NOW)
            }).unwrap();
        }
        Kind::Charter => f.store.with(|tx| {
            let saved = settings::read(tx, PROJECT)?;
            let pack = serde_json::from_value(json!({"charter":{"priority_review_at":NOW - DAY,"allocation_review_at":NOW - WEEK}})).unwrap();
            settings::write(tx, PROJECT, saved.revision, pack, false)?;
            decisions::charter_due(tx, PROJECT, NOW)
        }).unwrap(),
        Kind::Drift => {
            for (key, session, metric, value) in [("s1", "claude/s1", "repeated_tools", 9.0), ("s2", "codex/s2", "subagent_starts", 6.0)] {
                f.write("INSERT INTO supervisor_signals (fingerprint, project, detector, subject_kind, subject_id, metric,
                    evidence, measure, scores, first_seen, last_seen, count, state) VALUES (?1, ?2, 'drift.loop', 'session', ?3, ?4, '[]', ?5,
                    '{\"impact\":0,\"blast\":0,\"reversibility\":0,\"confidence\":1.0}', ?6, ?6, 1, 'raised')",
                    (key, PROJECT, session, metric, json!({"value":value,"threshold":2,"baseline":1,"window_start":NOW-DAY,"window_end":NOW}).to_string(), NOW));
            }
            f.store.with(|tx| decisions::drift(tx, PROJECT, NOW)).unwrap();
        }
        Kind::Choice => {
            round(f, "high", "round-high");
            let first = f.event("work", NOW - DAY, "human", "comment", "Which port should the test use?", Some(json!({"questions":true})));
            f.event("work", NOW - DAY, "human", "comment", "Which port should the test use?", Some(json!({"questions":true})));
            f.write("UPDATE supervisor_signals SET evidence = ?1 WHERE fingerprint = 'high'", [json!([{"table":"events","id":first}]).to_string()]);
            f.store.with(|tx| {
                let problem = confirmed(tx, "high", NOW)?;
                for kind in ["fix_options", "standing_rule", "budget", "design_signoff", "hold", "open_breaker", "routine"] {
                    let recurring = (kind == "standing_rule").then_some(first.as_str());
                    decisions::propose(tx, PROJECT, Some("round-high"), choice(problem, kind, recurring), NOW)?;
                }
                decisions::advance(tx, PROJECT, NOW)
            }).unwrap();
        }
    }
}

#[test]
fn ac240_every_question_is_decided_in_plain_words_and_keys_with_nothing_waiting() {
    let f = with_failures("taken-contract", 2);
    f.task("work", Some("Bug"), "P2", "IN PROGRESS", NOW - WEEK);
    f.write("UPDATE tasks SET slug = 'TERM-' || number", []);
    seed(&f, "high", "work", 3, "raised", NOW);
    let tasks = count(&f, "SELECT count(*) FROM tasks");
    for kind in Kind::ALL {
        let before: BTreeSet<i64> = entries(&f).iter().map(|e| e.id).collect();
        make(&f, kind);
        let made = entries(&f).into_iter().filter(|e| !before.contains(&e.id)).collect::<Vec<_>>();
        assert!(!made.is_empty(), "{kind:?} is listed");
        made.iter().for_each(held);
    }
    assert_eq!(count(&f, "SELECT count(*) FROM tasks"), tasks, "no task is made");
    assert_eq!(count(&f, "SELECT count(*) FROM tasks WHERE status = 'WAIT FOR HUMAN'"), 0, "nothing waits");
    assert_eq!(count(&f, "SELECT count(*) FROM supervisor_actions WHERE kind = 'card'"), 0, "and no question is judged");
}

/// The Supervisor's code asks on the board in two places alone: a stuck task handed over, a design's sign-off. A third
/// would be a card that waits for the owner: it is a decision taken (`Kind`) instead.
#[test]
fn ac240_only_a_handed_over_task_and_a_sign_off_ask_on_the_board() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/supervisor");
    let (mut folders, mut asks, mut read) = (vec![folder.clone()], BTreeSet::new(), 0);
    while let Some(at) = folders.pop() {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(&folder).unwrap().to_string_lossy().into_owned();
            if path.is_dir() { folders.push(path); continue; }
            if !name.ends_with(".rs") || name.ends_with("tests.rs") { continue; }
            read += 1;
            let text = std::fs::read_to_string(&path).unwrap();
            if ["wait_for_owner(", "wait_in(", "comments::questions(", "record_question("].iter().any(|call| text.contains(call)) { asks.insert(name); }
        }
    }
    assert!(read > 50, "{read} files read");
    assert_eq!(asks.into_iter().collect::<Vec<_>>(), ["design_gates.rs", "round_tools.rs"]);
}

#[test]
fn ac240_a_press_makes_the_change_once_and_another_key_is_refused() {
    let f = with_failures("taken-press", 2);
    f.store.with(|tx| {
        filed(tx, "round-1", &tune(2.5), NOW)?;
        let again = serde_json::to_value(filed(tx, "round-2", &tune(2.5), NOW + 1)?).unwrap();
        assert!(again["decided"].is_string(), "{again}");
        let listed = page(tx, PROJECT, None, NOW)?.entries;
        let [entry] = listed.as_slice() else { panic!("listed once, whichever round proposes it: {listed:?}") };
        assert_eq!(entry.card.title, format!("A check keeps its settings: {}", Rule::FailedRepeat.watches()));
        let key = &entry.card.keys[0];
        assert_eq!((key.label.as_str(), &key.act), ("Make this change", &Act::Press));
        assert!(press(tx, OTHER, entry.id, &key.id, NOW + 2).unwrap_err().contains("no longer listed"), "another project's");
        assert!(press(tx, PROJECT, entry.id, "found", NOW + 2).unwrap_err().contains("no such key"), "a link is no press");
        assert!(press(tx, PROJECT, entry.id, &key.id, NOW + 2)?.is_some());
        assert!(press(tx, PROJECT, entry.id, &key.id, NOW + 3)?.is_none(), "the same press again does nothing");
        let limit = settings::read(tx, PROJECT)?.settings.detector(Rule::FailedRepeat).threshold;
        assert_eq!(limit, crate::supervisor::Threshold::Absolute(2.5));
        let entry = page(tx, PROJECT, None, NOW)?.entries.remove(0);
        assert_eq!((entry.chosen.as_deref(), entry.chosen_at), (Some("Make this change"), Some(NOW + 2)));
        assert!(entry.card.keys.is_empty() && entry.came.as_deref().is_some_and(|words| words.starts_with("The change is made.")));
        held(&entry);
        let actions = crate::supervisor::people::owner_actions(tx, PROJECT, NOW, NOW + DAY)?;
        assert_eq!(actions.iter().filter(|(_, evidence, _)| *evidence == crate::supervisor::Evidence::SupervisorTaken(entry.id)).count(), 1);
        Ok(())
    }).unwrap();
}

#[test]
fn ac240_a_key_whose_ground_moved_is_gone_and_its_press_refused() {
    let f = with_failures("taken-moved", 2);
    let gone = |f: &Fixture, at: i64, why: &str| f.store.with(|tx| {
        let entry = page(tx, PROJECT, None, at)?.entries.remove(0);
        assert!(entry.gone.as_deref().is_some_and(|words| words.contains(why)), "{why}: {:?}", entry.gone);
        assert!(entry.card.keys.iter().all(|key| key.act != Act::Press));
        held(&entry);
        let before = settings::revision(tx, PROJECT)?;
        assert!(press(tx, PROJECT, entry.id, "do", at).unwrap_err().contains(why));
        assert_eq!(settings::revision(tx, PROJECT)?, before, "nothing changes");
        Ok(())
    }).unwrap();
    f.store.with(|tx| filed(tx, "round-1", &json!({"detector":"flow.failed_repeat","action":{"operation":"mute","mode":"off",
        "reason":"Quiet for the move","until":NOW + 20 * DAY}}), NOW).map(drop)).unwrap();
    gone(&f, NOW + 21 * DAY, "the time it was to be quiet has passed".replacen('t', "T", 1).as_str());
    f.store.with(|tx| {
        filed(tx, "round-2", &tune(2.5), NOW + 1)?;
        let mut saved = settings::read(tx, PROJECT)?;
        saved.settings.round_minutes = settings::RoundMinutes(45);
        settings::write_at(tx, PROJECT, saved.revision, saved.settings, NOW + 2).map(drop)
    }).unwrap();
    gone(&f, NOW + 3, "settings changed since");
    f.store.with(|tx| {
        let listed = page(tx, PROJECT, None, NOW + 3)?.entries.len();
        filed(tx, "round-3", &tune(2.5), NOW + 4)?;
        assert_eq!(page(tx, PROJECT, None, NOW + 4)?.entries.len(), listed, "tried on the new settings, it replaces the old entry");
        Ok(())
    }).unwrap();
    f.write("UPDATE project_supervisor SET enabled = 0 WHERE project = ?1", [PROJECT]);
    gone(&f, NOW + 5, "switched off since");
}

#[test]
fn ac240_ac253_an_engine_request_becomes_a_task_by_its_key_or_goes_to_the_project_chosen_since() {
    let f = fixture("taken-engine");
    f.store.with(|tx| {
        filed(tx, "round-1", &engine("query"), NOW)?;
        filed(tx, "round-2", &engine("tool"), NOW)?;
        let mut reworded = engine("tool");
        reworded["action"]["what"] = json!("The same in other words");
        filed(tx, "round-2", &reworded, NOW)?;
        let listed = page(tx, PROJECT, None, NOW)?.entries;
        assert_eq!(listed.len(), 2, "one request per check and kind, in whatever words");
        assert!(listed[1].card.happened.contains("“How long each review took”"), "{}", listed[1].card.happened);
        let done = press(tx, PROJECT, listed[1].id, "do", NOW + 1)?.unwrap();
        let task = done.task.unwrap();
        assert_eq!((task.project.as_str(), task.status.as_str()), (PROJECT, "TODO"));
        assert!(!crate::supervisor::task_policy::check_marked(tx, &task, true)?, "nothing starts it by itself");
        assert!(done.came.contains(&task.id), "{}", done.came);
        let again = serde_json::to_value(filed(tx, "round-3", &engine("query"), NOW + 2)?).unwrap();
        assert_eq!(again["task"], json!(task.id), "an open task is not asked for twice");
        let mut saved = settings::read(tx, PROJECT)?;
        saved.settings.engine_board = Some(OTHER.into());
        settings::write_at(tx, PROJECT, saved.revision, saved.settings, NOW + 3)?;
        let sent = serde_json::to_value(filed(tx, "round-4", &engine("tool"), NOW + 4)?).unwrap();
        assert_eq!(ops::get(tx, sent["task"].as_str().unwrap())?.project, OTHER, "with a project chosen it goes there");
        assert_eq!(page(tx, PROJECT, None, NOW + 4)?.entries.len(), 1, "and is no longer listed");
        Ok(())
    }).unwrap();
}

/// A fixture with one choice listed on a confirmed problem, and that problem.
pub(super) fn choosing(name: &str) -> (Fixture, i64) {
    let f = with_failures(name, 2);
    f.task("work", Some("Bug"), "P2", "IN PROGRESS", NOW - WEEK);
    f.write("UPDATE tasks SET slug = 'TERM-' || number", []);
    seed(&f, "high", "work", 2, "raised", NOW);
    round(&f, "high", "round-high");
    let problem = f.store.with(|tx| {
        let problem = confirmed(tx, "high", NOW)?;
        decisions::propose(tx, PROJECT, Some("round-high"), choice(problem, "fix_options", None), NOW)?;
        decisions::advance(tx, PROJECT, NOW)?;
        Ok(problem)
    }).unwrap();
    (f, problem)
}

#[test]
fn ac240_a_choice_that_leaves_work_goes_to_the_fix_task_as_the_owners_word() {
    let (f, problem) = choosing("taken-work");
    let said = |tx: &rusqlite::Transaction, key: &str| ops::rows(tx, "SELECT author || ': ' || text FROM events WHERE task = ?1 AND kind = 'comment'", [key], |r| r.get::<_, String>(0));
    f.store.with(|tx| {
        let entry = page(tx, PROJECT, None, NOW)?.entries.remove(0);
        assert!(entry.card.keys[0].recommended && entry.card.keys[0].next.starts_with("A task to do it goes to TODO."), "{:?}", entry.card.keys);
        let done = press(tx, PROJECT, entry.id, "first", NOW + 1)?.unwrap();
        let fix = done.task.unwrap();
        assert_eq!((fix.status.as_str(), register::get(tx, PROJECT, problem, NOW)?.tasks), ("TODO", vec![fix.id.clone()]), "a new fix task of the problem");
        assert!(said(tx, &fix.key)?.contains(&"human: My choice, made on the Supervisor screen: First fix".to_string()), "carried by its next start");
        assert!(done.comment.is_some(), "and told to its session");
        assert!(!crate::supervisor::task_policy::check_marked(tx, &fix, true)?, "nothing starts it by itself");
        assert!(press(tx, PROJECT, entry.id, "second", NOW + 2).unwrap_err().contains("You already chose “First fix” here."));
        assert!(press(tx, PROJECT, entry.id, "first", NOW + 2)?.is_none());

        // a new choice on the problem finds that task
        tx.execute("UPDATE supervisor_signals SET evidence = '[{\"table\":\"tasks\",\"id\":\"work\"}]' WHERE fingerprint = 'high'", []).map_err(sql)?;
        decisions::propose(tx, PROJECT, Some("round-high"), choice(problem, "fix_options", None), NOW + 3)?;
        decisions::advance(tx, PROJECT, NOW + 3)?;
        let listed = page(tx, PROJECT, None, NOW + 3)?.entries;
        assert_eq!(listed.len(), 2, "one the owner chose on stays");
        assert!(listed[0].card.keys[0].next.contains(&fix.id) && listed[0].card.decided.contains(&fix.id), "{:?}", listed[0].card);
        // its words follow the task: once that is DONE, the key makes another
        tx.execute("UPDATE tasks SET status = 'DONE' WHERE id = ?1", [&fix.key]).map_err(sql)?;
        let next = |tx: &rusqlite::Transaction| Ok::<_, String>(page(tx, PROJECT, None, NOW + 3)?.entries.remove(0).card.keys.remove(0).next);
        assert!(next(tx)?.starts_with("A task to do it goes to TODO."));
        tx.execute("UPDATE tasks SET status = 'IN PROGRESS' WHERE id = ?1", [&fix.key]).map_err(sql)?;
        assert!(next(tx)?.contains(&fix.id));
        let done = press(tx, PROJECT, listed[0].id, "first", NOW + 4)?.unwrap();
        assert_eq!(done.task.unwrap().id, fix.id);
        Ok(())
    }).unwrap();
    entries(&f).iter().for_each(held);
}

#[test]
fn ac240_a_choice_that_leaves_no_work_is_kept_with_its_problem() {
    let (f, problem) = choosing("taken-no-work");
    let tasks = count(&f, "SELECT count(*) FROM tasks");
    f.store.with(|tx| {
        let entry = page(tx, PROJECT, None, NOW)?.entries.remove(0);
        assert!(entry.card.keys[1].next.contains("nothing to do"), "{:?}", entry.card.keys);
        let done = press(tx, PROJECT, entry.id, "second", NOW + 1)?.unwrap();
        assert!(done.task.is_none() && done.comment.is_none());
        let kept: Vec<String> = ops::rows(tx, "SELECT detail FROM supervisor_problem_events WHERE problem = ?1", [problem], |r| r.get(0))?;
        assert!(kept.contains(&"The owner chose: Second fix".to_string()), "{kept:?}");
        Ok(())
    }).unwrap();
    assert_eq!(count(&f, "SELECT count(*) FROM tasks"), tasks);
}

#[test]
fn ac240_a_newer_choice_takes_the_keys_of_an_open_one_and_a_closed_problem_takes_all() {
    let (f, problem) = choosing("taken-newer");
    f.store.with(|tx| {
        let old = page(tx, PROJECT, None, NOW)?.entries.remove(0);
        tx.execute("UPDATE supervisor_signals SET evidence = '[{\"table\":\"tasks\",\"id\":\"work\"}]' WHERE fingerprint = 'high'", []).map_err(sql)?;
        decisions::propose(tx, PROJECT, Some("round-high"), choice(problem, "fix_options", None), NOW + 1)?;
        decisions::advance(tx, PROJECT, NOW + 1)?;
        let listed = page(tx, PROJECT, None, NOW + 1)?.entries;
        assert_eq!((listed.len(), listed[0].gone.as_deref(), listed[1].id), (2, None, old.id));
        assert_eq!(listed[1].gone.as_deref(), Some("A newer choice on the same problem replaced it."), "what it asked is not lost");
        held(&listed[1]);
        assert!(press(tx, PROJECT, old.id, "first", NOW + 2).unwrap_err().contains("A newer choice"));
        tx.execute("UPDATE supervisor_problems SET state = 'accepted' WHERE id = ?1", [problem]).map_err(sql)?;
        let entry = page(tx, PROJECT, None, NOW + 2)?.entries.remove(0);
        assert_eq!(entry.gone.as_deref(), Some("The problem it was about is closed."));
        assert!(press(tx, PROJECT, entry.id, "first", NOW + 2).unwrap_err().contains("is closed"));
        Ok(())
    }).unwrap();
}

#[test]
fn ac240_a_rounds_words_only_terminum_reads_are_refused_and_nothing_is_recorded() {
    let (f, problem) = choosing("taken-refused");
    let before = count(&f, "SELECT count(*) FROM supervisor_decisions");
    f.store.with(|tx| {
        for (field, words, named) in [("why", "Detector flow.failed_repeat fires", "flow.failed_repeat"), ("waiting", "{\"cost\":2}", "JSON"),
            ("recommend_why", "Since 1793269275", "the Unix time 1793269275"), ("label", "Act on 0123456789abcdef0123", "the hash 01234567")]
        {
            let mut asked: Value = json!({"problem":problem,"kind":"budget","why":"It is yours.","recommend_why":"It is safe.","waiting":"A week.","recommended":"a","options":[{"id":"a","label":"Wait","work":false},{"id":"b","label":"Act","work":true}]});
            if field == "label" { asked["options"][1]["label"] = json!(words); } else { asked[field] = json!(words); }
            let refused = decisions::propose(tx, PROJECT, Some("round-high"), serde_json::from_value(asked).unwrap(), NOW).unwrap_err();
            assert!(refused.contains("A newcomer reads this once") && refused.contains(named), "{refused}");
        }
        Ok(())
    }).unwrap();
    assert_eq!(count(&f, "SELECT count(*) FROM supervisor_decisions"), before);
}

#[test]
fn ac240_the_list_pages_by_fifty_newest_first() {
    let f = fixture("taken-pages");
    f.store.with(|tx| {
        for n in 0..120 { super::put(tx, PROJECT, Kind::Charter, &format!("priorities:{n}"), &super::words::charter(PROJECT, "priorities", NOW), NOW + n)?; }
        let first = page(tx, PROJECT, None, NOW)?;
        assert_eq!((first.entries.len(), first.entries[0].at), (50, NOW + 119));
        let second = page(tx, PROJECT, first.next, NOW)?;
        assert_eq!((second.entries.len(), second.entries[0].at), (50, NOW + 69));
        let last = page(tx, PROJECT, second.next, NOW)?;
        assert_eq!((last.entries.len(), last.next), (20, None));
        assert!(page(tx, OTHER, None, NOW)?.entries.is_empty());
        Ok(())
    }).unwrap();
}

#[test]
fn ac240_ac247_a_check_restored_since_loses_the_key_that_leads_to_it() {
    let f = with_failures("taken-restored", 2);
    f.task("work", Some("Bug"), "P2", "IN PROGRESS", NOW - WEEK);
    f.write("UPDATE tasks SET slug = 'TERM-' || number", []);
    seed(&f, "high", "work", 3, "raised", NOW);
    make(&f, Kind::Paused);
    let keys = |f: &Fixture| entries(f)[0].card.keys.iter().map(|key| key.id.clone()).collect::<Vec<_>>();
    assert_eq!(keys(&f), ["open", "breaker"]);
    f.write("UPDATE supervisor_breakers SET closed_at = ?1", [NOW]);
    assert_eq!(keys(&f), ["open"]);
    assert_eq!(entries(&f)[0].gone.as_deref(), Some("The check acts by itself again."));
}

#[tokio::test]
async fn ac240_the_owner_reads_on_and_presses_through_the_signed_in_routes() {
    use axum::{Json, extract::{Path, Query, State}, http::StatusCode, response::Response};
    use super::api::{Before, Press};
    let (root, app) = crate::testutil::app_with_tasks("taken-routes");
    let f = Fixture::in_path(root.join("state").join("kanban.sqlite"));
    f.write("INSERT INTO project_supervisor (project, enabled, generation, enabled_at) VALUES (?1, 1, 1, ?2)", (PROJECT, NOW - 20 * WEEK));
    f.store.with(|tx| { filed(tx, "round-1", &engine("query"), NOW)?; filed(tx, "round-2", &engine("tool"), NOW + 1) }).unwrap();
    let [newer, older] = [0, 1].map(|n| entries(&f)[n].id);
    let read = |answer: Response| async move {
        let status = answer.status();
        (status, serde_json::from_slice::<Value>(&axum::body::to_bytes(answer.into_body(), 1 << 20).await.unwrap()).unwrap())
    };
    let more = |project: &str| super::api::more(State(app.clone()), Path(project.into()), Query(Before { before: newer }));
    let next = entries(&f)[1].card.keys[0].next.clone();
    let press = |id: i64, key: &str| super::api::press(State(app.clone()), Path((PROJECT.into(), id)), Json(Press { key: key.into(), next: next.clone() }));
    let (status, page) = read(more(PROJECT).await).await;
    assert_eq!((status, page["entries"][0]["id"].as_i64(), &page["entries"][1], &page["next"]), (StatusCode::OK, Some(older), &Value::Null, &Value::Null), "{page}");
    assert_eq!(page["entries"][0]["keys"][0], json!({"id": "do", "label": "Make it a task", "act": "press",
        "next": "A task to build it goes to TODO in this project. You or the project's manager starts it; nothing starts it by itself."}));
    assert_eq!(read(more("nowhere").await).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(read(press(older, "open").await).await.0, StatusCode::BAD_REQUEST, "a link is no press");
    assert_eq!(count(&f, "SELECT count(*) FROM tasks"), 0);
    for _ in 0..2 { assert_eq!(read(press(older, "do").await).await, (StatusCode::OK, json!({"ok": true}))); }
    assert_eq!(count(&f, "SELECT count(*) FROM tasks WHERE status = 'TODO'"), 1, "one task, however often it is pressed");
    assert_eq!(count(&f, "SELECT count(*) FROM runs"), 0, "and no agent starts");
}
