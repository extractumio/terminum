// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Unit-test helpers: a private tmux server (never the user's) that goes away with the test,
//! also when an assertion fails, and the scratch folder of the whole test process.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

/// Where every test's files go: `tm-unit-<pid>` in the temporary folder, removed when this process
/// exits, after failed and panicked tests too (spec AC-102). A process-wide folder rather than a
/// guard per test: helpers hand out plain paths into their folders (`fresh_dir(x).join(y)`).
pub fn temp_root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    extern "C" fn remove() {
        if let Some(root) = ROOT.get() {
            let _ = std::fs::remove_dir_all(root);
        }
    }
    ROOT.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("tm-unit-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        // SAFETY: registers a function that takes nothing and touches only its own static
        unsafe { libc::atexit(remove) };
        root
    })
}

/// Whether the tmux on PATH is at least `want` (major, minor): 3.4 types `send-keys S-Enter` as
/// text and writes `$` in a window name as `\$`; 3.8 keeps a window name's `\` as `\\`.
pub fn tmux_at_least(want: (u32, u32)) -> bool {
    let v = Command::new("tmux").arg("-V").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    v.strip_prefix("tmux ").and_then(crate::tmux::version::number).is_some_and(|n| n >= want)
}

pub struct Tmux {
    /// `-L` name: `tm-test-<name>-<pid>`
    pub socket: String,
    /// a scratch folder of its own, removed with it
    pub dir: PathBuf,
}

impl Tmux {
    /// A server whose session "main" (`cols`×`rows`) runs `cmd`; None when tmux is missing.
    pub fn start(name: &str, (cols, rows): (u16, u16), cmd: &str) -> Option<Tmux> {
        if Command::new("tmux").arg("-V").output().is_err() {
            eprintln!("skipped: tmux is not on PATH");
            return None;
        }
        let socket = format!("tm-test-{name}-{}", std::process::id());
        let dir = temp_root().join(&socket);
        std::fs::create_dir_all(&dir).unwrap();
        let s = Tmux { dir: std::fs::canonicalize(&dir).unwrap(), socket };
        let out = s.tmux(&["new-session", "-d", "-s", "main", "-x", &cols.to_string(), "-y", &rows.to_string(), cmd]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        Some(s)
    }

    pub fn tmux(&self, args: &[&str]) -> Output {
        Command::new("tmux").args(["-u", "-L", &self.socket, "-f", "/dev/null"]).args(args).output().expect("tmux runs")
    }

    /// The output of a command that must succeed.
    pub fn read(&self, args: &[&str]) -> String {
        let out = self.tmux(args);
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    /// Runs `lines` through tmux's command parser, as the control client sends them.
    pub fn source(&self, lines: &[String]) {
        let file = self.dir.join("cmds.conf");
        std::fs::write(&file, lines.join("\n") + "\n").unwrap();
        self.read(&["source-file", file.to_str().unwrap()]);
    }
}

/// An empty folder `tm-<name>-<pid>` under `temp_root` for one test.
pub fn fresh_dir(name: &str) -> PathBuf {
    let dir = temp_root().join(format!("tm-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runs `body` while a thread of its own repeats `again`. However `body` ends, a failed assertion too, the thread is told
/// to stop and is joined, so the failure is shown at once.
pub fn meanwhile<T>(mut again: impl FnMut() + Send, body: impl FnOnce() -> T) -> T {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    struct Stop<'a>(&'a AtomicBool);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            self.0.store(true, Relaxed);
        }
    }
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| while !stop.load(Relaxed) { again() });
        let _stop = Stop(&stop);
        body()
    })
}

impl Drop for Tmux {
    fn drop(&mut self) {
        let _ = self.tmux(&["kill-server"]);
        // where tmux puts `-L` sockets (also when a test killed the server itself)
        let base = std::env::var("TMUX_TMPDIR").ok().filter(|d| !d.is_empty()).unwrap_or_else(|| "/tmp".into());
        // SAFETY: getuid has no preconditions
        let _ = std::fs::remove_file(PathBuf::from(base).join(format!("tmux-{}", unsafe { libc::getuid() })).join(&self.socket));
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// An app over fresh folders (no tmux server is started): (its root, removed by the test; the app).
pub fn app(tag: &str) -> (PathBuf, crate::app::Shared) {
    let link = crate::tmux::server::Link::Local { tmux: "unused".into(), socket: format!("tm-test-{tag}"), conf: "/dev/null".into() };
    app_linked(tag, link)
}

/// `app` whose terminum tmux is reached by `link` (a test's own server).
pub fn app_linked(tag: &str, link: crate::tmux::server::Link) -> (PathBuf, crate::app::Shared) {
    built(tag, link, true)
}

/// `app` with a tasks' store of its own, as the Mac's terminumd has one.
pub fn app_with_tasks(tag: &str) -> (PathBuf, crate::app::Shared) {
    let link = crate::tmux::server::Link::Local { tmux: "unused".into(), socket: format!("tm-test-{tag}"), conf: "/dev/null".into() };
    built(tag, link, false)
}

fn built(tag: &str, link: crate::tmux::server::Link, agent: bool) -> (PathBuf, crate::app::Shared) {
    let root = fresh_dir(tag);
    let (home, dir) = (root.join("home"), root.join("state"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let env = crate::config::Env { port: 0, tmux_socket: format!("tm-test-{tag}"), history: 1000,
        text_max: 1 << 20, list_cache_mb: 1, ttl_days: 1, roots: root.display().to_string() };
    let cfg = crate::app::Config { port: 0, agent, service: false,
        history: 1000, dir, home: home.clone() };
    let socket = match &link { crate::tmux::server::Link::Local { socket, .. } => socket.clone(), _ => env.tmux_socket.clone() };
    let app = crate::build_app(cfg, &env, crate::looks::Looks::load(&home), link, &socket);
    (root, app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scratch_folder_goes_with_the_process_also_after_a_panic() {
        if std::env::var_os("TM_TEST_SCRATCH_PANIC").is_some() {
            std::fs::write(fresh_dir("panics").join("f"), "").unwrap();
            println!("root={}", temp_root().display());
            panic!("on purpose");
        }
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "testutil::tests::the_scratch_folder_goes_with_the_process_also_after_a_panic", "--nocapture"])
            .env("TM_TEST_SCRATCH_PANIC", "1").output().unwrap();
        assert!(!out.status.success(), "the child's test panics");
        let text = String::from_utf8_lossy(&out.stdout);
        let root = text.split("root=").nth(1).and_then(|t| t.lines().next()).expect("it says where");
        assert_ne!(Path::new(root), temp_root());
        assert!(!Path::new(root).exists(), "{root} stayed");
    }
}

/// What `tracing` writes on this thread while its guard lives (a current-thread test's tasks too).
#[derive(Clone, Default)]
pub struct Logs(std::sync::Arc<parking_lot::Mutex<Vec<u8>>>);

impl Logs {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock()).into_owned()
    }
}

impl std::io::Write for Logs {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub fn logs() -> (Logs, tracing::subscriber::DefaultGuard) {
    // nobody's: while one subscriber alone lives, tracing asks only the thread that meets a log line first, and a test
    // without one there would silence that line here
    static ANOTHER: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    ANOTHER.get_or_init(|| tracing::Dispatch::new(tracing_subscriber::fmt().with_writer(std::io::sink).finish()));
    let logs = Logs::default();
    let to = logs.clone();
    let sub = tracing_subscriber::fmt().with_ansi(false).with_writer(move || to.clone()).finish();
    (logs, tracing::subscriber::set_default(sub))
}

/// AC-201. Migrate one empty private database per test process. Closing its only
/// connection checkpoints the WAL before any fixture copies the main file.
/// Store creation, upgrade, corruption and recovery tests still start from scratch.
pub fn fresh_store_path(name: &str) -> PathBuf {
    static EMPTY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    let template = EMPTY.get_or_init(|| {
        let path = fresh_dir("empty-store").join("kanban.sqlite");
        let store = crate::tasks::store::Store::open(path.clone());
        assert_eq!(store.problem(), None);
        drop(store);
        path
    });
    let path = fresh_dir(name).join("kanban.sqlite");
    std::fs::copy(template, &path).unwrap();
    path
}

#[test]
#[should_panic(expected = "the body's own words")]
fn ac102_a_thread_beside_a_failed_body_ends_and_the_failure_is_shown() {
    meanwhile(std::thread::yield_now, || panic!("the body's own words"));
}
