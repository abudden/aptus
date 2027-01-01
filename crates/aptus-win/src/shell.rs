//! What the Windows shell knows: icons, file types, drives and dates.

use aptus_core::file_list::Entry;
use aptus_core::location::Location;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::core::{Interface, Result, PCWSTR};
use windows::Win32::Foundation::{FILETIME, HWND, NO_ERROR, SYSTEMTIME};
use windows::Win32::Globalization::{
    GetDateFormatEx, GetTimeFormatEx, DATE_SHORTDATE, TIME_NOSECONDS,
};
use windows::Win32::NetworkManagement::WNet::WNetGetConnectionW;
use windows::Win32::Storage::FileSystem::{
    FileTimeToLocalFileTime, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_FLAGS_AND_ATTRIBUTES,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Time::FileTimeToSystemTime;
use windows::Win32::UI::Controls::{IImageList, HIMAGELIST};
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
    FOLDERID_Videos, SHCNRF_ShellLevel, SHChangeNotifyEntry, SHChangeNotifyRegister,
    SHGetFileInfoW, SHGetImageList, SHGetKnownFolderPath, SHParseDisplayName, SHQueryRecycleBinW,
    KF_FLAG_DONT_VERIFY, SHCNE_ASSOCCHANGED, SHFILEINFOW, SHGFI_PIDL, SHGFI_SMALLICON,
    SHGFI_SYSICONINDEX, SHGFI_TYPENAME, SHGFI_USEFILEATTRIBUTES, SHIL_EXTRALARGE, SHQUERYRBINFO,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};

use crate::win::{pointer, wide};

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
/// general one here.  See [`has_own_icon`] for those.
#[derive(Default)]
pub struct TypeCache {
    known: RefCell<HashMap<(bool, String), TypeInfo>>,
    /// How many times everything has been forgotten, for the self-test.
    pub times_forgotten: Cell<u32>,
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

    /// Forgets everything, so that changes in Windows are noticed.
    pub fn forget(&self) {
        self.known.borrow_mut().clear();
        self.times_forgotten.set(self.times_forgotten.get() + 1);
    }

    /// The width and height of the icons.
    pub fn icon_size() -> i32 {
        // SAFETY: the call has no memory safety requirements.
        unsafe { GetSystemMetrics(SM_CXSMICON) }
    }

    /// The icon and description used for folders.
    pub fn folder(&self) -> TypeInfo {
        self.get(&Entry { is_folder: true, ..Entry::default() })
    }

    /// The icon list shared by all programs, which must not be destroyed.
    pub fn image_list() -> HIMAGELIST {
        look_up(true, "").1
    }

    /// The same icons at a larger size, in the same positions.
    pub fn large_image_list() -> HIMAGELIST {
        // SAFETY: the list belongs to Windows and lasts as long as Aptus.  Its
        // interface pointer and its handle are documented to be the same.
        unsafe {
            let list: Result<IImageList> = SHGetImageList(SHIL_EXTRALARGE as i32);
            list.map_or(HIMAGELIST::default(), |list| HIMAGELIST(list.into_raw() as isize))
        }
    }
}

fn look_up(is_folder: bool, extension: &str) -> (TypeInfo, HIMAGELIST) {
    let name = wide(&if is_folder { "folder".to_string() } else { format!("file.{extension}") });
    let attributes = if is_folder { FILE_ATTRIBUTE_DIRECTORY } else { FILE_ATTRIBUTE_NORMAL };
    let mut info = SHFILEINFOW::default();
    // SAFETY: `name` and `info` are live, and the size matches the structure.
    let list = unsafe {
        SHGetFileInfoW(
            pointer(&name),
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

/// Whether files of this type carry their own icon, or point at one.
pub fn has_own_icon(entry: &Entry) -> bool {
    matches!(entry.extension().as_str(), "exe" | "lnk" | "ico" | "url" | "scr" | "cur")
}

/// Reads the icon of one particular file.  This opens the file, and perhaps
/// another that it points to, so it must run on a background thread.
pub fn own_icon(path: &str) -> Option<i32> {
    let behind = crate::pictures::behind_alias(path);
    let name = wide(behind.as_deref().unwrap_or(path));
    let mut info = SHFILEINFOW::default();
    // SAFETY: `name` and `info` are live, and the size matches the structure.
    let result = unsafe {
        SHGetFileInfoW(
            pointer(&name),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX | SHGFI_SMALLICON,
        )
    };
    (result != 0).then_some(info.iIcon)
}

/// The icon of a program from the Windows Store, given the name that Windows
/// uses for it instead of a path.  Like `own_icon`, this may be slow.
pub fn store_icon(id: &str) -> Option<i32> {
    let name = wide(&format!(r"shell:AppsFolder\{id}"));
    let mut info = SHFILEINFOW::default();
    // SAFETY: the texts and structures are live, and the identifier list from
    // Windows is freed once.
    unsafe {
        let mut list = std::ptr::null_mut();
        SHParseDisplayName(pointer(&name), None, &mut list, 0, None).ok()?;
        let result = SHGetFileInfoW(
            PCWSTR(list as *const u16),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_SYSICONINDEX | SHGFI_SMALLICON,
        );
        CoTaskMemFree(Some(list as *const _));
        (result != 0).then_some(info.iIcon)
    }
}

/// The kinds of drive that Windows distinguishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveKind {
    Local,
    Removable,
    Network,
    Optical,
    Phone,
}

/// A drive, as listed in This PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    pub location: Location,
    pub letter: char,
    pub kind: DriveKind,
    /// The volume's own name, or a description of a network share.
    pub label: Option<String>,
}

/// Lists the drives.  Reading the name of a volume may wait for the hardware,
/// so this must run on a background thread.  It never contacts a server.
pub fn drives() -> Vec<Drive> {
    // The documented results of `GetDriveTypeW`.
    const REMOVABLE: u32 = 2;
    const REMOTE: u32 = 4;
    const CDROM: u32 = 5;
    // SAFETY: the call has no memory safety requirements.
    let present = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(bit, _)| ((present >> bit) & 1) != 0)
        .map(|(_, letter)| {
            let path = format!("{letter}:\\");
            let text = wide(&path);
            // SAFETY: the text is live and ends with a zero.
            let kind = match unsafe { GetDriveTypeW(pointer(&text)) } {
                REMOVABLE => DriveKind::Removable,
                REMOTE => DriveKind::Network,
                CDROM => DriveKind::Optical,
                _ => DriveKind::Local,
            };
            let label =
                if kind == DriveKind::Network { share_name(letter) } else { volume_name(&path) };
            Drive { location: Location::Path(path), letter, kind, label }
        })
        .collect()
}

/// The user's own folders, wherever they have been moved to.
pub fn known_places() -> Vec<Location> {
    [
        FOLDERID_Desktop,
        FOLDERID_Documents,
        FOLDERID_Downloads,
        FOLDERID_Music,
        FOLDERID_Pictures,
        FOLDERID_Videos,
    ]
    .iter()
    .filter_map(|id| {
        // SAFETY: Windows allocates the text, which is freed after copying.
        unsafe {
            let text = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
            let path = text.to_string().ok();
            CoTaskMemFree(Some(text.0 as *const _));
            path.map(Location::Path)
        }
    })
    .collect()
}

/// Whether deleted files can be kept in the Recycle Bin.  Windows has one only
/// on disks that are permanently attached.
pub fn has_recycle_bin(location: &Location) -> bool {
    const FIXED: u32 = 3;
    location.drive_letter().is_some_and(|letter| {
        let top = wide(&format!("{letter}:\\"));
        // SAFETY: the text is live and ends with a zero.
        unsafe { GetDriveTypeW(pointer(&top)) == FIXED }
    })
}

/// How many items are in the Recycle Bin of the drive holding a folder.
pub fn recycle_bin_count(folder: &Location) -> Option<i64> {
    let top = wide(&format!("{}:\\", folder.drive_letter()?));
    let mut information =
        SHQUERYRBINFO { cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: the text and structure are live, and the size is set.
    unsafe { SHQueryRecycleBinW(pointer(&top), &mut information) }.ok()?;
    Some(information.i64NumItems)
}

/// Asks Windows to send a message whenever a type of file is given to another
/// program.
pub fn watch_associations(window: HWND, message: u32) {
    // No identifier means the desktop, which contains everything.
    let everything = SHChangeNotifyEntry { pidl: std::ptr::null_mut(), fRecursive: true.into() };
    let events = SHCNE_ASSOCCHANGED.0 as i32;
    // SAFETY: the entry is live during the call.  Windows stops by itself when
    // the window is destroyed.
    let result = unsafe {
        SHChangeNotifyRegister(window, SHCNRF_ShellLevel, events, message, 1, &everything)
    };
    if result == 0 {
        crate::log::write("Changes to the programs that open files will not be noticed");
    }
}

fn volume_name(path: &str) -> Option<String> {
    let mut name = [0u16; 261];
    let path = wide(path);
    // SAFETY: the buffers are live and the slice carries its own length.
    unsafe { GetVolumeInformationW(pointer(&path), Some(&mut name), None, None, None, None) }
        .ok()?;
    Some(text_of(&name)).filter(|name| !name.is_empty())
}

/// Describes a mapped drive as `share (\\\\server)`.
fn share_name(letter: char) -> Option<String> {
    let device = wide(&format!("{letter}:"));
    let mut name = [0u16; 1024];
    let mut length = name.len() as u32;
    // SAFETY: the buffers are live and `length` is the size of `name`.
    let result = unsafe {
        WNetGetConnectionW(
            pointer(&device),
            Some(windows::core::PWSTR(name.as_mut_ptr())),
            &mut length,
        )
    };
    if result != NO_ERROR {
        return None;
    }
    let text = text_of(&name);
    let (server, share) = text.strip_prefix(r"\\")?.split_once('\\')?;
    Some(format!(r"{share} (\\{server})"))
}

/// The text in a buffer, up to its terminating zero.
pub fn text_of(buffer: &[u16]) -> String {
    let length = buffer.iter().position(|unit| *unit == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..length])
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
