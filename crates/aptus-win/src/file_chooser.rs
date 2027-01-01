//! Asking the user for a program, in a process of its own.
//!
//! Windows' own window for choosing files loads other vendors' extensions,
//! which Aptus keeps away from its main process.

use aptus_core::i18n::{Text, Translations};
use aptus_core::system::System;
use std::os::windows::process::CommandExt;
use windows::core::PWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OPENFILENAMEW,
};

use crate::win::{pointer, wide, Mailbox};

/// The longest path that can be chosen.
const LONGEST: usize = 4096;

/// Shows the window over `owner`, and prints the path chosen, if any.
pub fn run(owner: Option<&String>) {
    let translations = Translations::uk_english(System::Windows);
    // Each choice is a name and a pattern, and an empty text ends the list.
    let programs = translations.get(Text::ChooserPrograms);
    let all = translations.get(Text::ChooserAll);
    let filter: Vec<u16> = format!("{programs}\0*.exe\0{all}\0*.*\0\0").encode_utf16().collect();
    let title = wide(translations.get(Text::ChooserTitle));
    let owner = owner.and_then(|owner| owner.parse::<isize>().ok()).unwrap_or_default();
    let mut path = vec![0u16; LONGEST];
    let mut question = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND(owner as *mut _),
        lpstrFilter: pointer(&filter),
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        lpstrTitle: pointer(&title),
        Flags: OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    // SAFETY: the texts and buffer are live, and the sizes are theirs.
    if unsafe { GetOpenFileNameW(&mut question) }.as_bool() {
        let end = path.iter().position(|unit| *unit == 0).unwrap_or(0);
        print!("{}", String::from_utf16_lossy(&path[..end]));
    }
}

/// Starts asking.  The path is posted as a `String`, which is empty if nothing
/// was chosen.
pub fn ask(owner: HWND, message: u32) {
    let mailbox = Mailbox::new(owner);
    let owner = (owner.0 as isize).to_string();
    std::thread::spawn(move || {
        let output = std::env::current_exe().and_then(|program| {
            std::process::Command::new(program)
                .args([crate::CHOOSER_OPTION, &owner])
                .creation_flags(CREATE_NO_WINDOW.0)
                .output()
        });
        let path = match output {
            Ok(output) => String::from_utf8_lossy(&output.stdout).into_owned(),
            Err(error) => {
                crate::log::write(&format!("Could not ask for a file: {error}"));
                String::new()
            }
        };
        mailbox.post(message, path);
    });
}
