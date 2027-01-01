//! Paths on Linux, as text.
//!
//! Every path in the standard form starts with `/`, which no standard Windows
//! path does.  [`crate::location::Location`] relies on this to know which
//! system's rules a path follows.
//!
//! Linux allows names that are not valid text, usually from old programs or
//! zip files.  They must still be possible to open, rename and delete, so each
//! byte that is not valid text is replaced by a letter from a range that
//! Unicode never assigns.  That can be reversed exactly.

/// The letter that stands for byte 0.  Only bytes from 0x80 are ever replaced.
const FIRST_STAND_IN: u32 = 0x10_FF00;

fn stand_in(byte: u8) -> char {
    char::from_u32(FIRST_STAND_IN + u32::from(byte)).unwrap_or(char::REPLACEMENT_CHARACTER)
}

/// The byte that a letter stands for, if it is a stand-in.
fn replaced_byte(letter: char) -> Option<u8> {
    let offset = (letter as u32).checked_sub(FIRST_STAND_IN)?;
    u8::try_from(offset).ok().filter(|byte| *byte >= 0x80)
}

/// Converts a name or path from the form used by Linux.
pub fn from_bytes(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for letter in chunk.valid().chars() {
            if replaced_byte(letter).is_some() {
                // The name really has one of these letters.  Replacing its
                // bytes too keeps the two cases apart.
                let mut buffer = [0; 4];
                let bytes = letter.encode_utf8(&mut buffer).bytes();
                text.extend(bytes.map(stand_in));
            } else {
                text.push(letter);
            }
        }
        text.extend(chunk.invalid().iter().copied().map(stand_in));
    }
    text
}

/// Converts a name or path back to exactly what it was.
pub fn to_bytes(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut buffer = [0; 4];
    for letter in text.chars() {
        match replaced_byte(letter) {
            Some(byte) => bytes.push(byte),
            None => bytes.extend_from_slice(letter.encode_utf8(&mut buffer).as_bytes()),
        }
    }
    bytes
}

/// The text to show for a name.  Letters that cannot be shown, or that would
/// start a new line, become a question mark in a diamond.
pub fn shown(text: &str) -> String {
    let is_shown = |letter: char| (!letter.is_control()) && replaced_byte(letter).is_none();
    text.chars()
        .map(|letter| if is_shown(letter) { letter } else { char::REPLACEMENT_CHARACTER })
        .collect()
}

/// Whether typed text is a path that does not depend on the current folder.
pub fn is_absolute(typed: &str) -> bool {
    let text = unquoted(typed);
    text.starts_with('/') || (text == "~") || text.starts_with("~/")
}

fn unquoted(typed: &str) -> &str {
    let text = typed.trim();
    for mark in ['"', '\''] {
        let inside = text.strip_prefix(mark).and_then(|rest| rest.strip_suffix(mark));
        if let Some(inside) = inside {
            return inside;
        }
    }
    text
}

/// Converts typed text to a standard path, or returns `None` if it is empty.
///
/// `folder` is the current folder and `home` is the user's own.  This only
/// looks at the text, so `..` after a link leads back to the folder holding the
/// link, as it does in a shell.
pub fn resolve(typed: &str, folder: &str, home: &str) -> Option<String> {
    let text = unquoted(typed);
    if text.is_empty() {
        return None;
    }
    let full = if text.starts_with('/') {
        text.to_string()
    } else if text == "~" {
        home.to_string()
    } else if let Some(rest) = text.strip_prefix("~/") {
        format!("{home}/{rest}")
    } else {
        format!("{folder}/{text}")
    };
    resolve_path(&full)
}

/// Removes `.`, `..` and any extra `/` from a full path.
pub fn resolve_path(full: &str) -> Option<String> {
    if !full.starts_with('/') {
        return None;
    }
    let mut names: Vec<&str> = Vec::new();
    for name in full.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                names.pop();
            }
            name => names.push(name),
        }
    }
    Some(format!("/{}", names.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_name_survives() {
        let names: [&[u8]; 6] = [
            b"plain.txt",
            "Échelle".as_bytes(),
            b"caf\xe9.txt",
            b"\xff\xfe\x80",
            b"cut short \xe2\x82",
            // A genuine letter from the range used for stand-ins.
            "\u{10FFE9}".as_bytes(),
        ];
        for name in names {
            assert_eq!(to_bytes(&from_bytes(name)), name);
        }
        assert_eq!(from_bytes("Échelle".as_bytes()), "Échelle");
        // These must not be mistaken for each other.
        assert_ne!(from_bytes(b"\xe9"), from_bytes("\u{10FFE9}".as_bytes()));
    }

    #[test]
    fn names_are_shown_on_one_line() {
        assert_eq!(shown(&from_bytes(b"caf\xe9.txt")), "caf\u{FFFD}.txt");
        assert_eq!(shown("a\nb"), "a\u{FFFD}b");
        assert_eq!(shown("a b"), "a b");
    }

    #[test]
    fn typed_paths() {
        for (typed, expected) in [
            ("/", "/"),
            ("/usr/", "/usr"),
            ("//usr//lib/./x/..", "/usr/lib"),
            ("/..", "/"),
            ("~", "/home/me"),
            ("~/a b/", "/home/me/a b"),
            ("sub", "/work/sub"),
            ("../other", "/other"),
            ("\"/a b\"", "/a b"),
            ("'/a b'", "/a b"),
            // Only a shell knows other people's folders, and `\` is a letter.
            ("~you", "/work/~you"),
            (r"a\b", r"/work/a\b"),
        ] {
            assert_eq!(resolve(typed, "/work", "/home/me").as_deref(), Some(expected), "{typed}");
        }
        assert_eq!(resolve("  ", "/work", "/home/me"), None);
        for typed in ["/a", "~", "~/a", " \"/a\""] {
            assert!(is_absolute(typed), "{typed}");
        }
        for typed in ["a", "..", "~you", "ls /a", ""] {
            assert!(!is_absolute(typed), "{typed}");
        }
    }
}
