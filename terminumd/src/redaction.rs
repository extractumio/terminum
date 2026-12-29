// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Redact stored text without interpreting or executing shell syntax.

/// Names like a secret's, compared without case, `-` and `_` (`X-API-Key`, `api_key`).
const SECRET_WORD: [&str; 5] = ["token", "secret", "password", "passwd", "apikey"];
const SECRET_SHAPE: [&str; 9] = ["sk-", "ghp_", "gho_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "AKIA", "eyJ"];

/// A name like a secret's: a part of it (between '-', '_', quotes and other signs) holds a secret word (`MAX_TOKENS`,
/// `secretKey`), or parts side by side spell one whole (`X-API-Key`, `api_key`); never parts
/// that only run into one (`go_to_kennel`).
fn secretish(w: &str) -> bool {
    let whole = letters(w);
    if !SECRET_WORD.iter().any(|s| whole.contains(s)) {
        return false;
    }
    let parts = parts(w);
    SECRET_WORD.iter().any(|s| parts.iter().any(|p| p.contains(s)) || (0..parts.len()).any(|i| {
        let mut rest = *s;
        parts[i..].iter().map_while(|p| { rest = rest.strip_prefix(p.as_str())?; Some(rest) }).any(str::is_empty)
    }))
}

/// A value of a known secret's shape, whatever its name.
fn shaped(v: &str) -> bool {
    let v = v.trim_matches(|c: char| "$'\"`(),;".contains(c));
    SECRET_SHAPE.iter().any(|s| v.starts_with(s) && v.len() >= s.len() + 12)
}

/// A key without quotes before a ':' in a word (`token:abc`) is a secret's only when it ends in
/// a secret word: an image's `secrets-manager:latest` is not one.
fn secret_at_end(w: &str) -> bool {
    let whole = letters(w);
    SECRET_WORD.iter().any(|s| whole.ends_with(s))
}

/// A name without the signs in it, in small letters.
fn letters(w: &str) -> String {
    w.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn parts(w: &str) -> Vec<String> {
    w.split(|c: char| !c.is_alphanumeric()).filter(|p| !p.is_empty()).map(str::to_lowercase).collect()
}

/// `redact` for each text of a JSON, so its shape holds; a text under a name like a secret's is hidden (a number stays:
/// a count of tokens), a field whose name holds a secret goes whole.
pub fn redact_json(value: &mut serde_json::Value) {
    use serde_json::Value;
    match value {
        Value::String(text) => *text = redact(text),
        // a command's words, one by one: what follows `--password` is its value
        Value::Array(items) => (0..items.len()).for_each(|i| {
            let named = i.checked_sub(1).and_then(|i| items[i].as_str()).is_some_and(|w| w.starts_with("--") && !w.contains('=') && secretish(w));
            if named && items[i].as_str().is_some_and(|v| !v.starts_with('-')) { hide(&mut items[i]) } else { redact_json(&mut items[i]) }
        }),
        Value::Object(object) => {
            object.retain(|key, _| redact(key) == *key);
            object.iter_mut().for_each(|(key, value)| if secretish(key) { hide(value) } else { redact_json(value) });
        }
        _ => {}
    }
}

fn hide(value: &mut serde_json::Value) {
    use serde_json::Value;
    match value {
        Value::String(text) if !text.is_empty() => *text = "[redacted]".into(),
        Value::Array(items) => items.iter_mut().for_each(hide),
        other => redact_json(other),
    }
}

/// `text` with secrets' values left out: `NAME=value`, `NAME = value`, `NAME: value`,
/// `"name":"value"` inside a word (compact JSON), `--name value` for a name like a secret's,
/// `Bearer value`, words of a known secret's shape and private key blocks.
pub fn redact(text: &str) -> String {
    redacted(text, false)
}

/// `redact` with every line where it was: a value hidden over several leaves as many lines (terminum-boss.md AC-331).
pub fn redact_lines(text: &str) -> String {
    redacted(text, true)
}

/// Says that `hidden` stood here; with `lines`, in as many lines.
fn mask(out: &mut String, hidden: &str, lines: bool) {
    out.push_str("[redacted]");
    if lines {
        out.extend(hidden.chars().filter(|c| *c == '\n'));
    }
}

fn redacted(text: &str, lines: bool) -> String {
    let text = pem_out(text, lines);
    let mut out = String::with_capacity(text.len());
    let (mut hide_next, mut named) = (false, false);
    let (mut at, mut piece_end, mut sign) = (0, 0, Equals::default());
    while at < text.len() {
        // looked for once a word, however many values are hidden in it
        if at >= piece_end {
            piece_end = at + text[at..].split_inclusive(char::is_whitespace).next().expect("remaining text").len();
            sign = Equals::default();
        }
        let piece = &text[at..piece_end];
        let word = piece.trim_end_matches(char::is_whitespace);
        let bare = word.trim_matches(|c: char| "'\"`(),;".contains(c));
        if word.is_empty() {
            out.push_str(piece);
            at += piece.len();
            continue;
        }
        // a value hidden: from where it starts to its end, its quotes and escapes with it
        let value = hide_next && (!bare.starts_with('-') || word.starts_with(['\'', '"']));
        // `NAME = value`: the "=" (Make's ":=", "?=", "+=") a word of its own, or the value's
        // first character; never "==" nor "=>"
        let named_before = std::mem::take(&mut named) && !value;
        let spaced = named_before && (matches!(word, ":=" | "?=" | "+=")
            || (word.starts_with('=') && !word.starts_with("==") && !word.starts_with("=>")));
        if spaced && word.starts_with('=') && word.len() > 1 {
            let end = value_end(&text, at + 1, None);
            out.push('=');
            mask(&mut out, &text[at..end], lines);
            (hide_next, at) = (false, end);
            continue;
        }
        if let Some(k) = sign.assigned(&text, at, at + word.len()).filter(|_| !value) {
            let opened = k.chars().next().filter(|q| matches!(q, '\'' | '"') && !k[1..].contains(*q));
            let end = value_end(&text, at + k.len() + 1, opened);
            out.push_str(k);
            out.push('=');
            mask(&mut out, &text[at..end], lines);
            (hide_next, at) = (false, end);
            continue;
        }
        if value || shaped(bare) {
            let end = value_end(&text, at, None);
            mask(&mut out, &text[at..end], lines);
            (hide_next, at) = (false, end);
            continue;
        }
        if let Some(from) = valued(word) {
            let end = json_value_end(&text, at + from);
            out.push_str(&word[..from]);
            mask(&mut out, &text[at..end], lines);
            (hide_next, at) = (false, end);
            continue;
        }
        let key = bare.trim_end_matches(['=', ':']).trim_matches('"');
        hide_next = spaced || (bare.starts_with("--") && !word.contains('=') && secretish(bare))
            || ((bare.ends_with(':') || word.ends_with('=')) && secretish(key)) || bare.eq_ignore_ascii_case("bearer");
        named = !hide_next && !word.contains(['=', ':']) && secretish(bare);
        out.push_str(piece);
        at += piece.len();
    }
    tokens_out(&out)
}

/// `text` with every text in quotes of a known secret's shape left out, whatever stands around it (`{"note":"ghp_…"}`).
fn tokens_out(text: &str) -> String {
    let (mut out, mut kept) = (String::with_capacity(text.len()), 0);
    for (i, _) in text.match_indices(['"', '\'']) {
        if let Some(len) = quoted_token(&text[i + 1..]) {
            out.push_str(&text[kept..=i]);
            mask(&mut out, "", false);
            kept = i + 1 + len;
        }
    }
    out + &text[kept..]
}

/// The first `=` of what is left of a word, looked for and judged once, however many values are hidden before it.
#[derive(Default)]
struct Equals {
    /// none known yet, or none in the word
    at: Option<Option<usize>>,
    /// after the last `:` before it
    colon: usize,
    /// what stands before it names no secret, nor does a part of it
    plain: bool,
}

impl Equals {
    /// What stands from `from` to the first `=` of the word that ends at `end`, where that names a secret, or the value is
    /// of a secret's shape. A key before a ':' in the same word (`{"token":"ab=="}`) is `valued`'s: its value may hold '='.
    fn assigned<'a>(&mut self, text: &'a str, from: usize, end: usize) -> Option<&'a str> {
        if self.at.is_none_or(|at| at.is_some_and(|at| at < from)) {
            let at = text[from..end].find('=').map(|i| from + i);
            let colon = at.and_then(|at| text[from..at].rfind(':')).map_or(0, |i| from + i + 1);
            *self = Equals { at: Some(at), colon, plain: false };
        }
        let at = self.at??;
        if self.plain || self.colon > from || at + 1 >= end {
            return None;
        }
        self.plain = !(secretish(&text[from..at]) || shaped(&text[at + 1..end]));
        (!self.plain).then(|| &text[from..at])
    }
}

/// End of one secret value starting at `start`, including quoted/escaped whitespace; `inside`:
/// the quote its word opened before the value (`'API_KEY=a b'`). Only a quote at the value's
/// start or right after a closed one opens: text before the value and a mid-word apostrophe
/// (`it's`, `don't`) are prose, never a quote that hides what follows. An open quote hides to EOF.
fn value_end(text: &str, start: usize, inside: Option<char>) -> usize {
    let (mut quote, mut ansi, mut escaped) = (inside, false, false);
    let (mut may_open, mut dollar) = (inside.is_none(), false);
    for (offset, c) in text[start..].char_indices() {
        if escaped { escaped = false; continue; }
        if let Some(q) = quote {
            if c == '\\' && (q == '"' || ansi) { escaped = true; }
            else if c == q { (quote, ansi, may_open) = (None, false, true); }
            continue;
        }
        if c.is_whitespace() { return start + offset; }
        if c == '\\' { (escaped, may_open, dollar) = (true, false, false); continue; }
        if (may_open || dollar) && matches!(c, '\'' | '"') {
            (quote, ansi, may_open, dollar) = (Some(c), dollar && c == '\'', false, false);
            continue;
        }
        (dollar, may_open) = (may_open && c == '$', false);
    }
    text.len()
}

/// Where the first secret's value inside `word` begins: after the `:` of a key named like a secret's, in the same word
/// (`{"user":"alex","password":"a b"}`, `token:abc`); in quotes one that holds a secret word, else one that ends in it.
fn valued(word: &str) -> Option<usize> {
    /// A secret word is spelled within this much of a name, the signs between its letters as one.
    const WORD: usize = 64;
    // the name so far, and how much of it an earlier `:` had looked through
    let (mut name, mut seen, mut from) = (String::new(), 0, 0);
    let mut quoted = word.starts_with(['"', '\'']);
    for (i, sign) in word.match_indices(['{', ',', '[', '(', ':']) {
        for c in word[from..=i].chars() {
            if c.is_alphanumeric() { name.push(c) } else if !name.ends_with('-') { name.push('-') }
        }
        from = i + 1;
        if sign != ":" {
            (seen, quoted) = (0, word[from..].starts_with(['"', '\'']));
            name.clear();
        } else if follows(word, i) {
            let near = |at: usize| &name[name.floor_char_boundary(at.saturating_sub(WORD))..];
            if if quoted { secretish(near(seen)) } else { secret_at_end(near(name.len())) } {
                return Some(from);
            }
            seen = name.len();
        }
    }
    None
}

/// Whether a value follows the `:` at `i` of `word`: never a path's "::" (`std::token::parse`).
fn follows(word: &str, i: usize) -> bool {
    let b = word.as_bytes();
    i + 1 < b.len() && b[i + 1] != b':' && (i == 0 || b[i - 1] != b':')
}

/// How long the token is that `rest` begins with, where it has a known secret's shape.
fn quoted_token(rest: &str) -> Option<usize> {
    let long = SECRET_SHAPE.iter().find(|s| rest.starts_with(**s))?.len() + 12;
    let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c))).unwrap_or(rest.len());
    (end >= long).then_some(end)
}

/// End of a value after a key inside a word: a quoted value through its closing quote (to the
/// end of the text when it never closes), else to the first `,`, `}`, `]` or whitespace.
fn json_value_end(text: &str, start: usize) -> usize {
    let rest = &text[start..];
    if let Some(q) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let mut escaped = false;
        for (i, c) in rest.char_indices().skip(1) {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                _ if c == q => return start + i + 1,
                _ => {}
            }
        }
        return text.len();
    }
    start + rest.find(|c: char| c.is_whitespace() || matches!(c, ',' | '}' | ']')).unwrap_or(rest.len())
}

/// `text` with every "-----BEGIN … PRIVATE KEY-----" block replaced by "[redacted]".
fn pem_out(text: &str, lines: bool) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find("-----BEGIN ") {
        let Some(end) = rest[i..].find("PRIVATE KEY-----").map(|e| i + e) else { break };
        let close = rest[end + 16..].find("PRIVATE KEY-----").map_or(rest.len(), |e| end + 16 + e + 16);
        out.push_str(&rest[..i]);
        mask(&mut out, &rest[i..close], lines);
        rest = &rest[close..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_values_preserve_following_nonsecret_arguments() {
        for source in [
            "tool --password 'alpha beta' tail",
            "tool '--password' \"alpha beta\" tail",
            "tool --password \"alpha\\\" beta\" tail",
            "tool --password alpha\\ beta tail",
            "tool --password '-alpha beta' tail",
            "tool --password $'alpha\\' beta' tail",
            "tool --password $'alpha\\\\ beta' tail",
        ] {
            assert_eq!(redact(source).split("[redacted]").last(), Some(" tail"), "{source}");
            assert!(!redact(source).contains("alpha") && !redact(source).contains("beta"));
        }
        assert_eq!(redact("PASSWORD='alpha beta' tool"), "PASSWORD=[redacted] tool");
        assert_eq!(redact("PASSWORD=$'alpha\\' beta' tool"), "PASSWORD=[redacted] tool");
        assert_eq!(redact("tool --password 'alpha beta"), "tool --password [redacted]");
        assert_eq!(redact("curl -H 'Authorization: Bearer alpha' tail"), "curl -H 'Authorization: Bearer [redacted] tail");
        assert_eq!(redact("tool 'ordinary quoted words' tail"), "tool 'ordinary quoted words' tail");
        assert_eq!(redact("tool --password --user alex"), "tool --password --user alex");
        // a known secret's shape under a name that says nothing (terminum-kanban.md AC-296's command line)
        let pat = ["ghp", "0123456789abcdef0123"].join("_");
        assert_eq!(redact(&format!("env GH_PAT='{pat}' codex --yolo")), "env GH_PAT=[redacted] codex --yolo");
        assert_eq!(redact(&format!("GH_PAT=$'{pat}' codex")), "GH_PAT=[redacted] codex");
        assert_eq!(redact("env PROFILE=sk-short codex"), "env PROFILE=sk-short codex");
    }

    /// terminum-boss.md AC-330: a tool's input is JSON, and AC-331: a file keeps its line numbers.
    #[test]
    fn a_text_under_a_secrets_name_is_hidden_and_a_files_lines_stay_where_they_were() {
        let mut v = serde_json::json!({"env": {"DB_PASSWORD": "hunter2", "USER": "alex"}, "api_key": ["one", "two"], "tokens": 12, "secret": {"note": "plain"}, "token": ""});
        redact_json(&mut v);
        assert_eq!(v, serde_json::json!({"env": {"DB_PASSWORD": "[redacted]", "USER": "alex"}, "api_key": ["[redacted]", "[redacted]"], "tokens": 12, "secret": {"note": "plain"}, "token": ""}));
        // a command as the list of its words
        let mut words = serde_json::json!(["mysql", "--password", "hunter2", "--api-key", "--quiet", "--token=abc", "db", "password", "kept"]);
        redact_json(&mut words);
        assert_eq!(words, serde_json::json!(["mysql", "--password", "[redacted]", "--api-key", "--quiet", "--token=[redacted]", "db", "password", "kept"]));
        let begin = ["-----BEGIN RSA", "PRIVATE KEY-----"].join(" ");
        for text in ["one\nPASSWORD=\"a\nb\nc\" two\nthree".to_string(), format!("k:\n{begin}\nabc\ndef\n{}\nend", begin.replace("BEGIN", "END")),
                     "a\ntoken: 'never\nclosed\n".into(), "x\npassword =\n\"y\nz\"\nlast".into(), "{\"token\":\"a\nb\"}\nc".into(), "plain\r\ntext\n".into()] {
            let shown = redact_lines(&text);
            assert_eq!(shown.matches('\n').count(), text.matches('\n').count(), "{shown:?}");
            assert_eq!(shown.replace('\n', ""), redact(&text).replace('\n', ""));
        }
        assert_eq!(redact_lines("PASSWORD=\"a\nb\" kept\nnext"), "PASSWORD=[redacted]\n kept\nnext");
    }

    /// terminum-boss.md AC-330: a tool's input and its output are often JSON without a space.
    #[test]
    fn a_token_inside_compact_json_is_hidden_whatever_its_key() {
        let pat = ["ghp", "0123456789abcdef0123"].join("_");
        for (source, kept) in [
            (format!(r#"{{"note":"{pat}","n":1}}"#), r#"{"note":"[redacted]","n":1}"#),
            (format!(r#"["a","{pat}"]"#), r#"["a","[redacted]"]"#),
            (format!(r#"{{"note":"{pat}","password":"x y"}} tail"#), r#"{"note":"[redacted]","password":[redacted]} tail"#),
            (format!(r#"{{"password":"x y","note":"{pat}"}} tail"#), r#"{"password":[redacted],"note":"[redacted]"} tail"#),
            (format!(r#"{{\"note\":\"{pat}\"}}"#), r#"{\"note\":\"[redacted]\"}"#),
            // a name of any length, one that is a token itself, and one after others in the same word
            (format!(r#"{{"password_{0}":"x y","n":1}}"#, "a".repeat(99)), &format!(r#"{{"password_{0}":[redacted],"n":1}}"#, "a".repeat(99))),
            (format!(r#"{{"{pat}password":"x y","n":1}}"#), r#"{"[redacted]":[redacted],"n":1}"#),
            (format!(r#"{{\"{pat}password\":\"x\",\"n\":1}}"#), r#"{\"[redacted]\":[redacted],\"n\":1}"#),
            (r#"{"at":"10:20:30","https://x/{0}/token":"y"}"#.replace("{0}", &"b".repeat(99)), &format!(r#"{{"at":"10:20:30","https://x/{0}/token":[redacted]}}"#, "b".repeat(99))),
            (format!("password{}:x", "_".repeat(99)), &format!("password{}:[redacted]", "_".repeat(99))),
            (r#"{"n":{"token":"x"}},password=y"#.to_string(), r#"{"n":{"token":[redacted]}},password=[redacted]"#),
        ] {
            assert_eq!(redact(&source), kept, "{source}");
        }
        for plain in [r#"{"file":"sk-short","n":1}"#, "docs/sk-learn-integration-guide.md", r#"{"a":"b","c":"eyJ"}"#] {
            assert_eq!(redact(plain), plain, "{plain}");
        }
    }

    /// terminum-boss.md AC-330: a search redacts what it finds within its ten seconds, whatever a tool printed.
    #[test]
    fn a_long_word_takes_time_by_its_length_alone() {
        let took = |text: String| {
            let from = std::time::Instant::now();
            redact(&text);
            from.elapsed()
        };
        for word in ["token-", "a-", "a:", "\"n\":1,", "\"input_tokens\":1,", "\"a", "to-ken_", "\"a:", "-:", "{\"token\":1},", "\"ghp_0123456789abcdef\","] {
            // 16 times as long: 16 times the time, where each piece read the whole word anew 256 times
            let of = |n: usize| (0..3).map(|_| took(word.repeat(n / word.len()))).min().unwrap();
            let (short, long) = (of(8 << 10), of(128 << 10));
            assert!(long < short * 100, "of {word:?} 8 KB took {short:?}, 128 KB {long:?}");
        }
    }

    #[test]
    fn apostrophes_in_prose_never_hide_the_rest_of_a_prompt() {
        for (source, kept) in [
            ("Fix the token: it's broken. Then rename the module", "Fix the token: [redacted] broken. Then rename the module"),
            ("We don't send a bearer token yet, so add one", "We don't send a bearer [redacted] yet, so add one"),
            ("don't print password: hunter2 and then run make test", "don't print password: [redacted] and then run make test"),
            ("it's set: API_TOKEN=abc123 and the user's tests pass", "it's set: API_TOKEN=[redacted] and the user's tests pass"),
            ("run \"tool --password alpha\" then report", "run \"tool --password [redacted] then report"),
        ] {
            assert_eq!(redact(source), kept, "{source}");
        }
    }

    #[test]
    fn a_value_quoted_from_before_its_name_or_in_parts_stays_hidden() {
        assert_eq!(redact("env 'API_KEY=alpha beta' tool"), "env 'API_KEY=[redacted] tool");
        assert_eq!(redact("env \"API_KEY=alpha \\\" beta\" tool"), "env \"API_KEY=[redacted] tool");
        assert_eq!(redact("tool --password 'alpha beta'\"gamma delta\" tail"), "tool --password [redacted] tail");
        assert_eq!(redact("tool --password $'alpha beta' tail"), "tool --password [redacted] tail");
    }

    #[test]
    fn spaced_assignments_hyphenated_names_and_compact_json() {
        for (source, kept) in [
            ("export API_KEY = \"abc def\" then", "export API_KEY = [redacted] then"),
            ("API_KEY =abc then", "API_KEY =[redacted] then"),
            ("API_KEY= abc then", "API_KEY= [redacted] then"),
            ("curl -H 'X-API-Key: abc' tail", "curl -H 'X-API-Key: [redacted] tail"),
            ("x-auth-token: abc tail", "x-auth-token: [redacted] tail"),
            ("--api-key abc tail", "--api-key [redacted] tail"),
            (r#"post {"password":"a b"} tail"#, r#"post {"password":[redacted]} tail"#),
            (r#"{"user":"alex","api_key":"x\"y","n":1}"#, r#"{"user":"alex","api_key":[redacted],"n":1}"#),
            (r#"{"token":12345,"user":"alex"}"#, r#"{"token":[redacted],"user":"alex"}"#),
            ("token:abc tail", "token:[redacted] tail"),
            (r#"{"token":"QWxhZGRpbg=="} tail"#, r#"{"token":[redacted]} tail"#),
            ("token:abc=def tail", "token:[redacted] tail"),
            (r#"{"password":"p=w","n":1}"#, r#"{"password":[redacted],"n":1}"#),
            ("TOKEN := abc tail", "TOKEN := [redacted] tail"),
            ("API_KEY ?= abc tail", "API_KEY ?= [redacted] tail"),
            ("client_secret:abc tail", "client_secret:[redacted] tail"),
            (r#"{"secretKey":"abc"}"#, r#"{"secretKey":[redacted]}"#),
            ("MAX_TOKENS=abc tail", "MAX_TOKENS=[redacted] tail"),
            (r#"{"password":"never closed"#, r#"{"password":[redacted]"#),
        ] {
            assert_eq!(redact(source), kept, "{source}");
        }
        for plain in ["a = b and x == y", "the token is new = fine", "https://example.com:8080/a", r#"{"user":"alex","n":1}"#, "token == x", "token => token.trim()", "cargo test std::token::parse",
                      "docker pull secrets-manager:latest", "go_to_kennel=1", "tokens:5"] {
            assert_eq!(redact(plain), plain, "{plain}");
        }
    }

    #[test]
    fn non_ascii_text_around_values_is_cut_on_character_boundaries() {
        // a quote opened inside the value's word is not followed (SECURITY.md: Sent history)
        assert_eq!(redact("é=x TOKEN=é'ü ö' tail"), "é=x TOKEN=[redacted] ö' tail");
        assert_eq!(redact("пароль --password 'ü ö' ещё"), "пароль --password [redacted] ещё");
        assert_eq!(redact("TOKEN=\"ü"), "TOKEN=[redacted]");
    }
}
