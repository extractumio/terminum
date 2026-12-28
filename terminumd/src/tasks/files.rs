// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Tasks' files (AC-106, AC-109): bytes in `attachments/<id>` beside the store, 0600 in a 0700
//! folder, a row in the store. A file dropped in a window not yet saved has no task; such a file
//! goes after 7 days. Nothing here runs or is opened on the page's origin.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use rusqlite::{OptionalExtension, Row, Transaction};
use serde::Serialize;

use super::ops::{self, rows, sql};
use super::store::Store;
use crate::page::upload::raster_mime;

pub const MOST_BYTES: usize = 100 << 20;
/// What `raster_mime` looks at.
const MIME_HEAD: u64 = 12;
const UNUSED_SECONDS: i64 = 7 * 24 * 3600;
/// Bytes with no row this old are a crash's leftover, not a file on its way (no upload lasts an hour).
const ORPHAN_SECONDS: u64 = 3600;
/// What a purge sets its bytes aside as until its row is gone: `<id>.deleting`.
const DELETING: &str = "deleting";
/// A file no task and no report holds: free to attach, swept when unused (AC-265).
macro_rules! unattached { () => { "task IS NULL AND report IS NULL" } }

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct File {
    pub id: String,
    pub name: String,
    pub bytes: i64,
    pub mime: String,
}

impl File {
    /// A row's id, name, bytes and mime, from column `at` on.
    pub(super) fn of_row(r: &Row, at: usize) -> rusqlite::Result<File> {
        Ok(File { id: r.get(at)?, name: r.get(at + 1)?, bytes: r.get(at + 2)?, mime: r.get(at + 3)? })
    }
}

pub fn folder(dir: &Path) -> PathBuf {
    dir.join("attachments")
}

/// A store made under the folder's first name keeps its files: moved once, before anything reads them.
pub fn move_old_folder(dir: &Path) -> std::io::Result<()> {
    let (old, new) = (dir.join("kanban-files"), folder(dir));
    if old.exists() && !new.exists() {
        std::fs::rename(old, new)?;
    }
    Ok(())
}

/// `id` as a file's name: what terminumd made, never a path.
fn path_of(dir: &Path, id: &str) -> Result<PathBuf, String> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("No such file".into());
    }
    Ok(folder(dir).join(id))
}

/// A name as kept: no folders, no control characters, 1–200 characters.
fn clean_name(name: &str) -> Result<String, String> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = crate::termtext::clean(base, false).chars().take(200).collect();
    if clean.trim().is_empty() { Err("A file needs a name".into()) } else { Ok(clean.trim().to_string()) }
}

/// What it is kept as: `image/*` only for what shows as a picture, a raster by its bytes (AC-109).
fn mime_of(name: &str, data: &[u8]) -> String {
    raster_mime(data).map_or_else(|| {
        let named = mime_guess::from_path(name).first_or_octet_stream();
        if named.type_() == "image" { "application/octet-stream".to_string() } else { named.to_string() }
    }, str::to_string)
}

pub fn keep(store: &Store, dir: &Path, name: &str, data: &[u8], at: i64) -> Result<File, String> {
    keep_from(store, dir, name, data, at)
}

/// The bytes to `path`, new and private, synced; what stands of them goes on failure. Their count
/// (past the most, one over) and the first ones, which say a picture.
fn write_new(path: &Path, mut from: impl Read) -> std::io::Result<(u64, Vec<u8>)> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    let written = (|| {
        let mut head = Vec::new();
        from.by_ref().take(MIME_HEAD).read_to_end(&mut head)?;
        file.write_all(&head)?;
        let rest = std::io::copy(&mut from.take(MOST_BYTES as u64 + 1 - head.len() as u64), &mut file)?;
        file.sync_all()?;
        Ok((head.len() as u64 + rest, head))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(path);
    }
    written
}

/// Writes the bytes as they come, then the row (no task yet); the bytes go again if the row is refused.
pub fn keep_from(store: &Store, dir: &Path, name: &str, from: impl Read, at: i64) -> Result<File, String> {
    use std::os::unix::fs::DirBuilderExt;
    let name = clean_name(name)?;
    let id = crate::auth::crypto::random_hex::<16>();
    let path = path_of(dir, &id)?;
    let (bytes, head) = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(folder(dir))
        .and_then(|()| write_new(&path, from))
        .map_err(|e| format!("{name} could not be kept: {e}"))?;
    if bytes > MOST_BYTES as u64 {
        let _ = std::fs::remove_file(&path);
        return Err(format!("{name} is over 100 MB"));
    }
    let file = File { mime: mime_of(&name, &head), id, name, bytes: bytes as i64 };
    store.with(|tx| {
        tx.execute("INSERT INTO files (id, name, bytes, mime, at) VALUES (?1, ?2, ?3, ?4, ?5)", (&file.id, &file.name, file.bytes, &file.mime, at)).map(|_| ()).map_err(sql)
    }).inspect_err(|_| { let _ = std::fs::remove_file(&path); })?;
    Ok(file)
}

/// A file kept for what then failed goes again.
pub fn forget(store: &Store, dir: &Path, id: &str) {
    // the row first: bytes without a row are swept, a row without bytes would stand
    let _ = store.with(|tx| tx.execute("DELETE FROM files WHERE id = ?1", [id]).map(|_| ()).map_err(sql));
    if let Ok(path) = path_of(dir, id) {
        let _ = std::fs::remove_file(path);
    }
}

/// What `attach` says of a window's file the sweep took; the page knows these words (kanbanutil.js FILE_GONE).
pub const FILE_GONE: &str = "A file of this window is gone: add it again";

/// The files of a window not yet saved join a task, on `event` of its history.
pub fn attach(tx: &Transaction, ids: &[String], task: &str, event: Option<&str>) -> Result<(), String> {
    let key = ops::key_of(tx, task)?;
    for id in ids {
        let done = tx.execute(concat!("UPDATE files SET task = ?1, event = ?2 WHERE id = ?3 AND ", unattached!()), (&key, event, id)).map_err(sql)?;
        if done == 0 {
            return Err(FILE_GONE.into());
        }
    }
    Ok(())
}

/// Those of a window's files `ids` still kept for no task: the sweep took the others.
pub(crate) fn still_free(tx: &Transaction, ids: &[String]) -> Result<Vec<String>, String> {
    rows(tx, concat!("SELECT value FROM json_each(?1) WHERE EXISTS (SELECT 1 FROM files WHERE id = value AND ", unattached!(), ")"), [serde_json::json!(ids).to_string()], |r| r.get(0))
}

/// A file kept for no task yet (a window's or + Session's upload): its row and where its bytes are.
pub fn unattached(tx: &Transaction, dir: &Path, id: &str) -> Result<(File, PathBuf), String> {
    let path = path_of(dir, id)?;
    let file = tx.query_row(concat!("SELECT id, name, bytes, mime FROM files WHERE id = ?1 AND ", unattached!()), [id], |r| File::of_row(r, 0)).optional().map_err(sql)?;
    file.map(|f| (f, path)).ok_or_else(|| "No such file".into())
}

/// A file an agent hands in: on this Mac a path inside its session's folder, judged on resolved
/// paths; from a host its text alone.
pub(crate) fn handed_in(who: &super::tools::Who, args: &serde_json::Value) -> Result<(String, Box<dyn std::io::Read>), String> {
    if let (Some(name), Some(text)) = (args["name"].as_str(), args["text"].as_str()) {
        if text.len() > super::tools::TEXT_FILE_MOST {
            return Err(format!("A file given as text holds at most {} bytes.", super::tools::TEXT_FILE_MOST));
        }
        return Ok((crate::plans::rules::clean(name), Box::new(std::io::Cursor::new(crate::plans::rules::clean(text).into_bytes()))));
    }
    let Some(dir) = &who.dir else {
        return Err("From a host give {task, name, text}.".into());
    };
    let path = super::tools::arg(args, "path")?;
    // a relative path is the session's, never terminumd's own folder
    let (resolved, folder) = (std::fs::canonicalize(Path::new(dir).join(path)).map_err(|e| format!("{path}: {e}"))?, std::fs::canonicalize(dir).map_err(|e| format!("{dir}: {e}"))?);
    if !resolved.starts_with(&folder) {
        return Err(format!("{path} is outside this session's folder."));
    }
    let (opened, meta) = crate::files::open_regular(&resolved).map_err(|e| format!("{path}: {}", e.message()))?;
    let name = resolved.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
    if meta.len() as usize > MOST_BYTES {
        return Err(format!("{name} is over 100 MB"));
    }
    Ok((name, Box::new(opened)))
}

/// Files a report's purge took from the store: their bytes go now; what stays the sweep takes as bytes with no row.
pub(crate) fn drop_bytes(dir: &Path, ids: &[String]) {
    for id in ids {
        if let Ok(path) = path_of(dir, id) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A file kept for no task or report yet joins report `key` (terminum-reports.md AC-266).
pub(crate) fn attach_to_report(tx: &Transaction, id: &str, key: &str) -> Result<(), String> {
    let done = tx.execute(concat!("UPDATE files SET report = ?1 WHERE id = ?2 AND ", unattached!()), (key, id)).map_err(sql)?;
    if done == 0 { Err(FILE_GONE.into()) } else { Ok(()) }
}

pub(crate) fn of_report(tx: &Transaction, key: &str) -> Result<Vec<File>, String> {
    rows(tx, "SELECT id, name, bytes, mime FROM files WHERE report = ?1 ORDER BY at, rowid", [key], |r| File::of_row(r, 0))
}

pub fn of_task(tx: &Transaction, task: &str) -> Result<Vec<File>, String> {
    let key = ops::key_of(tx, task)?;
    rows(tx, "SELECT id, name, bytes, mime FROM files WHERE task = ?1 ORDER BY at, rowid", [&key], |r| File::of_row(r, 0))
}

pub(super) struct Opened {
    pub name: String,
    pub bytes: std::fs::File,
    pub inline: Option<&'static str>,
    pub len: u64,
}

/// A file's name, its open bytes and their length, and how it may show inline: by its first bytes alone.
pub(super) fn open(store: &Store, dir: &Path, id: &str) -> io::Result<Opened> {
    use std::os::unix::fs::FileExt;
    let path = path_of(dir, id).map_err(|message| io::Error::new(io::ErrorKind::NotFound, message))?;
    let name: String = store.with(|tx| {
        tx.query_row("SELECT name FROM files WHERE id = ?1", [id], |r| r.get(0)).optional().map_err(sql)
    }).map_err(io::Error::other)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "No such file"))?;
    let with_name = |e: io::Error| io::Error::new(e.kind(), format!("{name}: {e}"));
    let bytes = std::fs::File::open(&path).map_err(with_name)?;
    let mut head = [0u8; MIME_HEAD as usize];
    let got = bytes.read_at(&mut head, 0).map_err(with_name)?;
    let len = bytes.metadata().map_err(with_name)?.len();
    Ok(Opened { name, bytes, inline: raster_mime(&head[..got]), len })
}

/// A human's purge (AC-109): the bytes go for good; the history keeps who did it and the name.
/// The bytes are set aside before the row goes and put back when that fails, so no row ever
/// names bytes that are gone (D14); what is set aside goes after the commit, else at the sweep.
pub fn delete(store: &Store, dir: &Path, id: &str, author: &str, at: i64) -> Result<Option<String>, String> {
    let path = path_of(dir, id)?;
    let aside = path.with_extension(DELETING);
    let mut moved = false;
    let done = store.with(|tx| {
        let found: Option<(Option<String>, String)> = tx.query_row("SELECT task, name FROM files WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(sql)?;
        let (task, name) = found.ok_or_else(|| "No such file".to_string())?;
        match std::fs::rename(&path, &aside) {
            Ok(()) => moved = true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{name}: {e}")),
        }
        tx.execute("DELETE FROM files WHERE id = ?1", [id]).map_err(sql)?;
        let mut shown = None;
        if let Some(key) = &task {
            let who = ops::user_name(tx, author)?;
            ops::log(tx, key, author, "edit", &format!("{who} deleted the file {name}"), None, at)?;
            shown = Some(tx.query_row("SELECT slug FROM tasks WHERE id = ?1", [key], |r| r.get::<_, String>(0)).map_err(sql)?);
        }
        Ok(shown)
    });
    match &done {
        Ok(_) if moved => {
            if let Err(e) = std::fs::remove_file(&aside) {
                tracing::warn!(event = "tasks.file_undeleted", id, error = %e);   // the sweep takes it
            }
        }
        Err(_) if moved => {
            if let Err(e) = std::fs::rename(&aside, &path) {
                tracing::warn!(event = "tasks.file_unrestored", id, error = %e);
            }
        }
        _ => {}
    }
    done
}

/// Files of windows never saved, older than 7 days, go, a report's never (terminum-reports.md AC-265); how many.
pub fn sweep(store: &Store, dir: &Path, at: i64) -> Result<usize, String> {
    let gone: Vec<String> = store.with(|tx| {
        rows(tx, concat!("DELETE FROM files WHERE ", unattached!(), " AND at < ?1 RETURNING id"), [at - UNUSED_SECONDS], |r| r.get(0))
    })?;
    for id in &gone {
        let _ = std::fs::remove_file(path_of(dir, id)?);
    }
    // bytes whose row a crash never wrote: an hour old at least, one may be on its way now; a
    // purge's bytes set aside, whatever their age
    if let Ok(entries) = std::fs::read_dir(folder(dir)) {
        let known: std::collections::HashSet<String> = store.with(|tx| rows(tx, "SELECT id FROM files", [], |r| r.get(0)))?.into_iter().collect();
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age.as_secs() > ORPHAN_SECONDS);
            if Path::new(&name).extension().is_some_and(|x| x == DELETING) || (old && !known.contains(&name)) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(gone.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tasks::ops::{create, NewTask};
    use crate::tasks::store::{Store, HUMAN};

    #[test]
    fn ac109_the_folder_s_first_name_moves_once() {
        let dir = crate::testutil::fresh_dir("files-moved");
        std::fs::create_dir(dir.join("kanban-files")).unwrap();
        std::fs::write(dir.join("kanban-files").join("x"), "kept").unwrap();
        move_old_folder(&dir).unwrap();
        assert_eq!(std::fs::read_to_string(folder(&dir).join("x")).unwrap(), "kept");
        std::fs::create_dir(dir.join("kanban-files")).unwrap();
        move_old_folder(&dir).unwrap();
        assert!(folder(&dir).join("x").exists(), "what stands under the new name is never written over");
    }

    fn fresh(name: &str) -> (Store, PathBuf) {
        let dir = crate::testutil::fresh_dir(name);
        (Store::open(dir.join("kanban.sqlite")), dir)
    }

    fn task(s: &Store) -> String {
        s.with(|tx| create(tx, HUMAN, NewTask { title: "t".into(), ..Default::default() }, 1)).unwrap().id
    }

    #[test]
    fn ac109_a_file_is_kept_private_and_joins_its_task() {
        use std::os::unix::fs::PermissionsExt;
        let (s, dir) = fresh("tf-keep");
        let id = task(&s);
        let f = keep(&s, &dir, "../sub/shot.png", b"\x89PNG\r\n\x1a\nrest", 5).unwrap();
        assert_eq!((f.name.as_str(), f.mime.as_str(), f.bytes), ("shot.png", "image/png", 12));
        let path = folder(&dir).join(&f.id);
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(folder(&dir)).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(s.with(|tx| of_task(tx, &id)).unwrap(), vec![], "not until it is attached");
        s.with(|tx| attach(tx, std::slice::from_ref(&f.id), &id, None)).unwrap();
        assert_eq!(s.with(|tx| of_task(tx, &id)).unwrap(), vec![f.clone()]);
        assert_eq!(std::fs::read(&path).unwrap(), b"\x89PNG\r\n\x1a\nrest");
        assert_eq!(open(&s, &dir, &f.id).unwrap().inline, Some("image/png"), "as its first bytes say");
        assert!(s.with(|tx| attach(tx, std::slice::from_ref(&f.id), &id, None)).is_err(), "attached once");
    }

    #[test]
    fn ac109_only_raster_pictures_show_inline_by_their_bytes() {
        assert_eq!(raster_mime(b"\x89PNG\r\n\x1a\nx"), Some("image/png"));
        assert_eq!(raster_mime(b"\xff\xd8\xffx"), Some("image/jpeg"));
        assert_eq!(raster_mime(b"GIF89ax"), Some("image/gif"));
        assert_eq!(raster_mime(b"RIFF1234WEBPx"), Some("image/webp"));
        for not in [b"<svg xmlns=".as_slice(), b"<!doctype html>", b"%PDF-1.7", b""] {
            assert_eq!(raster_mime(not), None);
        }
    }

    #[test]
    fn ac109_only_what_shows_as_a_picture_is_kept_as_one() {
        assert_eq!(mime_of("shot.png", b"\x89PNG\r\n\x1a\nx"), "image/png");
        assert_eq!(mime_of("shot.txt", b"\xff\xd8\xffx"), "image/jpeg", "by its bytes, not its name");
        for not_shown in ["x.svg", "x.bmp", "x.png"] {
            assert_eq!(mime_of(not_shown, b"<svg/>"), "application/octet-stream", "{not_shown}");
        }
        assert_eq!(mime_of("notes.txt", b"hello"), "text/plain");
    }

    #[test]
    fn ac109_a_name_is_kept_clean_and_ids_are_never_paths() {
        let (s, dir) = fresh("tf-names");
        assert_eq!(keep(&s, &dir, "a\u{7}b.txt", b"x", 1).unwrap().name, "ab.txt");
        assert_eq!(keep(&s, &dir, "dir/", b"x", 1).unwrap_err(), "A file needs a name");
        assert!(open(&s, &dir, "../../etc/passwd").is_err());
        assert!(open(&s, &dir, "0123456789abcdef0123456789abcdef").is_err());
    }

    #[test]
    fn ac109_over_100_mb_is_refused() {
        let (s, dir) = fresh("tf-big");
        let big = vec![0u8; MOST_BYTES + 1];
        assert_eq!(keep(&s, &dir, "shot.mov", &big, 1).unwrap_err(), "shot.mov is over 100 MB");
        assert_eq!(std::fs::read_dir(folder(&dir)).map_or(0, Iterator::count), 0, "nothing stands of what was refused");
        assert!(!folder(&dir).exists() || std::fs::read_dir(folder(&dir)).unwrap().next().is_none());
    }

    #[test]
    fn ac109_a_purge_takes_the_bytes_and_keeps_who_did_it() {
        let (s, dir) = fresh("tf-purge");
        let id = task(&s);
        let f = keep(&s, &dir, "secret.txt", b"key", 1).unwrap();
        s.with(|tx| attach(tx, std::slice::from_ref(&f.id), &id, None)).unwrap();
        assert_eq!(delete(&s, &dir, &f.id, HUMAN, 2).unwrap().as_deref(), Some(id.as_str()));
        assert!(!folder(&dir).join(&f.id).exists());
        assert!(open(&s, &dir, &f.id).is_err());
        let h = s.with(|tx| ops::history(tx, &id)).unwrap();
        assert!(h.as_array().unwrap().iter().any(|e| e["text"].as_str().is_some_and(|t| t.ends_with("deleted the file secret.txt"))));
    }

    /// AC-109 failure (D14): a purge that fails leaves its file whole, row and bytes; leftovers
    /// of a crash (bytes set aside, bytes with no row an hour old) go at the sweep.
    #[test]
    fn ac109_a_failed_purge_keeps_the_file_and_a_crash_s_bytes_are_swept() {
        let (s, dir) = fresh("tf-purge-fails");
        let id = task(&s);
        let f = keep(&s, &dir, "notes.txt", b"kept", 1).unwrap();
        s.with(|tx| attach(tx, std::slice::from_ref(&f.id), &id, None)).unwrap();
        assert!(delete(&s, &dir, &f.id, "nobody", 2).is_err(), "no such user: the purge fails");
        let mut bytes = open(&s, &dir, &f.id).expect("row and bytes stay").bytes;
        let mut text = String::new();
        std::io::Read::read_to_string(&mut bytes, &mut text).unwrap();
        assert_eq!(text, "kept");
        let aside = folder(&dir).join(format!("{}.{DELETING}", "a".repeat(32)));
        std::fs::write(&aside, "x").unwrap();
        let stray = folder(&dir).join("b".repeat(32));
        std::fs::write(&stray, "x").unwrap();
        let young = folder(&dir).join("c".repeat(32));
        std::fs::write(&young, "x").unwrap();
        std::fs::File::options().write(true).open(&stray).unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(ORPHAN_SECONDS + 60)).unwrap();
        sweep(&s, &dir, 3).unwrap();
        assert!(!aside.exists() && !stray.exists(), "set aside, or an hour without a row: gone");
        assert!(young.exists() && folder(&dir).join(&f.id).exists(), "one on its way, and a file with its row, stay");
    }

    #[test]
    fn ac106_a_draft_s_unused_files_go_after_7_days() {
        let (s, dir) = fresh("tf-sweep");
        let old = keep(&s, &dir, "old.txt", b"x", 1000).unwrap();
        let new = keep(&s, &dir, "new.txt", b"x", 1000 + UNUSED_SECONDS).unwrap();
        let id = task(&s);
        let used = keep(&s, &dir, "used.txt", b"x", 1000).unwrap();
        s.with(|tx| attach(tx, std::slice::from_ref(&used.id), &id, None)).unwrap();
        assert_eq!(sweep(&s, &dir, 1001 + UNUSED_SECONDS).unwrap(), 1);
        assert!(!folder(&dir).join(&old.id).exists());
        assert!(folder(&dir).join(&new.id).exists() && folder(&dir).join(&used.id).exists());
    }
}
