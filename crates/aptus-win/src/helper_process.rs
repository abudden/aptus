//! The helper process, which loads other vendors' shell extensions.
//!
//! It has one hidden window, used as the owner of the menus.  Requests arrive
//! on standard input and events leave on standard output.  If the main
//! program goes away, standard input closes and the helper exits.

use aptus_core::helper_protocol::{Event, Request};
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::time::Instant;
use windows::core::{w, Error, Interface, Result, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Diagnostics::Debug::{
    SetErrorMode, SetUnhandledExceptionFilter, EXCEPTION_POINTERS, SEM_FAILCRITICALERRORS,
    SEM_NOGPFAULTERRORBOX,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IContextMenu, IContextMenu2, IContextMenu3, IShellFolder, SHBindToParent, SHParseDisplayName,
    ShellExecuteW, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFO,
    CMINVOKECOMMANDINFOEX,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::win::{receive, Mailbox, HANDLED};

/// A request has arrived from the reader thread.
const WM_REQUEST: u32 = WM_APP + 1;

/// Says that the Unicode fields are filled in.  The `windows` crate lacks it.
const CMIC_MASK_UNICODE: u32 = 0x4000;

/// The identifiers offered to extensions for their menu items.
const FIRST_COMMAND: u32 = 1;
const LAST_COMMAND: u32 = 0x7FFF;

/// The menu currently open, needed while Windows draws its submenus.
struct OpenMenu {
    menu: IContextMenu,
    started: Instant,
    reported: bool,
}

thread_local! {
    static OPEN_MENU: RefCell<Option<OpenMenu>> = const { RefCell::new(None) };
}

/// Runs until the main program closes the pipe.
pub fn run() {
    // SAFETY: ordinary single-threaded window creation.  The window procedure
    // matches the messages posted to it.
    unsafe {
        exit_immediately_on_faults();
        // Extensions expect OLE, not just COM, to be ready.
        if OleInitialize(None).is_err() {
            return;
        }
        if let Ok(window) = create_window() {
            start_reader(Mailbox::new(window), window.0 as isize);
            report(&Event::Ready);
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        OleUninitialize();
    }
}

/// Makes a crash end the process at once.
///
/// Otherwise Windows' error reporting keeps the failed process alive while it
/// gathers information, and may show a message, so Aptus would not notice the
/// crash until its time limit expired.
unsafe fn exit_immediately_on_faults() {
    unsafe extern "system" fn exit(_: *const EXCEPTION_POINTERS) -> i32 {
        const EXIT_CODE: u32 = 1;
        let _ = TerminateProcess(GetCurrentProcess(), EXIT_CODE);
        // Not normally reached: the process has ended.
        EXCEPTION_EXECUTE_HANDLER
    }
    const EXCEPTION_EXECUTE_HANDLER: i32 = 1;
    SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    SetUnhandledExceptionFilter(Some(exit));
}

unsafe fn create_window() -> Result<HWND> {
    let instance = GetModuleHandleW(None)?;
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_procedure),
        hInstance: instance.into(),
        lpszClassName: w!("AptusHelper"),
        ..Default::default()
    };
    RegisterClassW(&class);
    CreateWindowExW(
        WS_EX_TOOLWINDOW,
        w!("AptusHelper"),
        w!(""),
        WS_POPUP,
        0,
        0,
        0,
        0,
        None,
        None,
        Some(instance.into()),
        None,
    )
}

/// Reads requests on a separate thread, because reading blocks.
fn start_reader(mailbox: Mailbox, window: isize) {
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Some(request) = Request::decode(&line) {
                mailbox.post(WM_REQUEST, request);
            }
        }
        // The main program has gone.
        // SAFETY: posting is allowed from any thread.
        unsafe {
            let _ = PostMessageW(Some(HWND(window as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    });
}

fn report(event: &Event) {
    let mut output = std::io::stdout().lock();
    let _ = writeln!(output, "{}", event.encode());
    let _ = output.flush();
}

unsafe extern "system" fn window_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_REQUEST => {
            handle_request(window, receive::<Request>(lparam));
            return HANDLED;
        }
        // Sent once the menu is on screen and waiting for the user.
        WM_ENTERIDLE => {
            OPEN_MENU.with_borrow_mut(|open| {
                if let Some(open) = open.as_mut().filter(|open| !open.reported) {
                    open.reported = true;
                    report(&Event::MenuShown(open.started.elapsed()));
                }
            });
        }
        // Extensions fill in and draw their submenus in response to these.
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR => {
            if let Some(result) = forward_to_extension(message, wparam, lparam) {
                return result;
            }
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return HANDLED;
        }
        _ => {}
    }
    DefWindowProcW(window, message, wparam, lparam)
}

unsafe fn forward_to_extension(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    // Copy the reference out first: the extension may cause more messages.
    let menu = OPEN_MENU.with_borrow(|open| open.as_ref().map(|open| open.menu.clone()))?;
    if let Ok(menu) = menu.cast::<IContextMenu3>() {
        let mut result = LRESULT(0);
        return menu
            .HandleMenuMsg2(message, wparam, lparam, Some(&mut result))
            .ok()
            .map(|()| result);
    }
    let menu = menu.cast::<IContextMenu2>().ok()?;
    menu.HandleMenuMsg(message, wparam, lparam).ok().map(|()| LRESULT(0))
}

unsafe fn handle_request(window: HWND, request: Request) {
    match request {
        Request::ShowMenu { x, y, path } => {
            if let Err(error) = show_menu(window, POINT { x, y }, &path) {
                report(&Event::Failed(error.message()));
            }
            OPEN_MENU.set(None);
            report(&Event::MenuClosed);
        }
        Request::Open { path } => {
            let path = HSTRING::from(path);
            // Values of 32 or below are errors.
            let result =
                ShellExecuteW(Some(window), None, &path, None, None, SW_SHOWNORMAL).0 as isize;
            if result <= 32 {
                report(&Event::Failed(format!("opening failed with code {result}")));
            }
        }
        // Not `abort`, which Windows would report as our own fault handling;
        // this behaves like an extension that misuses memory.
        Request::Crash => std::ptr::null_mut::<u8>().write_volatile(0),
        Request::Hang => loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        },
    }
}

/// Adds what was being done to an error, for the log.
fn during(step: &str, error: Error) -> Error {
    Error::new(error.code(), format!("{} (while {step})", error.message()))
}

/// Shows the old-style menu for one file or folder and runs the choice.
unsafe fn show_menu(window: HWND, position: POINT, path: &str) -> Result<()> {
    let started = Instant::now();
    let mut item: *mut ITEMIDLIST = std::ptr::null_mut();
    SHParseDisplayName(&HSTRING::from(path), None, &mut item, 0, None)
        .map_err(|error| during("finding the item", error))?;
    let result = show_menu_for_item(window, position, item, started);
    CoTaskMemFree(Some(item as *const _));
    result
}

unsafe fn show_menu_for_item(
    window: HWND,
    position: POINT,
    item: *const ITEMIDLIST,
    started: Instant,
) -> Result<()> {
    // `child` points into `item`, so it must not be freed separately.
    let mut child: *mut ITEMIDLIST = std::ptr::null_mut();
    let parent: IShellFolder = SHBindToParent(item, Some(&mut child))
        .map_err(|error| during("finding its folder", error))?;
    let context: IContextMenu = parent
        .GetUIObjectOf(window, &[child as *const _], None)
        .map_err(|error| during("getting its menu", error))?;

    let menu = CreatePopupMenu()?;
    // Extended verbs are those normally shown only when holding Shift.
    let filled = context
        .QueryContextMenu(menu, 0, FIRST_COMMAND, LAST_COMMAND, CMF_NORMAL | CMF_EXTENDEDVERBS)
        .ok();
    if let Err(error) = filled {
        let _ = DestroyMenu(menu);
        return Err(during("filling the menu", error));
    }

    OPEN_MENU.set(Some(OpenMenu { menu: context.clone(), started, reported: false }));
    // Without this, clicking elsewhere would not close the menu.
    let _ = SetForegroundWindow(window);
    let chosen = TrackPopupMenuEx(
        menu,
        (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
        position.x,
        position.y,
        window,
        None,
    )
    .0 as u32;

    let result = if chosen >= FIRST_COMMAND {
        // Commands are identified by number, passed in place of a pointer.
        let verb = (chosen - FIRST_COMMAND) as usize;
        let command = CMINVOKECOMMANDINFOEX {
            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            fMask: CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE,
            hwnd: window,
            lpVerb: PCSTR(verb as *const u8),
            lpVerbW: PCWSTR(verb as *const u16),
            nShow: SW_SHOWNORMAL.0,
            ptInvoke: position,
            ..Default::default()
        };
        context
            .InvokeCommand(&command as *const _ as *const CMINVOKECOMMANDINFO)
            .map_err(|error| during("running the command", error))
    } else {
        Ok(())
    };
    let _ = DestroyMenu(menu);
    result
}
