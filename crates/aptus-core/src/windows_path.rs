//! Tidying up Windows paths typed by the user.
//!
//! Windows' file functions accept several spellings of a path, but its menu
//! functions accept only the standard one.  Converting a path as soon as it is
//! entered means that the rest of the program only ever sees that form.

/// Converts typed text to a standard Windows path, or returns `None` if there
/// is nothing left after tidying.
///
/// This only looks at the text.  Resolving `..` and relative paths needs the
/// current folder, so that is left to the Windows front end.
pub fn normalise(typed: &str) -> Option<String> {
    // Paths copied from Explorer are wrapped in quotation marks.
    let text = typed.trim().trim_matches('"').trim();
    if text.is_empty() {
        return None;
    }
    // Paths with this prefix are taken literally by Windows, so leave them.
    if text.starts_with(r"\\?\") {
        return Some(text.to_string());
    }
    let mut path = text.replace('/', r"\");
    if is_bare_drive(&path) {
        // `H:` means "the current folder on H", which is never what is meant
        // here, whereas `H:\` is the top of the drive.
        path.push('\\');
    }
    // Remove trailing separators, except from the top of a drive.
    while path.ends_with('\\') && (path.len() > 1) && (!is_bare_drive(&path[..(path.len() - 1)])) {
        path.pop();
    }
    Some(path)
}

/// Whether the text is just a drive letter and a colon.
fn is_bare_drive(text: &str) -> bool {
    matches!(text.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(typed: &str, expected: &str) {
        assert_eq!(normalise(typed).as_deref(), Some(expected), "{typed:?}");
    }

    #[test]
    fn forward_slashes_become_backslashes() {
        check("H:/development/software", r"H:\development\software");
        check("//server/share/folder", r"\\server\share\folder");
        check(r"H:\already\standard", r"H:\already\standard");
    }

    #[test]
    fn drives_keep_exactly_one_trailing_separator() {
        check("H:", r"H:\");
        check("h:/", r"h:\");
        check(r"H:\\", r"H:\");
    }

    #[test]
    fn trailing_separators_and_quotation_marks_are_removed() {
        check("H:/folder/", r"H:\folder");
        check(r#"  "C:\Program Files\" "#, r"C:\Program Files");
    }

    #[test]
    fn literal_paths_are_unchanged_and_empty_text_is_refused() {
        check(r"\\?\C:\a/b", r"\\?\C:\a/b");
        assert_eq!(normalise("  \"\" "), None);
        assert_eq!(normalise(""), None);
    }
}
