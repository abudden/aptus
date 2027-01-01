//! The process that looks at phones, and the search for items on them.
//!
//! Windows shows a phone as a virtual folder inside This PC.  Each item in it
//! is found by name, one folder at a time, starting from the phone itself.

use aptus_core::file_list::Entry;
use aptus_core::helper_protocol::{Event, Request};
use aptus_core::location::Location;
use aptus_core::phone;
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::rc::Rc;
use std::time::{Duration, SystemTime};
use windows::core::{w, Interface, Result, GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NOT_READY, FILETIME, PROPERTYKEY};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER, SFGAO_HIDDEN};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    BHID_SFObject, ILCombine, ILFree, IShellFolder, IShellItem, IShellItem2,
    SHCreateItemFromIDList, SHCreateItemFromParsingName, SHGetIDListFromObject, SHCONTF_FOLDERS,
    SHCONTF_INCLUDEHIDDEN, SHCONTF_NONFOLDERS, SIGDN, SIGDN_DESKTOPABSOLUTEPARSING,
    SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEEDITING,
};

use crate::win::{pointer, wide};

/// The folders inside the one named here appear to be phones.  This is how the
/// self-test works without one.
pub const TEST_VARIABLE: &str = "APTUS_TEST_PHONES";

const THIS_PC: PCWSTR = w!("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}");

const STORAGE: GUID = GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac);
const SIZE: PROPERTYKEY = PROPERTYKEY { fmtid: STORAGE, pid: 12 };
const MODIFIED: PROPERTYKEY = PROPERTYKEY { fmtid: STORAGE, pid: 14 };
/// The name with its extension, whatever Explorer is set to show.
const FILE_NAME: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x41cf5ae0_f75a_4806_bd87_59c7d9248eb9), pid: 100 };

/// Something found on a phone, with its name.
type Found = (String, IShellItem2);

/// Runs until the main program closes the pipe.
pub fn run() {
    // SAFETY: OLE stays ready until the process ends.
    unsafe {
        crate::helper_process::exit_immediately_on_faults();
        if OleInitialize(None).is_err() {
            return;
        }
    }
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        // SAFETY: OLE is ready on this thread.
        let answer = match Request::decode(&line) {
            Some(Request::FindPhones) => {
                let phones = unsafe { phones() }.unwrap_or_default();
                Event::Phones { names: phones.into_iter().map(|(name, _)| name).collect() }
            }
            Some(Request::ReadPhone { place }) => {
                match unsafe { read(&Location::from_text(&place)) } {
                    Ok(entries) => Event::PhoneFolder { entries },
                    Err(error) => {
                        Event::PhoneFailed { is_missing: error.code() == missing().code() }
                    }
                }
            }
            _ => continue,
        };
        let mut output = std::io::stdout().lock();
        let _ = writeln!(output, "{}", answer.encode());
        let _ = output.flush();
    }
}

fn missing() -> windows::core::Error {
    ERROR_FILE_NOT_FOUND.to_hresult().into()
}

unsafe fn read(folder: &Location) -> Result<Vec<Entry>> {
    let entry = |(name, item): Found| {
        let attributes = item.GetAttributes(SFGAO_FOLDER | SFGAO_HIDDEN).unwrap_or_default();
        let is_folder = attributes.contains(SFGAO_FOLDER);
        Entry {
            name,
            is_folder,
            size: if is_folder { 0 } else { item.GetUInt64(&SIZE).unwrap_or(0) },
            modified: item.GetFileTime(&MODIFIED).ok().and_then(time),
            hidden: attributes.contains(SFGAO_HIDDEN),
        }
    };
    let found = Finder::default().children(folder)?;
    Ok(found.iter().cloned().map(entry).collect())
}

/// Converts from Windows' count of 100 ns intervals since 1601.
fn time(time: FILETIME) -> Option<SystemTime> {
    const SECONDS_TO_1970: u64 = 11_644_473_600;
    let count = ((time.dwHighDateTime as u64) << 32) | (time.dwLowDateTime as u64);
    let since_1601 = Duration::from_nanos_u128((count as u128) * 100);
    let since_1970 = since_1601.checked_sub(Duration::from_secs(SECONDS_TO_1970))?;
    SystemTime::UNIX_EPOCH.checked_add(since_1970)
}

unsafe fn text(text: PWSTR) -> Option<String> {
    let result = text.to_string().ok();
    CoTaskMemFree(Some(text.0 as *const _));
    result
}

unsafe fn display_name(item: &IShellItem2, kind: SIGDN) -> Option<String> {
    item.GetDisplayName(kind).ok().and_then(|name| text(name))
}

/// The phones that are connected.
unsafe fn phones() -> Result<Vec<Found>> {
    let test_folder = std::env::var(TEST_VARIABLE).ok();
    let place = match &test_folder {
        Some(folder) => SHCreateItemFromParsingName(pointer(&wide(folder)), None),
        None => SHCreateItemFromParsingName(THIS_PC, None),
    }?;
    let is_phone = |(_, item): &Found| {
        let attributes = item.GetAttributes(SFGAO_FOLDER | SFGAO_FILESYSTEM).unwrap_or_default();
        // The identifiers of devices look like this, unlike those of other
        // virtual folders, such as media servers.
        let is_device = display_name(item, SIGDN_DESKTOPABSOLUTEPARSING)
            .is_some_and(|name| name.contains(r"\\?\"))
            && (!attributes.contains(SFGAO_FILESYSTEM));
        attributes.contains(SFGAO_FOLDER) && (is_device || test_folder.is_some())
    };
    let (names, items): (Vec<String>, Vec<IShellItem2>) =
        items_in(&place)?.into_iter().filter(is_phone).unzip();
    Ok(phone::number_names(&names).into_iter().zip(items).collect())
}

/// Creates an item from its identifier within a folder.  There is one call for
/// this, but Wine lacks it.
unsafe fn item_inside(place: &IShellItem, id: *const ITEMIDLIST) -> Result<IShellItem2> {
    let folder = SHGetIDListFromObject(place)?;
    let whole = ILCombine(Some(folder), Some(id));
    let item = SHCreateItemFromIDList(whole);
    ILFree(Some(whole));
    ILFree(Some(folder));
    item
}

/// Everything directly inside a folder.
unsafe fn items_in(place: &IShellItem) -> Result<Vec<Found>> {
    let folder: IShellFolder = place.BindToHandler(None, &BHID_SFObject)?;
    let wanted = SHCONTF_FOLDERS.0 | SHCONTF_NONFOLDERS.0 | SHCONTF_INCLUDEHIDDEN.0;
    let mut list = None;
    folder.EnumObjects(Default::default(), wanted as u32, &mut list).ok()?;
    let mut found = Vec::new();
    // There is no list if the folder is empty.
    let Some(list) = list else {
        return Ok(found);
    };
    loop {
        let mut ids = [std::ptr::null_mut()];
        let result = list.Next(&mut ids, None);
        if result.is_err() {
            // The phone was probably disconnected.  Part of a folder must not
            // be mistaken for all of it.
            return result.ok().map(|()| found);
        }
        if ids[0].is_null() {
            return Ok(found);
        }
        let item = item_inside(place, ids[0]);
        ILFree(Some(ids[0]));
        let item = item?;
        let name = item
            .GetString(&FILE_NAME)
            .ok()
            .and_then(|name| text(name))
            .filter(|name| !name.is_empty())
            .or_else(|| display_name(&item, SIGDN_PARENTRELATIVEEDITING))
            .or_else(|| display_name(&item, SIGDN_NORMALDISPLAY));
        if let Some(name) = name.filter(|name| !name.is_empty()) {
            found.push((phone::clean_name(&name), item));
        }
    }
}

/// Finds items on phones by name.  Folders are remembered, so that finding
/// many files in one folder reads it only once.
#[derive(Default)]
pub struct Finder {
    folders: HashMap<Location, Rc<Vec<Found>>>,
}

impl Finder {
    unsafe fn children(&mut self, folder: &Location) -> Result<Rc<Vec<Found>>> {
        if let Some(known) = self.folders.get(folder) {
            return Ok(known.clone());
        }
        let found = Rc::new(match folder {
            Location::ThisPc => phones()?,
            _ => items_in(&self.find(folder)?)?,
        });
        self.folders.insert(folder.clone(), found.clone());
        Ok(found)
    }

    /// Finds one item.
    ///
    /// # Safety
    /// COM must be ready on this thread.
    pub unsafe fn find(&mut self, place: &Location) -> Result<IShellItem> {
        let (Some(parent), Some(name)) = (place.parent(), place.name()) else {
            return Err(missing());
        };
        let inside = self.children(&parent)?;
        let position = phone::find_name(inside.iter().map(|(name, _)| name.as_str()), name);
        match position {
            Some(position) => inside[position].1.cast(),
            // Without its phone, or while the phone is locked and shows none
            // of its storage, a folder is out of reach rather than gone.
            None if parent.ancestors().len() < 2 => Err(ERROR_NOT_READY.to_hresult().into()),
            None => Err(missing()),
        }
    }

    /// The path of an item, which only the self-test's have.
    ///
    /// # Safety
    /// COM must be ready on this thread.
    pub unsafe fn path_of(&mut self, place: &Location) -> Result<String> {
        self.find(place)?.GetDisplayName(SIGDN_FILESYSPATH).map(|name| text(name))?.ok_or(missing())
    }
}
