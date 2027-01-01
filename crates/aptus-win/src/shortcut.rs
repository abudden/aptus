//! Creating and reading shortcuts (`.lnk` files).

use aptus_core::i18n::Text;
use aptus_core::location::Location;
use aptus_core::operation::numbered_name;
use std::path::{Path, PathBuf};
use windows::core::{Interface, Result, GUID};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, STGM_READ,
};
use windows::Win32::UI::Shell::{
    FOLDERID_CommonPrograms, FOLDERID_Desktop, FOLDERID_Programs, FOLDERID_PublicDesktop,
    FOLDERID_QuickLaunch, IShellLinkW, SHGetKnownFolderPath, ShellLink, KF_FLAG_DEFAULT,
};

use crate::app::{App, WM_FINISHED};
use crate::operations::Finished;
use crate::win::{pointer, wide, Mailbox};

const EXTENSION: &str = ".lnk";
const ATTEMPTS: u32 = 10_000;

/// Finds a name for a shortcut that is not in use.
fn free_path(folder: &Path, name: &str) -> std::path::PathBuf {
    let path = |number| folder.join(numbered_name(&format!("{name}{EXTENSION}"), number, false));
    (1..ATTEMPTS).map(path).find(|path| !path.exists()).unwrap_or_else(|| path(ATTEMPTS))
}

unsafe fn create(target: &str, path: &Path) -> Result<()> {
    let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
    let text = wide(target);
    link.SetPath(pointer(&text))?;
    if let Some(folder) = Path::new(target).parent() {
        let folder = wide(&folder.to_string_lossy());
        link.SetWorkingDirectory(pointer(&folder))?;
    }
    let path = wide(&path.to_string_lossy());
    link.cast::<IPersistFile>()?.Save(pointer(&path), true)
}

/// Where shortcuts lead whose names contain some text, given in lower case.
///
/// This looks in the Start menu, on the desktop, and among the programs pinned
/// to the taskbar.  It must not run on the main thread.
pub fn targets(part: &str) -> Vec<String> {
    // SAFETY: COM is started on this thread and stopped after use, if it was
    // not in use already.
    unsafe {
        let has_started = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let mut files = Vec::new();
        for (id, inside) in [
            (&FOLDERID_Programs, ""),
            (&FOLDERID_CommonPrograms, ""),
            (&FOLDERID_Desktop, ""),
            (&FOLDERID_PublicDesktop, ""),
            (&FOLDERID_QuickLaunch, r"User Pinned\TaskBar"),
        ] {
            if let Some(folder) = known_folder(id) {
                // The Start menu has folders for some programs.
                find_links(&folder.join(inside), part, DEEPEST, &mut files);
            }
        }
        let targets = files.iter().filter_map(|file| target_of(file).ok()).collect();
        if has_started {
            CoUninitialize();
        }
        targets
    }
}

/// How many levels of folders to look in for shortcuts.
const DEEPEST: u32 = 2;

unsafe fn known_folder(id: &GUID) -> Option<PathBuf> {
    let text = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
    let path = text.to_string().ok().map(PathBuf::from);
    CoTaskMemFree(Some(text.0 as *const _));
    path
}

fn find_links(folder: &Path, part: &str, deepest: u32, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if is_folder && (deepest > 0) {
            find_links(&entry.path(), part, deepest - 1, files);
        } else if (!is_folder) && name.ends_with(EXTENSION) && name.contains(part) {
            files.push(entry.path());
        }
    }
}

/// Reads where a shortcut leads, without checking that it is still there.
unsafe fn target_of(file: &Path) -> Result<String> {
    let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
    let file = wide(&file.to_string_lossy());
    link.cast::<IPersistFile>()?.Load(pointer(&file), STGM_READ)?;
    let mut buffer = [0u16; 1024];
    link.GetPath(&mut buffer, std::ptr::null_mut(), 0)?;
    let end = buffer.iter().position(|unit| *unit == 0).unwrap_or(0);
    Ok(String::from_utf16_lossy(&buffer[..end]))
}

impl App {
    /// Creates a shortcut beside each selected item.
    pub fn create_shortcuts(&self) {
        for (location, _) in self.selection() {
            let (Some(target), Some(folder)) = (location.as_path(), location.parent()) else {
                continue;
            };
            let Some(folder) = folder.as_path().map(str::to_string) else {
                continue;
            };
            let name = location.name().unwrap_or_default();
            let name = self.translations.format(Text::ShortcutTo, &[("name", name)]);
            let (target, mailbox) = (target.to_string(), Mailbox::new(self.window.get()));
            std::thread::spawn(move || {
                let path = free_path(Path::new(&folder), &name);
                // SAFETY: COM is started on this thread and stopped after use.
                let result = unsafe {
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                    let result = create(&target, &path);
                    CoUninitialize();
                    result
                };
                let result = result
                    .map(|()| path.to_string_lossy().into_owned())
                    .map_err(|error| std::io::Error::other(error.message()));
                mailbox.post(WM_FINISHED, Finished::Created { result, rename: false });
            });
        }
    }

    /// Starts Windows' own window for creating a shortcut to anything.
    pub fn new_shortcut(&self) {
        let here: Location = self.session.borrow().tab().pane().location.clone();
        let Some(folder) = here.as_path().map(str::to_string) else {
            return;
        };
        let name = self.translations.get(Text::ShortcutName).to_string();
        let mailbox = Mailbox::new(self.window.get());
        std::thread::spawn(move || {
            // Windows fills in an empty file, or deletes it if cancelled.
            let path = free_path(Path::new(&folder), &name);
            let result = std::fs::File::create_new(&path).and_then(|_| {
                use std::os::windows::process::CommandExt;
                std::process::Command::new("rundll32.exe")
                    .raw_arg(format!("appwiz.cpl,NewLinkHere {}", path.display()))
                    .spawn()
                    .map(drop)
                    .inspect_err(|_| drop(std::fs::remove_file(&path)))
            });
            if let Err(error) = result {
                mailbox.post(WM_FINISHED, Finished::Created { result: Err(error), rename: false });
            }
        });
    }
}
