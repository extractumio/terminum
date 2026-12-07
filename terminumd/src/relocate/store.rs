// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The store's part of a relocation (terminum-lifecycle.md AC-297): a copy by SQLite's own `VACUUM INTO` (a
//! consistent copy of a store in use too, as the upgrades' backups are made), its schema checked, every column that
//! names a pane, a key prefix or a host rewritten by the map, the rows of what is dropped deleted, and a
//! rehearsal copy's actors turned off. One transaction; nothing it changes reaches the Supervisor as new activity.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction};

use super::map::{Fate, Map, LOCAL};
use super::Report;

/// What a column holds.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Key,
    Prefix,
    /// a host's name, `local` the server's own machine
    Host,
    /// the same, NULL the server's own machine
    HostOrNull,
}

/// What a dropped value does to its row.
#[derive(Clone, Copy, PartialEq)]
enum OnDrop {
    Row,
    Null,
    /// a project's or an agent's place: dropping projects is not built
    Refuse,
}

const COLUMNS: [(&str, &str, Kind, OnDrop); 16] = [
    ("runs", "pane_key", Kind::Key, OnDrop::Row),
    ("runs", "host", Kind::HostOrNull, OnDrop::Row),
    ("project_members", "pane_key", Kind::Key, OnDrop::Row),
    ("supervisor_panes", "pane_key", Kind::Key, OnDrop::Row),
    ("messages", "pane", Kind::Key, OnDrop::Row),
    ("messages", "host", Kind::Host, OnDrop::Row),
    ("inputs", "pane", Kind::Key, OnDrop::Row),
    ("user_interaction", "pane", Kind::Key, OnDrop::Row),
    ("tasks", "session_key", Kind::Key, OnDrop::Null),
    ("tasks", "made_in", Kind::Key, OnDrop::Null),
    ("reports", "session_key", Kind::Key, OnDrop::Null),
    ("integration_batches", "pane", Kind::Key, OnDrop::Null),
    ("integration_verifies", "pane", Kind::Key, OnDrop::Null),
    ("servers", "start", Kind::Prefix, OnDrop::Row),
    ("projects", "host", Kind::HostOrNull, OnDrop::Refuse),
    ("agents", "host", Kind::HostOrNull, OnDrop::Refuse),
];

/// A column's fates, in this connection's temporary tables: its old values (NULL among them) and their new ones
/// (NULL: the server's own machine), and its dropped values; each column's statements read them by `IS`.
const FATES: &str = "CREATE TEMP TABLE relocate_to (old TEXT UNIQUE, new TEXT); CREATE TEMP TABLE relocate_drop (old TEXT UNIQUE);";

pub fn sql(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Copies the store at `from` to `to` (which must not exist), after checking its schema is this build's. The source
/// is only read: the -wal and -shm a read of a stopped store makes are removed again once it is closed.
pub fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let beside = |ext: &str| PathBuf::from(format!("{}{ext}", from.display()));
    let made: Vec<PathBuf> = ["-wal", "-shm"].into_iter().map(beside).filter(|p| !p.exists()).collect();
    let copied = copy_open(from, to);
    for p in made {
        if std::fs::metadata(&p).is_ok_and(|m| p.extension().is_some_and(|x| x == "sqlite-shm") || m.len() == 0) {
            let _ = std::fs::remove_file(p);
        }
    }
    copied
}

fn copy_open(from: &Path, to: &Path) -> Result<(), String> {
    let conn = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| format!("{}: {e}", from.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(5)).map_err(sql)?;
    let version = crate::tasks::store::schema_version(&conn).map_err(sql)?;
    let ours = crate::tasks::store::SCHEMA_VERSION;
    if version != ours {
        return Err(format!("The store's schema is version {version}; this terminum's is {ours}: relocate with the build that wrote it."));
    }
    conn.execute("VACUUM INTO ?1", [to.display().to_string()]).map_err(|e| format!("the store could not be copied: {e}"))?;
    Ok(())
}

/// Every server id the store names in a structured column.
pub fn seen(conn: &Connection) -> Result<BTreeSet<String>, String> {
    let mut ids = BTreeSet::new();
    for (table, column, _, _) in COLUMNS.iter().filter(|c| matches!(c.2, Kind::Key | Kind::Prefix)) {
        ids.extend(distinct(conn, table, column)?.iter().filter_map(|v| super::leftover::id_of_key(v)));
    }
    Ok(ids)
}

fn distinct(conn: &Connection, table: &str, column: &str) -> Result<Vec<String>, String> {
    let mut st = conn.prepare(&format!("SELECT DISTINCT \"{column}\" FROM \"{table}\" WHERE \"{column}\" IS NOT NULL")).map_err(sql)?;
    let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

/// Rewrites the copy at `path` by `map`; `rehearsal` turns its actors off too.
pub fn relocate(path: &Path, map: &Map, rehearsal: bool, report: &mut Report) -> Result<(), String> {
    let mut conn = Connection::open(path).map_err(sql)?;
    conn.pragma_update(None, "foreign_keys", "ON").map_err(sql)?;
    let tx = conn.transaction().map_err(sql)?;
    // the Supervisor reads its changes' log as activity: the rewrite is none
    let changes: i64 = tx.query_row("SELECT COALESCE(MAX(rowid), 0) FROM supervisor_changes", [], |r| r.get(0)).map_err(sql)?;
    tx.execute_batch(FATES).map_err(sql)?;
    for col in COLUMNS {
        column(&tx, map, col, report)?;
    }
    if rehearsal {
        super::rehearsal::store(&tx, report)?;
    }
    tx.execute("DELETE FROM supervisor_changes WHERE rowid > ?1", [changes]).map_err(sql)?;
    tx.commit().map_err(sql)?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").map_err(sql)
}

fn column(tx: &Transaction, map: &Map, (table, column, kind, on_drop): (&str, &str, Kind, OnDrop), report: &mut Report) -> Result<(), String> {
    let what = format!("{table}.{column}");
    tx.execute_batch("DELETE FROM temp.relocate_to; DELETE FROM temp.relocate_drop;").map_err(sql)?;
    let mut values: Vec<Option<String>> = distinct(tx, table, column)?.into_iter().map(Some).collect();
    if kind == Kind::HostOrNull {
        values.push(None);
    }
    let (mut moved, mut dropped) = (false, false);
    for value in values {
        let fate = match (kind, value.as_deref()) {
            (Kind::Key, Some(v)) => map.key(v),
            (Kind::Prefix, Some(v)) => map.prefix(v),
            (Kind::Host, Some(v)) => map.host(v),
            (Kind::HostOrNull, v) => map.host_or_local(v),
            (_, None) => Fate::Same,
        };
        match fate {
            Fate::Same => {}
            Fate::To(new) => {
                tx.execute("INSERT INTO temp.relocate_to VALUES (?1, NULLIF(?2, ''))", (&value, new)).map_err(sql)?;
                moved = true;
            }
            Fate::Drop => {
                tx.execute("INSERT INTO temp.relocate_drop VALUES (?1)", [&value]).map_err(sql)?;
                dropped = true;
            }
        }
    }
    let c = format!("\"{table}\".\"{column}\"");
    if dropped {
        let cond = format!("EXISTS (SELECT 1 FROM temp.relocate_drop WHERE old IS {c})");
        match on_drop {
            OnDrop::Refuse => {
                let first: Option<(Option<String>, i64)> = tx.query_row(&format!("SELECT {c}, COUNT(*) FROM \"{table}\" WHERE {cond} GROUP BY {c} LIMIT 1"), [],
                    |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
                if let Some((host, n)) = first {
                    return Err(format!("{n} row(s) of {table} live on dropped host {}: dropping {table} is not built", host.as_deref().unwrap_or(LOCAL)));
                }
            }
            OnDrop::Null => report.add(&what, "unlinked", tx.execute(&format!("UPDATE \"{table}\" SET \"{column}\" = NULL WHERE {cond}"), []).map_err(sql)?),
            OnDrop::Row => delete(tx, table, &cond, report, 0)?,
        }
    }
    if moved {
        // one statement reads each row's old value once: hosts may swap names (a host becomes `local` while `local` becomes a host)
        let n = tx.execute(&format!("UPDATE \"{table}\" SET \"{column}\" = (SELECT new FROM temp.relocate_to WHERE old IS {c}) \
                                     WHERE EXISTS (SELECT 1 FROM temp.relocate_to WHERE old IS {c})"), []).map_err(sql)?;
        report.add(&what, "rewritten", n);
    }
    Ok(())
}

/// Deletes `table`'s rows where `cond`, counting each table's: a row referring to one through a column that may be
/// NULL keeps its history and loses the reference; one that cannot be without it goes too (a later drop of whole
/// projects reuses it).
pub fn delete(tx: &Transaction, table: &str, cond: &str, report: &mut Report, depth: usize) -> Result<(), String> {
    if depth > 8 {
        return Err(format!("{table}: references nest deeper than expected"));
    }
    let mut st = tx.prepare(
        "SELECT m.name, p.\"from\", COALESCE(p.\"to\", (SELECT name FROM pragma_table_info(?1) WHERE pk = 1)), p.on_delete, \
         (SELECT \"notnull\" FROM pragma_table_info(m.name) WHERE name = p.\"from\") \
         FROM sqlite_master m, pragma_foreign_key_list(m.name) p WHERE m.type = 'table' AND p.\"table\" = ?1").map_err(sql)?;
    let refs: Vec<(String, String, String, String, bool)> = st.query_map([table], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
        .map_err(sql)?.collect::<Result<_, _>>().map_err(sql)?;
    for (child, from, to, on_delete, not_null) in refs {
        let refers = format!("\"{from}\" IN (SELECT \"{to}\" FROM \"{table}\" WHERE {cond})");
        match on_delete.as_str() {
            "SET NULL" | "SET DEFAULT" => {}
            "CASCADE" => delete(tx, &child, &refers, report, depth + 1)?,
            _ if not_null => delete(tx, &child, &refers, report, depth + 1)?,
            _ => report.add(&child, "unlinked", tx.execute(&format!("UPDATE \"{child}\" SET \"{from}\" = NULL WHERE {refers}"), []).map_err(sql)?),
        }
    }
    let n = tx.execute(&format!("DELETE FROM \"{table}\" WHERE {cond}"), []).map_err(sql)?;
    report.add(table, "dropped", n);
    Ok(())
}
