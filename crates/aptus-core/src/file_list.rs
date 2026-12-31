//! The contents of a folder, sorted and optionally grouped.
//!
//! Windows' virtual list control cannot group its items, so headings are
//! ordinary rows that happen to be drawn differently.  This module decides
//! which row is a heading and which is a file; the front end only draws them.

use std::cmp::Ordering;
use std::time::SystemTime;

/// One file or folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The full name, always including any extension.
    pub name: String,
    pub is_folder: bool,
    /// Size in bytes; zero for folders.
    pub size: u64,
    /// `None` if the file system did not supply a date.
    pub modified: Option<SystemTime>,
}

impl Entry {
    /// The extension in lower case, without the dot, or an empty string.
    ///
    /// A leading dot does not start an extension (`.gitignore` has none).
    pub fn extension(&self) -> String {
        if self.is_folder {
            return String::new();
        }
        match self.name.rfind('.') {
            Some(position) if (position > 0) => self.name[(position + 1)..].to_lowercase(),
            _ => String::new(),
        }
    }
}

/// How the rows are divided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grouping {
    None,
    ByType,
}

/// What a group contains.  The front end turns this into translated text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GroupKind {
    Folders,
    WithoutExtension,
    Extension(String),
}

/// One row of the list as seen on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Heading {
        kind: GroupKind,
        count: usize,
    },
    /// An index into the list's entries.
    Entry(usize),
}

/// Direction in which to look for the next file when skipping a heading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
}

/// A sorted and optionally grouped folder listing.
#[derive(Clone, Debug, Default)]
pub struct FileList {
    entries: Vec<Entry>,
    rows: Vec<Row>,
}

impl FileList {
    /// Sorts `entries` by name (folders first) and builds the rows.
    pub fn new(mut entries: Vec<Entry>, grouping: Grouping) -> FileList {
        // The key is calculated once per entry rather than once per
        // comparison, which matters for folders with many thousands of files.
        entries.sort_by_cached_key(|entry| (!entry.is_folder, entry.name.to_lowercase()));
        let rows = build_rows(&entries, grouping);
        FileList { entries, rows }
    }

    /// Rebuilds the rows with a different grouping.
    pub fn set_grouping(&mut self, grouping: Grouping) {
        self.rows = build_rows(&self.entries, grouping);
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn entry_count(&self) -> usize {
        self.entries.len()
    }

    pub fn row(&self, index: usize) -> Option<&Row> {
        self.rows.get(index)
    }

    /// The file or folder on a row, or `None` for headings and invalid rows.
    pub fn entry_at(&self, index: usize) -> Option<&Entry> {
        match self.rows.get(index) {
            Some(Row::Entry(entry_index)) => self.entries.get(*entry_index),
            _ => None,
        }
    }

    pub fn is_heading(&self, index: usize) -> bool {
        matches!(self.rows.get(index), Some(Row::Heading { .. }))
    }

    /// The nearest row holding a file, starting from `index` itself.
    ///
    /// Looks in `direction` first and then the other way, so that pressing Up
    /// at the first file (whose heading is the top row) stays on that file.
    pub fn nearest_entry_row(&self, index: usize, direction: Direction) -> Option<usize> {
        let is_entry = |row: &usize| matches!(self.rows[*row], Row::Entry(_));
        if index >= self.rows.len() {
            return None;
        }
        let above = || (0..=index).rev().find(is_entry);
        let below = || (index..self.rows.len()).find(is_entry);
        match direction {
            Direction::Up => above().or_else(below),
            Direction::Down => below().or_else(above),
        }
    }
}

/// Builds the visible rows for entries that are already sorted.
fn build_rows(entries: &[Entry], grouping: Grouping) -> Vec<Row> {
    if grouping == Grouping::None {
        return (0..entries.len()).map(Row::Entry).collect();
    }

    // The sort is stable, so names stay in order within each group.
    let mut keyed: Vec<(GroupKind, usize)> =
        entries.iter().enumerate().map(|(index, entry)| (group_of(entry), index)).collect();
    keyed.sort_by(|left, right| compare_groups(&left.0, &right.0));

    let mut rows: Vec<Row> = Vec::with_capacity(entries.len() + 16);
    for group in keyed.chunk_by(|left, right| left.0 == right.0) {
        rows.push(Row::Heading { kind: group[0].0.clone(), count: group.len() });
        rows.extend(group.iter().map(|(_, index)| Row::Entry(*index)));
    }
    rows
}

fn group_of(entry: &Entry) -> GroupKind {
    if entry.is_folder {
        return GroupKind::Folders;
    }
    let extension = entry.extension();
    if extension.is_empty() {
        GroupKind::WithoutExtension
    } else {
        GroupKind::Extension(extension)
    }
}

/// Folders come first, then files without an extension, then alphabetically.
fn compare_groups(left: &GroupKind, right: &GroupKind) -> Ordering {
    fn key(kind: &GroupKind) -> (u8, &str) {
        match kind {
            GroupKind::Folders => (0, ""),
            GroupKind::WithoutExtension => (1, ""),
            GroupKind::Extension(extension) => (2, extension.as_str()),
        }
    }
    key(left).cmp(&key(right))
}

/// Makes up a large listing, used to test the speed of the list control.
pub fn synthetic_entries(count: usize) -> Vec<Entry> {
    const EXTENSIONS: [&str; 6] = ["txt", "rs", "png", "pdf", "docx", "md"];
    (0..count)
        .map(|index| {
            // One folder for every hundred items is roughly realistic.
            let is_folder = (index % 100) == 0;
            let name = if is_folder {
                format!("Folder {index:06}")
            } else {
                format!("IlO0o1 {index:06}.{}", EXTENSIONS[index % EXTENSIONS.len()])
            };
            Entry {
                name,
                is_folder,
                size: if is_folder { 0 } else { (index as u64) * 37 },
                modified: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_folder: bool) -> Entry {
        Entry { name: name.to_string(), is_folder, size: 0, modified: None }
    }

    fn sample(grouping: Grouping) -> FileList {
        let entries = vec![
            entry("beta.TXT", false),
            entry("Makefile", false),
            entry("zoo", true),
            entry("Alpha.txt", false),
            entry("image.png", false),
        ];
        FileList::new(entries, grouping)
    }

    #[test]
    fn extension_ignores_leading_dots_and_folders() {
        assert_eq!(entry("a.tar.GZ", false).extension(), "gz");
        assert_eq!(entry(".gitignore", false).extension(), "");
        assert_eq!(entry("folder.d", true).extension(), "");
        assert_eq!(entry("trailing.", false).extension(), "");
    }

    #[test]
    fn sorts_folders_first_and_ignores_case() {
        let list = sample(Grouping::None);
        let names: Vec<&str> =
            (0..list.row_count()).map(|row| list.entry_at(row).unwrap().name.as_str()).collect();
        assert_eq!(names, ["zoo", "Alpha.txt", "beta.TXT", "image.png", "Makefile"]);
    }

    #[test]
    fn groups_by_type_with_counts() {
        let list = sample(Grouping::ByType);
        assert_eq!(list.row_count(), 5 + 4);
        assert_eq!(list.row(0), Some(&Row::Heading { kind: GroupKind::Folders, count: 1 }));
        assert_eq!(
            list.row(2),
            Some(&Row::Heading { kind: GroupKind::WithoutExtension, count: 1 })
        );
        // "TXT" and "txt" belong together, still in name order.
        let expected = GroupKind::Extension("txt".to_string());
        assert_eq!(list.row(6), Some(&Row::Heading { kind: expected, count: 2 }));
        assert_eq!(list.entry_at(7).unwrap().name, "Alpha.txt");
    }

    #[test]
    fn headings_are_skipped_in_both_directions() {
        let list = sample(Grouping::ByType);
        assert_eq!(list.nearest_entry_row(2, Direction::Down), Some(3));
        assert_eq!(list.nearest_entry_row(2, Direction::Up), Some(1));
        // There is nothing above the first heading, so stay on the first file.
        assert_eq!(list.nearest_entry_row(0, Direction::Up), Some(1));
        assert_eq!(list.nearest_entry_row(99, Direction::Up), None);
        assert_eq!(FileList::default().nearest_entry_row(0, Direction::Down), None);
    }

    #[test]
    fn grouping_can_be_changed_without_losing_entries() {
        let mut list = FileList::new(synthetic_entries(1000), Grouping::None);
        list.set_grouping(Grouping::ByType);
        assert_eq!(list.entry_count(), 1000);
        // Six extensions and the folders.
        assert_eq!(list.row_count(), 1000 + 7);
        list.set_grouping(Grouping::None);
        assert_eq!(list.row_count(), 1000);
    }
}
