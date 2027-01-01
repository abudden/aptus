//! Starting other programs.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use crate::app::{send, Event};
use crate::files::path_of;

/// A program to start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// The program, and then what it is given.
    pub arguments: Vec<String>,
    /// The folder to start it in, if that matters.
    pub folder: Option<String>,
}

/// Opens a file or folder in the program that normally opens it, as chosen by
/// the desktop.
pub fn usual(path: &str) -> Launch {
    Launch { arguments: vec!["xdg-open".to_string(), path.to_string()], folder: None }
}

/// Starts a program that carries on by itself.  This works in the background,
/// as the program or its folder could be on a slow drive.
pub fn start(launch: Launch) {
    std::thread::spawn(move || {
        let Some(program) = launch.arguments.first().cloned() else {
            return;
        };
        if let Err(error) = run(&launch) {
            send(Event::CannotStart { program, reason: error.to_string() });
        }
    });
}

fn run(launch: &Launch) -> io::Result<()> {
    let mut arguments = launch.arguments.iter().map(|argument| path_of(argument));
    let mut command = Command::new(arguments.next().unwrap_or_default());
    command.args(arguments);
    if let Some(folder) = &launch.folder {
        // Some programs believe this variable rather than the system.
        command.current_dir(path_of(folder)).env("PWD", path_of(folder));
    }
    // These say how Aptus itself was started, and are of no use to others.
    command.env_remove("XDG_ACTIVATION_TOKEN").env_remove("DESKTOP_STARTUP_ID");
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // In a group of its own, it is not stopped along with Aptus when that was
    // started from a terminal and the user presses Ctrl+C there.
    let mut child = command.process_group(0).spawn()?;
    // Linux keeps a record of each finished program until somebody asks.
    child.wait().map(drop)
}
