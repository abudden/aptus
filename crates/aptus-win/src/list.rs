//! The list of files on each side of a tab.

use aptus_core::command::Command;
use aptus_core::file_list::{
    Arrangement, Direction, Entry, FileList, GroupKind, Grouping, Row, SortKey, SortOrder,
};
use aptus_core::format;
use aptus_core::i18n::Text;
use aptus_core::location::Location;
use aptus_core::session::{Memory, Pane, View};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::core::PWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_UP};
use windows::Win32::UI::Shell::DefSubclassProc;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::{App, APP, ICON_CELL, WM_SKIP_HEADING};
use crate::drag::Spot;
use crate::io::Job;
use crate::shell;
use crate::tree_view::Tree;
use crate::win::{draw_text, position_of, send, HANDLED};

/// The columns, with the order each one sorts by.
pub const COLUMNS: [(Text, SortKey); 4] = [
    (Text::ColumnName, SortKey::Name),
    (Text::ColumnModified, SortKey::Modified),
    (Text::ColumnType, SortKey::Type),
    (Text::ColumnSize, SortKey::Size),
];
const NAME_COLUMN: usize = 0;
const SIZE_COLUMN: usize = 3;

/// One side's list control and what it is showing.
#[derive(Default)]
pub struct Side {
    pub list: Cell<HWND>,
    pub tree: Tree,
    shown: RefCell<Shown>,
    /// Set while the selection is being changed by the program, not the user.
    is_updating: Cell<bool>,
    /// Set while the right button is down beside a name.
    is_blank_click: Cell<bool>,
    /// The width of the list when its columns were last fitted to it.
    pub width: Cell<i32>,
}

#[derive(Default)]
struct Shown {
    location: Option<Location>,
    /// The entries as read, compared by address to see whether they changed.
    source: Option<Rc<Vec<Entry>>>,
    arrangement: Arrangement,
    view: View,
    files: FileList,
}

/// Figures for the status bar.
pub struct Summary {
    pub is_reading: bool,
    pub items: usize,
    pub selected: usize,
    pub selected_size: u64,
    pub has_selected_files: bool,
}

impl App {
    /// The side whose list control this is.
    pub fn side_of(&self, list: HWND) -> Option<usize> {
        self.sides.iter().position(|side| side.list.get() == list)
    }

    fn active_list(&self) -> HWND {
        self.sides[self.active_side()].list.get()
    }

    // ----- Showing a folder -----

    /// Makes one side's list match its pane, doing nothing if it already does.
    pub fn show_side(&self, index: usize, pane: &Pane) {
        let side = &self.sides[index];
        let arrangement = Arrangement {
            sort: pane.sort,
            // Headings are rows, so they need the details view.
            grouping: if pane.view == View::Details { pane.grouping } else { Grouping::None },
            show_hidden: self.layout.borrow().show_hidden,
            filter: pane.filter.clone(),
        };
        let source = self.entries_of(&pane.location);
        let is_same = {
            let shown = side.shown.borrow();
            let same_source = match (&shown.source, &source) {
                (Some(old), Some(new)) => Rc::ptr_eq(old, new),
                (None, None) => true,
                _ => false,
            };
            (shown.location.as_ref() == Some(&pane.location))
                && same_source
                && (shown.arrangement == arrangement)
                && (shown.view == pane.view)
        };
        if is_same {
            return;
        }
        // Refreshing must not scroll away from what the user is looking at.
        let is_arrival = {
            let shown = side.shown.borrow();
            (shown.location.as_ref() != Some(&pane.location)) || shown.source.is_none()
        };
        let entries = source.as_ref().map_or(Vec::new(), |entries| entries.to_vec());
        let files = FileList::new(entries, &arrangement);
        let count = files.row_count();
        let list = side.list.get();
        side.is_updating.set(true);
        side.shown.replace(Shown {
            location: Some(pane.location.clone()),
            source,
            arrangement,
            view: pane.view,
            files,
        });
        // Avoid showing the steps in between.
        send(list, WM_SETREDRAW, 0, 0);
        self.set_row_state(list, usize::MAX, 0);
        let view = if pane.view == View::Details { LV_VIEW_DETAILS } else { LV_VIEW_ICON };
        if send(list, LVM_GETVIEW, 0, 0) != (view as isize) {
            send(list, LVM_SETVIEW, view as usize, 0);
        }
        send(list, LVM_SETITEMCOUNT, count, 0);
        self.fit_columns(index);
        self.recall(index, &pane.memory, is_arrival);
        side.is_updating.set(false);
        send(list, WM_SETREDRAW, 1, 0);
        // SAFETY: the list is a live child of our window.
        let _ = unsafe { InvalidateRect(Some(list), None, false) };
    }

    /// Records the selection and scroll position of the visible tab, so that
    /// they can be restored after the lists have shown something else.
    pub fn remember(&self) {
        let mut memories = Vec::new();
        for (index, side) in self.sides.iter().enumerate() {
            let shown = side.shown.borrow();
            // While a folder is still being read there is nothing to remember.
            let (Some(location), Some(_)) = (&shown.location, &shown.source) else {
                continue;
            };
            let list = side.list.get();
            let name = |row: usize| shown.files.entry_at(row).map(|entry| entry.name.clone());
            let focused = send(list, LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as isize);
            let memory = Memory {
                selected: self.selected_rows(index).into_iter().filter_map(name).collect(),
                focused: usize::try_from(focused).ok().and_then(name),
                top_row: send(list, LVM_GETTOPINDEX, 0, 0) as usize,
                scroll: scroll_position(list, shown.view),
            };
            memories.push((index, location.clone(), memory));
        }
        let mut session = self.session.borrow_mut();
        for (index, location, memory) in memories {
            let pane = session.tab_mut().panes.get_mut(index);
            if let Some(pane) = pane.filter(|pane| pane.location == location) {
                pane.memory = memory;
            }
        }
    }

    /// Restores a selection and scroll position.
    fn recall(&self, index: usize, memory: &Memory, is_arrival: bool) {
        let side = &self.sides[index];
        let list = side.list.get();
        let (count, selected, focused) = {
            let shown = side.shown.borrow();
            let is_this_pc = shown.location == Some(Location::ThisPc);
            let row_of = |name: &String| {
                // Drives are remembered by path after going up from one.
                let drive =
                    is_this_pc.then(|| self.drive_name(&Location::from_text(name))).flatten();
                shown.files.row_of(drive.as_ref().unwrap_or(name))
            };
            // Looking up very many names one at a time would be slow.
            const MOST: usize = 2_000;
            let selected: Vec<usize> =
                memory.selected.iter().take(MOST).filter_map(row_of).collect();
            let focused = memory
                .focused
                .as_ref()
                .and_then(row_of)
                .or_else(|| shown.files.nearest_entry_row(0, Direction::Down));
            (shown.files.row_count(), selected, focused)
        };
        // Scroll to the end first, so that the wanted row ends up at the top.
        let view = side.shown.borrow().view;
        if view == View::LargeIcons {
            let distance = memory.scroll - scroll_position(list, view);
            send(list, LVM_SCROLL, 0, distance as isize);
        } else if count > 0 {
            send(list, LVM_ENSUREVISIBLE, count - 1, 0);
            send(list, LVM_ENSUREVISIBLE, memory.top_row.min(count - 1), 0);
        }
        for row in selected {
            self.set_row_state(list, row, LVIS_SELECTED.0);
        }
        if let Some(row) = focused {
            self.add_row_state(list, row, LVIS_FOCUSED.0);
            if is_arrival && (memory.top_row == 0) && (memory.scroll == 0) {
                send(list, LVM_ENSUREVISIBLE, row, 0);
            }
        }
    }

    /// Replaces a row's selection and focus; `usize::MAX` means every row.
    fn set_row_state(&self, list: HWND, row: usize, state: u32) {
        self.change_row_state(list, row, state, LVIS_SELECTED.0 | LVIS_FOCUSED.0);
    }

    fn add_row_state(&self, list: HWND, row: usize, state: u32) {
        self.change_row_state(list, row, state, state);
    }

    fn change_row_state(&self, list: HWND, row: usize, state: u32, mask: u32) {
        let item = LVITEMW {
            stateMask: LIST_VIEW_ITEM_STATE_FLAGS(mask),
            state: LIST_VIEW_ITEM_STATE_FLAGS(state),
            ..Default::default()
        };
        send(list, LVM_SETITEMSTATE, row, &item as *const _ as isize);
    }

    /// The names shown on one side, in order.
    pub fn shown_names(&self, index: usize) -> Vec<String> {
        let shown = self.sides[index].shown.borrow();
        let rows = 0..shown.files.row_count();
        rows.filter_map(|row| shown.files.entry_at(row)).map(|entry| entry.name.clone()).collect()
    }

    /// The number of rows on one side, including headings.
    pub fn row_count(&self, index: usize) -> usize {
        self.sides[index].shown.borrow().files.row_count()
    }

    /// Selects exactly these names on the active side.
    pub fn select_names(&self, names: &[&str]) {
        let index = self.active_side();
        let list = self.sides[index].list.get();
        let rows: Vec<usize> = {
            let shown = self.sides[index].shown.borrow();
            names.iter().filter_map(|name| shown.files.row_of(name)).collect()
        };
        self.set_row_state(list, usize::MAX, 0);
        for row in rows {
            self.add_row_state(list, row, LVIS_SELECTED.0 | LVIS_FOCUSED.0);
            send(list, LVM_ENSUREVISIBLE, row, 0);
        }
    }

    /// Selects nothing on one side.
    fn select_none_of(&self, index: usize) {
        self.set_row_state(self.sides[index].list.get(), usize::MAX, 0);
    }

    /// Whether a point in a list is on the row of a file that is not selected,
    /// but to the right of its name.
    ///
    /// Right-clicking there opens the menu of the folder, which would be hard
    /// to reach in a full list otherwise.
    pub fn is_beside_name(&self, index: usize, point: POINT) -> bool {
        let list = self.sides[index].list.get();
        let (entry, folder) = {
            let mut hit = LVHITTESTINFO { pt: point, ..Default::default() };
            let row = send(list, LVM_HITTEST, 0, &mut hit as *mut _ as isize);
            let shown = self.sides[index].shown.borrow();
            let is_details = shown.view == View::Details;
            let Some(row) = usize::try_from(row).ok().filter(|_| is_details) else {
                return false;
            };
            if send(list, LVM_GETITEMSTATE, row, LVIS_SELECTED.0 as isize) != 0 {
                return false;
            }
            (shown.files.entry_at(row).cloned(), shown.location.clone())
        };
        let Some((entry, folder)) = entry.zip(folder) else {
            return false;
        };
        let name = self.cell_text(index, &folder, &entry, NAME_COLUMN);
        // The list may have been scrolled sideways.
        let mut area = RECT { left: LVIR_LABEL as i32, ..Default::default() };
        send(list, LVM_GETITEMRECT, 0, &mut area as *mut _ as isize);
        point.x > (area.left + self.text_width(&name) + self.scale(12))
    }

    pub fn select_all(&self) {
        self.add_row_state(self.active_list(), usize::MAX, LVIS_SELECTED.0);
    }

    // ----- Columns -----

    /// Sets the column widths, making the name column wide enough for the
    /// longest name unless the user has chosen a width.
    pub fn fit_columns(&self, index: usize) {
        let list = self.sides[index].list.get();
        let widths = self.layout.borrow().columns;
        let others: i32 = widths[1..].iter().map(|width| self.scale(*width)).sum();
        for (column, width) in widths.iter().enumerate().skip(1) {
            send(list, LVM_SETCOLUMNWIDTH, column, self.scale(*width) as isize);
        }
        let name_width = if widths[NAME_COLUMN] > 0 {
            self.scale(widths[NAME_COLUMN])
        } else {
            let area = self.list_area(index);
            // SAFETY: the call has no memory safety requirements.
            let scroll_bar = unsafe { GetSystemMetrics(SM_CXVSCROLL) };
            let available = area.right - area.left - others - scroll_bar;
            let needed = self.longest_name_width(index) + self.scale(34);
            needed.min(available).max(self.scale(140))
        };
        send(list, LVM_SETCOLUMNWIDTH, NAME_COLUMN, name_width as isize);
    }

    fn longest_name_width(&self, index: usize) -> i32 {
        /// Measuring every name would be slow in a large folder, so measure
        /// only those with the most letters.
        const MEASURED: usize = 40;
        let shown = self.sides[index].shown.borrow();
        let count = shown.files.row_count();
        let mut names: Vec<&str> = (0..count)
            .filter_map(|row| shown.files.entry_at(row))
            .map(|entry| entry.name.as_str())
            .collect();
        if names.len() > MEASURED {
            names.select_nth_unstable_by_key(MEASURED, |name| std::cmp::Reverse(name.len()));
            names.truncate(MEASURED);
        }
        names.iter().map(|name| self.text_width(name)).max().unwrap_or(0)
    }

    /// Saves the widths after the user has changed a column.
    fn column_was_resized(&self, list: HWND, column: usize) {
        let width = send(list, LVM_GETCOLUMNWIDTH, column, 0) as i32;
        let standard = ((width * 96) / (self.dpi.get() as i32)).max(20);
        if let Some(saved) = self.layout.borrow_mut().columns.get_mut(column) {
            *saved = standard;
        }
        self.save_soon();
        for side in 0..self.sides.len() {
            self.fit_columns(side);
        }
    }

    /// Goes back to making the name column as wide as the longest name.
    fn fit_name_column(&self) {
        self.layout.borrow_mut().columns[NAME_COLUMN] = 0;
        self.save_soon();
        for side in 0..self.sides.len() {
            self.fit_columns(side);
        }
    }

    // ----- What is selected -----

    fn selected_rows(&self, index: usize) -> Vec<usize> {
        let list = self.sides[index].list.get();
        let next = |after: usize| {
            usize::try_from(send(list, LVM_GETNEXTITEM, after, LVNI_SELECTED as isize)).ok()
        };
        std::iter::successors(next(usize::MAX), |row| next(*row)).collect()
    }

    /// The selected files and folders on the active side.
    pub fn selection(&self) -> Vec<(Location, Entry)> {
        if let Some(target) = self.tree_target() {
            return vec![target];
        }
        let index = self.active_side();
        let rows = self.selected_rows(index);
        let shown = self.sides[index].shown.borrow();
        let Some(folder) = &shown.location else {
            return Vec::new();
        };
        rows.into_iter()
            .filter_map(|row| shown.files.entry_at(row))
            .map(|entry| (self.target_of(folder, entry), entry.clone()))
            .collect()
    }

    pub fn summary(&self) -> Summary {
        let index = self.active_side();
        let count = send(self.active_list(), LVM_GETSELECTEDCOUNT, 0, 0);
        let rows = if count > 0 { self.selected_rows(index) } else { Vec::new() };
        let shown = self.sides[index].shown.borrow();
        let is_reading = shown.source.is_none()
            && shown.location.as_ref().is_some_and(|location| self.failure_of(location).is_none());
        Summary {
            is_reading,
            items: shown.files.entry_count(),
            selected: rows.len(),
            has_selected_files: rows
                .iter()
                .filter_map(|row| shown.files.entry_at(*row))
                .any(|entry| !entry.is_folder),
            selected_size: rows
                .iter()
                .filter_map(|row| shown.files.entry_at(*row))
                .map(|entry| entry.size)
                .sum(),
        }
    }

    // ----- Positions -----

    /// Converts an area of a control to coordinates of the window.
    pub fn to_window(&self, control: HWND, area: RECT) -> RECT {
        let mut origin = POINT::default();
        // SAFETY: the control is ours and the point is live.
        unsafe {
            let _ = ClientToScreen(control, &mut origin);
            let _ = ScreenToClient(self.window.get(), &mut origin);
        }
        RECT {
            left: area.left + origin.x,
            right: area.right + origin.x,
            top: area.top + origin.y,
            bottom: area.bottom + origin.y,
        }
    }

    /// Converts a point on the screen to one in a control, if it is visible
    /// and the point is inside it.
    pub fn inside(&self, control: HWND, position: POINT) -> Option<POINT> {
        let (mut inside, mut client) = (position, RECT::default());
        // SAFETY: the control is ours, and the point and rectangle are live.
        let is_visible = unsafe {
            let _ = ScreenToClient(control, &mut inside);
            let _ = GetClientRect(control, &mut client);
            IsWindowVisible(control).as_bool()
        };
        let is_inside = (inside.x >= 0)
            && (inside.y >= 0)
            && (inside.x < client.right)
            && (inside.y < client.bottom);
        (is_visible && is_inside).then_some(inside)
    }

    /// Where the box for renaming a file goes, in the window.
    pub fn list_name_area(&self, name: &str) -> Option<RECT> {
        let index = self.active_side();
        let list = self.sides[index].list.get();
        let row = self.sides[index].shown.borrow().files.row_of(name)?;
        send(list, LVM_ENSUREVISIBLE, row, 0);
        let mut area = RECT { left: LVIR_LABEL as i32, ..Default::default() };
        send(list, LVM_GETITEMRECT, row, &mut area as *mut _ as isize);
        let width = self.text_width(name) + self.scale(40);
        area.right = area.right.max(area.left + width);
        if self.sides[index].shown.borrow().view == View::LargeIcons {
            // The name may be on two lines, but the box has one.
            area.bottom = area.top + self.scale(20);
        }
        Some(self.to_window(list, area))
    }

    /// If a point on the screen is in this side's list, the row of the folder
    /// there, or `Some(None)` for anywhere else in the list.
    pub fn list_row_at(&self, index: usize, position: POINT) -> Option<Option<usize>> {
        let list = self.sides[index].list.get();
        let inside = self.inside(list, position)?;
        let mut hit = LVHITTESTINFO { pt: inside, ..Default::default() };
        let row = send(list, LVM_HITTEST, 0, &mut hit as *mut _ as isize);
        let row = usize::try_from(row).ok();
        Some(row.filter(|row| self.folder_on_row(index, *row).is_some()))
    }

    /// The folder on a row, if it is one.
    pub fn folder_on_row(&self, index: usize, row: usize) -> Option<Location> {
        let shown = self.sides[index].shown.borrow();
        let entry = shown.files.entry_at(row).filter(|entry| entry.is_folder)?;
        Some(self.target_of(shown.location.as_ref()?, entry))
    }

    /// Scrolls a list or tree when something is dragged near its edge.
    pub fn scroll_for_drag(&self, position: POINT) {
        for side in &self.sides {
            for control in [side.list.get(), side.tree.control.get()] {
                let Some(inside) = self.inside(control, position) else {
                    continue;
                };
                let mut client = RECT::default();
                // SAFETY: the control is ours and the rectangle is live.
                let _ = unsafe { GetClientRect(control, &mut client) };
                let (edge, step) = (self.scale(24), self.scale(18) as isize);
                if inside.y < edge {
                    send(control, LVM_SCROLL, 0, -step);
                } else if inside.y > (client.bottom - edge) {
                    send(control, LVM_SCROLL, 0, step);
                }
            }
        }
    }

    // ----- Messages from the control -----

    pub unsafe fn list_notified(&self, index: usize, lparam: LPARAM) -> LRESULT {
        let code = (*(lparam.0 as *const NMHDR)).code;
        match code {
            LVN_GETDISPINFOW => self.fill_row(index, &mut *(lparam.0 as *mut NMLVDISPINFOW)),
            LVN_GETINFOTIPW => self.fill_tip(index, &*(lparam.0 as *const NMLVGETINFOTIPW)),
            LVN_ODFINDITEMW => return self.find_typed(index, lparam),
            NM_CUSTOMDRAW => {
                let draw = &mut *(lparam.0 as *mut NMLVCUSTOMDRAW);
                return LRESULT(self.custom_draw(index, draw) as isize);
            }
            LVN_COLUMNCLICK => {
                let clicked = std::ptr::read_unaligned(lparam.0 as *const NMLISTVIEW);
                if let Some((_, key)) = COLUMNS.get(clicked.iSubItem as usize) {
                    let key = *key;
                    self.activate_side(index);
                    self.change(|session| {
                        let pane = session.tab_mut().pane_mut();
                        pane.sort = pane.sort.clicked(key);
                    });
                }
            }
            LVN_ITEMCHANGED if (!self.sides[index].is_updating.get()) => {
                let change = std::ptr::read_unaligned(lparam.0 as *const NMLISTVIEW);
                let gained = change.uNewState & (!change.uOldState);
                let wanted = LVIS_FOCUSED.0 | LVIS_SELECTED.0;
                let is_heading = usize::try_from(change.iItem)
                    .is_ok_and(|row| self.sides[index].shown.borrow().files.is_heading(row));
                if is_heading && ((gained & wanted) != 0) {
                    let row = WPARAM(change.iItem as usize);
                    let window = Some(self.window.get());
                    let _ = PostMessageW(window, WM_SKIP_HEADING, row, LPARAM(index as isize));
                }
                self.repaint_chrome();
            }
            LVN_ODSTATECHANGED => self.repaint_chrome(),
            LVN_BEGINDRAG => {
                self.activate_side(index);
                let items: Vec<Location> =
                    self.selection().into_iter().map(|(location, _)| location).collect();
                self.start_drag(&items);
            }
            NM_SETFOCUS => self.activate_side(index),
            // Enter is handled as a shortcut, so this is always the mouse.
            NM_DBLCLK => self.run(Command::Open),
            _ => {}
        }
        HANDLED
    }

    /// Moves the selection from a heading to the next file in the direction
    /// the user was going.
    pub unsafe fn skip_heading(&self, index: usize, heading: usize) {
        let list = self.sides[index].list.get();
        // Focus and selection each cause a message, so only act on the first.
        let mask = (LVIS_FOCUSED.0 | LVIS_SELECTED.0) as isize;
        if send(list, LVM_GETITEMSTATE, heading, mask) == 0 {
            return;
        }
        let going_up = GetKeyState(VK_UP.0 as i32) < 0;
        let direction = if going_up { Direction::Up } else { Direction::Down };
        self.set_row_state(list, heading, 0);
        let target = self.sides[index].shown.borrow().files.nearest_entry_row(heading, direction);
        if let Some(target) = target {
            self.set_row_state(list, target, LVIS_FOCUSED.0 | LVIS_SELECTED.0);
            send(list, LVM_ENSUREVISIBLE, target, 0);
        }
    }

    /// Answers the control's request to find a name by its first letters.
    unsafe fn find_typed(&self, index: usize, lparam: LPARAM) -> LRESULT {
        let request = std::ptr::read_unaligned(lparam.0 as *const NMLVFINDITEMW);
        let is_text = (request.lvfi.flags.0 & (LVFI_STRING.0 | LVFI_PARTIAL.0)) != 0;
        if (!is_text) || request.lvfi.psz.is_null() {
            return LRESULT(-1);
        }
        let prefix = request.lvfi.psz.to_string().unwrap_or_default();
        let start = usize::try_from(request.iStart).unwrap_or(0);
        let found = self.sides[index].shown.borrow().files.find_prefix(&prefix, start);
        LRESULT(found.map_or(-1, |row| row as isize))
    }

    /// Supplies the text and icon of a row that is about to be drawn.
    unsafe fn fill_row(&self, index: usize, info: &mut NMLVDISPINFOW) {
        let item = &mut info.item;
        // Copy what is needed, so that nothing is borrowed during the lookups.
        let (entry, folder) = {
            let shown = self.sides[index].shown.borrow();
            let entry = shown.files.entry_at(item.iItem as usize).cloned();
            (entry, shown.location.clone())
        };
        let Some((entry, folder)) = entry.zip(folder) else {
            item.iImage = I_IMAGENONE;
            write_text("", item.pszText, item.cchTextMax as usize);
            return;
        };
        if item.mask.contains(LVIF_STATE) {
            let target = self.target_of(&folder, &entry);
            if self.cut.borrow().contains(&target) {
                item.state.0 |= LVIS_CUT.0;
            }
        }
        if item.mask.contains(LVIF_IMAGE) {
            item.iImage = self.icon_of(&folder, &entry);
        }
        if item.mask.contains(LVIF_TEXT) && (item.cchTextMax > 0) {
            let text = self.cell_text(index, &folder, &entry, item.iSubItem as usize);
            write_text(&text, item.pszText, item.cchTextMax as usize);
        }
    }

    fn cell_text(&self, index: usize, folder: &Location, entry: &Entry, column: usize) -> String {
        match COLUMNS.get(column).map(|(_, key)| *key) {
            Some(SortKey::Name) => {
                let list = self.sides[index].list.get();
                if self.sides[index].shown.borrow().view == View::LargeIcons {
                    // Windows shows up to two lines below each icon.
                    let available = self.scale(ICON_CELL.0) - self.scale(12);
                    let fits = |text: &str| self.text_width(text) <= available;
                    let fits_on_two = |text: &str| format::fits_on_lines(text, 2, &fits);
                    return format::shorten_name(&entry.name, &fits_on_two);
                }
                let width = send(list, LVM_GETCOLUMNWIDTH, NAME_COLUMN, 0) as i32;
                let available = width - self.scale(28);
                format::shorten_name(&entry.name, &|text| self.text_width(text) <= available)
            }
            Some(SortKey::Modified) => entry.modified.map_or(String::new(), shell::format_date),
            Some(SortKey::Type) if (*folder == Location::ThisPc) => self.drive_type(entry),
            Some(SortKey::Type) => self.types.get(entry).description,
            Some(SortKey::Size) if (!entry.is_folder) => format::size(entry.size),
            _ => String::new(),
        }
    }

    /// Shows the full name when the column is too narrow for it.
    unsafe fn fill_tip(&self, index: usize, tip: &NMLVGETINFOTIPW) {
        let entry = {
            let shown = self.sides[index].shown.borrow();
            shown.files.entry_at(tip.iItem as usize).cloned().zip(shown.location.clone())
        };
        let Some((entry, folder)) = entry else {
            return;
        };
        let is_shortened = self.cell_text(index, &folder, &entry, NAME_COLUMN) != entry.name;
        let text = if is_shortened { entry.name.as_str() } else { "" };
        write_text(text, tip.pszText, tip.cchTextMax as usize);
    }

    /// The icon for an entry.  Programs and shortcuts show a general icon
    /// until their own has been read.
    fn icon_of(&self, folder: &Location, entry: &Entry) -> i32 {
        let target = self.target_of(folder, entry);
        let is_special = (*folder == Location::ThisPc) || shell::has_own_icon(entry);
        let path = target.as_path().filter(|_| is_special);
        if let Some(path) = path {
            if let Some(icon) = self.icons.borrow().get(path) {
                return icon.unwrap_or(self.types.get(entry).icon);
            }
            self.icons.borrow_mut().insert(path.to_string(), None);
            self.io().start(Job::Icon(path.to_string()));
        }
        self.types.get(entry).icon
    }

    // ----- Drawing -----

    fn heading_text(&self, kind: &GroupKind, count: usize) -> String {
        let count = format::count(count as u64);
        let extension = match kind {
            GroupKind::Extension(extension) => extension.to_uppercase(),
            _ => String::new(),
        };
        let text = match kind {
            GroupKind::Folders => Text::GroupFolders,
            GroupKind::WithoutExtension => Text::GroupPlain,
            GroupKind::Extension(_) => Text::GroupExtension,
        };
        self.translations.format(text, &[("extension", &extension), ("count", &count)])
    }

    /// Draws group headings; Windows draws ordinary rows.
    unsafe fn custom_draw(&self, index: usize, draw: &mut NMLVCUSTOMDRAW) -> u32 {
        if draw.nmcd.dwDrawStage == CDDS_PREPAINT {
            return CDRF_NOTIFYITEMDRAW;
        }
        let row = draw.nmcd.dwItemSpec;
        if draw.nmcd.dwDrawStage == CDDS_ITEMPOSTPAINT {
            self.draw_row_overlay(index, row, draw.nmcd.hdc);
            return CDRF_DODEFAULT;
        }
        if draw.nmcd.dwDrawStage != CDDS_ITEMPREPAINT {
            return CDRF_DODEFAULT;
        }
        let text = match self.sides[index].shown.borrow().files.row(row) {
            Some(Row::Heading { kind, count }) => self.heading_text(kind, *count),
            _ => {
                // Show which folder a drop would go into.
                if *self.dragging.spot.borrow() == Some(Spot::List(index, Some(row))) {
                    draw.clrTextBk = self.theme().colours.selection;
                }
                return CDRF_NOTIFYPOSTPAINT;
            }
        };
        let (theme, fonts) = (self.theme(), self.fonts());
        let list = self.sides[index].list.get();
        // `left` says which rectangle is wanted before the call.
        let mut area = RECT { left: LVIR_BOUNDS as i32, ..Default::default() };
        send(list, LVM_GETITEMRECT, row, &mut area as *mut _ as isize);
        let mut client = RECT::default();
        let _ = GetClientRect(list, &mut client);
        area.right = client.right;
        FillRect(draw.nmcd.hdc, &area, theme.background);
        let line = RECT { top: area.bottom - 1, ..area };
        FillRect(draw.nmcd.hdc, &line, theme.line);
        area.left += self.scale(6);
        let format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
        draw_text(draw.nmcd.hdc, &text, fonts.bold, theme.colours.heading, area, format);
        CDRF_SKIPDEFAULT
    }

    /// Adds a picture from another program to the icon that Windows has drawn.
    unsafe fn draw_row_overlay(&self, index: usize, row: usize, dc: HDC) {
        let (path, is_large) = {
            let shown = self.sides[index].shown.borrow();
            let entry = shown.files.entry_at(row);
            let folder = shown.location.as_ref().filter(|folder| **folder != Location::ThisPc);
            let path = folder.zip(entry).map(|(folder, entry)| folder.child(&entry.name));
            (path, shown.view == View::LargeIcons)
        };
        let Some(path) = path.as_ref().and_then(Location::as_path) else {
            return;
        };
        let list = self.sides[index].list.get();
        let mut area = RECT { left: LVIR_ICON as i32, ..Default::default() };
        send(list, LVM_GETITEMRECT, row, &mut area as *mut _ as isize);
        // The rectangle can be larger than the icon, which is at its centre.
        let kind = if is_large { LVSIL_NORMAL } else { LVSIL_SMALL };
        let images = HIMAGELIST(send(list, LVM_GETIMAGELIST, kind as usize, 0));
        let (mut width, mut height) = (0, 0);
        let _ = ImageList_GetIconSize(images, Some(&mut width), Some(&mut height));
        let left = (area.left + area.right - width) / 2;
        let top = (area.top + area.bottom - height) / 2;
        let icon = RECT { left, top, right: left + width, bottom: top + height };
        self.draw_overlay(dc, path, icon, is_large);
    }

    /// Draws the column headers, which have no reliable dark appearance.
    unsafe fn custom_draw_header(&self, index: usize, draw: &NMCUSTOMDRAW) -> u32 {
        let theme = self.theme();
        if draw.dwDrawStage == CDDS_PREPAINT {
            return CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT;
        }
        if draw.dwDrawStage == CDDS_POSTPAINT {
            // Windows fills the space beyond the last column in its own colour
            // after drawing the items, so cover that at the end.
            let mut area = RECT::default();
            let _ = GetClientRect(draw.hdr.hwndFrom, &mut area);
            let mut last = RECT::default();
            let last_column = COLUMNS.len() - 1;
            send(draw.hdr.hwndFrom, HDM_GETITEMRECT, last_column, &mut last as *mut _ as isize);
            area.left = last.right;
            FillRect(draw.hdc, &area, theme.background);
            return CDRF_DODEFAULT;
        }
        let column = COLUMNS.get(draw.dwItemSpec).filter(|_| draw.dwDrawStage == CDDS_ITEMPREPAINT);
        let Some((text, key)) = column else {
            return CDRF_DODEFAULT;
        };
        let mut area = draw.rc;
        FillRect(draw.hdc, &area, theme.background);
        FillRect(draw.hdc, &RECT { left: area.right - 1, ..area }, theme.line);
        FillRect(draw.hdc, &RECT { top: area.bottom - 1, ..area }, theme.line);
        let order: SortOrder = self.sides[index].shown.borrow().arrangement.sort;
        if order.key == *key {
            // A small arrow at the top centre, as Windows draws it.
            let (x, y, size) = ((area.left + area.right) / 2, area.top + 1, self.scale(3));
            let (tip, base) = if order.descending { (y + size, y) } else { (y, y + size) };
            let arrow = [(x - size, base), (x, tip), (x + size + 1, base)];
            self.draw_lines(draw.hdc, &arrow, theme.colours.faint_text, 1);
        }
        area.left += self.scale(6);
        area.right -= self.scale(6);
        let alignment = if draw.dwItemSpec == SIZE_COLUMN { DT_RIGHT } else { DT_LEFT };
        let format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS | alignment;
        let text = self.translations.get(*text);
        let font = self.fonts().regular;
        draw_text(draw.hdc, text, font, theme.colours.faint_text, area, format);
        CDRF_SKIPDEFAULT
    }

    // ----- Right-click menus -----

    pub unsafe fn list_menu(&self, index: usize, mut position: POINT) {
        self.activate_side(index);
        let list = self.sides[index].list.get();
        // The keyboard's menu key gives no position, so use the focused row.
        if (position.x == -1) && (position.y == -1) {
            let row = send(list, LVM_GETNEXTITEM, usize::MAX, LVNI_FOCUSED as isize).max(0);
            let mut area = RECT { left: LVIR_LABEL as i32, ..Default::default() };
            send(list, LVM_GETITEMRECT, row as usize, &mut area as *mut _ as isize);
            position = POINT { x: area.left + self.scale(40), y: area.bottom };
            let _ = ClientToScreen(list, &mut position);
        }
        // Commands that open a folder in another program use the one chosen.
        let folder = match self.selection().as_slice() {
            [(location, entry)] if entry.is_folder => Some(location.clone()),
            _ => None,
        };
        self.menu_folder.replace(folder);
        self.show_context_menu(position);
        self.menu_folder.replace(None);
    }
}

/// How far a view of icons has been scrolled down.
fn scroll_position(list: HWND, view: View) -> i32 {
    let mut origin = POINT::default();
    if view == View::LargeIcons {
        send(list, LVM_GETORIGIN, 0, &mut origin as *mut _ as isize);
    }
    origin.y
}

/// Copies text into a fixed-size buffer supplied by Windows.
pub unsafe fn write_text(text: &str, target: PWSTR, capacity: usize) {
    if target.is_null() || (capacity == 0) {
        return;
    }
    let mut length = 0;
    for unit in text.encode_utf16().take(capacity - 1) {
        target.0.add(length).write(unit);
        length += 1;
    }
    target.0.add(length).write(0);
}

/// Handles messages for a list before the control itself does.  The column
/// headers send their messages to the list, not to the main window.
pub unsafe extern "system" fn list_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    index: usize,
) -> LRESULT {
    let Some(app) = APP.get() else {
        return DefSubclassProc(window, message, wparam, lparam);
    };
    match message {
        WM_RBUTTONDOWN if app.is_beside_name(index, position_of(lparam)) => {
            // Act as though the click were below the files, by leaving the
            // control out of it.
            app.sides[index].is_blank_click.set(true);
            let _ = SetFocus(Some(window));
            app.select_none_of(index);
            return HANDLED;
        }
        WM_RBUTTONUP if app.sides[index].is_blank_click.take() => {
            let mut position = position_of(lparam);
            let _ = ClientToScreen(window, &mut position);
            app.list_menu(index, position);
            return HANDLED;
        }
        WM_NOTIFY => {
            let header = &*(lparam.0 as *const NMHDR);
            if header.code == NM_CUSTOMDRAW {
                let draw = &*(lparam.0 as *const NMCUSTOMDRAW);
                return LRESULT(app.custom_draw_header(index, draw) as isize);
            }
            if header.code == HDN_DIVIDERDBLCLICKW {
                let column = std::ptr::read_unaligned(lparam.0 as *const NMHEADERW).iItem as usize;
                if column == NAME_COLUMN {
                    app.fit_name_column();
                    return HANDLED;
                }
            }
            if header.code == HDN_ENDTRACKW {
                let column = std::ptr::read_unaligned(lparam.0 as *const NMHEADERW).iItem as usize;
                // Let the list take the new width before reading it.
                let result = DefSubclassProc(window, message, wparam, lparam);
                app.column_was_resized(window, column);
                return result;
            }
        }
        WM_MBUTTONDOWN => {
            // Select the folder under the pointer and open it in a new tab.
            let position = lparam.0 as usize;
            let _ =
                PostMessageW(Some(window), WM_LBUTTONDOWN, WPARAM(0), LPARAM(position as isize));
            let _ = PostMessageW(Some(window), WM_LBUTTONUP, WPARAM(0), LPARAM(position as isize));
            let command = Command::ALL.iter().position(|item| *item == Command::OpenInNewTab);
            let window = Some(app.window.get());
            let command = WPARAM(command.unwrap_or_default());
            let _ = PostMessageW(window, crate::app::WM_RUN_COMMAND, command, LPARAM(0));
            return HANDLED;
        }
        _ => {}
    }
    DefSubclassProc(window, message, wparam, lparam)
}
