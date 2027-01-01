//! The main window of the prototype.
//!
//! Windows calls the window procedure again while it is still handling an
//! earlier message (for example, changing the number of rows asks for their
//! text).  So the state is held in separate cells, each borrowed only briefly
//! and never across a call that could send a message.

use aptus_core::file_list::{
    synthetic_entries, Arrangement, Direction, Entry, FileList, GroupKind, Grouping, Row,
};
use aptus_core::helper_protocol::{Event, Request};
use aptus_core::i18n::{Text, Translations};
use aptus_core::{format, timing, windows_path};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::{w, Result, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, SetFocus, VK_RETURN, VK_UP};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::diagnose::{self, is_skipped, step, Part};
use crate::files::{self, TypeCache};
use crate::helper_client::{Helper, HelperMessage};
use crate::theme::{self, Fonts, Theme};
use crate::timing_log::TimingLog;
use crate::win::{self, draw_text, pointer, receive, send, wide, Mailbox, HANDLED};

// Messages from background threads.
const WM_FOLDER_READ: u32 = WM_APP + 1;
const WM_HELPER_EVENT: u32 = WM_APP + 2;
const WM_MEASURED: u32 = WM_APP + 3;
/// Moves the selection off a heading, once the list has finished changing it.
const WM_SKIP_HEADING: u32 = WM_APP + 4;

/// The buttons, in order from left to right.  A button's command number is its
/// position here plus `FIRST_BUTTON`.
const BUTTONS: [Text; 6] = [
    Text::ButtonTestList,
    Text::ButtonGroup,
    Text::ButtonDark,
    Text::ButtonMeasure,
    Text::ButtonCrash,
    Text::ButtonHang,
];
const FIRST_BUTTON: usize = 100;

/// The items of our own right-click menu, numbered from `FIRST_MENU_ITEM`.
const MENU_ITEMS: [Text; 3] = [Text::MenuOpen, Text::MenuCopyPath, Text::MenuMore];
const FIRST_MENU_ITEM: usize = 200;

const COLUMNS: [(Text, i32); 4] = [
    (Text::ColumnName, 380),
    (Text::ColumnModified, 150),
    (Text::ColumnType, 180),
    (Text::ColumnSize, 90),
];
const SIZE_COLUMN: usize = 3;

const TEST_ROWS: usize = 100_000;

/// How long the helper may take to show a menu before it is replaced.
const HELPER_TIMEOUT_MS: u32 = 10_000;
const HELPER_TIMER: usize = 1;
/// After this many failures, stop restarting the helper.
const HELPER_MAX_FAILURES: u32 = 5;

/// Heights and gaps, before scaling for the screen.
const BAR_HEIGHT: i32 = 32;
const STATUS_HEIGHT: i32 = 24;
const GAP: i32 = 4;

/// Progress through the automatic measurements.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    /// Reading temporary folders on a background thread.
    Folders,
    /// Waiting for a replacement after crashing the helper on purpose.
    HelperRecovery(Instant),
}

/// The result of reading a folder on a background thread.
struct FolderRead {
    /// Results older than the latest request are ignored.
    generation: u32,
    path: PathBuf,
    started: Instant,
    result: std::io::Result<FileList>,
}

struct App {
    window: Cell<HWND>,
    list: Cell<HWND>,
    path_box: Cell<HWND>,
    buttons: Cell<[HWND; BUTTONS.len()]>,

    translations: Translations,
    log: TimingLog,
    types: TypeCache,
    theme: RefCell<Rc<Theme>>,
    fonts: RefCell<Rc<Fonts>>,
    dpi: Cell<u32>,

    files: RefCell<FileList>,
    /// `None` while showing made-up test rows.
    folder: RefCell<Option<PathBuf>>,
    grouping: Cell<Grouping>,
    folder_generation: Cell<u32>,
    status: RefCell<String>,

    helper: RefCell<Option<Helper>>,
    helper_status: Cell<Text>,
    helper_generation: Cell<u32>,
    helper_failures: Cell<u32>,

    /// Set while our own menu is opening.
    menu_started: Cell<Option<Instant>>,
    started_up: Cell<bool>,
    stage: Cell<Stage>,
    exit_when_measured: bool,
}

thread_local! {
    static APP: Cell<Option<&'static App>> = const { Cell::new(None) };
}

/// Opens the main window and runs until it is closed.
pub fn run(folder: Option<PathBuf>, measure_and_exit: bool) {
    // SAFETY: ordinary single-threaded window creation and message handling.
    unsafe {
        // Looking up icons requires COM.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        step("registering fonts");
        theme::register_fonts();
        // There is one per process and it is needed until exit, so leaking it
        // is simpler and safer than freeing it.
        let app: &'static App = Box::leak(Box::new(App::new(measure_and_exit)));
        APP.set(Some(app));
        if let Err(error) = app.create_window() {
            app.log.write(&format!("Could not create the window: {error}"));
            return;
        }
        app.log.write(&format!(
            "Start to window visible: {}",
            timing::milliseconds(win::time_since_process_start())
        ));

        let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
        let folder = folder.and_then(|folder| standard_path(&folder.to_string_lossy()));
        app.open_folder(folder.or(home).unwrap_or_else(|| PathBuf::from(r"C:\")));

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            // The path box is a plain edit control, which ignores Enter.
            let is_enter = (message.message == WM_KEYDOWN)
                && (message.wParam.0 == (VK_RETURN.0 as usize))
                && (message.hwnd == app.path_box.get());
            if is_enter {
                app.open_typed_path();
                continue;
            }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

impl App {
    fn new(exit_when_measured: bool) -> App {
        const DEFAULT_DPI: u32 = 96;
        App {
            window: Cell::default(),
            list: Cell::default(),
            path_box: Cell::default(),
            buttons: Cell::default(),
            translations: Translations::uk_english(),
            log: TimingLog::new(),
            types: TypeCache::default(),
            theme: RefCell::new(Rc::new(Theme::new(false))),
            fonts: RefCell::new(Rc::new(Fonts::new(DEFAULT_DPI))),
            dpi: Cell::new(DEFAULT_DPI),
            files: RefCell::default(),
            folder: RefCell::new(None),
            grouping: Cell::new(Grouping::None),
            folder_generation: Cell::new(0),
            status: RefCell::default(),
            helper: RefCell::new(None),
            helper_status: Cell::new(Text::HelperStarting),
            helper_generation: Cell::new(0),
            helper_failures: Cell::new(0),
            menu_started: Cell::new(None),
            started_up: Cell::new(false),
            stage: Cell::new(Stage::Idle),
            exit_when_measured,
        }
    }

    // Cloning the `Rc` means nothing stays borrowed while drawing.
    fn theme(&self) -> Rc<Theme> {
        self.theme.borrow().clone()
    }

    fn fonts(&self) -> Rc<Fonts> {
        self.fonts.borrow().clone()
    }

    /// Converts a size designed for a standard screen to this one.
    fn scale(&self, size: i32) -> i32 {
        (size * (self.dpi.get() as i32)) / 96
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
            lpfnWndProc: Some(window_procedure),
            hInstance: instance.into(),
            lpszClassName: w!("AptusMain"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassW(&class);
        let title = wide(self.translations.get(Text::WindowTitle));
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("AptusMain"),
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
        step("window created; creating controls");

        let child = |class: PCWSTR, text: PCWSTR, style: u32, id: usize| {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                text,
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                0,
                0,
                0,
                0,
                Some(window),
                Some(HMENU(id as *mut _)),
                Some(instance.into()),
                None,
            )
        };
        self.path_box.set(child(w!("EDIT"), w!(""), ES_AUTOHSCROLL as u32, 1)?);
        let mut buttons = [HWND::default(); BUTTONS.len()];
        for (index, button) in buttons.iter_mut().enumerate() {
            *button = child(w!("BUTTON"), w!(""), BS_OWNERDRAW as u32, FIRST_BUTTON + index)?;
        }
        self.buttons.set(buttons);

        let list_style = LVS_REPORT | LVS_OWNERDATA | LVS_SHAREIMAGELISTS | LVS_SHOWSELALWAYS;
        let list = child(w!("SysListView32"), w!(""), list_style, 2)?;
        self.list.set(list);
        let extended = (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as usize;
        send(list, LVM_SETEXTENDEDLISTVIEWSTYLE, extended, extended as isize);
        send(list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, TypeCache::image_list().0);
        let _ = SetWindowSubclass(list, Some(list_procedure), 1, 0);
        for (index, (_, width)) in COLUMNS.iter().enumerate() {
            let column = LVCOLUMNW {
                mask: LVCF_WIDTH | LVCF_FMT | LVCF_SUBITEM,
                fmt: if index == SIZE_COLUMN { LVCFMT_RIGHT } else { LVCFMT_LEFT },
                cx: *width,
                iSubItem: index as i32,
                ..Default::default()
            };
            send(list, LVM_INSERTCOLUMNW, index, &column as *const _ as isize);
        }

        step("controls created; applying theme");
        self.apply_theme();
        step("theme applied; setting fonts and sizes");
        self.set_dpi(GetDpiForWindow(window));
        let size = (self.scale(1060), self.scale(640));
        let _ = SetWindowPos(window, None, 0, 0, size.0, size.1, SWP_NOMOVE | SWP_NOZORDER);
        step("arranged; showing the window");
        let _ = ShowWindow(window, SW_SHOW);
        step("shown; moving the focus");
        let _ = SetFocus(Some(list));
        step("focused; painting");
        let _ = UpdateWindow(window);
        step("painted");
        Ok(())
    }

    /// Rebuilds everything that depends on the screen scaling.
    fn set_dpi(&self, dpi: u32) {
        let old_dpi = self.dpi.replace(dpi.max(1)) as i32;
        let fonts = Rc::new(Fonts::new(dpi));
        // Keep the old fonts alive until every control has the new ones.
        let old_fonts = self.fonts.replace(fonts.clone());
        for control in [self.path_box.get(), self.list.get()] {
            send(control, WM_SETFONT, fonts.regular.0 as usize, 1);
        }
        for index in 0..COLUMNS.len() {
            let width = send(self.list.get(), LVM_GETCOLUMNWIDTH, index, 0) as i32;
            let scaled = (width * (dpi as i32)) / old_dpi;
            send(self.list.get(), LVM_SETCOLUMNWIDTH, index, scaled as isize);
        }
        drop(old_fonts);
    }

    unsafe fn arrange(&self) {
        let mut area = RECT::default();
        if GetClientRect(self.window.get(), &mut area).is_err() {
            return;
        }
        let (bar, gap) = (self.scale(BAR_HEIGHT), self.scale(GAP));
        let button_width = self.scale(104);
        let buttons_left = area.right - ((button_width + gap) * (BUTTONS.len() as i32));
        let control_height = bar - (gap * 2);
        let place = |control: HWND, x: i32, y: i32, width: i32, height: i32| {
            let _ = MoveWindow(control, x, y, width.max(0), height.max(0), true);
        };
        // The text sits at the top of an edit control, so make it only as tall
        // as one line and centre that.
        let line = self.scale(18);
        place(self.path_box.get(), gap * 2, (bar - line) / 2, buttons_left - (gap * 4), line);
        for (index, button) in self.buttons.get().into_iter().enumerate() {
            let x = buttons_left + ((button_width + gap) * (index as i32));
            place(button, x, gap, button_width, control_height);
        }
        let list_height = area.bottom - bar - self.scale(STATUS_HEIGHT);
        place(self.list.get(), 0, bar, area.right, list_height);
        let _ = InvalidateRect(Some(self.window.get()), None, true);
    }

    fn apply_theme(&self) {
        let theme = self.theme();
        let list = self.list.get();
        theme::apply_to_frame(self.window.get(), theme.is_dark);
        theme::apply_to_control(list, theme.is_dark);
        let background = theme.colours.background.0 as isize;
        send(list, LVM_SETBKCOLOR, 0, background);
        send(list, LVM_SETTEXTBKCOLOR, 0, background);
        send(list, LVM_SETTEXTCOLOR, 0, theme.colours.text.0 as isize);
    }

    fn repaint_now(&self, window: HWND) {
        // SAFETY: the window handle is ours.
        unsafe {
            let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW;
            let _ = RedrawWindow(Some(window), None, None, flags);
            // Make sure the drawing has happened, not merely been queued.
            let _ = GdiFlush();
        }
    }

    fn set_status(&self, status: String) {
        self.status.replace(status);
        self.repaint_status();
    }

    fn repaint_status(&self) {
        // SAFETY: the window handle is ours.
        unsafe {
            let mut area = RECT::default();
            let _ = GetClientRect(self.window.get(), &mut area);
            area.top = area.bottom - self.scale(STATUS_HEIGHT);
            let _ = InvalidateRect(Some(self.window.get()), Some(&area), true);
        }
    }

    // ----- Showing folders -----

    fn open_typed_path(&self) {
        let length = send(self.path_box.get(), WM_GETTEXTLENGTH, 0, 0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied =
            send(self.path_box.get(), WM_GETTEXT, buffer.len(), buffer.as_mut_ptr() as isize);
        let text = String::from_utf16_lossy(&buffer[..(copied as usize)]);
        if let Some(path) = standard_path(&text) {
            self.open_folder(path);
        }
    }

    /// Reads a folder in the background and then shows it.
    ///
    /// The current list stays usable meanwhile, however long that takes.
    fn open_folder(&self, path: PathBuf) {
        let generation = self.folder_generation.get() + 1;
        self.folder_generation.set(generation);
        let name = path.display().to_string();
        self.set_status(self.translations.format(Text::StatusLoading, &[("path", &name)]));
        let mailbox = Mailbox::new(self.window.get());
        let arrangement = Arrangement { grouping: self.grouping.get(), ..Default::default() };
        let started = Instant::now();
        std::thread::spawn(move || {
            let result =
                files::read_folder(&path).map(|entries| FileList::new(entries, &arrangement));
            mailbox.post(WM_FOLDER_READ, FolderRead { generation, path, started, result });
        });
    }

    fn folder_was_read(&self, read: FolderRead) {
        // The user may have moved on while a slow folder was being read.
        if read.generation == self.folder_generation.get() {
            let path = read.path.display().to_string();
            match read.result {
                Ok(mut list) => {
                    // The grouping may have been changed in the meantime.
                    list.set_grouping(self.grouping.get());
                    let count = format::count(list.entry_count() as u64);
                    self.folder.replace(Some(read.path));
                    self.show_list(list, &path);
                    self.log.write(&format!(
                        "Open a folder of {count} items: {}",
                        timing::milliseconds(read.started.elapsed())
                    ));
                }
                Err(error) => {
                    // Stay where we are, as the requirements ask.
                    let reason = error.to_string();
                    let values = [("path", path.as_str()), ("reason", reason.as_str())];
                    self.set_status(self.translations.format(Text::StatusUnavailable, &values));
                }
            }
        }
        self.finish_starting();
    }

    fn show_list(&self, list: FileList, path: &str) {
        let count = format::count(list.entry_count() as u64);
        self.files.replace(list);
        let text = wide(path);
        send(self.path_box.get(), WM_SETTEXT, 0, text.as_ptr() as isize);
        self.set_status(self.translations.format(Text::StatusItems, &[("count", &count)]));
        self.refresh_rows();
        self.repaint_now(self.window.get());
    }

    /// Tells the list control that its rows have changed.
    fn refresh_rows(&self) {
        let count = self.files.borrow().row_count();
        let first = self.files.borrow().nearest_entry_row(0, Direction::Down);
        let list = self.list.get();
        self.set_row_state(usize::MAX, 0);
        send(list, LVM_SETITEMCOUNT, count, 0);
        send(list, LVM_ENSUREVISIBLE, 0, 0);
        if let Some(first) = first {
            self.set_row_state(first, LVIS_FOCUSED.0);
        }
    }

    /// Changes whether a row is selected or focused; `usize::MAX` means all.
    fn set_row_state(&self, row: usize, state: u32) {
        let item = LVITEMW {
            stateMask: LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0),
            state: LIST_VIEW_ITEM_STATE_FLAGS(state),
            ..Default::default()
        };
        send(self.list.get(), LVM_SETITEMSTATE, row, &item as *const _ as isize);
    }

    fn show_test_rows(&self) {
        // Any folder still being read is no longer wanted.
        self.folder_generation.set(self.folder_generation.get() + 1);
        let entries = synthetic_entries(TEST_ROWS);
        let started = Instant::now();
        let list = FileList::new(
            entries,
            &Arrangement { grouping: self.grouping.get(), ..Default::default() },
        );
        let sorted = started.elapsed();
        self.folder.replace(None);
        let started = Instant::now();
        self.show_list(list, "");
        self.log.write(&format!(
            "Show 100,000 rows: {} (after sorting for {})",
            timing::milliseconds(started.elapsed()),
            timing::milliseconds(sorted)
        ));
    }

    // ----- Buttons -----

    fn button_pressed(&self, button: Text) {
        match button {
            Text::ButtonTestList => self.show_test_rows(),
            Text::ButtonGroup => {
                let started = Instant::now();
                let grouping = match self.grouping.get() {
                    Grouping::None => Grouping::ByType,
                    Grouping::ByType => Grouping::None,
                };
                self.grouping.set(grouping);
                self.files.borrow_mut().set_grouping(grouping);
                self.refresh_rows();
                self.repaint_now(self.window.get());
                self.log.write(&format!(
                    "Change grouping of {} items: {}",
                    format::count(self.files.borrow().entry_count() as u64),
                    timing::milliseconds(started.elapsed())
                ));
            }
            Text::ButtonDark => {
                let started = Instant::now();
                let is_dark = !self.theme().is_dark;
                let old_theme = self.theme.replace(Rc::new(Theme::new(is_dark)));
                self.apply_theme();
                self.repaint_now(self.window.get());
                drop(old_theme);
                self.log.write(&format!(
                    "Switch dark mode: {}",
                    timing::milliseconds(started.elapsed())
                ));
            }
            Text::ButtonMeasure => self.measure(),
            Text::ButtonCrash => self.ask_helper(&Request::Crash),
            Text::ButtonHang => self.ask_helper(&Request::Hang),
            _ => {}
        }
        // SAFETY: the list is a live child of our window.
        let _ = unsafe { SetFocus(Some(self.list.get())) };
    }

    // ----- Measurements -----

    fn measure(&self) {
        if self.stage.get() != Stage::Idle {
            return;
        }
        self.stage.set(Stage::Folders);
        self.show_test_rows();

        let mut samples = Vec::new();
        for run in 0..10 {
            // Alternate between the ends, so that every row must be redrawn.
            let row = if (run % 2) == 0 { TEST_ROWS - 1 } else { 0 };
            let started = Instant::now();
            send(self.list.get(), LVM_ENSUREVISIBLE, row, 0);
            self.repaint_now(self.list.get());
            samples.push(started.elapsed());
        }
        let result = timing::summary(&samples).unwrap_or_default();
        self.log.write(&format!("Jump between ends of 100,000 rows: {result}"));

        self.set_status(self.translations.get(Text::StatusMeasuring).to_string());
        let mailbox = Mailbox::new(self.window.get());
        std::thread::spawn(move || {
            mailbox.post(WM_MEASURED, crate::measure::folder_reading());
        });
    }

    fn folders_were_measured(&self, result: std::io::Result<Vec<String>>) {
        match result {
            Ok(lines) => {
                for line in lines {
                    self.log.write(&line);
                }
                // Finally, check that a crash in the helper is harmless.
                self.stage.set(Stage::HelperRecovery(Instant::now()));
                self.ask_helper(&Request::Crash);
            }
            Err(error) => {
                let reason = error.to_string();
                self.log.write(&format!("Measurement failed: {reason}"));
                let values = [("reason", reason.as_str())];
                self.set_status(self.translations.format(Text::StatusMeasureFailed, &values));
                self.finish_measuring();
            }
        }
    }

    fn finish_measuring(&self) {
        self.stage.set(Stage::Idle);
        if self.exit_when_measured {
            // SAFETY: the window is ours and this is the thread that made it.
            let _ = unsafe { DestroyWindow(self.window.get()) };
        }
    }

    /// Does the work deliberately left until the first folder is on screen.
    fn finish_starting(&self) {
        if self.started_up.replace(true) {
            return;
        }
        if diagnose::is_probe() {
            step("first folder shown");
            // Getting this far is success, so there is nothing more to test.
            // SAFETY: the window is ours and this is the thread that made it.
            let _ = unsafe { DestroyWindow(self.window.get()) };
            return;
        }
        self.log.write(&format!(
            "Start to first complete paint: {}",
            timing::milliseconds(win::time_since_process_start())
        ));
        self.start_helper();
    }

    // ----- The helper process -----

    fn start_helper(&self) {
        let generation = self.helper_generation.get() + 1;
        self.helper_generation.set(generation);
        let mailbox = Mailbox::new(self.window.get());
        // Replacing the old value ends any previous helper.
        match Helper::start(generation, mailbox, WM_HELPER_EVENT) {
            Ok(helper) => drop(self.helper.replace(Some(helper))),
            Err(error) => {
                self.log.write(&format!("Could not start the helper: {error}"));
                drop(self.helper.replace(None));
                self.set_helper_status(Text::HelperStopped);
            }
        }
    }

    fn set_helper_status(&self, status: Text) {
        self.helper_status.set(status);
        self.repaint_status();
    }

    /// Sends a request and expects an answer within the time limit.
    fn ask_helper(&self, request: &Request) {
        let sent = self.helper.borrow_mut().as_mut().is_some_and(|helper| helper.send(request));
        // Opening a file reports only failures, so there is nothing to await.
        if sent && (!matches!(request, Request::Open { .. })) {
            self.set_helper_status(Text::HelperBusy);
            // SAFETY: the timer belongs to our window.
            unsafe { SetTimer(Some(self.window.get()), HELPER_TIMER, HELPER_TIMEOUT_MS, None) };
        }
    }

    fn stop_waiting_for_helper(&self) {
        // SAFETY: the timer belongs to our window.  It may not be running.
        let _ = unsafe { KillTimer(Some(self.window.get()), HELPER_TIMER) };
    }

    fn helper_reported(&self, message: HelperMessage) {
        let is_current = self
            .helper
            .borrow()
            .as_ref()
            .is_some_and(|helper| helper.generation == message.generation);
        if !is_current {
            return;
        }
        match message.event {
            Some(Event::Ready) => {
                self.log.write(&format!(
                    "Helper ready: {} after Aptus started",
                    timing::milliseconds(win::time_since_process_start())
                ));
                if self.helper_failures.get() == 0 {
                    self.set_helper_status(Text::HelperReady);
                }
                if let Stage::HelperRecovery(started) = self.stage.get() {
                    self.log.write(&format!(
                        "Helper recovered from a crash: {}",
                        timing::milliseconds(started.elapsed())
                    ));
                    self.log.write("Finished");
                    let path = self.log.path().display().to_string();
                    let values = [("path", path.as_str())];
                    self.set_status(self.translations.format(Text::StatusMeasured, &values));
                    self.finish_measuring();
                } else if self.exit_when_measured {
                    self.measure();
                }
            }
            Some(Event::MenuShown(preparation)) => {
                self.stop_waiting_for_helper();
                self.log.write(&format!(
                    "Old Windows menu, in the helper: {}",
                    timing::milliseconds(preparation)
                ));
            }
            Some(Event::MenuClosed) => {
                self.stop_waiting_for_helper();
                self.set_helper_status(Text::HelperReady);
            }
            Some(Event::Failed(reason)) => {
                self.stop_waiting_for_helper();
                self.log.write(&format!("Helper reported a problem: {reason}"));
                // Never fail silently: the user is waiting for something.
                let values = [("reason", reason.as_str())];
                self.set_status(self.translations.format(Text::HelperProblem, &values));
            }
            None => self.replace_helper("exited unexpectedly"),
        }
    }

    fn replace_helper(&self, reason: &str) {
        self.stop_waiting_for_helper();
        self.log.write(&format!("Helper {reason}"));
        let failures = self.helper_failures.get() + 1;
        self.helper_failures.set(failures);
        if failures > HELPER_MAX_FAILURES {
            drop(self.helper.replace(None));
            self.set_helper_status(Text::HelperStopped);
        } else {
            self.start_helper();
            self.set_helper_status(Text::HelperRestarted);
        }
    }

    // ----- Files -----

    /// The path on a row, or `None` for headings and made-up rows.
    fn path_of_row(&self, row: usize) -> Option<PathBuf> {
        let folder = self.folder.borrow();
        let files = self.files.borrow();
        Some(folder.as_ref()?.join(&files.entry_at(row)?.name))
    }

    fn selected_path(&self) -> Option<PathBuf> {
        let row = send(self.list.get(), LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
        if row < 0 {
            // With nothing selected, the menu applies to the folder itself.
            return self.folder.borrow().clone();
        }
        self.path_of_row(row as usize)
    }

    fn open_path(&self, path: PathBuf) {
        // Checking the listing, not the disk, avoids waiting for the network.
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
        let is_folder = {
            let files = self.files.borrow();
            let row = send(self.list.get(), LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
            usize::try_from(row)
                .ok()
                .and_then(|row| files.entry_at(row))
                .is_none_or(|entry| entry.is_folder && (Some(&entry.name) == name.as_ref()))
        };
        if is_folder {
            self.open_folder(path);
        } else {
            self.ask_helper(&Request::Open { path: path.to_string_lossy().into_owned() });
        }
    }

    // ----- Our own right-click menu -----

    unsafe fn show_menu(&self, mut position: POINT) {
        // The keyboard's menu key gives no position, so use the list's corner.
        if (position.x == -1) && (position.y == -1) {
            position = POINT { x: self.scale(40), y: self.scale(40) };
            let _ = ClientToScreen(self.list.get(), &mut position);
        }
        let Some(path) = self.selected_path() else {
            return;
        };
        self.menu_started.set(Some(Instant::now()));
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        for index in 0..MENU_ITEMS.len() {
            // The item's position is passed back when it needs drawing.
            let data = PCWSTR(index as *const u16);
            let _ = AppendMenuW(menu, MF_OWNERDRAW, FIRST_MENU_ITEM + index, data);
        }
        let info = MENUINFO {
            cbSize: std::mem::size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            hbrBack: self.theme().panel,
            ..Default::default()
        };
        let _ = SetMenuInfo(menu, &info);
        let chosen = TrackPopupMenuEx(
            menu,
            (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
            position.x,
            position.y,
            self.window.get(),
            None,
        )
        .0 as usize;
        let _ = DestroyMenu(menu);
        match chosen.checked_sub(FIRST_MENU_ITEM).and_then(|index| MENU_ITEMS.get(index)) {
            Some(Text::MenuOpen) => self.open_path(path),
            Some(Text::MenuCopyPath) => self.copy_text(&format!("\"{}\"", path.display())),
            Some(Text::MenuMore) => {
                let path = path.to_string_lossy().into_owned();
                self.ask_helper(&Request::ShowMenu { x: position.x, y: position.y, path });
            }
            _ => {}
        }
    }

    unsafe fn copy_text(&self, text: &str) {
        let text = wide(text);
        if OpenClipboard(Some(self.window.get())).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(text.as_slice())) {
            let target = GlobalLock(memory) as *mut u16;
            if !target.is_null() {
                std::ptr::copy_nonoverlapping(text.as_ptr(), target, text.len());
                let _ = GlobalUnlock(memory);
                // The clipboard now owns the memory.
                let _ = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(memory.0)));
            }
        }
        let _ = CloseClipboard();
    }

    // ----- Drawing -----

    unsafe fn paint(&self) {
        let (theme, fonts) = (self.theme(), self.fonts());
        let mut paint = PAINTSTRUCT::default();
        let dc = BeginPaint(self.window.get(), &mut paint);
        let mut area = RECT::default();
        let _ = GetClientRect(self.window.get(), &mut area);

        // The bar behind the path box and buttons.
        let bar = RECT { bottom: self.scale(BAR_HEIGHT), ..area };
        step("main window: filling");
        FillRect(dc, &bar, theme.panel);

        let mut status = RECT { top: area.bottom - self.scale(STATUS_HEIGHT), ..area };
        FillRect(dc, &status, theme.panel);
        status.left += self.scale(8);
        status.right -= self.scale(8);
        let format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
        step("main window: drawing the helper status");
        let helper = self.translations.get(self.helper_status.get());
        draw_text(dc, helper, fonts.regular, theme.colours.faint_text, status, format | DT_RIGHT);
        // Leave room for the helper's status on the right.
        status.right -= self.scale(260);
        step("main window: drawing the main status");
        let text = self.status.borrow().clone();
        draw_text(dc, &text, fonts.regular, theme.colours.text, status, format | DT_END_ELLIPSIS);
        let _ = EndPaint(self.window.get(), &paint);
        step("main window: painted");
    }

    unsafe fn draw_item(&self, item: &DRAWITEMSTRUCT) {
        step("drawing a button");
        let (theme, fonts) = (self.theme(), self.fonts());
        let mut area = item.rcItem;
        let is_selected = (item.itemState.0 & ODS_SELECTED.0) != 0;
        if item.CtlType == ODT_MENU {
            let Some(text) = MENU_ITEMS.get(item.itemData) else {
                return;
            };
            FillRect(item.hDC, &area, if is_selected { theme.hover } else { theme.panel });
            area.left += self.scale(16);
            // The first item is what a double-click does, so it is bold.
            let font = if item.itemData == 0 { fonts.bold } else { fonts.regular };
            let format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
            let text = self.translations.get(*text);
            draw_text(item.hDC, text, font, theme.colours.text, area, format);
        } else if item.CtlType == ODT_BUTTON {
            let index = (item.CtlID as usize).wrapping_sub(FIRST_BUTTON);
            let Some(button) = BUTTONS.get(index) else {
                return;
            };
            let is_on = match button {
                Text::ButtonGroup => self.grouping.get() != Grouping::None,
                Text::ButtonDark => theme.is_dark,
                _ => false,
            };
            let fill = if is_on || is_selected { theme.selection } else { theme.background };
            FillRect(item.hDC, &area, fill);
            FrameRect(item.hDC, &area, theme.line);
            let format = DT_SINGLELINE | DT_VCENTER | DT_CENTER | DT_NOPREFIX;
            let text = self.translations.get(*button);
            draw_text(item.hDC, text, fonts.regular, theme.colours.text, area, format);
        }
    }

    fn measure_item(&self, item: &mut MEASUREITEMSTRUCT) {
        item.itemWidth = self.scale(180) as u32;
        item.itemHeight = self.scale(24) as u32;
    }

    fn heading_text(&self, kind: &GroupKind, count: usize) -> String {
        let count = format::count(count as u64);
        match kind {
            GroupKind::Folders => {
                self.translations.format(Text::GroupFolders, &[("count", &count)])
            }
            GroupKind::WithoutExtension => {
                self.translations.format(Text::GroupPlain, &[("count", &count)])
            }
            GroupKind::Extension(extension) => {
                let extension = extension.to_uppercase();
                let values = [("extension", extension.as_str()), ("count", count.as_str())];
                self.translations.format(Text::GroupExtension, &values)
            }
        }
    }

    /// Draws group headings; Windows draws ordinary rows.
    unsafe fn custom_draw_list(&self, draw: &NMLVCUSTOMDRAW) -> u32 {
        if is_skipped(Part::ListDrawing) {
            return CDRF_DODEFAULT;
        }
        if draw.nmcd.dwDrawStage == CDDS_PREPAINT {
            return CDRF_NOTIFYITEMDRAW;
        }
        if draw.nmcd.dwDrawStage != CDDS_ITEMPREPAINT {
            return CDRF_DODEFAULT;
        }
        let row = draw.nmcd.dwItemSpec;
        let text = match self.files.borrow().row(row) {
            Some(Row::Heading { kind, count }) => self.heading_text(kind, *count),
            _ => return CDRF_DODEFAULT,
        };
        let (theme, fonts) = (self.theme(), self.fonts());
        // `left` says which rectangle is wanted before the call.
        let mut area = RECT { left: LVIR_BOUNDS as i32, ..Default::default() };
        send(self.list.get(), LVM_GETITEMRECT, row, &mut area as *mut _ as isize);
        let mut client = RECT::default();
        let _ = GetClientRect(self.list.get(), &mut client);
        area.right = client.right;
        FillRect(draw.nmcd.hdc, &area, theme.background);
        let line = RECT { top: area.bottom - 1, ..area };
        FillRect(draw.nmcd.hdc, &line, theme.line);
        area.left += self.scale(6);
        let format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
        draw_text(draw.nmcd.hdc, &text, fonts.bold, theme.colours.heading, area, format);
        CDRF_SKIPDEFAULT
    }

    /// Draws the column headers, which have no reliable dark appearance.
    unsafe fn custom_draw_header(&self, draw: &NMCUSTOMDRAW) -> u32 {
        if is_skipped(Part::ListDrawing) {
            return CDRF_DODEFAULT;
        }
        step("drawing a column header");
        let theme = self.theme();
        if draw.dwDrawStage == CDDS_PREPAINT {
            return CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT;
        }
        if draw.dwDrawStage == CDDS_POSTPAINT {
            // Windows fills the space beyond the last column in its own
            // colour after drawing the items, so cover that at the end.
            let mut area = RECT::default();
            let _ = GetClientRect(draw.hdr.hwndFrom, &mut area);
            let mut last = RECT::default();
            let last_column = COLUMNS.len() - 1;
            send(draw.hdr.hwndFrom, HDM_GETITEMRECT, last_column, &mut last as *mut _ as isize);
            area.left = last.right;
            FillRect(draw.hdc, &area, theme.background);
            return CDRF_DODEFAULT;
        }
        if draw.dwDrawStage != CDDS_ITEMPREPAINT {
            return CDRF_DODEFAULT;
        }
        let Some((text, _)) = COLUMNS.get(draw.dwItemSpec) else {
            return CDRF_DODEFAULT;
        };
        let mut area = draw.rc;
        FillRect(draw.hdc, &area, theme.background);
        FillRect(draw.hdc, &RECT { left: area.right - 1, ..area }, theme.line);
        FillRect(draw.hdc, &RECT { top: area.bottom - 1, ..area }, theme.line);
        area.left += self.scale(6);
        area.right -= self.scale(6);
        let alignment = if draw.dwItemSpec == SIZE_COLUMN { DT_RIGHT } else { DT_LEFT };
        let format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS | alignment;
        let text = self.translations.get(*text);
        let font = self.fonts().regular;
        draw_text(draw.hdc, text, font, theme.colours.faint_text, area, format);
        CDRF_SKIPDEFAULT
    }

    // ----- Messages from the list -----

    /// Supplies the text and icon of a row that is about to be drawn.
    unsafe fn fill_row(&self, info: &mut NMLVDISPINFOW) {
        let item = &mut info.item;
        // Copy what is needed, so that nothing is borrowed during the lookups.
        let entry: Option<Entry> = self.files.borrow().entry_at(item.iItem as usize).cloned();
        if item.mask.contains(LVIF_IMAGE) {
            item.iImage = entry.as_ref().map_or(I_IMAGENONE, |entry| self.types.get(entry).icon);
        }
        if item.mask.contains(LVIF_TEXT) && (item.cchTextMax > 0) {
            let text = entry.map_or(String::new(), |entry| self.cell_text(&entry, item.iSubItem));
            write_text(&text, item.pszText, item.cchTextMax as usize);
        }
    }

    fn cell_text(&self, entry: &Entry, column: i32) -> String {
        match COLUMNS.get(column as usize).map(|(text, _)| *text) {
            Some(Text::ColumnName) => entry.name.clone(),
            Some(Text::ColumnModified) => entry.modified.map_or(String::new(), files::format_date),
            Some(Text::ColumnType) => self.types.get(entry).description,
            Some(Text::ColumnSize) if (!entry.is_folder) => format::size(entry.size),
            _ => String::new(),
        }
    }

    unsafe fn notified(&self, lparam: LPARAM) -> LRESULT {
        let header = &*(lparam.0 as *const NMHDR);
        if header.hwndFrom != self.list.get() {
            return HANDLED;
        }
        match header.code {
            LVN_GETDISPINFOW => self.fill_row(&mut *(lparam.0 as *mut NMLVDISPINFOW)),
            // Finding by typing is not implemented; zero would mean "row 0".
            LVN_ODFINDITEMW => return LRESULT(-1),
            NM_CUSTOMDRAW => {
                let result = self.custom_draw_list(&*(lparam.0 as *const NMLVCUSTOMDRAW));
                return LRESULT(result as isize);
            }
            LVN_ITEMCHANGED => {
                let change = std::ptr::read_unaligned(lparam.0 as *const NMLISTVIEW);
                let gained = change.uNewState & (!change.uOldState);
                let wanted = LVIS_FOCUSED.0 | LVIS_SELECTED.0;
                let is_heading = usize::try_from(change.iItem)
                    .is_ok_and(|row| self.files.borrow().is_heading(row));
                if is_heading && ((gained & wanted) != 0) {
                    let row = WPARAM(change.iItem as usize);
                    let window = Some(self.window.get());
                    let _ = PostMessageW(window, WM_SKIP_HEADING, row, LPARAM(0));
                }
            }
            LVN_ITEMACTIVATE => {
                let activated = std::ptr::read_unaligned(lparam.0 as *const NMITEMACTIVATE);
                let path =
                    usize::try_from(activated.iItem).ok().and_then(|row| self.path_of_row(row));
                if let Some(path) = path {
                    self.open_path(path);
                }
            }
            _ => {}
        }
        HANDLED
    }

    /// Moves the selection from a heading to the next file in the direction
    /// the user was going.
    unsafe fn skip_heading(&self, heading: usize) {
        // Focus and selection each cause a message, so only act on the first.
        let state = send(
            self.list.get(),
            LVM_GETITEMSTATE,
            heading,
            (LVIS_FOCUSED.0 | LVIS_SELECTED.0) as isize,
        );
        if state == 0 {
            return;
        }
        let going_up = GetKeyState(VK_UP.0 as i32) < 0;
        let direction = if going_up { Direction::Up } else { Direction::Down };
        self.set_row_state(heading, 0);
        let target = self.files.borrow().nearest_entry_row(heading, direction);
        if let Some(target) = target {
            self.set_row_state(target, LVIS_FOCUSED.0 | LVIS_SELECTED.0);
            send(self.list.get(), LVM_ENSUREVISIBLE, target, 0);
        }
    }
}

/// Converts typed text to a complete path in the standard Windows form.
fn standard_path(typed: &str) -> Option<PathBuf> {
    let path = PathBuf::from(windows_path::normalise(typed)?);
    // This resolves `..` and relative paths without touching the disk.
    Some(std::path::absolute(&path).unwrap_or(path))
}

/// Copies text into a fixed-size buffer supplied by Windows.
unsafe fn write_text(text: &str, target: PWSTR, capacity: usize) {
    let mut length = 0;
    for unit in text.encode_utf16().take(capacity - 1) {
        target.0.add(length).write(unit);
        length += 1;
    }
    target.0.add(length).write(0);
}

/// Handles messages for the main window.
unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Some messages arrive before the window's handle has been stored.
    let Some(app) = APP.get().filter(|app| app.window.get() == window) else {
        return DefWindowProcW(window, message, wparam, lparam);
    };
    match message {
        WM_FOLDER_READ => app.folder_was_read(receive(lparam)),
        WM_HELPER_EVENT => app.helper_reported(receive(lparam)),
        WM_MEASURED => app.folders_were_measured(receive(lparam)),
        WM_SKIP_HEADING => app.skip_heading(wparam.0),
        WM_SIZE => app.arrange(),
        WM_PAINT => app.paint(),
        // Everything is painted in full, so erasing would only cause flicker.
        WM_ERASEBKGND => return LRESULT(1),
        WM_NOTIFY => return app.notified(lparam),
        WM_DRAWITEM => {
            app.draw_item(&*(lparam.0 as *const DRAWITEMSTRUCT));
            return LRESULT(1);
        }
        WM_MEASUREITEM => {
            app.measure_item(&mut *(lparam.0 as *mut MEASUREITEMSTRUCT));
            return LRESULT(1);
        }
        WM_CTLCOLOREDIT => {
            let theme = app.theme();
            let dc = HDC(wparam.0 as *mut _);
            SetTextColor(dc, theme.colours.text);
            SetBkColor(dc, theme.colours.panel);
            return LRESULT(theme.panel.0 as isize);
        }
        WM_COMMAND => {
            // The low word is the control and the high word what happened.
            let (control, event) = (wparam.0 & 0xFFFF, (wparam.0 >> 16) & 0xFFFF);
            let button = control.checked_sub(FIRST_BUTTON).and_then(|index| BUTTONS.get(index));
            if let Some(button) = button.filter(|_| event == (BN_CLICKED as usize)) {
                app.button_pressed(*button);
            }
        }
        WM_CONTEXTMENU if (HWND(wparam.0 as *mut _) == app.list.get()) => {
            // The position is packed as two signed 16-bit numbers.
            let x = (lparam.0 & 0xFFFF) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            app.show_menu(POINT { x, y });
        }
        // Sent once a menu is on screen and waiting for the user.
        WM_ENTERIDLE => {
            if let Some(started) = app.menu_started.take() {
                let taken: Duration = started.elapsed();
                app.log.write(&format!("Our own menu: {}", timing::milliseconds(taken)));
            }
        }
        WM_TIMER if (wparam.0 == HELPER_TIMER) => app.replace_helper("stopped responding"),
        WM_DPICHANGED => {
            app.set_dpi((wparam.0 & 0xFFFF) as u32);
            let area = &*(lparam.0 as *const RECT);
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(window, None, area.left, area.top, width, height, flags);
        }
        WM_DESTROY => {
            // End the helper now, rather than leaving it to notice.
            drop(app.helper.replace(None));
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(window, message, wparam, lparam),
    }
    HANDLED
}

/// Handles messages for the list, before the list itself.
///
/// The column headers send their drawing messages to the list, not to us.
unsafe extern "system" fn list_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_NOTIFY {
        let header = &*(lparam.0 as *const NMHDR);
        if header.code == NM_CUSTOMDRAW {
            if let Some(app) = APP.get() {
                let draw = &*(lparam.0 as *const NMCUSTOMDRAW);
                return LRESULT(app.custom_draw_header(draw) as isize);
            }
        }
    }
    DefSubclassProc(window, message, wparam, lparam)
}
