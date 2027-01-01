//! A window showing text that can be read, scrolled and copied.

use windows::core::{w, Result};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{FillRect, SetBkColor, SetTextColor, HDC};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{EM_SETSEL, EM_SETTABSTOPS};
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::{App, APP};
use crate::theme;
use crate::win::{app_icon, pointer, send, wide, HANDLED};

const CLASS: windows::core::PCWSTR = w!("AptusReport");

/// Shows some text in a new window.
pub fn show(app: &App, title: &str, text: &str) {
    // SAFETY: ordinary window creation on the main thread.
    if let Err(error) = unsafe { create(app, title, text) } {
        crate::log::write(&format!("Could not show a report: {error}"));
    }
}

unsafe fn create(app: &App, title: &str, text: &str) -> Result<()> {
    let instance = GetModuleHandleW(None)?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance.into(),
        lpszClassName: CLASS,
        hCursor: LoadCursorW(None, IDC_ARROW)?,
        hIcon: app_icon(SM_CXICON),
        ..Default::default()
    };
    // This fails harmlessly if a report has been shown before.
    RegisterClassW(&class);
    let mut owner = RECT::default();
    GetWindowRect(app.window.get(), &mut owner)?;
    let (width, height) = (app.scale(680), app.scale(520));
    let title = wide(title);
    let window = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        CLASS,
        pointer(&title),
        WS_OVERLAPPEDWINDOW,
        owner.left + (((owner.right - owner.left) - width) / 2),
        owner.top + (((owner.bottom - owner.top) - height) / 2),
        width,
        height,
        Some(app.window.get()),
        None,
        Some(instance.into()),
        None,
    )?;
    let style = WS_CHILD
        | WS_VISIBLE
        | WS_VSCROLL
        | WINDOW_STYLE((ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32);
    let edit = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        w!("EDIT"),
        w!(""),
        style,
        0,
        0,
        0,
        0,
        Some(window),
        None,
        Some(instance.into()),
        None,
    )?;
    let is_dark = app.theme().is_dark;
    theme::apply_to_frame(window, is_dark);
    theme::apply_to_control(edit, is_dark);
    send(edit, WM_SETFONT, app.fonts().regular.0 as usize, 0);
    // Line up the second column, if there is one.  Windows measures this in
    // quarters of the width of a letter.
    let tab_stop: u32 = 150;
    send(edit, EM_SETTABSTOPS, 1, &tab_stop as *const u32 as isize);
    let text = wide(text);
    send(edit, WM_SETTEXT, 0, text.as_ptr() as isize);
    let _ = ShowWindow(window, SW_SHOW);
    let _ = SetFocus(Some(edit));
    send(edit, EM_SETSEL, 0, 0);
    Ok(())
}

/// Finds a report that is on screen.
pub fn find() -> Result<HWND> {
    // SAFETY: the name is a static string.
    unsafe { FindWindowW(CLASS, None) }
}

/// Closes a report when Escape is pressed.  Returns whether that happened.
pub fn handle_key(message: &MSG) -> bool {
    let is_escape = (message.message == WM_KEYDOWN) && (message.wParam.0 == (VK_ESCAPE.0 as usize));
    if !is_escape {
        return false;
    }
    // SAFETY: the calls accept any window handle.
    unsafe {
        let window = GetAncestor(message.hwnd, GA_ROOT);
        let mut name = [0u16; 32];
        let length = GetClassNameW(window, &mut name) as usize;
        let is_report = String::from_utf16_lossy(&name[..length]) == "AptusReport";
        is_report && DestroyWindow(window).is_ok()
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_SIZE => {
            let (width, height) = (lparam.0 & 0xFFFF, (lparam.0 >> 16) & 0xFFFF);
            let margin = APP.get().map_or(0, |app| app.scale(10));
            if let Ok(edit) = GetWindow(window, GW_CHILD) {
                // The scroll bar still belongs at the edge.
                let (width, height) = (width as i32 - margin, height as i32 - (margin * 2));
                let _ = MoveWindow(edit, margin, margin, width, height, true);
            }
            HANDLED
        }
        WM_ERASEBKGND => {
            let mut area = RECT::default();
            let _ = GetClientRect(window, &mut area);
            if let Some(app) = APP.get() {
                FillRect(HDC(wparam.0 as *mut _), &area, app.theme().background);
            }
            LRESULT(1)
        }
        // Read-only boxes ask for their colours like this.
        WM_CTLCOLORSTATIC => {
            let Some(app) = APP.get() else {
                return DefWindowProcW(window, message, wparam, lparam);
            };
            let theme = app.theme();
            let dc = HDC(wparam.0 as *mut _);
            SetTextColor(dc, theme.colours.text);
            SetBkColor(dc, theme.colours.background);
            LRESULT(theme.background.0 as isize)
        }
        _ => DefWindowProcW(window, message, wparam, lparam),
    }
}
