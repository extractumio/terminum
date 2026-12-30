// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A relocation's project scope (terminum-lifecycle.md AC-297): `--keep-project` keeps only the named projects,
//! `--drop-project` removes the named ones. A removed project's rows go with everything that hangs off them by a
//! foreign key; its panes go as a dropped server's do (the map's `Panes`), so every pane-keyed column and file
//! follows the same rules. A pane is its member project's; one of no project is the project's whose rows name it (a
//! run, a task's link, a message). It goes when every project it is goes, and in a keep scope also when it is none's.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{Connection, Transaction};

use super::map::{Panes, LOCAL};
use super::store::{distinct, sql};
use super::Report;
use crate::tasks::store::DEFAULT_PROJECT;

/// The projects a relocation removes.
#[derive(Debug)]
pub struct Scope {
    pub keep: bool,
    pub removed: BTreeSet<String>,
    /// each project's rows in the source, for the report (`count`, `compare`)
    pub before: Counts,
}

impl Scope {
    /// The removed projects' ids as a JSON array, for `json_each(?1)`.
    fn ids(&self) -> String {
        serde_json::to_string(&self.removed).expect("json")
    }
}

/// Every project: (id, ID letters or "").
fn projects(conn: &Connection) -> Result<Vec<(String, String)>, String> {
    let mut st = conn.prepare("SELECT id, COALESCE(prefix, '') FROM projects ORDER BY place").map_err(sql)?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

/// The scope `keep` or `drop` names (by a project's ID letters or its id), None without either.
pub fn scope(conn: &Connection, keep: &[String], drop: &[String]) -> Result<Option<Scope>, String> {
    let named = if keep.is_empty() { drop } else { keep };
    if named.is_empty() {
        return Ok(None);
    }
    let all = projects(conn)?;
    let mut ids = BTreeSet::new();
    for n in named {
        let Some((id, _)) = all.iter().find(|(id, prefix)| id == n || (!prefix.is_empty() && prefix.eq_ignore_ascii_case(n))) else {
            let known: Vec<String> = all.iter().map(|(id, p)| if p.is_empty() { id.clone() } else { format!("{p} ({id})") }).collect();
            return Err(format!("no project {n}: name it by its ID letters or its id; the store holds {}", known.join(", ")));
        };
        ids.insert(id.clone());
    }
    if keep.is_empty() && ids.contains(DEFAULT_PROJECT) {
        return Err("the Default project is every installation's own: it cannot be dropped".into());
    }
    let removed = if keep.is_empty() { ids } else { &named_anywhere(conn, all)? - &ids };
    Ok(Some(Scope { keep: !keep.is_empty(), removed, before: Counts::new() }))
}

/// Every project the store names: `all` of them, and those deleted whose rows it still holds (a log's, the Boss's journal's).
fn named_anywhere(conn: &Connection, all: Vec<(String, String)>) -> Result<BTreeSet<String>, String> {
    let mut ids: BTreeSet<String> = all.into_iter().map(|(id, _)| id).collect();
    for table in project_tables(conn)? {
        ids.extend(distinct(conn, &table, "project")?);
    }
    ids.remove("");                                     // a row of no project
    Ok(ids)
}

/// Every table with a `project` column but the projects themselves.
pub(super) fn project_tables(conn: &Connection) -> Result<Vec<String>, String> {
    let mut st = conn.prepare("SELECT m.name FROM sqlite_master m, pragma_table_info(m.name) c WHERE m.type = 'table' AND c.name = 'project' ORDER BY 1").map_err(sql)?;
    let rows = st.query_map([], |r| r.get(0)).map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

/// The panes the scope removes: a member pane goes with its project, whatever else names it (a task another
/// project made in it); a pane of no project goes with the projects whose rows name it.
pub fn panes(conn: &Connection, scope: &Scope) -> Result<Panes, String> {
    let mut owners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut members = BTreeSet::new();
    // memberships first: a member's other rows do not make it another project's
    let columns = super::store::key_columns().filter(|c| c.0 == "project_members").chain(super::store::key_columns().filter(|c| c.0 != "project_members"));
    for (table, column) in columns {
        let member = table == "project_members";
        let mut st = conn.prepare(&format!("SELECT DISTINCT \"{column}\", project FROM \"{table}\" WHERE \"{column}\" IS NOT NULL AND project IS NOT NULL")).map_err(sql)?;
        for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).map_err(sql)? {
            let (pane, project) = row.map_err(sql)?;
            if member {
                members.insert(pane.clone());
            } else if members.contains(&pane) {
                continue;
            }
            owners.entry(pane).or_default().insert(project);
        }
    }
    let gone = |projects: &BTreeSet<String>| projects.iter().all(|p| scope.removed.contains(p));
    let (kept, removed): (Vec<_>, Vec<_>) = owners.into_iter().partition(|(_, p)| !gone(p));
    Ok(if scope.keep {
        Panes::Keep(kept.into_iter().map(|(k, _)| k).collect(), BTreeSet::new())
    } else {
        Panes::Drop(removed.into_iter().map(|(k, _)| k).collect())
    })
}

/// The hosts no kept project, pool agent or pane names and the user's map does not name: in a keep scope they are
/// dropped with their records; in a drop scope, those the removed projects named are said (a host the other
/// installation now owns is dropped by --drop). `candidates` are the hosts the source names outside the store.
pub fn unused_hosts(conn: &Connection, scope: &Scope, panes: &Panes, mut candidates: BTreeSet<String>, named: impl Fn(&str) -> bool) -> Result<Vec<String>, String> {
    let mut kept = BTreeSet::new();
    let ids = scope.ids();
    if scope.keep {
        candidates.extend(super::store::hosts(conn)?);
    } else {
        candidates.clear();
        let mut st = conn.prepare("SELECT host FROM projects WHERE id IN (SELECT value FROM json_each(?1)) AND host IS NOT NULL \
            UNION SELECT host FROM agents WHERE project IN (SELECT value FROM json_each(?1)) AND host IS NOT NULL").map_err(sql)?;
        for h in st.query_map([&ids], |r| r.get::<_, String>(0)).map_err(sql)? {
            candidates.insert(h.map_err(sql)?);
        }
    }
    for (table, column) in super::store::key_columns() {
        for key in distinct(conn, table, column)? {
            if let Some((host, _, _)) = crate::tmux::parse_key(&key) {
                if panes.gone(&key) { candidates.insert(host.to_string()); } else { kept.insert(host.to_string()); }
            }
        }
    }
    let mut st = conn.prepare(&format!("SELECT COALESCE(host, '{LOCAL}') FROM projects WHERE id NOT IN (SELECT value FROM json_each(?1)) \
        UNION SELECT COALESCE(host, '{LOCAL}') FROM agents WHERE project NOT IN (SELECT value FROM json_each(?1))")).map_err(sql)?;
    for h in st.query_map([&ids], |r| r.get::<_, String>(0)).map_err(sql)? {
        kept.insert(h.map_err(sql)?);
    }
    Ok(candidates.into_iter().filter(|h| h != LOCAL && !kept.contains(h) && !named(h) && crate::settings::is_name(h)).collect())
}

/// What the report counts of each project, kept, lost or removed: (words, the rows, their project, whether a row
/// the copy lacks is lost; a membership is a session's, which does not travel: it is closed).
const COUNTED: [(&str, &str, &str, bool); 12] = [
    ("tasks", "tasks", "project", true),
    ("schedules", "schedules", "project", true),
    ("runs", "runs", "project", true),
    ("runs' usage rows", "usage JOIN runs r ON r.id = usage.run", "r.project", true),
    ("runs' task links", "run_tasks JOIN runs r ON r.id = run_tasks.run", "r.project", true),
    ("Supervisor rounds", "supervisor_rounds", "project", true),
    ("reports", "reports", "project", true),
    ("messages", "messages", "project", true),
    ("inputs", "inputs", "project", true),
    ("sessions' panes", "project_members", "project", false),
    ("pool agents", "agents", "project", true),
    ("rows of the Boss's journal", "boss_journal", "project", true),
];

/// Each project's rows by what COUNTED counts: (project id, words) → rows.
pub type Counts = BTreeMap<(String, &'static str), usize>;

fn tally(conn: &Connection) -> Result<Counts, String> {
    let mut out = Counts::new();
    for (words, rows, project, _) in COUNTED {
        let mut st = conn.prepare(&format!("SELECT {project}, COUNT(*) FROM {rows} WHERE {project} IS NOT NULL GROUP BY 1")).map_err(sql)?;
        for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).map_err(sql)? {
            let (id, n) = row.map_err(sql)?;
            out.insert((id, words), n as usize);
        }
    }
    Ok(out)
}

/// Keeps the source's counts in `scope` and says per removed project what goes.
pub fn count(conn: &Connection, scope: &mut Scope, report: &mut Report) -> Result<(), String> {
    if scope.keep {
        report.note(format!("rows of no project: {}", SHARED.iter().map(|(t, w)| format!("{t} {w}")).collect::<Vec<_>>().join("; ")));
    }
    scope.before = tally(conn)?;
    let label = labels(conn)?;
    for ((id, words), n) in scope.before.iter().filter(|((id, _), _)| scope.removed.contains(id)) {
        if let Some(l) = label.get(id) {
            report.add(&format!("project {l}"), &format!("{words} removed"), *n);
        }
    }
    if scope.keep && scope.removed.contains(DEFAULT_PROJECT) {
        report.note("project default: its content is removed, the project itself stays (every installation has it)".into());
    }
    Ok(())
}

/// Says per kept project each table's rows kept and lost, the copy at `store` against the source: a loss is seen
/// before the copy is used.
pub fn compare(store: &std::path::Path, scope: &Scope, report: &mut Report) -> Result<(), String> {
    let conn = Connection::open(store).map_err(sql)?;
    let after = tally(&conn)?;
    let label = labels(&conn)?;
    for ((id, words), n) in scope.before.iter().filter(|((id, _), _)| !scope.removed.contains(id)) {
        let Some(l) = label.get(id) else { continue };
        let kept = after.get(&(id.clone(), *words)).copied().unwrap_or(0);
        let travels = COUNTED.iter().any(|c| c.0 == *words && c.3);
        report.add(&format!("project {l}"), &format!("{words} kept"), kept);
        report.add(&format!("project {l}"), &format!("{words} {}", if travels { "lost" } else { "closed" }), n.saturating_sub(kept));
    }
    Ok(())
}

/// Each project's ID letters, or its id.
fn labels(conn: &Connection) -> Result<BTreeMap<String, String>, String> {
    Ok(projects(conn)?.into_iter().map(|(id, p)| (id.clone(), if p.is_empty() { id } else { p })).collect())
}

/// The tables that belong to no project and hang off none by a foreign key, and what a keep scope does with
/// them; a drop scope keeps them whole, but conversations no session held. A table in none of the three classes (a `project` column, a foreign key,
/// this list) fails a test (tests_projects.rs).
pub(super) const SHARED: [(&str, &str); 12] = [
    ("users", "kept: the human and system users, the kept pool agents' and the agents a kept row names"),
    ("meta", "kept: the installation's settings"),
    ("supervisor_line", "kept: the installation's critical line"),
    ("servers", "kept: the servers' identities, by the map"),
    ("list_order", "kept: the kept projects' places; the tmux groups' go"),
    ("supervisor_line_failures", "removed: the critical line's log"),
    ("conversations", "kept: those a kept session held"),
    ("conversation_turns", "kept: those of a kept conversation"),
    ("last_turns", "kept: those of a kept conversation"),
    ("quiet_subs", "kept: those of a kept conversation"),
    ("turn_times", "kept: those of a kept conversation"),
    ("sqlite_sequence", "kept: SQLite's own counters"),
];

/// A foreign key of the schema.
pub(super) struct Fk {
    pub child: String,
    pub from: String,
    pub parent: String,
    /// the parent's column: its primary key when the key names none
    to: String,
    /// its column may be NULL
    nullable: bool,
    /// SQLite does nothing to its rows when their parent goes (NO ACTION, RESTRICT): the sweep's to handle
    no_action: bool,
    /// SQLite deletes its rows with their parent
    cascade: bool,
}

pub(super) fn foreign_keys(conn: &Connection) -> Result<Vec<Fk>, String> {
    let mut st = conn.prepare("SELECT m.name, f.\"from\", f.\"table\", COALESCE(f.\"to\", (SELECT p.name FROM pragma_table_info(f.\"table\") p WHERE p.pk = 1)), \
        (SELECT c.\"notnull\" = 0 AND c.pk = 0 FROM pragma_table_info(m.name) c WHERE c.name = f.\"from\"), f.on_delete IN ('NO ACTION', 'RESTRICT'), f.on_delete = 'CASCADE' \
        FROM sqlite_master m, pragma_foreign_key_list(m.name) f WHERE m.type = 'table'").map_err(sql)?;
    let rows = st.query_map([], |r| Ok(Fk { child: r.get(0)?, from: r.get(1)?, parent: r.get(2)?, to: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
        nullable: r.get(4)?, no_action: r.get(5)?, cascade: r.get(6)? })).map_err(sql)?;
    rows.collect::<Result<_, _>>().map_err(sql)
}

impl Fk {
    /// Its child's rows whose reference names no row.
    fn dangling(&self) -> String {
        let Fk { child, from, parent, to, .. } = self;
        format!("\"{child}\".\"{from}\" IS NOT NULL AND NOT EXISTS (SELECT 1 FROM \"{parent}\" p WHERE p.\"{to}\" = \"{child}\".\"{from}\")")
    }

    fn label(&self) -> String {
        format!("{}.{}", self.child, self.from)
    }
}

/// Removes the scope's projects from the store in `tx`: every row with a removed project, each project but Default
/// (a keep scope empties it), its place in the session list. Foreign keys are checked at commit; `sweep` then
/// takes what referred to the removed rows.
pub fn remove(tx: &Transaction, scope: &Scope, report: &mut Report) -> Result<(), String> {
    tx.pragma_update(None, "defer_foreign_keys", "ON").map_err(sql)?;
    tx.execute_batch("CREATE TEMP TABLE relocate_orphans (fk TEXT, value, PRIMARY KEY (fk, value)) WITHOUT ROWID;").map_err(sql)?;
    // references that named no row before the relocation are the source's, never this run's to take
    for fk in foreign_keys(tx)?.iter().filter(|f| f.no_action) {
        tx.execute(&format!("INSERT OR IGNORE INTO temp.relocate_orphans SELECT '{}', \"{}\" FROM \"{}\" WHERE {}", fk.label(), fk.from, fk.child, fk.dangling()), []).map_err(sql)?;
    }
    let ids = scope.ids();
    // a kept session's time in a removed project stays, nameless: its Boss is not to be shown what it did there
    // (terminum-boss.md AC-330)
    tx.execute("UPDATE session_stays SET project = NULL WHERE project IN (SELECT value FROM json_each(?1))
        AND life IN (SELECT id FROM session_lives WHERE project IS NOT NULL AND project NOT IN (SELECT value FROM json_each(?1)))", [&ids]).map_err(sql)?;
    for table in project_tables(tx)? {
        let n = tx.execute(&format!("DELETE FROM \"{table}\" WHERE project IN (SELECT value FROM json_each(?1))"), [&ids]).map_err(sql)?;
        report.add(&table, "dropped with their project", n);
    }
    let n = tx.execute("DELETE FROM projects WHERE id IN (SELECT value FROM json_each(?1)) AND id <> ?2", [&ids, DEFAULT_PROJECT]).map_err(sql)?;
    report.add("projects", "dropped", n);
    let n = if scope.keep {
        // logs of no project and no pane are the old installation's (a kept pane's rows go by the map's panes)
        let mut tables: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (t, c) in super::store::key_columns() {
            tables.entry(t).or_default().push(c);
        }
        for (table, columns) in tables {
            let none = columns.iter().map(|c| format!("\"{c}\" IS NULL")).collect::<Vec<_>>().join(" AND ");
            report.add(table, "dropped: no project", tx.execute(&format!("DELETE FROM \"{table}\" WHERE project IS NULL AND {none}"), []).map_err(sql)?);
        }
        report.add("supervisor_line_failures", "dropped: no project", tx.execute("DELETE FROM supervisor_line_failures", []).map_err(sql)?);
        // an upload no task or report holds yet, or a deleted comment's file: no project's
        report.add("files", "dropped: no project", tx.execute("DELETE FROM files WHERE task IS NULL AND report IS NULL", []).map_err(sql)?);
        tx.execute("DELETE FROM list_order WHERE part NOT IN (SELECT 'p:' || id FROM projects)", [])
    } else {
        tx.execute("DELETE FROM list_order WHERE part IN (SELECT 'p:' || value FROM json_each(?1))", [&ids])
    };
    report.add("list_order", "dropped with their project", n.map_err(sql)?);
    Ok(())
}

/// What referred to a removed row, where SQLite's own ON DELETE did not act: a row of a kept project loses a
/// reference that may be empty (a task's parent, a report's task); any other row goes with what it referred to (a
/// task's events, files), and so on until nothing refers to a missing row.
pub fn sweep(tx: &Transaction, scope: &Scope, report: &mut Report) -> Result<(), String> {
    let fks = foreign_keys(tx)?;
    let has_project: BTreeSet<String> = project_tables(tx)?.into_iter().collect();
    let steps: Vec<(&Fk, bool, String)> = fks.iter().filter(|f| f.no_action).map(|f| {
        let mine = format!("{} AND NOT EXISTS (SELECT 1 FROM temp.relocate_orphans o WHERE o.fk = '{}' AND o.value IS \"{}\".\"{}\")", f.dangling(), f.label(), f.child, f.from);
        let unlink = f.nullable && has_project.contains(&f.child);
        let statement = if unlink { format!("UPDATE \"{}\" SET \"{}\" = NULL WHERE {mine}", f.child, f.from) } else { format!("DELETE FROM \"{}\" WHERE {mine}", f.child) };
        (f, unlink, statement)
    }).collect();
    // the first pass looks at every key; later ones only at those whose parent just lost rows
    let mut lost: Option<BTreeSet<&str>> = None;
    loop {
        let mut now = BTreeSet::new();
        for (fk, unlink, statement) in steps.iter().filter(|s| lost.as_ref().is_none_or(|l| l.contains(s.0.parent.as_str()))) {
            let n = tx.execute(statement, []).map_err(sql)?;
            report.add(&fk.child, if *unlink { "unlinked from a removed project" } else { "dropped with their project" }, n);
            if n > 0 && !unlink {
                now.insert(fk.child.as_str());
            }
        }
        if now.is_empty() {
            break;
        }
        // rows SQLite deleted with them lost rows too
        loop {
            let more: Vec<&str> = fks.iter().filter(|f| f.cascade && now.contains(f.parent.as_str()) && !now.contains(f.child.as_str())).map(|f| f.child.as_str()).collect();
            if more.is_empty() {
                break;
            }
            now.extend(more);
        }
        lost = Some(now);
    }
    report.add("conversations", "dropped: no kept session held them", crate::boss::lives::of_no_pane(tx)?);
    if scope.keep {
        let named: Vec<String> = fks.iter().filter(|f| f.parent == "users").map(|f| format!("SELECT \"{0}\" FROM \"{1}\" WHERE \"{0}\" IS NOT NULL", f.from, f.child)).collect();
        let n = tx.execute(&format!("DELETE FROM users WHERE kind = 'agent' AND id NOT IN (SELECT 'agent:pool:' || id FROM agents) \
            AND id NOT IN ({})", named.join(" UNION ")), []).map_err(sql)?;
        report.add("users", "dropped: no kept row names them", n);
    }
    // what each table keeps, beside what it lost
    let mut st = tx.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'messages\\_fts%' ESCAPE '\\' AND name <> 'sqlite_sequence'").map_err(sql)?;
    let tables: Vec<String> = st.query_map([], |r| r.get(0)).map_err(sql)?.collect::<Result<_, _>>().map_err(sql)?;
    for table in tables {
        let n: i64 = tx.query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |r| r.get(0)).map_err(sql)?;
        report.add(&table, "kept", n as usize);
    }
    Ok(())
}

/// Removes from the copy's `attachments/` each file no kept task's file row names.
pub fn attachments(state: &std::path::Path, report: &mut Report) -> Result<(), String> {
    let conn = Connection::open(state.join(super::STORE)).map_err(sql)?;
    let ids: BTreeSet<String> = distinct(&conn, "files", "id")?.into_iter().collect();
    for e in std::fs::read_dir(crate::tasks::files::folder(state)).into_iter().flatten().flatten() {
        if !ids.contains(&*e.file_name().to_string_lossy()) {
            std::fs::remove_file(e.path()).map_err(|err| format!("{}: {err}", e.path().display()))?;
            report.add("attachments/", "dropped with their project", 1);
        }
    }
    Ok(())
}
