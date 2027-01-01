//! Menus drawn by Aptus, so that they use its font and colours.

use aptus_core::command::Command;
use aptus_core::i18n::Text;
use aptus_core::location::Location;
use aptus_core::menu::{Action, MenuItem};
use aptus_core::system::System;
use std::cell::{Cell, RefCell};
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LEFT, VK_RIGHT};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::{App, APP};
use crate::pictures::Picture;
use crate::win::draw_text;

/// A menu item with everything needed to draw it.
#[derive(Clone)]
struct Drawn {
    text: String,
    shortcut: &'static str,
    action: Option<Action>,
    is_checked: bool,
    is_enabled: bool,
    is_separator: bool,
    has_submenu: bool,
    picture: Option<Picture>,
}

/// The menu that is currently open.
#[derive(Default)]
pub struct Menus {
    items: RefCell<Vec<Drawn>>,
    /// Set while opening, to measure how long it takes.
    started: Cell<Option<Instant>>,
    /// The handle of the open menu, as opposed to its submenus.
    top: Cell<isize>,
    /// While a menu of the menu bar is open, its position there.
    pub bar_position: Cell<Option<usize>>,
    /// The menu of the menu bar to open next, when moving along it.
    next: Cell<Option<usize>>,
    /// Whether a submenu, or an item with one, is highlighted.
    in_submenu: Cell<(bool, bool)>,
}

const ITEM_HEIGHT: i32 = 23;
const SEPARATOR_HEIGHT: i32 = 7;
/// Room for a tick or a picture on the left.
const LEFT_MARGIN: i32 = 30;
const RIGHT_MARGIN: i32 = 24;
const SHORTCUT_GAP: i32 = 28;

impl App {
    /// Shows a menu and returns what was chosen, if anything.
    pub fn show_menu(&self, items: &[MenuItem], position: POINT) -> Option<Action> {
        self.menus.items.borrow_mut().clear();
        self.menus.started.set(Some(Instant::now()));
        // SAFETY: the menu is created, used and destroyed here, and the window
        // procedure draws it from `self.menus.items`.
        let chosen = unsafe {
            let menu = self.build_menu(items)?;
            self.menus.top.set(menu.0 as isize);
            let info = MENUINFO {
                cbSize: std::mem::size_of::<MENUINFO>() as u32,
                fMask: MIM_BACKGROUND | MIM_APPLYTOSUBMENUS,
                hbrBack: self.theme().panel,
                ..Default::default()
            };
            let _ = SetMenuInfo(menu, &info);
            let flags = (TPM_RETURNCMD | TPM_RIGHTBUTTON).0;
            let window = self.window.get();
            let chosen = TrackPopupMenuEx(menu, flags, position.x, position.y, window, None).0;
            let _ = DestroyMenu(menu);
            chosen as usize
        };
        let index = chosen.checked_sub(1)?;
        let action = self.menus.items.borrow().get(index)?.action.clone();
        action
    }

    unsafe fn build_menu(&self, items: &[MenuItem]) -> Option<HMENU> {
        let menu = CreatePopupMenu().ok()?;
        for item in items {
            let (mut drawn, submenu) = match item {
                MenuItem::Separator => (
                    Drawn {
                        text: String::new(),
                        shortcut: "",
                        action: None,
                        is_checked: false,
                        is_enabled: false,
                        is_separator: true,
                        has_submenu: false,
                        picture: None,
                    },
                    None,
                ),
                MenuItem::Command(command) => {
                    let state = self.command_state(*command);
                    (
                        Drawn {
                            text: self.command_text(*command),
                            shortcut: command.shortcuts().first().unwrap_or(&""),
                            action: Some(Action::Command(*command)),
                            is_checked: state.is_checked,
                            is_enabled: state.is_enabled,
                            is_separator: false,
                            has_submenu: false,
                            picture: None,
                        },
                        None,
                    )
                }
                MenuItem::Named(text, action) => {
                    // One named after the selection may still be a command.
                    let command = match action {
                        Action::Command(command) => Some(*command),
                        _ => None,
                    };
                    let state = command.map(|command| self.command_state(command));
                    let shortcut = command.and_then(|command| command.shortcuts().first());
                    (
                        Drawn {
                            text: text.clone(),
                            shortcut: shortcut.unwrap_or(&""),
                            action: Some(action.clone()),
                            is_checked: state.as_ref().is_some_and(|state| state.is_checked),
                            is_enabled: state.as_ref().is_none_or(|state| state.is_enabled),
                            is_separator: false,
                            has_submenu: false,
                            picture: None,
                        },
                        None,
                    )
                }
                MenuItem::Submenu(text, items) => (
                    Drawn {
                        text: self.translations.get(*text).to_string(),
                        shortcut: "",
                        action: None,
                        is_checked: false,
                        is_enabled: true,
                        is_separator: false,
                        has_submenu: true,
                        picture: None,
                    },
                    Some(self.build_menu(items)?),
                ),
            };
            drawn.picture = self.item_picture(item);
            let mut flags = MF_OWNERDRAW;
            if drawn.is_separator {
                flags |= MF_SEPARATOR;
            }
            if !drawn.is_enabled {
                flags |= MF_GRAYED;
            }
            // Items are found again by their position in one flat list.
            let index = self.menus.items.borrow().len();
            self.menus.items.borrow_mut().push(drawn);
            let id = match submenu {
                Some(submenu) => {
                    flags |= MF_POPUP;
                    submenu.0 as usize
                }
                None => index + 1,
            };
            let _ = AppendMenuW(menu, flags, id, PCWSTR(index as *const u16));
        }
        Some(menu)
    }

    pub fn menu_bar(&self) -> Vec<(Text, Vec<MenuItem>)> {
        let places = self.bookmarks.borrow().favourites.clone();
        let names: Vec<(String, String)> =
            places.iter().map(|place| (self.short_name(place), self.place_name(place))).collect();
        let favourites: Vec<(String, Location)> =
            aptus_core::bookmarks::menu_names(&names).into_iter().zip(places).collect();
        aptus_core::menu::menu_bar(
            &|program| self.external.is_available(program),
            &favourites,
            System::Windows,
        )
    }

    /// Opens a menu of the menu bar, and its neighbours if the user moves
    /// along the bar.
    pub fn show_bar_menu(&self, first: usize) {
        let bar = self.menu_bar();
        let mut position = Some(first % bar.len());
        while let Some(index) = position {
            self.menus.bar_position.set(Some(index));
            self.menus.in_submenu.set((false, false));
            self.repaint_chrome();
            // SAFETY: the hook applies only to this thread, and is removed
            // as soon as the menu closes.
            let hook = unsafe {
                let thread = windows::Win32::System::Threading::GetCurrentThreadId();
                SetWindowsHookExW(WH_MSGFILTER, Some(menu_filter), None, thread)
            };
            let chosen = self.show_menu(&bar[index].1, self.bar_menu_position(index));
            if let Ok(hook) = hook {
                // SAFETY: the hook was installed above.
                let _ = unsafe { UnhookWindowsHookEx(hook) };
            }
            self.menus.bar_position.set(None);
            self.repaint_chrome();
            position = self.menus.next.take();
            if let Some(action) = chosen {
                self.act(action);
                return;
            }
        }
    }

    /// Notes when a menu has appeared.
    pub fn menu_is_waiting(&self) {
        if let Some(started) = self.menus.started.take() {
            crate::log::timing("Open a menu", started.elapsed());
        }
    }

    /// Notes which kind of item is highlighted, for the arrow keys.
    pub fn menu_item_selected(&self, wparam: WPARAM, lparam: LPARAM) {
        let flags = MENU_ITEM_FLAGS(((wparam.0 >> 16) & 0xFFFF) as u32);
        let is_submenu = lparam.0 != self.menus.top.get();
        self.menus.in_submenu.set((is_submenu, flags.contains(MF_POPUP)));
    }

    /// Chooses the item whose name starts with the letter typed.
    pub fn menu_letter(&self, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let Some(typed) = char::from_u32((wparam.0 & 0xFFFF) as u32) else {
            return LRESULT(0);
        };
        let menu = HMENU(lparam.0 as *mut _);
        let items = self.menus.items.borrow();
        let starts_with = |position: &i32| {
            let mut info = MENUITEMINFOW {
                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_DATA,
                ..Default::default()
            };
            // SAFETY: the structure is live and its size is set.
            let found = unsafe { GetMenuItemInfoW(menu, *position as u32, true, &mut info) };
            let first = found.ok().and_then(|()| items.get(info.dwItemData)?.text.chars().next());
            first.is_some_and(|first| first.to_lowercase().eq(typed.to_lowercase()))
        };
        // SAFETY: the handle comes from Windows and is only inspected.
        let count = unsafe { GetMenuItemCount(Some(menu)) };
        let matches: Vec<i32> = (0..count).filter(starts_with).collect();
        match matches.as_slice() {
            [] => LRESULT(0),
            // Run the only match, but merely highlight the first of several.
            [only] => LRESULT((*only as isize) | ((MNC_EXECUTE as isize) << 16)),
            [first, ..] => LRESULT((*first as isize) | ((MNC_SELECT as isize) << 16)),
        }
    }

    pub fn measure_menu_item(&self, item: &mut MEASUREITEMSTRUCT) {
        let Some(drawn) = self.menus.items.borrow().get(item.itemData).cloned() else {
            return;
        };
        if drawn.is_separator {
            item.itemHeight = self.scale(SEPARATOR_HEIGHT) as u32;
            return;
        }
        let mut width =
            self.text_width(&drawn.text) + self.scale(LEFT_MARGIN) + self.scale(RIGHT_MARGIN);
        if !drawn.shortcut.is_empty() {
            width += self.text_width(drawn.shortcut) + self.scale(SHORTCUT_GAP);
        }
        // Windows adds the width of its own tick, for which we have no use.
        // SAFETY: the call has no memory safety requirements.
        width -= unsafe { GetSystemMetrics(SM_CXMENUCHECK) };
        item.itemWidth = width.max(self.scale(120)) as u32;
        item.itemHeight = self.scale(ITEM_HEIGHT) as u32;
    }

    pub unsafe fn draw_menu_item(&self, item: &DRAWITEMSTRUCT) {
        let Some(drawn) = self.menus.items.borrow().get(item.itemData).cloned() else {
            return;
        };
        let (theme, fonts) = (self.theme(), self.fonts());
        let area = item.rcItem;
        let is_highlighted = ((item.itemState.0 & ODS_SELECTED.0) != 0) && drawn.is_enabled;
        FillRect(item.hDC, &area, if is_highlighted { theme.hover } else { theme.panel });
        let middle = (area.top + area.bottom) / 2;
        if drawn.is_separator {
            let inset = self.scale(6);
            let line = RECT {
                left: area.left + inset,
                right: area.right - inset,
                top: middle,
                bottom: middle + 1,
            };
            FillRect(item.hDC, &line, theme.line);
            return;
        }
        let colours = &theme.colours;
        let colour = if drawn.is_enabled { colours.text } else { colours.faint_text };
        let format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
        let text_area = RECT {
            left: area.left + self.scale(LEFT_MARGIN),
            right: area.right - self.scale(RIGHT_MARGIN),
            ..area
        };
        // The first item for files is what a double-click does, so it is bold.
        let is_default = drawn.action == Some(Action::Command(Command::Open));
        let font = if is_default { fonts.bold } else { fonts.regular };
        draw_text(item.hDC, &drawn.text, font, colour, text_area, format);
        let shortcut_format = format | DT_RIGHT;
        let faint = colours.faint_text;
        draw_text(item.hDC, drawn.shortcut, fonts.regular, faint, text_area, shortcut_format);
        if let Some(picture) = drawn.picture.filter(|_| !drawn.is_checked) {
            let left = area.left + self.scale(7);
            self.draw_picture(item.hDC, picture, left, middle, drawn.is_enabled);
        }
        if drawn.is_checked {
            let (x, size) = (area.left + self.scale(10), self.scale(4));
            let tick = [(x, middle), (x + size, middle + size), (x + (size * 3), middle - size)];
            self.draw_lines(item.hDC, &tick, colour, self.scale(2));
        }
        if drawn.has_submenu {
            let (x, size) = (area.right - self.scale(12), self.scale(4));
            let arrow = [(x, middle - size), (x + size, middle), (x, middle + size)];
            self.draw_lines(item.hDC, &arrow, colour, self.scale(1));
            // Windows would draw its own arrow over the top, always in black.
            ExcludeClipRect(item.hDC, area.left, area.top, area.right, area.bottom);
        }
    }
}

/// Watches the messages of an open menu, so that moving along the menu bar by
/// mouse or keyboard opens the neighbouring menu.
unsafe extern "system" fn menu_filter(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(app) = APP.get().filter(|_| code == (MSGF_MENU as i32)) {
        let message = &*(lparam.0 as *const MSG);
        let menus = &app.menus;
        let current = menus.bar_position.get().unwrap_or(0);
        let count = app.menu_bar().len();
        let next = match message.message {
            WM_MOUSEMOVE => {
                let mut position = message.pt;
                let _ = ScreenToClient(app.window.get(), &mut position);
                app.bar_menu_at(position).filter(|index| *index != current)
            }
            WM_KEYDOWN => {
                let (in_submenu, on_submenu) = menus.in_submenu.get();
                let key = message.wParam.0 as u16;
                if (key == VK_RIGHT.0) && (!on_submenu) {
                    Some((current + 1) % count)
                } else if (key == VK_LEFT.0) && (!in_submenu) {
                    Some((current + count - 1) % count)
                } else {
                    None
                }
            }
            _ => None,
        };
        if next.is_some() {
            menus.next.set(next);
            let _ = EndMenu();
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}
