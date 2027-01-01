//! Starting other programs.

use aptus_core::location::Location;
use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use crate::files::path_of;

/// Opens a file or folder in the program that normally opens it.
pub fn open(location: &Location) -> io::Result<()> {
    let path = path_of(location.as_path().unwrap_or("/"));
    start(Command::new("xdg-open").arg(path))
}

/// Starts a program that carries on by itself.
pub fn start(command: &mut Command) -> io::Result<()> {
    // In a group of its own, it is not stopped along with Aptus when that was
    // started from a terminal and the user presses Ctrl+C there.
    let quiet = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = quiet.process_group(0).spawn()?;
    // Linux keeps a record of each finished program until somebody asks.
    std::thread::spawn(move || child.wait());
    Ok(())
}
