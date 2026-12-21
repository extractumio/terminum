// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! `~/.terminum/settings.json` (AC-19, AC-12, AC-13, AC-15; hosts records of AC-87): every key
//! optional with its documented default. A wrong value keeps the default for that key and says
//! so in a message the page shows as a toast; an unknown key is reported once; a file that does
//! not parse keeps every default. Writes (settings_save.rs) replace only the text of one key's
//! value, so the user's order, spacing and other keys stay as written. The JSON locator
//! (settings_locate.rs) also names the line of a bad value in the theme and hot keys files.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value, json};

#[path = "settings_save.rs"]
mod save;
pub use save::{save_hosts, save_key, save_object, save_value, write_atomic};
#[path = "settings_locate.rs"]
mod locator;
pub use locator::{line_of, locate, Seg};

/// Theme, settings and hot keys files larger than this are refused (spec: limits).
pub const MAX_BYTES: usize = 64 * 1024;
/// The page's port on 127.0.0.1: not iterm-enhancer's 8765, which people run beside it.
pub const DEFAULT_PORT: u16 = 48080;
const FILE: &str = "settings.json";
/// The most days of agentExitDays (AC-153): ten years.
pub const MAX_EXIT_DAYS: i64 = 3650;
/// Open tasks by agents a project holds before create_task is refused, and the highest agentOpenTasks
/// (terminum-kanban.md AC-115).
pub const DEFAULT_AGENT_OPEN_TASKS: i64 = 10_000;
pub const MAX_AGENT_OPEN_TASKS: i64 = 1_000_000;

/// The usage commands by default (AC-168): neither is a model call, so neither spends tokens; Claude Code's loads
/// none of the user's settings (hooks, plugins) and keeps no session.
pub const USAGE_CLAUDE: &str = "claude -p /usage --output-format json --no-session-persistence --strict-mcp-config --setting-sources local";
pub const USAGE_CODEX: &str = "codex app-server";
/// The longest usage command kept.
const MOST_USAGE_COMMAND: usize = 1000;

/// The usage commands of a file that names none: a test's private store (`config::test_store`) runs only what its
/// settings.json names, never the agents' own programs.
fn default_usage_commands() -> BTreeMap<String, String> {
    let (claude, codex) = if crate::config::test_store() { ("", "") } else { (USAGE_CLAUDE, USAGE_CODEX) };
    BTreeMap::from([("claude".to_string(), claude.to_string()), ("codex".to_string(), codex.to_string())])
}

/// What settings.json of an earlier version may hold that no longer does anything (AC-04).
const NO_LONGER: &str = "size, page.lines and page.screenMode are no longer used: the active page sizes the pane";

/// Theme rules (AC-12): by session name, by host name (`*`: any remote host), else `default`.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeRules {
    pub default: String,
    pub hosts: BTreeMap<String, String>,
    pub sessions: BTreeMap<String, String>,
}

/// What a browser with no choice of its own starts with (AC-19).
#[derive(Clone, Debug, PartialEq)]
pub struct PageSettings {
    pub text_size: u32,
    /// rendered Markdown's text size, px (widgets, Files, View)
    pub markdown_size: u32,
    pub widgets: bool,
    pub folds: bool,
    /// the terminal's color scheme, one of the page's by name, over every theme's colors (AC-12)
    pub color_scheme: Option<String>,
    /// the header and Files show the folder the pane's coding agent works in (AC-51)
    pub follow_agent: bool,
    /// the session list has the sessions Dispatcher runs tasks in (terminum-dispatcher.md AC-305)
    pub task_sessions: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub port: u16,
    pub tmux_socket: String,
    pub tmux_history: u32,
    pub restore: bool,
    /// lines kept of each session's end, to read after its tmux restarted (AC-96); 0: none
    pub last_lines: u32,
    pub themes: ThemeRules,
    pub page: PageSettings,
    pub auto_update_agents: bool,
    /// Host records as written (`ssh`, `files`, `helper`, `theme`): the hosts module judges them.
    pub hosts: Map<String, Value>,
    /// Sessions of the user's own tmux servers on this Mac, by socket (AC-89).
    pub attach: BTreeMap<String, Vec<String>>,
    /// Dispatcher's memory limits in GiB (AC-128), a project's over them; 0: off.
    pub memory_warn_gib: f64,
    pub memory_end_gib: f64,
    /// The General MIDI SoundFont MIDI files are rendered with (AC-64); None: ~/.terminum/soundfont.sf2.
    pub midi_soundfont: Option<String>,
    /// Where integration makes its trees, with their builds' caches (terminum-integration.md AC-317); None: in terminum's folder.
    pub integration_trees: Option<String>,
    /// Days a coding agent's pane may stay unopened before its agent is asked to exit (AC-153); 0: off.
    pub agent_exit_days: u32,
    /// Open tasks by agents a project may hold before create_task is refused (terminum-kanban.md AC-115).
    pub agent_open_tasks: i64,
    /// Each agent kind's usage command, a line for `sh -c` (terminum-dispatcher.md AC-168); empty: not asked.
    pub usage_commands: BTreeMap<String, String>,
    /// The kinds of AC-208's windows the user turned off (`terminum-agents.md`).
    pub agent_notices_off: Vec<String>,
    /// The messages of the last parse, for the page (`page_json`).
    pub messages: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            port: DEFAULT_PORT,
            tmux_socket: "terminum".into(),
            tmux_history: 12000,
            restore: true,
            last_lines: 300,
            themes: ThemeRules {
                default: "local".into(),
                hosts: BTreeMap::from([("*".to_string(), "remote".to_string())]),
                sessions: BTreeMap::new(),
            },
            page: PageSettings { text_size: 13, markdown_size: 14, widgets: true, folds: true, color_scheme: None, follow_agent: true, task_sessions: false },
            auto_update_agents: false,
            hosts: Map::new(),
            attach: BTreeMap::new(),
            memory_warn_gib: 4.0,
            memory_end_gib: 8.0,
            midi_soundfont: None,
            integration_trees: None,
            agent_exit_days: 0,
            agent_open_tasks: DEFAULT_AGENT_OPEN_TASKS,
            usage_commands: default_usage_commands(),
            agent_notices_off: Vec::new(),
            messages: Vec::new(),
        }
    }
}

/// Whether `p` may hold integration's trees: a folder below `/` or below the home folder, with no `.` or `..` part.
fn trees_path(p: &str) -> bool {
    let below = p.strip_prefix("~/").or_else(|| p.strip_prefix('/')).unwrap_or("");
    !below.is_empty() && below.trim_end_matches('/').split('/').all(|part| !matches!(part, "" | "." | ".."))
}

impl Settings {
    /// Where integration makes its trees, as a path; None: in terminum's folder.
    pub fn trees_dir(&self) -> Option<std::path::PathBuf> {
        self.integration_trees.as_deref().map(crate::tasks::integration::local_dir)
    }

    /// The `settings` message's body: the page defaults and what was wrong with the file.
    pub fn page_json(&self) -> Value {
        let p = &self.page;
        json!({"textSize": p.text_size, "markdownSize": p.markdown_size, "history": self.tmux_history, "lastLines": if self.restore { self.last_lines } else { 0 },
               "widgets": p.widgets, "folds": p.folds, "colorScheme": p.color_scheme, "followAgent": p.follow_agent, "taskSessions": p.task_sessions,
               "autoUpdateAgents": self.auto_update_agents, "agentExitDays": self.agent_exit_days, "agentNoticesOff": self.agent_notices_off, "messages": self.messages})
    }
}

/// A short name a person gives or reads (a color scheme's "Rosé Pine", a project's): 1–40
/// characters, none a control one or one that hides (termtext.rs `stray`).
pub fn is_short_name(s: &str) -> bool {
    (1..=40).contains(&s.chars().count()) && !s.chars().any(crate::termtext::stray)
}

/// A file name or a socket name: letters, digits, `-`, `_`, `.`, not starting with a dot.
pub fn is_name(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && !s.starts_with('.')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// serde_json's complaint in the words of the spec ("expected a value"), without its position.
pub fn syntax_message(e: &serde_json::Error) -> String {
    let full = e.to_string();
    let msg = full.rsplit_once(" at line ").map_or(full.as_str(), |(m, _)| m);
    if msg == "expected value" || msg == "key must be a string" {
        "expected a value".into()
    } else if msg.starts_with("EOF while parsing") {
        "the file ends too early".into()
    } else {
        msg.to_string()
    }
}

/// Messages without repeats, each prefixed with the file name.
#[derive(Default)]
struct Msgs(Vec<String>);

impl Msgs {
    fn bad(&mut self, what: impl AsRef<str>) {
        let m = format!("{FILE}: {}", what.as_ref());
        if !self.0.contains(&m) {
            self.0.push(m);
        }
    }
}

/// The members of an object setting; anything else is reported and yields none.
fn members<'a>(v: &'a Value, name: &str, m: &mut Msgs) -> Vec<(&'a str, &'a Value)> {
    match v {
        Value::Object(o) => o.iter().map(|(k, v)| (k.as_str(), v)).collect(),
        _ => {
            m.bad(format!("{name} must be an object"));
            Vec::new()
        }
    }
}

fn boolean(v: &Value, name: &str, slot: &mut bool, m: &mut Msgs) {
    match v.as_bool() {
        Some(b) => *slot = b,
        None => m.bad(format!("{name} must be true or false")),
    }
}

fn rules(v: &Value, name: &str, into: &mut BTreeMap<String, String>, m: &mut Msgs) {
    for (k, t) in members(v, name, m) {
        match t.as_str().filter(|t| is_name(t)) {
            Some(t) => {
                into.insert(k.to_string(), t.to_string());
            }
            None => m.bad(format!("{name}.{k} must be a theme name")),
        }
    }
}

/// Settings from the file's text, and what was wrong with it.
pub fn parse(text: &str) -> (Settings, Vec<String>) {
    let mut s = Settings::default();
    let mut m = Msgs::default();
    if text.len() > MAX_BYTES {
        m.bad("larger than 64 KB, not read");
    } else if !text.trim().is_empty() {
        match serde_json::from_str::<Value>(text) {
            Err(e) => m.bad(format!("line {}: {}", e.line().max(1), syntax_message(&e))),
            Ok(Value::Object(top)) => {
                for (k, v) in &top {
                    apply(&mut s, k, v, &mut m);
                }
            }
            Ok(_) => m.bad("expected an object"),
        }
    }
    if s.attach.remove(&s.tmux_socket).is_some() {
        m.bad(format!("attach.{} is terminum's own tmux server: its sessions are listed anyway", s.tmux_socket));
    }
    s.messages = m.0.clone();
    (s, m.0)
}

/// `dispatcher.usageCommands`: a line per agent kind, `""` for none; a kind left out keeps its default.
fn usage_commands(s: &mut Settings, v: &Value, m: &mut Msgs) {
    for (kind, line) in members(v, "dispatcher.usageCommands", m) {
        if !s.usage_commands.contains_key(kind) {
            m.bad(format!("unknown key dispatcher.usageCommands.{kind}: claude or codex"));
            continue;
        }
        match line.as_str().filter(|l| l.len() <= MOST_USAGE_COMMAND && !crate::termtext::has_control(l)) {
            Some(l) => _ = s.usage_commands.insert(kind.to_string(), l.trim().to_string()),
            None => m.bad(format!("dispatcher.usageCommands.{kind} must be one line of up to {MOST_USAGE_COMMAND} characters, \"\" for none")),
        }
    }
}

fn apply(s: &mut Settings, key: &str, v: &Value, m: &mut Msgs) {
    match key {
        "port" => match v.as_u64() {
            Some(p @ 1..=65535) => s.port = p as u16,
            _ => m.bad("port must be 1–65535"),
        },
        "midi" => {
            for (k, v) in members(v, "midi", m) {
                match k {
                    "soundfont" => match v.as_str().filter(|p| p.starts_with('/') || p.starts_with("~/")) {
                        Some(p) => s.midi_soundfont = Some(p.to_string()),
                        None => m.bad("midi.soundfont must be a file's path (/… or ~/…)"),
                    },
                    _ => m.bad(format!("unknown key midi.{k}")),
                }
            }
        }
        "integration" => {
            for (k, v) in members(v, "integration", m) {
                match k {
                    "trees" => match v.as_str().filter(|p| trees_path(p)) {
                        Some(p) => s.integration_trees = Some(p.to_string()),
                        None => m.bad("integration.trees must be a folder's path (/… or ~/…)"),
                    },
                    _ => m.bad(format!("unknown key integration.{k}")),
                }
            }
        }
        "tmux" => {
            for (k, v) in members(v, "tmux", m) {
                match k {
                    "socket" => match v.as_str().filter(|n| is_name(n)) {
                        Some(n) => s.tmux_socket = n.to_string(),
                        None => m.bad("tmux.socket must be a name of letters, digits, -, _ or ."),
                    },
                    "history" => match v.as_u64() {
                        Some(n @ 1000..=1_000_000) => s.tmux_history = n as u32,
                        _ => m.bad("tmux.history must be 1000–1000000"),
                    },
                    _ => m.bad(format!("unknown key tmux.{k}")),
                }
            }
        }
        "size" => m.bad(NO_LONGER),
        "restore" => boolean(v, "restore", &mut s.restore, m),
        "dispatcher" => {
            let (mut warn, mut end) = (s.memory_warn_gib, s.memory_end_gib);
            for (k, v) in members(v, "dispatcher", m) {
                if k == "usageCommands" {
                    usage_commands(s, v, m);
                    continue;
                }
                match (k, v.as_f64().filter(|n| *n >= 0.0)) {
                    ("memoryWarnGiB", Some(n)) => warn = n,
                    ("memoryEndGiB", Some(n)) => end = n,
                    ("memoryWarnGiB" | "memoryEndGiB", None) => m.bad(format!("dispatcher.{k} must be a number of GiB, 0 for off")),
                    _ => m.bad(format!("unknown key dispatcher.{k}")),
                }
            }
            if end > 0.0 && warn > end {
                m.bad("dispatcher.memoryWarnGiB is above memoryEndGiB");
            } else {
                (s.memory_warn_gib, s.memory_end_gib) = (warn, end);
            }
        }
        // less than a day turns it off, as the menu's 0 does (AC-153)
        "agentExitDays" => match v.as_i64() {
            Some(n @ ..=MAX_EXIT_DAYS) => s.agent_exit_days = n.max(0) as u32,
            _ => m.bad(format!("agentExitDays must be a whole number of days up to {MAX_EXIT_DAYS}, 0 for off")),
        },
        "agentNoticesOff" => match v.as_array().map(|a| a.iter().map(|k| k.as_str().filter(|k| crate::agentnotice::KINDS.contains(k))).collect::<Option<Vec<_>>>()) {
            Some(Some(kinds)) => s.agent_notices_off = kinds.into_iter().map(str::to_string).collect(),
            _ => m.bad(format!("agentNoticesOff must be a list of {}", crate::agentnotice::KINDS.join(", "))),
        },
        "agentOpenTasks" => match v.as_i64() {
            Some(n @ 1..=MAX_AGENT_OPEN_TASKS) => s.agent_open_tasks = n,
            _ => m.bad(format!("agentOpenTasks must be a whole number of 1–{MAX_AGENT_OPEN_TASKS}")),
        },
        "lastLines" => match v.as_u64() {
            Some(n @ 0..=2000) => s.last_lines = n as u32,
            _ => m.bad("lastLines must be 0–2000"),
        },
        "themes" => {
            for (k, v) in members(v, "themes", m) {
                match k {
                    "default" => match v.as_str().filter(|t| is_name(t)) {
                        Some(t) => s.themes.default = t.to_string(),
                        None => m.bad("themes.default must be a theme name"),
                    },
                    "hosts" => rules(v, "themes.hosts", &mut s.themes.hosts, m),
                    "sessions" => rules(v, "themes.sessions", &mut s.themes.sessions, m),
                    _ => m.bad(format!("unknown key themes.{k}")),
                }
            }
        }
        "page" => {
            for (k, v) in members(v, "page", m) {
                let p = &mut s.page;
                match k {
                    "textSize" => match v.as_f64().filter(|n| n.fract() == 0.0 && (8.0..=40.0).contains(n)) {
                        Some(n) => p.text_size = n as u32,
                        None => m.bad("page.textSize must be 8–40"),
                    },
                    "lines" | "screenMode" => m.bad(NO_LONGER),
                    "markdownSize" => match v.as_f64().filter(|n| n.fract() == 0.0 && (10.0..=32.0).contains(n)) {
                        Some(n) => p.markdown_size = n as u32,
                        None => m.bad("page.markdownSize must be 10–32"),
                    },
                    "colorScheme" => match v {
                        Value::Null => p.color_scheme = None,
                        Value::String(n) if is_short_name(n) => p.color_scheme = Some(n.clone()),
                        _ => m.bad("page.colorScheme must be a color scheme's name"),
                    },
                    "widgets" => boolean(v, "page.widgets", &mut p.widgets, m),
                    "folds" => boolean(v, "page.folds", &mut p.folds, m),
                    "followAgent" => boolean(v, "page.followAgent", &mut p.follow_agent, m),
                    "taskSessions" => boolean(v, "page.taskSessions", &mut p.task_sessions, m),
                    _ => m.bad(format!("unknown key page.{k}")),
                }
            }
        }
        "autoUpdateAgents" => boolean(v, key, &mut s.auto_update_agents, m),
        "hosts" => match v {
            Value::Object(o) => {
                s.hosts = o.clone();
                // a host's attached sessions (AC-89): names tmux takes, never its `terminum`
                for (name, rec) in s.hosts.iter_mut() {
                    crate::hosts::deployment::check_target(rec);
                    let Some(list) = rec.get("attach") else { continue };
                    let ok = list.as_array().is_some_and(|a| a.iter().all(|n| n.as_str().is_some_and(|n| n != "terminum" && crate::tmux::args::check_session_name(n).is_ok())));
                    if !ok {
                        m.bad(format!("hosts.{name}.attach must be a list of tmux session names (not terminum)"));
                        if let Some(o) = rec.as_object_mut() {
                            o.remove("attach");
                        }
                    }
                }
            }
            Value::Null => {}
            _ => m.bad("hosts must be an object"),
        },
        "attach" => {
            for (socket, v) in members(v, "attach", m) {
                let names: Option<Vec<String>> = v.as_array().and_then(|a| a.iter().map(|n| n.as_str().and_then(|n| crate::tmux::args::check_session_name(n).ok())).collect());
                match names {
                    Some(n) if is_name(socket) => { s.attach.insert(socket.to_string(), n); }
                    _ => m.bad(format!("attach.{socket} must be a list of tmux session names, under a socket name")),
                }
            }
        }
        _ => m.bad(format!("unknown key {key}")),
    }
}

/// A user's file of terminum (settings, hot keys, a theme): None when it is missing, why not
/// when it is larger than 64 KB or cannot be read.
pub fn read_capped(path: &Path) -> Result<Option<String>, String> {
    match fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Ok(md) if md.len() > MAX_BYTES as u64 => return Err("larger than 64 KB, not read".into()),
        _ => {}
    }
    fs::read_to_string(path).map(Some).map_err(|e| format!("cannot be read: {e}"))
}

/// The file at `path`: defaults when it is missing; a file that cannot be read says so.
pub fn load(path: &Path) -> (Settings, Vec<String>) {
    match read_capped(path) {
        Ok(None) => (Settings::default(), Vec::new()),
        Ok(Some(text)) => parse(&text),
        Err(why) => {
            let s = Settings { messages: vec![format!("{FILE}: {why}")], ..Settings::default() };
            let m = s.messages.clone();
            (s, m)
        }
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
