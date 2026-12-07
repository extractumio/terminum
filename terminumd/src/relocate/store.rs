// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The store's part of a relocation (terminum-lifecycle.md AC-297): a copy by SQLite's own `VACUUM INTO` (a
//! consistent copy of a store in use too, as the upgrades' backups are made), its schema checked, every column that
//! names a pane, a key prefix or a host rewritten by the map, the rows of what is dropped deleted, and a
//! rehearsal copy's actors turned off. One transaction; nothing it changes reaches the Supervisor as new activity.

use std::collections::BTreeSet;
use std::path::Path;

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
    /// a project's or an agent's place: a project goes only by name (--keep-project, --drop-project)
    Refuse,
    /// a history pane's record (--history): the row stays, its key rewritten to the history server's
    History,
}

impl OnDrop {
    fn name(self) -> &'static str {
        match self { OnDrop::Row => "row", OnDrop::Null => "null", OnDrop::Refuse => "refuse", OnDrop::History => "history" }
    }
}

/// (table, column, what it holds, what a dropped value does, what a history pane's does: a record keeps its row
/// under the history key, a link goes as terminumd's own do when a server starts anew, live state goes).
const COLUMNS: [(&str, &str, Kind, OnDrop, OnDrop); 16] = [
    ("runs", "pane_key", Kind::Key, OnDrop::Row, OnDrop::Null),
    ("runs", "host", Kind::HostOrNull, OnDrop::Row, OnDrop::Row),
    ("project_members", "pane_key", Kind::Key, OnDrop::Row, OnDrop::Row),
    ("supervisor_panes", "pane_key", Kind::Key, OnDrop::Row, OnDrop::Row),
    ("messages", "pane", Kind::Key, OnDrop::Row, OnDrop::History),
    ("messages", "host", Kind::Host, OnDrop::Row, OnDrop::Row),
    ("inputs", "pane", Kind::Key, OnDrop::Row, OnDrop::History),
    ("user_interaction", "pane", Kind::Key, OnDrop::Row, OnDrop::History),
    ("tasks", "session_key", Kind::Key, OnDrop::Null, OnDrop::Null),
    ("tasks", "made_in", Kind::Key, OnDrop::Null, OnDrop::Null),
    ("reports", "session_key", Kind::Key, OnDrop::Null, OnDrop::Null),
    ("integration_batches", "pane", Kind::Key, OnDrop::Null, OnDrop::Null),
    ("integration_verifies", "pane", Kind::Key, OnDrop::Null, OnDrop::Null),
    ("servers", "start", Kind::Prefix, OnDrop::Row, OnDrop::Row),
    ("projects", "host", Kind::HostOrNull, OnDrop::Refuse, OnDrop::Refuse),
    ("agents", "host", Kind::HostOrNull, OnDrop::Refuse, OnDrop::Refuse),
];

/// A column's fates, in this connection's temporary tables: its old values (NULL among them) and their new ones
/// (NULL: the server's own machine; `history` 1 for a history pane's record), and its dropped values with what that
/// does to their rows; each column's statements read them by `IS`.
const FATES: &str = "CREATE TEMP TABLE relocate_to (old TEXT UNIQUE, new TEXT, history INTEGER); CREATE TEMP TABLE relocate_drop (old TEXT UNIQUE, how TEXT);";

pub fn sql(e: rusqlite::Error) -> String {
    e.to_string()
}

/// Copies the store at `from` to `to` (which must not exist), after checking its schema is this build's. The source
/// is only read, and nothing beside it is ever removed: a read of a stopped store leaves an empty -wal and a -shm
/// there, which SQLite reads as nothing to recover, while a server starting on it meanwhile owns them.
pub fn copy(from: &Path, to: &Path) -> Result<(), String> {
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

/// The columns that hold a pane key: each table also has a `project` column, which says whose pane it is.
pub fn key_columns() -> impl Iterator<Item = (&'static str, &'static str)> {
    COLUMNS.into_iter().filter(|c| c.2 == Kind::Key).map(|c| (c.0, c.1))
}

/// The columns whose rows a history pane keeps under its new key.
#[cfg(test)]
pub fn history_columns() -> impl Iterator<Item = (&'static str, &'static str)> {
    COLUMNS.into_iter().filter(|c| c.4 == OnDrop::History).map(|c| (c.0, c.1))
}

/// The columns that hold a host's name.
pub fn host_columns() -> impl Iterator<Item = (&'static str, &'static str)> {
    COLUMNS.into_iter().filter(|c| matches!(c.2, Kind::Host | Kind::HostOrNull)).map(|c| (c.0, c.1))
}

/// Every host name the store at `path` holds in a host column.
pub fn hosts(path: &Path) -> Result<BTreeSet<String>, String> {
    let conn = Connection::open(path).map_err(sql)?;
    let mut out = BTreeSet::new();
    for (table, column) in host_columns() {
        out.extend(distinct(&conn, table, column)?);
    }
    Ok(out)
}

/// Every server id the store names in a structured column.
pub fn seen(conn: &Connection) -> Result<BTreeSet<String>, String> {
    let mut ids = BTreeSet::new();
    for (table, column, _, _, _) in COLUMNS.iter().filter(|c| matches!(c.2, Kind::Key | Kind::Prefix)) {
        ids.extend(distinct(conn, table, column)?.iter().filter_map(|v| super::leftover::id_of_key(v)));
    }
    Ok(ids)
}

pub(super) fn distinct(conn: &Connection, table: &str, column: &str) -> Result<Vec<String>, String> {
    let mut st = conn.prepare(&format!("SELECT DISTINCT \"{column}\" FROM \"{table}\" WHERE \"{column}\" IS NOT NULL")).map_err(sql)?;
    let rows = st.query_map([], |r| r.get::<_, String>(0)).map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

/// Rewrites the copy at `path` by `map`, without the projects `scope` removes; `rehearsal` turns its actors off too.
pub fn relocate(path: &Path, map: &Map, scope: Option<&super::projects::Scope>, rehearsal: bool, report: &mut Report) -> Result<(), String> {
    let mut conn = Connection::open(path).map_err(sql)?;
    conn.pragma_update(None, "foreign_keys", "ON").map_err(sql)?;
    // what is dropped leaves no readable page: freed pages are zeroed, the search index merged below
    conn.pragma_update(None, "secure_delete", "ON").map_err(sql)?;
    let tx = conn.transaction().map_err(sql)?;
    // the Supervisor reads its changes' log as activity: the rewrite is none
    let changes: i64 = tx.query_row("SELECT COALESCE(MAX(rowid), 0) FROM supervisor_changes", [], |r| r.get(0)).map_err(sql)?;
    tx.execute_batch(FATES).map_err(sql)?;
    if let Some(scope) = scope {
        super::projects::remove(&tx, scope, report)?;
    }
    for col in COLUMNS {
        column(&tx, map, col, report)?;
    }
    if let Some(scope) = scope {
        super::projects::sweep(&tx, scope, report)?;
    }
    if rehearsal {
        super::rehearsal::store(&tx, report)?;
    }
    tx.execute("INSERT INTO messages_fts (messages_fts) VALUES ('optimize')", []).map_err(sql)?;
    tx.execute("DELETE FROM supervisor_changes WHERE rowid > ?1", [changes]).map_err(sql)?;
    tx.commit().map_err(sql)?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").map_err(sql)
}

fn column(tx: &Transaction, map: &Map, (table, column, kind, on_drop, on_history): (&str, &str, Kind, OnDrop, OnDrop), report: &mut Report) -> Result<(), String> {
    let what = format!("{table}.{column}");
    tx.execute_batch("DELETE FROM temp.relocate_to; DELETE FROM temp.relocate_drop;").map_err(sql)?;
    let mut values: Vec<Option<String>> = distinct(tx, table, column)?.into_iter().map(Some).collect();
    if kind == Kind::HostOrNull {
        values.push(None);
    }
    let (mut moved, mut dropped) = (false, BTreeSet::new());
    for value in values {
        let (mut how, mut history) = (on_drop, false);
        let fate = match (kind, value.as_deref()) {
            (Kind::Key, Some(v)) => match map.history_key(v) {
                Some(new) if on_history == OnDrop::History => {
                    history = true;
                    Fate::To(new)
                }
                Some(_) => {
                    how = on_history;
                    Fate::Drop
                }
                None => map.key(v),
            },
            (Kind::Prefix, Some(v)) => map.prefix(v),
            (Kind::Host, Some(v)) => map.host(v),
            (Kind::HostOrNull, v) => map.host_or_local(v),
            (_, None) => Fate::Same,
        };
        match fate {
            Fate::Same => {}
            Fate::To(new) => {
                tx.execute("INSERT INTO temp.relocate_to VALUES (?1, NULLIF(?2, ''), ?3)", (&value, new, history)).map_err(sql)?;
                moved = true;
            }
            Fate::Drop => {
                tx.execute("INSERT INTO temp.relocate_drop VALUES (?1, ?2)", (&value, how.name())).map_err(sql)?;
                dropped.insert(how.name());
            }
        }
    }
    let c = format!("\"{table}\".\"{column}\"");
    for how in [on_drop, on_history].into_iter().filter(|h| dropped.remove(h.name())) {
        let cond = format!("EXISTS (SELECT 1 FROM temp.relocate_drop WHERE old IS {c} AND how = '{}')", how.name());
        match how {
            OnDrop::Refuse => {
                let first: Option<(Option<String>, i64)> = tx.query_row(&format!("SELECT {c}, COUNT(*) FROM \"{table}\" WHERE {cond} GROUP BY {c} LIMIT 1"), [],
                    |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
                if let Some((host, n)) = first {
                    return Err(format!("{n} row(s) of {table} live on dropped host {}: keep the host, or remove their projects (--keep-project, --drop-project)", host.as_deref().unwrap_or(LOCAL)));
                }
            }
            OnDrop::Null => report.add(&what, "unlinked", tx.execute(&format!("UPDATE \"{table}\" SET \"{column}\" = NULL WHERE {cond}"), []).map_err(sql)?),
            OnDrop::Row => delete(tx, table, &cond, report)?,
            OnDrop::History => unreachable!("a history pane's record is rewritten, never dropped"),
        }
    }
    if moved {
        let history: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM \"{table}\" WHERE EXISTS (SELECT 1 FROM temp.relocate_to WHERE old IS {c} AND history)"), [],
            |r| r.get(0)).map_err(sql)?;
        let history = history as usize;
        // one statement reads each row's old value once: hosts may swap names (a host becomes `local` while `local` becomes a host)
        let n = tx.execute(&format!("UPDATE \"{table}\" SET \"{column}\" = (SELECT new FROM temp.relocate_to WHERE old IS {c}) \
                                     WHERE EXISTS (SELECT 1 FROM temp.relocate_to WHERE old IS {c})"), []).map_err(sql)?;
        report.add(&what, "rewritten", n - history);
        report.add(&what, "kept as history", history);
    }
    Ok(())
}

/// What cannot be without a dropped run goes with it; a reference to it that may be NULL loses it (`{gone}`: the
/// dropped runs' ids): (table, its column referring, done, statement). `supervisor_talks`, `supervisor_decisions`
/// and `supervisor_panes.talk` follow by their own ON DELETE; a test fails on a reference neither names
/// (tests_drop.rs), and one missed still fails the transaction (foreign keys on), so nothing is written.
pub(super) const RUN_ROWS: [(&str, &str, &str, &str); 7] = [
    ("supervisor_panes", "round", "unlinked", "UPDATE supervisor_panes SET round = NULL WHERE round IN (SELECT id FROM supervisor_rounds WHERE run IN ({gone}))"),
    ("supervisor_problems", "source_round", "unlinked", "UPDATE supervisor_problems SET source_round = NULL WHERE source_round IN ({gone})"),
    ("supervisor_rank_proposals", "source_round", "unlinked", "UPDATE supervisor_rank_proposals SET source_round = NULL WHERE source_round IN ({gone})"),
    ("supervisor_rounds", "run", "dropped", "DELETE FROM supervisor_rounds WHERE run IN ({gone})"),
    ("run_tasks", "run", "dropped", "DELETE FROM run_tasks WHERE run IN ({gone})"),
    ("usage", "run", "dropped", "DELETE FROM usage WHERE run IN ({gone})"),
    ("run_seen", "run", "dropped", "DELETE FROM run_seen WHERE run IN ({gone})"),
];

/// The tables a drop deletes rows of by name: the columns' and a run's own.
#[cfg(test)]
pub(super) fn deleting() -> BTreeSet<&'static str> {
    COLUMNS.iter().filter(|c| c.3 == OnDrop::Row || c.4 == OnDrop::Row).map(|c| c.0).chain(RUN_ROWS.iter().filter(|r| r.2 == "dropped").map(|r| r.0)).collect()
}

/// Deletes `table`'s rows where `cond`, a run's own rows with it.
fn delete(tx: &Transaction, table: &str, cond: &str, report: &mut Report) -> Result<(), String> {
    let refused = |e: rusqlite::Error| format!("{table}: {e}: a row refers to its dropped rows where relocate does not look");
    if table == "runs" {
        let gone = format!("SELECT id FROM runs WHERE {cond}");
        for (child, _, done, statement) in RUN_ROWS {
            report.add(child, done, tx.execute(&statement.replace("{gone}", &gone), []).map_err(sql)?);
        }
    }
    report.add(table, "dropped", tx.execute(&format!("DELETE FROM \"{table}\" WHERE {cond}"), []).map_err(refused)?);
    Ok(())
}
