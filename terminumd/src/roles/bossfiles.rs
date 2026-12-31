// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The Boss reads its project's text files (`terminum-boss.md` AC-331): a listing, a file's lines, a search with no index.
//! A file is opened first and judged by where the opened one really lies; nothing here writes.

use std::cell::Cell;
use std::collections::VecDeque;
use std::fs;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};

use super::bossasked::{data, kept};
use super::{arg, opt, Actor};
use crate::app::Shared;
use crate::files::{is_binary, open_judged, Opened, Refused, SNIFF_BYTES};
use crate::sent::{redact, redact_lines};
use crate::supervisor::probes::local_project_dir;
use crate::tasks::api::snapshot;
use crate::transcript::ask::{BYTES, TIME};
use crate::transcript::lines::Budget;
use crate::transcript::matcher::{near, Matcher};
use crate::transcript::place;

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

/// Times a path is resolved again where a link on it was replaced meanwhile.
const AGAIN: usize = 8;

/// What `resolve` answers, asked again on EINVAL: macOS says so where a link becomes a file between the look at it and its
/// reading, as when a save replaces it; Linux takes the file.
fn followed(resolve: impl Fn() -> std::io::Result<PathBuf>) -> std::io::Result<PathBuf> {
    let mut left = AGAIN;
    loop {
        match resolve() {
            Err(e) if e.raw_os_error() == Some(libc::EINVAL) && left > 0 => left -= 1,
            done => return done,
        }
    }
}

impl Root {
    fn new(dir: &Path, closed: Vec<PathBuf>) -> Result<Root, String> {
        let dir = fs::canonicalize(dir).map_err(|e| format!("The project's folder cannot be read: {e}"))?;
        let home = fs::canonicalize(crate::config::home()).unwrap_or_else(|_| crate::config::home());
        if home.starts_with(&dir) {
            return Err("Not read: the project's folder is your home folder, or holds it.".into());
        }
        if under_secret(&dir) {
            return Err("Not read: the project's folder lies in a .git or an .ssh.".into());
        }
        Ok(Root { dir, closed })
    }

    /// Whether what `given` names, really `real`, `folder` or file, is the Boss's to read: both names are judged.
    fn judged(&self, given: &str, real: &Path, folder: bool) -> Result<(), String> {
        let Ok(inside) = real.strip_prefix(&self.dir) else { return Err(OUTSIDE.into()) };
        let given = Path::new(given);
        // an absolute path's folders above the project's are not the Boss's words
        let given = given.strip_prefix(&self.dir).unwrap_or(given);
        if [given, inside].into_iter().any(|p| under_secret(p) || (secret_name(p) && !folder)) {
            return Err(SECRET.into());
        }
        if self.closed.iter().any(|c| real.starts_with(c)) { Err(CLOSED.into()) } else { Ok(()) }
    }

    /// The file or folder `given` names, from the project's folder: where it really is.
    fn real(&self, given: &str) -> Result<PathBuf, String> {
        match followed(|| fs::canonicalize(self.dir.join(given))) {
            Ok(real) => self.judged(given, &real, real.is_dir()).map(|()| real),
            // said alike whatever is there: nothing outside is told to be, or not to be
            Err(e) => {
                let near = crate::files::resolved(&self.dir.join(given)).unwrap_or_default();
                self.judged(given, &near, false)?;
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
        // why it is refused is of the file opened too, never of its name looked up again
        let why = Cell::new(None);
        open_judged(&self.dir.join(given), |real| self.judged(given, real, false).map_err(|e| why.set(Some(e))).is_ok()).map_err(|e| match e {
            Refused::Gone => format!("{given}: there is no such file"),
            Refused::Outside => why.take().unwrap_or_else(|| OUTSIDE.into()),
            Refused::Unread(e) => format!("{given}: {e}"),
        })
    }

    /// `real` from the project's folder on.
    fn inside(&self, real: &Path) -> String {
        real.strip_prefix(&self.dir).unwrap_or(real).to_string_lossy().into_owned()
    }

    /// The same as an answer names it: a folder's or a file's name may be a token itself.
    fn shown(&self, real: &Path) -> String {
        self.inside(real).split('/').map(redact).collect::<Vec<_>>().join("/")
    }
}

/// The project's folder and what of this machine is closed to its Boss.
async fn root(app: &Shared, actor: &Actor) -> Result<Root, String> {
    let project = actor.project.clone();
    let (dir, named) = snapshot(app, move |tx| Ok((local_project_dir(tx, &project)?, crate::boss::lives::named(tx)?))).await?;
    let dir = dir.ok_or("The project has no folder on this machine.")?;
    let own = app.cfg.dir.clone();
    crate::http::off(move || Root::new(&dir, closed(&named, &[own, crate::config::tm_home_dir()]))).await
}

/// The agents' own folders, those `named` by the pool's commands among them, and terminum's `own`, where they really lie.
fn closed(named: &[String], own: &[PathBuf]) -> Vec<PathBuf> {
    let agents = ["claude", "codex"].iter().flat_map(|a| place::homes(a, named));
    agents.chain(own.iter().filter_map(|p| fs::canonicalize(p).ok())).collect()
}

/// list_files: a folder's entries, a page of them.
pub(super) async fn list(app: &Shared, actor: &Actor, args: &Value) -> Result<String, String> {
    let root = root(app, actor).await?;
    let given = opt(args, "path").unwrap_or(".").to_string();
    let page = super::number(args, "page", 1..=1_000_000)?.unwrap_or(1) as usize;
    let root = Arc::new(root);
    let folder = {
        let (root, given) = (root.clone(), given.clone());
        move || {
            let real = root.real(&given)?;
            let meta = fs::metadata(&real).map_err(|e| format!("{given}: {e}"))?;
            if meta.is_dir() { Ok((real, meta.dev(), meta.ino())) } else { Err(format!("{given} is a file: read_file reads it.")) }
        }
    };
    let there = crate::http::off(folder.clone()).await?;
    let listed = app.files.cache.page(&there.0, (page - 1) * ROWS, ROWS, "", true, crate::listing_sort::Sort::Name, None).await;
    // it was listed by its name: another folder may have taken it meanwhile
    if crate::http::off(folder).await? != there {
        return Err(format!("{given} changed while it was listed: ask again."));
    }
    if listed.status != "ready" {
        return Err(listed.error.unwrap_or_else(|| "The folder is still being read: ask again.".into()));
    }
    let entries: Vec<String> = listed.entries.iter().map(|e| match (e.k, e.s) {
        ("d", _) => format!("{}/", e.n),
        ("l" | "L", _) => format!("{}@", e.n),
        (_, Some(size)) => format!("{} {size}", e.n),
        _ => e.n.clone(),
    }).collect();
    let name = root.shown(&there.0);
    let next = (page * ROWS < listed.total).then(|| page + 1);
    Ok(data(&kept(json!({"path": if name.is_empty() { ".".into() } else { name }, "entries": entries, "total": listed.total.to_string(), "next_page": next}))))
}

/// The text of an opened file, its lines ended alike; none where it is not text, or too long. One written while it is read
/// is another file than its etag says: refused.
fn text_of(o: &mut Opened) -> Result<Option<String>, String> {
    if o.meta.len() > MOST {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    let read = |file: &mut fs::File, most: u64, bytes: &mut Vec<u8>| file.take(most).read_to_end(bytes).map_err(|e| e.to_string());
    read(&mut o.file, SNIFF_BYTES as u64, &mut bytes)?;
    let text = !is_binary(&bytes);
    if text {
        bytes.reserve(o.meta.len() as usize);
        read(&mut o.file, MOST, &mut bytes)?;
    }
    if o.file.metadata().map_err(|e| e.to_string()).map(|m| crate::files::etag(&m))? != crate::files::etag(&o.meta) {
        return Err(CHANGED.into());
    }
    Ok(text.then(|| String::from_utf8_lossy(&bytes).replace("\r\n", "\n")))
}

/// A file's text with secrets left out, each line where it was; and whether a value that runs to the file's end, as one
/// whose quote never closes, was hidden: that is said, not shown as empty lines.
fn shown_of(raw: &str) -> (String, bool) {
    let shown = redact_lines(raw);
    let blank = |s: &str| s.len() - s.trim_end_matches('\n').len();
    let cut = blank(&shown) > blank(raw);
    (shown, cut)
}

fn read(root: &Root, given: &str, from: usize, etag: Option<&str>) -> Result<Value, String> {
    let mut o = root.open(given)?;
    let (tag, size) = (crate::files::etag(&o.meta), o.meta.len());
    if etag.is_some_and(|e| e != tag) {
        return Err(CHANGED.into());
    }
    // nothing masks this answer after it: its lines are masked before they are numbered
    let path = root.shown(&o.real);
    let Some(raw) = text_of(&mut o)? else {
        let kind = mime_guess::from_path(&o.real).first().map_or_else(|| "not text".to_string(), |m| m.essence_str().to_string());
        return Ok(json!({"path": path, "etag": tag, "kind": kind, "size": size, "says": if size > MOST { "Over 5 MB: its kind and size alone." } else { "Not text: its kind and size alone." }}));
    };
    let (text, cut) = shown_of(&raw);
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
    Ok(kept(json!({"path": path, "etag": tag, "lines": all.len().to_string(), "next": (next <= all.len()).then_some(next), "text": out,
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
    /// the lines that match, of which the first are given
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
        let given = self.root.inside(path);
        let mut o = match open_judged(path, |real| self.root.judged(&given, real, false).is_ok()) {
            Ok(o) => o,
            // refused by its name or its place, which no search says; else it is there and was not read
            Err(e) => {
                self.failed += usize::from(e != Refused::Outside);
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
        let raw = match text_of(&mut o) {
            Ok(Some(raw)) => raw,
            Ok(None) => return,
            Err(_) => {
                self.failed += 1;
                return;
            }
        };
        if !self.matcher.holds(&raw) {
            return;
        }
        let (text, _) = shown_of(&raw);
        let mut lines = Vec::new();
        for (i, line) in text.lines().enumerate() {
            if let Some(at) = self.matcher.find(line) {
                self.count += 1;
                if self.count <= HITS {
                    lines.push(format!("{}\t{}", i + 1, near(line, at)));
                }
            }
        }
        if !lines.is_empty() {
            self.rows.push(json!({"file": self.root.shown(path), "etag": crate::files::etag(&o.meta), "lines": lines}));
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
    let mut w = Walk { root, matcher: Matcher::new(query)?, budget, rows: Vec::new(), count: 0, passed: Vec::new(), long: 0, failed: 0 };
    let left = if start.is_dir() { w.all(start) } else { w.file(&start); 0 };
    let mut says = Vec::new();
    if left > 0 {
        says.push("Partial: a search reads at most 200 MB and 10 s. Its lines and its count are of what it read, the folders nearest first: name a folder in path.".to_string());
    }
    if w.count > HITS {
        says.push(format!("The first {HITS} lines alone: narrow query or path for the others."));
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
    let until = Instant::now() + TIME;
    let root = root(app, actor).await?;
    let _one = super::bossfind::one_at_a_time(app).await?;
    crate::http::off(move || find(&root, &query, &given, Budget::new(BYTES, until.saturating_duration_since(Instant::now())))).await.map(|v| data(&v))
}

#[cfg(test)]
#[path = "bossfiles_tests.rs"]
mod tests;
