//! Understanding what is typed in the address box: a path, or a command.

use crate::file_list::Entry;
use crate::system::System;

/// Text that starts with this is always a command.
const FORCES_COMMAND: char = '>';

/// Returns the command, if the text says that it must be one.
pub fn forced_command(typed: &str) -> Option<&str> {
    typed.trim().strip_prefix(FORCES_COMMAND).map(str::trim)
}

/// Whether the text is a Windows path that does not depend on the current
/// folder.  For Linux, see [`crate::linux_path::is_absolute`].
pub fn is_absolute(typed: &str) -> bool {
    let text = typed.trim().trim_start_matches('"');
    let has_drive = matches!(text.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    has_drive || text.starts_with(r"\\") || text.starts_with("//")
}

/// Splits a command into its program and the rest, exactly as typed.  The
/// program may be between quotation marks.
pub fn split_command(command: &str) -> (&str, &str) {
    let command = command.trim();
    let (program, rest) = match command.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => command.split_once(char::is_whitespace).unwrap_or((command, "")),
    };
    (program, rest.trim())
}

/// Splits a path being typed into the folder and the start of a name.  The
/// folder keeps its separator, and is empty if there is none.
pub fn split_path(typed: &str, system: System) -> (&str, &str) {
    match typed.rfind(|letter| system.is_separator(letter)) {
        Some(position) => typed.split_at(position + 1),
        None => ("", typed),
    }
}

/// The result of pressing Tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub text: String,
    /// The names that match, if there is still a choice.
    pub choices: Vec<String>,
}

/// Completes as much of a path as possible from the contents of its folder.
///
/// Folders are preferred, and files are only considered if no folder matches.
/// If one folder matches, a separator is added so that typing can continue.
/// On Linux, names with the same capital letters as the text come first.
/// Returns `None` if nothing matches.
pub fn complete(typed: &str, entries: &[Entry], system: System) -> Option<Completion> {
    let (folder, partial) = split_path(typed, system);
    let wanted = partial.to_lowercase();
    let starts = |entry: &&Entry| entry.name.to_lowercase().starts_with(&wanted);
    let mut matching: Vec<&Entry> = entries.iter().filter(starts).collect();
    let is_exact = |entry: &&Entry| entry.name.starts_with(partial);
    if (system == System::Linux) && matching.iter().any(is_exact) {
        matching.retain(is_exact);
    }
    let choose = |is_folder: bool, hidden: bool| -> Vec<&Entry> {
        let is_wanted =
            |entry: &&&Entry| (entry.is_folder == is_folder) && (entry.hidden == hidden);
        matching.iter().filter(is_wanted).copied().collect()
    };
    // Hidden ones come last, but it must be possible to reach them.
    let order = [(true, false), (false, false), (true, true), (false, true)];
    let chosen = order
        .into_iter()
        .map(|(is_folder, hidden)| choose(is_folder, hidden))
        .find(|found| !found.is_empty())?;
    let names: Vec<&str> = chosen.iter().map(|entry| entry.name.as_str()).collect();
    let mut text = format!("{folder}{}", common_start(&names));
    if (chosen.len() == 1) && chosen[0].is_folder {
        // On Windows, use whichever separator the user is typing.
        let uses_slash = folder.contains('/') && (!folder.contains('\\'));
        text.push(if uses_slash { '/' } else { system.separator() });
    }
    let choices = if chosen.len() > 1 {
        names.iter().map(|name| name.to_string()).collect()
    } else {
        Vec::new()
    };
    Some(Completion { text, choices })
}

/// The longest start shared by all the names, ignoring case, as it is written
/// in the first.
fn common_start<'a>(names: &[&'a str]) -> &'a str {
    let Some(first) = names.first() else {
        return "";
    };
    let mut end = first.len();
    for name in &names[1..] {
        let shared = first
            .char_indices()
            .zip(name.chars())
            .find(|((_, a), b)| !a.to_lowercase().eq(b.to_lowercase()))
            .map(|((position, _), _)| position)
            // One is the start of the other, but may take up more bytes.
            .unwrap_or_else(|| first.chars().take(name.chars().count()).map(char::len_utf8).sum());
        end = end.min(shared);
    }
    &first[..end]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries() -> Vec<Entry> {
        // Names ending in `\` are folders, and those starting with `.` hidden.
        ["Documents\\", "Downloads\\", "docs.txt", "Échelle\\", "notes.txt", ".hg\\", "work\\"]
            .iter()
            .map(|name| Entry {
                name: name.trim_end_matches('\\').to_string(),
                is_folder: name.ends_with('\\'),
                hidden: name.starts_with('.'),
                ..Entry::default()
            })
            .collect()
    }

    fn text(typed: &str) -> Option<String> {
        complete(typed, &entries(), System::Windows).map(|completion| completion.text)
    }

    #[test]
    fn completes_as_far_as_possible() {
        assert_eq!(text(r"C:\w").as_deref(), Some(r"C:\work\"));
        assert_eq!(text("C:/w").as_deref(), Some("C:/work/"));
        assert_eq!(text("w").as_deref(), Some(r"work\"));
        // The names' own capital letters replace those typed.
        assert_eq!(text(r"C:\DOC").as_deref(), Some(r"C:\Documents\"));
        assert_eq!(text(r"C:\é").as_deref(), Some(r"C:\Échelle\"));
        assert_eq!(text(r"C:\x"), None);
        // Files and hidden folders only if nothing else matches.
        assert_eq!(text(r"C:\n").as_deref(), Some(r"C:\notes.txt"));
        assert_eq!(text(r"C:\.").as_deref(), Some(r"C:\.hg\"));
    }

    #[test]
    fn choices_are_listed() {
        let completion = complete(r"C:\d", &entries(), System::Windows).unwrap();
        assert_eq!(completion.text, r"C:\Do");
        assert_eq!(completion.choices, ["Documents", "Downloads"]);
    }

    #[test]
    fn capital_letters_matter_on_linux_if_they_can() {
        let named = |name: &str| Entry { name: name.to_string(), ..Entry::default() };
        let folder = |name: &str| Entry { is_folder: true, ..named(name) };
        let entries = [folder("Work"), folder("work"), named(r"a\b.txt"), folder("Music")];
        let text = |typed: &str| complete(typed, &entries, System::Linux).map(|found| found.text);
        assert_eq!(text("/w").as_deref(), Some("/work/"));
        assert_eq!(text("/W").as_deref(), Some("/Work/"));
        assert_eq!(text("~/m").as_deref(), Some("~/Music/"));
        assert_eq!(text("m").as_deref(), Some("Music/"));
        assert_eq!(text(r"/a\").as_deref(), Some(r"/a\b.txt"));
    }

    #[test]
    fn shared_starts() {
        assert_eq!(common_start(&["file1", "FILE2"]), "file");
        assert_eq!(common_start(&["file", "file2"]), "file");
        assert_eq!(common_start(&["file2", "file"]), "file");
        assert_eq!(common_start(&["é1", "É2"]), "é");
    }

    #[test]
    fn commands_are_split() {
        assert_eq!(split_command("notepad a b.txt"), ("notepad", "a b.txt"));
        assert_eq!(split_command(r#" "C:\a b\c.exe" "x y" "#), (r"C:\a b\c.exe", r#""x y""#));
        assert_eq!(split_command("dir"), ("dir", ""));
        assert_eq!(forced_command(" > dir /w"), Some("dir /w"));
        assert_eq!(forced_command("dir > list.txt"), None);
    }

    #[test]
    fn paths_that_stand_alone() {
        for path in [r"C:\a", "h:", r"\\server\share", "//server/share", r#""C:\a b""#] {
            assert!(is_absolute(path), "{path}");
        }
        for path in ["a", r"\a", "..", "", "git: x"] {
            assert!(!is_absolute(path), "{path}");
        }
    }
}
