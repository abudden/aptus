//! The directory tree on each side of a tab.
//!
//! The core works out the rows (see `aptus_core::tree`).  They are shown in a
//! virtual list, which brings scrolling and keyboard use with it.
//!
//! A click is turned into a folder once, when the button goes down.  Nothing
//! that happens afterwards can make it open a different one.

use aptus_core::command::Command;
use aptus_core::file_list::Entry;
use aptus_core::listings::Subfolder;
use aptus_core::location::Location;
use aptus_core::session::Pane;
use aptus_core::tree::{self, NodeState, TreeRow};
use std::cell::{Cell, RefCell};
use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::SystemServices::MK_LBUTTON;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::{App, APP};
use crate::chrome::contains;
use crate::drag::Spot;
use crate::io::Job;
use crate::shell::TypeCache;
use crate::win::{draw_text, position_of, send, HANDLED};

/// How far each level is indented, on a standard screen.
const INDENT: i32 = 13;
/// The space for the symbol that opens and closes a folder.
const SYMBOL_WIDTH: i32 = 16;

/// One side's tree control and what it is showing.
#[derive(Default)]
pub struct Tree {
    pub control: Cell<HWND>,
    rows: RefCell<Vec<TreeRow>>,
    /// The folder shown in the list beside it.
    current: RefCell<Option<Location>>,
    /// Set after going somewhere, until its row has been brought into view.
    /// The row may not exist yet if the folders above it are still being read.
    is_seeking: Cell<bool>,
    /// How many pinned folders are above the control, rather than in it.
    pub fixed_pins: Cell<usize>,
    /// The folder last clicked, for double-clicks.
    clicked: RefCell<Option<Location>>,
    /// The folder on which the button is being held, and where.
    pressed: RefCell<Option<(Location, POINT)>>,
}

impl App {
    /// The side whose tree control this is.
    pub fn tree_side_of(&self, control: HWND) -> Option<usize> {
        self.sides.iter().position(|side| side.tree.control.get() == control)
    }

    pub unsafe fn create_tree(&self, index: usize) -> Result<HWND> {
        let style = LVS_REPORT
            | LVS_OWNERDATA
            | LVS_SHAREIMAGELISTS
            | LVS_NOCOLUMNHEADER
            | LVS_SINGLESEL
            | LVS_SHOWSELALWAYS;
        let control = self.create_child(w!("SysListView32"), style)?;
        let extended = (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as usize;
        send(control, LVM_SETEXTENDEDLISTVIEWSTYLE, extended, extended as isize);
        // The rows are drawn here, but the list's icons set their height.
        send(control, LVM_SETIMAGELIST, LVSIL_SMALL as usize, TypeCache::image_list().0);
        let _ = SetWindowSubclass(control, Some(tree_procedure), 1, index);
        let column = LVCOLUMNW { mask: LVCF_WIDTH, cx: 100, ..Default::default() };
        send(control, LVM_INSERTCOLUMNW, 0, &column as *const _ as isize);
        Ok(control)
    }

    // ----- Contents -----

    /// Makes one side's tree match its pane.
    pub fn show_tree(&self, index: usize, pane: &Pane) {
        let tree = &self.sides[index].tree;
        let mut unread = Vec::new();
        let fixed = self.fixed_pins(index).len();
        tree.fixed_pins.set(fixed);
        let pinned: Vec<Location> =
            self.bookmarks.borrow().pinned.iter().skip(fixed).cloned().collect();
        let rows = {
            let listings = self.listings.borrow();
            let show_hidden = self.layout.borrow().show_hidden;
            // Hidden folders appear if they lead to the current one.
            let is_shown = |folder: &Subfolder| {
                (!folder.hidden) || show_hidden || pane.location.is_within(&folder.location)
            };
            let subfolders = |place: &Location| {
                let folders = listings.subfolders(place)?;
                let shown = folders.iter().filter(|folder| is_shown(folder));
                Some(shown.map(|folder| folder.location.clone()).collect())
            };
            let mut tops: Vec<Location> = self.places.borrow().clone();
            tops.push(Location::ThisPc);
            let rows = tree::rows(&pinned, &tops, &pane.expanded, &subfolders, &mut unread);
            unread.retain(|place| listings.is_unknown(place));
            rows
        };
        for place in unread {
            self.read(&place);
        }

        let has_moved = tree.current.borrow().as_ref() != Some(&pane.location);
        if has_moved {
            tree.current.replace(Some(pane.location.clone()));
            tree.is_seeking.set(true);
        }
        let control = tree.control.get();
        if *tree.rows.borrow() != rows {
            // Folders appearing above must not move what the user is looking
            // at, so note which row is at the top and put it back there.
            let top = send(control, LVM_GETTOPINDEX, 0, 0) as usize;
            let anchor = tree.rows.borrow().get(top).cloned();
            let new_top = anchor.and_then(|anchor| {
                rows.iter().position(|row| {
                    (row.location == anchor.location) && (row.depth == anchor.depth)
                })
            });
            let count = rows.len();
            tree.rows.replace(rows);
            // Keep the scroll position, which would otherwise be reset.
            let flags = (LVSICF_NOSCROLL | LVSICF_NOINVALIDATEALL) as isize;
            send(control, LVM_SETITEMCOUNT, count, flags);
            self.fit_tree_column(index);
            if let Some(new_top) = new_top {
                self.scroll_tree_to(control, new_top);
            }
        }
        // SAFETY: the control is ours.
        let _ = unsafe { InvalidateRect(Some(control), None, false) };
    }

    /// Scrolls so that a row is at the top, as far as possible.
    fn scroll_tree_to(&self, control: HWND, row: usize) {
        let top = send(control, LVM_GETTOPINDEX, 0, 0);
        let mut area = RECT::default();
        send(control, LVM_GETITEMRECT, 0, &mut area as *mut _ as isize);
        let height = (area.bottom - area.top) as isize;
        send(control, LVM_SCROLL, 0, ((row as isize) - top) * height);
    }

    /// Brings the current folder into view, once its row exists.  The control
    /// must already have its size.
    pub fn seek_current(&self, index: usize) {
        let tree = &self.sides[index].tree;
        if !tree.is_seeking.get() {
            return;
        }
        let control = tree.control.get();
        let matches: Vec<usize> = {
            let (rows, current) = (tree.rows.borrow(), tree.current.borrow());
            let is_match =
                |row: &TreeRow| (!row.is_pinned) && (Some(&row.location) == current.as_ref());
            (0..rows.len()).filter(|row| is_match(&rows[*row])).collect()
        };
        let Some(last) = matches.last() else {
            return;
        };
        // A common folder may be listed twice.  Stay put if either is visible.
        let top = send(control, LVM_GETTOPINDEX, 0, 0) as usize;
        let visible = send(control, LVM_GETCOUNTPERPAGE, 0, 0) as usize;
        let is_visible = matches.iter().any(|row| (*row >= top) && (*row < (top + visible)));
        if !is_visible {
            // Leave some of its neighbours in view as well.
            self.scroll_tree_to(control, last.saturating_sub(visible / 3));
            send(control, LVM_ENSUREVISIBLE, *last, 0);
        }
        // The full path to it is only certain once this row is in This PC.
        tree.is_seeking.set(false);
    }

    /// Makes the column wide enough for the widest row, or for the control.
    pub fn fit_tree_column(&self, index: usize) {
        let tree = &self.sides[index].tree;
        let rows = tree.rows.borrow().clone();
        let widest = rows
            .iter()
            .map(|row| self.name_start(row) + self.text_width(&self.short_name(&row.location)))
            .max()
            .unwrap_or(0);
        let mut client = RECT::default();
        // SAFETY: the control is ours and the rectangle is live.
        let _ = unsafe { GetClientRect(tree.control.get(), &mut client) };
        let width = (widest + self.scale(10)).max(client.right);
        send(tree.control.get(), LVM_SETCOLUMNWIDTH, 0, width as isize);
    }

    fn symbol_start(&self, row: &TreeRow) -> i32 {
        self.scale(2) + (self.scale(INDENT) * (row.depth as i32))
    }

    fn name_start(&self, row: &TreeRow) -> i32 {
        self.symbol_start(row) + self.scale(SYMBOL_WIDTH) + TypeCache::icon_size() + self.scale(4)
    }

    // ----- Using it -----

    /// Opens or closes a folder in the tree, without going there.
    pub fn set_expanded(&self, index: usize, location: &Location, is_open: bool) {
        let pane = {
            let mut session = self.session.borrow_mut();
            let Some(pane) = session.tab_mut().panes.get_mut(index) else {
                return;
            };
            if is_open {
                pane.expanded.insert(location.clone());
            } else {
                pane.expanded.remove(location);
            }
            pane.clone()
        };
        if is_open {
            // It may have changed since it was last read.
            self.read(location);
        }
        self.show_tree(index, &pane);
        self.watch_visible_folders();
        self.save_soon();
    }

    /// The row at a position, and whether that is on its symbol.
    fn tree_row_at(&self, index: usize, position: POINT) -> Option<(TreeRow, bool)> {
        let tree = &self.sides[index].tree;
        let control = tree.control.get();
        let mut hit = LVHITTESTINFO { pt: position, ..Default::default() };
        // Test the vertical position only, as whole rows can be clicked.
        hit.pt.x = 1;
        let row = send(control, LVM_HITTEST, 0, &mut hit as *mut _ as isize);
        let row = tree.rows.borrow().get(usize::try_from(row).ok()?).cloned()?;
        let mut area = RECT { left: LVIR_BOUNDS as i32, ..Default::default() };
        send(control, LVM_GETITEMRECT, hit.iItem as usize, &mut area as *mut _ as isize);
        let x = position.x - area.left;
        let symbol = self.symbol_start(&row);
        let is_symbol = (row.state != NodeState::Empty)
            && (x >= (symbol - self.scale(2)))
            && (x < (symbol + self.scale(SYMBOL_WIDTH)));
        Some((row, is_symbol))
    }

    fn tree_pressed(&self, index: usize, position: POINT) {
        let tree = &self.sides[index].tree;
        // SAFETY: the control is ours.
        let _ = unsafe { SetFocus(Some(tree.control.get())) };
        let Some((row, is_symbol)) = self.tree_row_at(index, position) else {
            return;
        };
        self.focus_tree_row(index, &row.location);
        if is_symbol {
            tree.clicked.replace(None);
            self.set_expanded(index, &row.location, row.state == NodeState::Closed);
            return;
        }
        tree.clicked.replace(Some(row.location.clone()));
        // Go there when the button is released, unless this becomes a drag.
        tree.pressed.replace(Some((row.location, position)));
        // SAFETY: the control is ours.
        unsafe { SetCapture(tree.control.get()) };
    }

    fn tree_moved(&self, index: usize, position: POINT, is_held: bool) {
        let tree = &self.sides[index].tree;
        // SAFETY: the calls have no memory safety requirements.
        let (width, height) = unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) };
        let is_far = tree.pressed.borrow().as_ref().is_some_and(|(_, start)| {
            ((position.x - start.x).abs() > width) || ((position.y - start.y).abs() > height)
        });
        if is_held && is_far {
            if let Some((location, _)) = tree.pressed.take() {
                // SAFETY: the call has no memory safety requirements.
                let _ = unsafe { ReleaseCapture() };
                self.start_drag(&[location]);
            }
        }
    }

    fn tree_released(&self, index: usize) {
        // SAFETY: the call has no memory safety requirements.
        let _ = unsafe { ReleaseCapture() };
        let pressed = self.sides[index].tree.pressed.take();
        if let Some((location, _)) = pressed {
            self.go_from_tree(index, location);
        }
    }

    /// Runs a command on the folder with the keyboard focus in the tree.
    pub fn run_in_tree(&self, index: usize, command: Command) {
        if let Some(row) = self.focused_tree_row(index) {
            self.activate_side(index);
            self.menu_target.replace(Some(row.location));
            self.run(command);
            self.menu_target.replace(None);
        }
    }

    /// Where the box for renaming a folder in the tree goes, in the window.
    pub fn tree_name_area(&self, location: &Location) -> Option<RECT> {
        let index = self.active_side();
        let control = self.sides[index].tree.control.get();
        let rows = self.tree_rows(index);
        let Some(row) = rows.iter().rposition(|row| row.location == *location) else {
            // It may still be one of the pinned folders above the tree.
            let pins = self.fixed_pins(index);
            return pins.into_iter().find(|(_, pin)| pin == location).map(|(area, _)| area);
        };
        send(control, LVM_ENSUREVISIBLE, row, 0);
        let mut area = RECT { left: LVIR_BOUNDS as i32, ..Default::default() };
        send(control, LVM_GETITEMRECT, row, &mut area as *mut _ as isize);
        area.left += self.name_start(&rows[row]) - self.scale(3);
        Some(self.to_window(control, area))
    }

    /// The folder at a point on the screen, if it is in this side's tree.
    pub fn tree_folder_at(&self, index: usize, position: POINT) -> Option<Location> {
        let mut in_window = position;
        // SAFETY: the window is ours and the point is live.
        let _ = unsafe { ScreenToClient(self.window.get(), &mut in_window) };
        let pins = self.fixed_pins(index);
        if let Some((_, pin)) = pins.into_iter().find(|(area, _)| contains(area, in_window)) {
            return Some(pin);
        }
        let control = self.sides[index].tree.control.get();
        let inside = self.inside(control, position)?;
        self.tree_row_at(index, inside).map(|(row, _)| row.location)
    }

    fn go_from_tree(&self, index: usize, location: Location) {
        self.activate_side(index);
        // It was visible when chosen, so there is no need to look for it.
        // With a locked tab this side stays as it is.
        let is_locked = self.session.borrow().tab().locked;
        if !is_locked {
            self.sides[index].tree.current.replace(Some(location.clone()));
            self.sides[index].tree.is_seeking.set(false);
        }
        self.navigate(location);
    }

    /// Moves the keyboard's position in the tree.
    fn focus_tree_row(&self, index: usize, location: &Location) {
        let tree = &self.sides[index].tree;
        let row = tree.rows.borrow().iter().position(|row| row.location == *location);
        let state = LIST_VIEW_ITEM_STATE_FLAGS(LVIS_FOCUSED.0 | LVIS_SELECTED.0);
        if let Some(row) = row {
            let item = LVITEMW { stateMask: state, state, ..Default::default() };
            send(tree.control.get(), LVM_SETITEMSTATE, row, &item as *const _ as isize);
        }
    }

    fn focused_tree_row(&self, index: usize) -> Option<TreeRow> {
        let tree = &self.sides[index].tree;
        let flags = LVNI_FOCUSED as isize;
        let row = send(tree.control.get(), LVM_GETNEXTITEM, usize::MAX, flags);
        tree.rows.borrow().get(usize::try_from(row).ok()?).cloned()
    }

    /// Handles the keys that mean something different in the tree.
    pub fn tree_key(&self, index: usize, code: u16) -> bool {
        let Some(row) = self.focused_tree_row(index) else {
            return false;
        };
        let is_open = row.state == NodeState::Open;
        if code == VK_RETURN.0 {
            self.go_from_tree(index, row.location);
        } else if code == VK_RIGHT.0 {
            if row.state == NodeState::Closed {
                self.set_expanded(index, &row.location, true);
            }
        } else if code == VK_LEFT.0 {
            // As usual, Left closes an open folder, and otherwise goes up.
            if is_open {
                self.set_expanded(index, &row.location, false);
            } else if let Some(parent) = row.location.parent() {
                self.focus_tree_row(index, &parent);
            }
        } else {
            return false;
        }
        true
    }

    /// Shows the menu for a folder in the tree.
    pub unsafe fn tree_menu(&self, index: usize, mut position: POINT) {
        let control = self.sides[index].tree.control.get();
        let row = if (position.x == -1) && (position.y == -1) {
            position = POINT { x: self.scale(60), y: self.scale(20) };
            let _ = ClientToScreen(control, &mut position);
            self.focused_tree_row(index)
        } else {
            let mut inside = position;
            let _ = ScreenToClient(control, &mut inside);
            self.tree_row_at(index, inside).map(|(row, _)| row)
        };
        let Some(row) = row else {
            return;
        };
        self.folder_menu(index, row.location, position);
    }

    /// Shows the menu for a folder that is not in the list.
    pub fn folder_menu(&self, index: usize, location: Location, position: POINT) {
        self.activate_side(index);
        // The commands apply to this folder rather than the selected files.
        self.menu_folder.replace(Some(location.clone()));
        self.menu_target.replace(Some(location));
        self.show_context_menu(position);
        self.menu_target.replace(None);
        self.menu_folder.replace(None);
    }

    /// The folder whose menu is open in the tree, as if it were selected.
    pub fn tree_target(&self) -> Option<(Location, Entry)> {
        let location = self.menu_target.borrow().clone()?;
        let name = self.short_name(&location);
        Some((location, Entry { name, is_folder: true, ..Entry::default() }))
    }

    // ----- Drawing -----

    pub unsafe fn tree_notified(&self, index: usize, lparam: LPARAM) -> LRESULT {
        match (*(lparam.0 as *const NMHDR)).code {
            NM_CUSTOMDRAW => {
                let draw = &*(lparam.0 as *const NMLVCUSTOMDRAW);
                return LRESULT(self.draw_tree(index, draw) as isize);
            }
            LVN_GETDISPINFOW => {
                // The rows are drawn here, but screen readers use the text.
                let item = &mut (*(lparam.0 as *mut NMLVDISPINFOW)).item;
                let row = self.sides[index].tree.rows.borrow().get(item.iItem as usize).cloned();
                if item.mask.contains(LVIF_TEXT) {
                    let name = row.map_or(String::new(), |row| self.short_name(&row.location));
                    crate::list::write_text(&name, item.pszText, item.cchTextMax as usize);
                }
            }
            LVN_ODFINDITEMW => {
                let request = std::ptr::read_unaligned(lparam.0 as *const NMLVFINDITEMW);
                let is_text = (request.lvfi.flags.0 & (LVFI_STRING.0 | LVFI_PARTIAL.0)) != 0;
                if (!is_text) || request.lvfi.psz.is_null() {
                    return LRESULT(-1);
                }
                let prefix = request.lvfi.psz.to_string().unwrap_or_default().to_lowercase();
                let rows = self.sides[index].tree.rows.borrow();
                let start = usize::try_from(request.iStart).unwrap_or(0);
                let found = (0..rows.len()).map(|row| (start + row) % rows.len()).find(|row| {
                    let name = self.short_name(&rows[*row].location);
                    name.to_lowercase().starts_with(&prefix)
                });
                return LRESULT(found.map_or(-1, |row| row as isize));
            }
            NM_SETFOCUS => self.activate_side(index),
            _ => {}
        }
        HANDLED
    }

    unsafe fn draw_tree(&self, index: usize, draw: &NMLVCUSTOMDRAW) -> u32 {
        if draw.nmcd.dwDrawStage == CDDS_PREPAINT {
            return CDRF_NOTIFYITEMDRAW;
        }
        if draw.nmcd.dwDrawStage != CDDS_ITEMPREPAINT {
            return CDRF_DODEFAULT;
        }
        let tree = &self.sides[index].tree;
        let position = draw.nmcd.dwItemSpec;
        let Some(row) = tree.rows.borrow().get(position).cloned() else {
            return CDRF_SKIPDEFAULT;
        };
        let (theme, fonts) = (self.theme(), self.fonts());
        let control = tree.control.get();
        let mut area = RECT { left: LVIR_BOUNDS as i32, ..Default::default() };
        send(control, LVM_GETITEMRECT, position, &mut area as *mut _ as isize);
        let dc = draw.nmcd.hdc;
        let is_current = tree.current.borrow().as_ref() == Some(&row.location);
        let is_drop = *self.dragging.spot.borrow() == Some(Spot::Tree(index, row.location.clone()));
        let fill = if is_drop {
            theme.hover
        } else if is_current {
            theme.selection
        } else {
            theme.background
        };
        FillRect(dc, &area, fill);

        // Show the keyboard's position, but only while it is in use here.
        let state = send(control, LVM_GETITEMSTATE, position, LVIS_FOCUSED.0 as isize) as u32;
        if ((state & LVIS_FOCUSED.0) != 0) && (GetFocus() == control) {
            FrameRect(dc, &area, theme.accent);
        }
        let middle = (area.top + area.bottom) / 2;
        let left = area.left + self.symbol_start(&row);
        let colours = &theme.colours;
        let (x, size) = (left + self.scale(6), self.scale(3));
        let faint = colours.faint_text;
        if row.is_pinned {
            self.draw_pin(dc, x, middle - self.scale(1));
        }
        match row.state {
            NodeState::Closed => {
                let symbol = [
                    (x - (size / 2), middle - size),
                    (x - (size / 2) + size, middle),
                    (x - (size / 2), middle + size),
                ];
                self.draw_lines(dc, &symbol, faint, self.scale(1));
            }
            NodeState::Open => {
                let top = middle - (size / 2);
                let symbol = [(x - size, top), (x, top + size), (x + size, top)];
                self.draw_lines(dc, &symbol, faint, self.scale(1));
            }
            NodeState::Empty => {}
        }
        let icon_left = left + self.scale(SYMBOL_WIDTH);
        self.draw_icon(dc, self.tree_icon(&row), icon_left, middle);
        let is_drive = row.location.parent() == Some(Location::ThisPc);
        if let Some(path) = row.location.as_path().filter(|_| !is_drive) {
            let size = TypeCache::icon_size();
            let (left, top) = (icon_left, middle - (size / 2));
            let icon = RECT { left, top, right: left + size, bottom: top + size };
            self.draw_overlay(dc, path, icon, false);
        }
        let place = RECT { left: area.left + self.name_start(&row), ..area };
        let format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
        let name = self.short_name(&row.location);
        draw_text(dc, &name, fonts.regular, colours.text, place, format);
        CDRF_SKIPDEFAULT
    }

    /// Draws a pinned folder that stays above the tree.
    pub unsafe fn draw_fixed_pin(&self, dc: HDC, area: RECT, location: &Location, fill: HBRUSH) {
        FillRect(dc, &area, fill);
        let row = TreeRow {
            location: location.clone(),
            depth: 0,
            state: NodeState::Empty,
            is_pinned: true,
        };
        let middle = (area.top + area.bottom) / 2;
        let left = area.left + self.symbol_start(&row);
        self.draw_pin(dc, left + self.scale(6), middle - self.scale(1));
        self.draw_icon(dc, self.tree_icon(&row), left + self.scale(SYMBOL_WIDTH), middle);
        let place = RECT { left: area.left + self.name_start(&row), ..area };
        let format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS;
        let (font, colour) = (self.fonts().regular, self.theme().colours.text);
        draw_text(dc, &self.short_name(location), font, colour, place, format);
    }

    /// Drives and common folders have their own icons.
    fn tree_icon(&self, row: &TreeRow) -> i32 {
        let general = self.types.folder().icon;
        let is_drive = row.location.parent() == Some(Location::ThisPc);
        let Some(path) = row.location.as_path().filter(|_| is_drive || (row.depth == 0)) else {
            return general;
        };
        if let Some(icon) = self.icons.borrow().get(path) {
            return icon.unwrap_or(general);
        }
        self.icons.borrow_mut().insert(path.to_string(), None);
        self.io().start(Job::Icon(path.to_string()));
        general
    }

    // ----- For the self-test -----

    pub fn tree_rows(&self, index: usize) -> Vec<TreeRow> {
        self.sides[index].tree.rows.borrow().clone()
    }

    /// Clicks on a row as the mouse would.
    pub fn click_tree_row(&self, index: usize, row: usize) {
        let control = self.sides[index].tree.control.get();
        send(control, LVM_ENSUREVISIBLE, row, 0);
        let mut area = RECT { left: LVIR_BOUNDS as i32, ..Default::default() };
        send(control, LVM_GETITEMRECT, row, &mut area as *mut _ as isize);
        let x = self.name_start(&self.tree_rows(index)[row]) + self.scale(4);
        let y = (area.top + area.bottom) / 2;
        send(control, WM_LBUTTONDOWN, 0, ((y as isize) << 16) | (x as isize));
        send(control, WM_LBUTTONUP, 0, ((y as isize) << 16) | (x as isize));
    }
}

/// Handles messages for a tree before the control itself does.
unsafe extern "system" fn tree_procedure(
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
        // The control would wait for the button to be released.
        WM_LBUTTONDOWN => app.tree_pressed(index, position_of(lparam)),
        WM_LBUTTONUP => app.tree_released(index),
        WM_MOUSEMOVE => {
            let is_held = (wparam.0 & (MK_LBUTTON.0 as usize)) != 0;
            app.tree_moved(index, position_of(lparam), is_held);
            return DefSubclassProc(window, message, wparam, lparam);
        }
        WM_LBUTTONDBLCLK => {
            // The first click has already gone to the folder.  Open it too,
            // using the folder clicked, as rows may have moved since.
            let clicked = app.sides[index].tree.clicked.borrow().clone();
            match clicked {
                Some(location) => app.set_expanded(index, &location, true),
                None => app.tree_pressed(index, position_of(lparam)),
            }
        }
        WM_MBUTTONDOWN => {
            if let Some((row, _)) = app.tree_row_at(index, position_of(lparam)) {
                app.open_in_new_tabs(vec![row.location]);
            }
        }
        // Without this, the control would select the row.
        WM_RBUTTONDOWN => {}
        WM_RBUTTONUP => {
            let mut position = position_of(lparam);
            let _ = ClientToScreen(window, &mut position);
            app.tree_menu(index, position);
        }
        _ => return DefSubclassProc(window, message, wparam, lparam),
    }
    HANDLED
}
