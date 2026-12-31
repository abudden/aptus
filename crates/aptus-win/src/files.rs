//! Reading folders, icons and dates.

use aptus_core::file_list::Entry;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::Globalization::{
    GetDateFormatEx, GetTimeFormatEx, DATE_SHORTDATE, TIME_NOSECONDS,
};
use windows::Win32::Storage::FileSystem::{
    FileTimeToLocalFileTime, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL,
};
use windows::Win32::System::Time::FileTimeToSystemTime;
use windows::Win32::UI::Controls::HIMAGELIST;
use windows::Win32::UI::Shell::{
    SHGetFileInfoW, SHFILEINFOW, SHGFI_SMALLICON, SHGFI_SYSICONINDEX, SHGFI_TYPENAME,
    SHGFI_USEFILEATTRIBUTES,
};

/// Lists a folder.  May block for a long time on a network drive, so it must
/// only be called from a background thread.
pub fn read_folder(path: &Path) -> io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for item in std::fs::read_dir(path)? {
        let item = item?;
        // On Windows this comes with the listing, so it costs no extra access.
        let details = item.metadata()?;
        entries.push(Entry {
            name: item.file_name().to_string_lossy().into_owned(),
            is_folder: details.is_dir(),
            size: if details.is_dir() { 0 } else { details.len() },
            modified: details.modified().ok(),
            hidden: false,
        });
    }
    Ok(entries)
}

/// How Windows presents one type of file.
#[derive(Clone)]
pub struct TypeInfo {
    /// Position in the shared Windows icon list.
    pub icon: i32,
    /// Description such as "Text Document".
    pub description: String,
}

/// Remembers the icon and description for each extension.
///
/// Only the extension is looked up, never the file itself.  That keeps it fast
/// on network drives, but files with their own icons (`.exe`, `.lnk`) get a
/// general one.  Individual icons are a job for M1.
#[derive(Default)]
pub struct TypeCache {
    known: RefCell<HashMap<(bool, String), TypeInfo>>,
}

impl TypeCache {
    pub fn get(&self, entry: &Entry) -> TypeInfo {
        let key = (entry.is_folder, entry.extension());
        if let Some(info) = self.known.borrow().get(&key) {
            return info.clone();
        }
        let info = look_up(entry.is_folder, &key.1).0;
        self.known.borrow_mut().insert(key, info.clone());
        info
    }

    /// The icon list shared by all programs, which must not be destroyed.
    pub fn image_list() -> HIMAGELIST {
        look_up(true, "").1
    }
}

fn look_up(is_folder: bool, extension: &str) -> (TypeInfo, HIMAGELIST) {
    let name = crate::win::wide(&if is_folder {
        "folder".to_string()
    } else {
        format!("file.{extension}")
    });
    let attributes = if is_folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    let mut info = SHFILEINFOW::default();
    // SAFETY: `name` and `info` are live, and the size matches the structure.
    let list = unsafe {
        SHGetFileInfoW(
            crate::win::pointer(&name),
            attributes,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_SMALLICON | SHGFI_TYPENAME | SHGFI_USEFILEATTRIBUTES,
        )
    };
    // The description is packed in the structure, so copy it before use.
    let type_name = info.szTypeName;
    let length = type_name.iter().position(|unit| *unit == 0).unwrap_or(type_name.len());
    let description = String::from_utf16_lossy(&type_name[..length]);
    (TypeInfo { icon: info.iIcon, description }, HIMAGELIST(list as isize))
}

/// Formats a date in the user's own short format and time zone.
pub fn format_date(time: SystemTime) -> String {
    // Windows counts in units of 100 ns from 1601; Rust from 1970.
    const SECONDS_FROM_1601_TO_1970: u64 = 11_644_473_600;
    let Ok(since_1970) = time.duration_since(UNIX_EPOCH) else {
        return String::new();
    };
    let ticks = ((since_1970.as_secs() + SECONDS_FROM_1601_TO_1970) * 10_000_000)
        + u64::from(since_1970.subsec_nanos() / 100);
    let utc = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut local = FILETIME::default();
    let mut parts = SYSTEMTIME::default();
    let mut date = [0u16; 64];
    let mut clock = [0u16; 64];
    // SAFETY: all buffers are live, and the slices carry their own lengths.
    let (date_length, clock_length) = unsafe {
        if FileTimeToLocalFileTime(&utc, &mut local).is_err()
            || FileTimeToSystemTime(&local, &mut parts).is_err()
        {
            return String::new();
        }
        (
            GetDateFormatEx(
                PCWSTR::null(),
                DATE_SHORTDATE,
                Some(&parts),
                PCWSTR::null(),
                Some(&mut date),
                PCWSTR::null(),
            ),
            GetTimeFormatEx(
                PCWSTR::null(),
                TIME_NOSECONDS,
                Some(&parts),
                PCWSTR::null(),
                Some(&mut clock),
            ),
        )
    };
    // The lengths include the terminating zero.
    let text = |buffer: &[u16], length: i32| {
        String::from_utf16_lossy(&buffer[..(length.max(1) as usize - 1)])
    };
    format!("{} {}", text(&date, date_length), text(&clock, clock_length))
}
