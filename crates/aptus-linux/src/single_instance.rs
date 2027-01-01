//! Keeps to one window: a second copy passes its folders to the first.

use aptus_core::location::Location;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

use crate::app::{send, Event};
use crate::files::{log, user_folder};

/// Where the first copy listens.  Only this user can reach the folder.
fn socket() -> Option<PathBuf> {
    let folder = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let folder = folder.filter(|folder| folder.is_dir()).or_else(|| {
        let folder = user_folder("XDG_CACHE_HOME", ".cache");
        std::fs::create_dir_all(&folder).ok()?;
        Some(folder)
    })?;
    Some(folder.join("aptus-explorer.socket"))
}

/// Returns whether this is the only copy.  If not, the other has taken over
/// `folders`.
pub fn claim(folders: &[Location]) -> bool {
    let Some(path) = socket() else {
        // A second window is better than none.
        return true;
    };
    if let Ok(other) = UnixStream::connect(&path) {
        // If the other copy has hung, open a window here after all.
        return hand_over(other, folders).is_err();
    }
    // Nobody is listening, so a file there was left by a crash.
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(listener) => {
            std::thread::spawn(move || listen(&listener));
        }
        Err(error) => log(&format!("Cannot listen for other copies: {error}")),
    }
    true
}

/// Each message is a line with the token that lets a window come forward, which
/// may be empty, and then the folders.  A zero ends each part, as a name may
/// contain a new line.
fn hand_over(mut other: UnixStream, folders: &[Location]) -> std::io::Result<()> {
    other.set_read_timeout(Some(Duration::from_secs(5)))?;
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    let mut message = format!("{token}\0");
    for folder in folders {
        message.push_str(folder.text());
        message.push('\0');
    }
    other.write_all(message.as_bytes())?;
    other.shutdown(std::net::Shutdown::Write)?;
    let mut answer = [0];
    other.read_exact(&mut answer)
}

fn listen(listener: &UnixListener) {
    /// More than any real list of folders.
    const LONGEST: u64 = 1024 * 1024;
    for connection in listener.incoming().flatten() {
        let mut text = String::new();
        let _ = connection.set_read_timeout(Some(Duration::from_secs(5)));
        if (&connection).take(LONGEST).read_to_string(&mut text).is_err() {
            continue;
        }
        let mut parts = text.split_terminator('\0').map(str::to_string);
        let token = parts.next().unwrap_or_default();
        // The main thread answers, which shows that it has not hung.
        send(Event::SecondCopy { token, folders: parts.collect(), connection });
    }
}
