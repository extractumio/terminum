// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Which servers a state names, and what of the old ones a relocated copy still names (terminum-lifecycle.md
//! AC-297): a value that IS a pane key, a key prefix, a web pane's key or a server id of a changed or dropped server
//! is a structured leftover and fails the relocation; text that only CONTAINS such a prefix (a task's body, an
//! event's data) is counted in the report, and where it names a dropped one, listed there.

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

/// The task a row of `table` belongs to, as SQL over that row: its number.
fn task_of(conn: &Connection, table: &str) -> Result<&'static str, String> {
    if table == "tasks" {
        return Ok("number");
    }
    let has: bool = conn.query_row("SELECT COUNT(*) > 0 FROM pragma_table_info(?1) WHERE name = 'task'", [table], |r| r.get(0)).map_err(sql)?;
    Ok(if has { "(SELECT number FROM tasks WHERE id = task)" } else { "NULL" })
}

/// Fails on a structured value naming a server in `gone`, or a pane a project scope removed (`map.pane_left`), in the
/// store at `store` or the JSON at `paths`; counts free text that mentions a server in `gone`, and says where free
/// text names one of `dropped` (it is kept, never removed).
pub fn check(store: &Path, paths: &[&Path], gone: &BTreeSet<String>, dropped: &BTreeSet<String>, map: &super::map::Map, report: &mut Report) -> Result<(), String> {
    if gone.is_empty() && !map.scoped() {
        return Ok(());
    }
    let mut found: Vec<String> = Vec::new();
    let mut kept: BTreeSet<String> = BTreeSet::new();
    let needles = |ids: &BTreeSet<String>| ids.iter().map(|id| format!("tmux:{id}:")).collect::<Vec<_>>();
    let (old, lost) = (needles(gone), needles(dropped));
    let mentions = |s: &str, of: &[String]| of.iter().any(|n| s.contains(n.as_str()));
    let old_server = |s: &str| id_of(s).is_some_and(|id| gone.contains(&id));
    let left = |s: &str| old_server(s) || map.pane_left(s);
    let conn = Connection::open(store).map_err(sql)?;
    for (table, column) in text_columns(&conn)? {
        let task = task_of(&conn, &table)?;
        let mut st = conn.prepare(&format!("SELECT \"{column}\", {task} FROM \"{table}\" WHERE typeof(\"{column}\") = 'text' AND instr(\"{column}\", ':') > 0")).map_err(sql)?;
        let values = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?))).map_err(sql)?;
        let past = super::store::of_past(&table, &column);
        for v in values {
            let (v, number) = v.map_err(sql)?;
            if if past { old_server(&v) } else { left(&v) } {
                found.push(format!("{table}.{column}: {v}"));
            } else if mentions(&v, &old) {
                report.add(&format!("{table}.{column}"), "free text naming an old server", 1);
                if mentions(&v, &lost) {
                    kept.insert(number.map_or(format!("{table}.{column}"), |n| format!("{table}.{column} (task {n})")));
                }
            }
        }
    }
    let mut files = Vec::new();
    for path in paths {
        json_files(path, &mut files);
    }
    for (name, v) in &files {
        let file = name.rsplit('/').next().unwrap_or(name);
        let mut text = 0;
        visit(v, &mut |s| {
            if left(s) {
                found.push(format!("{name}: {s}"));
            } else if mentions(s, &old) {
                text += 1;
                if mentions(s, &lost) {
                    kept.insert(file.to_string());
                }
            }
        });
        report.add(file, "free text naming an old server", text);
    }
    if !kept.is_empty() {
        report.note(format!("free text naming a dropped server is kept as written, in: {}", kept.into_iter().collect::<Vec<_>>().join(", ")));
    }
    if found.is_empty() {
        return Ok(());
    }
    let more = found.len().saturating_sub(20);
    found.truncate(20);
    Err(format!("Old places are left in structured fields, so nothing was written:\n  {}{}", found.join("\n  "),
        if more > 0 { format!("\n  … and {more} more") } else { String::new() }))
}
