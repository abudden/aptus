//! Reads the commands that have been added to Windows' own right-click menus.
//!
//! Only commands that are written in the registry are found.  Those supplied
//! by extensions would need the extensions to be loaded, and remain available
//! through "Show more options".

use aptus_core::menu::MenuKind;
use aptus_core::windows_menu::{combine, understand, Entry, Found};
use std::collections::BTreeMap;

use crate::external::{subkeys, text_in_classes, text_in_registry};

/// The parts of the registry for things other than one type of file.
const GENERAL: &[(&str, MenuKind)] = &[
    ("*", MenuKind::File),
    ("AllFilesystemObjects", MenuKind::File),
    ("Directory", MenuKind::Folder),
    ("Folder", MenuKind::Folder),
    (r"Directory\Background", MenuKind::Background),
];

/// Where Windows keeps the types of files that the user has chosen programs
/// for.
const CHOICES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";

/// Finds every command worth offering.  This looks in thousands of places, so
/// it must not run on the main thread.
pub fn read() -> Vec<Found> {
    let mut found = Vec::new();
    for (class, kind) in GENERAL {
        add_class(class, *kind, &[], &mut found);
    }
    // Several extensions can share a class, such as `jpegfile`.
    let mut classes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // An extension that no program opens may only be in the second of these.
    let mut extensions = [subkeys(""), subkeys("SystemFileAssociations")].concat();
    extensions.retain(|name| name.starts_with('.'));
    for extension in extensions {
        let chosen = text_in_registry(&format!(r"{CHOICES}\{extension}\UserChoice"), "ProgId");
        let registered = text_in_classes(&extension, "");
        let own = [extension.clone(), format!(r"SystemFileAssociations\{extension}")];
        for class in own.into_iter().chain(chosen).chain(registered) {
            let extensions = classes.entry(class).or_default();
            if !extensions.contains(&extension) {
                extensions.push(extension.clone());
            }
        }
    }
    for (class, extensions) in &classes {
        add_class(class, MenuKind::File, extensions, &mut found);
    }
    combine(found)
}

fn add_class(class: &str, kind: MenuKind, extensions: &[String], found: &mut Vec<Found>) {
    for verb in subkeys(&format!(r"{class}\shell")) {
        let key = format!(r"{class}\shell\{verb}");
        let Some(command) = text_in_classes(&format!(r"{key}\command"), "") else {
            continue;
        };
        // Either of these can hold the text, and Windows prefers the first.
        let text = text_in_classes(&key, "MUIVerb").or_else(|| text_in_classes(&key, ""));
        let entry = Entry { verb, text: text.unwrap_or_default(), command };
        found.extend(understand(&entry, kind, extensions));
    }
}
