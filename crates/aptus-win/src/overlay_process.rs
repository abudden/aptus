//! The process that asks other vendors' extensions, such as TortoiseHg, which
//! files should have a small picture over their icon.
//!
//! It is separate from the other helper because these extensions can be slow,
//! and must not hold up a menu.  Requests arrive on standard input and answers
//! leave on standard output.

use aptus_core::helper_protocol::{Event, Request};
use std::io::{BufRead, Write};
use windows::core::{w, Interface, Result, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, E_FAIL, E_POINTER, S_OK};
use windows::Win32::Storage::FileSystem::{GetFileAttributesW, INVALID_FILE_ATTRIBUTES};
use windows::Win32::System::Com::{CLSIDFromString, CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    RRF_RT_REG_SZ,
};
use windows::Win32::UI::Shell::{
    IShellIconOverlayIdentifier, IShellIconOverlayIdentifier_Impl, ISIOI_ICONFILE, ISIOI_ICONINDEX,
};
use windows_core::implement;

/// Where Windows lists the extensions.
const KEY: PCWSTR =
    w!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ShellIconOverlayIdentifiers");

/// Files with this in their names are marked by the extension for tests.
pub const TEST_MARK: &str = "marked";

/// One picture, and the extension that decides which files have it.
struct Overlay {
    identifier: IShellIconOverlayIdentifier,
    file: String,
    index: i32,
    /// Lower numbers are more important.
    priority: i32,
}

/// Runs until the main program closes the pipe.
pub fn run(is_test: bool) {
    // SAFETY: OLE stays ready until the process ends.
    let overlays = unsafe {
        crate::helper_process::exit_immediately_on_faults();
        if OleInitialize(None).is_err() {
            return;
        }
        let identifiers = if is_test { vec![TestIdentifier.into()] } else { identifiers() };
        let mut overlays: Vec<Overlay> =
            identifiers.into_iter().filter_map(|identifier| describe(identifier).ok()).collect();
        overlays.sort_by_key(|overlay| overlay.priority);
        overlays
    };
    let icons = overlays.iter().map(|overlay| (overlay.file.clone(), overlay.index)).collect();
    report(&Event::OverlayIcons { icons });
    if overlays.is_empty() {
        return;
    }
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if let Some(Request::FindOverlays { paths }) = Request::decode(&line) {
            let find = |path: String| {
                // SAFETY: the extensions were created on this thread.
                let found = unsafe { overlay_of(&overlays, &path) };
                (path, found)
            };
            report(&Event::Overlays { found: paths.into_iter().map(find).collect() });
        }
    }
}

fn report(event: &Event) {
    let mut output = std::io::stdout().lock();
    let _ = writeln!(output, "{}", event.encode());
    let _ = output.flush();
}

/// The first overlay that applies to a file.
unsafe fn overlay_of(overlays: &[Overlay], path: &str) -> Option<usize> {
    let path = HSTRING::from(path);
    let attributes = GetFileAttributesW(&path);
    if attributes == INVALID_FILE_ATTRIBUTES {
        return None;
    }
    overlays.iter().position(|overlay| {
        // The usual wrapper treats "no" as success, so call the method itself.
        let identifier = &overlay.identifier;
        let is_member = Interface::vtable(identifier).IsMemberOf;
        is_member(Interface::as_raw(identifier), PCWSTR(path.as_ptr()), attributes) == S_OK
    })
}

/// Asks an extension about its picture.
unsafe fn describe(identifier: IShellIconOverlayIdentifier) -> Result<Overlay> {
    let mut file = [0u16; 1024];
    let (mut index, mut flags) = (0, 0);
    identifier.GetOverlayInfo(&mut file, &mut index, &mut flags)?;
    if (flags & ISIOI_ICONFILE) == 0 {
        return Err(E_FAIL.into());
    }
    let length = file.iter().position(|unit| *unit == 0).unwrap_or(file.len());
    Ok(Overlay {
        file: String::from_utf16_lossy(&file[..length]),
        index: if (flags & ISIOI_ICONINDEX) != 0 { index } else { 0 },
        priority: identifier.GetPriority().unwrap_or(i32::MAX),
        identifier,
    })
}

/// Loads every extension listed in the registry.
unsafe fn identifiers() -> Vec<IShellIconOverlayIdentifier> {
    let mut key = HKEY::default();
    if RegOpenKeyExW(HKEY_LOCAL_MACHINE, KEY, None, KEY_READ, &mut key) != ERROR_SUCCESS {
        return Vec::new();
    }
    let mut found = Vec::new();
    for position in 0.. {
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        let name_text = PWSTR(name.as_mut_ptr());
        let result =
            RegEnumKeyExW(key, position, Some(name_text), &mut length, None, None, None, None);
        if result != ERROR_SUCCESS {
            break;
        }
        let mut class = [0u16; 64];
        let mut size = std::mem::size_of_val(&class) as u32;
        let target = Some(class.as_mut_ptr() as *mut _);
        let name = PCWSTR(name.as_ptr());
        let result = RegGetValueW(key, name, None, RRF_RT_REG_SZ, None, target, Some(&mut size));
        if result == ERROR_SUCCESS {
            found.extend(load(PCWSTR(class.as_ptr())));
        }
    }
    let _ = RegCloseKey(key);
    found
}

unsafe fn load(class: PCWSTR) -> Option<IShellIconOverlayIdentifier> {
    let class: GUID = CLSIDFromString(class).ok()?;
    CoCreateInstance(&class, None, CLSCTX_INPROC_SERVER).ok()
}

/// Stands in for an extension while Aptus tests itself.
#[implement(IShellIconOverlayIdentifier)]
struct TestIdentifier;

impl IShellIconOverlayIdentifier_Impl for TestIdentifier_Impl {
    fn IsMemberOf(&self, path: &PCWSTR, _attributes: u32) -> Result<()> {
        // SAFETY: the caller supplies text that ends with a zero.
        let path = unsafe { path.to_string() }.unwrap_or_default();
        if path.contains(TEST_MARK) {
            Ok(())
        } else {
            Err(E_FAIL.into())
        }
    }

    fn GetOverlayInfo(
        &self,
        file: PWSTR,
        capacity: i32,
        index: *mut i32,
        flags: *mut u32,
    ) -> Result<()> {
        if file.is_null() || index.is_null() || flags.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: the pointers were checked, and the capacity is the caller's.
        unsafe {
            crate::list::write_text("shell32.dll", file, capacity as usize);
            index.write(0);
            flags.write(ISIOI_ICONFILE | ISIOI_ICONINDEX);
        }
        Ok(())
    }

    fn GetPriority(&self) -> Result<i32> {
        Ok(0)
    }
}
