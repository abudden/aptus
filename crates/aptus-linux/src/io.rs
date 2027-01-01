//! Everything that touches a disk or the network, on background threads.
//!
//! Each drive has its own thread.  A dead server can block its own thread for
//! as long as it likes, but never another drive or the window.

use aptus_core::file_list::Entry;
use aptus_core::linux_places::{self, DriveKind, Mount, UserFolder};
use aptus_core::listings::Failure;
use aptus_core::location::Location;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::address::{self, Found};
use crate::app::{send, Event};
use crate::files::{path_of, text_of, timing, user_folder};
use crate::programs;

/// Something to be done in the background.
pub enum Job {
    Read(Location),
    /// Find the closest folder above this one that can be opened.
    FindNearest(Location),
    /// Find out what the text in the address box is.
    Look {
        typed: String,
        folder: Location,
        place: Option<Location>,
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
    /// Read the settings and find the installed programs, unless nothing has
    /// changed.
    FindPrograms {
        path: PathBuf,
        known: Option<programs::Times>,
    },
}

/// The outcome of a [`Job`], sent to the main thread.
pub enum Reply {
    Read {
        location: Location,
        result: Result<Vec<Entry>, Failure>,
        taken: Duration,
    },
    /// The drives, and the user's own folders such as Documents.
    Drives {
        drives: Vec<Drive>,
        folders: Vec<UserFolder>,
        taken: Duration,
    },
    Nearest {
        wanted: Location,
        found: Location,
    },
    Looked {
        typed: String,
        found: Found,
    },
    Completing {
        typed: String,
        entries: Vec<Entry>,
    },
    Saved(io::Result<()>),
    Programs(Box<programs::News>),
}

/// Something shown in Computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    pub path: String,
    /// `None` for the system itself, whose name needs translating.
    pub name: Option<String>,
    pub kind: DriveKind,
}

/// What is mounted at present, shared by every thread.
pub type Mounts = Arc<Mutex<Arc<Vec<Mount>>>>;

/// The background threads, started as each is first needed.
pub struct Io {
    threads: HashMap<String, Sender<Job>>,
    mounts: Mounts,
    /// The text that `mounts` came from, to notice changes.
    mount_text: Vec<u8>,
}

impl Io {
    pub fn new() -> Io {
        let mut io =
            Io { threads: HashMap::new(), mounts: Mounts::default(), mount_text: Vec::new() };
        io.check_mounts();
        io
    }

    /// Looks at what is mounted, and returns whether that has changed.
    ///
    /// Linux answers from memory, without asking any drive, so unlike other
    /// reading this is safe on the main thread.
    pub fn check_mounts(&mut self) -> bool {
        let text = std::fs::read("/proc/self/mountinfo").unwrap_or_default();
        if text == self.mount_text {
            return false;
        }
        let mounts = Arc::new(linux_places::mounts(&text));
        *self.mounts.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = mounts;
        self.mount_text = text;
        true
    }

    pub fn mounts(&self) -> Arc<Vec<Mount>> {
        current(&self.mounts)
    }

    /// The drive that something is on, to keep slow ones apart.
    pub fn root_of(&self, location: &Location) -> String {
        let path = location.as_path();
        let mounts = self.mounts();
        let mount = path.and_then(|path| linux_places::mount_of(path, &mounts));
        mount.map(|mount| mount.path.clone()).unwrap_or_default()
    }

    /// Whether a folder is on a drive that does not report changes, and that
    /// could take for ever to answer.
    pub fn is_remote(&self, location: &Location) -> bool {
        let mounts = self.mounts();
        let mount = location.as_path().and_then(|path| linux_places::mount_of(path, &mounts));
        mount.is_some_and(Mount::is_remote)
    }

    pub fn start(&mut self, job: Job) {
        let thread = match &job {
            Job::Read(location) | Job::FindNearest(location) => self.root_of(location),
            // Typing must work even while a drive is busy with other things.
            Job::Look { folder, place, .. } => {
                format!("address {}", self.root_of(place.as_ref().unwrap_or(folder)))
            }
            Job::Complete { folder, .. } => format!("address {}", self.root_of(folder)),
            Job::Save { .. } => "save".to_string(),
            Job::FindPrograms { .. } => "programs".to_string(),
        };
        let mounts = self.mounts.clone();
        let sender = self.threads.entry(thread).or_insert_with(|| {
            let (sender, jobs) = channel::<Job>();
            std::thread::spawn(move || {
                for job in jobs {
                    if let Some(reply) = perform(job, &current(&mounts)) {
                        send(Event::Reply(reply));
                    }
                }
            });
            sender
        });
        let _ = sender.send(job);
    }
}

fn current(mounts: &Mounts) -> Arc<Vec<Mount>> {
    mounts.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

fn perform(job: Job, mounts: &[Mount]) -> Option<Reply> {
    match job {
        Job::Read(Location::ThisPc) => {
            let started = Instant::now();
            let (drives, folders) = (drives(mounts), user_folders());
            Some(Reply::Drives { drives, folders, taken: started.elapsed() })
        }
        Job::Read(location) => {
            let started = Instant::now();
            let result = read_folder(&location, mounts);
            Some(Reply::Read { location, result, taken: started.elapsed() })
        }
        Job::FindNearest(wanted) => {
            let can_open = |place: &Location| {
                place.as_path().is_none_or(|path| std::fs::read_dir(path_of(path)).is_ok())
            };
            let found = wanted.ancestors().into_iter().find(can_open)?;
            Some(Reply::Nearest { wanted, found })
        }
        Job::Look { typed, folder, .. } => {
            let found = address::look(&typed, &folder);
            Some(Reply::Looked { typed, found })
        }
        Job::Complete { typed, folder } => {
            let entries = read_folder(&folder, mounts).unwrap_or_default();
            Some(Reply::Completing { typed, entries })
        }
        Job::FindPrograms { path, known } => {
            let started = Instant::now();
            let news = programs::read(&path, known.as_ref())?;
            timing("Found the installed programs", started.elapsed());
            Some(Reply::Programs(Box::new(news)))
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

fn drives(mounts: &[Mount]) -> Vec<Drive> {
    let mut drives: Vec<Drive> = Vec::new();
    for mount in mounts {
        if let Some(kind) = mount.kind() {
            let name = Location::path(&mount.path).name().map(str::to_string);
            let name = name.filter(|_| kind != DriveKind::System);
            drives.push(Drive { path: mount.path.clone(), name, kind });
        } else if mount.system == "fuse.gvfsd-fuse" {
            // The desktop keeps every server that its own file manager has
            // connected to in one folder, such as `smb-share:server=x,share=y`.
            let Ok(shares) = std::fs::read_dir(path_of(&mount.path)) else {
                continue;
            };
            drives.extend(shares.flatten().map(|share| {
                let path = text_of(&share.path());
                let name = Location::path(&path).name().unwrap_or_default().to_string();
                Drive { path, name: Some(name), kind: DriveKind::Network }
            }));
        }
    }
    drives.sort_by_key(|drive| (drive.kind != DriveKind::System, drive.path.to_lowercase()));
    drives
}

fn user_folders() -> Vec<UserFolder> {
    let file = user_folder("XDG_CONFIG_HOME", ".config").join("user-dirs.dirs");
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let home = crate::files::home();
    let mut folders = linux_places::user_folders(&text, home.text());
    folders.retain(|folder| path_of(&folder.path).is_dir());
    folders
}

/// Reads a folder.
pub fn read_folder(location: &Location, mounts: &[Mount]) -> Result<Vec<Entry>, Failure> {
    // The drives are listed in another way.
    let path = location.as_path().ok_or(Failure::Missing)?;
    read_path(path, mounts).map_err(|error| classify(path, &error, mounts))
}

fn read_path(path: &str, mounts: &[Mount]) -> io::Result<Vec<Entry>> {
    let folder = path_of(path);
    let mut entries = Vec::new();
    for item in std::fs::read_dir(&folder)? {
        let item = item?;
        let full = item.path();
        // Asking about a server that has gone away would never end, so take it
        // to be a folder, which it nearly always is.
        let is_distant = |path: &Path| {
            let text = text_of(path);
            linux_places::mount_of(&text, mounts)
                .is_some_and(|mount| mount.is_remote() && (!is_within(path, &folder, mount)))
        };
        let is_link = item.file_type()?.is_symlink();
        let target = if is_link { std::fs::read_link(&full).ok() } else { None };
        let target = target.map(|target| folder.join(target)).unwrap_or_else(|| full.clone());
        let details = if is_distant(&target) {
            None
        } else {
            // For a link, this describes what it leads to.  If that is missing,
            // describe the link itself, so that it can still be deleted.
            match std::fs::metadata(&full).or_else(|_| std::fs::symlink_metadata(&full)) {
                Ok(details) => Some(details),
                // It has been deleted since the folder was listed.
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => None,
            }
        };
        let is_folder = match &details {
            Some(details) => details.is_dir(),
            None => is_distant(&target),
        };
        let name = aptus_core::linux_path::from_bytes(std::os::unix::ffi::OsStrExt::as_bytes(
            item.file_name().as_os_str(),
        ));
        entries.push(Entry {
            hidden: name.starts_with('.'),
            name,
            is_folder,
            size: details.as_ref().filter(|_| !is_folder).map_or(0, |details| details.len()),
            modified: details.and_then(|details| details.modified().ok()),
        });
    }
    Ok(entries)
}

/// Whether something is on the same drive as the folder that lists it, which
/// has just answered.
fn is_within(path: &Path, folder: &Path, mount: &Mount) -> bool {
    let top = path_of(&mount.path);
    folder.starts_with(&top) && (path != top)
}

/// Works out whether a folder is gone or merely out of reach.
fn classify(path: &str, error: &io::Error, mounts: &[Mount]) -> Failure {
    match error.kind() {
        io::ErrorKind::PermissionDenied => Failure::Denied,
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
            if linux_places::is_on_missing_drive(path, mounts) {
                Failure::Unavailable
            } else {
                Failure::Missing
            }
        }
        _ => Failure::Unavailable,
    }
}
