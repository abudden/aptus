//! The forms in which programs on Linux exchange files, and describe those in
//! the wastebasket.

use crate::linux_path;
use crate::operation::Effect;

/// Writes a path so that it only has plain letters, as in a web address.
pub fn encode_path(path: &str) -> String {
    let mut text = String::with_capacity(path.len());
    for byte in linux_path::to_bytes(path) {
        if byte.is_ascii_alphanumeric() || b"-_.~/".contains(&byte) {
            text.push(char::from(byte));
        } else {
            text.push_str(&format!("%{byte:02X}"));
        }
    }
    text
}

fn decode_path(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let digits = after.get(..2).filter(|_| *first == b'%');
        let code = digits
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 16).ok());
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    linux_path::from_bytes(&bytes)
}

pub fn to_uri(path: &str) -> String {
    format!("file://{}", encode_path(path))
}

/// The path of a file on this computer, or `None` if it is anything else, such
/// as a web page.
pub fn from_uri(uri: &str) -> Option<String> {
    let rest = uri.trim().strip_prefix("file://")?;
    // A name of a computer can come first, which is always this one.
    let path = decode_path(&rest[rest.find('/')?..]);
    if path.contains('\0') {
        return None;
    }
    // Without any `..`, so that it is clear which folder it is in.
    linux_path::resolve_path(&path)
}

/// The list of files that every desktop understands.
pub fn uri_list(paths: &[String]) -> String {
    paths.iter().map(|path| to_uri(path) + "\r\n").collect()
}

/// The form that Gnome, Cinnamon, Xfce and MATE use on the clipboard, which
/// also says whether the files were cut.
pub fn clipboard_text(paths: &[String], effect: Effect) -> String {
    let first = if effect == Effect::Move { "cut" } else { "copy" };
    let uris = paths.iter().map(|path| to_uri(path));
    std::iter::once(first.to_string()).chain(uris).collect::<Vec<String>>().join("\n")
}

/// Reads either form.  A plain list does not say whether the files were cut,
/// so they are only copied.
pub fn read_files(text: &str) -> (Vec<String>, Effect) {
    let is_cut = text.lines().next().is_some_and(|line| line.trim() == "cut");
    let paths = text.lines().filter_map(from_uri).collect();
    (paths, if is_cut { Effect::Move } else { Effect::Copy })
}

/// The file that records where something in the wastebasket came from.
///
/// `path` is relative to the top of the drive for a wastebasket on another
/// drive.  `time` is local time, such as `2026-04-20T17:00:00`.
pub fn trash_info(path: &str, time: &str) -> String {
    format!("[Trash Info]\nPath={}\nDeletionDate={time}\n", encode_path(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_name_survives() {
        let odd = linux_path::from_bytes(b"/home/me/caf\xe9 100% #1?\n.txt");
        for path in ["/home/me/a b.txt", "/é/ü", "/a%20b", odd.as_str()] {
            let uri = to_uri(path);
            assert!(uri.is_ascii() && (!uri.contains([' ', '\n'])), "{uri}");
            assert_eq!(from_uri(&uri).as_deref(), Some(path));
        }
        assert_eq!(to_uri("/a b/é"), "file:///a%20b/%C3%A9");
    }

    #[test]
    fn addresses_from_other_programs() {
        assert_eq!(from_uri("file://localhost/a/b/"), Some("/a/b".to_string()));
        assert_eq!(from_uri("file:///a/../b"), Some("/b".to_string()));
        assert_eq!(from_uri("file:///a%2"), Some("/a%2".to_string()));
        assert_eq!(from_uri("file:///a%00b"), None);
        assert_eq!(from_uri("https://example.com/a"), None);
        assert_eq!(from_uri("file://nothing"), None);
    }

    #[test]
    fn clipboards_say_whether_files_were_cut() {
        let paths = vec!["/a b".to_string(), "/c".to_string()];
        for effect in [Effect::Copy, Effect::Move] {
            assert_eq!(read_files(&clipboard_text(&paths, effect)), (paths.clone(), effect));
        }
        assert_eq!(read_files(&uri_list(&paths)), (paths, Effect::Copy));
        assert_eq!(read_files("# a comment\r\ntext").0, Vec::<String>::new());
    }

    #[test]
    fn wastebasket_records() {
        let text = trash_info("a b/c", "2026-04-20T17:00:00");
        assert_eq!(text, "[Trash Info]\nPath=a%20b/c\nDeletionDate=2026-04-20T17:00:00\n");
    }
}
