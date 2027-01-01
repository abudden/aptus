//! Creating shortcuts (`.lnk` files).

use aptus_core::i18n::Text;
use aptus_core::location::Location;
use aptus_core::operation::numbered_name;
use std::path::Path;
use windows::core::{Interface, Result};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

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
