//! The names of things on phones, and other devices that Windows shows without
//! a drive letter.
//!
//! Windows identifies these by codes that are meaningless to people and can
//! change.  Aptus uses the names that people see instead, such as
//! `phone:Pixel\Internal storage\DCIM`.

use crate::operation::numbered_name;

/// How places on a phone are written.  No path can start like this.
pub const PREFIX: &str = "phone:";

/// Whether some text is a place on a phone.
pub fn is_on_phone(text: &str) -> bool {
    text.get(..PREFIX.len()).is_some_and(|start| start.eq_ignore_ascii_case(PREFIX))
}

/// Phones allow letters in names that would be confused with the separators
/// used by Aptus.  Show another letter in their place.
pub fn clean_name(name: &str) -> String {
    name.replace(|letter: char| (letter == '\\') || letter.is_control(), "_")
}

/// Numbers any phones that share a name, so that each can be reached.
pub fn number_names(names: &[String]) -> Vec<String> {
    let number = |(index, name): (usize, &String)| {
        let earlier = names[..index].iter().filter(|other| *other == name).count();
        numbered_name(name, earlier as u32 + 1, true)
    };
    names.iter().enumerate().map(number).collect()
}

/// Finds a name, ignoring case only if there is no exact match.
///
/// Unlike disks, phones can hold two items of the same name.  Neither is
/// found, because opening or deleting the wrong one would be worse.
pub fn find_name<'a>(names: impl Iterator<Item = &'a str> + Clone, wanted: &str) -> Option<usize> {
    let only = |is_match: &dyn Fn(&str) -> bool| {
        let mut found = names.clone().enumerate().filter(|(_, name)| is_match(name));
        let first = found.next().map(|(index, _)| index);
        (first, found.next().is_some())
    };
    let folded = wanted.to_lowercase();
    match only(&|name| name == wanted) {
        (None, _) => match only(&|name| name.to_lowercase() == folded) {
            (first, false) => first,
            (_, true) => None,
        },
        (first, false) => first,
        (_, true) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognising_places() {
        assert!(is_on_phone(r"phone:Pixel\DCIM") && is_on_phone("Phone:x"));
        assert!((!is_on_phone(r"C:\phone")) && (!is_on_phone("phone")) && (!is_on_phone("é€é€")));
    }

    #[test]
    fn names_that_would_be_confusing() {
        assert_eq!(clean_name("a\\b\tc"), "a_b_c");
        let names = ["Pixel", "Tablet", "Pixel"].map(str::to_string);
        assert_eq!(number_names(&names), ["Pixel", "Tablet", "Pixel (2)"]);
    }

    #[test]
    fn finding_names_without_guessing() {
        let find = |names: &[&str], wanted: &str| find_name(names.iter().copied(), wanted);
        assert_eq!(find(&["a", "DCIM"], "dcim"), Some(1));
        assert_eq!(find(&["dcim", "DCIM"], "DCIM"), Some(1));
        assert_eq!(find(&["dcim", "DCIM"], "Dcim"), None);
        assert_eq!(find(&["a", "a"], "a"), None);
        assert_eq!(find(&["a"], "b"), None);
    }
}
