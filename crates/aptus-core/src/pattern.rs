//! Patterns for file names, such as `Photos*.zip`.

/// Whether a name matches a pattern, in which `*` stands for any number of
/// characters and `?` for exactly one.  Upper and lower case are the same, as
/// they are to Windows.
pub fn matches(pattern: &str, name: &str) -> bool {
    let letters = |text: &str| -> Vec<char> { text.to_lowercase().chars().collect() };
    let (pattern, name) = (letters(pattern), letters(name));
    let (mut in_pattern, mut in_name) = (0, 0);
    // Where to return to if the rest does not match: just after the latest
    // `*`, and the first character of the name that it does not yet cover.
    let mut retry: Option<(usize, usize)> = None;
    while in_name < name.len() {
        match pattern.get(in_pattern) {
            Some('*') => {
                in_pattern += 1;
                retry = Some((in_pattern, in_name));
            }
            Some(letter) if (*letter == '?') || (*letter == name[in_name]) => {
                in_pattern += 1;
                in_name += 1;
            }
            _ => {
                // Let the `*` cover one more character, and try again.
                let Some((after_star, covered)) = retry else {
                    return false;
                };
                in_pattern = after_star;
                in_name = covered + 1;
                retry = Some((after_star, covered + 1));
            }
        }
    }
    pattern[in_pattern..].iter().all(|letter| *letter == '*')
}

/// What separates patterns when several are typed in one box.
const SEPARATOR: char = ';';

/// Reads patterns typed in one box, such as `*.jpg; *.png`.
pub fn from_line(line: &str) -> Vec<String> {
    let patterns = line.split(SEPARATOR).map(str::trim);
    patterns.filter(|pattern| !pattern.is_empty()).map(str::to_string).collect()
}

/// The reverse of `from_line`.
pub fn to_line(patterns: &[String]) -> String {
    patterns.join("; ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_patterns() {
        for (pattern, name) in [
            ("Photos*.zip", "Photos-001.zip"),
            ("Photos*.zip", "photos.ZIP"),
            ("*", ""),
            ("*.tar.*", "a.tar.b.tar.gz"),
            ("a?c", "aéc"),
            ("É*", "été"),
            ("*a*b", "xaab"),
        ] {
            assert!(matches(pattern, name), "{pattern} {name}");
        }
        for (pattern, name) in [
            ("Photos*.zip", "My Photos.zip"),
            ("Photos*.zip", "Photos.zip.txt"),
            ("a?c", "ac"),
            ("", "a"),
            ("*ab", "ba"),
        ] {
            assert!(!matches(pattern, name), "{pattern} {name}");
        }
    }

    #[test]
    fn several_patterns_on_a_line() {
        let patterns = from_line(" *.jpg;; my file?.png ;");
        assert_eq!(patterns, ["*.jpg", "my file?.png"]);
        assert_eq!(to_line(&patterns), "*.jpg; my file?.png");
        assert!(from_line(" ").is_empty());
    }
}
