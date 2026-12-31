//! The log of timings, written next to the executable.
//!
//! This is a diagnostic file for developers, so its text is English only.

use std::cell::RefCell;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;

const FILE_NAME: &str = "aptus-timings.txt";

/// Appends lines to `aptus-timings.txt`.
pub struct TimingLog {
    path: PathBuf,
    /// `None` until first used, or if the file could not be opened.
    file: RefCell<Option<File>>,
}

impl TimingLog {
    pub fn new() -> TimingLog {
        TimingLog { path: crate::win::beside_executable(FILE_NAME), file: RefCell::new(None) }
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    /// Writes one line.  Failures are ignored, because an unwritable folder
    /// must not stop the prototype from working.
    pub fn write(&self, line: &str) {
        let mut file = self.file.borrow_mut();
        if file.is_none() {
            *file = File::options().create(true).append(true).open(&self.path).ok();
            if let Some(file) = file.as_mut() {
                let _ = write!(file, "\r\n--- Aptus {} ---\r\n", env!("CARGO_PKG_VERSION"));
            }
        }
        if let Some(file) = file.as_mut() {
            let _ = write!(file, "{line}\r\n");
        }
    }
}
