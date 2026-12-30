// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Held work under another name (`terminum-boss.md` AC-327): a cherry-pick or a squash of a held commit, alone or with
//! other work, known by the lines that both would change on the target. What the lines mean is not judged: one that puts
//! in the same new line of a file is held too, though it was written by itself.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::git::output as git;

/// What a commit changes in one file.
#[derive(Default)]
struct Change {
    /// the lines it puts in ("+") and takes out ("-"), without the blanks at their ends
    lines: HashSet<String>,
    /// those of them that tell it from another's: of each place it changes, the lines that are new to the file or gone
    /// from it, else all
    told: HashSet<String>,
    /// no line tells all of it: a mode, a new name, an empty file, one git could not merge
    whole: bool,
}

/// What a commit changes, by path; a file with a new name by both.
pub(super) struct Changes(HashMap<String, Change>);

impl Changes {
    /// A file where `other` changes what these do, if any: the first by its name.
    pub fn shared_with(&self, other: &Changes) -> Option<&str> {
        let same = |(path, change): &(&String, &Change)| other.0.get(*path).is_some_and(|theirs| change.whole || !change.told.is_disjoint(&theirs.lines));
        self.0.iter().filter(same).map(|(path, _)| path.as_str()).min()
    }
}

/// What `commit` would change on `target`, merged there. A conflict in a text is no obstacle: both its sides stand in the
/// merge, between lines of git's own that tell nothing.
pub(super) fn onto(repo: &Path, target: &str, commit: &str) -> Result<Changes, String> {
    let merged = git(repo, &["-c", QUOTED, "-c", "merge.conflictStyle=merge", "merge-tree", "--write-tree", "--name-only", "--no-messages", "--allow-unrelated-histories", target, commit])?;
    // it ends the same with a conflict and with a commit it does not have, but names no tree then
    let said = String::from_utf8_lossy(&merged.stdout);
    let mut lines = said.lines();
    let Some(tree) = lines.next().filter(|tree| super::git::is_commit(tree)) else {
        return Err(format!("git could not merge {} to compare it: {}", super::git::short(commit), String::from_utf8_lossy(&merged.stderr).trim()));
    };
    let mut changes = between(repo, target, tree)?;
    // of a file with a conflict in which the target's side alone stands, a binary's, nothing else tells that it changes
    for path in lines.filter(|path| !path.is_empty()) {
        changes.0.entry(path.to_string()).or_insert_with(|| Change { whole: true, ..Change::default() });
    }
    Ok(changes)
}

/// Names as git quotes them by default, whatever the user set: those of two diffs are compared, and one is shown.
const QUOTED: &str = "core.quotePath=true";

/// What changes from `from` to `to`, each a commit or a tree.
pub(super) fn between(repo: &Path, from: &str, to: &str) -> Result<Changes, String> {
    // each file whole, so that what it had is known; everything as text, whatever the project's attributes say
    let said = git(repo, &["-c", QUOTED, "diff-tree", "-r", "-p", "-M", "--text", "-U100000000", "--no-prefix", "--no-color", "--no-ext-diff", "--no-textconv", from, to])?;
    if !said.status.success() {
        return Err(format!("git could not compare {} with {}: {}", super::git::short(to), super::git::short(from), String::from_utf8_lossy(&said.stderr).trim()));
    }
    Ok(read(&String::from_utf8_lossy(&said.stdout)))
}

/// The words of `git diff-tree -p`, read.
fn read(diff: &str) -> Changes {
    let mut all = HashMap::new();
    let mut file = File::default();
    for line in diff.lines() {
        // a line of a file stands behind a sign or a blank, a header behind neither
        if let Some(names) = line.strip_prefix("diff --git ") {
            // one name said twice; a file with a new name says both on lines of their own
            let next = File { names: vec![names[..names.len() / 2].to_string()], ..File::default() };
            std::mem::replace(&mut file, next).kept(&mut all);
        } else {
            file.line(line);
        }
    }
    file.kept(&mut all);
    Changes(all)
}

/// One file of a diff as it is read.
#[derive(Default)]
struct File {
    names: Vec<String>,
    whole: bool,
    /// its headers are over
    lines: bool,
    /// its lines before and after, without the blanks at their ends
    had: HashSet<String>,
    has: HashSet<String>,
    /// each place it changes: the lines put in and taken out there side by side, with their signs
    places: Vec<Vec<String>>,
    /// the next changed line goes on in the last of them
    goes_on: bool,
}

impl File {
    fn line(&mut self, line: &str) {
        if line.starts_with("@@ ") {
            (self.lines, self.goes_on) = (true, false);
        } else if !self.lines {
            if let Some(from) = line.strip_prefix("rename from ") { self.names = vec![from.to_string()]; }
            if let Some(to) = line.strip_prefix("rename to ") { self.names.push(to.to_string()); }
            self.whole |= line.starts_with("rename to ") || line.starts_with("new mode ");
        } else if line.starts_with(['+', '-']) {
            let text = line[1..].trim();
            if line.starts_with('-') { &mut self.had } else { &mut self.has }.insert(text.to_string());
            if !self.goes_on { self.places.push(Vec::new()); }
            self.goes_on = true;
            let marks = ["<<<<<<<", "=======", ">>>>>>>"].iter().any(|mark| text.starts_with(mark));
            if !text.is_empty() && !marks && let Some(place) = self.places.last_mut() { place.push(format!("{}{text}", &line[..1])); }
        } else if !line.starts_with('\\') {
            self.had.insert(line.trim().to_string());
            self.has.insert(line.trim().to_string());
            self.goes_on = false;
        }
    }

    fn kept(self, all: &mut HashMap<String, Change>) {
        let tells = |line: &&String| !if line.starts_with('+') { &self.had } else { &self.has }.contains(&line[1..]);
        let mut told: HashSet<String> = HashSet::new();
        for place in &self.places {
            let some = place.iter().any(|line| tells(&line));
            told.extend(place.iter().filter(|line| !some || tells(line)).cloned());
        }
        let whole = self.whole || told.is_empty();
        let change = Change { lines: self.places.into_iter().flatten().collect(), told, whole };
        for name in self.names {
            // a file that became a link is taken out and put in: two of one name
            let kept: &mut Change = all.entry(name).or_default();
            kept.lines.extend(change.lines.iter().cloned());
            kept.told.extend(change.told.iter().cloned());
            kept.whole |= change.whole;
        }
    }
}

#[cfg(test)]
#[path = "copied_tests.rs"]
mod tests;
