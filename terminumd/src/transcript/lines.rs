// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A transcript's lines by where they begin (`terminum-boss.md` AC-330): its agent may be writing it, so a last line
//! with no end yet is left for the next reading, and a line of any length costs no more than LINE_MOST of memory.

use std::cell::Cell;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

/// The longest line read; a longer one is passed over and counted.
pub const LINE_MOST: usize = 16 << 20;

pub struct Lines {
    reader: BufReader<File>,
    /// where the next line begins: the end of the last whole one
    pub at: u64,
    /// read no line that begins here or later
    until: u64,
    most: usize,
    buf: Vec<u8>,
}

/// A line without its end; `bytes` none: longer than what is read.
pub struct Line<'a> {
    pub at: u64,
    pub bytes: Option<&'a [u8]>,
}

impl Lines {
    pub fn new(mut file: File, from: u64, until: Option<u64>) -> io::Result<Lines> {
        file.seek(SeekFrom::Start(from))?;
        Ok(Lines { reader: BufReader::with_capacity(1 << 18, file), at: from, until: until.unwrap_or(u64::MAX), most: LINE_MOST, buf: Vec::new() })
    }

    /// The next whole line; none at the end, or before a line still being written.
    pub fn next(&mut self) -> io::Result<Option<Line<'_>>> {
        if self.at >= self.until {
            return Ok(None);
        }
        self.buf.clear();
        let (mut size, mut over) = (0u64, false);
        loop {
            let chunk = self.reader.fill_buf()?;
            if chunk.is_empty() {
                return Ok(None);
            }
            let end = chunk.iter().position(|b| *b == b'\n');
            let part = &chunk[..end.unwrap_or(chunk.len())];
            over |= self.buf.len() + part.len() > self.most;
            if !over {
                self.buf.extend_from_slice(part);
            }
            let used = part.len() + usize::from(end.is_some());
            size += used as u64;
            self.reader.consume(used);
            if end.is_some() {
                break;
            }
        }
        let at = self.at;
        self.at += size;
        Ok(Some(Line { at, bytes: (!over).then_some(self.buf.as_slice()) }))
    }
}

/// How much one call may read and how long it may take (`terminum-boss.md` §9 "Limits"): past either it answers with
/// what it has and says so.
pub struct Budget {
    left: Cell<u64>,
    until: Instant,
}

impl Budget {
    pub fn new(bytes: u64, time: Duration) -> Budget {
        Budget { left: Cell::new(bytes), until: Instant::now() + time }
    }

    pub fn spent(&self) -> bool {
        self.left.get() == 0 || Instant::now() >= self.until
    }

    pub fn read(&self, bytes: u64) {
        self.left.set(self.left.get().saturating_sub(bytes));
    }
}

/// Where the last lines of `file` before `end` begin: at most `most` bytes of them, or one line however long.
pub fn before(file: &File, end: u64, most: u64) -> io::Result<u64> {
    let mut file = file.try_clone()?;
    let mut from = end;
    let mut chunk = Vec::new();
    // the line that ends at `end` closes with a newline of its own, which begins nothing
    let mut known = end.saturating_sub(1);
    loop {
        let to = known;
        from = from.saturating_sub(most.max(1));
        if from == 0 {
            return Ok(0);
        }
        file.seek(SeekFrom::Start(from - 1))?;
        chunk.clear();
        file.by_ref().take(to.saturating_sub(from - 1)).read_to_end(&mut chunk)?;
        if let Some(i) = chunk.iter().position(|b| *b == b'\n') {
            return Ok(from + i as u64);
        }
        known = from - 1;
    }
}

/// The whole line that begins at `at`, if one does.
pub fn one_at(file: &File, at: u64) -> Option<Vec<u8>> {
    let mut file = file.try_clone().ok()?;
    if at > 0 {
        let mut before = [0u8];
        file.seek(SeekFrom::Start(at - 1)).ok()?;
        file.read_exact(&mut before).ok()?;
        if before != *b"\n" {
            return None;
        }
    }
    let mut lines = Lines::new(file, at, None).ok()?;
    lines.next().ok()??.bytes.map(<[u8]>::to_vec)
}
