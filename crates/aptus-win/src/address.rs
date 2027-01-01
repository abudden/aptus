//! Using the address box: going to a path, running a command, and completing
//! names with the Tab key.
//!
//! Nothing here waits for a disk.  Whether some text is an existing path is
//! found out in the background, so the answer arrives as a reply.

use aptus_core::address::{self, Completion};
use aptus_core::file_list::Entry;
use aptus_core::i18n::Text;
use aptus_core::location::Location;
use aptus_core::system::System;
use aptus_core::{phone, windows_path};
use std::path::{Path, PathBuf};
use windows::core::w;
use windows::Win32::Storage::FileSystem::{SearchPathW, FILE_FLAGS_AND_ATTRIBUTES};
use windows::Win32::UI::Controls::{EM_SCROLLCARET, EM_SETSEL};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHGFI_EXETYPE};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer, WM_SETTEXT};

use crate::app::{App, ADDRESS_TIMER};
use crate::external::Launch;
use crate::io::Job;
use crate::win::{self, pointer, send, wide};

/// How long to look for a path before going there anyway.  The tab then shows
/// that the drive is not responding.
const PATIENCE_MS: u32 = 400;

/// What some typed text turned out to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Folder(Location),
    /// A file to open in its own program.
    Document(Location),
    /// A command, with the path of its program if that has windows of its own
    /// and so does not need a console.
    Command {
        windowed: Option<String>,
    },
    /// A full path at which there is nothing.
    Missing(Location),
}

/// Text that is being looked up.
#[derive(Clone, Debug)]
pub struct Pending {
    typed: String,
    /// Where it leads, if it is a full path.
    place: Option<Location>,
}

/// Converts typed text to a location, relative to a folder.  This resolves
/// `..` without touching the disk.
fn resolve(typed: &str, folder: &Location) -> Option<Location> {
    let plain = typed.trim().trim_matches('"').replace('/', "\\");
    if phone::is_on_phone(&plain) {
        return Some(Location::from_text(&plain));
    }
    if !address::is_absolute(typed) {
        match folder {
            // There is nothing for the name to be relative to.
            Location::ThisPc => return None,
            Location::Phone(_) => return Some(folder.child(plain.trim_end_matches('\\'))),
            Location::Path(_) => {}
        }
    }
    let typed = PathBuf::from(windows_path::normalise(typed)?);
    let path = match folder.as_path() {
        Some(folder) => Path::new(folder).join(typed),
        None => typed,
    };
    let path = std::path::absolute(&path).unwrap_or(path);
    windows_path::normalise(&path.to_string_lossy()).map(Location::Path)
}

/// Decides what some text means.  This looks at the disk, so it must run on a
/// background thread.
pub fn look(typed: &str, folder: &Location) -> Found {
    let has_program_extension = |path: &Path| {
        let extension = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        matches!(extension.as_str(), "exe" | "com" | "bat" | "cmd")
    };
    let command = address::forced_command(typed);
    let place = resolve(typed, folder).filter(|_| command.is_none());
    if let Some(place) = place.as_ref().filter(|place| place.is_on_phone()) {
        let is_folder = crate::io::read_folder(place).is_ok();
        let is_full = phone::is_on_phone(typed.trim().trim_matches('"'));
        if is_folder || is_full {
            return if is_folder {
                Found::Folder(place.clone())
            } else {
                Found::Missing(place.clone())
            };
        }
    }
    if let Some(place @ Location::Path(path)) = &place {
        let path = Path::new(path);
        match std::fs::metadata(path) {
            Ok(details) if details.is_dir() => return Found::Folder(place.clone()),
            Ok(_) if !has_program_extension(path) => return Found::Document(place.clone()),
            _ => {}
        }
    }
    let command = command.unwrap_or(typed);
    let program = find_program(address::split_command(command).0, folder);
    if let Some(place) = place.filter(|_| address::is_absolute(typed) && program.is_none()) {
        return Found::Missing(place);
    }
    Found::Command { windowed: program.filter(|program| has_windows(program)) }
}

/// Finds the file of a program as the command interpreter would: first in the
/// folder, and then along the search path.
fn find_program(name: &str, folder: &Location) -> Option<String> {
    let nearby = Path::new(folder.as_path().unwrap_or_default()).join(name);
    let with_extension = PathBuf::from(format!("{}.exe", nearby.to_string_lossy()));
    if let Some(found) = [nearby, with_extension].into_iter().find(|path| path.is_file()) {
        return Some(found.to_string_lossy().into_owned());
    }
    let name = wide(name);
    let mut buffer = [0u16; 1024];
    // SAFETY: the texts end with zeros, and the buffer is live.
    let length =
        unsafe { SearchPathW(None, pointer(&name), w!(".exe"), Some(&mut buffer), None) } as usize;
    // A longer result than fits is reported by its length.
    ((length > 0) && (length < buffer.len())).then(|| String::from_utf16_lossy(&buffer[..length]))
}

/// Whether a program has windows of its own, rather than using a console.
fn has_windows(path: &str) -> bool {
    let path = wide(path);
    // SAFETY: the text is live and ends with a zero.  No structure is needed
    // when asking only about the kind of program.
    let kind = unsafe {
        SHGetFileInfoW(pointer(&path), FILE_FLAGS_AND_ATTRIBUTES(0), None, 0, SHGFI_EXETYPE)
    };
    // The upper half is the version of Windows needed, or zero for a console.
    (kind >> 16) != 0
}

impl App {
    fn viewed_folder(&self) -> Location {
        self.session.borrow().tab().pane().location.clone()
    }

    fn set_address_text(&self, text: &str) {
        let length = text.encode_utf16().count();
        let text = wide(text);
        let control = self.address.get();
        send(control, WM_SETTEXT, 0, text.as_ptr() as isize);
        send(control, EM_SETSEL, length, length as isize);
        send(control, EM_SCROLLCARET, 0, 0);
    }

    /// Goes to whatever was typed in the address box, or runs it.
    pub fn open_typed_address(&self) {
        let typed = win::text_of_control(self.address.get());
        self.focus_list();
        let this_pc = self.translations.get(Text::PlaceThisPc);
        if typed.trim().eq_ignore_ascii_case(this_pc) {
            self.navigate(Location::ThisPc);
            return;
        }
        if typed.trim().trim_matches('"').is_empty() {
            self.show_address();
            return;
        }
        let folder = self.viewed_folder();
        let place = resolve(&typed, &folder).filter(|_| address::is_absolute(&typed));
        let root = place.as_ref().unwrap_or(&folder).root();
        self.pending_address.replace(Some(Pending { typed: typed.clone(), place }));
        // SAFETY: the timer belongs to our window.
        unsafe { SetTimer(Some(self.window.get()), ADDRESS_TIMER, PATIENCE_MS, None) };
        self.io().start(Job::Look { typed, folder, root });
    }

    fn take_pending(&self) -> Option<Pending> {
        // SAFETY: the timer belongs to our window.
        let _ = unsafe { KillTimer(Some(self.window.get()), ADDRESS_TIMER) };
        self.pending_address.take()
    }

    /// Looking has taken too long.  A path can be shown as unavailable, but
    /// other text needs an answer first.
    pub fn stop_waiting_for_address(&self) {
        let place =
            self.pending_address.borrow().as_ref().and_then(|pending| pending.place.clone());
        // SAFETY: the timer belongs to our window.
        let _ = unsafe { KillTimer(Some(self.window.get()), ADDRESS_TIMER) };
        if let Some(place) = place {
            self.take_pending();
            self.navigate(place);
        }
    }

    pub fn address_was_looked_up(&self, typed: &str, found: Found) {
        // The user may have typed something else since, or given up waiting.
        let is_wanted =
            self.pending_address.borrow().as_ref().is_some_and(|pending| pending.typed == typed);
        if !is_wanted {
            return;
        }
        self.take_pending();
        match found {
            Found::Folder(place) | Found::Missing(place) => self.navigate(place),
            Found::Document(place) => {
                self.show_address();
                self.open_with_helper(&place);
            }
            Found::Command { windowed } => {
                self.show_address();
                self.run_typed(address::forced_command(typed).unwrap_or(typed.trim()), windowed);
            }
        }
    }

    /// Runs a command in the folder being viewed.
    fn run_typed(&self, command: &str, windowed: Option<String>) {
        let folder = self.viewed_folder();
        let Some(folder) = folder.as_path().map(str::to_string) else {
            self.tell(self.translations.get(Text::StatusCommandNeedsFolder).to_string());
            return;
        };
        if command.is_empty() {
            return;
        }
        if let Some(program) = windowed {
            let raw = address::split_command(command).1.to_string();
            self.launch(Launch { program, raw, folder, ..Launch::default() });
            return;
        }
        let shell = self.external.settings.borrow().shell.clone();
        if shell.is_cmd() && folder.starts_with(r"\\") {
            // It would run in the Windows folder instead, which is dangerous.
            self.tell(self.translations.get(Text::StatusCommandNeedsDrive).to_string());
            return;
        }
        let arguments = shell.arguments_for(command);
        let program = shell.program();
        self.launch(if shell.is_cmd() {
            // It has its own rules for quotation marks, so pass on exactly
            // what was typed.
            Launch { program, raw: arguments.join(" "), folder, ..Launch::default() }
        } else {
            Launch { program, arguments, folder, ..Launch::default() }
        });
    }

    // ----- Completing names -----

    /// Completes the path being typed, like the Tab key in a Linux shell.
    pub fn complete_address(&self) {
        let typed = win::text_of_control(self.address.get());
        if address::forced_command(&typed).is_some() {
            return;
        }
        let (folder, partial) = address::split_path(&typed, System::Windows);
        if folder.is_empty() && address::is_absolute(partial) {
            // Just a drive, so there is nothing to look up.
            self.set_address_text(&format!("{}\\", typed.trim()));
            return;
        }
        let viewed = self.viewed_folder();
        let folder = if folder.is_empty() { Some(viewed) } else { resolve(folder, &viewed) };
        if let Some(folder) = folder.filter(|folder| *folder != Location::ThisPc) {
            self.io().start(Job::Complete { typed, folder });
        }
    }

    pub fn address_was_completed(&self, typed: &str, entries: &[Entry]) {
        // Ignore the answer if the text has changed or been left.
        // SAFETY: the call has no memory safety requirements.
        let has_focus = unsafe { GetFocus() } == self.address.get();
        if (!has_focus) || (win::text_of_control(self.address.get()) != typed) {
            return;
        }
        match address::complete(typed, entries, System::Windows) {
            None => self.mention(self.translations.get(Text::StatusNoMatches).to_string()),
            Some(Completion { text, choices }) => {
                self.set_address_text(&text);
                if !choices.is_empty() {
                    self.mention(choices.join("   "));
                } else if self.message.take().is_some() {
                    self.repaint_chrome();
                }
            }
        }
    }
}
