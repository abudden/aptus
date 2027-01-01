//! Finding out what was typed in the address box.

use aptus_core::address;
use aptus_core::linux_path;
use aptus_core::location::Location;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::files::{home, path_of};

/// What some typed text turned out to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Folder(Location),
    /// A file to open in its own program.
    Document(Location),
    /// A command.
    Command,
    /// A full path at which there is nothing.
    Missing(Location),
}

/// Converts typed text to a location, relative to a folder, without touching
/// the disk.
pub fn resolve(typed: &str, folder: &Location) -> Option<Location> {
    if !linux_path::is_absolute(typed) && folder.as_path().is_none() {
        // There is nothing for the name to be relative to.
        return None;
    }
    let folder = folder.as_path().unwrap_or("/");
    linux_path::resolve(typed, folder, home().text()).map(Location::Path)
}

/// Decides what some text means.  This looks at the disk, so it must run on a
/// background thread.
pub fn look(typed: &str, folder: &Location) -> Found {
    if address::forced_command(typed).is_some() {
        return Found::Command;
    }
    let Some(place) = resolve(typed, folder) else {
        return Found::Command;
    };
    let path = path_of(place.text());
    match std::fs::metadata(&path) {
        Ok(details) if details.is_dir() => Found::Folder(place),
        Ok(_) if !is_program(&path) => Found::Document(place),
        Err(_) if linux_path::is_absolute(typed) => Found::Missing(place),
        _ => Found::Command,
    }
}

/// Whether a file is a program.
///
/// Every file on a Windows drive seems to be marked as one, so this also looks
/// at how the file starts.
pub fn is_program(path: &Path) -> bool {
    let is_marked = std::fs::metadata(path)
        .is_ok_and(|details| details.is_file() && ((details.permissions().mode() & 0o111) != 0));
    let mut start = [0; 4];
    let mut has_read =
        || std::fs::File::open(path).and_then(|mut file| file.read(&mut start)).is_ok();
    is_marked && has_read() && (start.starts_with(b"#!") || (start == *b"\x7fELF"))
}
