// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Sent history from the page (AC-90), kept in the message history (`crate::messages`):
//! `sent {text, agent, line}` keeps what stood at the cursor of the shown pane when the user
//! pressed Enter, and the history line it began on (a coding agent whose hooks spoke gives its
//! prompt itself, sock.rs: the page's only leaves its line for it); `sentget {n}` answers
//! `sentone {sid, n, total, item, host, path}`, the n-th newest of the shown pane's project, and
//! `sentget {id}` `sentone {sid, id, item}`, that message (the Message history's way to it, AC-151); `sentmarks` answers `sentmarks {sid, items: [{n, prompt, text}],
//! ends: [{n, prompt, text}], asked: [{n, text}]}`, where the newest MARKS of the shown pane's own messages, of its
//! agent's answers' ends (answers.rs) and its quotes asked about (AC-37, `asked_at`) stand now, found by their text near their line.
//! `askno` answers `askno {sid, n}`, the shown pane's next question number (AC-37 Ask). Every
//! page hears `sentnew {host, path, key}` when a project gained one (in pane `key`).

use std::sync::Arc;

use serde_json::{json, Value};

use super::Page;
use crate::app::Shared;

/// Keeps `text` sent in pane `key` of project (`host`, `path`) and tells the pages; a failure
/// is logged (the user's command went to the terminal all the same). `info`: {agent, via,
/// line, sender} (sender: `human` unless said).
pub async fn keep(app: &Shared, host: &str, path: &str, key: &str, text: &str, info: Value) {
    let Some(kept) = app.sent.accept(key, text).filter(|_| !path.is_empty()) else { return };
    let line = info["line"].as_i64().or_else(|| app.sent.take_hint(key, text));    // a hook's prompt: where the page saw it
    let str_of = |k: &str| info[k].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let mut m = crate::messages::Message {
        at: crate::inputs::now_ms(), sender: str_of("sender").unwrap_or_else(|| crate::tasks::store::HUMAN.into()), via: str_of("via").unwrap_or_else(|| "page".into()),
        agent: str_of("agent"), pane: key.to_string(), line, host: host.to_string(), cwd: path.to_string(), title: Some(title_of(app, key)).filter(|t| !t.is_empty()), text: kept, ..Default::default()
    };
    let (a, text) = (app.clone(), m.text.clone());
    // the projects' lock is held across their file's save: off the async workers, as the store
    let kept = crate::http::off(move || {
        if let Some((id, name)) = crate::hosts::place::project_of_key(&a, &m.pane) {   // a member's, else its host's (AC-290)
            (m.project, m.project_name) = (Some(id), Some(name));
        }
        a.tasks.with(|tx| {
            m.tasks = Some(crate::tasks::marks::of_session(tx, &m.pane)?.join(",")).filter(|t| !t.is_empty());
            crate::messages::insert(tx, &m)
        })
    }).await;
    match kept {
        Ok(_) => app.pages.tell(&json!({"t": "sentnew", "host": host, "path": path, "key": key}).to_string()),
        Err(e) => {
            tracing::warn!(event = "sent.unsaved", error = %e);
            app.sent.unaccept(key, &text);
        }
    }
}

/// The title of session `key`; empty where no list has it.
pub(crate) fn title_of(app: &Shared, key: &str) -> String {
    super::marks::find_item(&app.layout.read(), key).and_then(|it| it["title"].as_str().map(str::to_string)).unwrap_or_default()
}

/// `at`: the pane shown when the page sent it: what was typed there stays that pane's (AC-132).
pub async fn handle(app: &Shared, page: &Arc<Page>, msg: &Value, at: super::client::At) {
    let t = msg["t"].as_str().unwrap_or("");
    let agent = msg["agent"].as_str().filter(|a| !a.is_empty());
    let shown_key = at.as_ref().map(|(k, ..)| k.clone());
    let hooked = shown_key.as_ref().is_some_and(|k| app.hooks.has(k));
    let line = msg["line"].as_i64();
    if t == "sent" && agent.is_some() && hooked {
        // its hooks give the prompt exactly; where it stood is the page's
        if let (Some(key), Some(line), Some(text)) = (shown_key, line, msg["text"].as_str()) {
            app.sent.hint(&key, text, line);
        }
        return;
    }
    if t == "sentmarks" {
        let (app, page) = (app.clone(), page.clone());
        tokio::spawn(async move { marks(&app, &page).await });
        return;
    }
    // the project: the pane's host ("local" for every server of this Mac) and folder
    let got = match &at {
        None => Err("No pane is shown.".to_string()),
        Some((key, server, pane)) => super::client::cwd_of(server, pane).await.map(|path| (key.clone(), server.name.clone(), path)),
    };
    let (key, host, path) = match got {
        Ok(got) => got,
        Err(e) => {
            super::client::request_error(page, msg, e);
            return;
        }
    };
    if t == "askno" {
        let (a, h, p, k) = (app.clone(), host.clone(), path.clone(), key.clone());
        let next = crate::http::off(move || {
            let sent = a.tasks.with(|tx| crate::messages::highest_quote(tx, &k))?;
            a.sent.next_question(&h, &p, &k, sent)
        });
        match next.await {
            Ok(n) => super::client::reply(page, msg, json!({"t": "askno", "sid": key, "n": n})),
            Err(e) => super::client::reply(page, msg, json!({"t": "askno", "sid": key, "error": format!("The quote's number could not be kept: {e}")})),
        };
        return;
    }
    if t == "asked" || t == "askedmarks" {
        return asked(app, page, msg, &key, &host, &path).await;
    }
    if t == "sent" {
        let text = msg["text"].as_str().unwrap_or("");
        return keep(app, &host, &path, &key, text, json!({"agent": agent, "via": "page", "line": line})).await;
    }
    if let Some(id) = msg["id"].as_i64() {
        let item = crate::tasks::api::store(app, move |tx| crate::messages::by_id(tx, id)).await;
        let answer = match item {
            Ok(item) => json!({"t": "sentone", "sid": key, "id": id, "item": item}),
            Err(e) => json!({"t": "sentone", "sid": key, "id": id, "error": e}),
        };
        super::client::reply(page, msg, answer);
        return;
    }
    let n = msg["n"].as_u64().unwrap_or(0) as usize;
    let (h, p) = (host.clone(), path.clone());
    let answer = match crate::tasks::api::store(app, move |tx| crate::messages::nth_of_folder(tx, &h, &p, n)).await {
        Ok((total, item)) => json!({"t": "sentone", "sid": key, "n": n, "total": total, "item": item, "host": host, "path": path}),
        Err(e) => json!({"t": "sentone", "sid": key, "n": n, "error": e}),
    };
    super::client::reply(page, msg, answer);
}

/// `asked {n, text, line}` keeps a quote the shown pane was asked about (AC-37) and tells
/// every page `askednew {key}`; both it and `askedmarks` answer `askedmarks {sid, items: [{n,
/// text, line}]}`, the pane's quotes, which the page underlines where they stand.
async fn asked(app: &Shared, page: &Arc<Page>, msg: &Value, key: &str, host: &str, path: &str) {
    let (a, h, p, k) = (app.clone(), host.to_string(), path.to_string(), key.to_string());
    let keep = msg["t"] == "asked";
    let (n, text, line) = (msg["n"].as_u64(), msg["text"].as_str().unwrap_or("").to_string(), msg["line"].as_i64());
    let (kept, items) = tokio::task::spawn_blocking(move || {
        let kept = match (keep, n, line) {
            (false, ..) => Ok(false),
            (true, Some(n), Some(line)) if !text.trim().is_empty() => a.sent.keep_asked(&h, &p, &k, n, &text, line).map(|_| true),
            (true, ..) => Err("a quote needs its number, text and line".to_string()),
        };
        (kept, a.sent.asked_of(&h, &p, &k))
    }).await.unwrap_or_else(|e| (Err(e.to_string()), Vec::new()));
    match kept {
        Ok(true) => app.pages.tell(&json!({"t": "askednew", "key": key}).to_string()),
        Ok(false) => {}
        Err(e) => tracing::warn!(event = "asked.unsaved", error = %e),
    }
    page.send_json(&json!({"t": "askedmarks", "sid": key, "items": items}));
}

/// How far from the line kept an asked quote is looked for, in lines: the numbers its wavy line
/// goes by (web/static/asked.js).
const ASKED_NEAR: i64 = 30;
const ASKED_FAR: i64 = 3000;       // a quote of ASKED_FAR_MIN characters (white space as one) or more
const ASKED_FAR_MIN: usize = 16;   // a shorter one that far is too likely another text

/// Where each quote asked about (`asked`: [{text, line}], the line its selection began on, AC-37)
/// stands in `rows` now: [{n, text}], its text (or, selected in rendered Markdown, the part of it
/// its source has) nearest that line, never its copy in the message sent (a Markdown quote: its
/// rows start with ">", in an agent's prompt after its mark), one not found left out.
fn asked_at(rows: &[(i64, String)], asked: &[Value]) -> Vec<Value> {
    let (Some((first, _)), Some((last, _))) = (rows.first(), rows.last()) else { return Vec::new() };
    // (text, line, reach) of each whose lines the history still has
    let quotes: Vec<(&str, i64, i64)> = asked.iter().filter_map(|q| {
        let (text, line) = (q["text"].as_str()?, q["line"].as_i64()?);
        let long = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().count() >= ASKED_FAR_MIN;
        let reach = if long { ASKED_FAR } else { ASKED_NEAR };
        (line + reach >= *first && line - reach <= *last).then_some((text, line, reach))
    }).collect();
    if quotes.is_empty() {
        return Vec::new();
    }
    let quoted = |t: &str| t.trim_start().trim_start_matches(['\u{276f}', '\u{203a}']).trim_start().starts_with('>');
    let own: Vec<(i64, &str)> = rows.iter().map(|(n, t)| (*n, if quoted(t) { "" } else { t.as_str() })).collect();
    let texts: Vec<(&str, i64)> = quotes.iter().map(|&(text, line, _)| (text, line)).collect();
    super::bookmarks_find::find_all(&own, &texts).into_iter().zip(quotes).filter_map(|(at, (text, line, reach))| {
        let at = at.filter(|f| f.size > 0 && (f.n - line).abs() <= reach)?;
        Some(json!({"n": at.n, "text": first_line(text)}))
    }).collect()
}

/// A text's first line with words, 120 characters at most: what a mark's tip says.
fn first_line(text: &str) -> String {
    crate::termtext::first_line(text, 120).unwrap_or_default()
}

/// The newest messages of the shown pane's own placed on the sent history's strip (AC-90).
const MARKS: usize = 200;

/// Where the shown pane's newest MARKS messages stand now: each found by its text nearest the
/// line it was sent on, an agent's prompt kept without a line on its transcript's last such
/// prompt row (one not found is left out); read beside typing.
async fn marks(app: &Shared, page: &Arc<Page>) {
    let Some((key, server, pane, ctl)) = super::find::shown(page) else { return };
    let Ok((_, s, path)) = super::client::shown_cwd(page).await else { return };
    let (a, host, k) = (app.clone(), s.name.clone(), key.clone());
    let (sent, ends, asked) = tokio::task::spawn_blocking(move || {
        let sent = a.tasks.with(|tx| crate::messages::of_pane(tx, &k, MARKS)).unwrap_or_else(|e| { tracing::warn!(event = "sentmarks.unread", error = %e); Vec::new() });
        let ends = a.sent.ends_of_pane(&host, &path, &k, MARKS).into_iter().map(|(t, l, p)| (t, Some(l), p)).collect::<Vec<_>>();
        (sent, ends, a.sent.asked_of(&host, &path, &k))
    }).await.unwrap_or_default();
    let (items, ends, asked) = if sent.is_empty() && ends.is_empty() && asked.is_empty() { Default::default() } else {
        let rows = match super::find::rows_of(&server, &pane, &ctl, app.cfg.history, None).await {
            Ok(rows) => rows,
            Err(e) => return tracing::debug!(event = "sentmarks.unread", error = %e),
        };
        tokio::task::spawn_blocking(move || {
            let rows: Vec<(i64, String)> = rows.into_iter().map(|(n, t, _)| (n, t)).collect();
            // each as its transcript shows it (a folded paste left out: crate::sent::findable)
            // an agent's prompt only on its prompt row (find_each), not where it is quoted
            let placed = |list: Vec<(String, Option<i64>, bool)>| -> Vec<Value> {
                let texts: Vec<super::bookmarks_find::Wanted> = list.into_iter()
                    .map(|(t, hint, prompt)| super::bookmarks_find::Wanted { text: crate::sent::findable(&t), hint, prompt })
                    .filter(|w| !w.text.is_empty()).collect();
                super::bookmarks_find::find_each(&rows, &texts).into_iter().zip(texts)
                    .filter_map(|(n, w)| Some(json!({"n": n?, "prompt": w.prompt, "text": first_line(&w.text)})))
                    .collect()
            };
            (placed(sent), placed(ends), asked_at(&rows, &asked))
        }).await.unwrap_or_default()
    };
    page.send_json(&json!({"t": "sentmarks", "sid": key, "items": items, "ends": ends, "asked": asked}));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AC-37, AC-90: a quote asked about is placed where its text stands, never at its copy in
    /// the message sent, also when the line kept is nearer that copy (tmux numbered its lines anew);
    /// one selected in rendered Markdown by the part its source has; none where only a look-alike is.
    #[test]
    fn ac37_an_asked_quote_is_placed_at_its_text_not_its_copy_sent() {
        let mut rows: Vec<(i64, String)> = ["⏺ The retry loop never resets", "  its counter after a success.", "", "❯\u{a0}> Quote #0007", "  > The retry loop never resets", "  its counter after a success.", "", "  why?",
            "⏺ Because the reset sits in the error path.", "  1. First the counter grows on every failed attempt", "  2. Then nothing clears it once a later attempt passes"]
            .iter().enumerate().map(|(i, t)| (100 + i as i64, t.to_string())).collect();
        rows.push((5000, "  the error path again".into()));
        let quote = "The retry loop never resets\nits counter after a success.";
        let list = "First the counter grows on every failed attempt\nThen nothing clears it once a later attempt passes";
        let asked: Vec<Value> = [(quote, 100), (quote, 105), ("not in the history at all", 100), (list, 109), ("error path", 4990), ("the error path again", 3000), ("error path", 3000), (quote, 9000)]
            .iter().map(|(text, line)| json!({"text": text, "line": line})).collect();
        let at = asked_at(&rows, &asked);
        assert_eq!(at.iter().map(|v| v["n"].as_i64().unwrap()).collect::<Vec<_>>(), [100, 100, 109, 5000, 5000],
            "the line kept beside the copy still finds the text; a list's items without their numbers; a short one only near its line; one not there or too far is left out");
        assert_eq!(at[0]["text"], "The retry loop never resets", "its tip: the first line");
        assert!(asked_at(&[], &asked).is_empty(), "no history: nothing placed");
    }
}
