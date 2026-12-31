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
use windows::Win32::Foundation::{
    ERROR_CANCELLED, E_INVALIDARG, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::System::Com::{CoTaskMemFree, IDataObject};
use windows::Win32::System::Diagnostics::Debug::{
    SetErrorMode, SetUnhandledExceptionFilter, EXCEPTION_POINTERS, SEM_FAILCRITICALERRORS,
    SEM_NOGPFAULTERRORBOX,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IAssocHandler, IContextMenu, IContextMenu2, IContextMenu3, ILFindLastID, IShellFolder,
    SHBindToObject, SHBindToParent, SHMultiFileProperties, SHObjectProperties, SHOpenWithDialog,
    SHParseDisplayName, ShellExecuteW, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE,
    CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, OAIF_ALLOW_REGISTRATION, OAIF_EXEC,
    OAIF_REGISTER_EXT, OPENASINFO, SHOP_FILEPATH,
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
pub unsafe fn exit_immediately_on_faults() {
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
        Request::ShowMenu { x, y, paths } => {
            report_failure(show_items_menu(window, POINT { x, y }, &paths));
            OPEN_MENU.set(None);
            report(&Event::MenuClosed);
        }
        Request::ShowFolderMenu { x, y, path } => {
            report_failure(show_folder_menu(window, POINT { x, y }, &path));
            OPEN_MENU.set(None);
            report(&Event::MenuClosed);
        }
        Request::OpenWith { program, paths } => report_failure(open_with(&program, &paths)),
        Request::ChooseProgram { path } => report_failure(choose_program(window, &path)),
        Request::Properties { paths } => report_failure(show_properties(window, &paths)),
        Request::Open { path } => {
            let path = HSTRING::from(path);
            // Values of 32 or below are errors.
            let result =
                ShellExecuteW(Some(window), None, &path, None, None, SW_SHOWNORMAL).0 as isize;
            if result <= 32 {
                report(&Event::Failed(format!("opening failed with code {result}")));
            }
        }
        // These go to a process of their own.
        Request::FindOverlays { .. } | Request::FindPhones | Request::ReadPhone { .. } => {}
        // Not `abort`, which Windows would report as our own fault handling;
        // this behaves like an extension that misuses memory.
        Request::Crash => std::ptr::null_mut::<u8>().write_volatile(0),
        Request::Hang => loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        },
    }
}

fn report_failure(result: Result<()>) {
    if let Err(error) = result {
        report(&Event::Failed(error.message()));
    }
}

/// Adds what was being done to an error, for the log.
fn during(step: &str, error: Error) -> Error {
    Error::new(error.code(), format!("{} (while {step})", error.message()))
}

/// Items in the form used by the shell, which must all be in one folder.
struct ShellItems(Vec<*mut ITEMIDLIST>);

impl ShellItems {
    unsafe fn find(paths: &[String]) -> Result<ShellItems> {
        let mut items = ShellItems(Vec::new());
        for path in paths {
            let mut item: *mut ITEMIDLIST = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(path.as_str()), None, &mut item, 0, None)
                .map_err(|error| during("finding the item", error))?;
            items.0.push(item);
        }
        Ok(items)
    }

    /// Gets something that acts on all of the items together.
    unsafe fn object<T: Interface>(&self, window: HWND) -> Result<T> {
        let first = self.0.first().ok_or_else(|| Error::from_hresult(E_INVALIDARG))?;
        let parent: IShellFolder =
            SHBindToParent(*first, None).map_err(|error| during("finding its folder", error))?;
        // These point into the items, so must not be freed separately.
        let names: Vec<*const ITEMIDLIST> =
            self.0.iter().map(|item| ILFindLastID(*item) as *const _).collect();
        parent
            .GetUIObjectOf::<T>(window, &names, None)
            .map_err(|error| during("asking its folder about it", error))
    }
}

impl Drop for ShellItems {
    fn drop(&mut self) {
        for item in &self.0 {
            // SAFETY: each was allocated by the shell and is freed only here.
            unsafe { CoTaskMemFree(Some(*item as *const _)) };
        }
    }
}

/// Shows the old-style menu for some items and runs the choice.
unsafe fn show_items_menu(window: HWND, position: POINT, paths: &[String]) -> Result<()> {
    let started = Instant::now();
    let context: IContextMenu = ShellItems::find(paths)?.object(window)?;
    show_menu(window, position, context, started, None)
}

/// Shows the old-style menu for the empty space in a folder.
unsafe fn show_folder_menu(window: HWND, position: POINT, path: &str) -> Result<()> {
    let started = Instant::now();
    let items = ShellItems::find(&[path.to_string()])?;
    let folder: IShellFolder = SHBindToObject(None, items.0[0], None)
        .map_err(|error| during("opening the folder", error))?;
    let context: IContextMenu = folder
        .CreateViewObject(window)
        .map_err(|error| during("asking the folder for its menu", error))?;
    show_menu(window, position, context, started, Some(path))
}

unsafe fn open_with(program: &str, paths: &[String]) -> Result<()> {
    let extension = paths
        .first()
        .and_then(|path| path.rsplit_once('.'))
        .map(|(_, extension)| format!(".{}", extension.to_lowercase()))
        .unwrap_or_default();
    let handlers = crate::external::each_handler(&extension);
    let is_wanted = |handler: &&IAssocHandler| {
        // SAFETY: the shell allocates the name, which is freed after copying.
        unsafe {
            handler.GetName().is_ok_and(|name| {
                let is_same = name.to_string().is_ok_and(|name| name == program);
                CoTaskMemFree(Some(name.0 as *const _));
                is_same
            })
        }
    };
    let handler = handlers
        .iter()
        .find(is_wanted)
        .ok_or_else(|| Error::new(E_INVALIDARG, "the program is no longer listed"))?;
    let data: IDataObject = ShellItems::find(paths)?.object(HWND::default())?;
    handler.Invoke(&data)
}

unsafe fn choose_program(window: HWND, path: &str) -> Result<()> {
    let path = HSTRING::from(path);
    let request = OPENASINFO {
        pcszFile: PCWSTR(path.as_ptr()),
        pcszClass: PCWSTR::null(),
        oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT | OAIF_EXEC,
    };
    let _ = SetForegroundWindow(window);
    let result = SHOpenWithDialog(Some(window), &request);
    // Closing the window without choosing is not a problem.
    let was_cancelled =
        result.as_ref().is_err_and(|error| error.code() == ERROR_CANCELLED.to_hresult());
    if was_cancelled {
        Ok(())
    } else {
        result
    }
}

unsafe fn show_properties(window: HWND, paths: &[String]) -> Result<()> {
    if let [path] = paths {
        let path = HSTRING::from(path.as_str());
        SHObjectProperties(Some(window), SHOP_FILEPATH, &path, None).ok()
    } else {
        let data: IDataObject = ShellItems::find(paths)?.object(window)?;
        SHMultiFileProperties(&data, 0)
    }
}

/// Shows a menu supplied by the shell and its extensions, and runs the choice
/// in the given folder.
unsafe fn show_menu(
    window: HWND,
    position: POINT,
    context: IContextMenu,
    started: Instant,
    folder: Option<&str>,
) -> Result<()> {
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
        let folder = HSTRING::from(folder.unwrap_or_default());
        // Commands such as "New" need to know where they are, twice over.
        let short_folder = std::ffi::CString::new(folder.to_string()).unwrap_or_default();
        let has_folder = !folder.is_empty();
        let command = CMINVOKECOMMANDINFOEX {
            lpDirectory: if has_folder {
                PCSTR(short_folder.as_ptr() as *const u8)
            } else {
                PCSTR::null()
            },
            lpDirectoryW: if has_folder { PCWSTR(folder.as_ptr()) } else { PCWSTR::null() },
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
