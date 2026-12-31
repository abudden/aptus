//! The clipboard, for text and files.
//!
//! Files use the same formats as Explorer, so they can be copied in one
//! program and pasted in the other.

use aptus_core::operation::Effect;
use windows::core::w;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, POINT};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock, GMEM_MOVEABLE,
};
use windows::Win32::System::Ole::{
    CF_HDROP, CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE,
};
use windows::Win32::UI::Shell::{DragQueryFileW, DROPFILES, HDROP};

use crate::win::wide;

/// An open clipboard, closed again when dropped.
struct Clipboard;

impl Clipboard {
    fn open(owner: HWND) -> Option<Clipboard> {
        // Another program may be using it for a moment.
        const ATTEMPTS: u32 = 5;
        for _ in 0..ATTEMPTS {
            // SAFETY: closed by `Drop`.
            if unsafe { OpenClipboard(Some(owner)) }.is_ok() {
                return Some(Clipboard);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        None
    }

    /// Adds data in one format.
    fn put(&self, format: u32, bytes: &[u8]) {
        // SAFETY: the memory is the right size, and belongs to the clipboard
        // once it has been handed over.
        unsafe {
            if let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) {
                let target = GlobalLock(memory) as *mut u8;
                if !target.is_null() {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
                    let _ = GlobalUnlock(memory);
                    let _ = SetClipboardData(format, Some(HANDLE(memory.0)));
                }
            }
        }
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: it was opened by `open`.
        let _ = unsafe { CloseClipboard() };
    }
}

fn bytes_of(text: &[u16]) -> Vec<u8> {
    text.iter().flat_map(|unit| unit.to_ne_bytes()).collect()
}

/// Says whether files were cut or copied.
fn effect_format() -> u32 {
    // SAFETY: the name is a static string.
    unsafe { RegisterClipboardFormatW(w!("Preferred DropEffect")) }
}

/// Empties the clipboard.
pub fn clear(owner: HWND) {
    if let Some(_clipboard) = Clipboard::open(owner) {
        // SAFETY: it is open.
        let _ = unsafe { EmptyClipboard() };
    }
}

/// Replaces the contents of the clipboard with some text.
pub fn copy_text(owner: HWND, text: &str) {
    if let Some(clipboard) = Clipboard::open(owner) {
        // SAFETY: it is open.
        let _ = unsafe { EmptyClipboard() };
        clipboard.put(CF_UNICODETEXT.0 as u32, &bytes_of(&wide(text)));
    }
}

/// Replaces the contents of the clipboard with files.
pub fn copy_files(owner: HWND, paths: &[String], effect: Effect) {
    // The format is a header, then the paths, then an extra zero.
    let header = DROPFILES {
        pFiles: std::mem::size_of::<DROPFILES>() as u32,
        pt: POINT::default(),
        fNC: false.into(),
        fWide: true.into(),
    };
    // SAFETY: the structure is plain data, with no gaps between its fields.
    let header = unsafe {
        std::slice::from_raw_parts(
            std::ptr::addr_of!(header) as *const u8,
            std::mem::size_of::<DROPFILES>(),
        )
    };
    let mut names: Vec<u16> = paths.iter().flat_map(|path| wide(path)).collect();
    names.push(0);
    let data = [header, &bytes_of(&names)].concat();
    let effect = match effect {
        Effect::Copy => DROPEFFECT_COPY.0 | DROPEFFECT_LINK.0,
        Effect::Move => DROPEFFECT_MOVE.0,
    };
    if let Some(clipboard) = Clipboard::open(owner) {
        // SAFETY: it is open.
        let _ = unsafe { EmptyClipboard() };
        clipboard.put(CF_HDROP.0 as u32, &data);
        clipboard.put(effect_format(), &effect.to_ne_bytes());
    }
}

/// The locations of items on a phone, one on each line.  Having no paths, they
/// can only be pasted in Aptus.
fn phone_format() -> u32 {
    // SAFETY: the name is a static string.
    unsafe { RegisterClipboardFormatW(w!("Aptus Explorer phone items")) }
}

/// Replaces the contents of the clipboard with items on a phone.
pub fn copy_phone_items(owner: HWND, places: &[String]) {
    if let Some(clipboard) = Clipboard::open(owner) {
        // SAFETY: it is open.
        let _ = unsafe { EmptyClipboard() };
        clipboard.put(phone_format(), &bytes_of(&wide(&places.join("\n"))));
    }
}

/// Whether there are files that could be pasted.
pub fn has_files() -> bool {
    let has = |format: u32| {
        // SAFETY: the call has no memory safety requirements.
        unsafe { IsClipboardFormatAvailable(format) }.is_ok()
    };
    has(CF_HDROP.0 as u32) || has(phone_format())
}

/// The items on a phone that are on the clipboard, which must be open.
unsafe fn phone_items() -> Option<Vec<String>> {
    let memory = HGLOBAL(GetClipboardData(phone_format()).ok()?.0);
    let start = GlobalLock(memory) as *const u16;
    if start.is_null() {
        return None;
    }
    let units = std::slice::from_raw_parts(start, GlobalSize(memory) / 2);
    let length = units.iter().position(|unit| *unit == 0).unwrap_or(units.len());
    let text = String::from_utf16_lossy(&units[..length]);
    let _ = GlobalUnlock(memory);
    let items: Vec<String> = text.lines().map(str::to_string).collect();
    (!items.is_empty()).then_some(items)
}

/// The files on the clipboard, and whether they were copied or cut.
pub fn files(owner: HWND) -> Option<(Vec<String>, Effect)> {
    let _clipboard = Clipboard::open(owner)?;
    // SAFETY: the clipboard stays open while its data is read.
    unsafe {
        if let Some(items) = phone_items() {
            return Some((items, Effect::Copy));
        }
        let data = GetClipboardData(CF_HDROP.0 as u32).ok()?;
        let paths = paths_in(HDROP(data.0));
        let mut effect = Effect::Copy;
        if let Ok(data) = GetClipboardData(effect_format()) {
            let memory = HGLOBAL(data.0);
            let value = GlobalLock(memory) as *const u32;
            if (!value.is_null()) && (GlobalSize(memory) >= 4) {
                if (value.read_unaligned() & DROPEFFECT_MOVE.0) != 0 {
                    effect = Effect::Move;
                }
                let _ = GlobalUnlock(memory);
            }
        }
        (!paths.is_empty()).then_some((paths, effect))
    }
}

/// Reads a list of files in the format used by the clipboard and dragging.
///
/// # Safety
/// `list` must be valid.
pub unsafe fn paths_in(list: HDROP) -> Vec<String> {
    const ALL: u32 = u32::MAX;
    let count = DragQueryFileW(list, ALL, None);
    (0..count)
        .map(|index| {
            let length = DragQueryFileW(list, index, None) as usize;
            let mut name = vec![0u16; length + 1];
            let copied = DragQueryFileW(list, index, Some(&mut name)) as usize;
            String::from_utf16_lossy(&name[..copied])
        })
        .collect()
}
