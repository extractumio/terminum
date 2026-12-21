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
        .filter(|folder| folder.symlink_metadata().is_ok_and(|m| m.is_dir()))   // a link may lead to another's sockets
        .flat_map(|folder| std::fs::read_dir(folder).into_iter().flatten().flatten())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_socket()) && e.path().extension().is_some_and(|x| x == "sock"))
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}

/// At a start and each day: the store's old copies and the project folders nothing wrote for long.
pub async fn daily(app: Shared) {
    loop {
        let a = app.clone();
        let _ = tokio::task::spawn_blocking(move || {
            a.tasks.prune_backups();
            let folders = a.sent.sweep();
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
        let dir = crate::testutil::temp_root().join(format!("up{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for folder in ["agents", "links", "other"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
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
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// AC-316: a tunnel's socket file goes when the tunnel that named it does.
    #[test]
    fn ac316_a_socket_goes_with_its_owner() {
        let dir = crate::testutil::temp_root().join(format!("us{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        drop((listener, Sock(path.clone())));
        assert!(!path.exists());
        drop(Sock(path));   // one that never appeared is no error
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
