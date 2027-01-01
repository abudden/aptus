//! Turning numbers into text for display.

/// Formats a whole number with commas between thousands.
pub fn count(value: u64) -> String {
    let digits = value.to_string();
    let mut text = String::with_capacity(digits.len() + (digits.len() / 3));
    for (position, digit) in digits.chars().enumerate() {
        // Insert a comma wherever a multiple of three digits remains.
        if (position > 0) && (digits.len() - position).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// Formats a file size to three significant figures, such as `13.2 KB`.
///
/// Units are multiples of 1024, matching what Windows shows.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = (bytes as f64) / 1024.0;
    let mut unit = 0;
    // 999.5 would be rounded to four digits, so move to the next unit there.
    while (value >= 999.5) && ((unit + 1) < UNITS.len()) {
        value /= 1024.0;
        unit += 1;
    }
    let decimals = if value < 9.995 {
        2
    } else if value < 99.95 {
        1
    } else {
        0
    };
    format!("{value:.decimals$} {}", UNITS[unit])
}

/// Shortens a name that is too wide by removing letters before its extension,
/// so that the extension always stays visible.
///
/// `fits` says whether some text is narrow enough.  The name is returned
/// unchanged if it fits, and at its shortest if nothing does.
pub fn shorten_name(name: &str, fits: &dyn Fn(&str) -> bool) -> String {
    if fits(name) {
        return name.to_string();
    }
    // Very long "extensions" are really part of the name.
    const LONGEST_EXTENSION: usize = 12;
    let extension = match name.rfind('.') {
        Some(dot) if (dot > 0) && ((name.len() - dot) <= LONGEST_EXTENSION) => &name[dot..],
        _ => "",
    };
    let stem: Vec<char> = name[..(name.len() - extension.len())].chars().collect();
    let candidate =
        |length: usize| format!("{}…{extension}", stem[..length].iter().collect::<String>());
    // Find the longest that fits by halving the range each time.
    let (mut shortest, mut longest) = (0, stem.len());
    while shortest < longest {
        let middle = (shortest + longest).div_ceil(2);
        if fits(&candidate(middle)) {
            shortest = middle;
        } else {
            longest = middle - 1;
        }
    }
    candidate(shortest)
}

/// Whether some text fits when wrapped onto a number of lines.
///
/// Lines are broken only at spaces, so a word wider than a whole line never
/// fits, just as in the Windows control that shows the text.  `fits` says whether some text is narrow enough for one line.
pub fn fits_on_lines(text: &str, lines: usize, fits: &dyn Fn(&str) -> bool) -> bool {
    let mut line = String::new();
    let mut used = 1;
    for word in text.split_inclusive(' ') {
        if fits(&format!("{line}{}", word.trim_end())) {
            line.push_str(word);
            continue;
        }
        if !line.is_empty() {
            used += 1;
            line.clear();
        }
        if !fits(word.trim_end()) {
            return false;
        }
        line.push_str(word);
    }
    used <= lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_have_thousands_separators() {
        assert_eq!(count(0), "0");
        assert_eq!(count(999), "999");
        assert_eq!(count(1_000), "1,000");
        assert_eq!(count(1_234_567), "1,234,567");
    }

    #[test]
    fn sizes_have_three_significant_figures() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(1023), "1023 B");
        assert_eq!(size(1024), "1.00 KB");
        assert_eq!(size(13_517), "13.2 KB");
        assert_eq!(size(200 * 1024), "200 KB");
        assert_eq!(size(1023 * 1024), "1.00 MB");
        assert_eq!(size(u64::MAX), "16.0 EB");
    }

    #[test]
    fn text_is_wrapped_between_words() {
        let fits = |text: &str| text.chars().count() <= 5;
        assert!(fits_on_lines("abcde", 1, &fits));
        assert!(!fits_on_lines("abc def", 1, &fits));
        assert!(fits_on_lines("abc def", 2, &fits));
        assert!(!fits_on_lines("abc def ghi", 2, &fits));
        assert!(!fits_on_lines("abcdefghij", 2, &fits));
        // A shortened name still ends with its extension.
        let fits_on_two = |text: &str| fits_on_lines(text, 2, &fits);
        let shortened = shorten_name("abc defghijk.txt", &fits_on_two);
        assert!(fits_on_two(&shortened) && shortened.ends_with(".txt"), "{shortened}");
    }

    #[test]
    fn shortened_names_keep_their_extension() {
        let within = |limit: usize| move |text: &str| text.chars().count() <= limit;
        assert_eq!(shorten_name("short.txt", &within(9)), "short.txt");
        assert_eq!(shorten_name("a rather long name.txt", &within(10)), "a rat….txt");
        assert_eq!(shorten_name("no extension here", &within(6)), "no ex…");
        assert_eq!(shorten_name("éééééééé.txt", &within(7)), "éé….txt");
        assert_eq!(shorten_name("name.txt", &within(0)), "….txt");
    }
}
