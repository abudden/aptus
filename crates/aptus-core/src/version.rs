//! Turning what Git says about the source code into a version number.
//!
//! The build script of the front end also includes this file, as that is where
//! Git is run.  It is here so that it can be tested, and must therefore not use
//! anything else from this crate.

/// Shown when Git knows nothing, as when building from a downloaded archive.
pub const UNKNOWN: &str = "unknown";

/// The version number, from the output of
/// `git describe --tags --long --always --dirty=+`.
///
/// It has the latest tag, the number of commits since then, and the commit,
/// such as `v0.1.0-3-5833e5f92dcc`.  Without any tags it is just the commit.  A
/// `+` at the end means that files had been changed since the commit.
pub fn from_git(described: Option<&str>) -> String {
    let described = described.map(str::trim).filter(|text| !text.is_empty());
    let Some(described) = described else {
        return UNKNOWN.to_string();
    };
    // Git puts a `g`, for "Git", before the commit if there is a tag.  The name
    // of a tag may contain `-g` too, so only the last part counts.
    match described.rsplit_once("-g") {
        Some((start, commit)) if is_commit(commit) => format!("{start}-{commit}"),
        _ => described.to_string(),
    }
}

fn is_commit(text: &str) -> bool {
    let digits = text.trim_end_matches('+');
    (!digits.is_empty()) && digits.chars().all(|digit| digit.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        for (described, expected) in [
            ("v0.1.0-0-g5833e5f92dcc\n", "v0.1.0-0-5833e5f92dcc"),
            ("v0.1.0-12-g5833e5f92dcc+\n", "v0.1.0-12-5833e5f92dcc+"),
            ("new-gui-3-g5833e5f92dcc", "new-gui-3-5833e5f92dcc"),
            // There are no tags.
            ("5833e5f92dcc+", "5833e5f92dcc+"),
            ("\n", UNKNOWN),
        ] {
            assert_eq!(from_git(Some(described)), expected);
        }
        assert_eq!(from_git(None), UNKNOWN);
    }
}
