// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The shared state of one terminumd: configuration, the Files backend (listings, ops,
//! workspaces, watcher, remote agents), the tmux servers, the pages, sign-ins and settings.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::Instant;

use parking_lot::{Mutex, RwLock};

use crate::events::Bus;
use crate::files::Roots;
use crate::listing::Cache;
use crate::watcher::Watcher;
use crate::workspace::Store;

pub struct Config {
    pub port: u16,
    /// Test fixture without persistent tasks. The SSH helper uses FileState alone.
    pub agent: bool,
    /// started by the service manager (its socket came from launchd or systemd): on macOS,
    /// macOS asks for terminumd itself (AC-08)
    pub service: bool,
    /// lines a page may load (TM_HISTORY)
    pub history: i64,
    /// the private state folder (TM_APP_DIR)
    pub dir: PathBuf,
    /// ~/.terminum (TM_HOME)
    pub home: PathBuf,
}

/// Shared by the browser's file routes and the standalone SSH helper.
pub struct FileState {
    pub started: Instant,
    pub text_max: u64,
    pub bus: Bus,
    pub cache: Arc<Cache>,
    pub roots: Roots,
    pub watcher: Option<Arc<Watcher>>,
}

pub type Files = Arc<FileState>;

impl FileState {
    pub fn new(env: &crate::config::Env) -> Files {
        let bus = Bus::new();
        let cache = Cache::new(env.list_cache_mb << 20);
        let watcher = Watcher::start(cache.clone(), bus.clone()).inspect_err(|e| tracing::warn!(event = "watch.unavailable", error = %e)).ok();
        Arc::new(Self { started: Instant::now(), text_max: env.text_max, roots: Roots::parse(&env.roots), bus, cache, watcher })
    }

    /// A change made through a panel: tell every panel now, without waiting for FSEvents.
    pub fn changed(&self, dirs: &[PathBuf], files: &[PathBuf], moved: &[(PathBuf, PathBuf)]) {
        crate::events::publish_change(&self.cache, &self.bus, dirs, files, moved);
    }
}

pub struct App {
    pub cfg: Config,
    pub files: Files,
    pub store: Arc<Store>,
    pub remotes: crate::remote::Remotes,
    pub web_panes: crate::watch_web::WebPanes,
    pub denied: AtomicU64,
    pub tmux: crate::tmux::Tmux,
    pub pages: crate::page::Pages,
    /// the list as last sent (`layout` groups), shared by every page
    pub layout: RwLock<serde_json::Value>,
    /// each host's files offer as last announced (`Event::Host` when it changes)
    pub offers: Mutex<std::collections::HashMap<String, serde_json::Value>>,
    /// why the local server cannot be used (tmux missing), shown instead of the list
    pub tmux_problem: Mutex<Option<String>>,
    /// every server's list must be read again
    pub dirty: Arc<tokio::sync::Notify>,
    /// tmux said a server's list changed: that server's is read again (lists.rs)
    pub changed: Arc<tokio::sync::Notify>,
    /// one telling of the list at a time; no read holds it
    pub refreshing: tokio::sync::Mutex<()>,
    /// the last workspace inventory (AC-71)
    pub inventory_at: Mutex<Option<Instant>>,
    /// coding agents' states by pane key (AC-39)
    pub agent_states: Mutex<crate::tmux::agentstate::States>,
    /// what coding agents' hooks said about their panes (AC-39)
    pub hooks: crate::tmux::hookstate::Hooks,
    /// the messages and commands sent, per project (AC-90)
    pub sent: crate::sent::Sent,
    /// everything written into a pane, by whom (AC-147)
    pub inputs: crate::inputs::Inputs,
    /// who sized which window (AC-13)
    pub sizes: crate::page::sizing::Sizes,
    /// settings, themes, hot keys, custom.css (AC-12, AC-18, AC-19)
    pub looks: crate::looks::Looks,
    /// sign-ins and the password (AC-09)
    pub signins: crate::auth::signin::Signins,
    pub web: crate::webaccess::Web,
    /// remote hosts and their files agents (AC-81–AC-87)
    pub hosts: crate::hosts::Hosts,
    pub tunnels: crate::hosts::tunnel::Tunnels,
    /// each host's helper gate: what copies or removes its helper, one at a time (AC-83, AC-99)
    pub helper_turns: crate::hosts::turns::Turns,
    /// each host's agents link (links.rs)
    #[allow(dead_code)] // started and stopped by the host tunnel (the next round)
    pub links: crate::links::Links,
    /// reboot restore (AC-15)
    pub restore: crate::restore::Restore,
    /// the latency trace's file (AC-38)
    pub recorder: Arc<crate::page::trace::Recorder>,
    /// bookmarks (AC-33)
    pub bookmarks: Mutex<crate::page::bookmarks::Store>,
    /// named groups of sessions in the list (AC-92)
    pub projects: Mutex<crate::page::projects::Projects>,
    pub projects_untold: Arc<std::sync::atomic::AtomicBool>,
    /// the tasks' store (terminum-kanban.md AC-119)
    pub tasks: Arc<crate::tasks::store::Store>,
    /// Dispatcher's words waiting for a pane's next hook
    pub task_lines: crate::tasks::tell::Lines,
    pub dispatcher: crate::dispatcher::Dispatcher,
    /// the projects' Bosses' seats (terminum-boss.md AC-318)
    pub boss: crate::boss::Boss,
    pub supervisor: crate::supervisor::runtime::Runtime,
    pub task_marks: crate::tasks::marks::Marks,
    /// panes whose agent ended a turn nobody has looked at since (AC-93)
    pub unread: Mutex<crate::page::unread::Marks>,
    /// turn ends read from the screen, waiting to stay so (AC-91, AC-93)
    pub turns: crate::page::turns::Turns,
    /// the panes' session plans (AC-97)
    pub plans: crate::plans::Plans,
}

pub type Shared = Arc<App>;

impl App {
    /// Watch what the pages show: the Files panels' roots, expanded folders and open tabs,
    /// here or through a host's agent.
    pub fn refresh_watch(&self) {
        let panes = self.web_panes.keys().into_iter().map(|k| (crate::watch_web::host_of(&k), self.store.get(&k, None))).collect();
        let (local, remote) = crate::watch_web::plan(panes);
        for (h, r) in remote {
            crate::remote::watch(&self.remotes, &h, r.root, r.expanded, r.files);
        }
        if let Some(w) = &self.files.watcher {
            w.set(local);
        }
    }
}
