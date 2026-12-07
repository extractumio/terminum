// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Which servers a state names, and what of the old ones a relocated copy still names (terminum-lifecycle.md
//! AC-297): a value that IS a pane key, a key prefix, a web pane's key or a server id of a changed or dropped server
//! is a structured leftover and fails the relocation; text that only CONTAINS such a prefix (a task's body, an
//! event's data) is counted in the report.

use std::collections::BTreeSet;
use std::path::Path;

use rusqlite::Connection;
use serde_json::Value;

use super::map::split_id;
use super::store::sql;
use super::Report;

/// The server id a key names: a pane key, a key prefix, a web pane's key holding a pane key.
pub fn id_of_key(value: &str) -> Option<String> {
    if let Some((h, s, _)) = crate::tmux::parse_key(value) {
        return Some(format!("{h}:{s}"));
    }
    if let Some(inner) = value.strip_prefix("web:") {
        let [_, id]: [String; 2] = serde_json::from_str(inner).ok()?;
        return crate::tmux::parse_key(&id).map(|(h, s, _)| format!("{h}:{s}"));
    }
    value.strip_prefix("tmux:").and_then(|p| p.strip_suffix(':')).filter(|id| split_id(id).is_some()).map(str::to_string)
}

/// The same, or a server id itself (`<name>:<socket>`, as layout.json's servers are keyed).
fn id_of(value: &str) -> Option<String> {
    id_of_key(value).or_else(|| split_id(value).map(|_| value.to_string()))
}

/// Every string and object key in `v`.
pub fn visit(v: &Value, f: &mut impl FnMut(&str)) {
    match v {
        Value::String(s) => f(s),
        Value::Array(a) => a.iter().for_each(|e| visit(e, f)),
        Value::Object(o) => o.iter().for_each(|(k, e)| {
            f(k);
            visit(e, f)
        }),
        _ => {}
    }
}

/// The JSON files at `path` (a file, or a folder's, recursively; attachments hold none): `*.json`, and `*.jsonl` a
/// line each.
fn json_files(path: &Path, out: &mut Vec<(String, Value)>) {
    if path.is_dir() {
        if path.file_name().is_some_and(|n| n == "attachments") {
            return;
        }
        for e in std::fs::read_dir(path).into_iter().flatten().flatten() {
            json_files(&e.path(), out);
        }
        return;
    }
    let lines = match path.extension().and_then(|x| x.to_str()) {
        Some("json") => false,
        Some("jsonl") => true,
        _ => return,
    };
    let Ok(text) = std::fs::read_to_string(path) else { return };
    let name = path.display().to_string();
    if lines {
        out.extend(text.lines().filter_map(|l| serde_json::from_str(l).ok()).map(|v| (name.clone(), v)));
    } else {
        out.extend(serde_json::from_str(&text).ok().map(|v| (name, v)));
    }
}

/// Every server id the JSON files at `dir` name in a structured value.
pub fn ids_in_files(dir: &Path) -> BTreeSet<String> {
    let mut files = Vec::new();
    json_files(dir, &mut files);
    let mut ids = BTreeSet::new();
    for (_, v) in &files {
        visit(v, &mut |s| ids.extend(id_of_key(s)));
    }
    ids
}

/// The tables and text columns a leftover may hide in: every table but full-text search's own.
fn text_columns(conn: &Connection) -> Result<Vec<(String, String)>, String> {
    let mut st = conn.prepare(
        "SELECT m.name, c.name FROM sqlite_master m, pragma_table_info(m.name) c WHERE m.type = 'table' AND m.sql NOT LIKE 'CREATE VIRTUAL%' \
         AND NOT EXISTS (SELECT 1 FROM sqlite_master v WHERE v.sql LIKE 'CREATE VIRTUAL%' AND m.name LIKE v.name || '\\_%' ESCAPE '\\') \
         AND (c.type = '' OR c.type LIKE '%TEXT%' OR c.type LIKE '%CHAR%')").map_err(sql)?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

/// Fails on a structured value naming a server in `gone` in the store at `store` or the JSON at `paths`; counts
/// free text that mentions one.
pub fn check(store: &Path, paths: &[&Path], gone: &BTreeSet<String>, report: &mut Report) -> Result<(), String> {
    if gone.is_empty() {
        return Ok(());
    }
    let mut found: Vec<String> = Vec::new();
    let needles: Vec<String> = gone.iter().map(|id| format!("tmux:{id}:")).collect();
    let mentions = |s: &str| needles.iter().any(|n| s.contains(n.as_str()));
    let conn = Connection::open(store).map_err(sql)?;
    for (table, column) in text_columns(&conn)? {
        let mut st = conn.prepare(&format!("SELECT \"{column}\" FROM \"{table}\" WHERE typeof(\"{column}\") = 'text' AND instr(\"{column}\", ':') > 0")).map_err(sql)?;
        let values = st.query_map([], |r| r.get::<_, String>(0)).map_err(sql)?;
        for v in values {
            let v = v.map_err(sql)?;
            if id_of(&v).is_some_and(|id| gone.contains(&id)) {
                found.push(format!("{table}.{column}: {v}"));
            } else if mentions(&v) {
                report.add(&format!("{table}.{column}"), "free text naming an old server", 1);
            }
        }
    }
    let mut files = Vec::new();
    for path in paths {
        json_files(path, &mut files);
    }
    for (name, v) in &files {
        let mut text = 0;
        visit(v, &mut |s| {
            if id_of(s).is_some_and(|id| gone.contains(&id)) {
                found.push(format!("{name}: {s}"));
            } else if mentions(s) {
                text += 1;
            }
        });
        report.add(name.rsplit('/').next().unwrap_or(name), "free text naming an old server", text);
    }
    if found.is_empty() {
        return Ok(());
    }
    let more = found.len().saturating_sub(20);
    found.truncate(20);
    Err(format!("Old places are left in structured fields, so nothing was written:\n  {}{}", found.join("\n  "),
        if more > 0 { format!("\n  … and {more} more") } else { String::new() }))
}
