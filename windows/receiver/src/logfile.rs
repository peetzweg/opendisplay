//! The release build's log file: the previous run's log is kept beside it, and one run writes at
//! most [`LIMIT`] bytes, so a sender that keeps provoking warnings cannot fill the disk.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

/// Bytes one run may log.
pub const LIMIT: u64 = 16 << 20;
const FULL: &[u8] = b"log limit reached: nothing more is logged until od-receiver restarts\n";

/// Starts `path` afresh, keeping the last run's log beside it as `<stem>.old.log`
/// (`od-receiver.old.log`).
pub fn open(path: &Path) -> io::Result<Capped<File>> {
    let _ = fs::rename(path, path.with_extension("old.log"));
    Ok(Capped::new(File::create(path)?, LIMIT))
}

/// Writes through to `inner` until `left` bytes are used, then notes that once and drops the rest.
pub struct Capped<W> {
    inner: W,
    left: u64,
}

impl<W: Write> Capped<W> {
    pub fn new(inner: W, limit: u64) -> Self {
        Self { inner, left: limit }
    }
}

impl<W: Write> Write for Capped<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.left == 0 {
            return Ok(buf.len());
        }
        if buf.len() as u64 >= self.left {
            self.left = 0;
            self.inner.write_all(FULL)?;
            return Ok(buf.len());
        }
        self.left -= buf.len() as u64;
        self.inner.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_at_the_limit_and_says_so_once() {
        let mut out = Capped::new(Vec::new(), 100);
        for _ in 0..1000 {
            writeln!(out, "warning: unknown control type").unwrap();
        }
        let text = String::from_utf8(out.inner).unwrap();
        assert!(text.len() <= 100 + FULL.len(), "{}", text.len());
        assert!(text.starts_with("warning"));
        assert_eq!(text.matches("log limit reached").count(), 1);
    }

    #[test]
    fn keeps_the_last_run() {
        let dir = std::env::temp_dir().join(format!("od-logfile-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("od-receiver.log");
        writeln!(open(&path).unwrap(), "first run").unwrap();
        writeln!(open(&path).unwrap(), "second run").unwrap();
        let old = fs::read_to_string(dir.join("od-receiver.old.log")).unwrap();
        assert_eq!(old, "first run\n");
        assert_eq!(fs::read_to_string(&path).unwrap(), "second run\n");
        fs::remove_dir_all(dir).unwrap();
    }
}
