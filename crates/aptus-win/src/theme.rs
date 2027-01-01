//! Colours, fonts and dark mode.

use std::cell::Cell;
use std::ffi::c_void;
use windows::core::{s, w, BOOL, PCSTR};
use windows::Win32::Foundation::{COLORREF, FARPROC, HWND};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Gdi::{
    AddFontMemResourceEx, CreateFontW, CreateSolidBrush, DeleteObject, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, FONT_WEIGHT, FW_BOLD, FW_NORMAL, HBRUSH, HFONT,
    OUT_DEFAULT_PRECIS,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Controls::SetWindowTheme;

/// The fonts are built in so that there is only one file to copy.
static REGULAR: &[u8] = include_bytes!("../fonts/AtkinsonHyperlegible-Regular.ttf");
static BOLD: &[u8] = include_bytes!("../fonts/AtkinsonHyperlegible-Bold.ttf");
/// The same, made narrower by `scripts/condense-fonts.py`.
static CONDENSED: &[u8] = include_bytes!("../fonts/AptusCondensed-Regular.ttf");
static CONDENSED_BOLD: &[u8] = include_bytes!("../fonts/AptusCondensed-Bold.ttf");

/// The colours of one appearance.
#[derive(Clone, Copy)]
pub struct Colours {
    pub background: COLORREF,
    pub panel: COLORREF,
    pub hover: COLORREF,
    pub text: COLORREF,
    pub faint_text: COLORREF,
    pub line: COLORREF,
    pub heading: COLORREF,
    pub selection: COLORREF,
    /// The background behind the tabs.
    pub strip: COLORREF,
    /// The symbol on a locked tab.
    pub pin: COLORREF,
}

/// Windows stores colours with blue in the highest byte.
const fn rgb(red: u8, green: u8, blue: u8) -> COLORREF {
    COLORREF((red as u32) | ((green as u32) << 8) | ((blue as u32) << 16))
}

pub const LIGHT: Colours = Colours {
    background: rgb(255, 255, 255),
    panel: rgb(243, 243, 243),
    hover: rgb(225, 235, 245),
    text: rgb(20, 20, 20),
    faint_text: rgb(95, 95, 95),
    line: rgb(215, 215, 215),
    heading: rgb(0, 84, 153),
    selection: rgb(204, 228, 247),
    strip: rgb(226, 226, 226),
    pin: rgb(205, 50, 50),
};

pub const DARK: Colours = Colours {
    background: rgb(28, 28, 28),
    panel: rgb(42, 42, 42),
    hover: rgb(62, 66, 72),
    text: rgb(236, 236, 236),
    faint_text: rgb(165, 165, 165),
    line: rgb(70, 70, 70),
    heading: rgb(125, 190, 250),
    selection: rgb(20, 78, 122),
    strip: rgb(16, 16, 16),
    pin: rgb(240, 100, 100),
};

/// The plus sign on commands that create something.
pub const PLUS: COLORREF = rgb(16, 124, 16);

/// The colours in use, with matching brushes.
pub struct Theme {
    pub is_dark: bool,
    pub colours: Colours,
    pub background: HBRUSH,
    pub panel: HBRUSH,
    pub hover: HBRUSH,
    pub line: HBRUSH,
    pub selection: HBRUSH,
    pub strip: HBRUSH,
    pub accent: HBRUSH,
}

impl Theme {
    pub fn new(is_dark: bool) -> Theme {
        let colours = if is_dark { DARK } else { LIGHT };
        // SAFETY: creating a brush has no memory safety requirements.
        let brush = |colour| unsafe { CreateSolidBrush(colour) };
        Theme {
            is_dark,
            colours,
            background: brush(colours.background),
            panel: brush(colours.panel),
            hover: brush(colours.hover),
            line: brush(colours.line),
            selection: brush(colours.selection),
            strip: brush(colours.strip),
            accent: brush(colours.heading),
        }
    }
}

impl Drop for Theme {
    fn drop(&mut self) {
        for brush in [
            self.background,
            self.panel,
            self.hover,
            self.line,
            self.selection,
            self.strip,
            self.accent,
        ] {
            // SAFETY: each brush was created in `new` and is no longer in use.
            let _ = unsafe { DeleteObject(brush.into()) };
        }
    }
}

/// The user interface font at one screen scaling.
pub struct Fonts {
    pub regular: HFONT,
    pub bold: HFONT,
    /// For the drive letters on icons.
    pub small: HFONT,
}

/// Makes the built-in fonts available to this process only.
pub fn register_fonts() {
    for data in [REGULAR, BOLD, CONDENSED, CONDENSED_BOLD] {
        let added = 0u32;
        // SAFETY: the data is static and its length is correct.
        unsafe {
            AddFontMemResourceEx(data.as_ptr() as *const c_void, data.len() as u32, None, &added)
        };
    }
}

impl Fonts {
    /// Creates 9.5 point fonts, slightly larger than Windows' usual 9 because
    /// this typeface looks a little small.
    pub fn new(dpi: u32, is_condensed: bool) -> Fonts {
        // A negative height means the size of the letters, not of the line.
        let height = |points: f32| -(((dpi as f32) * points / 72.0).round() as i32);
        let name = if is_condensed { w!("Aptus Condensed") } else { w!("Atkinson Hyperlegible") };
        let create = |points: f32, weight: FONT_WEIGHT| unsafe {
            // SAFETY: the name is a static string.
            CreateFontW(
                height(points),
                0,
                0,
                0,
                weight.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                name,
            )
        };
        Fonts {
            regular: create(9.5, FW_NORMAL),
            bold: create(9.5, FW_BOLD),
            small: create(7.5, FW_BOLD),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for font in [self.regular, self.bold, self.small] {
            // SAFETY: the fonts were created in `new` and are no longer in use.
            let _ = unsafe { DeleteObject(font.into()) };
        }
    }
}

type AllowForWindow = unsafe extern "system" fn(HWND, BOOL) -> BOOL;
type SetAppMode = unsafe extern "system" fn(i32) -> i32;
type FlushMenus = unsafe extern "system" fn();
/// A function found by number, whose real signature Windows does not tell us.
type Found = FARPROC;

/// Undocumented functions in uxtheme.dll, identified only by number.
///
/// Microsoft provides no official way to make menus and scroll bars dark.
/// If a future version of Windows removes these, those parts stay light and
/// everything else still works.
#[derive(Clone, Copy)]
struct DarkModeFunctions {
    allow_for_window: Option<AllowForWindow>,
    set_app_mode: Option<SetAppMode>,
    flush_menus: Option<FlushMenus>,
}

thread_local! {
    static DARK_MODE: Cell<Option<DarkModeFunctions>> = const { Cell::new(None) };
}

fn dark_mode_functions() -> DarkModeFunctions {
    if let Some(functions) = DARK_MODE.get() {
        return functions;
    }
    // SAFETY: these numbers have had these signatures since Windows 10 1903.
    // A missing function gives `None`.
    let functions = unsafe {
        let library = LoadLibraryW(w!("uxtheme.dll")).ok();
        let find = |number: usize| {
            library.and_then(|library| GetProcAddress(library, PCSTR(number as *const u8)))
        };
        // Wine numbers its functions differently, so avoid calling them there.
        let is_wine = LoadLibraryW(w!("ntdll.dll"))
            .is_ok_and(|library| GetProcAddress(library, s!("wine_get_version")).is_some());
        if is_wine {
            DarkModeFunctions { allow_for_window: None, set_app_mode: None, flush_menus: None }
        } else {
            DarkModeFunctions {
                allow_for_window: std::mem::transmute::<Found, Option<AllowForWindow>>(find(133)),
                set_app_mode: std::mem::transmute::<Found, Option<SetAppMode>>(find(135)),
                flush_menus: std::mem::transmute::<Found, Option<FlushMenus>>(find(136)),
            }
        }
    };
    DARK_MODE.set(Some(functions));
    functions
}

/// Applies the appearance to the title bar and menus.
pub fn apply_to_frame(window: HWND, is_dark: bool) {
    let functions = dark_mode_functions();
    let flag = BOOL::from(is_dark);
    // SAFETY: the attribute is a BOOL, as documented, and the functions were
    // checked for presence.
    unsafe {
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &flag as *const BOOL as *const c_void,
            std::mem::size_of::<BOOL>() as u32,
        );
        if let Some(set_app_mode) = functions.set_app_mode {
            // 2 forces dark and 3 forces light, whatever the Windows setting.
            set_app_mode(if is_dark { 2 } else { 3 });
        }
        if let Some(flush_menus) = functions.flush_menus {
            flush_menus();
        }
    }
}

/// Applies the appearance to a control, including its scroll bars.
pub fn apply_to_control(control: HWND, is_dark: bool) {
    let functions = dark_mode_functions();
    // SAFETY: the theme names are static strings.
    unsafe {
        if let Some(allow_for_window) = functions.allow_for_window {
            let _ = allow_for_window(control, BOOL::from(is_dark));
        }
        let name = if is_dark { w!("DarkMode_Explorer") } else { w!("Explorer") };
        let _ = SetWindowTheme(control, name, None);
    }
}
