//! The open tabs and everything remembered about them.
//!
//! All of this is saved between sessions.  It knows nothing about windows or
//! disks, so changing tabs is only ever a matter of changing these values.

use crate::file_list::{Grouping, SortOrder};
use crate::location::Location;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// How many closed tabs can be reopened.
const MAXIMUM_CLOSED: usize = 20;
/// How many places each side remembers in each direction.
const MAXIMUM_HISTORY: usize = 50;

/// How the files are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum View {
    #[default]
    Details,
    LargeIcons,
}

/// One side of a tab: a directory tree and the folder it shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pane {
    pub location: Location,
    #[serde(default)]
    pub back: Vec<Location>,
    #[serde(default)]
    pub forward: Vec<Location>,
    /// The folders that are open in the directory tree.
    #[serde(default)]
    pub expanded: BTreeSet<Location>,
    #[serde(default)]
    pub sort: SortOrder,
    #[serde(default)]
    pub grouping: Grouping,
    #[serde(default)]
    pub view: View,
    /// Only names containing this are shown.  It is forgotten on going to
    /// another folder, so that files never seem to be missing there.
    #[serde(skip)]
    pub filter: String,
    /// What was selected, for returning to the tab.  Not kept between sessions.
    #[serde(skip)]
    pub memory: Memory,
}

/// The selection and scroll position of a folder.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    pub selected: Vec<String>,
    pub focused: Option<String>,
    pub top_row: usize,
    /// How far a view of icons is scrolled, which is not a matter of rows.
    pub scroll: i32,
}

impl Pane {
    pub fn new(location: Location) -> Pane {
        let mut pane = Pane {
            location,
            back: Vec::new(),
            forward: Vec::new(),
            expanded: BTreeSet::new(),
            sort: SortOrder::default(),
            grouping: Grouping::default(),
            view: View::default(),
            filter: String::new(),
            memory: Memory::default(),
        };
        pane.reveal();
        pane
    }

    /// Opens the folders leading to the current one, and never closes any.
    fn reveal(&mut self) {
        self.expanded.extend(self.location.ancestors());
    }

    fn go(&mut self, location: Location) {
        if location == self.location {
            return;
        }
        let previous = std::mem::replace(&mut self.location, location);
        self.remember_arrival(&previous);
        push_limited(&mut self.back, previous, MAXIMUM_HISTORY);
        self.forward.clear();
        self.reveal();
    }

    /// Forgets the old selection.  After going up, the folder just left is
    /// selected instead, to show where the user came from.
    fn remember_arrival(&mut self, previous: &Location) {
        self.memory = Memory::default();
        self.filter.clear();
        let came_from = std::iter::once(previous.clone())
            .chain(previous.ancestors())
            .find(|place| place.parent().as_ref() == Some(&self.location));
        if let Some(name) = came_from.as_ref().and_then(Location::name) {
            self.memory.selected = vec![name.to_string()];
            self.memory.focused = Some(name.to_string());
        }
    }

    fn step(&mut self, step: Step) {
        let (from, to) = match step {
            Step::Back => (&mut self.back, &mut self.forward),
            Step::Forward => (&mut self.forward, &mut self.back),
        };
        if let Some(location) = from.pop() {
            let previous = std::mem::replace(&mut self.location, location);
            push_limited(to, previous.clone(), MAXIMUM_HISTORY);
            self.remember_arrival(&previous);
            self.reveal();
        }
    }
}

/// A direction through the places already visited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Back,
    Forward,
}

/// One tab.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tab {
    /// Set by the user in place of the folder's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_name: Option<String>,
    /// A locked tab keeps its folder and cannot be closed.
    #[serde(default)]
    pub locked: bool,
    #[serde(default = "yes")]
    pub tree_visible: bool,
    /// Keeps pinned folders on screen while the tree scrolls.
    #[serde(default = "yes")]
    pub pins_stay_visible: bool,
    #[serde(default)]
    pub active_pane: usize,
    /// One side, or two when split.  After loading there is always at least one.
    pub panes: Vec<Pane>,
}

fn yes() -> bool {
    true
}

impl Tab {
    pub fn new(location: Location) -> Tab {
        Tab {
            custom_name: None,
            locked: false,
            tree_visible: true,
            pins_stay_visible: true,
            active_pane: 0,
            panes: vec![Pane::new(location)],
        }
    }

    pub fn pane(&self) -> &Pane {
        &self.panes[self.active_pane]
    }

    pub fn pane_mut(&mut self) -> &mut Pane {
        &mut self.panes[self.active_pane]
    }

    pub fn is_split(&self) -> bool {
        self.panes.len() > 1
    }

    /// Splits the tab, with the same folder on both sides, or keeps only the
    /// active side.
    pub fn toggle_split(&mut self) {
        if self.is_split() {
            self.panes = vec![self.pane().clone()];
            self.active_pane = 0;
        } else {
            let copy = Pane { back: Vec::new(), forward: Vec::new(), ..self.pane().clone() };
            self.panes.push(copy);
        }
    }
}

/// Where a request to open a folder ended up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opened {
    SameTab,
    /// The tab was locked, so a new one was made and is now active.
    NewTab,
}

/// All the tabs.  There is always at least one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    active: usize,
    tabs: Vec<Tab>,
    /// Closed tabs, most recent last, with the position each one had.
    #[serde(default)]
    closed: Vec<ClosedTab>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ClosedTab {
    position: usize,
    tab: Tab,
}

impl Session {
    pub fn new(location: Location) -> Session {
        Session { active: 0, tabs: vec![Tab::new(location)], closed: Vec::new() }
    }

    /// Corrects anything a damaged or hand-edited file could have made
    /// inconsistent.  `home` is used if no tabs are left.
    pub fn repaired(mut self, home: Location) -> Session {
        for tab in self.tabs.iter_mut().chain(self.closed.iter_mut().map(|closed| &mut closed.tab))
        {
            tab.panes.truncate(2);
            tab.active_pane = tab.active_pane.min(tab.panes.len().saturating_sub(1));
        }
        self.tabs.retain(|tab| !tab.panes.is_empty());
        self.closed.retain(|closed| !closed.tab.panes.is_empty());
        if self.tabs.is_empty() {
            self.tabs.push(Tab::new(home));
        }
        self.active = self.active.min(self.tabs.len() - 1);
        self
    }

    pub fn tabs(&self) -> &[Tab] {
        &self.tabs
    }

    pub fn active_index(&self) -> usize {
        self.active
    }

    pub fn tab(&self) -> &Tab {
        &self.tabs[self.active]
    }

    pub fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.active]
    }

    pub fn tab_at_mut(&mut self, index: usize) -> Option<&mut Tab> {
        self.tabs.get_mut(index)
    }

    pub fn activate(&mut self, index: usize) {
        if index < self.tabs.len() {
            self.active = index;
        }
    }

    /// Activates the next tab, or the previous one, going round at the ends.
    pub fn activate_neighbour(&mut self, forwards: bool) {
        let count = self.tabs.len();
        let offset = if forwards { 1 } else { count - 1 };
        self.active = (self.active + offset) % count;
    }

    /// Opens a folder in the active side, or in a new tab if this one is locked.
    pub fn open(&mut self, location: Location) -> Opened {
        if location == self.tab().pane().location {
            return Opened::SameTab;
        }
        if self.tab().locked {
            self.open_in_new_tab(location);
            return Opened::NewTab;
        }
        self.tab_mut().pane_mut().go(location);
        Opened::SameTab
    }

    /// Opens a new tab beside the active one and switches to it.
    pub fn open_in_new_tab(&mut self, location: Location) {
        let mut tab = Tab::new(location);
        // How folders are displayed is a preference, so carry it across.
        let current = self.tab();
        tab.tree_visible = current.tree_visible;
        tab.pins_stay_visible = current.pins_stay_visible;
        self.active += 1;
        self.tabs.insert(self.active, tab);
    }

    /// Goes back or forward.  A locked tab keeps its folder and history, and
    /// shows the destination in a new tab.
    pub fn step(&mut self, step: Step) -> Opened {
        if self.tab().locked {
            let pane = self.tab().pane();
            let history = if step == Step::Back { &pane.back } else { &pane.forward };
            let Some(location) = history.last().cloned() else {
                return Opened::SameTab;
            };
            self.open_in_new_tab(location);
            return Opened::NewTab;
        }
        self.tab_mut().pane_mut().step(step);
        Opened::SameTab
    }

    /// Follows a folder that has been renamed.  Even locked tabs do so, as
    /// they still show the same folder.
    pub fn relocate(&mut self, from: &Location, to: &Location) {
        let closed = self.closed.iter_mut().map(|closed| &mut closed.tab);
        for pane in self.tabs.iter_mut().chain(closed).flat_map(|tab| tab.panes.iter_mut()) {
            let current = std::iter::once(&mut pane.location);
            for place in current.chain(&mut pane.back).chain(&mut pane.forward) {
                if let Some(new) = place.relocated(from, to) {
                    *place = new;
                }
            }
            let expanded = std::mem::take(&mut pane.expanded);
            pane.expanded = expanded
                .into_iter()
                .map(|place| place.relocated(from, to).unwrap_or(place))
                .collect();
        }
    }

    /// Goes up one level, if there is one.
    pub fn up(&mut self) -> Opened {
        match self.tab().pane().location.parent() {
            Some(parent) => self.open(parent),
            None => Opened::SameTab,
        }
    }

    /// Closes a tab, returning whether it was closed.  A locked tab stays, and
    /// so does the last one, because a window without tabs is of no use.
    pub fn close(&mut self, index: usize) -> bool {
        let can_close =
            (self.tabs.len() > 1) && self.tabs.get(index).is_some_and(|tab| !tab.locked);
        if !can_close {
            return false;
        }
        let tab = self.tabs.remove(index);
        push_limited(&mut self.closed, ClosedTab { position: index, tab }, MAXIMUM_CLOSED);
        // Keep the same tab active, or its neighbour if that was the one closed.
        if (index < self.active) || (self.active == self.tabs.len()) {
            self.active -= 1;
        }
        true
    }

    /// Reopens the most recently closed tab where it used to be.
    pub fn undo_close(&mut self) -> bool {
        let Some(closed) = self.closed.pop() else {
            return false;
        };
        self.active = closed.position.min(self.tabs.len());
        self.tabs.insert(self.active, closed.tab);
        true
    }

    pub fn can_undo_close(&self) -> bool {
        !self.closed.is_empty()
    }

    /// Moves a tab to a new position, keeping the same tab active.
    pub fn move_tab(&mut self, from: usize, to: usize) {
        if (from >= self.tabs.len()) || (to >= self.tabs.len()) || (from == to) {
            return;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = if self.active == from {
            to
        } else if (from < self.active) && (to >= self.active) {
            self.active - 1
        } else if (from > self.active) && (to <= self.active) {
            self.active + 1
        } else {
            self.active
        };
    }
}

/// Adds to the end of a list, dropping the oldest item if it becomes too long.
fn push_limited<T>(list: &mut Vec<T>, item: T, maximum: usize) {
    if list.len() >= maximum {
        list.remove(0);
    }
    list.push(item);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(path: &str) -> Location {
        Location::path(path)
    }

    fn session(paths: &[&str]) -> Session {
        let mut session = Session::new(at(paths[0]));
        for path in &paths[1..] {
            session.open_in_new_tab(at(path));
        }
        session
    }

    fn paths(session: &Session) -> Vec<&str> {
        session.tabs().iter().map(|tab| tab.pane().location.as_path().unwrap()).collect()
    }

    #[test]
    fn history_goes_back_and_forward() {
        let mut session = session(&[r"C:\"]);
        session.open(at(r"C:\a"));
        session.open(at(r"C:\a\b"));
        session.step(Step::Back);
        assert_eq!(paths(&session), [r"C:\a"]);
        session.step(Step::Forward);
        assert_eq!(paths(&session), [r"C:\a\b"]);
        session.tab_mut().pane_mut().filter = "x".to_string();
        session.up();
        assert_eq!(paths(&session), [r"C:\a"]);
        assert_eq!(session.tab().pane().filter, "");
        // Going somewhere new forgets what was ahead.
        session.step(Step::Back);
        session.open(at(r"C:\c"));
        session.step(Step::Forward);
        assert_eq!(paths(&session), [r"C:\c"]);
    }

    #[test]
    fn navigating_opens_ancestors_in_the_tree_and_never_closes_any() {
        let mut session = session(&[r"C:\a\b"]);
        session.open(at(r"D:\x\y"));
        let expanded = &session.tab().pane().expanded;
        for path in [r"C:\", r"C:\a", r"D:\", r"D:\x"] {
            assert!(expanded.contains(&at(path)), "{path}");
        }
        assert!(!expanded.contains(&at(r"D:\x\y")));
    }

    #[test]
    fn splitting_and_joining_keeps_the_active_side() {
        let mut session = session(&[r"C:\a"]);
        session.tab_mut().toggle_split();
        session.tab_mut().active_pane = 1;
        session.open(at(r"D:\"));
        let folders: Vec<_> =
            session.tab().panes.iter().map(|pane| pane.location.clone()).collect();
        assert_eq!(folders, [at(r"C:\a"), at(r"D:\")]);
        session.tab_mut().toggle_split();
        assert_eq!(paths(&session), [r"D:\"]);
        assert_eq!(session.tab().active_pane, 0);
    }

    #[test]
    fn going_up_selects_the_folder_just_left() {
        let mut session = session(&[r"C:\a\b\c"]);
        session.open(at(r"C:\a"));
        assert_eq!(session.tab().pane().memory.focused.as_deref(), Some("b"));
        session.open(at(r"D:\"));
        assert_eq!(session.tab().pane().memory.focused, None);
    }

    #[test]
    fn tabs_follow_a_renamed_folder() {
        let mut session = session(&[r"C:\old\a", r"D:\old"]);
        session.relocate(&at(r"C:\old"), &at(r"C:\new"));
        assert_eq!(paths(&session), [r"C:\new\a", r"D:\old"]);
        assert!(session.tabs()[0].panes[0].expanded.contains(&at(r"C:\new")));
        assert!(!session.tabs()[0].panes[0].expanded.contains(&at(r"C:\old")));
    }

    #[test]
    fn each_tab_has_its_own_tree() {
        let mut session = session(&[r"C:\a\b", r"D:\x\y"]);
        assert!(!session.tab().pane().expanded.contains(&at(r"C:\a")));
        session.tab_mut().pane_mut().expanded.insert(at(r"D:\z"));
        session.activate(0);
        assert!(!session.tab().pane().expanded.contains(&at(r"D:\z")));
    }

    #[test]
    fn locked_tabs_never_change_folder_or_close() {
        let mut session = session(&[r"C:\a", r"D:\"]);
        session.activate(0);
        session.open(at(r"C:\a\b"));
        session.tab_mut().locked = true;

        assert_eq!(session.open(at(r"C:\c")), Opened::NewTab);
        assert_eq!(paths(&session), [r"C:\a\b", r"C:\c", r"D:\"]);
        session.activate(0);
        assert_eq!(session.up(), Opened::NewTab);
        session.activate(0);
        assert_eq!(session.step(Step::Back), Opened::NewTab);
        assert_eq!(paths(&session)[0], r"C:\a\b");
        // There is nothing ahead, so nothing should happen.
        session.activate(0);
        assert_eq!(session.step(Step::Forward), Opened::SameTab);
        assert!(!session.close(0));
        session.tab_mut().locked = false;
        assert!(session.close(0));
    }

    #[test]
    fn closing_keeps_the_right_tab_active() {
        let mut session = session(&[r"C:\a", r"C:\b", r"C:\c"]);
        session.activate(1);
        session.close(0);
        assert_eq!((session.active_index(), paths(&session)), (0, vec![r"C:\b", r"C:\c"]));
        session.activate(1);
        session.close(1);
        assert_eq!(session.active_index(), 0);
        assert!(!session.close(0), "the last tab must stay");
    }

    #[test]
    fn closed_tabs_return_to_their_place_with_their_tree() {
        let mut session = session(&[r"C:\a", r"C:\b", r"C:\c"]);
        session.tab_at_mut(1).unwrap().panes[0].expanded.insert(at(r"C:\b\open"));
        session.close(1);
        assert!(session.undo_close());
        assert_eq!((session.active_index(), paths(&session)), (1, vec![r"C:\a", r"C:\b", r"C:\c"]));
        assert!(session.tab().pane().expanded.contains(&at(r"C:\b\open")));
        assert!(!session.undo_close());
    }

    #[test]
    fn moving_tabs_keeps_the_active_one() {
        for (from, to) in [(0, 2), (2, 0), (1, 2), (0, 1), (1, 0)] {
            for active in 0..3 {
                let mut session = session(&[r"C:\a", r"C:\b", r"C:\c"]);
                session.activate(active);
                let before = session.tab().clone();
                session.move_tab(from, to);
                assert_eq!(session.tab(), &before, "{from} to {to}, {active} active");
            }
        }
    }

    #[test]
    fn splitting_and_joining() {
        let mut session = session(&[r"C:\a"]);
        session.tab_mut().toggle_split();
        session.tab_mut().active_pane = 1;
        session.open(at(r"D:\"));
        assert_eq!(session.tab().panes[0].location, at(r"C:\a"));
        session.tab_mut().toggle_split();
        assert_eq!(paths(&session), [r"D:\"]);
    }

    #[test]
    fn damaged_state_is_repaired() {
        let mut damaged = session(&[r"C:\a", r"C:\b"]);
        damaged.active = 9;
        damaged.tabs[0].active_pane = 5;
        damaged.tabs[1].panes.clear();
        let repaired = damaged.clone().repaired(Location::ThisPc);
        assert_eq!((repaired.active_index(), paths(&repaired)), (0, vec![r"C:\a"]));
        damaged.tabs.clear();
        assert_eq!(damaged.repaired(Location::ThisPc).tab().pane().location, Location::ThisPc);
    }
}
