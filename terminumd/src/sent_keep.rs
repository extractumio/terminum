// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! How long a project's folder under `~/.terminum/sessions/` and its panes' asked quotes are kept
//! (terminum-lifecycle.md AC-316); its answers' ends are trimmed where they are written (`sent.rs`).

use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};

use super::{Sent, FILES, KEEP_DAYS};

/// The panes of asked.json whose newest quote is older than KEEP_DAYS go at its next write (AC-316): a quote's
/// time is its `at`; a list from before times were kept counts from now, one that is no list of quotes goes.
pub(super) fn expire(all: &mut Value, now: u64) {
    let oldest = now.saturating_sub(KEEP_DAYS * 86_400);
    let Some(panes) = all.as_object_mut() else { return };
    panes.retain(|_, pane| match pane.as_array_mut().and_then(|list| list.last_mut()) {
        Some(newest) if newest["at"].is_u64() => newest["at"].as_u64() >= Some(oldest),
        Some(newest) if newest.is_object() => { newest["at"] = json!(now); true }
        _ => false,
    });
}

/// Whether `name` is a project's folder: `id`'s 16 hexadecimal digits.
fn is_project(name: &std::ffi::OsStr) -> bool {
    name.to_str().is_some_and(|n| n.len() == 16 && n.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// When `path` was last written: None when there is none; an error when that cannot be told.
fn written(path: &Path) -> std::io::Result<Option<std::time::SystemTime>> {
    match path.symlink_metadata() {
        Ok(m) => m.modified().map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

impl Sent {
    /// Removes the project folders nothing wrote for KEEP_DAYS (AC-316; their answers' ends are past keeping, their
    /// panes' quotes idle as long): this module's files, then the folder when that emptied it; how many went. In
    /// every project folder, a replaced file's temporary copy a crash left goes after a day. Only folders named as
    /// `id` names them, in a root that is no link; one whose age cannot be told is left. Blocking.
    pub fn sweep(&self) -> usize {
        let _w = self.write.lock();
        if !self.root.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return 0;
        }
        let now = std::time::SystemTime::now();
        let (cutoff, crashed) = (now - Duration::from_secs(KEEP_DAYS * 86_400), now - Duration::from_secs(86_400));
        let mut gone = 0;
        for dir in std::fs::read_dir(&self.root).into_iter().flatten().flatten() {
            if !(dir.file_type().is_ok_and(|t| t.is_dir()) && is_project(&dir.file_name())) {
                continue;
            }
            for f in std::fs::read_dir(dir.path()).into_iter().flatten().flatten() {
                let name = f.file_name();
                let ours = name.to_str().is_some_and(|n| n.ends_with(".new") && FILES.iter().any(|file| n.starts_with(&format!(".{file}."))));
                if ours && written(&f.path()).is_ok_and(|t| t.is_some_and(|t| t < crashed)) {
                    let _ = std::fs::remove_file(f.path());
                }
            }
            let files = FILES.map(|f| dir.path().join(f));
            let Ok(times) = files.iter().map(|f| written(f)).collect::<std::io::Result<Vec<_>>>() else { continue };
            match times.into_iter().flatten().max() {
                Some(newest) if newest >= cutoff => continue,
                Some(_) => files.iter().for_each(|f| { let _ = std::fs::remove_file(f); }),
                None => {}   // none of its files: emptied by an earlier sweep that could not remove it, or never written
            }
            gone += usize::from(std::fs::remove_dir(dir.path()).is_ok());
        }
        gone
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::{id, read_object};
    use super::*;

    fn store() -> (Sent, PathBuf) {
        let dir = crate::testutil::temp_root().join(format!("tm-keep-{}-{}", std::process::id(), rand::random::<u32>()));
        (Sent::new(dir.clone()), dir)
    }

    /// AC-316: a pane's quotes go 180 days after its last one, at the file's next write, its own write too; lists
    /// from before times were kept count from that write; the numbers given stay plain numbers (a rollback reads them).
    #[test]
    fn ac316_a_pane_s_quotes_go_180_days_after_its_last() {
        let (s, dir) = store();
        let folder = dir.join(id("local", "/p"));
        let old = crate::auth::store::unix_now() - (KEEP_DAYS + 1) * 86_400;
        std::fs::create_dir_all(&folder).unwrap();
        let stale = |n: u64| json!([{"n": n, "text": "t", "line": 1, "at": old}]);
        std::fs::write(folder.join("asked.json"), json!({"gone": stale(9), "back": stale(7),
            "legacy": [{"n": 4, "text": "t", "line": 1}], "empty": [], "odd": 3}).to_string()).unwrap();
        s.keep_asked("local", "/p", "back", 8, "new", 2).unwrap();
        let asked = read_object(&folder.join("asked.json"));
        assert_eq!(asked.as_object().unwrap().keys().collect::<Vec<_>>(), ["back", "legacy"]);
        assert_eq!(asked["back"].as_array().map(Vec::len), Some(1), "its own old quotes went before the new one came");
        assert!(asked["legacy"][0]["at"].is_u64(), "counted from this write");
        assert_eq!(s.next_question("local", "/p", "back", 0).unwrap(), 1);
        assert_eq!(read_object(&folder.join("quotes.json")), json!({"back": 1}), "a number, as every build reads it");
        assert!(folder.join("meta.json").is_file(), "a folder without its meta.json gets it at the next write");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// AC-316: a project folder nothing wrote for 180 days goes; a written one, another's file and folder, a link stay;
    /// a crash's temporary copy goes after a day; an emptied folder that stayed goes at the next sweep.
    #[test]
    fn ac316_a_project_folder_not_written_for_180_days_goes() {
        let (s, dir) = store();
        let ago = |days: u64| std::time::SystemTime::now() - Duration::from_secs(days * 86_400);
        let age = |p: &Path, days: u64| std::fs::File::options().append(true).open(p).unwrap().set_modified(ago(days)).unwrap();
        for path in ["/idle", "/live", "/mixed"] {
            s.add_end("local", path, "k", 1, "done").unwrap();
            s.keep_asked("local", path, "k", 1, "q", 1).unwrap();
            s.next_question("local", path, "k", 0).unwrap();
        }
        let folder = |path: &str| dir.join(id("local", path));
        for path in ["/idle", "/mixed"] { FILES.iter().for_each(|f| age(&folder(path).join(f), KEEP_DAYS + 1)); }
        age(&folder("/live").join("meta.json"), KEEP_DAYS + 1);
        for (name, days) in [(".asked.json.1.2.new", 2), (".asked.json.1.3.new", 0), (".other.1.2.new", 2)] {
            std::fs::write(folder("/live").join(name), b"{}").unwrap();
            age(&folder("/live").join(name), days);
        }
        std::fs::write(folder("/mixed").join("note"), b"not ours").unwrap();
        std::os::unix::fs::symlink(folder("/live"), dir.join("00000000000000ff")).unwrap();
        std::fs::write(dir.join("file"), b"not a folder").unwrap();
        std::fs::create_dir(dir.join("archive")).unwrap();
        std::fs::write(dir.join("archive/meta.json"), b"{}").unwrap();
        age(&dir.join("archive/meta.json"), KEEP_DAYS + 1);
        assert_eq!(s.sweep(), 1);
        assert!(!folder("/idle").exists() && folder("/live").join("ends.jsonl").is_file() && dir.join("archive/meta.json").is_file());
        let names = |d: PathBuf| { let mut n: Vec<String> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect(); n.sort(); n };
        assert_eq!(names(folder("/mixed")), ["note"], "only this module's files went");
        assert_eq!(names(folder("/live")), [".asked.json.1.3.new", ".other.1.2.new", "asked.json", "ends.jsonl", "meta.json", "quotes.json"]);
        assert!(dir.join("00000000000000ff").exists() && dir.join("file").exists());
        std::fs::remove_file(folder("/mixed").join("note")).unwrap();
        assert_eq!(s.sweep(), 1, "an emptied folder that could not go then goes now, whatever its own age");
        assert_eq!(Sent::new(dir.join("absent")).sweep(), 0);
        std::os::unix::fs::symlink(&dir, dir.join("root")).unwrap();
        assert_eq!(Sent::new(dir.join("root")).sweep(), 0, "a linked root is not swept");
        let _ = std::fs::remove_dir_all(dir);
    }
}
