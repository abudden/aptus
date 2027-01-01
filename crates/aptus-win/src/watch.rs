//! Noticing changes made by other programs.
//!
//! One thread watches each local disk, from its top.  Watching individual
//! folders would be simpler, but an open handle on a folder stops other
//! programs renaming the folders above it.  Drives that can be unplugged, and
//! network drives, are not watched at all: they are checked regularly instead
//! (see `App::check_unwatched`).

use aptus_core::location::Location;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::*;

use crate::win::{pointer, wide, Mailbox};

/// The folders whose changes are of interest at the moment.
type Interest = Arc<Mutex<HashSet<Location>>>;

/// What a watching thread posts to the main window.
pub struct Changed {
    /// The folders that changed, or `None` if too much happened to say.
    pub folders: Option<Vec<Location>>,
}

pub struct Watcher {
    mailbox: Mailbox,
    message: u32,
    interest: Interest,
    /// Whether each disk's watch is still working.
    disks: RefCell<HashMap<String, Arc<AtomicBool>>>,
}

impl Watcher {
    pub fn new(mailbox: Mailbox, message: u32) -> Watcher {
        Watcher { mailbox, message, interest: Interest::default(), disks: RefCell::default() }
    }

    /// Sets which folders to report changes in.
    pub fn set_interest(&self, folders: HashSet<Location>) {
        for folder in &folders {
            self.watch_disk_of(folder);
        }
        *self.interest.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = folders;
    }

    /// Whether changes to a folder will be reported.
    pub fn is_watched(&self, folder: &Location) -> bool {
        let disks = self.disks.borrow();
        disks.get(&folder.root()).is_some_and(|is_working| is_working.load(Ordering::Relaxed))
    }

    fn watch_disk_of(&self, folder: &Location) {
        let Some(letter) = folder.drive_letter() else {
            return;
        };
        let mut disks = self.disks.borrow_mut();
        if disks.contains_key(&folder.root()) {
            return;
        }
        let is_working = Arc::new(AtomicBool::new(false));
        disks.insert(folder.root(), is_working.clone());
        let top = wide(&format!("{letter}:\\"));
        // SAFETY: the text is live and ends with a zero.
        const FIXED: u32 = 3;
        if unsafe { GetDriveTypeW(pointer(&top)) } != FIXED {
            return;
        }
        let (mailbox, message, interest) = (self.mailbox, self.message, self.interest.clone());
        std::thread::spawn(move || {
            // SAFETY: the handle is opened, used and closed only here.
            unsafe {
                if let Ok(disk) = open(&top) {
                    is_working.store(true, Ordering::Relaxed);
                    watch(disk, letter, &interest, &|changed| mailbox.post(message, changed));
                    let _ = CloseHandle(disk);
                }
            }
            is_working.store(false, Ordering::Relaxed);
        });
    }
}

unsafe fn open(top: &[u16]) -> windows::core::Result<HANDLE> {
    CreateFileW(
        pointer(top),
        FILE_LIST_DIRECTORY.0,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        None,
        OPEN_EXISTING,
        FILE_FLAG_BACKUP_SEMANTICS,
        None,
    )
}

/// Reports changes until something goes wrong.
unsafe fn watch(disk: HANDLE, letter: char, interest: &Interest, report: &dyn Fn(Changed)) {
    const WORDS: usize = 16 * 1024;
    // The structures in the buffer must be aligned to four bytes.
    let mut buffer = vec![0u32; WORDS];
    let kinds = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_ATTRIBUTES
        | FILE_NOTIFY_CHANGE_SIZE
        | FILE_NOTIFY_CHANGE_LAST_WRITE;
    loop {
        let mut length = 0u32;
        let size = (WORDS * 4) as u32;
        let target = buffer.as_mut_ptr() as *mut _;
        if ReadDirectoryChangesW(disk, target, size, true, kinds, Some(&mut length), None, None)
            .is_err()
        {
            return;
        }
        if length == 0 {
            // More happened than fits in the buffer, so details were lost.
            report(Changed { folders: None });
            continue;
        }
        let names = changed_names(&buffer, length as usize);
        let changed: HashSet<Location> = names
            .iter()
            .filter_map(|name| Location::Path(format!("{letter}:\\{name}")).parent())
            .collect();
        let interest = interest.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        let folders: Vec<Location> = changed.intersection(&interest).cloned().collect();
        if !folders.is_empty() {
            report(Changed { folders: Some(folders) });
        }
    }
}

/// Reads the names out of the list of changes that Windows supplies.
unsafe fn changed_names(buffer: &[u32], length: usize) -> Vec<String> {
    let start = buffer.as_ptr() as *const u8;
    let header = std::mem::offset_of!(FILE_NOTIFY_INFORMATION, FileName);
    let mut names = Vec::new();
    let mut offset = 0;
    while (offset + header) <= length {
        let item = start.add(offset) as *const FILE_NOTIFY_INFORMATION;
        let bytes = (*item).FileNameLength as usize;
        if (offset + header + bytes) > length {
            break;
        }
        let name = std::slice::from_raw_parts(
            std::ptr::addr_of!((*item).FileName) as *const u16,
            bytes / 2,
        );
        names.push(String::from_utf16_lossy(name));
        let next = (*item).NextEntryOffset as usize;
        if next == 0 {
            break;
        }
        offset += next;
    }
    names
}
