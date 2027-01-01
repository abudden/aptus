//! The main window: its state, commands and messages.
//!
//! Windows calls the window procedure again while it is still handling an
//! earlier message (for example, changing the number of rows asks for their
//! text).  So the state is held in separate cells, each borrowed only briefly
//! and never across a call that could send a message.

use aptus_core::bookmarks::{self, Bookmarks};
use aptus_core::command::Command;
use aptus_core::file_list::{Entry, Grouping, SortKey};
use aptus_core::helper_protocol::Request;
use aptus_core::i18n::{Text, Translations};
use aptus_core::listings::{Failure, Listings};
use aptus_core::location::Location;
use aptus_core::session::{Session, Step, Tab, View};
use aptus_core::state::{Layout, State, WindowPlacement};
use aptus_core::tree::NodeState;
use aptus_core::windows_path;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, GetClipboardOwner, COPYDATASTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::Shell::SetWindowSubclass;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::address::Pending;
use crate::chrome::Chrome;
use crate::drag::{self, Dragging};
use crate::external::External;
use crate::helper_client::HelperState;
use crate::io::{self, Io, Job, Reply};
use crate::list::{list_procedure, Side, COLUMNS};
use crate::operations::{Finished, Operations};
use crate::overlays::Overlays;
use crate::popup::Menus;
use crate::shell::{Drive, DriveKind, TypeCache};
use crate::theme::{self, Fonts, Theme};
use crate::watch::{Changed, Watcher};
use crate::win::{self, pointer, position_of, receive, send, wide, Mailbox, HANDLED};
use crate::{clipboard, keyboard, log, shell};

const WM_IO_REPLY: u32 = WM_APP + 1;
pub const WM_HELPER_EVENT: u32 = WM_APP + 2;
const WM_CHANGED: u32 = WM_APP + 3;
/// A change to files has been made, or has failed.
pub const WM_FINISHED: u32 = WM_APP + 6;
/// Moves the selection off a heading, once the list has finished changing it.
pub const WM_SKIP_HEADING: u32 = WM_APP + 4;
/// Runs the command at the given position in `Command::ALL`.
pub const WM_RUN_COMMAND: u32 = WM_APP + 5;
pub const WM_OVERLAY_EVENT: u32 = WM_APP + 7;
const WM_ASSOCIATIONS: u32 = WM_APP + 8;

pub const HELPER_TIMER: usize = 1;
const SAVE_TIMER: usize = 2;
pub const TEST_TIMER: usize = 3;
const CHANGE_TIMER: usize = 4;
const CHECK_TIMER: usize = 5;
pub const ADDRESS_TIMER: usize = 6;
pub const OVERLAY_TIMER: usize = 7;
const PHONE_TIMER: usize = 8;
/// Connecting a phone causes several messages, and Windows then needs a moment
/// to find out what it is.
const PHONE_DELAY_MS: u32 = 1_000;

/// How long to collect changes before reading the folders again.
const CHANGE_DELAY_MS: u32 = 100;
/// How often to see whether any folder is due to be checked.
const CHECK_INTERVAL_MS: u32 = 500;

/// How long to wait after a change before saving, so that several quick
/// changes are saved together.
const SAVE_DELAY_MS: u32 = 500;

/// The name of the main window's class, by which a second copy finds it.
pub const WINDOW_CLASS: PCWSTR = w!("AptusMain");

/// Whether a command can be used at the moment, and whether it is ticked.
pub struct CommandState {
    pub is_enabled: bool,
    pub is_checked: bool,
}

/// The space for each file when shown as large icons, on a standard screen.
pub const ICON_CELL: (i32, i32) = (104, 92);

pub struct App {
    pub window: Cell<HWND>,
    /// The box showing the current path.
    pub address: Cell<HWND>,
    /// The box for showing only some of the files.
    pub filter: Cell<HWND>,
    /// The box for typing a new name, which exists only while in use.
    pub edit: Cell<HWND>,
    pub sides: [Side; 2],
    pub chrome: Chrome,
    pub menus: Menus,
    pub helper: HelperState,
    pub overlays: Overlays,
    pub operations: Operations,
    pub external: External,
    pub options: crate::options::OptionsWindow,
    pub dragging: Dragging,
    /// Files that have been cut, and so are shown faintly.
    pub cut: RefCell<HashSet<Location>>,

    pub translations: Translations,
    pub types: TypeCache,
    /// The icons of individual files, or `None` while being read.
    pub icons: RefCell<HashMap<String, Option<i32>>>,
    theme: RefCell<Rc<Theme>>,
    fonts: RefCell<Rc<Fonts>>,
    pub dpi: Cell<u32>,
    /// A drawing surface used only for measuring text.
    measuring: HDC,

    io: RefCell<Option<Rc<Io>>>,
    pub listings: RefCell<Listings>,
    watcher: RefCell<Option<Rc<Watcher>>>,
    /// Folders that have changed since they were last read.
    changed: RefCell<HashSet<Location>>,
    drives: RefCell<Vec<Drive>>,
    /// The user's own folders, at the top of the tree.
    pub places: RefCell<Vec<Location>>,

    pub session: RefCell<Session>,
    pub layout: RefCell<Layout>,
    pub bookmarks: RefCell<Bookmarks>,
    /// Something the user should know, shown in the status bar.
    pub message: RefCell<Option<String>>,
    /// Whether that is a problem, rather than just information.
    pub is_warning: Cell<bool>,
    /// Text from the address box that is being looked up.
    pub pending_address: RefCell<Option<Pending>>,
    /// Where the last right-click menu appeared.
    pub menu_position: Cell<POINT>,
    /// The folder in the tree whose menu is open.
    pub menu_target: RefCell<Option<Location>>,
    /// The folder whose menu is open, whether in the tree or the list.
    pub menu_folder: RefCell<Option<Location>>,
    state_file: PathBuf,
    has_started: Cell<bool>,
    is_change_timer_running: Cell<bool>,
    /// Whether Alt has been used in a shortcut since it was pressed.
    pub alt_was_used: Cell<bool>,
}

thread_local! {
    pub static APP: Cell<Option<&'static App>> = const { Cell::new(None) };
}

/// How to start.
pub struct Options {
    /// Folders given on the command line.
    pub folders: Vec<Location>,
    pub state_file: PathBuf,
    pub settings_file: PathBuf,
    pub is_self_test: bool,
}

/// Opens the main window and runs until it is closed.
pub fn run(options: Options) {
    // SAFETY: ordinary single-threaded window creation and message handling.
    unsafe {
        // Icons require COM, and dragging requires the rest of OLE.
        let _ = OleInitialize(None);
        theme::register_fonts();
        // There is one per process and it is needed until exit, so leaking it
        // is simpler and safer than freeing it.
        let app: &'static App =
            Box::leak(Box::new(App::new(options.state_file, options.settings_file)));
        APP.set(Some(app));
        for folder in options.folders {
            app.session.borrow_mut().open_in_new_tab(folder);
        }
        if let Err(error) = app.create_window() {
            log::write(&format!("Could not create the window: {error}"));
            return;
        }
        log::timing("Start to window visible", win::time_since_process_start());
        app.show();
        app.overlays.is_test.set(options.is_self_test);
        if options.is_self_test {
            crate::self_test::start(app);
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            if crate::report::handle_key(&message)
                || crate::options::handle_message(app, &message)
                || keyboard::handle(app, &message)
            {
                continue;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// The folder to show when there is nothing better.
fn home() -> Location {
    std::env::var("USERPROFILE").map_or(Location::ThisPc, Location::Path)
}

/// Converts typed text to a location, resolving `..` and relative paths
/// without touching the disk.
pub fn typed_location(text: &str) -> Option<Location> {
    let path = PathBuf::from(windows_path::normalise(text)?);
    let path = std::path::absolute(&path).unwrap_or(path);
    windows_path::normalise(&path.to_string_lossy()).map(Location::Path)
}

impl App {
    fn new(state_file: PathBuf, settings_file: PathBuf) -> App {
        const DEFAULT_DPI: u32 = 96;
        let state = aptus_core::store::load(&state_file, |text| State::from_text(text, home()))
            .unwrap_or_else(|| State::new(home()));
        App {
            window: Cell::default(),
            address: Cell::default(),
            filter: Cell::default(),
            edit: Cell::default(),
            sides: Default::default(),
            chrome: Chrome::default(),
            menus: Menus::default(),
            helper: HelperState::default(),
            overlays: Overlays::default(),
            operations: Operations::default(),
            dragging: Dragging::default(),
            cut: RefCell::default(),
            translations: Translations::uk_english(),
            types: TypeCache::default(),
            icons: RefCell::default(),
            theme: RefCell::new(Rc::new(Theme::new(state.layout.dark))),
            fonts: RefCell::new(Rc::new(Fonts::new(DEFAULT_DPI, state.layout.condensed))),
            dpi: Cell::new(DEFAULT_DPI),
            // SAFETY: the call has no memory safety requirements.
            measuring: unsafe { CreateCompatibleDC(None) },
            io: RefCell::new(None),
            listings: RefCell::default(),
            watcher: RefCell::new(None),
            changed: RefCell::default(),
            drives: RefCell::default(),
            places: RefCell::default(),
            session: RefCell::new(state.session),
            layout: RefCell::new(state.layout),
            bookmarks: RefCell::new(state.bookmarks),
            message: RefCell::new(None),
            is_warning: Cell::new(false),
            pending_address: RefCell::default(),
            menu_position: Cell::default(),
            menu_target: RefCell::default(),
            menu_folder: RefCell::default(),
            options: Default::default(),
            external: External::new(settings_file),
            state_file,
            has_started: Cell::new(false),
            is_change_timer_running: Cell::new(false),
            alt_was_used: Cell::new(false),
        }
    }

    // Cloning the `Rc` means nothing stays borrowed while drawing.
    pub fn theme(&self) -> Rc<Theme> {
        self.theme.borrow().clone()
    }

    pub fn fonts(&self) -> Rc<Fonts> {
        self.fonts.borrow().clone()
    }

    /// The background threads, which can start once the window exists.
    pub fn io(&self) -> Rc<Io> {
        let mut io = self.io.borrow_mut();
        let create = || Rc::new(Io::new(Mailbox::new(self.window.get()), WM_IO_REPLY));
        io.get_or_insert_with(create).clone()
    }

    fn watcher(&self) -> Rc<Watcher> {
        let mut watcher = self.watcher.borrow_mut();
        let create = || Rc::new(Watcher::new(Mailbox::new(self.window.get()), WM_CHANGED));
        watcher.get_or_insert_with(create).clone()
    }

    /// Converts a size designed for a standard screen to this one.
    pub fn scale(&self, size: i32) -> i32 {
        (size * (self.dpi.get() as i32)) / 96
    }

    pub fn text_width(&self, text: &str) -> i32 {
        self.width_in(text, self.fonts().regular)
    }

    pub fn bold_text_width(&self, text: &str) -> i32 {
        self.width_in(text, self.fonts().bold)
    }

    fn width_in(&self, text: &str, font: HFONT) -> i32 {
        let text: Vec<u16> = text.encode_utf16().collect();
        if text.is_empty() {
            return 0;
        }
        let mut size = SIZE::default();
        // SAFETY: the surface lives as long as the program, and the font as
        // long as this call.
        unsafe {
            let previous = SelectObject(self.measuring, font.into());
            let _ = GetTextExtentPoint32W(self.measuring, &text, &mut size);
            SelectObject(self.measuring, previous);
        }
        size.cx
    }

    // ----- Creating and arranging the window -----

    unsafe fn create_window(&self) -> Result<()> {
        let instance = GetModuleHandleW(None)?;
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_STANDARD_CLASSES,
        })
        .ok()?;
        let class = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(window_procedure),
            hInstance: instance.into(),
            lpszClassName: WINDOW_CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: win::app_icon(SM_CXICON),
            ..Default::default()
        };
        RegisterClassW(&class);
        let title = wide(self.translations.get(Text::WindowTitle));
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WINDOW_CLASS,
            pointer(&title),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        self.window.set(window);
        let small_icon = win::app_icon(SM_CXSMICON);
        send(window, WM_SETICON, ICON_SMALL as usize, small_icon.0 as isize);
        self.create_tip();
        self.address.set(self.create_child(w!("EDIT"), ES_AUTOHSCROLL as u32)?);
        self.filter.set(self.create_child(w!("EDIT"), ES_AUTOHSCROLL as u32)?);
        // Show what the box is for while it is empty and not in use.
        let hint = wide(self.translations.get(Text::FilterHint));
        send(self.filter.get(), EM_SETCUEBANNER, 0, hint.as_ptr() as isize);
        for (index, side) in self.sides.iter().enumerate() {
            side.tree.control.set(self.create_tree(index)?);
            side.list.set(self.create_list(index)?);
        }
        drag::accept_drops(window);
        let _ = AddClipboardFormatListener(window);
        self.apply_theme();
        self.set_dpi(GetDpiForWindow(window));
        let is_maximised = self.restore_placement();
        let _ = ShowWindow(window, if is_maximised { SW_SHOWMAXIMIZED } else { SW_SHOW });
        let _ = SetFocus(Some(self.sides[0].list.get()));
        Ok(())
    }

    /// Creates a control, hidden and without a size until arranged.
    pub unsafe fn create_child(&self, class: PCWSTR, style: u32) -> Result<HWND> {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            w!(""),
            WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE(style),
            0,
            0,
            0,
            0,
            Some(self.window.get()),
            None,
            Some(GetModuleHandleW(None)?.into()),
            None,
        )
    }

    unsafe fn create_list(&self, index: usize) -> Result<HWND> {
        let style =
            LVS_REPORT | LVS_OWNERDATA | LVS_SHAREIMAGELISTS | LVS_SHOWSELALWAYS | LVS_AUTOARRANGE;
        let list = self.create_child(w!("SysListView32"), style)?;
        let extended = (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_INFOTIP) as usize;
        send(list, LVM_SETEXTENDEDLISTVIEWSTYLE, extended, extended as isize);
        send(list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, TypeCache::image_list().0);
        send(list, LVM_SETIMAGELIST, LVSIL_NORMAL as usize, TypeCache::large_image_list().0);
        // Ask whether a file has been cut whenever its row is drawn.
        send(list, LVM_SETCALLBACKMASK, LVIS_CUT.0 as usize, 0);
        let _ = SetWindowSubclass(list, Some(list_procedure), 1, index);
        for (position, (_, key)) in COLUMNS.iter().enumerate() {
            let column = LVCOLUMNW {
                mask: LVCF_WIDTH | LVCF_FMT | LVCF_SUBITEM,
                fmt: if *key == SortKey::Size { LVCFMT_RIGHT } else { LVCFMT_LEFT },
                iSubItem: position as i32,
                ..Default::default()
            };
            send(list, LVM_INSERTCOLUMNW, position, &column as *const _ as isize);
        }
        Ok(list)
    }

    /// Puts the window where it was last time, returning whether it should be
    /// maximised.
    unsafe fn restore_placement(&self) -> bool {
        let window = self.window.get();
        let saved = self.layout.borrow().window;
        let Some(saved) = saved else {
            let (width, height) = (self.scale(1100), self.scale(680));
            let _ = SetWindowPos(window, None, 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER);
            return false;
        };
        let area = RECT {
            left: saved.left,
            top: saved.top,
            right: saved.left + saved.width.max(300),
            bottom: saved.top + saved.height.max(200),
        };
        // That screen may have been unplugged since.
        if !MonitorFromRect(&area, MONITOR_DEFAULTTONULL).is_invalid() {
            let placement = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                showCmd: SW_HIDE.0 as u32,
                rcNormalPosition: area,
                ..Default::default()
            };
            let _ = SetWindowPlacement(window, &placement);
        }
        saved.maximised
    }

    unsafe fn remember_placement(&self) {
        let window = self.window.get();
        let mut placement = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(window, &mut placement).is_ok() {
            let area = placement.rcNormalPosition;
            self.layout.borrow_mut().window = Some(WindowPlacement {
                left: area.left,
                top: area.top,
                width: area.right - area.left,
                height: area.bottom - area.top,
                maximised: IsZoomed(window).as_bool(),
            });
            self.save_soon();
        }
    }

    /// Rebuilds everything that depends on the screen scaling.
    fn set_dpi(&self, dpi: u32) {
        let dpi = dpi.max(1);
        self.dpi.set(dpi);
        self.create_fonts();
        for side in &self.sides {
            let (width, height) = (self.scale(ICON_CELL.0), self.scale(ICON_CELL.1));
            let spacing = ((height << 16) | width) as isize;
            send(side.list.get(), LVM_SETICONSPACING, 0, spacing);
        }
        self.arrange();
    }

    /// Gives every control a font of the right size and width.
    fn create_fonts(&self) {
        let is_condensed = self.layout.borrow().condensed;
        let fonts = Rc::new(Fonts::new(self.dpi.get(), is_condensed));
        // Keep the old fonts alive until every control has the new ones.
        let old_fonts = self.fonts.replace(fonts.clone());
        send(self.address.get(), WM_SETFONT, fonts.regular.0 as usize, 1);
        send(self.filter.get(), WM_SETFONT, fonts.regular.0 as usize, 1);
        for side in &self.sides {
            send(side.list.get(), WM_SETFONT, fonts.regular.0 as usize, 1);
            send(side.tree.control.get(), WM_SETFONT, fonts.regular.0 as usize, 1);
        }
        self.set_tip_font();
        drop(old_fonts);
    }

    /// One half of the area below the tabs, or all of it if there is no split.
    fn half_area(&self, side: usize) -> RECT {
        let content = self.areas().content;
        if !self.session.borrow().tab().is_split() {
            return content;
        }
        let middle = (content.left + content.right) / 2;
        if side == 0 {
            RECT { right: middle - self.scale(1), ..content }
        } else {
            RECT { left: middle + self.scale(1), ..content }
        }
    }

    /// Where a side's path is shown.  Only a split tab needs this, as otherwise
    /// the address box shows it.
    pub fn heading_area(&self, side: usize) -> Option<RECT> {
        const HEIGHT: i32 = 22;
        let area = self.half_area(side);
        let is_split = self.session.borrow().tab().is_split();
        is_split.then(|| RECT { bottom: area.top + self.scale(HEIGHT), ..area })
    }

    /// The tree and list of one side.
    pub fn side_area(&self, side: usize) -> RECT {
        let area = self.half_area(side);
        RECT { top: self.heading_area(side).map_or(area.top, |heading| heading.bottom), ..area }
    }

    /// Where one side's list of files goes.
    pub fn list_area(&self, side: usize) -> RECT {
        let area = self.side_area(side);
        RECT { left: self.splitter_area(side).map_or(area.left, |splitter| splitter.right), ..area }
    }

    /// Where one side's directory tree goes, if it is shown.
    fn tree_area(&self, side: usize) -> Option<RECT> {
        let splitter = self.splitter_area(side)?;
        let area = self.side_area(side);
        // Leave a gap below any pinned folders, for a dividing line.
        let pins_end = self.fixed_pins(side).last().map(|(pin, _)| pin.bottom + self.scale(5));
        Some(RECT { top: pins_end.unwrap_or(area.top), right: splitter.left, ..area })
    }

    /// The pinned folders that stay on screen above a tree, and where they go.
    /// Any that do not fit into half the height scroll with the tree instead.
    pub fn fixed_pins(&self, side: usize) -> Vec<(RECT, Location)> {
        const ROW_HEIGHT: i32 = 19;
        let Some(splitter) = self.splitter_area(side) else {
            return Vec::new();
        };
        if !self.session.borrow().tab().pins_stay_visible {
            return Vec::new();
        }
        let area = self.side_area(side);
        let height = self.scale(ROW_HEIGHT);
        let most = ((area.bottom - area.top) / (2 * height)).max(0) as usize;
        let place = |(row, location): (usize, &Location)| {
            let top = area.top + self.scale(2) + ((row as i32) * height);
            let area = RECT { left: area.left, right: splitter.left, top, bottom: top + height };
            (area, location.clone())
        };
        self.bookmarks.borrow().pinned.iter().take(most).enumerate().map(place).collect()
    }

    /// The narrow gap between the tree and the list, which can be dragged.
    pub fn splitter_area(&self, side: usize) -> Option<RECT> {
        if !self.session.borrow().tab().tree_visible {
            return None;
        }
        let area = self.side_area(side);
        let (wanted, gap) = (self.scale(self.layout.borrow().tree_width), self.scale(4));
        // Always leave some of both sides visible.
        let widest = ((area.right - area.left) * 3) / 4;
        let left = area.left + wanted.min(widest);
        Some(RECT { left, right: left + gap, ..area })
    }

    /// Changes the width of the trees while the gap is dragged.
    pub fn splitter_dragged(&self, side: usize, x: i32) {
        const NARROWEST: i32 = 80;
        const WIDEST: i32 = 1200;
        let width = ((x - self.side_area(side).left) * 96) / (self.dpi.get() as i32);
        self.layout.borrow_mut().tree_width = width.clamp(NARROWEST, WIDEST);
        self.arrange();
        self.save_soon();
    }

    /// Moves the controls to suit the window and the active tab.
    pub fn arrange(&self) {
        let place = |control: HWND, area: RECT, is_visible: bool| {
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            // SAFETY: the controls are ours.
            unsafe {
                let (width, height) = (width.max(0), height.max(0));
                let _ = MoveWindow(control, area.left, area.top, width, height, true);
                let _ = ShowWindow(control, if is_visible { SW_SHOWNA } else { SW_HIDE });
            }
        };
        // The text sits at the top of an edit control, so make it only as tall
        // as one line and centre that.
        let inner = |area: RECT, right_margin: i32| {
            let line = self.scale(17);
            let top = area.top + ((area.bottom - area.top - line) / 2);
            RECT {
                left: area.left + self.scale(8),
                right: area.right - self.scale(right_margin),
                top,
                bottom: top + line,
            }
        };
        place(self.address.get(), inner(self.address_area(), 6), true);
        // Leave room for the button that clears it.
        place(self.filter.get(), inner(self.filter_area(), 22), true);

        for (index, side) in self.sides.iter().enumerate() {
            let is_shown = self
                .location_of(index)
                .is_some_and(|location| self.failure_of(&location).is_none());
            let area = self.list_area(index);
            place(side.list.get(), area, is_shown);
            let width = area.right - area.left;
            if side.width.replace(width) != width {
                self.fit_columns(index);
            }
            let has_pane = self.location_of(index).is_some();
            let tree_area = self.tree_area(index).filter(|_| has_pane);
            place(side.tree.control.get(), tree_area.unwrap_or_default(), tree_area.is_some());
            if tree_area.is_some() {
                self.fit_tree_column(index);
                // A different height can change how many pins fit above.
                let pane = self.session.borrow().tab().panes.get(index).cloned();
                let is_changed = self.fixed_pins(index).len() != side.tree.fixed_pins.get();
                if let Some(pane) = pane.filter(|_| is_changed) {
                    self.show_tree(index, &pane);
                }
            }
        }
        self.repaint_chrome();
    }

    fn apply_theme(&self) {
        let theme = self.theme();
        theme::apply_to_frame(self.window.get(), theme.is_dark);
        theme::apply_to_control(self.chrome.tip.get(), theme.is_dark);
        let background = theme.colours.background.0 as isize;
        for side in &self.sides {
            for list in [side.list.get(), side.tree.control.get()] {
                theme::apply_to_control(list, theme.is_dark);
                send(list, LVM_SETBKCOLOR, 0, background);
                send(list, LVM_SETTEXTBKCOLOR, 0, background);
                send(list, LVM_SETTEXTCOLOR, 0, theme.colours.text.0 as isize);
            }
        }
        self.repaint_all();
    }

    fn repaint_all(&self) {
        // SAFETY: the window handle is ours.
        unsafe {
            let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME;
            let _ = RedrawWindow(Some(self.window.get()), None, None, flags);
        }
    }

    // ----- Showing the active tab -----

    /// Changes the tabs in some way, and then shows and saves the result.
    pub fn change(&self, change: impl FnOnce(&mut Session)) {
        self.remember();
        self.message.replace(None);
        change(&mut self.session.borrow_mut());
        self.show();
        self.save_soon();
    }

    /// Makes the window match the active tab.
    pub fn show(&self) {
        let tab = self.session.borrow().tab().clone();
        for pane in &tab.panes {
            // Show what is already known at once, and check it meanwhile.
            self.read(&pane.location);
        }
        self.show_known();
        let title = self.tab_title(&tab);
        let title = self.translations.format(Text::WindowTitleFolder, &[("folder", &title)]);
        let title = wide(&title);
        // SAFETY: the window is ours and the text is live.
        let _ = unsafe { SetWindowTextW(self.window.get(), pointer(&title)) };
        self.show_address();
        self.show_filter();
    }

    /// Shows what has been read so far, without reading anything.
    fn show_known(&self) {
        let tab = self.session.borrow().tab().clone();
        for (index, pane) in tab.panes.iter().enumerate() {
            self.show_side(index, pane);
            if tab.tree_visible {
                self.show_tree(index, pane);
            }
        }
        self.watch_visible_folders();
        self.arrange();
        if tab.tree_visible {
            for index in 0..tab.panes.len() {
                self.seek_current(index);
            }
        }
        self.select_awaited();
    }

    /// Puts the current path back into the address box.
    pub fn show_address(&self) {
        let location = self.session.borrow().tab().pane().location.clone();
        let text = wide(&self.place_name(&location));
        send(self.address.get(), WM_SETTEXT, 0, text.as_ptr() as isize);
    }

    /// Puts the active side's filter into its box.
    fn show_filter(&self) {
        let text = self.session.borrow().tab().pane().filter.clone();
        // Setting the same text would needlessly move the caret.
        if win::text_of_control(self.filter.get()) != text {
            let text = wide(&text);
            send(self.filter.get(), WM_SETTEXT, 0, text.as_ptr() as isize);
        }
    }

    /// Shows only the files whose names contain the text in the filter box.
    fn filter_was_typed(&self) {
        let text = win::text_of_control(self.filter.get());
        let is_new = self.session.borrow().tab().pane().filter != text;
        if is_new {
            self.remember();
            self.session.borrow_mut().tab_mut().pane_mut().filter = text;
            self.show_known();
        }
    }

    pub fn clear_filter(&self) {
        send(self.filter.get(), WM_SETTEXT, 0, w!("").0 as isize);
        self.filter_was_typed();
    }

    pub fn focus_list(&self) {
        // SAFETY: the control is ours.
        let _ = unsafe { SetFocus(Some(self.sides[self.active_side()].list.get())) };
    }

    pub fn active_side(&self) -> usize {
        self.session.borrow().tab().active_pane.min(self.sides.len() - 1)
    }

    /// Makes one side of a split tab the active one.
    pub fn activate_side(&self, index: usize) {
        {
            let mut session = self.session.borrow_mut();
            let tab = session.tab_mut();
            if (index >= tab.panes.len()) || (index == tab.active_pane) {
                return;
            }
            tab.active_pane = index;
        }
        self.show_address();
        self.show_filter();
        self.repaint_chrome();
        self.save_soon();
    }

    pub fn location_of(&self, side: usize) -> Option<Location> {
        self.session.borrow().tab().panes.get(side).map(|pane| pane.location.clone())
    }

    // ----- Reading folders -----

    /// Starts reading a folder, unless that is already happening.
    pub fn read(&self, location: &Location) {
        let should_start = self.listings.borrow_mut().request(location);
        if should_start {
            self.io().start(Job::Read(location.clone()));
        }
    }

    pub fn entries_of(&self, location: &Location) -> Option<Rc<Vec<Entry>>> {
        self.listings.borrow().entries(location)
    }

    pub fn failure_of(&self, location: &Location) -> Option<Failure> {
        self.listings.borrow().failure(location)
    }

    fn received(&self, reply: Reply) {
        match reply {
            Reply::Read { location, result, taken } => {
                log::timing("Read a folder", taken);
                self.folder_was_read(&location, result, taken);
            }
            Reply::Drives { drives, places, taken } => {
                let locations = drives.iter().map(|drive| drive.location.clone()).collect();
                self.drives.replace(drives);
                self.places.replace(places);
                let entries = self
                    .drives
                    .borrow()
                    .iter()
                    .map(|drive| Entry {
                        name: self.name_of_drive(drive),
                        is_folder: true,
                        ..Entry::default()
                    })
                    .collect();
                self.remember();
                let this_pc = Location::ThisPc;
                self.listings.borrow_mut().receive(&this_pc, Ok(entries), taken);
                self.listings.borrow_mut().set_subfolders(&this_pc, locations);
                self.show_known();
            }
            Reply::Nearest { wanted, found } => {
                // The user may have gone elsewhere while this was happening.
                let is_still_there = self.session.borrow().tab().pane().location == wanted;
                if is_still_there {
                    self.navigate(found);
                }
            }
            Reply::Icon { path, icon } => {
                self.icons.borrow_mut().insert(path, Some(icon));
                for side in &self.sides {
                    // SAFETY: the control is ours.
                    let _ = unsafe { InvalidateRect(Some(side.list.get()), None, false) };
                }
            }
            Reply::PhonesChanged => self.read(&Location::ThisPc),
            Reply::Settings(news) => self.settings_were_read(news),
            Reply::Handlers { extension, handlers } => self.handlers_found(extension, handlers),
            Reply::OverlayIcons(icons) => self.overlay_icons_loaded(icons),
            Reply::Looked { typed, found } => self.address_was_looked_up(&typed, found),
            Reply::Completing { typed, entries } => self.address_was_completed(&typed, &entries),
            Reply::Saved(Ok(())) => {}
            Reply::Saved(Err(error)) => {
                let reason = error.to_string();
                self.tell(self.translations.format(Text::StatusCannotSave, &[("reason", &reason)]));
            }
        }
    }

    fn folder_was_read(
        &self,
        location: &Location,
        result: std::result::Result<Vec<Entry>, Failure>,
        taken: Duration,
    ) {
        // Keep the selection of a folder that is about to be shown afresh.
        self.remember();
        let received = self.listings.borrow_mut().receive(location, result, taken);
        if received.read_again {
            self.read(location);
        }
        if received.is_changed {
            self.overlays_may_have_changed();
            self.show_known();
            if let Some(entries) = self.entries_of(location) {
                let files = entries.iter().filter(|entry| !entry.is_folder);
                self.learn_handlers(files.map(|entry| entry.name.as_str()));
            }
        }
        self.finish_starting();
    }

    // ----- Keeping up to date -----

    /// The folders in the active tab: those listed, and those open in a tree.
    fn visible_folders(&self) -> HashSet<Location> {
        let tab = self.session.borrow().tab().clone();
        let mut folders: HashSet<Location> =
            tab.panes.iter().map(|pane| pane.location.clone()).collect();
        if tab.tree_visible {
            for side in 0..tab.panes.len() {
                let rows = self.tree_rows(side);
                let open = rows
                    .into_iter()
                    .filter(|row| (row.state != NodeState::Closed) && (!row.is_pinned));
                folders.extend(open.map(|row| row.location));
            }
        }
        folders
    }

    pub fn watch_visible_folders(&self) {
        self.watcher().set_interest(self.visible_folders());
    }

    /// Another program has changed something on a watched disk.
    fn note_changes(&self, changed: Changed) {
        // If details were lost, any visible folder could have changed.
        let folders = changed.folders.unwrap_or_else(|| {
            let watcher = self.watcher();
            let folders = self.visible_folders();
            folders.into_iter().filter(|folder| watcher.is_watched(folder)).collect()
        });
        self.changed.borrow_mut().extend(folders);
        // Do not restart the timer, or constant changes would never be shown.
        // SAFETY: the timer belongs to our window.
        unsafe {
            if !self.is_change_timer_running.replace(true) {
                SetTimer(Some(self.window.get()), CHANGE_TIMER, CHANGE_DELAY_MS, None);
            }
        }
    }

    fn read_changes(&self) {
        // SAFETY: the timer belongs to our window.
        let _ = unsafe { KillTimer(Some(self.window.get()), CHANGE_TIMER) };
        self.is_change_timer_running.set(false);
        let visible = self.visible_folders();
        for folder in self.changed.take() {
            // Other tabs read their folders when they are next shown.
            if visible.contains(&folder) {
                self.read(&folder);
            }
        }
    }

    /// Checks folders on drives that do not report changes, and tries again
    /// those that could not be opened.
    fn check_unwatched(&self) {
        let now = Instant::now();
        let watcher = self.watcher();
        let listed: Vec<Location> =
            self.session.borrow().tab().panes.iter().map(|pane| pane.location.clone()).collect();
        let mut due: Vec<Location> = Vec::new();
        for folder in &listed {
            let has_failed = self.failure_of(folder).is_some();
            let needs_checking = has_failed || (!watcher.is_watched(folder));
            if needs_checking && self.listings.borrow().is_due(folder, now) {
                due.push(folder.clone());
            }
        }
        // For the tree, try only one failed folder on each drive, because
        // each attempt could keep that drive busy for a long time.
        let mut tried: HashSet<String> = listed
            .iter()
            .filter(|folder| self.failure_of(folder).is_some())
            .map(Location::root)
            .collect();
        for folder in self.visible_folders() {
            let has_failed = self.failure_of(&folder).is_some();
            let is_due = has_failed && self.listings.borrow().is_due(&folder, now);
            if is_due && tried.insert(folder.root()) {
                due.push(folder);
            }
        }
        for folder in due {
            self.read(&folder);
        }
    }

    /// Checks everything on screen, as changes may have been missed.
    fn check_all(&self) {
        if self.has_started.get() {
            for folder in self.visible_folders() {
                self.read(&folder);
            }
            self.read(&Location::ThisPc);
        }
    }

    fn look_for_phones(&self) {
        // SAFETY: the timer belongs to our window.
        let _ = unsafe { KillTimer(Some(self.window.get()), PHONE_TIMER) };
        self.io().start(Job::FindPhones);
    }

    /// Looks at the settings again, unless the window is still being created.
    fn check_settings_later(&self) {
        if self.has_started.get() {
            self.check_settings();
        }
    }

    /// Forgets folders that no tab shows, so that memory use stays small.
    fn forget_unused_folders(&self) {
        let mut wanted = HashSet::from([Location::ThisPc]);
        for tab in self.session.borrow().tabs() {
            for pane in &tab.panes {
                wanted.insert(pane.location.clone());
                wanted.extend(pane.expanded.iter().cloned());
            }
        }
        self.listings.borrow_mut().retain(&wanted);
    }

    /// Does the work deliberately left until the first folder is on screen.
    fn finish_starting(&self) {
        if self.has_started.replace(true) {
            return;
        }
        // SAFETY: the window handle is ours.
        unsafe {
            let flags = RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW;
            let _ = RedrawWindow(Some(self.window.get()), None, None, flags);
            // Make sure the drawing has happened, not merely been queued.
            let _ = GdiFlush();
        }
        log::timing("Start to first complete paint", win::time_since_process_start());
        self.start_helper();
        self.check_settings();
        self.look_for_phones();
        shell::watch_associations(self.window.get(), WM_ASSOCIATIONS);
        // SAFETY: the timer belongs to our window.
        unsafe { SetTimer(Some(self.window.get()), CHECK_TIMER, CHECK_INTERVAL_MS, None) };
        // The names of the drives are needed for tabs as well as This PC.
        if self.listings.borrow().is_unknown(&Location::ThisPc) {
            self.read(&Location::ThisPc);
        }
    }

    // ----- Names -----

    fn name_of_drive(&self, drive: &Drive) -> String {
        let letter = drive.letter.to_string();
        let kind = self.translations.get(match drive.kind {
            DriveKind::Local => Text::DriveLocal,
            DriveKind::Removable => Text::DriveRemovable,
            DriveKind::Network => Text::DriveNetwork,
            DriveKind::Optical => Text::DriveOptical,
            DriveKind::Phone => Text::DrivePhone,
        });
        let name = drive.label.as_deref().unwrap_or(kind);
        if drive.kind == DriveKind::Phone {
            return name.to_string();
        }
        self.translations.format(Text::DriveNamed, &[("name", name), ("letter", &letter)])
    }

    /// The name of a drive, if the location is one that is known.
    pub fn drive_name(&self, location: &Location) -> Option<String> {
        let drives = self.drives.borrow();
        drives
            .iter()
            .find(|drive| drive.location == *location)
            .map(|drive| self.name_of_drive(drive))
    }

    /// The type of a drive listed in This PC.
    pub fn drive_type(&self, entry: &Entry) -> String {
        let drives = self.drives.borrow();
        let drive = drives.iter().find(|drive| self.name_of_drive(drive) == entry.name);
        let text = match drive.map(|drive| drive.kind) {
            Some(DriveKind::Local) => Text::DriveLocal,
            Some(DriveKind::Removable) => Text::DriveRemovable,
            Some(DriveKind::Network) => Text::DriveNetwork,
            Some(DriveKind::Optical) => Text::DriveOptical,
            Some(DriveKind::Phone) => Text::DrivePhone,
            None => return String::new(),
        };
        self.translations.get(text).to_string()
    }

    /// The location of an entry in a folder.
    pub fn target_of(&self, folder: &Location, entry: &Entry) -> Location {
        if *folder == Location::ThisPc {
            let drives = self.drives.borrow();
            let drive = drives.iter().find(|drive| self.name_of_drive(drive) == entry.name);
            return drive.map_or(Location::ThisPc, |drive| drive.location.clone());
        }
        folder.child(&entry.name)
    }

    /// The full path of a place, or whatever stands in for one.
    pub fn place_name(&self, location: &Location) -> String {
        match location {
            Location::ThisPc => self.translations.get(Text::PlaceThisPc).to_string(),
            Location::Path(text) | Location::Phone(text) => text.clone(),
        }
    }

    /// The short name of a place, without the folders leading to it.
    pub fn short_name(&self, location: &Location) -> String {
        self.drive_name(location)
            .or_else(|| location.name().map(str::to_string))
            .unwrap_or_else(|| self.place_name(location))
    }

    pub fn tab_title(&self, tab: &Tab) -> String {
        tab.custom_name.clone().unwrap_or_else(|| self.short_name(&tab.pane().location))
    }

    // ----- Going places -----

    pub fn navigate(&self, location: Location) {
        self.change(|session| {
            session.open(location);
        });
    }

    /// Opens folders and files: folders in Aptus, files in their own program.
    pub fn open_items(&self, items: Vec<(Location, Entry)>) {
        let (folders, files): (Vec<_>, Vec<_>) =
            items.into_iter().partition(|(_, entry)| entry.is_folder);
        let (on_phone, files): (Vec<_>, Vec<_>) =
            files.into_iter().map(|(file, _)| file).partition(Location::is_on_phone);
        for file in files {
            self.open_with_helper(&file);
        }
        if !on_phone.is_empty() {
            self.open_from_phone(on_phone);
        }
        match folders.as_slice() {
            [] => {}
            [(folder, _)] => self.navigate(folder.clone()),
            _ => self.open_in_new_tabs(folders.into_iter().map(|(folder, _)| folder).collect()),
        }
    }

    pub fn open_in_new_tabs(&self, folders: Vec<Location>) {
        if !folders.is_empty() {
            self.change(|session| {
                for folder in folders {
                    session.open_in_new_tab(folder);
                }
            });
        }
    }

    /// Opens a file in the helper, because the program that handles it may
    /// involve someone else's extension.
    pub fn open_with_helper(&self, location: &Location) {
        if let Some(path) = location.as_path() {
            self.ask_helper(&Request::Open { path: path.to_string() });
        }
    }

    fn open_in_explorer(&self, location: &Location) {
        let mut explorer = std::process::Command::new("explorer.exe");
        if let Some(path) = location.as_path() {
            // Explorer has its own rules for quotation marks.
            explorer.raw_arg(format!("\"{path}\""));
        }
        if let Err(error) = explorer.spawn() {
            let reason = error.to_string();
            self.tell(self.translations.format(Text::StatusHelperProblem, &[("reason", &reason)]));
        }
    }

    pub fn close_tab(&self, index: usize) {
        self.change(|session| {
            session.close(index);
        });
        self.forget_unused_folders();
    }

    // ----- Messages to the user -----

    /// Shows information in the status bar until the user does something else.
    pub fn mention(&self, message: String) {
        self.is_warning.set(false);
        self.message.replace(Some(message));
        self.repaint_chrome();
    }

    /// Does the same for a problem, in a colour that stands out.
    pub fn tell(&self, message: String) {
        self.is_warning.set(true);
        self.message.replace(Some(message));
        self.repaint_chrome();
    }

    // ----- Commands -----

    /// The folder whose menu is open, or the one being viewed.
    fn chosen_folder(&self) -> Location {
        let chosen = self.menu_folder.borrow().clone();
        chosen.unwrap_or_else(|| self.session.borrow().tab().pane().location.clone())
    }

    pub fn command_text(&self, command: Command) -> String {
        let is_locked = self.session.borrow().tab().locked;
        if (command == Command::LockTab) && is_locked {
            return self.translations.get(Text::UnlockTab).to_string();
        }
        let folder = self.chosen_folder();
        if (command == Command::ToggleFavourite)
            && self.bookmarks.borrow().favourites.contains(&folder)
        {
            return self.translations.get(Text::RemoveFavourite).to_string();
        }
        if (command == Command::TogglePin) && self.bookmarks.borrow().pinned.contains(&folder) {
            return self.translations.get(Text::UnpinFolder).to_string();
        }
        if let Some(text) = self.undo_text().filter(|_| command == Command::Undo) {
            return self.translations.get(text).to_string();
        }
        self.translations.command(command).to_string()
    }

    /// The toolbar's buttons.
    pub fn toolbar_commands(&self) -> &'static [Command] {
        &[Command::Back, Command::Forward, Command::Up, Command::NewFolder, Command::NewTextFile]
    }

    /// Whether commands would apply to something on a phone.
    pub fn is_on_phone(&self) -> bool {
        // The folder whose menu is open takes precedence over that viewed.
        self.chosen_folder().is_on_phone()
    }

    pub fn command_state(&self, command: Command) -> CommandState {
        let session = self.session.borrow();
        let tab = session.tab();
        let pane = tab.pane();
        let layout = self.layout.borrow();
        let is_enabled = match command {
            Command::Back => !pane.back.is_empty(),
            Command::Forward => !pane.forward.is_empty(),
            Command::Up => pane.location.parent().is_some(),
            Command::CloseTab => (!tab.locked) && (session.tabs().len() > 1),
            Command::UndoCloseTab => session.can_undo_close(),
            Command::Undo => self.undo_text().is_some(),
            Command::Paste => (pane.location != Location::ThisPc) && clipboard::has_files(),
            Command::NewFolder | Command::NewTextFile | Command::NewShortcut => {
                pane.location.as_path().is_some()
            }
            Command::OtherSide => tab.is_split(),
            // Windows can only show headings between rows of details.
            Command::GroupByType => pane.view == View::Details,
            _ => true,
        };
        let is_enabled = is_enabled && (!(command.needs_path() && self.is_on_phone()));
        let is_checked = match command {
            Command::SplitView => tab.is_split(),
            Command::ViewDetails => pane.view == View::Details,
            Command::ViewLargeIcons => pane.view == View::LargeIcons,
            Command::ShowTree => tab.tree_visible,
            Command::KeepPinsVisible => tab.pins_stay_visible,
            Command::ShowHidden => layout.show_hidden,
            Command::DarkMode => layout.dark,
            Command::CondensedText => layout.condensed,
            Command::SortByName => pane.sort.key == SortKey::Name,
            Command::SortByModified => pane.sort.key == SortKey::Modified,
            Command::SortByType => pane.sort.key == SortKey::Type,
            Command::SortBySize => pane.sort.key == SortKey::Size,
            Command::SortDescending => pane.sort.descending,
            Command::GroupByNone => pane.grouping == Grouping::None,
            Command::GroupByType => pane.grouping == Grouping::ByType,
            _ => false,
        };
        CommandState { is_enabled, is_checked }
    }

    fn sort_by(&self, key: SortKey) {
        self.change(|session| session.tab_mut().pane_mut().sort.key = key);
    }

    fn group_by(&self, grouping: Grouping) {
        self.change(|session| session.tab_mut().pane_mut().grouping = grouping);
    }

    fn view_as(&self, view: View) {
        self.change(|session| session.tab_mut().pane_mut().view = view);
    }

    /// Does what the user asked for.
    pub fn run(&self, command: Command) {
        if !self.command_state(command).is_enabled {
            return;
        }
        let here = self.session.borrow().tab().pane().location.clone();
        let active = self.session.borrow().active_index();
        match command {
            Command::NewTab => self.change(|session| session.open_in_new_tab(here)),
            Command::CloseTab => self.close_tab(active),
            Command::UndoCloseTab => self.change(|session| {
                session.undo_close();
            }),
            Command::RenameTab => self.start_renaming_tab(),
            Command::LockTab => self.change(|session| {
                let tab = session.tab_mut();
                tab.locked = !tab.locked;
            }),
            Command::NextTab => self.change(|session| session.activate_neighbour(true)),
            Command::PreviousTab => self.change(|session| session.activate_neighbour(false)),
            Command::OpenInExplorer => self.open_in_explorer(&self.chosen_folder()),
            Command::Exit => {
                // SAFETY: the window is ours.
                let _ = unsafe {
                    PostMessageW(Some(self.window.get()), WM_CLOSE, WPARAM(0), LPARAM(0))
                };
            }
            Command::Back => self.change(|session| {
                session.step(Step::Back);
            }),
            Command::Forward => self.change(|session| {
                session.step(Step::Forward);
            }),
            Command::Up => self.change(|session| {
                session.up();
            }),
            Command::Refresh => {
                if here == Location::ThisPc {
                    self.look_for_phones();
                }
                self.associations_changed();
                self.show();
                self.overlays_may_have_changed();
            }
            Command::EditAddress => {
                // SAFETY: the control is ours.
                let _ = unsafe { SetFocus(Some(self.address.get())) };
                send(self.address.get(), EM_SETSEL, 0, -1);
            }
            Command::Filter => {
                // SAFETY: the control is ours.
                let _ = unsafe { SetFocus(Some(self.filter.get())) };
                send(self.filter.get(), EM_SETSEL, 0, -1);
            }
            Command::Undo => self.undo(),
            Command::Cut | Command::Copy => {
                let is_cut = command == Command::Cut;
                self.copy_selection(is_cut);
                let cut = self.selection().into_iter().map(|(location, _)| location);
                self.cut.replace(if is_cut { cut.collect() } else { HashSet::new() });
                self.repaint_lists();
            }
            Command::Paste => {
                // On a folder in the tree, paste into that folder.  Otherwise
                // paste into the current one, whatever is selected.
                let target = self.menu_target.borrow().clone();
                self.paste_into(&target.unwrap_or(here));
            }
            Command::Delete => self.delete_selection(false),
            Command::DeletePermanently => self.delete_selection(true),
            Command::Rename => self.start_renaming(),
            Command::NewFolder => self.create_item(true),
            Command::NewTextFile => self.create_item(false),
            Command::SelectAll => self.select_all(),
            Command::SelectNone => self.select_names(&[]),
            Command::SplitView => self.change(|session| session.tab_mut().toggle_split()),
            Command::OtherSide => {
                let count = self.session.borrow().tab().panes.len();
                self.activate_side((self.active_side() + 1) % count);
                self.focus_list();
            }
            Command::ViewDetails => self.view_as(View::Details),
            Command::ViewLargeIcons => self.view_as(View::LargeIcons),
            Command::ToggleFavourite => {
                let folder = self.chosen_folder();
                bookmarks::toggle(&mut self.bookmarks.borrow_mut().favourites, folder);
                self.save_soon();
            }
            Command::TogglePin => {
                let folder = self.chosen_folder();
                bookmarks::toggle(&mut self.bookmarks.borrow_mut().pinned, folder);
                self.change(|_| {});
            }
            Command::KeepPinsVisible => self.change(|session| {
                let tab = session.tab_mut();
                tab.pins_stay_visible = !tab.pins_stay_visible;
            }),
            Command::ShowTree => self.change(|session| {
                let tab = session.tab_mut();
                tab.tree_visible = !tab.tree_visible;
            }),
            Command::ShowHidden => {
                let show_hidden = !self.layout.borrow().show_hidden;
                self.layout.borrow_mut().show_hidden = show_hidden;
                self.change(|_| {});
            }
            Command::DarkMode => {
                let dark = !self.layout.borrow().dark;
                self.layout.borrow_mut().dark = dark;
                self.theme.replace(Rc::new(Theme::new(dark)));
                self.apply_theme();
                self.save_soon();
            }
            Command::CondensedText => {
                let condensed = !self.layout.borrow().condensed;
                self.layout.borrow_mut().condensed = condensed;
                self.create_fonts();
                for side in 0..self.sides.len() {
                    self.fit_columns(side);
                }
                self.arrange();
                self.repaint_all();
                self.save_soon();
            }
            Command::SortByName => self.sort_by(SortKey::Name),
            Command::SortByModified => self.sort_by(SortKey::Modified),
            Command::SortByType => self.sort_by(SortKey::Type),
            Command::SortBySize => self.sort_by(SortKey::Size),
            Command::SortDescending => self.change(|session| {
                let sort = &mut session.tab_mut().pane_mut().sort;
                sort.descending = !sort.descending;
            }),
            Command::GroupByNone => self.group_by(Grouping::None),
            Command::GroupByType => self.group_by(Grouping::ByType),
            Command::Open => self.open_items(self.selection()),
            Command::OpenInNewTab => {
                let folders = self.selection().into_iter().filter(|(_, entry)| entry.is_folder);
                self.open_in_new_tabs(folders.map(|(folder, _)| folder).collect());
            }
            Command::CopyAsPath => {
                let selection = self.selection();
                let places = if selection.is_empty() {
                    vec![here]
                } else {
                    selection.into_iter().map(|(location, _)| location).collect()
                };
                let paths: Vec<String> = places
                    .iter()
                    .filter_map(Location::as_path)
                    .map(|path| format!("\"{path}\""))
                    .collect();
                clipboard::copy_text(self.window.get(), &paths.join("\r\n"));
            }
            Command::ShowMoreOptions => {
                // With nothing selected, the menu is for the folder itself.
                let POINT { x, y } = self.menu_position.get();
                let paths = self.selected_paths();
                if !paths.is_empty() {
                    self.ask_helper(&Request::ShowMenu { x, y, paths });
                } else if let Some(path) = here.as_path() {
                    self.ask_helper(&Request::ShowFolderMenu { x, y, path: path.to_string() });
                }
            }
            Command::Properties => {
                let mut paths = self.selected_paths();
                if paths.is_empty() {
                    paths.extend(here.as_path().map(str::to_string));
                }
                if !paths.is_empty() {
                    self.ask_helper(&Request::Properties { paths });
                }
            }
            Command::ChooseProgram => {
                if let Some(path) = self.selected_paths().into_iter().next() {
                    self.ask_helper(&Request::ChooseProgram { path });
                }
            }
            Command::EditWithVim
            | Command::SelectLeft
            | Command::CompareToLeft
            | Command::CompareSelected
            | Command::SendToBluetooth
            | Command::CmderHere
            | Command::CygwinHere
            | Command::TerminalHere
            | Command::PowerShellHere
            | Command::HgWorkbench => self.run_program(command),
            Command::CreateShortcut => self.create_shortcuts(),
            Command::NewShortcut => self.new_shortcut(),
            Command::Options => self.show_options(),
            Command::EditSettings => self.edit_settings(),
            Command::CheckPrograms => self.check_programs(),
            Command::ShowShortcuts => {
                let title = self.translations.command(command);
                crate::report::show(self, title, &self.shortcuts_report());
            }
            Command::About => {
                let version = [("version", env!("CARGO_PKG_VERSION"))];
                let text = self.translations.format(Text::AboutText, &version);
                let title = self.translations.command(command);
                crate::report::show(self, title, &text.replace('|', "\r\n\r\n"));
            }
        }
    }

    /// Every command that has a shortcut, one to a line.
    fn shortcuts_report(&self) -> String {
        let with_keys = Command::ALL.iter().filter(|command| !command.shortcuts().is_empty());
        let line = |command: &Command| {
            let name = self.translations.command(*command);
            format!("{name}\t{}", command.shortcuts().join(", "))
        };
        with_keys.map(line).collect::<Vec<_>>().join("\r\n")
    }

    // ----- Typing a new name -----

    fn start_renaming_tab(&self) {
        self.finish_editing(false);
        let index = self.session.borrow().active_index();
        let title = self.tab_title(self.session.borrow().tab());
        if let Some(area) = self.tab_area(index) {
            self.show_edit(area, &title);
        }
    }

    /// Shows a box for typing a new name, with all of its text selected.
    pub fn show_edit(&self, area: RECT, text: &str) -> Option<HWND> {
        // SAFETY: the control is created, filled and focused here, and
        // destroyed by `finish_editing`.
        unsafe {
            let style = (ES_AUTOHSCROLL as u32) | WS_BORDER.0;
            let edit = self.create_child(w!("EDIT"), style).ok()?;
            let width = (area.right - area.left).max(self.scale(160));
            let (height, flags) = (area.bottom - area.top, SWP_SHOWWINDOW);
            let _ = SetWindowPos(edit, Some(HWND_TOP), area.left, area.top, width, height, flags);
            send(edit, WM_SETFONT, self.fonts().regular.0 as usize, 1);
            let text = wide(text);
            send(edit, WM_SETTEXT, 0, text.as_ptr() as isize);
            send(edit, EM_SETSEL, 0, -1);
            self.edit.set(edit);
            let _ = SetFocus(Some(edit));
            Some(edit)
        }
    }

    /// Accepts or abandons the name being typed.
    pub fn finish_editing(&self, accept: bool) {
        self.close_edit(accept, false);
    }

    /// The box has lost the focus, so it must close whatever it contains.
    fn leave_edit(&self) {
        self.close_edit(true, true);
    }

    fn close_edit(&self, accept: bool, is_leaving: bool) {
        let edit = self.edit.get();
        if edit.is_invalid() {
            return;
        }
        let name = win::text_of_control(edit).trim().to_string();
        let is_file = self.operations.renaming.borrow().is_some();
        if accept && is_file && (!self.accept_new_name(&name, is_leaving)) {
            return;
        }
        // Forget it first, as destroying it takes away the focus.
        self.edit.set(HWND::default());
        self.operations.renaming.replace(None);
        // SAFETY: the control is ours and is no longer referred to.
        let _ = unsafe { DestroyWindow(edit) };
        if accept && (!is_file) {
            // An empty name goes back to following the folder.
            self.change(|session| {
                let is_custom =
                    (!name.is_empty()) && (name != self.short_name(&session.tab().pane().location));
                session.tab_mut().custom_name = is_custom.then_some(name);
            });
        }
        if !is_leaving {
            self.focus_list();
        }
    }

    /// Reads a folder again if it is on screen.
    pub fn folder_changed(&self, folder: &Location) {
        if self.visible_folders().contains(folder) {
            self.read(folder);
        }
    }

    pub fn repaint_lists(&self) {
        for side in &self.sides {
            for control in [side.list.get(), side.tree.control.get()] {
                // SAFETY: the control is ours.
                let _ = unsafe { InvalidateRect(Some(control), None, false) };
            }
        }
    }

    // ----- Saving -----

    /// Saves everything shortly.
    pub fn save_soon(&self) {
        // SAFETY: the timer belongs to our window.
        unsafe { SetTimer(Some(self.window.get()), SAVE_TIMER, SAVE_DELAY_MS, None) };
    }

    fn state_text(&self) -> Option<String> {
        let state = State {
            layout: self.layout.borrow().clone(),
            bookmarks: self.bookmarks.borrow().clone(),
            session: self.session.borrow().clone(),
        };
        state.to_text().map_err(|error| log::write(&format!("Could not save: {error}"))).ok()
    }

    fn save_in_background(&self) {
        // SAFETY: the timer belongs to our window.
        let _ = unsafe { KillTimer(Some(self.window.get()), SAVE_TIMER) };
        if let Some(text) = self.state_text() {
            self.io().start(Job::Save { path: self.state_file.clone(), text });
        }
    }

    /// Saves everything before returning, because Aptus is about to end.
    fn save_finally(&self) {
        if let Some(text) = self.state_text() {
            io::save(&self.state_file, &text, true);
        }
    }

    pub fn state_file(&self) -> &std::path::Path {
        &self.state_file
    }
}

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(app) = APP.get().filter(|app| app.is_main(window)) else {
        // Messages sent while the window is still being created.
        return DefWindowProcW(window, message, wparam, lparam);
    };
    match message {
        WM_SIZE => app.arrange(),
        WM_PAINT => app.paint(),
        // Everything is painted at once, so erasing first would only flicker.
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETFOCUS => app.focus_list(),
        WM_SETCURSOR if app.set_cursor() => return LRESULT(1),
        WM_MOUSEMOVE => {
            app.mouse_moved(position_of(lparam));
            app.tell_tip(message, wparam, lparam);
        }
        WM_MOUSELEAVE => app.mouse_left(),
        WM_LBUTTONDOWN => {
            app.tell_tip(message, wparam, lparam);
            app.mouse_pressed(position_of(lparam));
        }
        WM_LBUTTONUP => app.mouse_released(position_of(lparam)),
        WM_LBUTTONDBLCLK => app.double_clicked(position_of(lparam)),
        WM_MBUTTONUP => app.middle_clicked(position_of(lparam)),
        WM_RBUTTONUP => app.right_clicked(position_of(lparam)),
        WM_NOTIFY => {
            let header = &*(lparam.0 as *const NMHDR);
            if let Some(side) = app.side_of(header.hwndFrom) {
                return app.list_notified(side, lparam);
            }
            if let Some(side) = app.tree_side_of(header.hwndFrom) {
                return app.tree_notified(side, lparam);
            }
        }
        WM_CONTEXTMENU => {
            let source = HWND(wparam.0 as *mut _);
            if let Some(side) = app.side_of(source) {
                app.list_menu(side, position_of(lparam));
            } else if let Some(side) = app.tree_side_of(source) {
                app.tree_menu(side, position_of(lparam));
            } else {
                return DefWindowProcW(window, message, wparam, lparam);
            }
        }
        WM_CTLCOLOREDIT => {
            let theme = app.theme();
            let dc = HDC(wparam.0 as *mut _);
            SetTextColor(dc, theme.colours.text);
            SetBkColor(dc, theme.colours.background);
            return LRESULT(theme.background.0 as isize);
        }
        WM_COMMAND => {
            // Clicking elsewhere accepts a new name.
            let source = HWND(lparam.0 as *mut _);
            let notification = ((wparam.0 >> 16) & 0xFFFF) as u32;
            if (notification == EN_KILLFOCUS) && (source == app.edit.get()) {
                app.leave_edit();
            }
            // Text that was typed but not used would look like the current path.
            if (notification == EN_KILLFOCUS) && (source == app.address.get()) {
                app.show_address();
            }
            if (notification == EN_CHANGE) && (source == app.filter.get()) {
                app.filter_was_typed();
            }
        }
        WM_MEASUREITEM => {
            app.measure_menu_item(&mut *(lparam.0 as *mut MEASUREITEMSTRUCT));
            return LRESULT(1);
        }
        WM_DRAWITEM => {
            app.draw_menu_item(&*(lparam.0 as *const DRAWITEMSTRUCT));
            return LRESULT(1);
        }
        WM_MENUCHAR => return app.menu_letter(wparam, lparam),
        WM_MENUSELECT => app.menu_item_selected(wparam, lparam),
        WM_ENTERIDLE => app.menu_is_waiting(),
        WM_SYSCOMMAND if ((wparam.0 & 0xFFF0) == (SC_KEYMENU as usize)) => {
            // Alt was pressed, perhaps with a letter.  Alt+Space is Windows'.
            let letter = char::from_u32(lparam.0 as u32).unwrap_or_default();
            if letter == ' ' {
                return DefWindowProcW(window, message, wparam, lparam);
            }
            if let Some(index) = app.bar_menu_for(letter) {
                app.show_bar_menu(index);
            }
        }
        WM_TIMER => match wparam.0 {
            HELPER_TIMER => app.replace_helper("stopped responding"),
            SAVE_TIMER => app.save_in_background(),
            CHANGE_TIMER => app.read_changes(),
            CHECK_TIMER => app.check_unwatched(),
            PHONE_TIMER => app.look_for_phones(),
            OVERLAY_TIMER => app.ask_about_overlays(),
            ADDRESS_TIMER => app.stop_waiting_for_address(),
            TEST_TIMER => crate::self_test::tick(app),
            _ => {}
        },
        WM_COPYDATA => {
            // Another copy of Aptus was started, and passes on its folder.
            let data = &*(lparam.0 as *const COPYDATASTRUCT);
            if !data.lpData.is_null() {
                let bytes =
                    std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize);
                let text = String::from_utf8_lossy(bytes).into_owned();
                app.open_in_new_tabs(typed_location(&text).into_iter().collect());
            }
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
            return LRESULT(1);
        }
        WM_FINISHED => app.change_finished(receive::<Finished>(lparam)),
        WM_CLIPBOARDUPDATE => {
            // Something else was copied, so the files are no longer cut.
            let is_ours = GetClipboardOwner().is_ok_and(|owner| owner == window);
            if (!is_ours) || (!clipboard::has_files()) {
                app.cut.borrow_mut().clear();
                app.repaint_lists();
            }
        }
        WM_CHANGED => app.note_changes(receive::<Changed>(lparam)),
        // A drive has been added or removed.
        WM_DEVICECHANGE => {
            app.read(&Location::ThisPc);
            // This starts the wait again if it had already begun.
            SetTimer(Some(window), PHONE_TIMER, PHONE_DELAY_MS, None);
        }
        WM_ACTIVATEAPP if (wparam.0 != 0) => {
            app.check_all();
            app.overlays_may_have_changed();
            app.check_settings_later();
        }
        WM_IO_REPLY => app.received(receive::<Reply>(lparam)),
        WM_ASSOCIATIONS => app.associations_changed(),
        WM_OVERLAY_EVENT => app.overlays_reported(receive(lparam)),
        WM_HELPER_EVENT => app.helper_reported(receive(lparam)),
        WM_SKIP_HEADING => app.skip_heading(lparam.0 as usize, wparam.0),
        WM_RUN_COMMAND => {
            if let Some(command) = Command::ALL.get(wparam.0) {
                app.run(*command);
            }
        }
        WM_EXITSIZEMOVE => app.remember_placement(),
        WM_DPICHANGED => {
            app.set_dpi((wparam.0 & 0xFFFF) as u32);
            let area = &*(lparam.0 as *const RECT);
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(window, None, area.left, area.top, width, height, flags);
        }
        // Windows is shutting down, and may end the program after this.
        WM_ENDSESSION if (wparam.0 != 0) => {
            app.remember_placement();
            app.save_finally();
        }
        WM_DESTROY => {
            app.remember();
            app.remember_placement();
            app.save_finally();
            drag::stop_accepting_drops(window);
            // End the helper now, rather than leaving it to notice.
            app.stop_helper();
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(window, message, wparam, lparam),
    }
    HANDLED
}
