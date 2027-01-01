//! Places that a tab can show.

use crate::phone;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cmp::Ordering;
use std::hash::{Hash, Hasher};

/// How "This PC" is written in the state file.  No path can start like this.
const THIS_PC: &str = "this-pc:";

/// A place that can be shown in a tab or in the directory tree.
///
/// Code outside this module should not assume that a location is a path, as
/// phones do not have them.
#[derive(Clone, Debug)]
pub enum Location {
    /// The list of drives.
    ThisPc,
    /// A folder, in the standard form made by [`crate::windows_path`] or
    /// [`crate::linux_path`].  The two cannot be confused, as only those on
    /// Linux start with `/`, and each follows the rules of its own system.
    Path(String),
    /// A phone, or something on one, in the form described in [`crate::phone`].
    Phone(String),
}

impl Location {
    pub fn path(text: impl Into<String>) -> Location {
        Location::Path(text.into())
    }

    /// Understands the text of any kind of location, as given by `text`.
    pub fn from_text(text: &str) -> Location {
        if text == THIS_PC {
            Location::ThisPc
        } else if phone::is_on_phone(text) {
            Location::Phone(text.trim_end_matches('\\').to_string())
        } else {
            Location::Path(text.to_string())
        }
    }

    pub fn is_on_phone(&self) -> bool {
        matches!(self, Location::Phone(_))
    }

    /// The path, if this location has one.
    pub fn as_path(&self) -> Option<&str> {
        match self {
            Location::ThisPc | Location::Phone(_) => None,
            Location::Path(path) => Some(path),
        }
    }

    /// Whether this is a path on Linux, where names are separated by `/` and
    /// capital letters matter.
    fn is_linux(&self) -> bool {
        self.as_path().is_some_and(|path| path.starts_with('/'))
    }

    fn separator(&self) -> char {
        if self.is_linux() {
            '/'
        } else {
            '\\'
        }
    }

    /// The place one level up, or `None` at the very top.
    pub fn parent(&self) -> Option<Location> {
        let path = match self {
            Location::ThisPc => return None,
            Location::Phone(place) => {
                let parent = place.rsplit_once('\\').map(|(parent, _)| parent.to_string());
                return Some(parent.map_or(Location::ThisPc, Location::Phone));
            }
            Location::Path(path) => path,
        };
        if is_top(path) {
            return Some(Location::ThisPc);
        }
        let end = path.rfind(self.separator())?;
        let parent = &path[..end];
        if self.is_linux() && parent.is_empty() {
            // The top keeps its separator, which is all that it has.
            return Some(Location::path("/"));
        }
        // The top of a drive keeps its separator: `C:\`, not `C:`.
        let is_drive = (parent.len() == 2) && parent.ends_with(':');
        Some(Location::Path(if is_drive { format!("{parent}\\") } else { parent.to_string() }))
    }

    /// Whether this is a whole drive or phone, or all of a phone's storage.
    /// These must never be deleted.
    pub fn is_whole_device(&self) -> bool {
        // On a phone, the storage is one level below the phone itself.
        let depth = if self.is_on_phone() { 2 } else { 1 };
        self.ancestors().len() <= depth
    }

    /// Every place above this one, nearest first.
    pub fn ancestors(&self) -> Vec<Location> {
        std::iter::successors(self.parent(), Location::parent).collect()
    }

    /// A folder directly inside this one.
    pub fn child(&self, name: &str) -> Location {
        match self {
            // The "names" inside This PC are the drives' and phones' own.
            Location::ThisPc => Location::from_text(name),
            Location::Phone(place) => Location::Phone(format!("{place}\\{name}")),
            Location::Path(path) => {
                // The top of a drive already ends with one.
                let separator = self.separator();
                if path.ends_with(separator) {
                    Location::Path(format!("{path}{name}"))
                } else {
                    Location::Path(format!("{path}{separator}{name}"))
                }
            }
        }
    }

    /// The last part of the path, or the whole of it at the top of a drive or
    /// share.  `None` for places whose name needs translating.
    pub fn name(&self) -> Option<&str> {
        let path = match self {
            Location::ThisPc => return None,
            Location::Phone(place) => place.get(phone::PREFIX.len()..)?,
            Location::Path(path) if is_top(path) => return Some(path),
            Location::Path(path) => path,
        };
        path.rsplit(self.separator()).next()
    }

    /// The drive letter in upper case, or `None` for network paths and on
    /// Linux.
    pub fn drive_letter(&self) -> Option<char> {
        if self.is_linux() {
            return None;
        }
        let mut letters = self.as_path()?.chars();
        let letter = letters.next()?;
        (letters.next() == Some(':')).then_some(letter.to_ascii_uppercase())
    }

    /// The drive, network share or phone, used to keep slow ones apart.
    ///
    /// On Linux the path does not say which drive it is on, so this is the same
    /// for every path, and the front end has to find out.
    pub fn root(&self) -> String {
        if self.is_linux() {
            return "/".to_string();
        }
        let path = self.text();
        let parts = if path.starts_with(r"\\") { 4 } else { 1 };
        path.split('\\').take(parts).collect::<Vec<_>>().join("\\").to_lowercase()
    }

    /// Whether this is `other` or somewhere inside it.
    pub fn is_within(&self, other: &Location) -> bool {
        (self == other) || self.ancestors().contains(other)
    }

    /// Where this will be once `from` has been renamed to `to`, or `None` if it
    /// is not affected.
    pub fn relocated(&self, from: &Location, to: &Location) -> Option<Location> {
        let levels = std::iter::once(self.clone()).chain(self.ancestors());
        let depth = levels.take_while(|place| place != from).count();
        if !self.is_within(from) {
            return None;
        }
        // Rebuild the path from the names below the renamed folder.
        let below: Vec<&str> = self.text().rsplit(self.separator()).take(depth).collect();
        Some(below.into_iter().rev().fold(to.clone(), |place, name| place.child(name)))
    }

    /// The location as text, for saving it or passing it to another process.
    pub fn text(&self) -> &str {
        match self {
            Location::ThisPc => THIS_PC,
            Location::Path(text) | Location::Phone(text) => text,
        }
    }

    /// The letters that decide whether two places are the same.
    fn folded(&self) -> impl Iterator<Item = char> + '_ {
        let is_exact = self.is_linux();
        self.text().chars().flat_map(move |letter| {
            let exact = is_exact.then_some(letter);
            let lower = (!is_exact).then(|| letter.to_lowercase());
            exact.into_iter().chain(lower.into_iter().flatten())
        })
    }
}

/// Whether a path is the top of a drive (`C:\`) or a share (`\\server\share`),
/// or `/`.
fn is_top(path: &str) -> bool {
    if path.starts_with('/') {
        return path.len() == 1;
    }
    match path.strip_prefix(r"\\") {
        Some(rest) => rest.matches('\\').count() <= 1,
        None => path.len() <= 3,
    }
}

// Windows ignores case in names, so `C:\Users` and `c:\users` are one place.
impl PartialEq for Location {
    fn eq(&self, other: &Location) -> bool {
        self.folded().eq(other.folded())
    }
}

impl Eq for Location {}

impl Ord for Location {
    fn cmp(&self, other: &Location) -> Ordering {
        self.folded().cmp(other.folded())
    }
}

impl PartialOrd for Location {
    fn partial_cmp(&self, other: &Location) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for Location {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.folded().for_each(|letter| letter.hash(state));
    }
}

impl Serialize for Location {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.text())
    }
}

impl<'de> Deserialize<'de> for Location {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Location, D::Error> {
        Ok(Location::from_text(&String::deserialize(deserializer)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_paths() {
        let place = Location::path("/home/me/Work");
        assert_eq!(place.name(), Some("Work"));
        assert_eq!(
            place.ancestors(),
            [
                Location::path("/home/me"),
                Location::path("/home"),
                Location::path("/"),
                Location::ThisPc
            ]
        );
        assert_eq!(Location::path("/").child("home"), Location::path("/home"));
        assert_eq!(Location::path("/").name(), Some("/"));
        assert!(Location::path("/").is_whole_device() && (!place.is_whole_device()));
        // Capital letters matter, and `\` and `:` are ordinary letters.
        assert_ne!(place, Location::path("/home/me/work"));
        assert_eq!(place.child(r"a\b").name(), Some(r"a\b"));
        assert_eq!(place.child(r"a\b").parent(), Some(place.clone()));
        assert_eq!(Location::path("/:x").drive_letter(), None);
        assert!(place.is_within(&Location::path("/home")));
        assert!(!Location::path("/home2").is_within(&Location::path("/home")));
        let moved = place.relocated(&Location::path("/home/me"), &Location::path("/home/you"));
        assert_eq!(moved, Some(Location::path("/home/you/Work")));
    }

    fn at(path: &str) -> Location {
        Location::path(path)
    }

    #[test]
    fn parents_lead_to_this_pc() {
        let expected = [at(r"C:\a"), at(r"C:\"), Location::ThisPc];
        assert_eq!(at(r"C:\a\b").ancestors(), expected);
        assert_eq!(at(r"\\server\share\a").ancestors(), [at(r"\\server\share"), Location::ThisPc]);
        assert_eq!(Location::ThisPc.parent(), None);
    }

    #[test]
    fn children_and_names() {
        assert_eq!(at(r"C:\").child("a").as_path(), Some(r"C:\a"));
        assert_eq!(at(r"C:\a").child("b").as_path(), Some(r"C:\a\b"));
        assert_eq!(Location::ThisPc.child(r"C:\"), at(r"C:\"));
        assert_eq!(at(r"C:\a\b").name(), Some("b"));
        assert_eq!(at(r"C:\").name(), Some(r"C:\"));
        assert_eq!(at(r"\\server\share").name(), Some(r"\\server\share"));
    }

    #[test]
    fn places_on_a_phone() {
        let phone = Location::from_text(r"phone:Pixel 8\");
        let folder = phone.child("Internal storage").child("DCIM");
        assert_eq!(folder.text(), r"phone:Pixel 8\Internal storage\DCIM");
        assert_eq!(Location::from_text(folder.text()), folder);
        assert_eq!((folder.as_path(), folder.name()), (None, Some("DCIM")));
        assert_eq!(phone.name(), Some("Pixel 8"));
        let above = [phone.child("Internal storage"), phone.clone(), Location::ThisPc];
        assert_eq!(folder.ancestors(), above);
        assert_eq!(Location::ThisPc.child("phone:Pixel 8"), phone);
        assert_eq!((folder.root().as_str(), folder.drive_letter()), ("phone:pixel 8", None));
        assert!((!folder.is_whole_device()) && phone.is_whole_device());
        assert!(phone.child("Internal storage").is_whole_device());
        assert!(at(r"C:\").is_whole_device() && (!at(r"C:\a").is_whole_device()));
        assert!(folder.is_on_phone() && folder.is_within(&phone));
    }

    #[test]
    fn case_is_ignored_when_comparing() {
        assert_eq!(at(r"C:\Users"), at(r"c:\USERS"));
        assert!(at(r"c:\users\me").is_within(&at(r"C:\Users")));
        assert!(!at(r"C:\Users2").is_within(&at(r"C:\Users")));
    }

    #[test]
    fn following_a_renamed_folder() {
        let (from, to) = (at(r"C:\a\old"), at(r"C:\a\new"));
        assert_eq!(at(r"C:\a\old").relocated(&from, &to), Some(to.clone()));
        assert_eq!(at(r"c:\A\OLD\x\y").relocated(&from, &to), Some(at(r"C:\a\new\x\y")));
        assert_eq!(at(r"C:\a\older").relocated(&from, &to), None);
        assert_eq!(at(r"C:\a").relocated(&from, &to), None);
        assert_eq!(Location::ThisPc.relocated(&from, &to), None);
    }

    #[test]
    fn roots_separate_drives_and_shares() {
        assert_eq!(at(r"H:\a\b").root(), "h:");
        assert_eq!(at(r"\\Server\Share\a").root(), r"\\server\share");
        assert_eq!(at(r"h:\a").drive_letter(), Some('H'));
        assert_eq!(at(r"\\server\share").drive_letter(), None);
    }
}
