//! Where the tabs go when there are too many for one row.

/// The position of one tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The row, where the first is 0.
    pub row: usize,
    /// The distance from the left of the row.
    pub left: i32,
    pub width: i32,
}

/// Places tabs from left to right, like words in a paragraph.
///
/// Tabs keep their order and their width, except that none is wider than a
/// row.  Unlike in some programs, the rows never change places, so a tab stays
/// where it is when another is chosen.
pub fn arrange(widths: &[i32], available: i32) -> Vec<Place> {
    let (mut row, mut left) = (0, 0);
    let mut places = Vec::with_capacity(widths.len());
    for width in widths {
        let width = (*width).min(available).max(1);
        // The first tab of a row always goes there, so that none is lost.
        if (left > 0) && ((left + width) > available) {
            row += 1;
            left = 0;
        }
        places.push(Place { row, left, width });
        left += width;
    }
    places
}

/// Which rows to show when there is only room for some of them: those around
/// the row of the active tab.  Returns the first.
pub fn first_row(active: usize, rows: usize, room: usize) -> usize {
    let last_start = rows.saturating_sub(room);
    active.saturating_sub(room / 2).min(last_start)
}

/// Whether a tab being dragged over another should move there now.
///
/// It should only if it would then be under the pointer.  Otherwise a narrow
/// tab and a wide one would keep changing places.
pub fn should_move(
    widths: &[i32],
    available: i32,
    from: usize,
    to: usize,
    pointer: (usize, i32),
) -> bool {
    if (from >= widths.len()) || (to >= widths.len()) {
        return false;
    }
    let mut widths = widths.to_vec();
    let moved = widths.remove(from);
    widths.insert(to, moved);
    let place = arrange(&widths, available)[to];
    let (row, x) = pointer;
    (place.row == row) && (x >= place.left) && (x < (place.left + place.width))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(widths: &[i32], available: i32) -> Vec<(usize, i32)> {
        arrange(widths, available).iter().map(|place| (place.row, place.left)).collect()
    }

    #[test]
    fn tabs_go_onto_further_rows() {
        assert_eq!(rows(&[40, 40, 20, 50], 100), [(0, 0), (0, 40), (0, 80), (1, 0)]);
        assert_eq!(rows(&[40, 70, 20], 100), [(0, 0), (1, 0), (1, 70)]);
        assert!(rows(&[], 100).is_empty());
    }

    #[test]
    fn only_a_tab_wider_than_the_window_is_shortened() {
        let places = arrange(&[10, 500, 10], 100);
        assert_eq!(places[1], Place { row: 1, left: 0, width: 100 });
        assert_eq!(places[2], Place { row: 2, left: 0, width: 10 });
        // A window that is hardly there must not cause trouble.
        assert_eq!(arrange(&[10, 10], -5).len(), 2);
    }

    #[test]
    fn the_active_row_is_always_shown() {
        for (rows, room) in [(1, 1), (9, 3), (9, 4), (3, 9)] {
            for active in 0..rows {
                let first = first_row(active, rows, room);
                assert!((first <= active) && (active < (first + room)));
                assert!((first + room.min(rows)) <= rows);
            }
        }
    }

    #[test]
    fn a_dragged_tab_moves_only_if_it_stays_under_the_pointer() {
        let widths = [20, 100];
        assert!(!should_move(&widths, 200, 0, 1, (0, 30)));
        assert!(should_move(&widths, 200, 0, 1, (0, 110)));
        // To and from another row.
        assert!(should_move(&[60, 60], 100, 1, 0, (0, 10)));
        assert!(!should_move(&[60, 60], 100, 1, 0, (1, 10)));
        assert!(!should_move(&widths, 200, 5, 0, (0, 0)));
    }
}
