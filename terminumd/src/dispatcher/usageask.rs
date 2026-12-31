// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Each agent kind's usage command (`terminum-dispatcher.md` AC-168): a line the user may change in settings.json
//! (`dispatcher.usageCommands`), run on this Mac, and over ssh on a host (AC-292), to read the
//! kind's subscription windows without a model call:
//! when terminumd starts or the line changes, every RUNNING_EVERY while a run of that kind has an open task or its
//! last ask failed, as soon as one of its tasks ends, else every IDLE_EVERY (and only that when its account has no
//! subscription limits); only on a machine where a pool agent of the kind starts or the list shows a session of it
//! (`where_asked`), and where the list alone says so, every IDLE_EVERY, a failure too. Its numbers
//! alone are kept, as a session's are, in the store's `meta` table.

use std::collections::{BTreeMap, HashMap};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use parking_lot::Mutex;
use rusqlite::{OptionalExtension, Transaction};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};

use super::subscriptions::{Last, Readings, Via, Window};
use super::{runs, store, usageread};
use crate::app::Shared;
use crate::tasks::ops::{self, sql};

/// How often a kind is asked while a run of it works on a task or its last ask failed, and otherwise.
const RUNNING_EVERY: i64 = 600;
const IDLE_EVERY: i64 = 3600;
/// The least time between two asks of a kind: tasks ending one after another ask once.
const LEAST_GAP: i64 = 60;
/// The longest a usage command may take, the most of its output read, and of its error output kept.
const MOST_TIME: Duration = Duration::from_secs(60);
const MOST_OUT: u64 = 1 << 20;
const MOST_ERRORS: usize = 4096;
/// The `meta` key the last readings are kept under.
const KEY: &str = "subscriptions";

/// What is known of asking each kind; a restart asks anew.
#[derive(Default)]
pub struct Asking {
    /// by (host, kind), "" for this Mac (AC-292)
    kinds: Mutex<BTreeMap<(String, String), Kind>>,
    /// the store's readings were read: none is saved before, so none read is lost
    loaded: AtomicBool,
}

#[derive(Default)]
struct Kind {
    /// when it was last asked
    asked: Option<i64>,
    /// its command runs now
    busy: bool,
    /// a task of it ended since it was last asked
    ended: bool,
    /// its live runs' open tasks at the last beat, by run
    open: HashMap<String, usize>,
    /// the command it was last asked by: a changed one asks at once
    line: String,
}

/// Whether a kind last asked at `asked` is due at `now`: often while a run of it works or its last ask failed,
/// soon after one of its tasks ended.
fn due(asked: Option<i64>, now: i64, often: bool, ended: bool) -> bool {
    let Some(asked) = asked else { return true };
    let gap = now - asked;
    gap >= LEAST_GAP && (ended || gap >= if often { RUNNING_EVERY } else { IDLE_EVERY })
}

/// Whether a task ended since the last beat: a run that had open tasks has fewer, or is gone.
fn ended(was: &HashMap<String, usize>, now: &HashMap<String, usize>) -> bool {
    was.iter().filter(|(_, n)| **n > 0).any(|(run, n)| now.get(run).is_none_or(|m| m < n))
}

impl Kind {
    /// A beat at `now` with its live runs' `open` tasks, its command `line` if any, how its `last` ask ended, and
    /// whether a `pool` agent of it starts on its machine (else the list alone shows a session of it, AC-292, and no
    /// run waits for its reading: a failure there is asked again as a reading is): whether to ask it now, marked
    /// busy then.
    fn step(&mut self, open: HashMap<String, usize>, line: Option<&str>, last: Last, pool: bool, now: i64) -> bool {
        let was = std::mem::replace(&mut self.open, open);
        // kept until an ask starts: a task that ends during an ask, or too soon after one, is asked for later
        self.ended |= ended(&was, &self.open);
        let Some(line) = line else { return false };
        let asked = self.asked.filter(|_| self.line == line);
        let working = self.open.values().any(|n| *n > 0);
        let (often, soon) = match last {
            Last::NoLimits => (false, false),
            Last::Failed => (pool, self.ended),
            Last::Read => (working, self.ended),
        };
        if self.busy || !due(asked, now, often, soon) {
            return false;
        }
        (self.busy, self.ended, self.asked, self.line) = (true, false, Some(now), line.to_string());
        true
    }
}

/// A kind's ask under way on a machine: its end, a panic too, frees it.
struct Busy(Shared, (String, String));

impl Drop for Busy {
    fn drop(&mut self) {
        if let Some(k) = self.0.dispatcher.asking.kinds.lock().get_mut(&self.1) {
            k.busy = false;
        }
    }
}

/// The store's readings into `readings`.
fn load(tx: &Transaction, readings: &Readings) -> Result<(), String> {
    let kept: Option<String> = tx.query_row("SELECT value FROM meta WHERE key = ?1", [KEY], |r| r.get(0)).optional().map_err(sql)?;
    if let Some(Ok(v)) = kept.map(|t| serde_json::from_str::<Value>(&t)) {
        readings.load(&v);
    }
    Ok(())
}

/// The readings the store keeps, for who judges from the store alone (the Supervisor's queries and its replay).
pub(crate) fn kept(tx: &Transaction) -> Result<Readings, String> {
    let readings = Readings::default();
    load(tx, &readings)?;
    Ok(readings)
}

/// Keeps `readings`. An account read for the first time, or whose having limits changed, is news to every Supervisor: it
/// judges dollars by that (terminum-supervisor.md AC-213).
pub(crate) fn save(tx: &Transaction, readings: &Readings) -> Result<(), String> {
    if kept(tx)?.limited() != readings.limited() {
        tx.execute("INSERT INTO supervisor_changes (project, source, source_id)
            SELECT project, 'subscriptions', 'limits' FROM project_supervisor WHERE enabled = 1", []).map_err(sql)?;
    }
    tx.execute("INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)", [KEY, &readings.kept().to_string()]).map(drop).map_err(sql)
}

/// The store's readings into `readings`, once, before any is saved (`loaded`).
fn load_once(tx: &Transaction, loaded: &AtomicBool, readings: &Readings) -> Result<(), String> {
    if !loaded.load(Ordering::SeqCst) {
        load(tx, readings)?;
        loaded.store(true, Ordering::SeqCst);
    }
    Ok(())
}

/// Where each kind is asked (AC-292), by machine ("" for this Mac) and kind: true where a pool agent of it starts
/// (`pool`), false where the session list (`layout`) alone shows a session of it.
fn where_asked(pool: Vec<(String, String)>, layout: &Value) -> BTreeMap<(String, String), bool> {
    let listed = crate::page::marks::layout_rows(layout)
        .filter_map(|row| Some((row["host"].as_str().unwrap_or("").to_string(), crate::tmux::hookstate::agent(row["agent"].as_str()?)?.to_string())));
    listed.map(|pair| (pair, false)).chain(pool.into_iter().map(|pair| (pair, true))).collect()
}

/// Whether `host`'s ("": this Mac's) session list is read: its link up and its last list whole.
fn list_read(app: &Shared, host: &str) -> bool {
    let server = if host.is_empty() { Some(app.tmux.local.clone()) } else { app.tmux.host(host) };
    server.is_some_and(|s| s.connected() && s.list.with_told(|t| t.is_some_and(|t| t.ok)))
}

/// Each walk's beat: asks every kind that is due, on this Mac and on each host, where a pool agent of it starts or the
/// list shows a session of it (AC-292), each in a task of its own; the walk does not wait for them.
pub async fn beat(app: &Shared) {
    let a = app.clone();
    let Ok((pairs, live)) = store(app, move |tx| {
        load_once(tx, &a.dispatcher.asking.loaded, &a.dispatcher.subscriptions)?;
        let pairs = ops::rows(tx, "SELECT DISTINCT coalesce(host, ''), kind FROM agents", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        let open = format!("SELECT r.id, coalesce(r.host, ''), r.kind, (SELECT count(*) FROM run_tasks m JOIN tasks x ON x.id = m.task WHERE m.run = r.id AND x.status NOT IN ('DONE', 'FAILED'))
                            FROM runs r WHERE {}", runs::STILL);
        Ok((pairs, ops::rows(tx, &open, [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)? as usize)))?))
    }).await else { return };
    let now = ops::now();
    let pairs = where_asked(pairs, &app.layout.read());
    // a kind no longer asked on a machine says so (AC-304); one whose list is not read now is not judged
    if app.dispatcher.subscriptions.asked(|host| list_read(app, host), |pair| pairs.contains_key(pair)) {
        tell(app);
    }
    for ((host, kind), pool) in pairs {
        // a host's: only while its link is up, by the recipe terminumd holds it with
        let recipe = if host.is_empty() { None } else {
            let Some(r) = crate::hosts::recipe_of(app, &host).filter(|_| app.tmux.host(&host).is_some_and(|s| s.connected())) else { continue };
            Some(r)
        };
        let open: HashMap<String, usize> = live.iter().filter(|(_, h, k, _)| *h == host && *k == kind).map(|(run, _, _, n)| (run.clone(), *n)).collect();
        let line = app.looks.settings.read().usage_commands.get(&kind).filter(|l| !l.is_empty()).cloned();
        let last = app.dispatcher.subscriptions.last(&host, &kind);
        let slot = (host.clone(), kind.clone());
        if !app.dispatcher.asking.kinds.lock().entry(slot.clone()).or_default().step(open, line.as_deref(), last, pool, now) {
            continue;
        }
        let (busy, line) = (Busy(app.clone(), slot), line.unwrap_or_default());
        tokio::spawn(async move {
            let app = busy.0.clone();
            let mut got = ask_where(&recipe, &host, &kind, &line).await;
            // Claude Code with no meters to say: its second question, a word to its smallest model (usageread.rs)
            if let (Ok(none), Some(ping)) = (&got, usageread::claude_ping(&kind, &line)) && none.is_empty() {
                got = ask_where(&recipe, &host, &kind, &ping).await;
            }
            drop(busy);
            let at = ops::now();
            match got {
                Ok(windows) if windows.is_empty() => {
                    // no subscription: said once when it begins, not at each ask
                    if app.dispatcher.subscriptions.no_limits(&host, &kind, at) {
                        tracing::info!(event = "dispatcher.usage.no_limits", kind = %kind, host = %host, "its account has no subscription limits");
                        told(&app);
                    }
                }
                Ok(windows) => {
                    if app.dispatcher.subscriptions.heard(&host, &kind, windows, at, Via::Usage) {
                        told(&app);
                    }
                }
                Err(why) => {
                    tracing::warn!(event = "dispatcher.usage", kind = %kind, host = %host, error = %why);
                    app.dispatcher.subscriptions.failed(&host, &kind, why, at);
                    tell(&app);   // a failure is not kept: nothing to save
                }
            }
        });
    }
}

/// `kind`'s `line` asked on this Mac, or on `host` over its `recipe`.
async fn ask_where(recipe: &Option<Vec<String>>, host: &str, kind: &str, line: &str) -> Result<Vec<Window>, String> {
    match recipe {
        None => ask(kind, line, &crate::config::app_dir().join("usage"), MOST_TIME).await,
        Some(r) => ask_on(r, host, kind, line, MOST_TIME).await,
    }
}

/// Pages are told the readings as they are.
fn tell(app: &Shared) {
    app.pages.tell(&json!({"t": "subscriptions", "subscriptions": app.dispatcher.subscriptions.shown()}).to_string());
}

/// A reading changed: pages are told at once, and the store keeps the readings, as they are when it writes.
pub fn told(app: &Shared) {
    tell(app);
    let app = app.clone();
    tokio::spawn(async move {
        let a = app.clone();
        let saved = store(&app, move |tx| {
            let (asking, readings) = (&a.dispatcher.asking, &a.dispatcher.subscriptions);
            load_once(tx, &asking.loaded, readings)?;
            save(tx, readings)
        }).await;
        if let Err(e) = saved {
            tracing::warn!(event = "dispatcher.usage.save", error = %e);
        }
    });
}

/// The PATH a usage command gets: terminumd's, then the folders the agents' installers use (launchd's is short).
fn path() -> String {
    let home = crate::config::home().display().to_string();
    let mut dirs: Vec<String> = std::env::var("PATH").unwrap_or_default().split(':').filter(|d| !d.is_empty()).map(str::to_string).collect();
    for known in crate::hosts::agentsinstall::KNOWN.map(|d| d.replace("$HOME", &home)) {
        // one `*` (nvm's node versions): each folder it stands for
        let found: Vec<String> = match known.split_once("/*/") {
            Some((parent, tail)) => std::fs::read_dir(parent).into_iter().flatten().flatten().map(|e| format!("{}/{tail}", e.path().display())).collect(),
            None => vec![known],
        };
        dirs.extend(found.into_iter().filter(|d| !d.contains('*')));
    }
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs.join(":")
}

/// Runs `kind`'s usage command `line` through `sh -c`, in folder `dir` (one of its own), outside tmux, its process
/// group ended once it answered or after `most`; its windows, or why there are none.
pub async fn ask(kind: &str, line: &str, dir: &std::path::Path, most: Duration) -> Result<Vec<Window>, String> {
    tokio::fs::create_dir_all(dir).await.map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    let mut cmd = tokio::process::Command::new("/bin/sh");
    cmd.arg("-c").arg(line).current_dir(dir).env("PATH", path()).env_remove("TMUX").env_remove("TMUX_PANE");
    asked(kind, cmd, most, "terminumd's PATH").await
}

/// The same on `host`, over its `recipe` (AC-292): ssh starts the line in the user's login shell there, in
/// ~/.terminum/usage, so it reads that machine's account; ssh's end ends it (its input closes, its output's reader goes).
pub async fn ask_on(recipe: &[String], host: &str, kind: &str, line: &str, most: Duration) -> Result<Vec<Window>, String> {
    let mut cmd = crate::hosts::ssh_command(crate::hosts::ssh_bin(), recipe, &["-o", "ControlPath=none"]);
    let script = format!("mkdir -p ~/.terminum/usage && cd ~/.terminum/usage && exec \"${{SHELL:-/bin/sh}}\" -lc {}", crate::tmux::layout::sh(line));
    crate::hosts::recipe::with_command(&mut cmd, recipe, &script);
    asked(kind, cmd, most, &format!("{host}'s login PATH")).await
}

/// Runs `cmd`, a kind's usage command, to its answer: `on` names where its program is looked for.
async fn asked(kind: &str, mut cmd: tokio::process::Command, most: Duration, on: &str) -> Result<Vec<Window>, String> {
    let codex = kind == "codex";
    cmd.stdin(if codex { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped())
        .process_group(0).kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| format!("cannot start its command: {e}"))?;
    let group = child.id().map(|p| p as libc::pid_t);
    // its error output read all along, its start kept: a full pipe would stop it before it answers
    let mut stderr = child.stderr.take().expect("piped");
    let errors = tokio::spawn(async move {
        let (mut kept, mut buf) = (Vec::new(), [0u8; 4096]);
        while let Ok(n @ 1..) = stderr.read(&mut buf).await {
            let room = MOST_ERRORS - kept.len();
            kept.extend_from_slice(&buf[..n.min(room)]);
        }
        String::from_utf8_lossy(&kept).into_owned()
    });
    let out = child.stdout.take().expect("piped");
    let mut input = child.stdin.take();
    let got = tokio::time::timeout(most, async {
        match input.as_mut() {
            Some(input) => codex_answer(input, out).await,
            None => claude_text(out).await,
        }
    }).await;
    drop(input);
    // a failure's exit code says why, and an answer of no windows is no state when it ended in failure: a moment
    // to end by itself; then what is left of its group goes
    let wait = match &got {
        Ok(Err(_)) => true,
        Ok(Ok(w)) => w.is_empty(),
        Err(_) => false,
    };
    let status = if wait { tokio::time::timeout(Duration::from_secs(2), child.wait()).await.ok().and_then(Result::ok) } else { None };
    end(&mut child, group).await;
    let errors = tokio::time::timeout(Duration::from_secs(1), errors).await.ok().and_then(Result::ok).unwrap_or_default();
    match got {
        Ok(Ok(w)) if w.is_empty() && status.is_some_and(|s| !s.success()) => {
            Err(failed(status.and_then(|s| s.code()), &errors, "it ended in failure after its answer".into(), on))
        }
        Ok(Ok(w)) => Ok(w),
        Ok(Err(why)) => Err(failed(status.and_then(|s| s.code()), &errors, why, on)),
        Err(_) => Err(format!("no answer in {} s", most.as_secs_f64())),
    }
}

/// `codex app-server`'s answer: the question written while its input is open, its output read up to the answer.
async fn codex_answer(input: &mut ChildStdin, out: ChildStdout) -> Result<Vec<Window>, String> {
    input.write_all(usageread::CODEX_ASK.as_bytes()).await.map_err(|e| format!("its input closed: {e}"))?;
    let mut lines = BufReader::new(out.take(MOST_OUT)).lines();
    while let Ok(Some(l)) = lines.next_line().await {
        if let Ok(v) = serde_json::from_str::<Value>(&l) && v["id"] == 2 && v.get("method").is_none() {
            return usageread::of_codex(&v);
        }
    }
    Err("it ended without an answer".into())
}

/// `claude -p /usage`'s whole output, read.
async fn claude_text(out: ChildStdout) -> Result<Vec<Window>, String> {
    let mut text = String::new();
    BufReader::new(out.take(MOST_OUT)).read_to_string(&mut text).await.map_err(|e| format!("its output: {e}"))?;
    usageread::of_claude(&text)
}

/// Its process group ended, all of it at once (a failure's leader was waited for above: the group's number stays
/// its own while any of it lives, and pids are not reused within seconds).
async fn end(child: &mut Child, group: Option<libc::pid_t>) {
    if let Some(g) = group {
        // SAFETY: killpg has no preconditions; `g` is the group made for this command
        unsafe { libc::killpg(g, libc::SIGKILL) };
    }
    let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
}

/// Why a usage command gave no windows: its exit and its error output's first line when it failed, else `why`.
fn failed(code: Option<i32>, errors: &str, why: String, on: &str) -> String {
    match (code, crate::termtext::first_line(errors, 160)) {
        (Some(127), _) => format!("its program was not found on {on}: set dispatcher.usageCommands with its full path"),
        (Some(code), Some(line)) if code != 0 => format!("it ended with exit {code}: {line}"),
        (Some(code), None) if code != 0 => format!("it ended with exit {code}"),
        _ => why,
    }
}

#[cfg(test)]
#[path = "usageask_tests.rs"]
mod tests;
