//! Which rows the directory tree shows.
//!
//! The rows are worked out from three things: the places at the top, the
//! folders that are open, and the listings read so far.  Nothing here changes
//! which folders are open, so showing a folder can never collapse another.

use crate::location::Location;
use std::collections::BTreeSet;

/// One row of the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRow {
    pub location: Location,
    /// How far to indent the row.
    pub depth: usize,
    pub state: NodeState,
}

/// What the symbol beside a folder should show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeState {
    Open,
    /// Closed, and it may contain folders.
    Closed,
    /// Known to contain no folders.
    Empty,
}

/// Builds the rows from top to bottom.
///
/// `subfolders` returns the folders inside a place, or `None` if it has not
/// been read.  Unread places that are open are added to `unread`, so that the
/// caller can read them.
pub fn rows(
    tops: &[Location],
    open: &BTreeSet<Location>,
    subfolders: &dyn Fn(&Location) -> Option<Vec<Location>>,
    unread: &mut Vec<Location>,
) -> Vec<TreeRow> {
    let mut rows = Vec::new();
    for top in tops {
        add(&mut rows, top, 0, open, subfolders, unread);
    }
    rows
}

fn add(
    rows: &mut Vec<TreeRow>,
    location: &Location,
    depth: usize,
    open: &BTreeSet<Location>,
    subfolders: &dyn Fn(&Location) -> Option<Vec<Location>>,
    unread: &mut Vec<Location>,
) {
    let children = subfolders(location);
    let is_open = open.contains(location);
    let state = match &children {
        Some(children) if children.is_empty() => NodeState::Empty,
        _ if is_open => NodeState::Open,
        _ => NodeState::Closed,
    };
    rows.push(TreeRow { location: location.clone(), depth, state });
    if !is_open {
        return;
    }
    match children {
        Some(children) => {
            for child in &children {
                add(rows, child, depth + 1, open, subfolders, unread);
            }
        }
        None => unread.push(location.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn at(path: &str) -> Location {
        Location::path(path)
    }

    #[test]
    fn shows_open_folders_and_asks_for_unread_ones() {
        let read: HashMap<Location, Vec<Location>> = HashMap::from([
            (Location::ThisPc, vec![at(r"C:\"), at(r"H:\")]),
            (at(r"C:\"), vec![at(r"C:\a"), at(r"C:\b")]),
            (at(r"C:\a"), vec![]),
        ]);
        let open = BTreeSet::from([Location::ThisPc, at(r"C:\"), at(r"H:\"), at(r"C:\a")]);
        let mut unread = Vec::new();
        let subfolders = |location: &Location| read.get(location).cloned();
        let rows = rows(&[Location::ThisPc], &open, &subfolders, &mut unread);
        let seen: Vec<_> =
            rows.iter().map(|row| (row.location.clone(), row.depth, row.state)).collect();
        assert_eq!(
            seen,
            [
                (Location::ThisPc, 0, NodeState::Open),
                (at(r"C:\"), 1, NodeState::Open),
                (at(r"C:\a"), 2, NodeState::Empty),
                (at(r"C:\b"), 2, NodeState::Closed),
                (at(r"H:\"), 1, NodeState::Open),
            ]
        );
        assert_eq!(unread, [at(r"H:\")]);
    }
}
