//! Small conveniences over the Windows API.

use std::ffi::c_void;
use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DrawTextW, SelectObject, SetBkMode, SetTextColor, DRAW_TEXT_FORMAT, HDC, HFONT, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, LoadImageW, PostMessageW, SendMessageW, HICON, IMAGE_ICON, LR_SHARED,
    SYSTEM_METRICS_INDEX, WM_APP, WM_GETTEXT, WM_GETTEXTLENGTH, WM_SETTEXT,
};

/// Converts text to the zero-terminated UTF-16 that Windows expects.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Sends a message whose reply is wanted immediately.
pub fn send(window: HWND, message: u32, wparam: usize, lparam: isize) -> isize {
    // SAFETY: callers pass pointers in `lparam` only to live local data, and
    // the call does not return until the message has been handled.
    unsafe { SendMessageW(window, message, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0 }
}

/// A window handle that background threads may post messages to.
///
/// Posting is documented as safe from any thread; `HWND` is not `Send` only
/// because it is a raw pointer.
#[derive(Clone, Copy)]
pub struct Mailbox(isize);

impl Mailbox {
    pub fn new(window: HWND) -> Mailbox {
        Mailbox(window.0 as isize)
    }

    /// Posts `value` to the window, which must collect it with [`receive`].
    pub fn post<T: Send>(self, message: u32, value: T) {
        debug_assert!(message >= WM_APP);
        let pointer = Box::into_raw(Box::new(value));
        let window = HWND(self.0 as *mut c_void);
        // SAFETY: ownership of the box passes to the receiving window.
        let posted =
            unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(pointer as isize)) };
        if posted.is_err() {
            // The window has gone, so take the value back and free it.
            // SAFETY: the pointer came from `into_raw` above and was not sent.
            drop(unsafe { Box::from_raw(pointer) });
        }
    }
}

/// Collects a value sent by [`Mailbox::post`].
///
/// # Safety
/// `lparam` must come from a message posted with the same type `T`, and must
/// be collected only once.
pub unsafe fn receive<T>(lparam: LPARAM) -> T {
    *Box::from_raw(lparam.0 as *mut T)
}

/// Draws one piece of text with a transparent background.
pub fn draw_text(
    dc: HDC,
    text: &str,
    font: HFONT,
    colour: COLORREF,
    mut area: RECT,
    format: DRAW_TEXT_FORMAT,
) {
    // An empty `Vec` has no memory behind it, so do not pass one to Windows.
    if text.is_empty() {
        return;
    }
    let mut buffer: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: the device context and font are valid for the whole call.
    unsafe {
        let previous = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, colour);
        DrawTextW(dc, &mut buffer, &mut area, format);
        SelectObject(dc, previous);
    }
}

/// Aptus' own icon, in the size that Windows wants for some purpose.
pub fn app_icon(purpose: SYSTEM_METRICS_INDEX) -> HICON {
    // The number given to the icon in `aptus.rc`.
    const ICON: usize = 1;
    // SAFETY: the icon is part of this program, and Windows shares it, so it is
    // never freed.
    unsafe {
        let size = GetSystemMetrics(purpose);
        let Ok(instance) = GetModuleHandleW(None) else {
            return HICON::default();
        };
        let (instance, name) = (Some(instance.into()), PCWSTR(ICON as *const u16));
        let icon = LoadImageW(instance, name, IMAGE_ICON, size, size, LR_SHARED);
        icon.map_or(HICON::default(), |icon| HICON(icon.0))
    }
}

/// The position in a mouse message, which may be negative.
pub fn position_of(lparam: LPARAM) -> POINT {
    let part = |shift: u32| ((lparam.0 >> shift) & 0xFFFF) as u16 as i16 as i32;
    POINT { x: part(0), y: part(16) }
}

/// The text in an edit control.
pub fn text_of_control(control: HWND) -> String {
    let length = send(control, WM_GETTEXTLENGTH, 0, 0).max(0) as usize;
    let mut buffer = vec![0u16; length + 1];
    let copied = send(control, WM_GETTEXT, buffer.len(), buffer.as_mut_ptr() as isize);
    String::from_utf16_lossy(&buffer[..(copied.max(0) as usize).min(length)])
}

pub fn set_text_of_control(control: HWND, text: &str) {
    let text = wide(text);
    send(control, WM_SETTEXT, 0, text.as_ptr() as isize);
}

/// How long ago this process was created, including the time Windows took to
/// load it, which `Instant` alone cannot show.
pub fn time_since_process_start() -> std::time::Duration {
    let (mut created, mut exited, mut kernel, mut user) = Default::default();
    // SAFETY: all four pointers refer to live local variables.
    let now = unsafe {
        let _ =
            GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user);
        GetSystemTimeAsFileTime()
    };
    let ticks = |time: windows::Win32::Foundation::FILETIME| {
        ((time.dwHighDateTime as u64) << 32) | (time.dwLowDateTime as u64)
    };
    // File times count in units of 100 nanoseconds.
    std::time::Duration::from_nanos(ticks(now).saturating_sub(ticks(created)) * 100)
}

/// The path of a file next to the executable.
pub fn beside_executable(name: &str) -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(Path::parent)
        .map(|folder| folder.join(name))
        .unwrap_or_else(|| name.into())
}

pub fn pointer(text: &[u16]) -> PCWSTR {
    debug_assert_eq!(text.last(), Some(&0));
    PCWSTR(text.as_ptr())
}

/// The reply meaning "handled; do nothing further".
pub const HANDLED: LRESULT = LRESULT(0);
