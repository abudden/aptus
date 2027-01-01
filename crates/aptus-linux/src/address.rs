//! Finding out what was typed in the address box.

use aptus_core::address;
use aptus_core::linux_path;
use aptus_core::linux_programs;
use aptus_core::location::Location;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::files::{home, path_of};
use crate::programs::Computer;

/// What some typed text turned out to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Folder(Location),
    /// A file to open in its own program.
    Document(Location),
    /// A command, exactly as it is to be run.
    Command(String),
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
    if let Some(command) = address::forced_command(typed) {
        return Found::Command(nearby_command(command, folder));
    }
    let command = || Found::Command(nearby_command(typed.trim(), folder));
    let Some(place) = resolve(typed, folder) else {
        return command();
    };
    let path = path_of(place.text());
    match std::fs::metadata(&path) {
        Ok(details) if details.is_dir() => Found::Folder(place),
        Ok(_) if !is_program(&path) => Found::Document(place),
        // All of the text is the path of a program, even if it has spaces.
        Ok(_) => Found::Command(linux_programs::quote(place.text())),
        // The start of it may be a program, and the rest what to tell it.
        Err(_) if linux_path::is_absolute(typed) => {
            let (program, rest) = address::split_command(typed);
            let program = resolve(program, folder).map(|place| path_of(place.text()));
            if (!rest.is_empty()) && program.is_some_and(|path| is_program(&path)) {
                command()
            } else {
                Found::Missing(place)
            }
        }
        Err(_) => command(),
    }
}

/// A shell only looks for programs in the usual places, but it is natural to
/// type the name of one in the folder that is being viewed.
fn nearby_command(command: &str, folder: &Location) -> String {
    let (program, rest) = address::split_command(command);
    let is_plain = (!program.is_empty()) && (!program.contains('/'));
    if is_plain && linux_programs::search(program, &Computer).is_none() {
        let nearby = folder.as_path().map(|_| folder.child(program));
        if let Some(nearby) = nearby.filter(|place| is_program(&path_of(place.text()))) {
            return format!("{} {rest}", linux_programs::quote(nearby.text()));
        }
    }
    command.to_string()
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
