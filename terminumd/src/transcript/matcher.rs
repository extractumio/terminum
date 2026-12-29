// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! What a search looks for (`terminum-boss.md` AC-330, AC-331): words, all of them, without regard to case, or a
//! regular expression between slashes. The engine's time is linear in the text, whatever the expression.

use regex_automata::meta::{Config, Regex};
use regex_automata::util::syntax;

/// The most characters a query holds, and the most its automaton takes.
const MOST: usize = 500;
const SIZE: usize = 1 << 20;
/// The characters of a matching line, and of each line around it, that a row gives.
const LINE: usize = 300;

pub struct Matcher {
    /// each must be found
    all: Vec<Regex>,
    /// what a word's raw line of JSON holds, where it holds the word: a letter or digit is never escaped there
    raw: Vec<Regex>,
}

fn compiled(pattern: &str, any_case: bool) -> Result<Regex, String> {
    Regex::builder().configure(Config::new().nfa_size_limit(Some(SIZE)))
        .syntax(syntax::Config::new().case_insensitive(any_case).multi_line(true))
        .build(pattern).map_err(|e| {
            let why = e.syntax_error().map_or_else(|| e.to_string(), ToString::to_string);
            format!("Not a regular expression this search takes: {}", why.lines().last().unwrap_or("").trim())
        })
}

/// `word` as an expression that finds it alone.
fn plain(word: &str) -> String {
    word.chars().flat_map(|c| (c.is_ascii_punctuation().then_some('\\')).into_iter().chain([c])).collect()
}

impl Matcher {
    pub fn new(query: &str) -> Result<Matcher, String> {
        let query = query.trim();
        if query.is_empty() {
            return Err("query is required: words, or /a regular expression/.".into());
        }
        if query.chars().count() > MOST {
            return Err(format!("query is at most {MOST} characters."));
        }
        if let Some(pattern) = query.strip_prefix('/').and_then(|q| q.strip_suffix('/')).filter(|p| !p.is_empty()) {
            return Ok(Matcher { all: vec![compiled(pattern, false)?], raw: Vec::new() });
        }
        let words = || query.split_whitespace();
        let run = |w: &str| w.split(|c: char| !c.is_ascii_alphanumeric()).max_by_key(|r| r.len()).unwrap_or("").to_string();
        Ok(Matcher {
            all: words().map(|w| compiled(&plain(w), true)).collect::<Result<_, _>>()?,
            raw: words().map(run).filter(|r| r.len() > 1).map(|r| compiled(&r, true)).collect::<Result<_, _>>()?,
        })
    }

    /// Whether a raw line may hold a match: told before it is parsed.
    pub fn may(&self, raw: &[u8]) -> bool {
        self.raw.iter().all(|r| r.is_match(raw))
    }

    /// Where the first word is found in `text`, if all are.
    pub fn find(&self, text: &str) -> Option<usize> {
        let first = self.all.first()?.find(text)?.start();
        self.all[1..].iter().all(|r| r.is_match(text)).then_some(first)
    }

    /// The line of `text` where it matches, with one line around it.
    pub fn line(&self, text: &str) -> Option<String> {
        let at = self.find(text)?;
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        let before = (start > 0).then(|| text[..start - 1].rsplit('\n').next().unwrap_or(""));
        let after = text.get(end + 1..).and_then(|t| t.split('\n').next());
        let lines = [before.map(|l| near(l, 0)), Some(near(&text[start..end], at - start)), after.map(|l| near(l, 0))];
        Some(lines.into_iter().flatten().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n"))
    }
}

/// At most LINE characters of `line`, those around byte `at`.
pub fn near(line: &str, at: usize) -> String {
    let line = line.trim_end();
    let count = line.chars().count();
    if count <= LINE {
        return line.to_string();
    }
    let from = line.get(..at).map_or(0, |b| b.chars().count()).saturating_sub(LINE / 3).min(count - LINE);
    let cut: String = line.chars().skip(from).take(LINE).collect();
    format!("{}{cut}{}", if from > 0 { "…" } else { "" }, if from + LINE < count { "…" } else { "" })
}
