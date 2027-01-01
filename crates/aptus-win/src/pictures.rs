//! The small pictures beside menu items and on the toolbar.
//!
//! All of them come from Windows or from the user's own programs when Aptus
//! runs, so none has to be included with Aptus.

use aptus_core::command::Command;
use aptus_core::file_list::Entry;
use aptus_core::i18n::Text;
use aptus_core::menu::{Action, MenuItem};
use aptus_core::programs::{self, Program};
use std::path::Path;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, COLORREF, GENERIC_READ, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, FillRect, HDC};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, MSG, WINDOW_STYLE, WM_SETFONT, WS_EX_TOPMOST, WS_POPUP,
};

use crate::app::App;
use crate::chrome::Hot;
use crate::io::Job;
use crate::shell::TypeCache;
use crate::theme;
use crate::win::{pointer, send, wide};

/// Asks Windows what a link to a program from its Store contains.
const FSCTL_GET_REPARSE_POINT: u32 = 0x0009_00A8;

/// A picture for a menu item or a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its position in Windows' list of icons.
    pub icon: i32,
    /// Whether to add a plus sign, for commands that create something.
    pub has_plus: bool,
}

/// The real file behind the kind of link that the Windows Store makes for
/// programs such as Windows Terminal.  The link itself has no icon.
pub fn behind_alias(path: &str) -> Option<String> {
    if !path.to_lowercase().contains(r"\microsoft\windowsapps\") {
        return None;
    }
    /// The most that Windows stores in a link.
    const LARGEST: usize = 16 * 1024;
    let name = wide(path);
    let mut data = vec![0u8; LARGEST];
    let mut length = 0u32;
    // SAFETY: the name and buffer are live, the size is the buffer's, and the
    // file is closed once.
    unsafe {
        let flags = FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let access = GENERIC_READ.0;
        let file = CreateFileW(pointer(&name), access, share, None, OPEN_EXISTING, flags, None);
        let file = file.ok()?;
        let result = DeviceIoControl(
            file,
            FSCTL_GET_REPARSE_POINT,
            None,
            0,
            Some(data.as_mut_ptr() as *mut _),
            data.len() as u32,
            Some(&mut length),
            None,
        );
        let _ = CloseHandle(file);
        result.ok()?;
    }
    programs::alias_target(&data[..length as usize])
}

impl App {
    // ----- Choosing pictures -----

    /// The icon of a file, if it has been read.  If not, this starts reading
    /// it, so that it is ready next time.
    pub fn icon_of_path(&self, path: &str) -> Option<i32> {
        if let Some(icon) = self.icons.borrow().get(path) {
            return *icon;
        }
        self.icons.borrow_mut().insert(path.to_string(), None);
        self.io().start(Job::Icon(path.to_string()));
        None
    }

    /// Reads the icons of every program that may appear in a menu, so that
    /// they are ready when one is opened.
    pub fn learn_program_icons(&self) {
        for program in Program::ALL {
            self.program_icon(*program);
        }
        self.icon_of_path(&explorer_path());
        let commands = self.external.settings.borrow().commands.clone();
        for command in commands.values() {
            self.icon_of_path(&command.program);
        }
    }

    fn program_icon(&self, program: Program) -> Option<i32> {
        let path = self.external.path_of(program)?;
        if program == Program::SevenZip {
            // This one only shows progress.  The main window has the icon that
            // people know.
            let main = Path::new(&path).with_file_name("7zFM.exe");
            let icon = self.icon_of_path(&main.to_string_lossy());
            return self.icon_of_path(&path).filter(|_| icon.is_none()).or(icon);
        }
        self.icon_of_path(&path)
    }

    /// The picture for a command, whether in a menu or on the toolbar.
    pub fn command_picture(&self, command: Command) -> Option<Picture> {
        let new = |icon: i32| Some(Picture { icon, has_plus: true });
        let plain = |icon: i32| Picture { icon, has_plus: false };
        match command {
            Command::NewFolder => new(self.types.folder().icon),
            Command::NewTextFile => {
                let entry = Entry { name: "a.txt".to_string(), ..Entry::default() };
                new(self.types.get(&entry).icon)
            }
            Command::OpenInExplorer => self.icon_of_path(&explorer_path()).map(plain),
            Command::Open => self.icon_for_opening().map(plain),
            _ => command.program().and_then(|program| self.program_icon(program)).map(plain),
        }
    }

    /// The picture for a menu item.
    pub fn item_picture(&self, item: &MenuItem) -> Option<Picture> {
        let plain = |icon: i32| Picture { icon, has_plus: false };
        match item {
            MenuItem::Command(command) => self.command_picture(*command),
            MenuItem::Submenu(Text::MenuSevenZip, _) => {
                self.program_icon(Program::SevenZip).map(plain)
            }
            MenuItem::Named(_, action) => match action {
                Action::Command(command) => self.command_picture(*command),
                Action::Go(_) => Some(plain(self.types.folder().icon)),
                Action::OpenWith(id) => self.handler_icon(id).map(plain),
                Action::Custom(id) => {
                    let settings = self.external.settings.borrow();
                    let program = settings.commands.get(id)?.program.clone();
                    drop(settings);
                    self.icon_of_path(&program).map(plain)
                }
                Action::Archive(_) => None,
            },
            MenuItem::Separator | MenuItem::Submenu(..) => None,
        }
    }

    // ----- Drawing -----

    /// Draws a picture at the left of a place, centred on `middle`.
    pub unsafe fn draw_picture(
        &self,
        dc: HDC,
        picture: Picture,
        left: i32,
        middle: i32,
        is_enabled: bool,
    ) {
        let size = TypeCache::icon_size();
        if is_enabled {
            self.draw_icon(dc, picture.icon, left, middle);
        } else {
            let faint = IMAGELISTDRAWPARAMS {
                cbSize: std::mem::size_of::<IMAGELISTDRAWPARAMS>() as u32,
                himl: TypeCache::image_list(),
                i: picture.icon,
                hdcDst: dc,
                x: left,
                y: middle - (size / 2),
                rgbBk: COLORREF(CLR_NONE as u32),
                rgbFg: COLORREF(CLR_DEFAULT as u32),
                fStyle: ILD_TRANSPARENT.0,
                // How solid it is, where 255 is completely.
                fState: ILS_ALPHA,
                Frame: 90,
                ..Default::default()
            };
            let _ = ImageList_DrawIndirect(&faint);
        }
        if picture.has_plus && is_enabled {
            self.draw_plus(dc, left + size, middle + (size / 2));
        }
    }

    /// Draws a small plus sign with a pale edge, given its bottom right corner.
    unsafe fn draw_plus(&self, dc: HDC, right: i32, bottom: i32) {
        let unit = self.scale(1);
        let (x, y) = (right - (unit * 3), bottom - (unit * 4));
        let fill = |reach: i32, half: i32, colour| {
            let brush = CreateSolidBrush(colour);
            let bars = [
                RECT { left: x - reach, right: x + reach, top: y - half, bottom: y + half },
                RECT { left: x - half, right: x + half, top: y - reach, bottom: y + reach },
            ];
            for bar in bars {
                FillRect(dc, &bar, brush);
            }
            let _ = DeleteObject(brush.into());
        };
        fill(unit * 5, unit * 2, theme::LIGHT.background);
        fill(unit * 4, unit, theme::PLUS);
    }

    // ----- Names of toolbar buttons -----

    /// Creates the small window that names a button under the pointer.
    pub unsafe fn create_tip(&self) {
        let style = WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX);
        let window = self.window.get();
        let tip = CreateWindowExW(
            WS_EX_TOPMOST,
            TOOLTIPS_CLASSW,
            None,
            style,
            0,
            0,
            0,
            0,
            Some(window),
            None,
            None,
            None,
        );
        let Ok(tip) = tip else {
            return;
        };
        self.chrome.tip.set(tip);
        let mut empty = [0u16; 1];
        let tool = self.tip_for(RECT::default(), &mut empty);
        send(tip, TTM_ADDTOOLW, 0, &tool as *const _ as isize);
    }

    fn tip_for(&self, area: RECT, text: &mut [u16]) -> TTTOOLINFOW {
        TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            hwnd: self.window.get(),
            uId: 1,
            rect: area,
            lpszText: PWSTR(text.as_mut_ptr()),
            ..Default::default()
        }
    }

    /// Changes the tip to suit what is under the pointer.
    pub fn update_tip(&self, hot: Option<Hot>, area: RECT) {
        let (text, area) = match hot {
            Some(Hot::Command(command)) => {
                let name = self.command_text(command);
                let text = match command.shortcuts().first() {
                    Some(keys) => self
                        .translations
                        .format(Text::ToolbarTip, &[("name", &name), ("shortcut", keys)]),
                    None => name,
                };
                (text, area)
            }
            _ => (String::new(), RECT::default()),
        };
        let mut text = wide(&text);
        let tool = self.tip_for(area, &mut text);
        let tip = self.chrome.tip.get();
        send(tip, TTM_NEWTOOLRECTW, 0, &tool as *const _ as isize);
        send(tip, TTM_UPDATETIPTEXTW, 0, &tool as *const _ as isize);
    }

    /// Tells the tip what the mouse is doing, so that it can appear and
    /// disappear at the usual times.
    pub fn tell_tip(&self, message: u32, wparam: WPARAM, lparam: LPARAM) {
        let message = MSG {
            hwnd: self.window.get(),
            message,
            wParam: wparam,
            lParam: lparam,
            ..MSG::default()
        };
        send(self.chrome.tip.get(), TTM_RELAYEVENT, 0, &message as *const _ as isize);
    }

    pub fn set_tip_font(&self) {
        send(self.chrome.tip.get(), WM_SETFONT, self.fonts().regular.0 as usize, 0);
    }
}

fn explorer_path() -> String {
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    format!(r"{windows}\explorer.exe")
}
