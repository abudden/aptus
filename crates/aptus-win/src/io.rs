//! Everything that touches a disk or the network, on background threads.
//!
//! Each drive or network share has its own thread.  A dead server can block
//! its own thread for a minute or more, but never another drive or the window.

use aptus_core::file_list::Entry;
use aptus_core::listings::Failure;
use aptus_core::location::Location;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Diagnostics::Debug::{
    SetThreadErrorMode, SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX,
};

use crate::address::Found;
use crate::external::{self, Handlers, SettingsNews};
use crate::overlays::{self, OverlayIcon};
use crate::phones;
use crate::shell::{self, Drive};
use crate::win::Mailbox;

/// Something to be done in the background.
pub enum Job {
    Read(Location),
    /// Find the closest folder above this one that can be opened.
    FindNearest(Location),
    Icon(String),
    /// Look for phones that have been connected or removed.
    FindPhones,
    /// Read `aptus.toml` and look for the programs used by menus, unless the
    /// file has not changed since the time given.
    ReadSettings {
        path: PathBuf,
        known: Option<Option<SystemTime>>,
    },
    /// Find what can open a type of file, given its extension with the dot.
    FindHandlers(String),
    /// Find out what the text in the address box is.
    Look {
        typed: String,
        folder: Location,
        /// The drive or share that may have to be waited for.
        root: String,
    },
    /// Load the pictures that go over icons.
    OverlayIcons {
        files: Vec<(String, i32)>,
        dpi: u32,
    },
    /// Read a folder to complete a name in the address box.
    Complete {
        typed: String,
        folder: Location,
    },
    Save {
        path: PathBuf,
        text: String,
    },
}

/// The outcome of a [`Job`], posted to the main window.
pub enum Reply {
    Read {
        location: Location,
        result: Result<Vec<Entry>, Failure>,
        taken: Duration,
    },
    /// The drives, and the user's own folders such as Documents.
    Drives {
        drives: Vec<Drive>,
        places: Vec<Location>,
        taken: Duration,
    },
    Nearest {
        wanted: Location,
        found: Location,
    },
    Icon {
        path: String,
        icon: i32,
    },
    /// Different phones are connected, so This PC must be read again.
    PhonesChanged,
    Settings(SettingsNews),
    Handlers {
        extension: String,
        handlers: Handlers,
    },
    Looked {
        typed: String,
        found: Found,
    },
    OverlayIcons(Vec<Option<OverlayIcon>>),
    Completing {
        typed: String,
        entries: Vec<Entry>,
    },
    Saved(io::Result<()>),
}

/// The background threads, started as each is first needed.
pub struct Io {
    mailbox: Mailbox,
    message: u32,
    threads: RefCell<HashMap<String, Sender<Job>>>,
}

impl Io {
    /// Replies are posted to `mailbox` as `message`.
    pub fn new(mailbox: Mailbox, message: u32) -> Io {
        Io { mailbox, message, threads: RefCell::default() }
    }

    pub fn start(&self, job: Job) {
        // Icons and saving are kept apart so that they never delay a folder.
        let thread = match &job {
            Job::Read(location) | Job::FindNearest(location) => location.root(),
            // Typing must work even while a drive is busy with other things.
            Job::Look { root, .. } => format!("address {root}"),
            Job::Complete { folder, .. } => format!("address {}", folder.root()),
            Job::Icon(path) => format!("icons {}", Location::path(path).root()),
            Job::FindPhones => "phones".to_string(),
            Job::OverlayIcons { .. } => "overlays".to_string(),
            Job::ReadSettings { .. } => "programs".to_string(),
            Job::FindHandlers(_) => "handlers".to_string(),
            Job::Save { .. } => "save".to_string(),
        };
        let mut threads = self.threads.borrow_mut();
        let sender = threads.entry(thread).or_insert_with(|| {
            let (sender, jobs) = channel::<Job>();
            let (mailbox, message) = (self.mailbox, self.message);
            std::thread::spawn(move || {
                // SAFETY: these calls have no memory safety requirements.
                unsafe {
                    // Reading icons requires COM.
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                    // Report an empty card reader as an error, not in a box.
                    let quiet = SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX;
                    let _ = SetThreadErrorMode(quiet, None);
                }
                for job in jobs {
                    if let Some(reply) = perform(job) {
                        mailbox.post(message, reply);
                    }
                }
            });
            sender
        });
        let _ = sender.send(job);
    }
}

fn perform(job: Job) -> Option<Reply> {
    match job {
        Job::Read(Location::ThisPc) => {
            let started = Instant::now();
            let drives = [shell::drives(), phones::connected()].concat();
            let places = shell::known_places();
            Some(Reply::Drives { drives, places, taken: started.elapsed() })
        }
        Job::Read(location) => {
            let started = Instant::now();
            let result = read_folder(&location);
            Some(Reply::Read { location, result, taken: started.elapsed() })
        }
        Job::FindNearest(wanted) => {
            let can_open = |place: &Location| match place {
                Location::ThisPc => true,
                Location::Path(path) => std::fs::read_dir(path).is_ok(),
                Location::Phone(_) => phones::read_folder(place).is_ok(),
            };
            let found = wanted.ancestors().into_iter().find(can_open)?;
            Some(Reply::Nearest { wanted, found })
        }
        Job::FindPhones => phones::find().then_some(Reply::PhonesChanged),
        Job::Icon(path) => shell::own_icon(&path).map(|icon| Reply::Icon { path, icon }),
        Job::ReadSettings { path, known } => {
            external::read_settings(&path, known).map(Reply::Settings)
        }
        Job::FindHandlers(extension) => {
            let handlers = external::handlers_for(&extension);
            Some(Reply::Handlers { extension, handlers })
        }
        Job::Look { typed, folder, .. } => {
            let found = crate::address::look(&typed, &folder);
            Some(Reply::Looked { typed, found })
        }
        Job::OverlayIcons { files, dpi } => {
            const LARGE: u32 = 48;
            let small = shell::TypeCache::icon_size() as u32;
            let icons = overlays::load_icons(&files, small, (LARGE * dpi) / 96);
            Some(Reply::OverlayIcons(icons))
        }
        Job::Complete { typed, folder } => {
            let entries = read_folder(&folder).unwrap_or_default();
            Some(Reply::Completing { typed, entries })
        }
        Job::Save { path, text } => save(&path, &text, false).map(Reply::Saved),
    }
}

/// Saves a file, unless the final version has already been saved.
///
/// The final save happens while Aptus is closing.  An earlier one may still be
/// waiting on another thread at that moment, and must not overwrite it.
pub fn save(path: &Path, text: &str, is_final: bool) -> Option<io::Result<()>> {
    static IS_FINISHED: Mutex<bool> = Mutex::new(false);
    // A panic elsewhere while saving is no reason to stop saving.
    let mut is_finished = IS_FINISHED.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if *is_finished {
        return None;
    }
    *is_finished = is_final;
    Some(aptus_core::store::save(path, text))
}

/// Reads a folder on a disk or a phone.
pub fn read_folder(location: &Location) -> Result<Vec<Entry>, Failure> {
    match location {
        Location::Phone(_) => phones::read_folder(location),
        Location::Path(path) => read_path(path).map_err(|error| classify(location, &error)),
        // The drives are listed in another way.
        Location::ThisPc => Err(Failure::Missing),
    }
}

fn read_path(path: &str) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in std::fs::read_dir(path)? {
        let item = item?;
        // On Windows this comes with the listing, so it costs no extra access.
        let details = item.metadata()?;
        let attributes = details.file_attributes();
        let has = |attribute: u32| (attributes & attribute) != 0;
        // Links to folders have this attribute too, although Rust does not
        // count them as folders.
        let is_folder = has(FILE_ATTRIBUTE_DIRECTORY.0);
        entries.push(Entry {
            name: item.file_name().to_string_lossy().into_owned(),
            is_folder,
            size: if is_folder { 0 } else { details.len() },
            modified: details.modified().ok(),
            hidden: has(FILE_ATTRIBUTE_HIDDEN.0) || has(FILE_ATTRIBUTE_SYSTEM.0),
        });
    }
    Ok(entries)
}

/// Works out whether a folder is gone or merely out of reach.
fn classify(location: &Location, error: &io::Error) -> Failure {
    match error.kind() {
        io::ErrorKind::PermissionDenied => Failure::Denied,
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
            // If the top of the drive is readable, the folder really is gone.
            let top = location
                .ancestors()
                .into_iter()
                .rev()
                .find_map(|place| place.as_path().map(str::to_string));
            match top {
                Some(top) if std::fs::read_dir(&top).is_ok() => Failure::Missing,
                _ => Failure::Unavailable,
            }
        }
        _ => Failure::Unavailable,
    }
}
