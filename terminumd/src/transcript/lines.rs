// SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
//! A transcript's lines by where they begin (`terminum-boss.md` AC-330): its agent may be writing it, so a last line
//! with no end yet is left for the next reading, and a line of any length costs no more than LINE_MOST of memory.

use std::cell::Cell;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Seek, SeekFrom};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};

/// The longest line read; a longer one is passed over and counted.
pub const LINE_MOST: usize = 16 << 20;
/// How much of a file is read at a time where its lines are looked for, or read backwards.
pub const PART: u64 = 1 << 20;
/// How far a line's time may lie behind an earlier line's: tools that end side by side.
pub const STEP_BACK: i64 = 5000;

pub struct Lines {
    reader: BufReader<File>,
    /// where the next line begins: the end of the last whole one, or of what the budget let read of one too long to read
    pub at: u64,
    /// the file ends here for this reading
    until: u64,
    buf: Vec<u8>,
    /// the budget ended before the lines did
    pub cut: bool,
}

/// A line without its end; `bytes` none: longer than what is read.
pub struct Line<'a> {
    pub at: u64,
    pub bytes: Option<&'a [u8]>,
}

impl Lines {
    /// To read a file through.
    pub fn new(file: &File, from: u64, until: Option<u64>) -> io::Result<Lines> {
        Lines::ahead(1 << 18, file, from, until)
    }

    /// To read a line or two.
    fn few(file: &File, from: u64, until: Option<u64>) -> io::Result<Lines> {
        Lines::ahead(1 << 13, file, from, until)
    }

    fn ahead(bytes: usize, file: &File, from: u64, until: Option<u64>) -> io::Result<Lines> {
        let mut file = file.try_clone()?;
        file.seek(SeekFrom::Start(from))?;
        Ok(Lines { reader: BufReader::with_capacity(bytes, file), at: from, until: until.unwrap_or(u64::MAX), buf: Vec::new(), cut: false })
    }

    /// The time of the first line from here on that says one.
    pub fn time(&mut self, budget: &Budget) -> io::Result<Option<i64>> {
        while let Some(line) = self.next(budget)? {
            if let Some(time) = line.bytes.and_then(time_of) {
                return Ok(Some(time));
            }
        }
        Ok(None)
    }

    /// The next whole line; none at the end, before a line still being written, or where the budget ends.
    pub fn next(&mut self, budget: &Budget) -> io::Result<Option<Line<'_>>> {
        self.buf.clear();
        let (mut size, mut over) = (0u64, false);
        loop {
            if budget.spent() {
                self.cut = true;
                // one no one reads is gone through all the same: the next reading goes on from within it
                self.at += if over { size } else { 0 };
                return Ok(None);
            }
            let left = self.until.saturating_sub(self.at + size);
            let chunk = self.reader.fill_buf()?;
            let chunk = &chunk[..chunk.len().min(usize::try_from(left).unwrap_or(usize::MAX))];
            if chunk.is_empty() {
                return Ok(None);
            }
            let end = chunk.iter().position(|b| *b == b'\n');
            let part = &chunk[..end.unwrap_or(chunk.len())];
            over |= self.buf.len() + part.len() > LINE_MOST;
            if !over {
                self.buf.extend_from_slice(part);
            }
            let used = part.len() + usize::from(end.is_some());
            size += used as u64;
            self.reader.consume(used);
            budget.read(used as u64);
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

    /// Whether `bytes` more may be read.
    pub fn holds(&self, bytes: u64) -> bool {
        self.left.get() >= bytes
    }

    /// Nothing more is read.
    pub fn end(&self) {
        self.left.set(0);
    }
}

/// Where the last lines of `file` before `end` begin: at most `most` bytes of them, or one longer line; within a line
/// longer than what is read, a place in it.
pub fn before(file: &File, end: u64, most: u64, budget: &Budget) -> io::Result<u64> {
    let mut from = end;
    // the line that ends at `end` closes with a newline of its own, which begins nothing
    let mut known = end.saturating_sub(1);
    loop {
        from = from.saturating_sub(most.max(1));
        if from == 0 {
            return Ok(0);
        }
        if let Some(at) = newline(file, from - 1, known, budget)? {
            return Ok(at + 1);
        }
        if end - from > LINE_MOST as u64 || budget.spent() {
            return Ok(from);
        }
        known = from - 1;
    }
}

/// A line's own time, read without its other fields.
pub fn time_of(line: &[u8]) -> Option<i64> {
    #[derive(serde::Deserialize)]
    struct Stamp {
        timestamp: serde_json::Value,
    }
    serde_json::from_slice::<Stamp>(line).ok().map(|s| super::millis(&s.timestamp)).filter(|t| *t > 0)
}

/// Where two lines begin within `range`, found by halves until PART apart or no line says its time: the last line before
/// the first is no newer than `at`, the line at the second is newer. Lines are written as time goes, but for STEP_BACK.
fn split(file: &File, range: (u64, u64), at: i64, budget: &Budget) -> io::Result<(u64, u64)> {
    let (mut low, mut high) = range;
    while high - low > PART && !budget.spent() {
        let from = before(file, low + (high - low) / 2, PART / 16, budget)?;
        let mut lines = Lines::few(file, from, Some(high))?;
        match lines.time(budget)? {
            Some(t) if t > at && from > low => high = from,
            Some(t) if t <= at && lines.at > low && lines.at < high => low = lines.at,
            _ => break,
        }
    }
    Ok((low, high))
}

/// The byte past which every line of `file` is newer than `at` (by its own clock).
pub fn end_at(file: &File, len: u64, at: i64, budget: &Budget) -> io::Result<u64> {
    Ok(split(file, (0, len), at.saturating_add(STEP_BACK), budget)?.1)
}

/// The byte within `range` before which every line of `file` is no newer than `at`.
pub fn begin_at(file: &File, range: (u64, u64), at: i64, budget: &Budget) -> io::Result<u64> {
    Ok(split(file, range, at.saturating_sub(STEP_BACK), budget)?.0)
}

/// The first newline of `file` from byte `from` on, before `to`.
fn newline(file: &File, from: u64, to: u64, budget: &Budget) -> io::Result<Option<u64>> {
    let (mut at, mut chunk) = (from, vec![0; 1 << 16]);
    while at < to {
        let most = chunk.len().min(usize::try_from(to - at).unwrap_or(usize::MAX));
        let n = file.read_at(&mut chunk[..most], at)?;
        if n == 0 {
            break;
        }
        budget.read(n as u64);
        if let Some(i) = chunk[..n].iter().position(|b| *b == b'\n') {
            return Ok(Some(at + i as u64));
        }
        at += n as u64;
    }
    Ok(None)
}

/// The whole line that begins at `at`, if one does: counted in `budget`, read past its end too, as one line is little.
pub fn one_at(file: &File, at: u64, budget: &Budget) -> Option<Vec<u8>> {
    if at > 0 {
        let mut before = [0u8];
        file.read_exact_at(&mut before, at - 1).ok()?;
        if before != *b"\n" {
            return None;
        }
    }
    let most = LINE_MOST as u64 + (1 << 18);
    let own = Budget::new(most, Duration::from_secs(5));
    let line = Lines::few(file, at, None).ok()?.next(&own).ok()?.and_then(|l| l.bytes.map(<[u8]>::to_vec));
    budget.read(most - own.left.get());
    line
}
