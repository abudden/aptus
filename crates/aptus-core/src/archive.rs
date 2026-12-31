//! The 7-Zip submenu, and the command lines that carry it out.

use crate::location::Location;

/// One item of the submenu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveAction {
    /// Look inside with 7-Zip's own window.
    Open,
    /// Extract, asking where and how.
    ExtractWithOptions,
    ExtractHere,
    /// Extract each archive to a folder with its name.
    ExtractToFolder,
    Test,
    /// Add to an archive, asking how.
    AddWithOptions,
    Add7z,
    AddZip,
}

const EXTENSIONS: &[&str] = &[
    "001", "7z", "apk", "arj", "bz2", "cab", "cpio", "deb", "gz", "img", "iso", "jar", "lha",
    "lzh", "lzma", "rar", "rpm", "tar", "tbz", "tbz2", "tgz", "txz", "tzst", "vhd", "vhdx", "wim",
    "xar", "xz", "z", "zip", "zst",
];

/// Whether 7-Zip can be expected to open a file, judging by its name.
pub fn is_archive(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_lowercase());
    extension.is_some_and(|extension| EXTENSIONS.contains(&extension.as_str()))
}

/// The name for a new archive: that of the only item, or of the folder that
/// holds several.
pub fn archive_name(items: &[(Location, bool)]) -> String {
    let name = |location: &Location| location.name().unwrap_or("Archive").to_string();
    match items {
        [(item, is_folder)] => {
            let name = name(item);
            match name.rfind('.').filter(|dot| (*dot > 0) && (!is_folder)) {
                Some(dot) => name[..dot].to_string(),
                None => name,
            }
        }
        [(first, _), ..] => first.parent().map_or("Archive".to_string(), |folder| {
            // The top of a drive has no name of its own.
            folder.name().filter(|name| !name.contains(':')).unwrap_or("Archive").to_string()
        }),
        [] => "Archive".to_string(),
    }
}

/// Whether an action is carried out by 7-Zip's main window (`7zFM.exe`) as
/// opposed to its progress window (`7zG.exe`).
pub fn uses_main_window(action: ArchiveAction) -> bool {
    action == ArchiveAction::Open
}

/// How to tell 7-Zip which files to use.
pub enum Items<'a> {
    Each(&'a [String]),
    /// A text file listing them, for when there are too many to give directly.
    ListedIn(&'a str),
}

/// The arguments for 7-Zip.  `folder` is where the items are.
///
/// Items are always given as full paths, so none can be mistaken for an
/// option, however it is named.
pub fn arguments(action: ArchiveAction, folder: &str, name: &str, items: &Items) -> Vec<String> {
    use ArchiveAction::*;
    let target = |name: &str| format!(r"{}\{name}", folder.trim_end_matches('\\'));
    let mut arguments: Vec<String> = Vec::new();
    let mut add = |text: &str| arguments.push(text.to_string());
    let is_adding = matches!(action, AddWithOptions | Add7z | AddZip);
    match action {
        Open => {}
        ExtractWithOptions => ["x", "-ad", "-an"].into_iter().for_each(&mut add),
        ExtractHere | ExtractToFolder => ["x", "-an"].into_iter().for_each(&mut add),
        Test => ["t", "-an"].into_iter().for_each(&mut add),
        // `-saa` uses the name as given, without adding an extension, except
        // that the window asking for options does add one.
        AddWithOptions => ["a", "-ad", "-saa"].into_iter().for_each(&mut add),
        Add7z => ["a", "-t7z"].into_iter().for_each(&mut add),
        AddZip => ["a", "-tzip"].into_iter().for_each(&mut add),
    }
    match action {
        // 7-Zip replaces `*` with the name of each archive.
        ExtractWithOptions | ExtractToFolder => add(&format!("-o{}", target("*"))),
        ExtractHere => add(&format!("-o{folder}")),
        _ => {}
    }
    if is_adding {
        let extension = match action {
            Add7z => ".7z",
            AddZip => ".zip",
            _ => "",
        };
        // A list has to come before `--`, which ends all special meanings.
        if let Items::ListedIn(list) = items {
            add(&format!("-i@{list}"));
        }
        add("--");
        add(&target(&format!("{name}{extension}")));
    }
    match items {
        Items::Each(items) if is_adding || (action == Open) => {
            items.iter().for_each(|item| add(item))
        }
        Items::Each(items) => items.iter().for_each(|item| add(&format!("-ai!{item}"))),
        Items::ListedIn(list) if !is_adding => add(&format!("-ai@{list}")),
        Items::ListedIn(_) => {}
    }
    arguments
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_are_recognised() {
        assert!(is_archive("a.ZIP"));
        assert!(is_archive("a.tar.gz"));
        assert!(!is_archive("zip"));
        assert!(!is_archive("a.txt"));
    }

    #[test]
    fn names_of_new_archives() {
        let item = |path: &str, is_folder: bool| (Location::path(path), is_folder);
        assert_eq!(archive_name(&[item(r"C:\a\notes.txt", false)]), "notes");
        assert_eq!(archive_name(&[item(r"C:\a\v1.2", true)]), "v1.2");
        let two = [item(r"C:\a\x", true), item(r"C:\a\y", false)];
        assert_eq!(archive_name(&two), "a");
        let two = [item(r"C:\x", true), item(r"C:\y", false)];
        assert_eq!(archive_name(&two), "Archive");
    }

    #[test]
    fn extracting() {
        let items = [r"C:\a\-odd name.zip".to_string()];
        let run = |action: ArchiveAction| arguments(action, r"C:\a", "", &Items::Each(&items));
        assert_eq!(
            run(ArchiveAction::ExtractToFolder),
            ["x", "-an", r"-oC:\a\*", r"-ai!C:\a\-odd name.zip"]
        );
        assert_eq!(
            run(ArchiveAction::ExtractHere),
            ["x", "-an", r"-oC:\a", r"-ai!C:\a\-odd name.zip"]
        );
        assert_eq!(run(ArchiveAction::Open), [r"C:\a\-odd name.zip"]);
    }

    #[test]
    fn adding() {
        let items = [r"C:\x".to_string(), r"C:\y".to_string()];
        assert_eq!(
            arguments(ArchiveAction::AddZip, r"C:\", "n", &Items::Each(&items)),
            ["a", "-tzip", "--", r"C:\n.zip", r"C:\x", r"C:\y"]
        );
        assert_eq!(
            arguments(ArchiveAction::Add7z, r"C:\", "n", &Items::ListedIn(r"T:\list")),
            ["a", "-t7z", r"-i@T:\list", "--", r"C:\n.7z"]
        );
    }
}
