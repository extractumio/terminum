// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! How the seat's agent starts (`terminum-boss.md` AC-318, AC-319, AS-321): Claude Code on a command line of fixed
//! words and the pool agent's model, terminum's MCP server its only source of tools; and whether a process was started
//! by that line.

use std::sync::Arc;

use serde_json::json;

use super::chapters;
use super::journal::{self, Outcome};
use super::seat::{self, Seat};
use crate::app::Shared;
use crate::cli::{agentsetup, Ctx};
use crate::dispatcher::start::{open_window, tmux_of, while_marked, window_command, STAGED};
use crate::inputs::Who;
use crate::process::program_at;
use crate::tasks::api::store;
use crate::tasks::ops;
use crate::tasks::store::DISPATCHER;
use crate::termtext::posix_line;
use crate::tmux::{args, Server};

/// The pane option that says a pane is a seat's, its value the seat's own.
pub const MARK: &str = "@terminum-boss";
const PROGRAM: &str = "claude";

/// The seat's command line: `terminum` is the command its MCP server and its hooks run. No tool of the client's own,
/// no other MCP server, none of the user's or the project's settings, and a permission mode that asks: what
/// terminum's tools may do is terminumd's word at each call (AC-319).
fn words(terminum: &str, hook: &str, model: Option<&str>) -> Vec<String> {
    let servers = agentsetup::mcp_servers(terminum);
    // its hooks, and the TUI that draws in the terminal's own screen, whose box terminumd reads
    let settings = json!({"tui": "default", "env": {"CLAUDE_CODE_NO_FLICKER": "0"}, "hooks": agentsetup::claude_hooks(hook)["hooks"]});
    let mut all = vec![PROGRAM.to_string()];
    if let Some(model) = model {
        all.extend(["--model".to_string(), model.to_string()]);
    }
    all.extend(["--tools", "", "--strict-mcp-config", "--mcp-config", &servers.to_string(), "--setting-sources", "", "--permission-mode", "manual",
        "--allowedTools", "mcp__terminum", "--no-chrome", "--settings", &settings.to_string()].map(str::to_string));
    all
}

/// The model a pool agent's command names, a plain word; none: the client's own default. Nothing else of the command
/// reaches the seat (AC-319).
fn model_of(command: &str) -> Option<&str> {
    let mut words = command.split_whitespace();
    let plain = |w: &&str| !w.is_empty() && !w.starts_with('-') && w.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:/[]@".contains(c));
    while let Some(word) = words.next() {
        let given = if word == "--model" { words.next() } else { word.strip_prefix("--model=") };
        if let Some(model) = given {
            return Some(model.trim_matches(['\'', '"'])).filter(plain);
        }
    }
    None
}

/// Whether a process with the words `argv` was started by the seat's line `words`. Linux keeps no empty word.
pub fn is_that(argv: &[String], words: &[String]) -> bool {
    let Some(at) = program_at(argv, PROGRAM) else { return false };
    let given = |all: &[String]| all.iter().filter(|w| !w.is_empty()).cloned().collect::<Vec<_>>();
    !words.is_empty() && given(&argv[at + 1..]) == given(&words[1..])
}

/// The seat's own pane, still there: its server and ID.
pub type Place = (Arc<Server>, String);

/// Starts the seat's agent: in its own pane where it still stands (`here`), else in a new window beside its project's
/// sessions. Recorded before its program runs, so its first call and its first hook find the seat. The owner's keys wait
/// from here until its conversation has its brief (chapters/hold.rs).
pub async fn start(app: &Shared, was: &Seat, here: Option<Place>, why: &str) -> Result<(), String> {
    let done = run(app, was, here, why).await;
    if !matches!(done, Ok(true)) {
        chapters::let_go(app, &was.project, Outcome::Refused, "Its agent was not started.".into()).await?;
    }
    done.map(drop)
}

/// Whether the agent runs: not where the seat was turned off, or its agent heard of, meanwhile.
async fn run(app: &Shared, was: &Seat, here: Option<Place>, why: &str) -> Result<bool, String> {
    let project = was.project.clone();
    let (chosen, id) = (was.agent.clone(), project.clone());
    let (name, folder, agent) = store(app, move |tx| {
        seat::refused(tx, &id)?;
        let agent = seat::agent_of(tx, &id, chosen.as_deref())?.ok_or(seat::NO_AGENT)?;
        let (name, _, folder) = ops::project_place(tx, &id)?;
        Ok((name, folder, agent))
    }).await?;
    let ctx = Ctx::from_env("terminumd")?;
    let words = words(&agentsetup::program(&ctx), &agentsetup::command(&ctx, PROGRAM), model_of(&agent.command));
    // `command`: the program itself, never an alias or a function of the user's shell with words of its own
    let line = format!("command {}", posix_line(&words));
    let fresh = here.is_none();
    let (server, pane, mark) = match (here, &was.mark) {
        (Some((server, pane)), Some(mark)) => (server, pane, mark.clone()),
        _ => opened(app, &project, &name).await?,
    };
    let key = server.key(&pane);
    chapters::starts(app, &project, &server, &pane).await;
    let run = window_command(&folder, &line, &tmux_of(&server), "seat");
    let (a, p, k, m, w, y) = (app.clone(), was.clone(), key.clone(), mark.clone(), words, why.to_string());
    // a session of its project first: a full project has no place for it
    app.boss.holds_pane(&key, &project);
    let placed = if fresh { crate::http::off({ let (k, p) = (key.clone(), project.clone()); move || a.projects.lock().add_to(&k, &p, None) }).await } else { Ok(()) };
    let on = match placed {
        Ok(()) => store(app, move |tx| Ok(seat::starting(tx, &p, &k, &m, &w, &y, ops::now())?.zip(Some(chapters::last(tx, &p.project)?)))).await,
        Err(why) => Err(why),
    };
    let Ok(Some((row, past))) = on else {
        if fresh {
            let _ = while_marked(&server, &pane, (MARK, &mark), &format!("kill-pane -t {pane}")).await;
        }
        return on.map(|_| false);
    };
    chapters::begun(app, &project, past);
    let started = while_marked(&server, &pane, (MARK, &mark), &format!("set-option -p -u -t {pane} @terminum-exit ; respawn-pane -k -t {pane} {run}")).await;
    crate::inputs::wrote(app, Who { sender: DISPATCHER, component: "boss.start", ..Default::default() }, "launch", &server, &pane, &line, started.clone().err(), Some((&project, &name)));
    let (outcome, said) = match &started { Ok(()) => (Outcome::Done, String::new()), Err(why) => (Outcome::Refused, format!("tmux did not start it: {why}")) };
    store(app, move |tx| journal::end(tx, row, outcome, &said, None, ops::now())).await?;
    started.map(|()| true)
}

/// The line that marks a new window as the seat of project `name` and names it: tmux reads a window's name as a format.
fn named_as(pane: &str, mark: &str, name: &str) -> String {
    format!("set-option -p -t {pane} {MARK} {mark} ; rename-window -t {pane} {}", args::format_arg(&seat::named(name)))
}

/// A new window with the seat's mark, its program still held: its server, pane and mark.
async fn opened(app: &Shared, project: &str, name: &str) -> Result<(Arc<Server>, String, String), String> {
    let server = app.tmux.local.clone();
    let mark = crate::auth::crypto::random_hex::<8>();
    let _one = app.boss.opening.lock().await;
    let (pane, place) = open_window(app, &server, Some((project, name)), None, STAGED).await?;
    server.run(named_as(&pane, &mark, name)).await.map_err(|e| format!("tmux did not take the seat's mark: {e}"))?;
    if let Some((session, _)) = place.rsplit_once(':') {
        server.note_pane(&pane, session);               // its first call and hook may come before the next list
    }
    Ok((server, pane, mark))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(model: Option<&str>) -> Vec<String> {
        words("/Users/alex/.terminum/bin/terminum", "/Users/alex/.terminum/bin/terminum hook claude", model)
    }

    #[test]
    fn ac319_the_line_is_fixed_words_and_the_model_alone() {
        for (command, model) in [("claude --model opus --dangerously-skip-permissions --mcp-config x.json", Some("opus")), ("claude --model='opus[1m]'", Some("opus[1m]")),
            ("CLAUDE_CONFIG_DIR=~/two claude", None), ("claude --model", None), ("claude --model --verbose", None), ("claude --model $(id)", None)] {
            assert_eq!(model_of(command), model, "{command}");
        }
        let all = line(Some("opus"));
        assert_eq!(all[..3], ["claude", "--model", "opus"]);
        assert_eq!(line(None)[1], "--tools");
        let after = |flag: &str| all.iter().position(|w| w == flag).map(|i| all[i + 1].as_str());
        assert_eq!((after("--tools"), after("--setting-sources"), after("--permission-mode"), after("--allowedTools")), (Some(""), Some(""), Some("manual"), Some("mcp__terminum")));
        assert!(all.iter().any(|w| w == "--strict-mcp-config"));
        assert!(!all.iter().any(|w| w.contains("skip-permissions") || w.contains("bypass")), "no mode that skips prompts: {all:?}");
        let servers: serde_json::Value = serde_json::from_str(after("--mcp-config").unwrap()).unwrap();
        assert_eq!(servers["mcpServers"].as_object().unwrap().keys().collect::<Vec<_>>(), ["terminum"]);
        let settings: serde_json::Value = serde_json::from_str(after("--settings").unwrap()).unwrap();
        assert!(settings["hooks"]["SessionStart"].is_array() && settings["hooks"]["UserPromptSubmit"].is_array(), "it reports its session");
    }

    #[test]
    fn ac318_a_project_s_name_is_only_text_to_tmux() {
        assert_eq!(named_as("%1", "m", "C#(touch x) 'y'"), format!("set-option -p -t %1 {MARK} m ; rename-window -t %1 {}", args::quote("C##(touch x) 'y' · Boss")));
    }

    #[test]
    fn ac319_only_a_process_of_that_line_is_the_seats() {
        let all = line(Some("opus"));
        // as macOS and Linux keep them, and as an interpreter's script
        assert!(is_that(&all, &all));
        let bare: Vec<String> = all.iter().filter(|w| !w.is_empty()).cloned().collect();
        assert!(is_that(&bare, &all));
        let mut path = bare.clone();
        path[0] = "/Users/alex/.local/bin/claude".into();
        assert!(is_that(&path, &all));
        // another model, one more word, a tool of its own, another program, a shell that quotes the line, nothing recorded
        let more = |w: &str| { let mut a = bare.clone(); a.push(w.into()); a };
        for argv in [line(Some("sonnet")), more("--dangerously-skip-permissions"), line(None), vec!["claude".into()], vec!["bash".into(), "-lic".into(), posix_line(&all)], vec![]] {
            assert!(!is_that(&argv, &all), "{argv:?}");
        }
        assert!(!is_that(&["claude".to_string()], &[]));
    }
}
