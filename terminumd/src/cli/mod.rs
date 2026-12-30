// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminum: the one command a user needs after the one-line install (AC-08 … AC-10, AC-16,
//! AC-87). It is terminumd itself, run by the name `terminum` (~/.terminum/bin/terminum links
//! the newest build's terminumd) or with a command as its first argument (`terminumd install`,
//! as install.sh runs it from the package).

pub(crate) mod agentrefresh;
pub mod agentsetup;
pub(crate) mod commands;
mod codexdaemon;
pub mod hook;
mod hookargv;
pub mod statusline;
mod hookplan;
pub(crate) mod hooktokens;
mod hookturn;
pub(crate) mod hostmode;
mod ctx;
mod direct;
mod folders;
mod importer;
mod install;
mod integration;
mod launch;
mod mcp;
mod hub;
mod mcp_boss;
mod mcp_catalog;
mod mcp_expect;
mod mcp_manager;
mod mcp_supervisor;
mod mcp_meta;
mod mcp_metrics;
mod mcp_plan;
mod mcp_search;
mod mcp_tasks;
mod sinks;
mod sockhttp;
mod systemd;
mod term;
mod tool;
mod upgrade;

#[cfg(test)]
mod tests;

pub use ctx::Ctx;
pub(crate) use mcp::checked;
pub(crate) use mcp_catalog::definition;

/// Whether `name` is a tool `terminum mcp` offers some caller: the catalog's, or one of the three that find and run them.
pub(crate) fn known_tool(name: &str) -> bool {
    mcp_catalog::definition(name).is_some() || mcp_meta::META.contains(&name)
}

const ADD_USAGE: &str = "usage: terminum hosts add [--files] [<name>] '<ssh destination and options>'";

const USAGE: &str = "\
usage: terminum [command]

  status                  what runs: build, pid, port, password, tmux, hosts, pages
  folders                 have macOS ask now which protected folders (Documents, cloud
                          folders…) programs in terminum's terminals may read
  open [--print]          the page in this Mac's browser (http://127.0.0.1:48080/)
  password                the password every browser signs in with (8+ characters)
  signout                 sign out every browser
  hosts                   the remote hosts and their state
  hosts add [--files] [<name>] '<ssh destination and options>'
                          as after ssh in a shell; no name: the destination's host;
                          --files installs the Files agent and coding integrations
  hosts remove|enable|files-remove|off|on|retry <name>
  hosts agents <name> on|off
                          coding agents' progress from the host: terminum's hooks and
                          MCP server in its Claude Code and Codex
  tmux                    the sessions of your own tmux attached by name, here and on hosts
  tmux attach|detach <session> [--socket S | --host H]
                          show a session of your tmux (tmux -L S, or on host H) in terminum, or stop
  upgrade [--to vX.Y.Z]   download a release, check it, install it
  rollback                back to the build before
  restart                 load the launchd agent again (a new port; a port taken back)
  uninstall               remove it (keeps settings, state and logs; tmux untouched)
  hooks [install|remove] [claude|codex]
                          the coding agents found and terminum's hooks in them: exact
                          states, prompts and reminders (no agent named: every one found)
  hub mcp                 isolated service tools for Hub, with TM_HUB_TOKEN
  mcp                     the MCP server a coding agent starts (plans, notes: hooks install)
  tools [search <words> | info <name>…]
                          the tools `terminum mcp` offers, for the role you call as
  tool <name> ['<json>' | -]
                          run one, as the session of this pane, or outside terminum with
                          a token in TERMINUM_TOKEN
  tokens [add <name> --role manager|worker --project <project> [--days N] | remove <name>]
                          tokens for programs outside terminum (made outside its panes)
  integration queue <ID> --result-file <path> [--commit <sha>] [--wait] | wait <ID> | status [<ID>]
                          a task's commit in its project's integration queue; wait exits
                          0 landed, 1 red, 2 conflict, 3 taken out
  integration verify-review
                          check this task's design review within the project's Verify stage
  supervisor replay --project <ID> [--at <unix-seconds>]
                          rank Supervisor findings and compare the improvement indicators
                          over retained history without writing to the store
  statusline [command…]   Claude Code's status line: its subscription's use for the board's
                          agents, then your own status line command, if any, as it was
  import                  workspaces, bookmarks and hosts of iterm-enhancer
  relocate --from <home> --to <new home> [--server OLD=NEW]... [--drop HOST|SERVER]... [--keep-project P... | --drop-project P...] [--same-machine] [--rehearsal]
                          a copy of a stopped server's state made valid for another server
                          (servers as <name>:<socket>, local: this machine); --rehearsal: a copy
                          that can run beside the live one and act on nothing
  logs [-n N] [-f]        terminumd's log
  install                 install the package this terminumd came in";

const COMMANDS: [&str; 26] = [
    "tool", "tools", "tokens", "integration", "supervisor", "status", "folders", "open", "password", "signout", "hosts", "tmux", "hooks", "mcp", "hub", "upgrade", "rollback", "restart", "uninstall", "import", "relocate", "logs", "install", "help", "-h", "--help",
];

/// Is this run the command rather than the server?
pub fn wanted(args: &[String]) -> bool {
    let name = args.first().map(|a| a.rsplit('/').next().unwrap_or(a)).unwrap_or("");
    name == "terminum" || args.get(1).is_some_and(|a| COMMANDS.contains(&a.as_str()))
}

/// A parsed command line.
#[derive(Debug, PartialEq)]
pub enum Cmd {
    Status,
    Folders,
    Open { print: bool },
    Password,
    Signout,
    Hosts(Option<String>, Option<String>, Vec<String>),
    /// `hosts add [--files] [<name>] '<recipe>'`
    HostsAdd { files: bool, name: Option<String>, recipe: Vec<String> },
    /// `tmux [attach|detach <session> [--socket S | --host H]]` (AC-89): action, session, and
    /// where ("socket" or "host", and its value; empty: plain `tmux` here)
    Tmux(Option<(String, String, String, String)>),
    /// `hooks [status|install|remove] [claude|codex]` (AC-39)
    Hooks(String, Option<String>),
    /// `hooks … --host-mode …` on an ssh host, run by its helper (hostmode.rs)
    HostHooks(hostmode::HostArgs),
    /// `mcp`: the MCP server a coding agent starts, on stdin and stdout (AC-97, AC-98)
    Mcp,
    HubMcp,
    /// `tool <name> [json | -]`: one of its tools, from a shell (AC-181)
    Tool(String, Option<String>),
    /// `tools [search … | info …]`
    Tools(Vec<String>),
    /// `tokens [add … | remove <name>]`
    Tokens(Vec<String>),
    Integration(Vec<String>),
    /// `relocate …` (terminum-lifecycle.md AC-297)
    Relocate(Vec<String>),
    SupervisorReplay { project: String, at: Option<i64> },
    Upgrade(Option<String>),
    Rollback,
    Restart,
    Uninstall,
    Import,
    Logs { lines: u64, follow: bool },
    Install,
    Help,
    Version,
}

fn usage(msg: &str) -> String {
    format!("{msg}\n(terminum help lists the commands)")
}

/// The command line after the program's name; Err(usage message).
pub fn parse(args: &[String]) -> Result<Cmd, String> {
    let Some((cmd, rest)) = args.split_first() else { return Ok(Cmd::Status) };
    let none = |c: Cmd| if rest.is_empty() { Ok(c) } else { Err(usage(&format!("usage: terminum {cmd}"))) };
    match cmd.as_str() {
        "status" => none(Cmd::Status),
        "folders" => none(Cmd::Folders),
        "signout" => none(Cmd::Signout),
        "password" => none(Cmd::Password),
        "rollback" => none(Cmd::Rollback),
        "restart" => none(Cmd::Restart),
        "uninstall" => none(Cmd::Uninstall),
        "import" => none(Cmd::Import),
        "install" => none(Cmd::Install),
        "hub" if rest == ["mcp"] => Ok(Cmd::HubMcp),
        "mcp" => none(Cmd::Mcp),
        "tool" => match rest {
            [name] => Ok(Cmd::Tool(name.clone(), None)),
            [name, args] => Ok(Cmd::Tool(name.clone(), Some(args.clone()))),
            _ => Err(usage(tool::TOOL_USAGE)),
        },
        "tools" => Ok(Cmd::Tools(rest.to_vec())),
        "tokens" => Ok(Cmd::Tokens(rest.to_vec())),
        "integration" => Ok(Cmd::Integration(rest.to_vec())),
        "relocate" => crate::relocate::parse(rest).map(|_| Cmd::Relocate(rest.to_vec())).map_err(|e| usage(&e)),
        "supervisor" => {
            let syntax = || usage("usage: terminum supervisor replay --project <ID> [--at <unix-seconds>]");
            match rest {
                [replay, flag, project, tail @ ..] if replay == "replay" && flag == "--project" && !project.is_empty() => {
                    let at = match tail {
                        [] => None,
                        [flag, seconds] if flag == "--at" => Some(seconds.parse().map_err(|_| syntax())?),
                        _ => return Err(syntax()),
                    };
                    Ok(Cmd::SupervisorReplay { project: project.clone(), at })
                }
                _ => Err(syntax()),
            }
        }
        "help" | "-h" | "--help" => Ok(Cmd::Help),
        "--version" => Ok(Cmd::Version),
        "open" => match rest {
            [] => Ok(Cmd::Open { print: false }),
            [p] if p == "--print" => Ok(Cmd::Open { print: true }),
            _ => Err(usage("usage: terminum open [--print]")),
        },
        "hosts" => match rest {
            [] => Ok(Cmd::Hosts(None, None, vec![])),
            [h, more @ ..] if h == "add" => {
                let files = more.iter().any(|a| a == "--files");
                let words: Vec<String> = more.iter().filter(|a| *a != "--files").cloned().collect();
                match words.as_slice() {
                    [] => Err(usage(ADD_USAGE)),
                    [recipe] => Ok(Cmd::HostsAdd { files, name: None, recipe: vec![recipe.clone()] }),
                    [name, recipe @ ..] => Ok(Cmd::HostsAdd { files, name: Some(name.clone()), recipe: recipe.to_vec() }),
                }
            }
            [h, name, v] if h == "agents" && (v == "on" || v == "off") => Ok(Cmd::Hosts(Some(format!("agents-{v}")), Some(name.clone()), vec![])),
            [h, ..] if h == "agents" => Err(usage("usage: terminum hosts agents <name> on|off")),
            [h, more @ ..] if commands::HOST_ACTIONS.contains(&h.as_str()) => {
                Ok(Cmd::Hosts(Some(h.clone()), more.first().cloned(), more.iter().skip(1).cloned().collect()))
            }
            _ => Err(usage("usage: terminum hosts [add|remove|enable|files-remove|off|on|retry] <name>")),
        },
        "tmux" => match rest {
            [] => Ok(Cmd::Tmux(None)),
            [a, session] if a == "attach" || a == "detach" => Ok(Cmd::Tmux(Some((a.clone(), session.clone(), String::new(), String::new())))),
            [a, session, f, v] if (a == "attach" || a == "detach") && (f == "--socket" || f == "--host") =>
                Ok(Cmd::Tmux(Some((a.clone(), session.clone(), f[2..].to_string(), v.clone())))),
            _ => Err(usage("usage: terminum tmux [attach|detach <session> [--socket S | --host H]]")),
        },
        "hooks" => match rest {
            r if r.iter().any(|a| a == "--host-mode") => hostmode::parse(r).map(Cmd::HostHooks),
            [] => Ok(Cmd::Hooks("status".into(), None)),
            [a, more @ ..] if ["status", "install", "remove"].contains(&a.as_str()) && more.len() <= 1
                && more.first().is_none_or(|x| agentsetup::AGENTS.contains(&x.as_str())) => Ok(Cmd::Hooks(a.clone(), more.first().cloned())),
            _ => Err(usage("usage: terminum hooks [status|install|remove] [claude|codex]")),
        },
        "upgrade" => match rest {
            [] => Ok(Cmd::Upgrade(None)),
            [to, tag] if to == "--to" => Ok(Cmd::Upgrade(Some(tag.clone()))),
            [t] if t.starts_with("--to=") => Ok(Cmd::Upgrade(Some(t["--to=".len()..].to_string()))),
            _ => Err(usage("usage: terminum upgrade [--to vX.Y.Z]")),
        },
        "logs" => {
            let (mut lines, mut follow, mut it) = (50, false, rest.iter());
            while let Some(a) = it.next() {
                match a.as_str() {
                    "-f" => follow = true,
                    "-n" => lines = it.next().and_then(|n| n.parse().ok()).ok_or_else(|| usage("usage: terminum logs [-n N] [-f]"))?,
                    _ => return Err(usage("usage: terminum logs [-n N] [-f]")),
                }
            }
            Ok(Cmd::Logs { lines, follow })
        }
        other => Err(usage(&format!("terminum: unknown command {other}"))),
    }
}

pub fn refuse_root(euid: u32) -> Result<(), String> {
    if euid == 0 {
        return Err("Run as your user, not root: terminum lives in your home folder".into());
    }
    Ok(())
}

/// Refused as root, private files from here on (the commands that change the install).
fn as_user() -> Result<(), String> {
    // SAFETY: geteuid has no preconditions
    refuse_root(unsafe { libc::geteuid() })?;
    crate::umask::private();
    Ok(())
}

/// Runs `cmd`; Ok(exit status) or Err(message for stderr, status 1).
pub fn run(ctx: &Ctx, cmd: Cmd) -> Result<i32, String> {
    match cmd {
        Cmd::Help => ctx.say(USAGE),
        Cmd::HubMcp => return hub::run(ctx),
        Cmd::Mcp => return Ok(mcp::main()),
        Cmd::Tool(name, args) => return tool::tool(ctx, &name, args.as_deref()),
        Cmd::Tools(rest) => return tool::tools(ctx, &rest),
        Cmd::Tokens(rest) => return tool::tokens(ctx, &rest),
        Cmd::SupervisorReplay { project, at } => {
            let report = crate::supervisor::replay(&ctx.app_dir.join("kanban.sqlite"), &project, at)?;
            ctx.say(report.trim_end());
        }
        Cmd::Integration(rest) => return integration::run(ctx, &rest),
        Cmd::Relocate(rest) => return crate::relocate::command(ctx, &rest),
        Cmd::Version => ctx.say(crate::config::build_id()),
        Cmd::Status => { commands::status(ctx); hooks_tip(ctx); }
        Cmd::Folders => folders::command(ctx)?,
        Cmd::Open { print } => { commands::open_page(ctx, print)?; hooks_tip(ctx); }
        Cmd::Signout => commands::signout(ctx)?,
        Cmd::Password => commands::password(ctx)?,
        Cmd::Hosts(None, ..) => commands::hosts_list(ctx)?,
        Cmd::Hosts(Some(h), None, _) => return Err(format!("usage: terminum hosts {h} <name>")),
        Cmd::HostsAdd { files, name, recipe } => commands::hosts_add(ctx, name.as_deref(), &recipe, files)?,
        Cmd::Hosts(Some(h), Some(_), recipe) if !recipe.is_empty() => return Err(format!("usage: terminum hosts {h} <name>")),
        Cmd::Hosts(Some(h), Some(name), _) => commands::hosts_action(ctx, &h, &name)?,
        Cmd::Tmux(None) => commands::tmux_list(ctx)?,
        Cmd::Tmux(Some((action, session, flag, value))) => commands::tmux_action(ctx, &action, &session, &flag, &value)?,
        Cmd::Hooks(action, agent) => {
            as_user()?;
            agentsetup::run(ctx, &action, agent.as_deref())?;
        }
        Cmd::HostHooks(args) => host_hooks(ctx, &args)?,
        Cmd::Upgrade(tag) => return upgrade::upgrade(ctx, tag.as_deref()),
        Cmd::Import => commands::import_state(ctx)?,
        Cmd::Logs { lines, follow } => commands::logs(ctx, lines, follow)?,
        Cmd::Install | Cmd::Rollback | Cmd::Uninstall | Cmd::Restart => {
            as_user()?;
            let _lock = install::lock(ctx)?;
            match cmd {
                Cmd::Install => {
                    let pkg = ctx.pkg.clone().ok_or("cannot tell which package this terminumd came in")?;
                    install::install(ctx, &pkg)?;
                    agentrefresh::refresh(ctx);
                    install::path_tip(ctx);
                    hooks_tip(ctx);
                }
                Cmd::Rollback => install::rollback(ctx)?,
                Cmd::Uninstall => {
                    agentrefresh::remove(ctx);
                    install::uninstall(ctx)?;
                }
                _ => install::restart(ctx)?,
            }
        }
    }
    Ok(0)
}

/// The agents found without terminum's hooks, said once after status, open and install.
fn hooks_tip(ctx: &Ctx) {
    if let Some(tip) = agentsetup::hint(ctx) {
        ctx.say(if ctx.color() { format!("\x1b[38;5;69mTip: {tip}\x1b[0m") } else { format!("Tip: {tip}") });
    }
}

/// Entry points used by terminum-host and the SSH setup script (AC-99).
pub fn helper(args: &[String]) -> i32 {
    match args.get(1).map(String::as_str) {
        Some("mcp") if args.len() == 2 => mcp::main(),
        Some("hooks") => {
            let result = hostmode::parse(&args[2..]).and_then(|a| {
                host_hooks(&host_context(&args[0], &a)?, &a)
            });
            if let Err(e) = result {
                eprintln!("{e}");
                return 1;
            }
            0
        }
        _ => {
            eprintln!("terminumd-agent: unsupported command");
            2
        }
    }
}

fn host_context(argv0: &str, args: &hostmode::HostArgs) -> Result<Ctx, String> {
    let mut ctx = Ctx::from_env(argv0)?;
    hostmode::prepare(&mut ctx, args);
    Ok(ctx)
}

fn host_hooks(ctx: &Ctx, args: &hostmode::HostArgs) -> Result<(), String> {
    as_user()?;
    hostmode::run(ctx, args)
}

/// The command line of this process; the exit status.
pub fn main(args: &[String]) -> i32 {
    let argv0 = args.first().map_or("terminum", String::as_str);
    let result = parse(args.get(1..).unwrap_or(&[])).map_err(|e| (2, e)).and_then(|cmd| {
        let ctx = match &cmd {
            Cmd::HostHooks(a) => host_context(argv0, a),
            _ => Ctx::from_env(argv0),
        }.map_err(|e| (1, e))?;
        run(&ctx, cmd).map_err(|e| (1, e))
    });
    match result {
        Ok(code) => code,
        Err((code, msg)) => {
            eprintln!("{msg}");
            code
        }
    }
}
