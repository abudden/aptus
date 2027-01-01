//! The contents of `aptus-state.toml`: what is remembered between sessions.

use crate::bookmarks::Bookmarks;
use crate::location::Location;
use crate::session::Session;
use serde::{Deserialize, Serialize};

/// The size and position of the window, in screen units.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlacement {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    #[serde(default)]
    pub maximised: bool,
}

/// Sizes and choices that apply to the whole window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub window: Option<WindowPlacement>,
    /// The width of the tree, for a standard screen.
    pub tree_width: i32,
    /// The widths of the name, date, type and size columns.  Zero for the name
    /// means wide enough for the longest one.
    pub columns: [i32; 4],
    pub show_hidden: bool,
    pub dark: bool,
    /// Whether to use the narrower letters.
    pub condensed: bool,
}

impl Default for Layout {
    fn default() -> Layout {
        Layout {
            window: None,
            tree_width: 260,
            columns: [0, 130, 150, 80],
            show_hidden: false,
            dark: false,
            condensed: true,
        }
    }
}

/// Everything in the file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub layout: Layout,
    #[serde(default)]
    pub bookmarks: Bookmarks,
    pub session: Session,
}

impl State {
    pub fn new(home: Location) -> State {
        State {
            layout: Layout::default(),
            bookmarks: Bookmarks::default(),
            session: Session::new(home),
        }
    }

    pub fn to_text(&self) -> Result<String, toml::ser::Error> {
        toml::to_string(self)
    }

    /// Reads the file's contents, or returns `None` if they make no sense.
    pub fn from_text(text: &str, home: Location) -> Option<State> {
        let state: State = toml::from_str(text).ok()?;
        Some(State { session: state.session.repaired(home), ..state })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_list::{Grouping, SortKey, SortOrder};

    #[test]
    fn everything_survives_saving_and_loading() {
        let mut state = State::new(Location::path(r"C:\a"));
        state.layout.window =
            Some(WindowPlacement { left: -5, top: 0, width: 900, height: 600, maximised: true });
        state.bookmarks.favourites = vec![Location::path(r"C:\a"), Location::ThisPc];
        state.bookmarks.pinned = vec![Location::path(r"\\server\share")];
        state.session.open(Location::path(r"C:\a\'quoted' é"));
        let pane = state.session.tab_mut().pane_mut();
        pane.sort = SortOrder { key: SortKey::Modified, descending: true };
        pane.grouping = Grouping::ByType;
        state.session.open_in_new_tab(Location::ThisPc);
        state.session.tab_mut().custom_name = Some("Mine".to_string());
        state.session.tab_mut().locked = true;
        state.session.tab_mut().toggle_split();
        state.session.activate(0);
        state.session.open_in_new_tab(Location::path(r"\\server\share"));
        state.session.close(1);
        let text = state.to_text().unwrap();
        assert_eq!(State::from_text(&text, Location::ThisPc), Some(state), "{text}");
    }

    #[test]
    fn older_and_minimal_files_are_accepted() {
        let text = "[[session.tabs]]\n[[session.tabs.panes]]\nlocation = 'C:\\a'\n";
        let state = State::from_text(text, Location::ThisPc).unwrap();
        assert_eq!(state.session.tab().pane().location, Location::path(r"C:\a"));
        assert!(state.session.tab().tree_visible);
        assert_eq!(state.layout, Layout::default());
    }

    #[test]
    fn nonsense_is_refused() {
        assert_eq!(State::from_text("tabs = 3", Location::ThisPc), None);
        assert_eq!(State::from_text("", Location::ThisPc), None);
    }
}
