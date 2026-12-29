// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Which files are read as a transcript (`terminum-boss.md` AC-330), and the one way a file is opened for the Boss
//! (AC-331 too): opened first, then judged by where the opened file really lies, so nothing put in a path's place
//! between a look and a read is ever read. A hook only names a transcript; where one may lie is terminumd's own word.

use std::fs::{self, File};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ops::OpError;

/// A file open for reading and where it really lies.
#[derive(Debug)]
pub struct Opened {
    pub file: File,
    pub meta: fs::Metadata,
    pub real: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Refused {
    Gone,
    Outside,
    Unread(String),
}

/// Times a file replaced while it was being opened is opened again.
const AGAIN: usize = 3;

/// Opens the regular file at `path` if `fits` takes where it really lies.
pub fn open(path: &Path, fits: impl Fn(&Path) -> bool) -> Result<Opened, Refused> {
    for _ in 0..AGAIN {
        let (file, _) = crate::files::open_regular(path).map_err(|e| match e {
            OpError::Missing(_) => Refused::Gone,
            e => Refused::Unread(e.message().to_string()),
        })?;
        let meta = file.metadata().map_err(|e| Refused::Unread(e.to_string()))?;
        // replaced meanwhile: its name is no more its own, and a system says so in that name
        if meta.nlink() == 0 {
            continue;
        }
        let real = real_path(&file).map_err(|e| Refused::Unread(e.to_string()))?;
        if fs::metadata(&real).is_ok_and(|m| (m.dev(), m.ino()) == (meta.dev(), meta.ino())) {
            return if fits(&real) { Ok(Opened { file, meta, real }) } else { Err(Refused::Outside) };
        }
    }
    Err(Refused::Gone)
}

#[cfg(target_os = "linux")]
fn real_path(file: &File) -> std::io::Result<PathBuf> {
    fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(not(target_os = "linux"))]
fn real_path(file: &File) -> std::io::Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes a path of at most PATH_MAX bytes, its end included, into the buffer given
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    buf.truncate(buf.iter().position(|b| *b == 0).unwrap_or(0));
    Ok(PathBuf::from(std::ffi::OsString::from_vec(buf)))
}

/// When a file was made, unix ms, a little early: another conversation's lines copied into it are older. None where the
/// file system does not keep it.
pub fn made_at(meta: &fs::Metadata) -> Option<i64> {
    let made = meta.created().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(i64::try_from(made.as_millis()).ok()? - 2000)
}

/// When a file was last written, unix ms.
pub fn written_at(meta: &fs::Metadata) -> i64 {
    meta.mtime().saturating_mul(1000) + meta.mtime_nsec() / 1_000_000
}

/// The variable that moves an agent's own folder, and where the folder is without it.
fn home_of(agent: &str) -> (&'static str, &'static str) {
    if agent == "codex" { ("CODEX_HOME", ".codex") } else { ("CLAUDE_CONFIG_DIR", ".claude") }
}

/// The folders of their own the pool agents' command lines give to their agents (`CLAUDE_CONFIG_DIR=~/two claude`).
pub fn named_in(command: &str) -> Vec<String> {
    command.split_whitespace().filter_map(|w| {
        let (name, value) = w.split_once('=')?;
        let value = value.trim_matches(['"', '\'']);
        (["CLAUDE_CONFIG_DIR", "CODEX_HOME"].contains(&name) && !value.is_empty()).then(|| format!("{name}={value}"))
    }).collect()
}

/// This machine's folders of `agent`'s own: its default, what this process's environment says, those `named` (`named_in`).
pub fn homes(agent: &str, named: &[String]) -> Vec<PathBuf> {
    let (var, usual) = home_of(agent);
    let home = crate::config::home();
    let expanded = |v: &str| match v.strip_prefix("~/").or_else(|| v.strip_prefix("$HOME/")).or_else(|| v.strip_prefix("${HOME}/")) {
        Some(rest) => home.join(rest),
        None => PathBuf::from(v),
    };
    let mut all = vec![home.join(usual)];
    all.extend(std::env::var(var).ok().filter(|v| v.starts_with('/')).map(PathBuf::from));
    all.extend(named.iter().filter_map(|n| n.strip_prefix(var)?.strip_prefix('=')).map(expanded));
    all.retain(|p| p.is_absolute());
    all.iter().filter_map(|p| fs::canonicalize(p).ok()).collect()
}

/// The folders `agent` keeps transcripts in.
fn roots(agent: &str, named: &[String]) -> Vec<PathBuf> {
    let under: &[&str] = if agent == "codex" { &["sessions", "archived_sessions"] } else { &["projects"] };
    homes(agent, named).iter().flat_map(|h| under.iter().map(move |u| h.join(u))).filter_map(|p| fs::canonicalize(p).ok()).collect()
}

/// A conversation's ID as an agent gives one: what a file's name is held against.
pub fn is_id(id: &str) -> bool {
    id.len() == 36 && id.bytes().enumerate().all(|(i, b)| if matches!(i, 8 | 13 | 18 | 23) { b == b'-' } else { b.is_ascii_hexdigit() })
}

/// Whether `path` is named as `agent` names the transcript of conversation `id`.
fn is_of(agent: &str, path: &Path, id: &str) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    let own = name.strip_suffix(".jsonl").and_then(|n| n.strip_suffix(id));
    own.is_some_and(|before| if agent == "codex" { before.starts_with("rollout-") && before.ends_with('-') } else { before.is_empty() })
}

/// Opens the transcript of `agent`'s conversation `id`: the file its hooks named, or where Codex files it once archived.
pub fn transcript(agent: &str, path: &str, id: &str, named: &[String]) -> Result<Opened, Refused> {
    if !is_id(id) {
        return Err(Refused::Outside);
    }
    let (path, roots) = (Path::new(path), roots(agent, named));
    let ours = |real: &Path| is_of(agent, real, id) && roots.iter().any(|r| real.starts_with(r));
    match open(path, ours) {
        Err(Refused::Gone) if agent == "codex" && is_of(agent, path, id) => {
            let name = path.file_name().unwrap_or_default();
            roots.iter().find_map(|r| open(&r.join(name), ours).ok()).ok_or(Refused::Gone)
        }
        done => done,
    }
}

/// The subagents of a Claude Code conversation, by what their files are named after, and their files.
pub fn subagents(main: &Path) -> Vec<(String, PathBuf)> {
    fn within(dir: &Path, deep: usize, all: &mut Vec<(String, PathBuf)>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let (path, kind) = (entry.path(), entry.file_type());
            if kind.as_ref().is_ok_and(fs::FileType::is_dir) && deep > 0 {
                within(&path, deep - 1, all);
            } else if kind.is_ok_and(|k| k.is_file())
                && let Some(id) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_prefix("agent-")?.strip_suffix(".jsonl")).filter(|id| is_word(id)) {
                    all.push((id.to_string(), path.clone()));
                }
        }
    }
    let mut all = Vec::new();
    within(&main.with_extension("").join("subagents"), 3, &mut all);
    all.sort();
    all
}

/// Whether a subagent's name is one a file is named after.
pub fn is_word(id: &str) -> bool {
    !id.is_empty() && id.len() <= 100 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Opens subagent `id`'s file of the Claude Code conversation at `main` (where it really lies).
pub fn subagent(main: &Path, id: &str) -> Result<Opened, Refused> {
    let dir = main.with_extension("").join("subagents");
    let (_, path) = subagents(main).into_iter().find(|(name, _)| name == id).ok_or(Refused::Gone)?;
    open(&path, |real| real.starts_with(&dir))
}

/// What Claude Code notes of a subagent beside its file: what it was started for, else its type.
pub fn subagent_name(main: &Path, id: &str) -> Option<String> {
    let dir = main.with_extension("").join("subagents");
    let (_, path) = subagents(main).into_iter().find(|(name, _)| name == id)?;
    let noted = open(&path.with_extension("meta.json"), |real| real.starts_with(&dir)).ok()?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::Read::take(noted.file, 1 << 16), &mut text).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    ["description", "agentType"].iter().find_map(|k| v[*k].as_str()).filter(|s| !s.is_empty()).map(|s| super::excerpt(s, 60))
}

/// Opens the rollout of Codex thread `id`, a subagent's of the conversation at `main`: beside it, else in the day the
/// thread was made (its ID begins with that time) or a day beside it.
pub fn thread(main: &Path, id: &str, named: &[String]) -> Result<Opened, Refused> {
    if !is_id(id) {
        return Err(Refused::Outside);
    }
    let roots = roots("codex", named);
    let mut dirs: Vec<PathBuf> = main.parent().map(Path::to_path_buf).into_iter().collect();
    let made = i64::from_str_radix(&id.replace('-', "")[..12], 16).unwrap_or(0).div_euclid(86_400_000);
    for day in [made, made - 1, made + 1] {
        let (y, m, d) = crate::dashboard::civil_of(day);
        dirs.extend(roots.iter().map(|r| r.join(format!("{y:04}/{m:02}/{d:02}"))));
    }
    dirs.extend(roots.iter().cloned());
    let found = dirs.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten()).map(|e| e.path()).find(|p| is_of("codex", p, id));
    open(&found.ok_or(Refused::Gone)?, |real| is_of("codex", real, id) && roots.iter().any(|r| real.starts_with(r)))
}
