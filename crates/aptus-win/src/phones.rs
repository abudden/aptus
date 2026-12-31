//! Looking at phones, from the main program's side.
//!
//! The software that talks to a phone can be slow, or stop altogether, so it
//! runs in a process of its own.  Everything here waits for that process, and
//! so must be called on a background thread.

use aptus_core::file_list::Entry;
use aptus_core::helper_protocol::{Event, Request};
use aptus_core::listings::Failure;
use aptus_core::location::Location;
use aptus_core::phone;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

use crate::log;
use crate::shell::{Drive, DriveKind};

/// Large folders on a phone can take many seconds to read.  After this long,
/// assume that it has stopped responding.
const PATIENCE: Duration = Duration::from_secs(60);

/// The process, and the answers it sends.
struct Reader {
    child: Child,
    requests: ChildStdin,
    events: Receiver<Event>,
}

impl Reader {
    fn start() -> std::io::Result<Reader> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg(crate::PHONE_OPTION)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()?;
        let (Some(requests), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(std::io::Error::other("the process has no pipes"));
        };
        // Reading from a pipe cannot be given a time limit, but waiting for
        // another thread can.
        let (sender, events) = channel();
        std::thread::spawn(move || {
            let lines = BufReader::new(output).lines().map_while(Result::ok);
            for event in lines.filter_map(|line| Event::decode(&line)) {
                if sender.send(event).is_err() {
                    break;
                }
            }
        });
        Ok(Reader { child, requests, events })
    }

    fn ask(&mut self, request: &Request) -> Option<Event> {
        let line = request.encode()?;
        writeln!(self.requests, "{line}").and_then(|()| self.requests.flush()).ok()?;
        self.events.recv_timeout(PATIENCE).ok()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

static READER: Mutex<Option<Reader>> = Mutex::new(None);
/// The names of the phones that were connected when last checked.
static CONNECTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere does not make these values any less useful.
    value.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Asks the process something, starting it if necessary.
fn ask(request: &Request) -> Option<Event> {
    let mut reader = lock(&READER);
    if reader.is_none() {
        match Reader::start() {
            Ok(started) => *reader = Some(started),
            Err(error) => log::write(&format!("Could not start looking at phones: {error}")),
        }
    }
    let answer = reader.as_mut()?.ask(request);
    if answer.is_none() {
        log::write("The process that looks at phones stopped responding");
        *reader = None;
    }
    answer
}

/// Looks for phones, and returns whether they have changed.
pub fn find() -> bool {
    let Some(Event::Phones { names }) = ask(&Request::FindPhones) else {
        return false;
    };
    let mut connected = lock(&CONNECTED);
    if names.is_empty() {
        // Few people have a phone connected, so do not keep a process for it.
        *lock(&READER) = None;
    }
    let is_changed = *connected != names;
    *connected = names;
    is_changed
}

/// The phones that were connected when last checked, to be listed with drives.
/// This does not wait.
pub fn connected() -> Vec<Drive> {
    let drive = |name: &String| Drive {
        location: Location::from_text(&format!("{}{name}", phone::PREFIX)),
        letter: ' ',
        kind: DriveKind::Phone,
        label: Some(name.clone()),
    };
    lock(&CONNECTED).iter().map(drive).collect()
}

/// Reads a folder on a phone.
pub fn read_folder(location: &Location) -> Result<Vec<Entry>, Failure> {
    match ask(&Request::ReadPhone { place: location.text().to_string() }) {
        Some(Event::PhoneFolder { entries }) => Ok(entries),
        Some(Event::PhoneFailed { is_missing: true }) => Err(Failure::Missing),
        _ => Err(Failure::Unavailable),
    }
}
