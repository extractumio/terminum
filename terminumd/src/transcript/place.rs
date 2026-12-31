// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Which files are read as a transcript (`terminum-boss.md` AC-330): a hook only names one, where one may lie is
//! terminumd's own word, held against where the file opened really lies (`files::open_judged`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::files::{open_judged, Opened, Refused};

/// The variable that moves an agent's own folder, and where the folder is without it.
pub fn home_of(agent: &str) -> (&'static str, &'static str) {
    if agent == "codex" { ("CODEX_HOME", ".codex") } else { ("CLAUDE_CONFIG_DIR", ".claude") }
}

/// A command line's words as the shell splits them, and whether each is plain: quotes join what they hold and are gone.
fn words(command: &str) -> Vec<(String, bool)> {
    let (mut all, mut word, mut quote) = (Vec::new(), None::<(String, bool)>, None);
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        if quote.is_none() && c.is_whitespace() {
            all.extend(word.take());
            continue;
        }
        let (text, plain) = word.get_or_insert_with(|| (String::new(), true));
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '\'' || c == '"' => (quote, *plain) = (Some(c), false),
            None if c == '\\' => text.extend(chars.next()),
            _ => text.push(c),
        }
    }
    all.extend(word);
    all
}

/// The variables an agent's command line sets, by the words before a program's name (`X=1 claude`, `env X=1 claude`,
/// `cd ~/x && X=1 claude`): a program's own words, a prompt among them, set none.
pub fn assigned(command: &str) -> BTreeMap<String, String> {
    let (mut set, mut before, mut unset) = (BTreeMap::new(), true, false);
    for (word, plain) in words(command) {
        let ends = plain && (word.ends_with(';') || ["&&", "||", "|"].contains(&word.as_str()));
        match word.trim_end_matches(';').split_once('=') {
            Some((name, value)) if before && !name.starts_with('-') => _ = set.insert(name.into(), value.into()),
            _ => before = before && (unset || word.starts_with('-') || ["env", "export", "exec", "command"].contains(&word.as_str())),
        }
        unset = word == "-u";   // `env -u NAME`
        before |= ends;
    }
    set
}

/// The folders of their own the pool agents' command lines give to their agents (`CLAUDE_CONFIG_DIR=~/two claude`).
pub fn named_in(command: &str) -> Vec<String> {
    assigned(command).iter().filter(|(name, value)| ["CLAUDE_CONFIG_DIR", "CODEX_HOME"].contains(&name.as_str()) && !value.is_empty())
        .map(|(name, value)| format!("{name}={value}")).collect()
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
    match open_judged(path, ours) {
        Err(Refused::Gone) if agent == "codex" && is_of(agent, path, id) => {
            let name = path.file_name().unwrap_or_default();
            roots.iter().find_map(|r| open_judged(&r.join(name), ours).ok()).ok_or(Refused::Gone)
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

/// Opens a subagent's file `path`, one of `subagents(main)`.
pub fn subagent_at(main: &Path, path: &Path) -> Result<Opened, Refused> {
    let dir = main.with_extension("").join("subagents");
    open_judged(path, |real| real.starts_with(&dir))
}

/// What Claude Code notes of the subagent of file `path` beside it: what it was started for, else its type.
pub fn subagent_name(main: &Path, path: &Path) -> Option<String> {
    let noted = subagent_at(main, &path.with_extension("meta.json")).ok()?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut std::io::Read::take(noted.file, 1 << 16), &mut text).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    ["description", "agentType"].iter().find_map(|k| v[*k].as_str()).filter(|s| !s.is_empty()).map(|s| super::excerpt(s, 60))
}

/// When Codex thread `id` was made, by its machine's clock: its ID begins with that time, unix ms.
pub fn made_at(id: &str) -> Option<i64> {
    i64::from_str_radix(id.replace('-', "").get(..12)?, 16).ok()
}

/// Opens the rollout of Codex thread `id`, a subagent's of the conversation at `main`: beside it, else in the day the
/// thread was made or a day beside it.
pub fn thread(main: &Path, id: &str, named: &[String]) -> Result<Opened, Refused> {
    if !is_id(id) {
        return Err(Refused::Outside);
    }
    let roots = roots("codex", named);
    let mut dirs: Vec<PathBuf> = main.parent().map(Path::to_path_buf).into_iter().collect();
    let made = made_at(id).unwrap_or(0).div_euclid(86_400_000);
    for day in [made, made - 1, made + 1] {
        let (y, m, d) = crate::dashboard::civil_of(day);
        dirs.extend(roots.iter().map(|r| r.join(format!("{y:04}/{m:02}/{d:02}"))));
    }
    dirs.extend(roots.iter().cloned());
    let found = dirs.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten()).map(|e| e.path()).find(|p| is_of("codex", p, id));
    open_judged(&found.ok_or(Refused::Gone)?, |real| is_of("codex", real, id) && roots.iter().any(|r| real.starts_with(r)))
}
