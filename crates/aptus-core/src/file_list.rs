//! The contents of a folder, sorted and optionally grouped.
//!
//! Windows' virtual list control cannot group its items, so headings are
//! ordinary rows that happen to be drawn differently.  This module decides
//! which row is a heading and which is a file; the front end only draws them.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::time::SystemTime;

/// One file or folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The full name, always including any extension.
    pub name: String,
    pub is_folder: bool,
    /// Size in bytes; zero for folders.
    pub size: u64,
    /// `None` if the file system did not supply a date.
    pub modified: Option<SystemTime>,
    /// Marked as hidden, so normally left out.
    pub hidden: bool,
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

/// What the files are sorted by.  Folders always come first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SortKey {
    #[default]
    Name,
    Modified,
    Type,
    Size,
}

/// A sort key and direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SortOrder {
    pub key: SortKey,
    #[serde(default)]
    pub descending: bool,
}

impl SortOrder {
    /// The order after clicking a column: a second click reverses it.
    pub fn clicked(self, key: SortKey) -> SortOrder {
        SortOrder { key, descending: (self.key == key) && (!self.descending) }
    }
}

/// How the rows are divided.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Grouping {
    #[default]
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

/// Which entries are shown and in what order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arrangement {
    pub sort: SortOrder,
    pub grouping: Grouping,
    pub show_hidden: bool,
    /// Only names containing this text are shown, ignoring case.
    pub filter: String,
}

impl FileList {
    /// Arranges a folder's entries for display.
    pub fn new(mut entries: Vec<Entry>, arrangement: &Arrangement) -> FileList {
        let filter = arrangement.filter.to_lowercase();
        entries.retain(|entry| {
            (arrangement.show_hidden || (!entry.hidden))
                && (filter.is_empty() || entry.name.to_lowercase().contains(&filter))
        });
        sort(&mut entries, arrangement.sort);
        let rows = build_rows(&entries, arrangement.grouping);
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

    /// The row showing a name.  One that differs only in capital letters will
    /// do if there is no other, as Windows treats them as the same.
    pub fn row_of(&self, name: &str) -> Option<usize> {
        let find = |is_wanted: &dyn Fn(&str) -> bool| {
            (0..self.rows.len())
                .find(|row| self.entry_at(*row).is_some_and(|entry| is_wanted(&entry.name)))
        };
        find(&|other| other == name).or_else(|| find(&|other| same_name(other, name)))
    }

    /// The next row whose name starts with some text, going round at the end.
    pub fn find_prefix(&self, prefix: &str, start: usize) -> Option<usize> {
        let prefix = prefix.to_lowercase();
        let count = self.rows.len();
        (0..count).map(|offset| (start + offset) % count).find(|row| {
            self.entry_at(*row).is_some_and(|entry| entry.name.to_lowercase().starts_with(&prefix))
        })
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

/// Compares names as Windows does, ignoring case.
pub fn same_name(left: &str, right: &str) -> bool {
    left.chars().flat_map(char::to_lowercase).eq(right.chars().flat_map(char::to_lowercase))
}

/// Sorts folders first, then by the chosen key, then by name.
fn sort(entries: &mut [Entry], order: SortOrder) {
    // The keys are calculated once per entry rather than once per comparison,
    // which matters for folders with many thousands of files.
    entries.sort_by_cached_key(|entry| (!entry.is_folder, natural_key(&entry.name)));
    let compare = |left: &Entry, right: &Entry| match order.key {
        SortKey::Name => Ordering::Equal,
        SortKey::Modified => left.modified.cmp(&right.modified),
        SortKey::Type => left.extension().cmp(&right.extension()),
        SortKey::Size => left.size.cmp(&right.size),
    };
    if order.key != SortKey::Name {
        // This sort is stable, so equal entries stay in name order.
        entries.sort_by(|left, right| {
            let direction = compare(left, right);
            let direction = if order.descending { direction.reverse() } else { direction };
            right.is_folder.cmp(&left.is_folder).then(direction)
        });
    } else if order.descending {
        let folders = entries.iter().take_while(|entry| entry.is_folder).count();
        entries[..folders].reverse();
        entries[folders..].reverse();
    }
}

/// A key that sorts numbers within names by value: `file2` before `file10`.
pub fn natural_key(name: &str) -> String {
    let mut key = String::with_capacity(name.len() + 8);
    let mut letters = name.chars().peekable();
    while let Some(letter) = letters.next() {
        if !letter.is_ascii_digit() {
            key.extend(letter.to_lowercase());
            continue;
        }
        let mut digits = String::from(letter);
        while let Some(digit) = letters.next_if(char::is_ascii_digit) {
            digits.push(digit);
        }
        let value = digits.trim_start_matches('0');
        // A longer number is larger, so its length is compared first.  The
        // leading 0 keeps numbers in their usual place among other letters.
        key.push('0');
        key.push(char::from_u32((value.len() as u32) + 1).unwrap_or(char::MAX));
        key.push_str(value);
    }
    key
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
                hidden: false,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_names_are_found_first() {
        let named = |name: &str| Entry { name: name.to_string(), ..Entry::default() };
        let list = FileList::new(vec![named("A"), named("a")], &Arrangement::default());
        assert_eq!((list.row_of("A"), list.row_of("a")), (Some(0), Some(1)));
        let list = FileList::new(vec![named("A")], &Arrangement::default());
        assert_eq!(list.row_of("a"), Some(0));
    }

    fn entry(name: &str, is_folder: bool) -> Entry {
        Entry { name: name.to_string(), is_folder, size: 0, modified: None, hidden: false }
    }

    fn sample(grouping: Grouping) -> FileList {
        let entries = vec![
            entry("beta.TXT", false),
            entry("Makefile", false),
            entry("zoo", true),
            entry("Alpha.txt", false),
            entry("image.png", false),
        ];
        FileList::new(entries, &Arrangement { grouping, ..Default::default() })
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

    fn names(list: &FileList) -> Vec<&str> {
        (0..list.row_count()).map(|row| list.entry_at(row).unwrap().name.as_str()).collect()
    }

    #[test]
    fn numbers_in_names_sort_by_value() {
        let mut entries: Vec<Entry> =
            ["file10", "File2", "file", "file 1", "file02b", "a100", "a99", "files"]
                .map(|name| entry(name, false))
                .to_vec();
        sort(&mut entries, SortOrder::default());
        let list = FileList::new(entries, &Arrangement::default());
        assert_eq!(
            names(&list),
            ["a99", "a100", "file", "file 1", "File2", "file02b", "file10", "files"]
        );
    }

    #[test]
    fn other_orders_keep_folders_first() {
        let mut entries = sample(Grouping::None).entries;
        entries[1].size = 5;
        entries[3].size = 9;
        let arrange = |key, descending| {
            let sort = SortOrder { key, descending };
            FileList::new(entries.clone(), &Arrangement { sort, ..Default::default() })
        };
        let by_size = arrange(SortKey::Size, true);
        assert_eq!(names(&by_size), ["zoo", "image.png", "Alpha.txt", "beta.TXT", "Makefile"]);
        let by_name = arrange(SortKey::Name, true);
        assert_eq!(names(&by_name), ["zoo", "Makefile", "image.png", "beta.TXT", "Alpha.txt"]);
        let by_type = arrange(SortKey::Type, false);
        assert_eq!(names(&by_type), ["zoo", "Makefile", "image.png", "Alpha.txt", "beta.TXT"]);
    }

    #[test]
    fn clicking_a_column_twice_reverses_it() {
        let first = SortOrder::default().clicked(SortKey::Size);
        assert_eq!(first, SortOrder { key: SortKey::Size, descending: false });
        assert!(first.clicked(SortKey::Size).descending);
        assert!(!first.clicked(SortKey::Size).clicked(SortKey::Name).descending);
    }

    #[test]
    fn hidden_files_and_the_filter() {
        let mut entries = sample(Grouping::None).entries;
        entries[1].hidden = true;
        let list = FileList::new(entries.clone(), &Arrangement::default());
        assert_eq!(list.entry_count(), 4);
        let arrangement =
            Arrangement { show_hidden: true, filter: "TX".to_string(), ..Default::default() };
        assert_eq!(names(&FileList::new(entries, &arrangement)), ["Alpha.txt", "beta.TXT"]);
    }

    #[test]
    fn finding_names() {
        let list = sample(Grouping::ByType);
        assert_eq!(list.row_of("ALPHA.TXT"), Some(7));
        assert_eq!(list.find_prefix("b", 0), Some(8));
        assert_eq!(list.find_prefix("z", 5), Some(1));
        assert_eq!(list.find_prefix("q", 0), None);
        assert_eq!(FileList::default().find_prefix("a", 0), None);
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
        let mut list = FileList::new(synthetic_entries(1000), &Arrangement::default());
        list.set_grouping(Grouping::ByType);
        assert_eq!(list.entry_count(), 1000);
        // Six extensions and the folders.
        assert_eq!(list.row_count(), 1000 + 7);
        list.set_grouping(Grouping::None);
        assert_eq!(list.row_count(), 1000);
    }
}
