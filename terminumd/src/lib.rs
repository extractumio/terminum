// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! terminumd — terminum's server. The control client of a private tmux server (and of each
//! remote host's over ssh), it serves one page on 127.0.0.1, signed in with a password, to the
//! Mac's browser and, through `tailscale serve`, to other devices: the session list, screens, typing, sessions, the Files
//! panel and its API. `--agent` runs it on a remote host as the files agent (AC-82). Run by
//! the name `terminum`, or with a command (`terminumd install`), it is the CLI (cli/).

// Handlers answer early exits as `Err(Response)` (http::ApiResult), as fbd did: a large Err
// variant on purpose.
#![allow(clippy::result_large_err)]

mod activation;
mod agent;
mod agentapi;
mod agentmarks;
mod agentnotice;
mod agentrestart;
mod agentopts;
mod api_fs;
mod app;
mod attach;
mod auth;
mod boss;
mod cli;
mod config;
mod dragged;
mod events;
mod feedback;
mod files;
mod folders;
mod fslock;
mod hosts;
mod hub;
mod integrate;
mod hotkeys;
mod http;
mod idle_exit;
mod idle_summary;
mod dashboard;
mod inputs;
mod interact;
mod listing;
mod logs;
mod lists;
mod messages;
mod listing_sort;
mod looks;
mod manager;
mod midi;
mod ops;
mod page;
mod refused_body;
mod relocate;
mod release;
mod panel_api;
mod panel_ws;
mod plans;
mod process;
mod raw_body;
mod remote;
mod reports;
mod lastlines;
mod links;
mod restore;
mod restore_srv;
mod restore_lines;
mod roles;
mod routes;
mod runlink;
mod screen;
mod sent;
mod settings;
mod sock;
mod slow;
mod dispatcher;
#[allow(dead_code, reason = "Some Supervisor modes and standalone engine calls are reserved for later stages.")]
mod supervisor;
mod tasks;
mod termtext;
#[cfg(test)]
mod testutil;
mod theme;
mod tmux;
mod transcript;
mod umask;
mod update;
mod upkeep;
mod watch_web;
mod watcher;
mod webaccess;
mod workspace;

use std::sync::Arc;

use parking_lot::{Mutex, RwLock};

use app::{App, Config, Shared};
use config::Env;
use tmux::server::{Link, Server};
use workspace::Store;

fn build_app(cfg: Config, env: &Env, looks: looks::Looks, link: Link, socket: &str) -> Shared {
    let files = app::FileState::new(env);
    let changed = Arc::new(tokio::sync::Notify::new());
    let local = Server::new("local", socket, link, changed.clone());
    let dir = cfg.dir.clone();
    // Test apps can opt out of persistent tasks.
    if !cfg.agent {
        tasks::files::move_old_folder(&dir).unwrap_or_else(|e| tracing::warn!(event = "tasks.attachments", error = %e));
    }
    let tasks = Arc::new(if cfg.agent { tasks::store::Store::absent() } else { tasks::store::Store::open(dir.join("kanban.sqlite")) });
    let projects = if cfg.agent { Default::default() } else { page::projects::Projects::load(tasks.clone(), &dir.join("projects.json")) };
    let task_marks = tasks::marks::Marks::default();
    let _ = task_marks.refresh(&tasks);              // a store that fails says so where it is shown
    Arc::new(App {
        store: Store::load(dir.join("workspaces.json"), env.ttl_days, files.bus.clone()),
        files,
        remotes: Default::default(),
        web_panes: Default::default(),
        denied: Default::default(),
        tmux: tmux::Tmux::new(local),
        pages: Default::default(),
        layout: RwLock::new(serde_json::json!([])),
        offers: Default::default(),
        tmux_problem: Mutex::new(None),
        dirty: Default::default(),
        changed,
        refreshing: tokio::sync::Mutex::new(()),
        inventory_at: Mutex::new(None),
        agent_states: Mutex::new(tmux::agentstate::States::new()),
        hooks: if cfg.agent { Default::default() } else { tmux::hookstate::Hooks::new(crate::messages::own::Scheduled::load(dir.join("scheduled-prompts.json")),
            tmux::compactions::Compactions::load(dir.join("compactions.json"))) },
        sent: sent::Sent::new(cfg.home.join("sessions"), if cfg.agent { Default::default() } else { dispatcher::Typed::load(dir.join("typed-prompts.json")) }),
        inputs: inputs::Inputs::new((!cfg.agent).then(|| tasks.clone())),
        sizes: Default::default(),
        looks,
        signins: auth::signin::Signins::load(&dir),
        web: Default::default(),
        hosts: Default::default(),
        tunnels: Default::default(),
        helper_turns: Default::default(),
        links: Default::default(),
        restore: Default::default(),
        recorder: page::trace::Recorder::new(cfg.home.join("logs")),
        bookmarks: Mutex::new(page::bookmarks::Store::load(dir.join("web-bookmarks.json"))),
        projects_untold: projects.untold.clone(),
        projects: Mutex::new(projects),
        tasks,
        task_lines: if cfg.agent { Default::default() } else { tasks::tell::Lines::load(dir.join("waiting-notices.json")) },
        dispatcher: Default::default(),
        boss: Default::default(),
        supervisor: Default::default(),
        task_marks,
        unread: Mutex::new(page::unread::Marks::load(&dir)),
        turns: Default::default(),
        plans: plans::Plans::load(&dir),
        cfg,
    })
}

/// Close the helper socket if present and flush the log before exiting.
fn exit_with(reason: &str) -> ! {
    agent::cleanup();
    tracing::info!(event = "stop", reason);
    logs::writer::flush();
    std::process::exit(0);
}

fn logging(writer: logs::writer::Writer) {
    logs::writer::install(writer.clone());
    tracing_subscriber::fmt()
        .with_env_filter(std::env::var("TM_LOG").unwrap_or_else(|_| "info".into()))
        .with_ansi(false)
        .with_writer(writer)
        .init();
}

async fn run_agent(socket: std::path::PathBuf) {
    let setup = agent::start(&socket);
    logging(setup.writer.clone());
    let env = Env::read(0, "terminum");
    let home = config::home();
    let files = app::FileState::new(&Env { list_cache_mb: 32, ..env });
    let heard = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let line = heard.clone();
    agent::exit_with_stdin(move || line.store(true, std::sync::atomic::Ordering::Relaxed), || exit_with("ssh connection closed"));
    let bus = files.bus.clone();
    let used = move || heard.swap(false, std::sync::atomic::Ordering::Relaxed) || bus.subscribers() > 0;
    agent::exit_when_unused(used, || exit_with("no Mac connected for 90 s"));
    ops::NO_FINDER.store(true, std::sync::atomic::Ordering::Relaxed);
    tokio::spawn(page::upload::sweep_daily(home.join(page::upload::REMOTE_DIR)));   // this host's pastes (AC-36)
    tokio::spawn(async move {
        use tokio::signal::unix::{signal, SignalKind};
        let (mut term, mut hup) = (signal(SignalKind::terminate()).unwrap(), signal(SignalKind::hangup()).unwrap());
        tokio::select! { _ = term.recv() => {}, _ = hup.recv() => {} }
        exit_with("signal");
    });
    tracing::info!(event = "start", mode = "agent", agent_id = agent::AGENT_ID, pid = std::process::id());
    axum::serve(setup.listener, routes::agent(files, setup.token)).await.unwrap();
}

fn hook_command(args: &[String]) {
    // a coding agent's hook (AC-39): nothing else first, it runs on every tool call
    if args.get(1).map(String::as_str) == Some("hook") {
        std::process::exit(cli::hook::main(args.get(2).map_or("", String::as_str),
            args.get(3).map_or("", String::as_str)));
    }
    // Claude Code's status line (AC-168): as often as it redraws, nothing else first
    if args.get(1).map(String::as_str) == Some("statusline") {
        std::process::exit(cli::statusline::main(&args[2..]));
    }
}

/// Only the SSH helper links from this entry point. Keep the server and installer
/// unreachable so the linker can discard them and their embedded assets (AC-86).
pub fn helper() {
    let args: Vec<String> = std::env::args().collect();
    hook_command(&args);
    match args.get(1).map(String::as_str) {
        Some("--version") => println!("{}", config::build_id()),
        Some("--agent-id") => println!("{}", agent::AGENT_ID),
        Some("--agent") => {
            umask::private();
            runtime().block_on(run_agent(agent::socket_arg().unwrap()));
        }
        _ => std::process::exit(cli::helper(&args)),
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime")
}

pub fn main() {
    let args: Vec<String> = std::env::args().collect();
    hook_command(&args);
    if cli::wanted(&args) {
        std::process::exit(cli::main(&args));
    }
    if args.iter().any(|a| a == "--version") {
        println!("{}", config::build_id());
        return;
    }
    if args.iter().any(|a| a == "--agent-id") {
        println!("{}", agent::AGENT_ID);
        return;
    }
    runtime().block_on(serve());
}

/// The server (no argument, or `serve` as launchd's plist says), or `--agent` on a host.
async fn serve() {
    // what terminumd writes is the user's alone; terminals and Files' new entries keep the started umask (AC-09)
    umask::private();
    if let Some(socket) = agent::socket_arg() {
        return run_agent(socket).await;
    }
    let home = config::tm_home();
    if let Err(e) = relocate::rehearsal::confined(&home, |k| std::env::var_os(k)) {
        eprintln!("terminumd: {e}");
        std::process::exit(2);
    }
    let writer = logs::writer::Writer::start(home.join("logs/terminumd.log"), logs::DAEMON, Some(home.clone()))
        .unwrap_or_else(|e| { eprintln!("terminumd: cannot open diagnostic log: {e}"); std::process::exit(2) });
    logging(writer);
    let dir = config::app_dir();
    let looks = looks::Looks::load(&home);
    tasks::integration::set_trees(looks.settings.read().trees_dir());   // read once: a tree's place holds while terminumd runs (AC-317)
    let (port, socket, history) = {
        let s = looks.settings.read();
        (s.port, s.tmux_socket.clone(), s.tmux_history as usize)
    };
    let mut env = Env::read(port, &socket);
    let mut service = false;
    let listener = match activation::listener() {
        activation::Activation::Held(l) => { service = true; tokio::net::TcpListener::from_std(l).expect("launchd's socket") }
        activation::Activation::Unbound => sock::unbound(activation::unbound_message(env.port)),
        activation::Activation::NotLaunchd => sock::bind_port(&dir, env.port).await,
    };
    // launchd's port is the one served (and in /health) even when settings.json says another
    let held = listener.local_addr().map(|a| a.port()).unwrap_or(env.port);
    if held != env.port {
        tracing::warn!(event = "port.differs", settings = env.port, held, "launchd holds another port than settings.json: run terminum restart");
        env.port = held;
    }
    let cli = sock::bind(&dir);
    upkeep::clear_sockets(&dir);   // an earlier terminumd's tunnels' and links' (AC-316)
    panel_ws::raise_open_files();
    let conf = home.join("tmux.conf");
    if let Err(e) = tmux::conf::ensure(&conf, if history > 0 { history } else { tmux::conf::HISTORY_LIMIT }) {
        tracing::warn!(event = "tmux.conf", error = %e);
    }
    let tmux_bin = config::find_program("tmux", "TM_TMUX").unwrap_or_else(|| "tmux".into());
    let link = Link::Local { tmux: tmux_bin, socket: env.tmux_socket.clone(), conf };
    let cfg = Config { port: env.port, agent: false, service,
        history: env.history as i64, dir: dir.clone(), home: home.clone() };
    let app = build_app(cfg, &env, looks, link, &env.tmux_socket);
    hub::start(app.clone());
    agentmarks::import_notes(&mut app.bookmarks.lock(), &dir);   // 0.23's notes are agents' bookmarks now (AC-98)
    page::bookmarks::adopt(&app);   // a file before version 3: its bookmarks take their projects
    tracing::info!(event = "start", port = env.port, pid = std::process::id(), build = config::build_id(), socket = %env.tmux_socket);
    tokio::spawn(axum::serve(cli, sock::routes(app.clone()).into_make_service_with_connect_info::<roles::peer::Peer>()).into_future());
    let checked = app.clone();
    tokio::task::spawn_blocking(move || {
        checked.tasks.quick_check();
        if let Err(e) = tasks::files::sweep(&checked.tasks, &checked.cfg.dir, tasks::ops::now()) {
            tracing::warn!(event = "tasks.sweep", error = %e);
        }
    });
    hosts::sync(&app);
    attach::sync(&app);
    webaccess::apply(&app);
    dispatcher::taskrows::read_first(&app).await;      // before the first list: which rows are tasks' sessions (AC-305)
    tokio::spawn(manager::run(app.clone()));
    tokio::spawn(dispatcher::walking(app.clone()));
    tokio::spawn(reports::sweeping(app.clone()));
    tokio::spawn(dispatcher::supervisor_rounds::watch(app.clone()));
    tokio::spawn(supervisor::runtime::collect(app.clone()));
    tokio::spawn(supervisor::runtime::watch(app.clone()));
    tokio::spawn(supervisor::probes::run(app.clone()));
    tokio::spawn(supervisor::line::run(app.clone()));
    tokio::spawn(integrate::run(app.clone()));
    tokio::spawn(boss::run(app.clone()));   // the Bosses' seats (AC-318)
    tokio::spawn(idle_exit::run(app.clone()));   // idle agents' exit (AC-153)
    tokio::spawn(inputs::ticking(app.clone()));
    tokio::spawn(dispatcher::hearing(app.clone()));
    tokio::spawn(looks::follow(app.clone()));
    tokio::spawn(restore::follow(app.clone()));
    tokio::spawn(lastlines::follow(app.clone()));
    tokio::spawn(release::run(app.clone()));
    tokio::spawn(slow::watch_runtime());   // the workers' lag is said (AC-195)
    tokio::spawn(page::upload::sweep_daily(page::upload::local_dir()));   // pastes older than 7 days (AC-36)
    tokio::spawn(upkeep::daily(app.clone()));   // old store copies, idle project folders (AC-316)
    tokio::spawn(page::bookmarks::purge_daily(app.clone()));   // reminders resolved over 30 days ago (AC-91)
    let stopping = app.clone();
    tokio::spawn(async move {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
        // the user's own tmux windows get their size back, here and on hosts, all at once (AC-89);
        // the tmux control clients end with terminumd
        let releases = stopping.tmux.all().into_iter().flat_map(|server| {
            let only = server.only.lock().clone();
            let sessions: Vec<Option<String>> = match only {
                Some(_) if server.is_users() => vec![None],
                Some(list) => list.into_iter().map(Some).collect(),
                None => Vec::new(),
            };
            let app = stopping.clone();
            sessions.into_iter().map(move |s| {
                let (app, server) = (app.clone(), server.clone());
                async move { page::sizing::release(&app, &server, s.as_deref()).await }
            })
        }).collect::<Vec<_>>();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), futures_util::future::join_all(releases)).await;
        for server in stopping.tmux.all() {
            server.kill_clients();
        }
        page::unread::flush(&stopping);                // a mark shown is kept (AC-93)
        plans::flush(&stopping);                       // a plan is kept (AC-97)
        stopping.task_lines.save();                    // a notice that waits is kept (AC-209)
        let _ = stopping.store.flush();
        exit_with("signal");
    });
    let router = routes::pages(app);
    axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>()).await.unwrap();
}
