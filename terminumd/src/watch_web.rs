// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The web app's Files panels (AC-53) show panes that are usually not the focused one, under
//! workspace keys of their own: `web:` + the JSON array `[host, key]` (host "" for this Mac),
//! so neither part needs escaping. Their folders are watched as well as the focused pane's,
//! for as long as a web panel used them recently.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::app::Shared;
use crate::watcher;
use crate::workspace::Pane;

/// A web panel that has not read or written its workspace for this long is not watched.
const KEEP: Duration = Duration::from_secs(15 * 60);
/// At most this many web panes are watched; a new one replaces the one used longest ago.
const MOST: usize = 16;
const PREFIX: &str = "web:";

pub fn is_web(key: &str) -> bool {
    key.starts_with(PREFIX)
}

/// The host of a web pane's files, or None for this Mac (or a key that is not a web pane's).
pub fn host_of(key: &str) -> Option<String> {
    let [host, _]: [String; 2] = serde_json::from_str(key.strip_prefix(PREFIX)?).ok()?;
    Some(host).filter(|h| !h.is_empty())
}

#[derive(Default)]
pub struct WebPanes {
    panels: Mutex<HashMap<String, Instant>>,
    views: Mutex<HashMap<u64, View>>,
    pending: AtomicUsize,
}

/// Each socket replaces only its own list. An explicit empty host means this Mac.
#[derive(serde::Deserialize, PartialEq)]
pub struct View {
    host: String,
    files: Vec<String>,
}

const VIEWS: usize = 64;
const FILES: usize = 64;

/// A View leaves no saved state. Dropping its socket (including a cancelled handler) removes its paths.
pub struct Subscription {
    app: Shared,
    id: u64,
}

impl Subscription {
    pub fn new(app: &Shared) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        Self { app: app.clone(), id: NEXT.fetch_add(1, Ordering::Relaxed) }
    }

    pub fn replace(&self, view: View) -> Result<(), &'static str> {
        if view.files.len() > FILES || view.files.iter().any(|p| p.contains('\0') || crate::http::abs(p).is_err()) {
            return Err("View needs up to 64 absolute file paths to follow changes.");
        }
        let mut views = self.app.web_panes.views.lock();
        if view.files.is_empty() {
            if views.remove(&self.id).is_none() { return Ok(()); }
        } else {
            if views.get(&self.id) == Some(&view) { return Ok(()); }
            if views.len() >= VIEWS && !views.contains_key(&self.id) {
                return Err("64 Views already follow changes. Close one and reload this View.");
            }
            views.insert(self.id, view);
        }
        drop(views);
        self.app.refresh_watch();
        Ok(())
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if self.app.web_panes.views.lock().remove(&self.id).is_some() {
            self.app.refresh_watch();
        }
    }
}

impl WebPanes {
    /// A panel used `key`; true when it is a web pane that was not watched yet.
    pub fn touch(&self, key: &str) -> bool {
        if !is_web(key) {
            return false;
        }
        let mut g = self.panels.lock();
        let new = g.insert(key.to_string(), Instant::now()).is_none();
        if g.len() > MOST {
            let oldest = g.iter().min_by_key(|(_, at)| **at).map(|(k, _)| k.clone());
            g.remove(&oldest.unwrap_or_default());
        }
        new
    }

    pub fn keys(&self) -> Vec<String> {
        let mut g = self.panels.lock();
        g.retain(|_, at| at.elapsed() < KEEP);
        g.keys().cloned().collect()
    }
}

impl crate::app::App {
    /// One worker applies plans in order. A burst needs only the latest snapshot. Installing a
    /// native watch can block, particularly on a mounted drive.
    pub fn refresh_watch(self: &Shared) {
        if self.web_panes.pending.fetch_add(1, Ordering::AcqRel) != 0 { return; }
        let app = self.clone();
        tokio::task::spawn_blocking(move || loop {
            let count = app.web_panes.pending.load(Ordering::Acquire);
            let panes = app.web_panes.keys().into_iter()
                .map(|k| (host_of(&k), app.store.get(&k, None))).collect();
            let (mut local, mut remote) = plan(panes);
            for v in app.web_panes.views.lock().values() {
                if v.host.is_empty() {
                    local.extend(watcher::wanted("", &[], v.files.iter().cloned()));
                } else {
                    remote.entry(v.host.clone()).or_default().files.extend_from_slice(&v.files);
                }
            }
            crate::remote::watch(&app.remotes, remote);
            if let Some(w) = &app.files.watcher { w.set(local); }
            if app.web_panes.pending.fetch_sub(count, Ordering::AcqRel) == count { break; }
        });
    }
}

/// What one host's agent watches: one root, then more folders and the open files.
#[derive(Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RemoteWatch {
    pub root: String,
    #[serde(default)]
    pub expanded: Vec<String>,
    #[serde(default)]
    pub files: Vec<String>,
}

/// The folders to watch here and per host, for panes given with their host (None: this Mac).
pub fn plan(panes: Vec<(Option<String>, Pane)>) -> (watcher::Paths, HashMap<String, RemoteWatch>) {
    let mut local = watcher::Paths::default();
    let mut remote: HashMap<String, RemoteWatch> = HashMap::new();
    for (host, p) in panes {
        let root = if p.browse.is_empty() { p.root } else { p.browse };
        let files = p.tabs.into_iter().map(|t| t.path);
        let Some(h) = host else {
            local.extend(watcher::wanted(&root, &p.expanded, files));
            continue;
        };
        let w = remote.entry(h).or_default();
        if w.root.is_empty() { w.root = root } else if !root.is_empty() { w.expanded.push(root) }
        w.expanded.extend(p.expanded);
        w.files.extend(files);
    }
    (local, remote)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Tab;

    fn pane(root: &str, expanded: &[&str], tabs: &[&str]) -> Pane {
        Pane { root: root.into(), expanded: expanded.iter().map(|s| s.to_string()).collect(),
            tabs: tabs.iter().map(|t| Tab { path: t.to_string(), view: "auto".into() }).collect(), ..Default::default() }
    }

    #[test]
    fn hosts_come_only_from_a_web_key() {
        // a host key is ssh arguments, which may hold slashes and spaces
        assert_eq!(host_of(r#"web:["-i /k/id devbox.example","tmux:devbox:/tmp/s:%1"]"#).as_deref(), Some("-i /k/id devbox.example"));
        assert_eq!(host_of(r#"web:["","w0t0p0:ABC"]"#), None);
        assert_eq!(host_of("web:not json"), None);
        assert_eq!(host_of(r#"["devbox","k"]"#), None);
        assert!(is_web(r#"web:["","k"]"#) && !is_web("w0t0p0:ABC"));
    }

    #[test]
    fn web_panes_are_watched_beside_the_focused_one() {
        // Roots, expanded folders and open-file parents are tracked separately from files.
        let base = crate::testutil::temp_root().join(format!("fbd-watch-web-{}", std::process::id()));
        for d in ["a/src", "b", "c"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        let at = |p: &str| base.join(p).to_string_lossy().into_owned();
        let (local, remote) = plan(vec![
            (None, pane(&at("a"), &[&at("a/src")], &[])),
            (None, pane(&at("b"), &[], &[&at("c/x.md")])),
            (Some("devbox.example".into()), pane("/home/alex", &["/home/alex/p"], &["/home/alex/r.txt"])),
        ]);
        for p in ["a", "a/src", "b", "c"] {
            assert!(local.dirs.contains(&base.join(p)), "{p}");
        }
        assert_eq!(local.files, std::collections::HashSet::from([base.join("c/x.md")]));
        std::fs::remove_dir_all(&base).unwrap();
        assert_eq!(remote["devbox.example"], RemoteWatch { root: "/home/alex".into(),
            expanded: vec!["/home/alex/p".into()], files: vec!["/home/alex/r.txt".into()] });
    }

    #[test]
    fn a_second_pane_on_a_host_adds_its_root_as_a_folder() {
        let (_, remote) = plan(vec![(Some("devbox.example".into()), pane("/home/alex/a", &[], &[])),
            (Some("devbox.example".into()), pane("/home/alex/b", &[], &[]))]);
        assert_eq!(remote["devbox.example"].root, "/home/alex/a");
        assert_eq!(remote["devbox.example"].expanded, vec!["/home/alex/b".to_string()]);
    }

    #[test]
    fn ac275_a_chosen_folder_is_watched_in_the_panes_place() {
        let chosen = |root: &str, browse: &str| Pane { browse: browse.into(), ..pane(root, &[], &[]) };
        let (_, remote) = plan(vec![(Some("devbox.example".into()), chosen("/home/alex/a", "/var/log")),
            (Some("devbox.example".into()), chosen("/home/alex/b", ""))]);
        assert_eq!(remote["devbox.example"].root, "/var/log");
        assert_eq!(remote["devbox.example"].expanded, vec!["/home/alex/b".to_string()]);
    }

    #[tokio::test]
    async fn ac61_one_subscription_per_socket_with_no_workspace_or_cross_host_fallback() {
        let (root, app) = crate::testutil::app("view-watch");
        let file = root.join("open.txt").to_string_lossy().to_string();
        let view = || View { host: String::new(), files: vec![file.clone()] };
        let one = Subscription::new(&app);
        let two = Subscription::new(&app);
        one.replace(view()).unwrap();
        two.replace(View { host: "devbox.example".into(), files: vec![file.clone()] }).unwrap();
        assert_eq!(app.web_panes.views.lock().len(), 2);
        assert!(serde_json::from_str::<View>(r#"{"files":["/a"]}"#).is_err());
        assert!(one.replace(View { files: vec!["/a/../b".into()], ..view() }).is_err());
        assert!(one.replace(View { files: vec![file.clone(); FILES + 1], ..view() }).is_err());
        assert_eq!(app.web_panes.views.lock()[&one.id].files, std::slice::from_ref(&file));
        one.replace(View { files: vec![], ..view() }).unwrap();
        drop(one);
        assert_eq!(app.web_panes.views.lock()[&two.id].host, "devbox.example");
        drop(two);
        assert!(app.web_panes.views.lock().is_empty());
        assert_eq!(app.store.len(), 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn ac61_one_view_cannot_evict_another_and_a_close_frees_capacity() {
        let (root, app) = crate::testutil::app("view-cap");
        let mut sockets = Vec::new();
        let view = || View { host: "devbox.example".into(), files: vec!["/a/b".into()] };
        for _ in 0..VIEWS {
            let socket = Subscription::new(&app);
            socket.replace(view()).unwrap();
            sockets.push(socket);
        }
        let extra = Subscription::new(&app);
        assert!(extra.replace(view()).is_err());
        sockets.pop();
        extra.replace(view()).unwrap();
        assert_eq!(app.web_panes.views.lock().len(), VIEWS);
        drop((extra, sockets));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_web_keys_are_tracked() {
        let w = WebPanes::default();
        assert!(w.touch(r#"web:["","ID"]"#));
        assert!(!w.touch(r#"web:["","ID"]"#));
        assert!(!w.touch("w0t0p0:ID"));
        assert_eq!(w.keys(), vec![r#"web:["","ID"]"#.to_string()]);
    }

    #[test]
    fn a_signed_in_browser_cannot_grow_the_watch_without_end() {
        let w = WebPanes::default();
        for i in 0..40 {
            w.touch(&format!(r#"web:["","K{i}"]"#));
        }
        assert_eq!(w.keys().len(), MOST);
        assert!(w.keys().contains(&r#"web:["","K39"]"#.to_string()), "the newest stays");
    }
}
