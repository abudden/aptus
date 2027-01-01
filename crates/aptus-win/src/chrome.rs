//! The parts of the window that Aptus draws itself: the menu bar, toolbar,
//! tabs, status bar, and the message shown when a folder cannot be opened.

use aptus_core::command::Command;
use aptus_core::format;
use aptus_core::i18n::Text;
use aptus_core::listings::Failure;
use aptus_core::location::Location;
use aptus_core::session::Tab;
use aptus_core::tab_rows::{self, first_row, Place};
use std::cell::{Cell, RefCell};
use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::{ImageList_Draw, ILD_TRANSPARENT};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, LoadCursorW, SetCursor, IDC_SIZEWE};

use crate::app::App;
use crate::drag::Spot;
use crate::io::Job;
use crate::shell::TypeCache;
use crate::theme;
use crate::win::draw_text;

// Sizes for a standard screen, from top to bottom of the window.
const MENU_BAR_HEIGHT: i32 = 24;
const TOOLBAR_HEIGHT: i32 = 32;
const TAB_ROW_HEIGHT: i32 = 25;
const STATUS_HEIGHT: i32 = 22;
const TAB_NARROWEST: i32 = 44;
/// The space on either side of the contents of a tab.
const TAB_MARGIN: i32 = 5;
/// The space for an icon and for the symbol of a locked tab.
const TAB_ICON: i32 = 19;
const TAB_PIN: i32 = 11;
/// The space between neighbouring tabs.
const TAB_GAP: i32 = 2;
/// The space before the first tab of each row.
const STRIP_MARGIN: i32 = 4;
const FILTER_WIDTH: i32 = 170;
const NEW_TAB_WIDTH: i32 = 26;

/// Something in the drawn parts that reacts to the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hot {
    Menu(usize),
    Command(Command),
    Tab(usize),
    CloseTab(usize),
    Retry(usize),
    Nearest(usize),
    /// The gap between a tree and its list.
    Splitter(usize),
    /// The path above one side of a split tab.
    Heading(usize),
    /// A pinned folder above the tree of a side.
    Pin(usize, usize),
    ClearFilter,
}

/// Where the reactive parts are, and what the mouse is doing to them.
#[derive(Default)]
pub struct Chrome {
    areas: RefCell<Vec<(RECT, Hot)>>,
    hovered: Cell<Option<Hot>>,
    pressed: Cell<Option<Hot>>,
}

/// The main areas of the window.
pub struct Areas {
    pub menu_bar: RECT,
    pub toolbar: RECT,
    pub tabs: RECT,
    pub content: RECT,
    pub status: RECT,
}

pub fn contains(area: &RECT, point: POINT) -> bool {
    (point.x >= area.left)
        && (point.x < area.right)
        && (point.y >= area.top)
        && (point.y < area.bottom)
}

/// The formatting shared by all single lines of text.
const LINE: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(DT_SINGLELINE.0 | DT_VCENTER.0 | DT_NOPREFIX.0);

impl App {
    // ----- Positions -----

    pub fn areas(&self) -> Areas {
        let mut client = RECT::default();
        // SAFETY: the window handle is ours and the rectangle is live.
        let _ = unsafe { GetClientRect(self.window.get(), &mut client) };
        let mut top = 0;
        let mut row = |height: i32| {
            let area = RECT { top, bottom: top + self.scale(height), ..client };
            top = area.bottom;
            area
        };
        let places = tab_rows::arrange(&self.tab_widths(), self.tab_room(&client));
        let (_, tab_rows) = self.tab_rows(&client, &places);
        let (menu_bar, toolbar, tabs) =
            (row(MENU_BAR_HEIGHT), row(TOOLBAR_HEIGHT), row(TAB_ROW_HEIGHT * (tab_rows as i32)));
        let status_top = (client.bottom - self.scale(STATUS_HEIGHT)).max(tabs.bottom);
        Areas {
            menu_bar,
            toolbar,
            tabs,
            content: RECT { top: tabs.bottom, bottom: status_top, ..client },
            status: RECT { top: status_top, ..client },
        }
    }

    /// The menu titles and their positions.
    fn bar_menus(&self) -> Vec<(RECT, &'static str)> {
        let bar = self.areas().menu_bar;
        let mut left = self.scale(4);
        self.menu_bar()
            .iter()
            .map(|(title, _)| {
                let title = self.translations.get(*title);
                let right = left + self.text_width(title) + self.scale(18);
                let area = RECT { left, right, ..bar };
                left = right;
                (area, title)
            })
            .collect()
    }

    /// The menu of the menu bar under a point, if any.
    pub fn bar_menu_at(&self, point: POINT) -> Option<usize> {
        self.bar_menus().iter().position(|(area, _)| contains(area, point))
    }

    /// The menu whose name starts with a letter, or the first for no letter.
    pub fn bar_menu_for(&self, letter: char) -> Option<usize> {
        if letter == '\0' {
            return Some(0);
        }
        self.bar_menus().iter().position(|(_, title)| {
            let first = title.chars().next().unwrap_or_default();
            first.to_lowercase().eq(letter.to_lowercase())
        })
    }

    /// Where a menu of the menu bar should open, in screen coordinates.
    pub fn bar_menu_position(&self, index: usize) -> POINT {
        let menus = self.bar_menus();
        let area = menus.get(index).map_or(RECT::default(), |(area, _)| *area);
        let mut position = POINT { x: area.left, y: area.bottom };
        // SAFETY: the window handle is ours and the point is live.
        let _ = unsafe { ClientToScreen(self.window.get(), &mut position) };
        position
    }

    /// The toolbar's buttons and their positions.
    fn toolbar_buttons(&self) -> Vec<(RECT, Command)> {
        let bar = self.areas().toolbar;
        let inset = self.scale(4);
        let mut left = self.scale(6);
        self.toolbar_commands()
            .iter()
            .map(|(command, has_label)| {
                let width = if *has_label {
                    self.text_width(&self.command_text(*command)) + self.scale(36)
                } else {
                    self.scale(28)
                };
                let area = RECT {
                    left,
                    right: left + width,
                    top: bar.top + inset,
                    bottom: bar.bottom - inset,
                };
                left = area.right + self.scale(3);
                (area, *command)
            })
            .collect()
    }

    /// The box drawn around the address.
    pub fn address_area(&self) -> RECT {
        let bar = self.areas().toolbar;
        let buttons_end = self.toolbar_buttons().last().map_or(0, |(area, _)| area.right);
        let inset = self.scale(4);
        RECT {
            left: buttons_end + self.scale(4),
            right: self.filter_area().left - self.scale(4),
            top: bar.top + inset,
            bottom: bar.bottom - inset,
        }
    }

    /// The box drawn around the filter.
    pub fn filter_area(&self) -> RECT {
        let bar = self.areas().toolbar;
        // In a narrow window, the address matters more.
        let width = self.scale(FILTER_WIDTH).min((bar.right - bar.left) / 5);
        let right = bar.right - self.scale(6);
        let inset = self.scale(4);
        RECT { left: right - width, right, top: bar.top + inset, bottom: bar.bottom - inset }
    }

    /// How wide each tab would like to be, which shows its whole title.
    fn tab_widths(&self) -> Vec<i32> {
        let session = self.session.borrow();
        let width_of = |tab: &Tab| {
            // The active tab is bold.  Allow for that in every tab, so that
            // choosing one does not move the others.
            let text = self.bold_text_width(&self.tab_title(tab));
            let pin = if tab.locked { TAB_PIN } else { 0 };
            let others = self.scale(TAB_MARGIN + pin + TAB_ICON + TAB_MARGIN + TAB_GAP);
            (text + others).max(self.scale(TAB_NARROWEST))
        };
        session.tabs().iter().map(width_of).collect()
    }

    /// The width that the tabs can use.
    fn tab_room(&self, client: &RECT) -> i32 {
        // Leave room for the button that opens another.
        client.right - self.scale(STRIP_MARGIN + NEW_TAB_WIDTH)
    }

    /// The rows of tabs to show: the first, and how many.
    fn tab_rows(&self, client: &RECT, places: &[Place]) -> (usize, usize) {
        let rows = places.last().map_or(1, |place| place.row + 1);
        // The files still need most of the window.
        let most = (client.bottom / 2) / self.scale(TAB_ROW_HEIGHT);
        let room = usize::try_from(most).unwrap_or(1).max(1);
        let active = places.get(self.session.borrow().active_index());
        (first_row(active.map_or(0, |place| place.row), rows, room), rows.min(room))
    }

    /// Where each tab goes.  Those on rows that are not shown have no area.
    fn tab_areas(&self) -> Vec<RECT> {
        let strip = self.areas().tabs;
        let mut client = RECT::default();
        // SAFETY: the window handle is ours and the rectangle is live.
        let _ = unsafe { GetClientRect(self.window.get(), &mut client) };
        let places = tab_rows::arrange(&self.tab_widths(), self.tab_room(&client));
        let (first, count) = self.tab_rows(&client, &places);
        let area_of = |place: &Place| {
            if (place.row < first) || (place.row >= (first + count)) {
                return RECT::default();
            }
            let left = strip.left + self.scale(STRIP_MARGIN) + place.left;
            let top = strip.top + (self.scale(TAB_ROW_HEIGHT) * ((place.row - first) as i32));
            RECT {
                left,
                right: left + place.width,
                top: top + self.scale(2),
                bottom: top + self.scale(TAB_ROW_HEIGHT),
            }
        };
        places.iter().map(area_of).collect()
    }

    /// Moves a tab that is being dragged, if it has reached another.
    fn tab_dragged(&self, from: usize, point: POINT) {
        let Some(to) = self.tab_at(point).filter(|to| *to != from) else {
            return;
        };
        let strip = self.areas().tabs;
        let mut client = RECT::default();
        // SAFETY: the window handle is ours and the rectangle is live.
        let _ = unsafe { GetClientRect(self.window.get(), &mut client) };
        let (widths, room) = (self.tab_widths(), self.tab_room(&client));
        let (first, _) = self.tab_rows(&client, &tab_rows::arrange(&widths, room));
        let row = first + (((point.y - strip.top) / self.scale(TAB_ROW_HEIGHT)).max(0) as usize);
        let x = point.x - strip.left - self.scale(STRIP_MARGIN);
        if tab_rows::should_move(&widths, room, from, to, (row, x)) {
            self.chrome.pressed.set(Some(Hot::Tab(to)));
            self.change(|session| session.move_tab(from, to));
        }
    }

    /// The tab at a point in the window.
    pub fn tab_at(&self, point: POINT) -> Option<usize> {
        self.tab_areas().iter().position(|area| contains(area, point))
    }

    /// The area of a tab, for placing the box that renames it.
    pub fn tab_area(&self, index: usize) -> Option<RECT> {
        self.tab_areas().get(index).copied()
    }

    // ----- Painting -----

    /// Paints everything except the child windows.
    pub unsafe fn paint(&self) {
        let window = self.window.get();
        let mut paint = PAINTSTRUCT::default();
        let screen = BeginPaint(window, &mut paint);
        let mut client = RECT::default();
        let _ = GetClientRect(window, &mut client);
        // Draw into memory and copy the result, which avoids flicker.
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, client.right.max(1), client.bottom.max(1));
        let previous = SelectObject(dc, bitmap.into());
        self.chrome.areas.borrow_mut().clear();
        self.draw_menu_bar(dc);
        self.draw_toolbar(dc);
        self.draw_tabs(dc);
        self.draw_content(dc);
        self.draw_status(dc);
        let area = paint.rcPaint;
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let from = Some(dc);
        let _ =
            BitBlt(screen, area.left, area.top, width, height, from, area.left, area.top, SRCCOPY);
        SelectObject(dc, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        let _ = EndPaint(window, &paint);
    }

    pub fn repaint_chrome(&self) {
        // SAFETY: the window handle is ours.
        let _ = unsafe { InvalidateRect(Some(self.window.get()), None, false) };
    }

    fn add_hot(&self, area: RECT, hot: Hot) {
        self.chrome.areas.borrow_mut().push((area, hot));
    }

    pub unsafe fn draw_lines(&self, dc: HDC, points: &[(i32, i32)], colour: COLORREF, width: i32) {
        let points: Vec<POINT> = points.iter().map(|(x, y)| POINT { x: *x, y: *y }).collect();
        let pen = CreatePen(PS_SOLID, width.max(1), colour);
        let previous = SelectObject(dc, pen.into());
        let _ = Polyline(dc, &points);
        SelectObject(dc, previous);
        let _ = DeleteObject(pen.into());
    }

    unsafe fn draw_menu_bar(&self, dc: HDC) {
        let (theme, fonts) = (self.theme(), self.fonts());
        FillRect(dc, &self.areas().menu_bar, theme.panel);
        for (index, (area, title)) in self.bar_menus().into_iter().enumerate() {
            let hot = Hot::Menu(index);
            let is_open = self.menus.bar_position.get() == Some(index);
            if is_open || (self.chrome.hovered.get() == Some(hot)) {
                FillRect(dc, &area, theme.hover);
            }
            let colour = theme.colours.text;
            draw_text(dc, title, fonts.regular, colour, area, LINE | DT_CENTER);
            self.add_hot(area, hot);
        }
    }

    unsafe fn draw_toolbar(&self, dc: HDC) {
        let (theme, fonts) = (self.theme(), self.fonts());
        FillRect(dc, &self.areas().toolbar, theme.panel);
        for (area, command) in self.toolbar_buttons() {
            let hot = Hot::Command(command);
            let is_enabled = self.command_state(command).is_enabled;
            if is_enabled && (self.chrome.hovered.get() == Some(hot)) {
                FillRect(dc, &area, theme.hover);
            }
            let colour = if is_enabled { theme.colours.text } else { theme.colours.line };
            let (x, y) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
            let (long, short) = (self.scale(5), self.scale(4));
            let thick = self.scale(2);
            match command {
                Command::Back | Command::Forward => {
                    let to = if command == Command::Back { -1 } else { 1 };
                    self.draw_lines(dc, &[(x - long, y), (x + long, y)], colour, thick);
                    let tip = x + (long * to);
                    let back = tip - (short * to);
                    let head = [(back, y - short), (tip, y), (back, y + short)];
                    self.draw_lines(dc, &head, colour, thick);
                }
                Command::Up => {
                    self.draw_lines(dc, &[(x, y - long), (x, y + long)], colour, thick);
                    let tip = y - long;
                    let head = [(x - short, tip + short), (x, tip), (x + short, tip + short)];
                    self.draw_lines(dc, &head, colour, thick);
                }
                _ => {
                    FrameRect(dc, &area, theme.line);
                    if let Some(icon) = self.command_icon(command) {
                        self.draw_icon(dc, icon, area.left + self.scale(6), y);
                    }
                    let text_area = RECT { left: area.left + self.scale(27), ..area };
                    let text = self.command_text(command);
                    draw_text(dc, &text, fonts.regular, colour, text_area, LINE);
                }
            }
            self.add_hot(area, hot);
        }
        let filter = self.filter_area();
        for area in [self.address_area(), filter] {
            FillRect(dc, &area, theme.background);
            FrameRect(dc, &area, theme.line);
        }
        let is_filtered = !self.session.borrow().tab().pane().filter.is_empty();
        if is_filtered {
            // Make it hard to forget that some files are not shown.
            FrameRect(dc, &filter, theme.accent);
            let clear = RECT { left: filter.right - self.scale(20), ..filter };
            self.draw_cross(dc, clear, self.chrome.hovered.get() == Some(Hot::ClearFilter));
            self.add_hot(clear, Hot::ClearFilter);
        }
    }

    /// Draws an icon from the shared Windows list, centred on `middle`.
    pub unsafe fn draw_icon(&self, dc: HDC, icon: i32, left: i32, middle: i32) {
        let size = TypeCache::icon_size();
        let list = TypeCache::image_list();
        let _ = ImageList_Draw(list, icon, dc, left, middle - (size / 2), ILD_TRANSPARENT);
    }

    unsafe fn draw_tabs(&self, dc: HDC) {
        let (theme, fonts) = (self.theme(), self.fonts());
        let strip = self.areas().tabs;
        FillRect(dc, &strip, theme.strip);
        let areas = self.tab_areas();
        let tabs = self.session.borrow().tabs().to_vec();
        let active = self.session.borrow().active_index();
        for (index, (area, tab)) in areas.iter().zip(&tabs).enumerate() {
            if area.bottom == 0 {
                // There is no room for its row.
                continue;
            }
            let is_active = index == active;
            let hovered = self.chrome.hovered.get();
            let is_drop = *self.dragging.spot.borrow() == Some(Spot::Tab(index));
            let is_hovered = is_drop
                || (hovered == Some(Hot::Tab(index)))
                || (hovered == Some(Hot::CloseTab(index)));
            let fill = if is_active {
                theme.background
            } else if is_hovered {
                theme.hover
            } else {
                theme.panel
            };
            // Leave a gap between neighbours.
            let shape = RECT { right: area.right - self.scale(TAB_GAP), ..*area };
            FillRect(dc, &shape, fill);
            if is_active {
                let accent = RECT { bottom: shape.top + self.scale(2), ..shape };
                FillRect(dc, &accent, theme.accent);
            }
            self.add_hot(shape, Hot::Tab(index));

            let middle = (shape.top + shape.bottom) / 2;
            let mut left = shape.left + self.scale(TAB_MARGIN);
            if tab.locked {
                self.draw_pin(dc, left + self.scale(3), middle);
                left += self.scale(TAB_PIN);
            }
            let colours = &theme.colours;
            self.draw_icon(dc, self.types.folder().icon, left, middle);
            if let Some(letter) = tab.pane().location.drive_letter() {
                self.draw_drive_letter(dc, letter, left, middle);
            }
            left += self.scale(TAB_ICON);

            // Locked tabs cannot be closed, so they have no button for it.
            // It covers the end of the title, but only under the pointer, so
            // that tabs need no space for it.
            let has_close = (!tab.locked) && is_hovered && (!is_drop) && (tabs.len() > 1);
            let close_width = self.scale(18);
            let place = RECT { left, ..shape };
            let font = if is_active { fonts.bold } else { fonts.regular };
            let title = self.tab_title(tab);
            draw_text(dc, &title, font, colours.text, place, LINE | DT_END_ELLIPSIS);
            if has_close {
                let close = RECT { left: shape.right - close_width, ..shape };
                let below_accent = RECT { top: shape.top + self.scale(2), ..close };
                FillRect(dc, &below_accent, fill);
                self.draw_cross(dc, close, hovered == Some(Hot::CloseTab(index)));
                self.add_hot(close, Hot::CloseTab(index));
            }
        }
        let Some(last) = areas.last().filter(|area| area.bottom != 0) else {
            return;
        };
        let new_tab =
            RECT { left: last.right, right: last.right + self.scale(NEW_TAB_WIDTH), ..*last };
        let hot = Hot::Command(Command::NewTab);
        if self.chrome.hovered.get() == Some(hot) {
            FillRect(dc, &new_tab, theme.hover);
        }
        let (x, y) = ((new_tab.left + new_tab.right) / 2, (new_tab.top + new_tab.bottom) / 2);
        let (size, colour) = (self.scale(4), theme.colours.text);
        self.draw_lines(dc, &[(x - size, y), (x + size + 1, y)], colour, self.scale(1));
        self.draw_lines(dc, &[(x, y - size), (x, y + size + 1)], colour, self.scale(1));
        self.add_hot(new_tab, hot);
    }

    /// Draws a drive letter over a folder icon.
    ///
    /// Folder icons differ between versions of Windows, so the letter has a
    /// pale edge to keep it clear of whatever is behind.
    unsafe fn draw_drive_letter(&self, dc: HDC, letter: char, left: i32, middle: i32) {
        let fonts = self.fonts();
        let (size, unit) = (TypeCache::icon_size(), self.scale(1));
        let text = letter.to_string();
        // The front of the folder is a little below the middle of the icon.
        let top = middle - (size / 2) + unit;
        let place = RECT { left, right: left + size, top, bottom: top + size };
        let draw = |x: i32, y: i32, colour: COLORREF| {
            let place = RECT {
                left: place.left + x,
                right: place.right + x,
                top: place.top + y,
                bottom: place.bottom + y,
            };
            draw_text(dc, &text, fonts.small, colour, place, LINE | DT_CENTER | DT_NOCLIP);
        };
        for (x, y) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            draw(x * unit, y * unit, theme::LIGHT.background);
        }
        draw(0, 0, theme::LIGHT.text);
    }

    /// Draws a small cross, for closing a tab or clearing the filter.
    unsafe fn draw_cross(&self, dc: HDC, area: RECT, is_hovered: bool) {
        let colours = &self.theme().colours;
        let colour = if is_hovered { colours.pin } else { colours.faint_text };
        let (x, y) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
        let (size, width) = (self.scale(3), self.scale(1));
        let falling = [(x - size, y - size), (x + size + 1, y + size + 1)];
        let rising = [(x - size, y + size), (x + size + 1, y - size - 1)];
        self.draw_lines(dc, &falling, colour, width);
        self.draw_lines(dc, &rising, colour, width);
    }

    /// Draws a small drawing pin centred on a point.
    pub unsafe fn draw_pin(&self, dc: HDC, x: i32, y: i32) {
        let colour = self.theme().colours.pin;
        let unit = self.scale(1);
        self.draw_lines(dc, &[(x, y - (unit * 5)), (x, y)], colour, unit * 4);
        let plate = [(x - (unit * 3), y + unit), (x + (unit * 4), y + unit)];
        self.draw_lines(dc, &plate, colour, unit);
        self.draw_lines(dc, &[(x, y + unit), (x, y + (unit * 6))], colour, unit);
    }

    /// Fills the area behind the lists, and explains any folder that cannot
    /// be shown.
    unsafe fn draw_content(&self, dc: HDC) {
        let (theme, fonts) = (self.theme(), self.fonts());
        FillRect(dc, &self.areas().content, theme.background);
        let tab = self.session.borrow().tab().clone();
        for (side, pane) in tab.panes.iter().enumerate() {
            if let Some(heading) = self.heading_area(side) {
                self.draw_heading(dc, heading, side == tab.active_pane, &pane.location);
                self.add_hot(heading, Hot::Heading(side));
                if side == 0 {
                    let content = self.areas().content;
                    let gap = RECT { left: heading.right, right: content.right, ..content };
                    FillRect(dc, &gap, theme.line);
                }
            }
            if let Some(splitter) = self.splitter_area(side) {
                FillRect(dc, &splitter, theme.panel);
                self.add_hot(splitter, Hot::Splitter(side));
            }
            self.draw_pins(dc, side, &pane.location);
            let Some(failure) = self.failure_of(&pane.location) else {
                continue;
            };
            let mut line = self.list_area(side);
            FillRect(dc, &line, theme.background);
            line.left += self.scale(24);
            line.top += self.scale(24);
            line.bottom = line.top + self.scale(22);
            let mut write = |text: &str, font: HFONT, colour: COLORREF| {
                draw_text(dc, text, font, colour, line, LINE | DT_END_ELLIPSIS);
                line.top = line.bottom;
                line.bottom += self.scale(22);
            };
            let explanation = match failure {
                Failure::Missing => Text::FolderMissing,
                Failure::Unavailable => Text::FolderUnavailable,
                Failure::Denied => Text::FolderDenied,
            };
            let colours = &theme.colours;
            write(self.translations.get(explanation), fonts.bold, colours.text);
            write(&self.place_name(&pane.location), fonts.regular, colours.faint_text);
            let waiting = self.translations.get(Text::FolderWaiting);
            write(waiting, fonts.regular, colours.faint_text);

            let mut left = line.left;
            for (text, hot) in
                [(Text::ButtonNearest, Hot::Nearest(side)), (Text::ButtonRetry, Hot::Retry(side))]
            {
                let text = self.translations.get(text);
                let width = self.text_width(text) + self.scale(24);
                let top = line.top + self.scale(8);
                let button = RECT { left, right: left + width, top, bottom: top + self.scale(26) };
                let is_hovered = self.chrome.hovered.get() == Some(hot);
                FillRect(dc, &button, if is_hovered { theme.hover } else { theme.panel });
                FrameRect(dc, &button, theme.line);
                draw_text(dc, text, fonts.regular, colours.text, button, LINE | DT_CENTER);
                self.add_hot(button, hot);
                left = button.right + self.scale(8);
            }
        }
    }

    /// Draws the pinned folders that stay above a tree, and a line below them.
    unsafe fn draw_pins(&self, dc: HDC, side: usize, current: &Location) {
        let theme = self.theme();
        let pins = self.fixed_pins(side);
        for (index, (area, location)) in pins.iter().enumerate() {
            let hot = Hot::Pin(side, index);
            let is_drop = *self.dragging.spot.borrow() == Some(Spot::Tree(side, location.clone()));
            let fill = if is_drop || (self.chrome.hovered.get() == Some(hot)) {
                theme.hover
            } else if location == current {
                theme.selection
            } else {
                theme.background
            };
            self.draw_fixed_pin(dc, *area, location, fill);
            self.add_hot(*area, hot);
        }
        if let Some((area, _)) = pins.last() {
            let top = area.bottom + self.scale(2);
            FillRect(dc, &RECT { top, bottom: top + 1, ..*area }, theme.line);
        }
    }

    fn pin_at(&self, side: usize, index: usize) -> Option<Location> {
        self.fixed_pins(side).into_iter().nth(index).map(|(_, location)| location)
    }

    /// Draws the path above one side of a split tab.  The active side is the
    /// one that the toolbar, address box and shortcuts act on.
    unsafe fn draw_heading(&self, dc: HDC, area: RECT, is_active: bool, location: &Location) {
        let (theme, fonts) = (self.theme(), self.fonts());
        FillRect(dc, &area, if is_active { theme.selection } else { theme.panel });
        let colour = if is_active { theme.colours.text } else { theme.colours.faint_text };
        let font = if is_active { fonts.bold } else { fonts.regular };
        let place =
            RECT { left: area.left + self.scale(8), right: area.right - self.scale(8), ..area };
        draw_text(dc, &self.place_name(location), font, colour, place, LINE | DT_PATH_ELLIPSIS);
    }

    unsafe fn draw_status(&self, dc: HDC) {
        let (theme, fonts) = (self.theme(), self.fonts());
        let mut area = self.areas().status;
        FillRect(dc, &area, theme.panel);
        FillRect(dc, &RECT { bottom: area.top + 1, ..area }, theme.line);
        area.left += self.scale(10);
        area.right -= self.scale(10);
        let mut write = |text: &str, colour: COLORREF| {
            draw_text(dc, text, fonts.regular, colour, area, LINE | DT_END_ELLIPSIS);
            area.left += self.text_width(text) + self.scale(24);
        };
        let summary = self.summary();
        let count = |text: Text, number: usize| {
            let number = format::count(number as u64);
            self.translations.format(text, &[("count", &number)])
        };
        if summary.is_reading {
            write(self.translations.get(Text::StatusReading), theme.colours.text);
        } else {
            let text = if summary.items == 1 { Text::StatusItem } else { Text::StatusItems };
            write(&count(text, summary.items), theme.colours.text);
        }
        let filter = self.session.borrow().tab().pane().filter.clone();
        if !filter.is_empty() {
            let text = self.translations.format(Text::StatusFiltered, &[("text", &filter)]);
            write(&text, theme.colours.text);
        }
        if summary.selected > 0 {
            write(&count(Text::StatusSelected, summary.selected), theme.colours.text);
            // Folders have no size of their own to show.
            if summary.has_selected_files {
                write(&format::size(summary.selected_size), theme.colours.text);
            }
        }
        if let Some(message) = self.message.borrow().as_ref() {
            let colours = &theme.colours;
            write(message, if self.is_warning.get() { colours.pin } else { colours.text });
        }
    }

    // ----- The mouse -----

    fn hot_at(&self, point: POINT) -> Option<Hot> {
        // Later areas are drawn on top, so they take priority.
        let areas = self.chrome.areas.borrow();
        areas.iter().rev().find(|(area, _)| contains(area, point)).map(|(_, hot)| *hot)
    }

    pub fn mouse_moved(&self, point: POINT) {
        let hot = self.hot_at(point);
        if self.chrome.hovered.replace(hot) != hot {
            self.repaint_chrome();
        }
        let mut track = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.window.get(),
            ..Default::default()
        };
        // SAFETY: the structure is live and its size is set.
        let _ = unsafe { TrackMouseEvent(&mut track) };
        if let Some(Hot::Splitter(side)) = self.chrome.pressed.get() {
            self.splitter_dragged(side, point.x);
        }
        // Dragging a tab over another moves it there.
        if let Some(Hot::Tab(from)) = self.chrome.pressed.get() {
            self.tab_dragged(from, point);
        }
    }

    pub fn mouse_left(&self) {
        if self.chrome.hovered.take().is_some() {
            self.repaint_chrome();
        }
    }

    pub fn mouse_pressed(&self, point: POINT) {
        let hot = self.hot_at(point);
        self.chrome.pressed.set(hot);
        match hot {
            Some(Hot::Menu(index)) => {
                self.chrome.pressed.set(None);
                self.show_bar_menu(index);
            }
            Some(Hot::Tab(index)) => {
                self.change(|session| session.activate(index));
                // SAFETY: the window handle is ours.
                unsafe { SetCapture(self.window.get()) };
            }
            Some(Hot::Heading(side)) => {
                self.activate_side(side);
                self.focus_list();
            }
            Some(Hot::Splitter(_)) => {
                // SAFETY: the window handle is ours.
                unsafe { SetCapture(self.window.get()) };
            }
            _ => {}
        }
    }

    /// Shows a different pointer over the gap that can be dragged.
    pub fn set_cursor(&self) -> bool {
        let is_splitter = matches!(self.chrome.hovered.get(), Some(Hot::Splitter(_)));
        if is_splitter {
            // SAFETY: the cursor is one of Windows' own.
            unsafe {
                SetCursor(LoadCursorW(None, IDC_SIZEWE).ok());
            }
        }
        is_splitter
    }

    pub fn mouse_released(&self, point: POINT) {
        // SAFETY: these calls have no memory safety requirements.
        unsafe {
            if GetCapture() == self.window.get() {
                let _ = ReleaseCapture();
            }
        }
        // As usual, moving away before releasing cancels the click.
        let pressed = self.chrome.pressed.take();
        if pressed != self.hot_at(point) {
            return;
        }
        match pressed {
            Some(Hot::Command(command)) => self.run(command),
            Some(Hot::CloseTab(index)) => self.close_tab(index),
            Some(Hot::ClearFilter) => self.clear_filter(),
            Some(Hot::Pin(side, index)) => {
                if let Some(location) = self.pin_at(side, index) {
                    self.activate_side(side);
                    self.navigate(location);
                }
            }
            Some(Hot::Retry(side)) => {
                if let Some(location) = self.location_of(side) {
                    self.read(&location);
                }
            }
            Some(Hot::Nearest(side)) => {
                if let Some(location) = self.location_of(side) {
                    self.io().start(Job::FindNearest(location));
                }
            }
            _ => {}
        }
    }

    pub fn middle_clicked(&self, point: POINT) {
        if let Some(Hot::Tab(index) | Hot::CloseTab(index)) = self.hot_at(point) {
            self.close_tab(index);
        }
        if let Some(Hot::Pin(side, index)) = self.hot_at(point) {
            self.open_in_new_tabs(self.pin_at(side, index).into_iter().collect());
        }
    }

    pub fn right_clicked(&self, point: POINT) {
        if let Some(Hot::Pin(side, index)) = self.hot_at(point) {
            let mut position = point;
            // SAFETY: the window handle is ours and the point is live.
            let _ = unsafe { ClientToScreen(self.window.get(), &mut position) };
            if let Some(location) = self.pin_at(side, index) {
                self.folder_menu(side, location, position);
            }
        }
        if let Some(Hot::Tab(index) | Hot::CloseTab(index)) = self.hot_at(point) {
            self.change(|session| session.activate(index));
            let mut position = point;
            // SAFETY: the window handle is ours and the point is live.
            let _ = unsafe { ClientToScreen(self.window.get(), &mut position) };
            if let Some(action) = self.show_menu(&aptus_core::menu::tab_menu(), position) {
                self.act(action);
            }
        }
    }

    pub fn double_clicked(&self, point: POINT) {
        let is_empty_strip = contains(&self.areas().tabs, point) && self.hot_at(point).is_none();
        if is_empty_strip {
            self.run(Command::NewTab);
        } else {
            // Two quick clicks on a button should count as two clicks.
            self.mouse_pressed(point);
        }
    }

    /// Whether a window is the main window's own, rather than a child.
    pub fn is_main(&self, window: HWND) -> bool {
        window == self.window.get()
    }
}
