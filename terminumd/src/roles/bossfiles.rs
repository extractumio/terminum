// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss reads its project's text files (`terminum-boss.md` AC-331): a listing, a file's lines, a search with no index.
//! A file is opened first and judged by where the opened one really lies; nothing here writes.

use std::collections::VecDeque;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde_json::{json, Value};

use super::bossasked::{data, kept};
use super::{arg, opt, Actor};
use crate::app::Shared;
use crate::sent::redact_lines;
use crate::tasks::api::store;
use crate::transcript::ask::{BYTES, TIME};
use crate::transcript::lines::Budget;
use crate::transcript::matcher::{near, Matcher};
use crate::transcript::place::{self, Opened, Refused};

const ROWS: usize = crate::listing::PAGE_MAX;
const LINES: usize = 400;
const HITS: usize = 50;
/// A file longer than this, or not text, is told by its kind and size alone.
const MOST: u64 = 5 << 20;
/// The characters of a line, and of an answer's lines together.
const LINE: usize = 2000;
const ANSWER: usize = 60_000;
/// How many of the folders passed over a search names.
const NAMED: usize = 10;

const OUTSIDE: &str = "Outside the project's folder.";
const SECRET: &str = "Not read: a secret's file.";
const CHANGED: &str = "The file changed: read it again.";
const CLOSED: &str = "Not read: an agent's own folder, or terminum's.";

/// What of this machine the Boss of one project reads.
struct Root {
    /// the project's folder, resolved
    dir: PathBuf,
    /// the agents' own folders and terminum's: they hold every project's sessions
    closed: Vec<PathBuf>,
}

/// Whether a file of this name holds a secret by the name's shape, its case aside.
fn secret_name(path: &Path) -> bool {
    let of = |p: Option<&std::ffi::OsStr>| p.map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let name = of(path.file_name());
    let ends = |all: &[&str]| all.iter().any(|e| name.ends_with(e));
    ends(&[".env", ".pem", ".key", ".p12", ".pfx", ".jks", ".tfvars"])
        || [".env.", "credentials", "secrets"].iter().any(|b| name.starts_with(b))
        || [".envrc", ".netrc", ".npmrc", ".pypirc", ".pgpass", ".git-credentials"].contains(&name.as_str())
        || (name.starts_with("id_") && !name.ends_with(".pub"))
        || (name.starts_with("settings") && name.ends_with(".json") && [".claude", ".codex"].contains(&of(path.parent().and_then(Path::file_name)).as_str()))
}

/// Whether `path` is, or lies under, a repository's or an ssh client's own folder.
fn under_secret(path: &Path) -> bool {
    path.components().any(|c| matches!(c, Component::Normal(n) if [".git", ".ssh"].iter().any(|s| n.eq_ignore_ascii_case(s))))
}

impl Root {
    fn new(dir: &Path, closed: Vec<PathBuf>) -> Result<Root, String> {
        let dir = fs::canonicalize(dir).map_err(|e| format!("The project's folder cannot be read: {e}"))?;
        let home = fs::canonicalize(crate::config::home()).unwrap_or_else(|_| crate::config::home());
        if home.starts_with(&dir) {
            return Err("Not read: the project's folder is your home folder, or holds it.".into());
        }
        Ok(Root { dir, closed })
    }

    /// Whether what `given` names, really `real`, is the Boss's to read: both names are judged.
    fn judged(&self, given: &str, real: &Path) -> Result<(), String> {
        let Ok(inside) = real.strip_prefix(&self.dir) else { return Err(OUTSIDE.into()) };
        let given = Path::new(given);
        // an absolute path's folders above the project's are not the Boss's words
        let given = given.strip_prefix(&self.dir).unwrap_or(given);
        if [given, inside].into_iter().any(|p| under_secret(p) || (secret_name(p) && !real.is_dir())) {
            return Err(SECRET.into());
        }
        if self.closed.iter().any(|c| real.starts_with(c)) { Err(CLOSED.into()) } else { Ok(()) }
    }

    /// The file or folder `given` names, from the project's folder: where it really is.
    fn real(&self, given: &str) -> Result<PathBuf, String> {
        match fs::canonicalize(self.dir.join(given)) {
            Ok(real) => self.judged(given, &real).map(|()| real),
            // said alike whatever is there: nothing outside is told to be, or not to be
            Err(e) => {
                let near = crate::files::resolved(&self.dir.join(given)).unwrap_or_default();
                self.judged(given, &near)?;
                Err(format!("{given}: {}", if e.kind() == std::io::ErrorKind::NotFound { "there is no such file".into() } else { e.to_string() }))
            }
        }
    }

    /// Opens the regular file `given` names.
    fn open(&self, given: &str) -> Result<Opened, String> {
        let real = self.real(given)?;
        if real.is_dir() {
            return Err(format!("{given} is a folder: list_files lists it."));
        }
        place::open(&self.dir.join(given), |real| self.judged(given, real).is_ok()).map_err(|e| match e {
            Refused::Gone => format!("{given}: there is no such file"),
            Refused::Outside => self.judged(given, &fs::canonicalize(self.dir.join(given)).unwrap_or_default()).err().unwrap_or_else(|| OUTSIDE.into()),
            Refused::Unread(e) => format!("{given}: {e}"),
        })
    }

    /// `real` as an answer names it: from the project's folder on.
    fn shown(&self, real: &Path) -> String {
        real.strip_prefix(&self.dir).unwrap_or(real).to_string_lossy().into_owned()
    }
}

/// The project's folder and what of this machine is closed to its Boss.
async fn root(app: &Shared, actor: &Actor) -> Result<Root, String> {
    let dir = app.projects.lock().by_id(&actor.project).filter(|p| p.host.is_none()).map(|p| p.dir.clone()).filter(|d| !d.is_empty());
    let dir = crate::tasks::integration::local_dir(&dir.ok_or("The project has no folder on this machine.")?);
    let named = store(app, crate::boss::lives::named).await?;
    let own = app.cfg.dir.clone();
    crate::http::off(move || {
        let mut closed: Vec<PathBuf> = ["claude", "codex"].iter().flat_map(|a| place::homes(a, &named)).collect();
        closed.extend([own, crate::config::home().join(".terminum")].iter().filter_map(|p| fs::canonicalize(p).ok()));
        Root::new(&dir, closed)
    }).await
}

/// list_files: a folder's entries, a page of them.
pub(super) async fn list(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let root = root(app, actor).await?;
    let given = opt(args, "path").unwrap_or(".").to_string();
    let page = super::number(args, "page", 1..=1_000_000)?.unwrap_or(1) as usize;
    let (real, name) = crate::http::off(move || {
        let real = root.real(&given)?;
        if real.is_dir() { Ok((real.clone(), root.shown(&real))) } else { Err(format!("{given} is a file: read_file reads it.")) }
    }).await?;
    let listed = app.files.cache.page(&real, (page - 1) * ROWS, ROWS, "", true, crate::listing_sort::Sort::Name, None).await;
    let listed = serde_json::to_value(listed).map_err(|e| e.to_string())?;
    if listed["status"] != "ready" {
        return Err(listed["error"].as_str().unwrap_or("The folder is still being read: ask again.").to_string());
    }
    let entries: Vec<String> = listed["entries"].as_array().into_iter().flatten().map(|e| {
        let n = e["n"].as_str().unwrap_or("");
        match (e["k"].as_str(), e["s"].as_u64()) {
            (Some("d"), _) => format!("{n}/"),
            (Some("l" | "L"), _) => format!("{n}@"),
            (_, Some(size)) => format!("{n} {size}"),
            _ => n.to_string(),
        }
    }).collect();
    let total = listed["total"].as_u64().unwrap_or(0) as usize;
    let next = (page * ROWS < total).then(|| page + 1);
    Ok(data(&kept(json!({"path": if name.is_empty() { ".".into() } else { name }, "entries": entries, "total": total.to_string(), "next_page": next}))))
}

/// The text of an opened file with secrets left out, each line where it was, ended alike; none where it is not text,
/// or too long. One written while it is read is another file than its etag says: refused.
fn text_of(o: &mut Opened) -> Result<Option<(String, bool)>, String> {
    if o.meta.len() > MOST {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(o.meta.len() as usize);
    (&mut o.file).take(MOST).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if o.file.metadata().map_err(|e| e.to_string()).map(|m| crate::files::etag(&m))? != crate::files::etag(&o.meta) {
        return Err(CHANGED.into());
    }
    if crate::files::is_binary(&bytes) {
        return Ok(None);
    }
    let raw = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    let shown = redact_lines(&raw);
    // a value that runs to the file's end, as one whose quote never closes, is said, not shown as empty lines
    let blank = |s: &str| s.len() - s.trim_end_matches('\n').len();
    let cut = blank(&shown) > blank(&raw);
    Ok(Some((shown, cut)))
}

fn read(root: &Root, given: &str, from: usize, etag: Option<&str>) -> Result<Value, String> {
    let mut o = root.open(given)?;
    let (tag, size) = (crate::files::etag(&o.meta), o.meta.len());
    if etag.is_some_and(|e| e != tag) {
        return Err(CHANGED.into());
    }
    let head = json!({"path": root.shown(&o.real), "etag": tag});
    let Some((text, cut)) = text_of(&mut o)? else {
        let kind = mime_guess::from_path(&o.real).first().map_or_else(|| "not text".to_string(), |m| m.essence_str().to_string());
        return Ok(json!({"path": head["path"], "etag": head["etag"], "kind": kind, "size": size, "says": if size > MOST { "Over 5 MB: its kind and size alone." } else { "Not text: its kind and size alone." }}));
    };
    let all: Vec<&str> = text.lines().collect();
    let (mut out, mut next) = (String::new(), from);
    for line in all.iter().skip(from - 1).take(LINES) {
        let long = line.chars().count().saturating_sub(LINE);
        let line: String = line.chars().take(LINE).collect();
        let more = if long > 0 { format!("… ({long} more characters)") } else { String::new() };
        if !out.is_empty() && out.len() + line.len() > ANSWER {
            break;
        }
        out.push_str(&format!("{next}\t{line}{more}\n"));
        next += 1;
    }
    let hidden = cut.then(|| text.trim_end_matches('\n').lines().count()).filter(|n| next > *n);
    Ok(kept(json!({"path": head["path"], "etag": head["etag"], "lines": all.len().to_string(), "next": (next <= all.len()).then_some(next), "text": out,
        "says": hidden.map(|n| format!("After line {n} the text is hidden: a secret's value runs to the file's end."))})))
}

/// read_file: a file's lines, a page of them.
pub(super) async fn file(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let given = arg(args, "path")?.to_string();
    let from = super::number(args, "from", 1..=100_000_000)?.unwrap_or(1) as usize;
    let etag = opt(args, "etag").map(str::to_string);
    let root = root(app, actor).await?;
    crate::http::off(move || read(&root, &given, from, etag.as_deref())).await.map(|v| data(&v))
}

/// A walk through the project's folder, nearest first, for a search.
struct Walk<'a> {
    root: &'a Root,
    matcher: Matcher,
    budget: Budget,
    rows: Vec<Value>,
    shown: usize,
    count: usize,
    passed: Vec<String>,
    /// over 5 MB
    long: usize,
    /// files and folders that could not be read, or changed meanwhile
    failed: usize,
}

impl Walk<'_> {
    /// Whether a folder met on the way is one no search goes into: another checkout's, or files made anew at will.
    fn passes(&self, dir: &Path) -> bool {
        dir.file_name().is_some_and(|n| n == "node_modules") || dir.join(".git").is_file() || dir.join("CACHEDIR.TAG").is_file()
            || self.root.closed.iter().any(|c| dir.starts_with(c))
    }

    fn file(&mut self, path: &Path) {
        let given = self.root.shown(path);
        let mut o = match self.root.open(&given) {
            Ok(o) => o,
            // refused by its name or its place, which no search says; else it is there and was not read
            Err(e) => {
                self.failed += usize::from(![OUTSIDE, SECRET, CLOSED].contains(&e.as_str()));
                return;
            }
        };
        if o.meta.len() > MOST {
            self.long += 1;
            return;
        }
        if !self.budget.holds(o.meta.len()) {
            self.budget.end();
            return;
        }
        self.budget.read(o.meta.len());
        let text = match text_of(&mut o) {
            Ok(Some((text, _))) => text,
            Ok(None) => return,
            Err(_) => {
                self.failed += 1;
                return;
            }
        };
        if self.matcher.find(&text).is_none() {
            return;
        }
        let mut lines = Vec::new();
        for (i, line) in text.lines().enumerate() {
            if let Some(at) = self.matcher.find(line) {
                self.count += 1;
                if self.shown < HITS {
                    self.shown += 1;
                    lines.push(format!("{}\t{}", i + 1, near(line, at)));
                }
            }
        }
        if !lines.is_empty() {
            self.rows.push(json!({"file": given, "etag": crate::files::etag(&o.meta), "lines": lines}));
        }
    }

    fn all(&mut self, start: PathBuf) -> usize {
        let mut wait = VecDeque::from([start]);
        while !self.budget.spent() && let Some(dir) = wait.pop_front() {
            let Ok(list) = fs::read_dir(&dir) else {
                self.failed += 1;
                continue;
            };
            let mut entries: Vec<_> = list.take_while(|_| !self.budget.spent()).flatten().collect();
            entries.sort_by_key(fs::DirEntry::file_name);
            for e in entries {
                if self.budget.spent() {
                    break;
                }
                let (path, Ok(kind)) = (e.path(), e.file_type()) else { continue };
                if kind.is_dir() && !under_secret(Path::new(&e.file_name())) {
                    if self.passes(&path) { self.passed.push(self.root.shown(&path)) } else { wait.push_back(path) }
                } else if kind.is_file() {
                    self.file(&path);
                }
            }
            if self.budget.spent() {
                wait.push_front(dir);                        // read in part, or its last file was
            }
        }
        wait.len()
    }
}

fn find(root: &Root, query: &str, given: &str, budget: Budget) -> Result<Value, String> {
    let start = root.real(given)?;
    let mut w = Walk { root, matcher: Matcher::new(query)?, budget, rows: Vec::new(), shown: 0, count: 0, passed: Vec::new(), long: 0, failed: 0 };
    let left = if start.is_dir() { w.all(start) } else { w.file(&start); 0 };
    let mut says = Vec::new();
    if left > 0 {
        says.push("Partial: a search reads at most 200 MB and 10 s. Its lines and its count are of what it read, the folders nearest first: name a folder in path.".to_string());
    }
    if w.count > w.shown {
        says.push(format!("The first {} lines alone: narrow query or path for the others.", w.shown));
    }
    if !w.passed.is_empty() {
        let more = w.passed.len().saturating_sub(NAMED);
        says.push(format!("Passed over (other checkouts, caches, installed packages): {}{}. Name one in path to search it.", w.passed[..w.passed.len() - more].join(", "), if more > 0 { format!(" and {more} more") } else { String::new() }));
    }
    if w.long > 0 {
        says.push(format!("{} files over 5 MB were not read.", w.long));
    }
    if w.failed > 0 {
        says.push(format!("{} files or folders could not be read, or changed meanwhile.", w.failed));
    }
    Ok(kept(json!({"found": if w.count == 0 { json!("nothing") } else { json!(w.count) }, "files": w.rows, "says": says})))
}

/// search_files: the matching lines of the text files under a folder.
pub(super) async fn search(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let (query, given) = (arg(args, "query")?.to_string(), opt(args, "path").unwrap_or(".").to_string());
    let root = root(app, actor).await?;
    let _one = super::bossfind::one_at_a_time(app).await?;
    crate::http::off(move || find(&root, &query, &given, Budget::new(BYTES, TIME))).await.map(|v| data(&v))
}

#[cfg(test)]
#[path = "bossfiles_tests.rs"]
mod tests;
