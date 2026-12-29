// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
use super::*;
use crate::tasks::store::{Store, DEFAULT_PROJECT, HUMAN};

fn open(name: &str) -> Store {
    Store::open(crate::testutil::fresh_dir(name).join("kanban.sqlite"))
}

fn opus() -> Given {
    Given { project: DEFAULT_PROJECT.into(), name: "Opus reviewer".into(), kind: "claude".into(), command: "claude --model opus".into(), effort: String::new(), at_once: 1, week_limit: None, month_limit: None, host: None }
}

fn project(tx: &Transaction, id: &str) -> Result<(), String> {
    tx.execute("INSERT INTO projects (id, name, color, dir, place) VALUES (?1, 'api', 0, '/srv/api', 0)", [id]).map(|_| ()).map_err(sql)
}

#[test]
fn ac137_kept_listed_changed_and_deleted() {
    let path = crate::testutil::fresh_dir("agents-kept").join("kanban.sqlite");
    let s = Store::open(path.clone());
    let id = s.with(|tx| add(tx, &opus())).unwrap();
    drop(s);
    let s = Store::open(path);
    let listed = s.with(list).unwrap();
    assert_eq!(listed.len(), 1, "across a restart");
    assert_eq!((listed[0].id.as_str(), listed[0].command.as_str()), (id.as_str(), "claude --model opus"), "kept as written");
    let codex = Given { kind: "codex".into(), command: "codex --search".into(), ..opus() };
    s.with(|tx| change(tx, &id, &codex)).unwrap();
    let now = &s.with(list).unwrap()[0];
    assert_eq!((now.kind.as_str(), now.command.as_str()), ("codex", "codex --search"));
    s.with(|tx| remove(tx, &id)).unwrap();
    assert!(s.with(list).unwrap().is_empty());
    assert_eq!(s.with(|tx| remove(tx, &id)).unwrap_err(), "That agent is gone.");
    assert_eq!(s.with(|tx| change(tx, &id, &opus())).unwrap_err(), "That agent is gone.");
}

#[test]
fn ac137_refused_with_words() {
    let cases: Vec<(Given, &str)> = vec![
        (Given { name: "".into(), ..opus() }, "An agent needs a name."),
        (Given { at_once: 0, ..opus() }, "At once is 1 to 100."),
        (Given { at_once: 101, ..opus() }, "At once is 1 to 100."),
        (Given { week_limit: Some(0.0), ..opus() }, "A limit is a positive number of million tokens, or empty."),
        (Given { month_limit: Some(-1.0), ..opus() }, "A limit is a positive number of million tokens, or empty."),
        (Given { name: "n".repeat(41), ..opus() }, "An agent's name is 40 characters at most."),
        (Given { name: "a\tb".into(), ..opus() }, "An agent's name is one line, with no control or invisible characters."),
        (Given { kind: "gemini".into(), ..opus() }, "An agent is Claude Code or Codex."),
        (Given { command: "".into(), ..opus() }, "An agent needs a command."),
        (Given { command: "x".repeat(1001), ..opus() }, "An agent's command is 1000 characters at most."),
        (Given { command: "claude\nrm -rf x".into(), ..opus() }, "An agent's command is one line, with no control or invisible characters."),
        (Given { command: "claude\u{1b}[2J".into(), ..opus() }, "An agent's command is one line, with no control or invisible characters."),
        (Given { command: "claude \u{202e}xr- mr".into(), ..opus() }, "An agent's command is one line, with no control or invisible characters."),
        (Given { command: "claude\u{200b}".into(), ..opus() }, "An agent's command is one line, with no control or invisible characters."),
    ];
    for (given, words) in cases {
        assert_eq!(given.check().unwrap_err(), words);
    }
    assert!(opus().check().is_ok());
    let trimmed = Given::of(&json!({"name": "  ", "kind": "claude", "command": " claude "}));
    assert_eq!((trimmed.name.as_str(), trimmed.command.as_str()), ("", "claude"), "what a page sends is trimmed");
}

#[test]
fn ac137_the_store_down_is_said() {
    assert!(Store::absent().with(|tx| add(tx, &opus())).is_err());
}

#[test]
fn ac137_a_name_stands_once_in_the_pool() {
    let s = open("agents-name");
    let a = s.with(|tx| add(tx, &opus())).unwrap();
    assert_eq!(s.with(|tx| add(tx, &opus())).unwrap_err(), "The pool already has an agent named Opus reviewer.");
    s.with(|tx| change(tx, &a, &opus())).unwrap();
}

#[test]
fn ac137_each_project_has_a_pool_of_its_own() {
    open("agents-own").with(|tx| {
        project(tx, "p1")?;
        let mine = add(tx, &opus())?;
        let theirs = add(tx, &Given { project: "p1".into(), ..opus() })?;
        assert_ne!(mine, theirs, "the same name in two projects is two agents");
        assert_eq!(add(tx, &Given { project: "p1".into(), ..opus() }).unwrap_err(), "The pool already has an agent named Opus reviewer.");
        assert_eq!(of_project(tx, "p1")?.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), [theirs.as_str()]);
        assert_eq!(of_project(tx, DEFAULT_PROJECT)?.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), [mine.as_str()]);
        assert!(in_project(tx, &theirs, DEFAULT_PROJECT)?.is_none(), "another project's is none here");
        assert_eq!(chosen(tx, &theirs, "p1")?.id, theirs);
        assert_eq!(chosen(tx, &theirs, DEFAULT_PROJECT).map(drop).unwrap_err(), "Opus reviewer is api's agent, not Default's: choose one of its own.");
        assert_eq!(chosen(tx, "nobody", "p1").map(drop).unwrap_err(), "That agent is gone.");
        // a change never moves one
        change(tx, &theirs, &Given { project: DEFAULT_PROJECT.into(), command: "claude --model sonnet".into(), ..opus() })?;
        assert_eq!(by_id(tx, &theirs)?.map(|a| (a.project, a.command)), Some(("p1".into(), "claude --model sonnet".into())));
        assert_eq!(add(tx, &Given { project: String::new(), ..opus() }).unwrap_err(), "An agent needs a project.");
        assert_eq!(add(tx, &Given { project: "nowhere".into(), ..opus() }).unwrap_err(), "That project is gone.");
        Ok(())
    }).unwrap();
}

#[test]
fn ac137_a_deleted_project_s_agents_stand_in_default() {
    open("agents-gone").with(|tx| {
        project(tx, "p1")?;
        add(tx, &opus())?;
        let theirs = add(tx, &Given { project: "p1".into(), ..opus() })?;
        let other = add(tx, &Given { project: "p1".into(), name: "Fast fixer".into(), ..opus() })?;
        move_to_default(tx, "p1")?;
        tx.execute("DELETE FROM projects WHERE id = 'p1'", []).map_err(sql)?;
        let named = |id: &str| by_id(tx, id).map(|a| a.map(|a| (a.project, a.name)));
        assert_eq!(named(&theirs)?, Some((DEFAULT_PROJECT.into(), "Opus reviewer (2)".into())), "a name Default has takes a number");
        assert_eq!(named(&other)?, Some((DEFAULT_PROJECT.into(), "Fast fixer".into())));
        Ok(())
    }).unwrap();
}

const CLAUDE_INLINE: &str = r#"--settings '{"tui":"default","env":{"CLAUDE_CODE_NO_FLICKER":"0"}}'"#;
const CODEX_INLINE: &str = "-c tui.alternate_screen=never -c check_for_update_on_startup=false -c tui.animations=false";

/// terminum-dispatcher.md AC-156 "inline and in its own process", §9.
#[test]
fn ac156_a_run_s_agent_is_inline_and_in_its_own_process() {
    assert_eq!(command_line("codex", "codsp", ""), format!("codsp {CODEX_INLINE}"));
    assert_eq!(command_line("codex", "codex --no-alt-screen", "high"), format!("codex --no-alt-screen {CODEX_INLINE} -c model_reasoning_effort=high"));
    // Claude Code keeps only its last --settings: the operator's stand whole, theirs choose the TUI
    assert_eq!(command_line("claude", "claude --settings ~/work.json", "high"), "claude --settings ~/work.json --effort high");
    // after a separator the words would go to the next program: the operator's line alone, as with an effort
    assert_eq!(command_line("codex", "codex; notify", ""), "codex; notify");
    assert_eq!(command_line("claude", "claude # mine", ""), "claude # mine");
}

#[test]
fn ac138_an_effort_goes_on_its_kind_s_command_line() {
    assert_eq!(command_line("claude", "claude", ""), format!("claude {CLAUDE_INLINE}"));
    assert_eq!(command_line("claude", "claude --model opus", "high"), format!("claude --model opus {CLAUDE_INLINE} --effort high"));
    assert_eq!(command_line("codex", "codex", "low"), format!("codex {CODEX_INLINE} -c model_reasoning_effort=low"));
    let with = |kind: &str, command: &str, effort: &str| Given { kind: kind.into(), command: command.into(), effort: effort.into(), ..opus() }.check();
    assert!(with("claude", "claude", "max").is_ok());
    assert_eq!(with("codex", "codex", "max").unwrap_err(), "codex has no effort max.");
    assert_eq!(with("claude", "claude", "$(rm -rf)").unwrap_err(), "claude has no effort $(rm -rf).", "a word of a fixed list, never free text");
    assert!(with("claude", "claude; notify", "high").unwrap_err().contains("; | & or #"), "the flag would go to the other program");
    assert!(with("claude", "claude; notify", "").is_ok(), "a command is the human's own words");
    // the operator's line, its permissions too: Dispatcher adds none (terminum-dispatcher.md AC-156)
    assert_eq!(command_line("claude", "myclaude", "high"), format!("myclaude {CLAUDE_INLINE} --effort high"));
    assert_eq!(command_line("claude", "claude --dangerously-skip-permissions", ""), format!("claude --dangerously-skip-permissions {CLAUDE_INLINE}"));
    let twice = "The command names an effort already: choose Its own setting, or take it out of the command.";
    assert_eq!(with("claude", "claude --effort high", "max").unwrap_err(), twice);
    assert_eq!(with("codex", "codex -c model_reasoning_effort=high", "low").unwrap_err(), twice);
    assert!(with("claude", "claude --effort high", "").is_ok(), "its own setting: the command's");
}

#[test]
fn ac138_each_agent_has_its_own_color() {
    let s = open("agents-colors");
    s.with(|tx| {
        add(tx, &opus())?;
        let second = add(tx, &Given { name: "b".into(), ..opus() })?;
        add(tx, &Given { name: "c".into(), ..opus() })?;
        remove(tx, &second)?;
        add(tx, &Given { name: "d".into(), ..opus() })?;
        let colors: Vec<i64> = list(tx)?.iter().map(|a| a.color).collect();
        assert_eq!(colors, [0, 2, 3]);
        project(tx, "p1")?;
        let far = add(tx, &Given { project: "p1".into(), ..opus() })?;
        assert_eq!(by_id(tx, &far)?.map(|a| a.color), Some(0), "a project's colors start anew");
        Ok(())
    }).unwrap();
}

#[test]
fn ac138_a_busy_agent_is_not_deleted() {
    open("agents-busy").with(|tx| {
        let id = add(tx, &opus())?;
        let t = crate::tasks::ops::create(tx, HUMAN, crate::tasks::ops::NewTask { title: "one".into(), ..Default::default() }, 1)?;
        let like = crate::dispatcher::runs::Run { agent_id: id.clone(), agent_name: "Opus reviewer".into(), kind: "claude".into(), command: "claude".into(), folder: "/srv".into(), ..Default::default() };
        let run = crate::dispatcher::runs::add(tx, &like, std::slice::from_ref(&t.key), Default::default(), 1)?;
        let refused = remove(tx, &id).unwrap_err();
        assert!(refused.contains("Opus reviewer has a session open:") && refused.contains(&t.id), "{refused}");
        crate::dispatcher::runs::change(tx, &run, |r| r.state = crate::dispatcher::runs::Phase::Closed)?;
        remove(tx, &id)
    }).unwrap();
}

#[test]
fn ac140_default_stands_at_home() {
    let s = open("agents-place");
    let (name, host, dir) = s.with(|tx| crate::tasks::ops::project_place(tx, DEFAULT_PROJECT)).unwrap();
    assert_eq!((name.as_str(), host, dir.as_str()), ("Default", None, "~"));
}

#[test]
fn ac139_a_folder_is_one_line_from_the_root_or_home() {
    assert!(crate::tasks::projects::check_folder("~/work").is_ok() && crate::tasks::projects::check_folder("/srv/api").is_ok() && crate::tasks::projects::check_folder("").is_ok());
    assert_eq!(crate::tasks::projects::check_folder("work/api").unwrap_err(), "A folder starts with / or ~.");
    assert_eq!(crate::tasks::projects::check_folder("/a\nb").unwrap_err(), "A folder is one line of 1000 characters at most, with no control or invisible characters.");
}

#[test]
fn ac137_what_an_agent_wrote_stands_under_its_new_name() {
    open("agents-rename").with(|tx| {
        let id = add(tx, &opus())?;
        let user = crate::tasks::ops::pool_user(tx, &id, "Opus reviewer")?;
        change(tx, &id, &Given { name: "Opus critic".into(), ..opus() })?;
        assert_eq!(crate::tasks::ops::user_name(tx, &user)?, "Opus critic");
        assert_eq!(crate::tasks::ops::pool_user(tx, &id, "Opus reviewer")?, user, "a run's old copy of the name renames nothing");
        assert_eq!(crate::tasks::ops::user_name(tx, &user)?, "Opus critic");
        Ok(())
    }).unwrap();
}

/// terminum-dispatcher.md AC-144: each lives its own life
#[test]
fn ac144_a_project_or_an_agent_deleted_leaves_the_rest_standing() {
    use crate::dispatcher::runs::{self, Run};
    let s = open("agents-lives");
    s.with(|tx| {
        project(tx, "api")?;
        let a = add(tx, &opus())?;
        let other = add(tx, &Given { name: "Fast fixer".into(), ..opus() })?;
        let t = crate::tasks::ops::create(tx, HUMAN, crate::tasks::ops::NewTask { title: "t".into(), project: Some("api".into()), ..Default::default() }, 1)?;
        let mine = list(tx)?.into_iter().find(|x| x.id == a).unwrap();
        let run = runs::add(tx, &Run::of(&mine, None, "/srv/api".into(), "api".into(), None), std::slice::from_ref(&t.key), Default::default(), 1)?;
        // a project deleted: its tasks and runs stand in Default, the pool as it was
        crate::tasks::projects::move_tasks_to_default(tx, "api", "api", 2)?;
        tx.execute("DELETE FROM projects WHERE id = 'api'", []).map_err(sql)?;
        assert_eq!(crate::tasks::ops::get(tx, &t.id)?.project, DEFAULT_PROJECT);
        assert_eq!(runs::change(tx, &run, |_| {})?.project, DEFAULT_PROJECT, "a run goes with its tasks");
        assert_eq!(list(tx)?.len(), 2, "the pool does not change");
        // an agent with a session open stays; once it is closed, deleting it frees its slot and the run keeps its name
        assert!(remove(tx, &a).unwrap_err().contains("has a session open"));
        runs::change(tx, &run, |r| r.state = crate::dispatcher::runs::Phase::Closed)?;
        remove(tx, &a)?;
        let kept = runs::change(tx, &run, |_| {})?;
        assert_eq!((kept.agent_name.as_str(), kept.agent_color), (mine.name.as_str(), mine.color), "the name and color it knew");
        assert!(runs::holding_agent(tx, &a)?.is_none());
        assert_eq!(list(tx)?.into_iter().map(|x| x.id).collect::<Vec<_>>(), vec![other], "the other agent stands");
        Ok(())
    }).unwrap();
}

#[test]
fn ac161_an_agent_keeps_its_schedules_slots_and_is_not_deleted_under_them() {
    open("agents-kept-slots").with(|tx| {
        let id = add(tx, &Given { at_once: 2, ..opus() })?;
        let v = serde_json::json!({"title": "Nightly", "agent": id, "cron": "0 3 * * *", "budget_minutes": 30});
        let given = crate::tasks::schedules::Given::of(tx, &v, 1_794_256_500)?;
        crate::tasks::schedules::add(tx, HUMAN, &given, 1_794_256_500)?;
        crate::tasks::schedules::add(tx, HUMAN, &given, 1_794_256_500)?;
        crate::tasks::schedules::add(tx, HUMAN, &given, 1_794_256_500)?;
        assert_eq!(change(tx, &id, &Given { at_once: 1, ..opus() }).unwrap_err(), "Opus reviewer keeps 2 slots for 3 schedules: SCH-1, SCH-2, SCH-3: at once is at least 2.");
        change(tx, &id, &Given { at_once: 3, ..opus() })?;
        let mut i = crate::tasks::integration::read(tx, "default")?;
        (i.on, i.agent) = (true, Some(id.clone()));
        crate::tasks::integration::keep(tx, "default", &i)?;
        assert_eq!(change(tx, &id, &Given { at_once: 2, ..opus() }).unwrap_err(), "Opus reviewer keeps 2 slots for 3 schedules: SCH-1, SCH-2, SCH-3, and 1 for integration: at once is at least 3.");
        assert_eq!(remove(tx, &id).unwrap_err(), "Opus reviewer runs schedules SCH-1, SCH-2, SCH-3: give them another agent first.");
        Ok(())
    }).unwrap();
}

#[test]
fn ac291_an_agents_host_is_one_its_project_maps() {
    let mapped: std::collections::HashMap<String, String> = [("devbox".to_string(), "api".to_string())].into();
    let given = |host: &str| checked(&json!({"project": "api", "name": "Fixer", "kind": "claude", "command": "claude", "host": host})).unwrap();
    assert_eq!(given("").host_fits("api", &mapped), Ok(()), "none: the project's place");
    assert_eq!(given("devbox").host_fits("api", &mapped), Ok(()));
    assert_eq!(given("devbox").host_fits("web", &mapped), Err("devbox is not this project's host: set its project in the host's menu first.".into()));
    assert_eq!(given("other").host_fits("api", &mapped), Err("other is not this project's host: set its project in the host's menu first.".into()));
}

#[test]
fn ac137_a_command_that_starts_the_other_kinds_program_is_not_kept_and_a_kept_one_is_said() {
    let with = |kind: &str, command: &str| Given { kind: kind.into(), command: command.into(), ..opus() }.check();
    let codex = "This command starts Codex, and Kind is Claude Code: change one of them.";
    for command in ["codex", "codex --search", "/opt/homebrew/bin/codex", "env CODEX_HOME=/srv/x codex", "RUST_LOG=a/b exec codex", r#""$HOME"/bin/codex"#] {
        assert_eq!(with("claude", command).unwrap_err(), codex, "{command}");
    }
    assert_eq!(with("codex", "claude --model opus").unwrap_err(), "This command starts Claude Code, and Kind is Codex: change one of them.");
    // its own program, or one terminum cannot judge: a function's or a script's name, another program first, quotes
    for command in ["claude", "/usr/local/bin/claude --model opus", "codex-as-claude", "work", "nice codex", "claude --append-system-prompt codex", r#"env PROFILE="my codex profile" claude"#, r#"env PROFILE="/opt/codex settings" claude"#] {
        with("claude", command).unwrap_or_else(|e| panic!("{command}: {e}"));
    }
    open("agents-wrong-kind").with(|tx| {
        add(tx, &opus())?;
        tx.execute("INSERT INTO agents (id, project, name, kind, command, color, at_once) VALUES ('w', 'default', 'Kept before', 'claude', 'codex', 1, 1)", []).map_err(sql)?;
        let pool = listed(tx, 0, None)?;
        assert_eq!((&pool[0]["wrong"], &pool[1]["wrong"]), (&Value::Null, &json!(codex)));
        Ok(())
    }).unwrap();
}

#[test]
fn ac122_the_agent_a_run_starts_on_is_known_before_the_press() {
    use crate::dispatcher::runs::{self, Phase, Run, Started};
    use crate::tasks::ops::{self, NewTask};
    open("agents-starts-on").with(|tx| {
        let on = |id: &str| Ok::<_, String>(starts_on(tx, &ops::get(tx, id)?)?.map(|a| a.name));
        let new = |title: &str| ops::create(tx, HUMAN, NewTask { title: title.into(), ..Default::default() }, 1);
        let t = new("one")?;
        assert_eq!(on(&t.id)?, None, "an empty pool");
        let a = add(tx, &opus())?;
        assert_eq!(on(&t.id)?.as_deref(), Some("Opus reviewer"), "the pool's only one");
        let b = add(tx, &Given { name: "Fixer".into(), ..opus() })?;
        assert_eq!(on(&t.id)?, None, "two, none used: RUN's window asks");
        let run = runs::add(tx, &Run { agent_id: b.clone(), project: DEFAULT_PROJECT.into(), ..Default::default() }, std::slice::from_ref(&t.key), Started::of(runs::How::Run), 2)?;
        assert_eq!(on(&t.id)?, None, "its session starts");
        let other = new("two")?;
        assert_eq!(on(&other.id)?.as_deref(), Some("Fixer"), "the project's last");
        super::super::auto::set_agent(tx, &other.id, Some(&a), 3)?;
        assert_eq!(on(&other.id)?.as_deref(), Some("Opus reviewer"), "its own first");
        // its program ended at its start: its window stands or not, Run is a first one again
        for state in [Phase::Gone, Phase::Closed] {
            runs::change(tx, &run, |r| r.state = state)?;
            assert_eq!(on(&t.id)?.as_deref(), Some("Fixer"), "{state:?}");
        }
        runs::change(tx, &run, |r| r.agent_session = Some("s1".into()))?;
        assert_eq!(on(&t.id)?, None, "it goes on in its conversation");
        tx.execute("UPDATE tasks SET session_key = 'tmux:local:x:%1' WHERE id = ?1", [&other.key]).map_err(sql)?;
        assert_eq!(on(&other.id)?, None, "a session a human linked");
        Ok(())
    }).unwrap();
}
