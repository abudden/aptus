//! Noticing changes made by other programs.
//!
//! Linux reports changes to each folder that is being watched.  This works for
//! the drives in this computer.  Others are checked regularly instead.

use aptus_core::location::Location;
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use std::collections::{HashMap, HashSet};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::app::{send, Event};
use crate::files::{log, path_of};

/// The folders being watched, by the number that Linux gives each.
type Watched = Arc<Mutex<HashMap<i32, Location>>>;

pub struct Watcher {
    /// The folders that should be watched.  Setting this up touches the disk,
    /// so it is done by another thread.
    interest: Option<Sender<HashSet<Location>>>,
    watched: Watched,
}

/// Changes in a folder.
pub struct Changed {
    /// `None` if Linux could not keep up, so that anything may have changed.
    pub folder: Option<Location>,
    /// Whether only the contents of files have changed.  This happens all the
    /// time while a file is being written, so it is less urgent.
    pub is_contents: bool,
}

impl Watcher {
    pub fn new() -> Watcher {
        let watched = Watched::default();
        let interest = match inotify::init(CreateFlags::CLOEXEC) {
            Ok(source) => Some(start(Arc::new(source), watched.clone())),
            Err(error) => {
                // Everything is then checked regularly.
                log(&format!("Cannot watch for changes: {error}"));
                None
            }
        };
        Watcher { interest, watched }
    }

    pub fn set_interest(&self, folders: HashSet<Location>) {
        if let Some(interest) = &self.interest {
            let _ = interest.send(folders);
        }
    }

    pub fn is_watched(&self, folder: &Location) -> bool {
        lock(&self.watched).values().any(|watched| watched == folder)
    }
}

fn lock(watched: &Watched) -> MutexGuard<'_, HashMap<i32, Location>> {
    watched.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn start(source: Arc<OwnedFd>, watched: Watched) -> Sender<HashSet<Location>> {
    let (sender, interests) = channel::<HashSet<Location>>();
    {
        let (source, watched) = (source.clone(), watched.clone());
        std::thread::spawn(move || {
            for folders in interests {
                follow(&source, &watched, &folders);
            }
        });
    }
    std::thread::spawn(move || listen(&source, &watched));
    sender
}

/// Starts watching new folders, and stops watching those no longer wanted.
fn follow(source: &OwnedFd, watched: &Watched, folders: &HashSet<Location>) {
    let unwanted: Vec<i32> = lock(watched)
        .iter()
        .filter(|(_, folder)| !folders.contains(folder))
        .map(|(number, _)| *number)
        .collect();
    for number in unwanted {
        lock(watched).remove(&number);
        let _ = inotify::remove_watch(source, number);
    }
    let known: HashSet<Location> = lock(watched).values().cloned().collect();
    for folder in folders.iter().filter(|folder| !known.contains(folder)) {
        let Some(path) = folder.as_path() else {
            continue;
        };
        let changes = WatchFlags::CREATE
            | WatchFlags::DELETE
            | WatchFlags::MOVE
            | WatchFlags::ATTRIB
            | WatchFlags::MODIFY
            | WatchFlags::CLOSE_WRITE
            | WatchFlags::DELETE_SELF
            | WatchFlags::MOVE_SELF
            | WatchFlags::ONLYDIR;
        // A folder that cannot be watched, for example because there are too
        // many, is checked regularly instead.
        if let Ok(number) = inotify::add_watch(source, path_of(path), changes) {
            let previous = lock(watched).insert(number, folder.clone());
            // Changes between reading the folder and now would be missed.  Two
            // paths to one folder share a number, so one of them stays
            // unwatched, and this must not go back and forth between them.
            if previous.is_none() {
                send(Event::Changed(Changed { folder: Some(folder.clone()), is_contents: false }));
            }
        }
    }
}

fn listen(source: &OwnedFd, watched: &Watched) {
    let mut buffer = [MaybeUninit::<u8>::uninit(); 16 * 1024];
    let mut events = inotify::Reader::new(source, &mut buffer);
    loop {
        let event = match events.next() {
            Ok(event) => event,
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => {
                log(&format!("No longer watching for changes: {error}"));
                lock(watched).clear();
                return;
            }
        };
        let what = event.events();
        if what.contains(ReadFlags::QUEUE_OVERFLOW) {
            send(Event::Changed(Changed { folder: None, is_contents: false }));
            continue;
        }
        let number = event.wd();
        let folder = lock(watched).get(&number).cloned();
        if what.intersects(ReadFlags::IGNORED | ReadFlags::MOVE_SELF) {
            // The folder has gone, or is now somewhere else.  Another may take
            // its place, and will then be watched afresh.
            lock(watched).remove(&number);
            if what.contains(ReadFlags::MOVE_SELF) {
                let _ = inotify::remove_watch(source, number);
            }
        }
        if let Some(folder) = folder {
            let is_contents = what == ReadFlags::MODIFY;
            send(Event::Changed(Changed { folder: Some(folder), is_contents }));
        }
    }
}
