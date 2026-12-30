// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What runs under a pane, on this Mac or over a host's link (`terminum-dispatcher.md` AC-128, AC-130):
//! one `ps` a walk, never arguments beyond a program's name; which of them an agent left running, `boss/expected/` says.
//! Signals go by pid and start time read just before, deepest first, the pane's own shell spared; never by name or pattern.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use crate::app::Shared;
use crate::process::seconds;
use crate::tmux::Server;

/// CPU seconds in a beat over which an agent's tree counts as active (§9 Activity, AS-127).
const CPU_ACTIVE: f64 = 3.0;

/// Whether processes that had used `was` seconds of processor a beat ago, and `now` since, worked meanwhile.
pub(crate) fn worked(was: f64, now: f64) -> bool {
    now - was >= CPU_ACTIVE / super::scale() as f64
}

/// How long a `ps` or `kill` is waited for: past it, nothing is known of that machine this walk.
const WAIT: Duration = Duration::from_secs(12);
const PS: [&str; 3] = ["ps", "-Ao", "pid=,ppid=,pgid=,uid=,stat=,time=,rss=,etime=,lstart=,comm="];
/// The words before a program's name, which may hold spaces: `lstart` alone is five.
const WORDS: usize = 13;

#[derive(Clone, Debug)]
pub struct Proc {
    pub pid: String,
    /// its process group's
    pub group: String,
    /// its user's number
    pub user: String,
    /// its program's, the path's last part; what a program calls itself is data
    pub name: String,
    /// it ended, and its parent has not asked how
    pub ended: bool,
    /// CPU seconds so far
    pub cpu: f64,
    pub rss_kib: u64,
    /// seconds it has run
    pub age: u64,
    pub start: String,
}

/// Children by parent.
pub type Tree = HashMap<String, Vec<Proc>>;

/// What runs under a pane's root.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Under {
    pub any: bool,
    pub cpu: f64,
    pub rss_kib: u64,
    /// the oldest of them: the agent's running time
    pub age: u64,
}

impl Under {
    pub fn gib(&self) -> f64 {
        self.rss_kib as f64 / 1_048_576.0
    }
}

/// `ps`'s lines; what is not of its shape (a `ps` that took other options) makes no row.
pub fn parse(out: &str) -> Tree {
    let mut tree = Tree::new();
    for line in out.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() > WORDS {
            let name = f[WORDS..].join(" ");
            let name = name.rsplit('/').find(|part| !part.is_empty()).unwrap_or(&name).to_string();
            tree.entry(f[1].to_string()).or_default().push(Proc { pid: f[0].to_string(), group: f[2].to_string(), user: f[3].to_string(), name, ended: f[4].starts_with('Z'),
                cpu: seconds(f[5]), rss_kib: f[6].parse().unwrap_or(0), age: seconds(f[7]) as u64, start: f[8..WORDS].join(" ") });
        }
    }
    tree
}

/// What runs under `root`, parents before their children.
pub(crate) fn descendants<'t>(tree: &'t Tree, root: &str) -> Vec<&'t Proc> {
    let (mut found, mut stack) = (Vec::new(), vec![root.to_string()]);
    while let Some(p) = stack.pop() {
        for kid in tree.get(&p).into_iter().flatten() {
            found.push(kid);
            stack.push(kid.pid.clone());
        }
    }
    found
}

pub fn under(tree: &Tree, root: &str) -> Under {
    descendants(tree, root).into_iter().fold(Under::default(), |sum, p| Under { any: true, cpu: sum.cpu + p.cpu, rss_kib: sum.rss_kib + p.rss_kib, age: sum.age.max(p.age) })
}

/// `words` run on `server`'s machine, within WAIT: on this Mac, or by one ssh command with its recipe.
async fn run(app: &Shared, server: &Server, words: &[&str]) -> Option<String> {
    if !server.is_local() {
        let recipe = crate::hosts::recipe_of(app, &server.name)?;
        return crate::hosts::tunnel::ssh(&recipe, &["-o", "ControlPath=none"], &words.join(" "), None, WAIT).await.ok();
    }
    let mut c = tokio::process::Command::new(words[0]);
    c.args(&words[1..]).stdin(std::process::Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(WAIT, c.output()).await.ok()?.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Whether `dir` is a folder on `server`'s machine (`terminum.md` AC-92): tmux opens a window in its home
/// folder, saying nothing, when the one asked is not there. `None`: the host did not answer.
pub async fn is_folder(app: &Shared, server: &Server, dir: &str) -> Option<bool> {
    let path = crate::tasks::folder::folder_in(&server.home_folder().await?, dir);
    if server.is_local() {
        // off the async workers: a stale mount can hang
        return crate::http::off(move || Ok(std::path::Path::new(&path).is_dir())).await.ok();
    }
    let out = run(app, server, &["test", "-d", &crate::tmux::layout::sh(&path), "&&", "echo", YES, "||", "echo", NO]).await?;
    // what the host's rc files print comes before
    out.lines().rev().find_map(|l| match l.trim() { YES => Some(true), NO => Some(false), _ => None })
}

const YES: &str = "tm-folder-yes";
const NO: &str = "tm-folder-no";

/// One `ps` of `server`'s machine; none: nothing is known.
pub async fn read(app: &Shared, server: &Server) -> Option<Tree> {
    run(app, server, &PS).await.map(|o| parse(&o))
}

/// Whether each of `ps`'s lines `out` is a process with its program's name: of a listing with another line, nothing says that
/// one it does not show has ended.
fn whole(out: &str) -> bool {
    let number = |f: &str| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit());
    let mut lines = out.lines().filter(|line| !line.trim().is_empty()).peekable();
    lines.peek().is_some() && lines.all(|line| {
        let f: Vec<&str> = line.split_whitespace().collect();
        f.len() > WORDS && f[..4].iter().all(|f| number(f)) && f[7].contains(':')
    })
}

/// One `ps` of `server`'s machine as `read`, but none unless it is whole.
pub(crate) async fn read_whole(app: &Shared, server: &Server) -> Option<Tree> {
    run(app, server, &PS).await.filter(|o| whole(o)).map(|o| parse(&o))
}

/// A real pid: what `kill` may be given (0 would be the caller's own group, 1 is never ours).
fn is_pid(pid: &str) -> bool {
    pid.bytes().all(|b| b.is_ascii_digit()) && pid.parse::<u32>().is_ok_and(|p| p > 1)
}

async fn signal(app: &Shared, server: &Server, name: &str, pids: &[String]) {
    let pids: Vec<&str> = pids.iter().map(String::as_str).filter(|p| is_pid(p)).collect();
    if !pids.is_empty() {
        let mut words = vec!["kill", name];
        words.extend(pids);
        let _ = run(app, server, &words).await;
    }
}

/// What runs under `root`, deepest first, with each one's start time: what an end signals (AC-126). `Err`: `ps` did not answer.
pub async fn under_root(app: &Shared, server: &Server, root: &str) -> Result<Vec<(String, String)>, String> {
    if !is_pid(root) {
        return Err(format!("{root} is no pane's process"));
    }
    let tree = read(app, server).await.ok_or("ps did not answer")?;
    Ok(descendants(&tree, root).into_iter().rev().map(|p| (p.pid.clone(), p.start.clone())).collect())
}

/// SIGTERM to `targets` (`under_root`'s).
pub async fn term(app: &Shared, server: &Server, targets: &[(String, String)]) {
    signal(app, server, "-TERM", &targets.iter().map(|t| t.0.clone()).collect::<Vec<_>>()).await;
}

/// After `grace`, SIGKILL to those of `targets` still under `root` with the same pid and start time (AC-126).
pub async fn kill_left(app: &Shared, server: &Arc<Server>, root: &str, targets: &[(String, String)], grace: Duration) {
    tokio::time::sleep(grace).await;
    if let Some(now) = read(app, server).await {
        let still: Vec<(String, String)> = descendants(&now, root).into_iter().map(|p| (p.pid.clone(), p.start.clone())).collect();
        signal(app, server, "-KILL", &targets.iter().filter(|t| still.contains(t)).map(|t| t.0.clone()).collect::<Vec<_>>()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "Thu Oct  8 16:17:25 2026";

    /// `ps`'s line for a process of group 9 and user 501.
    fn row(pid: u32, parent: u32, time: &str, rss: u32, age: &str) -> String {
        format!("  {pid} {parent} 9 501 S+ {time} {rss} {age} {START} /usr/bin/python3\n")
    }

    #[test]
    fn ac128_a_tree_sums_what_runs_under_its_root() {
        let t = parse(&[row(10, 1, "0:03.50", 100, "01:00"), row(11, 10, "1:00.00", 2000, "1-00:00:10"), row(12, 11, "0:00.25", 300, "00:05"), row(20, 1, "0:09.00", 999, "00:01")].concat());
        assert_eq!(under(&t, "1").rss_kib, 100 + 2000 + 300 + 999);
        let u = under(&t, "10");
        assert!(u.any);
        assert_eq!(u.rss_kib, 2300);
        assert!((u.cpu - 60.25).abs() < 0.01, "{}", u.cpu);
        assert_eq!(u.age, 86410, "the oldest: days too");
        assert_eq!(under(&t, "12"), Under::default(), "nothing under it: only its shell remains");
    }

    #[test]
    fn ac126_a_parent_comes_before_its_children_and_its_start_is_kept() {
        let t = parse(&[row(11, 10, "0:01", 1, "00:05"), row(12, 11, "0:01", 1, "00:05")].concat());
        let order: Vec<&str> = descendants(&t, "10").iter().map(|p| p.pid.as_str()).collect();
        assert_eq!(order, ["11", "12"], "reversed for signals: deepest first");
        assert_eq!(descendants(&t, "10")[0].start, "Thu Oct 8 16:17:25 2026");
    }

    #[test]
    fn ac332_a_process_has_its_program_s_name_its_group_and_its_user() {
        let app = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
        let t = parse(&format!("  7 1 7 501 S 0:01 1 00:05 {START} {app}\n  8 1 7 0 Z+ 0:01 1 00:05 {START} -zsh\n  9 1 7 501 S 0:01 1 00:05 {START}\n"));
        let all: Vec<[&str; 4]> = t["1"].iter().map(|p| [p.pid.as_str(), p.group.as_str(), p.user.as_str(), p.name.as_str()]).collect();
        assert_eq!(all, [["7", "7", "501", "Google Chrome"], ["8", "7", "0", "-zsh"]], "a line of another shape makes none");
        assert_eq!((t["1"][0].start.as_str(), t["1"][0].ended, t["1"][1].ended), ("Thu Oct 8 16:17:25 2026", false, true));
    }

    #[test]
    fn ac332_a_listing_with_a_line_that_is_no_process_says_nothing_of_what_ended() {
        let row = |pid: &str, age: &str| format!("  {pid} 1 7 501 S 0:01 1 {age} {START} python3 run.py\n");
        assert!(whole(&(row("7", "00:05") + "\n" + &row("8", "2-00:00:05"))));
        for other in [String::new(), "\n".into(), format!("  9 1 7 501 S 0:01 1 00:05 {START}\n"), "  9 1 7 501\n".into(), row("PID", "00:05"), row("9", "5"),
            "ps: this system's ps was built with none of these options, see its manual page there\n".into()] {
            assert!(!whole(&(other.clone() + if other.trim().is_empty() { "" } else { "  7 1 7 501 S 0:01 1 00:05 Thu Oct  8 16:17:25 2026 python3\n" })), "{other:?}");
        }
    }

    #[test]
    fn ac126_only_a_real_pid_is_signalled() {
        assert!(is_pid("4321"));
        for not in ["0", "1", "", "-1", "12 34", "1;rm", "$(x)"] {
            assert!(!is_pid(not), "{not}");
        }
    }
}
