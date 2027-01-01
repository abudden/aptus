//! Folders that the user wants close at hand: those in the Favourites menu,
//! and those pinned at the top of the directory tree.

use crate::location::Location;
use serde::{Deserialize, Serialize};

/// Both lists, in the order in which the folders were added.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmarks {
    pub favourites: Vec<Location>,
    pub pinned: Vec<Location>,
}

impl Bookmarks {
    /// Follows a folder that has been renamed.
    pub fn relocate(&mut self, from: &Location, to: &Location) {
        for place in self.favourites.iter_mut().chain(&mut self.pinned) {
            if let Some(new) = place.relocated(from, to) {
                *place = new;
            }
        }
    }
}

/// Adds a folder to a list, or removes it if it is already there.
pub fn toggle(list: &mut Vec<Location>, location: Location) {
    match list.iter().position(|place| *place == location) {
        Some(position) => {
            list.remove(position);
        }
        None => list.push(location),
    }
}

/// Gives each folder a name for a menu.  Folders that share a short name also
/// show where they are.
pub fn menu_names(places: &[(String, String)]) -> Vec<String> {
    let is_shared = |name: &str| {
        places.iter().filter(|(other, _)| other.eq_ignore_ascii_case(name)).count() > 1
    };
    let name = |(short, full): &(String, String)| {
        if is_shared(short) && (short != full) {
            format!("{short}  ({full})")
        } else {
            short.clone()
        }
    };
    places.iter().map(name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str) -> Location {
        Location::path(path)
    }

    #[test]
    fn folders_are_added_removed_and_followed() {
        let mut bookmarks = Bookmarks::default();
        toggle(&mut bookmarks.pinned, at(r"C:\a"));
        toggle(&mut bookmarks.pinned, at(r"C:\b\c"));
        bookmarks.relocate(&at(r"C:\b"), &at(r"C:\d"));
        assert_eq!(bookmarks.pinned, [at(r"C:\a"), at(r"C:\d\c")]);
        // Windows ignores case, so this is the same folder.
        toggle(&mut bookmarks.pinned, at(r"c:\A"));
        assert_eq!(bookmarks.pinned, [at(r"C:\d\c")]);
        assert!(bookmarks.favourites.is_empty());
    }

    #[test]
    fn shared_names_are_told_apart() {
        let places = [("src", r"C:\a\src"), ("docs", r"C:\docs"), ("SRC", r"D:\SRC")];
        let places = places.map(|(short, full)| (short.to_string(), full.to_string()));
        assert_eq!(menu_names(&places), [r"src  (C:\a\src)", "docs", r"SRC  (D:\SRC)"]);
    }
}
