// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! The state folder's upkeep (terminum-lifecycle.md AC-316): what no writer bounds as it writes. A
//! tunnel's or a link's socket file outlives the ssh or the listener that made it, the store's copies
//! from before an upgrade are judged only at the next upgrade, and a project folder under `sessions/`
//! is trimmed only when written: each is removed here, at a start and once a day.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::app::Shared;

const EVERY: Duration = Duration::from_secs(86_400);
/// The folders of the app folder that hold only sockets terminumd itself made.
const SOCKET_FOLDERS: [&str; 2] = ["agents", "links"];

/// A socket file that goes with its owner: ssh leaves its `-L` listener's file behind when it ends.
pub struct Sock(pub PathBuf);

impl Drop for Sock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Removes the sockets an earlier terminumd left in `dir`'s socket folders; how many. Only for the
/// terminumd that holds `dir` (`sock::bind`), before it starts a tunnel or a link: none of them is its own.
pub fn clear_sockets(dir: &Path) -> usize {
    use std::os::unix::fs::FileTypeExt;
    SOCKET_FOLDERS.iter().map(|folder| dir.join(folder))
        .filter(|folder| crate::runlink::check_dir(folder, false).is_ok())   // ours alone: a link may lead to another's sockets
        .flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_socket()) && e.path().extension().is_some_and(|x| x == "sock"))
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}

/// At a start and each day: the store's old copies, the Boss's journal past its 180 days (terminum-boss.md AC-321), with what
/// the write-ahead log holds of it, the
/// temporary files a killed write left beside the state files, and the project folders nothing wrote for long.
pub async fn daily(app: Shared) {
    loop {
        let a = app.clone();
        let _ = tokio::task::spawn_blocking(move || {
            a.tasks.prune_backups();
            match a.tasks.with(crate::boss::journal::prune) {
                Ok(0) => {}
                Ok(rows) => tracing::info!(event = "upkeep.journal", rows, "rows of the Boss's journal older than 180 days removed"),
                Err(error) => tracing::warn!(event = "upkeep.journal", %error),
            }
            a.tasks.checkpoint();                        // what went now, and what a reader held at the last purge
            let (folders, in_folders) = a.sent.sweep();
            let leftovers = in_folders + [&a.cfg.dir, &a.cfg.home].iter().map(|dir| crate::config::sweep_leftovers(dir)).sum::<usize>();
            if leftovers > 0 {
                tracing::info!(event = "upkeep.leftovers", leftovers, "temporary files a killed write left removed");
            }
            if folders > 0 {
                tracing::info!(event = "upkeep.sessions", folders, "project folders not written for 180 days removed");
            }
        }).await;
        tokio::time::sleep(EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AC-316: only sockets named `.sock` in the socket folders go; another file, and a socket elsewhere, stay.
    #[test]
    fn ac316_a_start_clears_the_sockets_left_behind() {
        let dir = crate::testutil::fresh_dir("up");
        for folder in ["agents", "links", "other"] {
            crate::config::private_dir(&dir.join(folder));
            drop(std::os::unix::net::UnixListener::bind(dir.join(folder).join("a.sock")).unwrap());
        }
        std::fs::write(dir.join("agents/note.sock"), b"a file").unwrap();
        std::fs::write(dir.join("agents/keep"), b"a file").unwrap();
        assert_eq!(clear_sockets(&dir), 2);
        let left = |folder: &str| {
            let mut names: Vec<String> = std::fs::read_dir(dir.join(folder)).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        assert_eq!((left("agents"), left("links"), left("other")), (vec!["keep".to_string(), "note.sock".into()], vec![], vec!["a.sock".to_string()]));
        assert_eq!(clear_sockets(&dir.join("absent")), 0, "no folder is no sockets");
        std::fs::remove_dir(dir.join("links")).unwrap();
        std::os::unix::fs::symlink(dir.join("other"), dir.join("links")).unwrap();
        assert_eq!((clear_sockets(&dir), left("other")), (0, vec!["a.sock".to_string()]), "a linked folder is another's");
    }

    /// AC-316: a tunnel's socket file goes when the tunnel that named it does.
    #[test]
    fn ac316_a_socket_goes_with_its_owner() {
        let dir = crate::testutil::fresh_dir("us");
        let path = dir.join("a.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        drop((listener, Sock(path.clone())));
        assert!(!path.exists());
        drop(Sock(path));   // one that never appeared is no error
    }

    /// AC-316: only a write's own temporary names go, once a day old.
    #[test]
    fn ac316_a_killed_write_s_temporary_files_go_after_a_day() {
        let dir = crate::testutil::fresh_dir("ul");
        let days_ago = std::time::SystemTime::now() - Duration::from_secs(2 * 86_400);
        for name in [".plans.json.41.7.new", ".young.json.41.8.new", ".note.new", "plans.json", ".a.x.1.new", "..1.2.new"] {
            let f = std::fs::File::create(dir.join(name)).unwrap();
            if !name.contains("young") { f.set_modified(days_ago).unwrap(); }
        }
        assert_eq!(crate::config::sweep_leftovers(&dir), 1);
        assert!(!dir.join(".plans.json.41.7.new").exists());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 5);
    }
}
