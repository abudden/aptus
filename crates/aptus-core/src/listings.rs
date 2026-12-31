//! The folders read so far, shared by every tab and directory tree.
//!
//! This decides when to read a folder and what a slow, failing or vanished
//! drive means, without touching a disk itself.  That keeps those decisions
//! testable: a test plays the part of the drive.

use crate::file_list::{natural_key, Entry};
use crate::location::Location;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Why a folder could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The drive works, but the folder is not there.
    Missing,
    /// The drive or server cannot be reached at present.
    Unavailable,
    Denied,
}

/// A folder inside another, for the directory tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subfolder {
    pub location: Location,
    pub hidden: bool,
}

#[derive(Default)]
struct Listing {
    entries: Option<Rc<Vec<Entry>>>,
    /// The folders inside, in order, for the directory tree.
    subfolders: Option<Vec<Subfolder>>,
    failure: Option<Failure>,
    is_reading: bool,
    /// Something changed while it was being read, so read it again after.
    is_stale: bool,
}

/// What a completed read changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Received {
    /// Whether anything on screen could be different.
    pub is_changed: bool,
    /// Whether to start another read straight away.
    pub read_again: bool,
}

/// The cache of listings.
#[derive(Default)]
pub struct Listings {
    listings: HashMap<Location, Listing>,
}

impl Listings {
    /// Notes that a folder's contents are wanted afresh.  Returns whether the
    /// caller should start reading: if a read is already under way, another
    /// follows it instead, so a slow drive never collects a queue of them.
    pub fn request(&mut self, location: &Location) -> bool {
        let listing = self.listings.entry(location.clone()).or_default();
        if listing.is_reading {
            listing.is_stale = true;
            return false;
        }
        listing.is_reading = true;
        true
    }

    /// Whether a folder has never been read, and is not being read either.
    pub fn is_unknown(&self, location: &Location) -> bool {
        self.listings.get(location).is_none_or(|listing| {
            (!listing.is_reading) && listing.entries.is_none() && listing.failure.is_none()
        })
    }

    /// Records the result of a read.
    pub fn receive(
        &mut self,
        location: &Location,
        result: Result<Vec<Entry>, Failure>,
    ) -> Received {
        let Some(listing) = self.listings.get_mut(location) else {
            // Nobody wants it any longer.
            return Received { is_changed: false, read_again: false };
        };
        listing.is_reading = false;
        let read_again = std::mem::take(&mut listing.is_stale);
        let is_changed = match result {
            Ok(entries) => {
                let is_same = listing.entries.as_deref() == Some(&entries);
                // Keep the old copy if nothing changed, so that lists showing
                // it can tell at a glance that there is nothing to do.
                if !is_same {
                    listing.subfolders = Some(subfolders(location, &entries));
                    listing.entries = Some(Rc::new(entries));
                }
                let had_failed = listing.failure.take().is_some();
                had_failed || (!is_same)
            }
            Err(failure) => {
                listing.entries = None;
                listing.subfolders = None;
                listing.failure.replace(failure) != Some(failure)
            }
        };
        Received { is_changed, read_again }
    }

    pub fn entries(&self, location: &Location) -> Option<Rc<Vec<Entry>>> {
        self.listings.get(location)?.entries.clone()
    }

    pub fn failure(&self, location: &Location) -> Option<Failure> {
        self.listings.get(location)?.failure
    }

    /// The folders inside a place, or `None` if it has not been read.
    pub fn subfolders(&self, location: &Location) -> Option<&[Subfolder]> {
        self.listings.get(location)?.subfolders.as_deref()
    }

    /// Sets the folders inside a place whose entries are not named after their
    /// locations, which is only true of This PC.
    pub fn set_subfolders(&mut self, location: &Location, folders: Vec<Location>) {
        if let Some(listing) = self.listings.get_mut(location) {
            let visible = |location| Subfolder { location, hidden: false };
            listing.subfolders = Some(folders.into_iter().map(visible).collect());
        }
    }

    /// Forgets everything except the given places and reads under way.
    pub fn retain(&mut self, wanted: &HashSet<Location>) {
        self.listings.retain(|location, listing| listing.is_reading || wanted.contains(location));
    }
}

/// Picks out the folders, in the order shown in the tree.
fn subfolders(location: &Location, entries: &[Entry]) -> Vec<Subfolder> {
    let mut folders: Vec<&Entry> = entries.iter().filter(|entry| entry.is_folder).collect();
    folders.sort_by_cached_key(|entry| natural_key(&entry.name));
    let describe =
        |entry: &Entry| Subfolder { location: location.child(&entry.name), hidden: entry.hidden };
    folders.into_iter().map(describe).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str) -> Location {
        Location::path(path)
    }

    fn entry(name: &str, is_folder: bool) -> Entry {
        Entry { name: name.to_string(), is_folder, ..Entry::default() }
    }

    #[test]
    fn a_slow_drive_never_collects_a_queue() {
        let mut listings = Listings::default();
        let folder = at(r"H:\a");
        assert!(listings.is_unknown(&folder));
        assert!(listings.request(&folder));
        assert!(!listings.is_unknown(&folder));
        // Three more requests while it is slow lead to only one more read.
        for _ in 0..3 {
            assert!(!listings.request(&folder));
        }
        let received = listings.receive(&folder, Ok(vec![entry("x", false)]));
        assert_eq!(received, Received { is_changed: true, read_again: true });
        assert!(listings.request(&folder));
        let received = listings.receive(&folder, Ok(vec![entry("x", false)]));
        assert_eq!(received, Received { is_changed: false, read_again: false });
    }

    #[test]
    fn a_drive_that_vanishes_and_returns() {
        let mut listings = Listings::default();
        let folder = at(r"H:\a");
        listings.request(&folder);
        listings.receive(&folder, Ok(vec![entry("x", false)]));
        listings.request(&folder);
        assert!(listings.receive(&folder, Err(Failure::Unavailable)).is_changed);
        assert_eq!(listings.failure(&folder), Some(Failure::Unavailable));
        assert!(listings.entries(&folder).is_none());
        // Still away: nothing on screen needs to change.
        listings.request(&folder);
        assert!(!listings.receive(&folder, Err(Failure::Unavailable)).is_changed);
        listings.request(&folder);
        assert!(listings.receive(&folder, Ok(vec![entry("x", false)])).is_changed);
        assert_eq!(listings.failure(&folder), None);
    }

    #[test]
    fn subfolders_are_in_order_without_files() {
        let mut listings = Listings::default();
        let mut hidden = entry("hidden", true);
        hidden.hidden = true;
        let entries = vec![entry("b10", true), entry("b9", true), entry("file", false), hidden];
        listings.request(&at(r"C:\"));
        listings.receive(&at(r"C:\"), Ok(entries));
        let folder = |path: &str, hidden: bool| Subfolder { location: at(path), hidden };
        assert_eq!(
            listings.subfolders(&at(r"C:\")).unwrap(),
            [folder(r"C:\b9", false), folder(r"C:\b10", false), folder(r"C:\hidden", true)]
        );
    }

    #[test]
    fn forgotten_folders_are_dropped_unless_being_read() {
        let mut listings = Listings::default();
        for path in [r"C:\a", r"C:\b", r"C:\c"] {
            listings.request(&at(path));
        }
        listings.receive(&at(r"C:\a"), Ok(vec![]));
        listings.receive(&at(r"C:\b"), Ok(vec![]));
        listings.retain(&HashSet::from([at(r"C:\b")]));
        assert!(listings.is_unknown(&at(r"C:\a")));
        assert!(listings.entries(&at(r"C:\b")).is_some());
        assert!(!listings.is_unknown(&at(r"C:\c")));
    }
}
