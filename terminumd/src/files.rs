// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! Reading files for the viewer: text with limits, binary detection, raw bytes for images.

use std::fs;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::listing::mtime_ns;
use crate::ops::{io, OpError};

/// `path` with its nearest existing ancestor resolved through symlinks and the parts that do not exist yet
/// appended; None when no ancestor resolves (a part that does not exist followed by `..`).
pub fn resolved(path: &Path) -> Option<PathBuf> {
    let mut existing = path;
    let mut rest = Vec::new();
    let real = loop {
        match fs::canonicalize(existing) {
            Ok(r) => break r,
            Err(_) => {
                rest.push(existing.file_name()?.to_owned());
                existing = existing.parent()?;
            }
        }
    };
    Some(rest.iter().rev().fold(real, |acc, n| acc.join(n)))
}

pub const TRUNCATED_BYTES: usize = 1 << 20;
pub const SNIFF_BYTES: usize = 8192;

#[derive(Serialize, Debug)]
pub struct FileView {
    pub path: String,
    pub size: u64,
    pub etag: String,
    pub binary: bool,
    pub mime: Option<String>,
    pub truncated: bool,
    pub utf8: bool,
    pub writable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

pub fn etag(m: &fs::Metadata) -> String {
    format!("{}-{}-{}", mtime_ns(m), m.ino(), m.len())
}

/// Folders where the panel may write, canonicalized (so /tmp matches /private/tmp).
pub struct Roots(Vec<PathBuf>);

impl Roots {
    pub fn parse(spec: &str) -> Self {
        let home = std::env::var("HOME").unwrap_or_default();
        Roots(
            spec.split(':')
                .filter(|s| !s.is_empty())
                .map(|s| s.replacen("$HOME", &home, 1))
                .filter_map(|s| fs::canonicalize(s).ok())
                .collect(),
        )
    }

    /// True if `path` is inside a writable root. The nearest existing ancestor is resolved
    /// through symlinks (so a link cannot escape); parts that do not exist yet are appended.
    pub fn allows(&self, path: &Path) -> bool {
        if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return false;
        }
        resolved(path).is_some_and(|full| self.0.iter().any(|root| full.starts_with(root)))
    }

    /// Like `allows`, but for the directory entry itself: a symlink is judged by where the
    /// link lives, not by its target (rename and trash act on the link).
    pub fn allows_entry(&self, path: &Path) -> bool {
        match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) if name != ".." => {
                fs::canonicalize(parent).is_ok_and(|p| self.0.iter().any(|root| p.join(name).starts_with(root)))
            }
            _ => false,
        }
    }

    pub fn list(&self) -> Vec<String> {
        self.0.iter().map(|p| p.display().to_string()).collect()
    }
}

/// Open `path` for reading only if it is a regular file, judged on the open file: a FIFO or
/// a device (`/dev/zero` linked from a README) would block or never end (AC-03).
pub fn open_regular(path: &Path) -> Result<(fs::File, fs::Metadata), OpError> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt;
    let kind = |meta: &fs::Metadata| match () {
        _ if meta.is_dir() => Err(OpError::BadName("Is a directory".into())),
        _ if !meta.is_file() => Err(OpError::BadName("Not a regular file".into())),
        _ => Ok(()),
    };
    // never open a device (opening a serial port has effects), then check again what was
    // opened, non-blocking, in case the path was replaced meanwhile
    kind(&fs::metadata(path).map_err(|e| io(e, path))?)?;
    let f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).map_err(|e| io(e, path))?;
    let meta = f.metadata().map_err(|e| io(e, path))?;
    kind(&meta)?;
    unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETFL, libc::fcntl(f.as_raw_fd(), libc::F_GETFL) & !libc::O_NONBLOCK) };
    Ok((f, meta))
}

/// A file open for reading and where it really lies.
#[derive(Debug)]
pub struct Opened {
    pub file: fs::File,
    pub meta: fs::Metadata,
    pub real: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Refused {
    Gone,
    Outside,
    Unread(String),
}

/// Times a file replaced while it was being opened is opened again.
const AGAIN: usize = 3;

/// Opens the regular file at `path` if `fits` takes where it really lies: opened first, then judged by where the opened
/// file is, so nothing put in a path's place between a look and a read is ever read (`terminum-boss.md` AC-330, AC-331).
pub fn open_judged(path: &Path, fits: impl Fn(&Path) -> bool) -> Result<Opened, Refused> {
    for _ in 0..AGAIN {
        let (file, _) = open_regular(path).map_err(|e| match e {
            OpError::Missing(_) => Refused::Gone,
            e => Refused::Unread(e.message().to_string()),
        })?;
        let meta = file.metadata().map_err(|e| Refused::Unread(e.to_string()))?;
        // replaced meanwhile: its name is no more its own, and a system says so in that name
        if meta.nlink() == 0 {
            continue;
        }
        let real = real_path(&file).map_err(|e| Refused::Unread(e.to_string()))?;
        if fs::metadata(&real).is_ok_and(|m| (m.dev(), m.ino()) == (meta.dev(), meta.ino())) {
            return if fits(&real) { Ok(Opened { file, meta, real }) } else { Err(Refused::Outside) };
        }
    }
    Err(Refused::Gone)
}

#[cfg(target_os = "linux")]
fn real_path(file: &fs::File) -> std::io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(not(target_os = "linux"))]
fn real_path(file: &fs::File) -> std::io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStringExt;
    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes a path of at most PATH_MAX bytes, its end included, into the buffer given
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    buf.truncate(buf.iter().position(|b| *b == 0).unwrap_or(0));
    Ok(PathBuf::from(std::ffi::OsString::from_vec(buf)))
}

/// When a file was last written, unix ms.
pub fn written_at(meta: &fs::Metadata) -> i64 {
    i64::try_from(mtime_ns(meta) / 1_000_000).unwrap_or(0)
}

/// Whether a file that begins so is not text.
pub fn is_binary(bytes: &[u8]) -> bool {
    bytes[..bytes.len().min(SNIFF_BYTES)].contains(&0)
}

pub fn read_view(path: &Path, text_max: u64, roots: &Roots) -> Result<FileView, OpError> {
    let (f, meta) = open_regular(path)?;
    let size = meta.len();
    let truncated = size > text_max;
    let want = if truncated { TRUNCATED_BYTES } else { size as usize };
    let mut buf = Vec::with_capacity(want.min(64 << 20));
    f.take(want as u64).read_to_end(&mut buf).map_err(|e| io(e, path))?;
    let binary = is_binary(&buf);
    let mime = mime_guess::from_path(path).first().map(|m| m.essence_str().to_string());
    let (text, utf8) = if binary {
        (None, true)
    } else {
        match String::from_utf8(buf) {
            Ok(s) => (Some(s), true),
            Err(e) => {
                // a truncated read may cut a multi-byte char at the end: that is still UTF-8
                let valid = e.utf8_error().valid_up_to();
                let bytes = e.into_bytes();
                if truncated && bytes.len() - valid < 4 {
                    (Some(String::from_utf8_lossy(&bytes[..valid]).into_owned()), true)
                } else {
                    (Some(String::from_utf8_lossy(&bytes).into_owned()), false)
                }
            }
        }
    };
    // owner-writable is a good-enough hint; the real check happens at save time
    let perm_ok = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o200 != 0;
    Ok(FileView {
        path: path.display().to_string(),
        size,
        etag: etag(&meta),
        binary,
        mime,
        truncated,
        utf8,
        writable: !binary && !truncated && utf8 && perm_ok && roots.allows(path),
        text,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = crate::testutil::temp_root().join(format!("fbd-files-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        d.join(name)
    }

    #[test]
    fn text_binary_huge_missing() {
        let roots = Roots::parse(&crate::testutil::temp_root().display().to_string());
        let t = tmp("a.rs");
        fs::write(&t, "fn main() {}\n").unwrap();
        let v = read_view(&t, 1 << 20, &roots).unwrap();
        assert!(!v.binary && v.utf8 && !v.truncated && v.writable);
        assert_eq!(v.text.as_deref(), Some("fn main() {}\n"));

        let b = tmp("x.ico");
        fs::write(&b, [0u8, 0, 1, 0, 1, 0]).unwrap();
        let v = read_view(&b, 1 << 20, &roots).unwrap();
        assert!(v.binary && v.text.is_none() && !v.writable);

        let h = tmp("big.log");
        fs::write(&h, "é".repeat(TRUNCATED_BYTES)).unwrap(); // 2 MB of 2-byte chars
        let v = read_view(&h, 1 << 20, &roots).unwrap();
        assert!(v.truncated && v.utf8 && !v.writable);
        assert!(v.text.unwrap().len() <= TRUNCATED_BYTES);

        let l = tmp("latin1.txt");
        fs::write(&l, [b'c', b'a', b'f', 0xe9]).unwrap();
        let v = read_view(&l, 1 << 20, &roots).unwrap();
        assert!(!v.utf8 && !v.writable);

        assert!(matches!(read_view(&tmp("missing"), 1 << 20, &roots), Err(OpError::Missing(_))));
        assert_eq!(read_view(t.parent().unwrap(), 1 << 20, &roots).unwrap_err(), OpError::BadName("Is a directory".into()));
    }

    /// A pipe without a writer and an endless device are refused, never waited on: the checks run
    /// on a thread of their own, so one that blocks fails the test (after 10 s) instead of hanging it.
    #[test]
    fn only_regular_files_are_read() {
        let fifo = tmp("pipe");
        let _ = fs::remove_file(&fifo);
        let c = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let roots = Roots::parse("/nonexistent");
            let got: Vec<_> = [Path::new("/dev/zero"), Path::new("/dev/random"), fifo.as_path()].iter()
                .map(|p| (p.to_path_buf(), read_view(p, 1 << 20, &roots).err(), open_regular(p).is_err())).collect();
            let _ = tx.send(got);
        });
        let got = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("nothing blocked or read forever");
        for (p, err, refused) in got {
            assert_eq!(err, Some(OpError::BadName("Not a regular file".into())), "{p:?}");
            assert!(refused, "{p:?}");
        }
    }

    #[test]
    fn roots_block_outside_and_symlink_escape() {
        let roots = Roots::parse(&crate::testutil::temp_root().display().to_string());
        assert!(!roots.allows(Path::new("/etc/hosts")));
        let link = tmp("escape");
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink("/etc", &link).unwrap();
        assert!(!roots.allows(&link.join("hosts")));
        assert!(roots.allows(&tmp("new-file.txt")));
    }
}
