//! Commands that the user, or a program, has added to Windows' own right-click
//! menus.  They can be copied to the menus of Aptus.
//!
//! The front end reads the registry.  This module understands what it finds.

use crate::menu::MenuKind;
use crate::settings::{is_cmd, CustomCommand};

/// An entry as it is in the registry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The name of the key, such as `open`.
    pub verb: String,
    /// The text for the menu, or empty to use the verb.
    pub text: String,
    /// What Windows runs, such as `"C:\a b\c.exe" "%1"`.
    pub command: String,
}

/// A command that can be copied, and the menu that it is for.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub command: CustomCommand,
    pub kind: MenuKind,
}

/// The entries that Aptus has its own equivalents for, or that only make sense
/// to Windows.
const STANDARD_VERBS: &[&str] = &[
    "open",
    "openas",
    "opennew",
    "opennewprocess",
    "opennewtab",
    "opennewwindow",
    "explore",
    "find",
    "edit",
    "new",
    "play",
    "preview",
    "print",
    "printto",
    "runas",
    "runasuser",
    "config",
    "install",
];

/// Understands an entry for files with these extensions, such as `.zip`, or for
/// all files if there are none.  Returns `None` if it is not worth offering.
pub fn understand(entry: &Entry, kind: MenuKind, extensions: &[String]) -> Option<Found> {
    if STANDARD_VERBS.contains(&entry.verb.to_lowercase().as_str()) {
        return None;
    }
    let text = if entry.text.trim().is_empty() { &entry.verb } else { &entry.text };
    // A text such as `@shell32.dll,-8506` is part of Windows.
    if text.starts_with('@') {
        return None;
    }
    let (program, rest) = split_program(&entry.command);
    if program.is_empty() {
        return None;
    }
    Some(Found {
        command: CustomCommand {
            name: without_underlines(text.trim()),
            arguments: arguments(&program, &rest),
            program,
            files: extensions.iter().map(|extension| format!("*{extension}")).collect(),
        },
        kind,
    })
}

/// Combines entries that are the same but for the files they apply to, and
/// puts them in the order of their names.
pub fn combine(found: Vec<Found>) -> Vec<Found> {
    let mut result: Vec<Found> = Vec::new();
    for new in found {
        let is_same = |old: &&mut Found| {
            (old.kind == new.kind)
                && (old.command.name == new.command.name)
                && (old.command.program == new.command.program)
                && (old.command.arguments == new.command.arguments)
        };
        let Some(old) = result.iter_mut().find(is_same) else {
            result.push(new);
            continue;
        };
        // One without patterns is for every file, so it covers the other.
        if old.command.files.is_empty() || new.command.files.is_empty() {
            old.command.files.clear();
        } else {
            for file in new.command.files {
                if !old.command.files.contains(&file) {
                    old.command.files.push(file);
                }
            }
        }
    }
    result.sort_by_key(|found| found.command.name.to_lowercase());
    result
}

/// Removes the marks that say which letter Windows underlines.  A mark is a
/// `&` just before a letter, and `&&` stands for `&` itself.
fn without_underlines(text: &str) -> String {
    let mut result = String::new();
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        if letter == '&' {
            match letters.peek() {
                Some('&') => {
                    letters.next();
                }
                Some(next) if next.is_alphanumeric() => continue,
                // By itself, as in "Unzip & Rename", it can only be meant.
                _ => {}
            }
        }
        result.push(letter);
    }
    result
}

/// Separates the program from its arguments.  Windows allows a path with
/// spaces to have no quotation marks.
fn split_program(command: &str) -> (String, String) {
    let command = command.trim();
    if let Some(quoted) = command.strip_prefix('"') {
        let (program, rest) = quoted.split_once('"').unwrap_or((quoted, ""));
        return (program.to_string(), rest.trim().to_string());
    }
    // Only ASCII letters change, so positions stay the same.
    let lower = command.to_ascii_lowercase();
    let end_of_exe = lower.match_indices(".exe").map(|(position, found)| position + found.len());
    let end = end_of_exe
        .into_iter()
        .find(|end| command[*end..].chars().next().is_none_or(char::is_whitespace))
        .or_else(|| command.find(char::is_whitespace))
        .unwrap_or(command.len());
    (command[..end].to_string(), command[end..].trim().to_string())
}

/// The arguments, with the placeholders of Aptus instead of those of Windows.
fn arguments(program: &str, rest: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut rest = rest;
    if is_cmd(program) {
        // What follows `/c` or `/k` is a command, which may have quotation
        // marks around all of it as well as around its parts.
        let lower = rest.to_ascii_lowercase();
        if let Some(position) = ["/c", "/k"].iter().filter_map(|option| lower.find(option)).min() {
            let end = position + 2;
            result = split(&rest[..end]);
            rest = rest[end..].trim();
            let inner = rest.strip_prefix('"').and_then(|rest| rest.strip_suffix('"'));
            if let Some(inner) = inner.filter(|inner| inner.contains('"')) {
                // `"a" "b"` also starts and ends with quotation marks, but
                // there the first pair ends before a space.
                let is_around_all = inner.starts_with('"') || {
                    let first = inner.find('"').unwrap_or_default();
                    inner[..first].ends_with(char::is_whitespace)
                };
                if is_around_all {
                    rest = inner;
                }
            }
        }
    }
    result.extend(split(rest));
    let translated = result.iter().map(|argument| with_our_placeholders(argument));
    translated.filter(|argument| !argument.is_empty()).collect()
}

/// Splits arguments in the way that Windows programs do.
fn split(text: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut current = String::new();
    let (mut is_quoted, mut has_started) = (false, false);
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '\\' => {
                // Backslashes are only special just before a quotation mark.
                let mut count = 1;
                while letters.next_if_eq(&'\\').is_some() {
                    count += 1;
                }
                let is_before_mark = letters.peek() == Some(&'"');
                let kept = if is_before_mark { count / 2 } else { count };
                current.extend(std::iter::repeat_n('\\', kept));
                if is_before_mark && (count % 2 == 1) {
                    letters.next();
                    current.push('"');
                }
                has_started = true;
            }
            '"' => {
                is_quoted = !is_quoted;
                has_started = true;
            }
            _ if letter.is_whitespace() && (!is_quoted) => {
                if has_started {
                    result.push(std::mem::take(&mut current));
                }
                has_started = false;
            }
            _ => {
                current.push(letter);
                has_started = true;
            }
        }
    }
    if has_started {
        result.push(current);
    }
    result
}

fn with_our_placeholders(argument: &str) -> String {
    let mut result = String::new();
    let mut letters = argument.chars().peekable();
    while let Some(letter) = letters.next() {
        let ours = match letters.peek().filter(|_| letter == '%') {
            Some('1' | 'l' | 'L' | 'v' | 'V' | 'd' | 'D') => "{path}",
            Some('w' | 'W') => "{folder}",
            // Further arguments, which a menu never gives.
            Some('*' | '2'..='9') => "",
            _ => {
                result.push(letter);
                continue;
            }
        };
        letters.next();
        result.push_str(ours);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn understood(text: &str, command: &str) -> CustomCommand {
        let entry = Entry {
            verb: "Do it".to_string(),
            text: text.to_string(),
            command: command.to_string(),
        };
        understand(&entry, MenuKind::File, &[".zip".to_string()]).unwrap().command
    }

    #[test]
    fn a_script() {
        let command = understood(
            "Unzip & De-Exif (Photo Zips Only)",
            r#""C:\Python 3\python.exe" "C:\my scripts\unzip.py" -v "%1" %*"#,
        );
        assert_eq!(command.name, "Unzip & De-Exif (Photo Zips Only)");
        assert_eq!(command.program, r"C:\Python 3\python.exe");
        assert_eq!(command.arguments, [r"C:\my scripts\unzip.py", "-v", "{path}"]);
        assert_eq!(command.files, ["*.zip"]);
    }

    #[test]
    fn names_lose_their_underlines() {
        assert_eq!(understood("&Scan && check", "a.exe").name, "Scan & check");
        assert_eq!(understood("", "a.exe").name, "Do it");
    }

    #[test]
    fn programs_without_quotation_marks() {
        let command = understood("", r#"C:\Program Files\My App\app.exe /in="%L" %W"#);
        assert_eq!(command.program, r"C:\Program Files\My App\app.exe");
        assert_eq!(command.arguments, ["/in={path}", "{folder}"]);
        assert_eq!(understood("", "py -3 x.py").program, "py");
    }

    #[test]
    fn commands_for_the_command_interpreter() {
        for command in [
            r#"cmd.exe /k "C:\py.exe" "C:\a b.py" "%1""#,
            r#"cmd.exe /k ""C:\py.exe" "C:\a b.py" "%1"""#,
        ] {
            let arguments = understood("", command).arguments;
            assert_eq!(arguments, ["/k", r"C:\py.exe", r"C:\a b.py", "{path}"], "{command}");
        }
        let command = understood("", r#"cmd /c "py "C:\a b.py" "%1"""#);
        assert_eq!(command.arguments, ["/c", "py", r"C:\a b.py", "{path}"]);
    }

    #[test]
    fn windows_rules_for_quotation_marks() {
        assert_eq!(split(r#"a\b "c d\\" e\"f "" g"#), [r"a\b", r"c d\", r#"e"f"#, "", "g"]);
    }

    #[test]
    fn standard_entries_are_left_out() {
        let entry = |verb: &str, text: &str, command: &str| Entry {
            verb: verb.to_string(),
            text: text.to_string(),
            command: command.to_string(),
        };
        for entry in [
            entry("Open", "", "a.exe"),
            entry("x", "@shell32.dll,-1", "a.exe"),
            entry("x", "X", " "),
        ] {
            assert_eq!(understand(&entry, MenuKind::File, &[]), None, "{entry:?}");
        }
    }

    #[test]
    fn repeated_entries_are_combined() {
        let found = |name: &str, files: &[&str]| Found {
            command: CustomCommand {
                name: name.to_string(),
                program: "a.exe".to_string(),
                arguments: Vec::new(),
                files: files.iter().map(|file| file.to_string()).collect(),
            },
            kind: MenuKind::File,
        };
        let combined = combine(vec![
            found("b", &["*.png"]),
            found("B", &[]),
            found("b", &["*.jpg"]),
            found("a", &["*.zip"]),
            found("a", &[]),
            found("b", &["*.png"]),
        ]);
        assert_eq!(combined, [found("a", &[]), found("b", &["*.png", "*.jpg"]), found("B", &[])]);
    }
}
