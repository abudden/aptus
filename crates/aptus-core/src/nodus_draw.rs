//! What Aptus knows about Nodus Draw, which has an item of its own in the menu
//! for files.

/// The name that Windows shows for it, whether it is installed as an
/// application or by a web browser.
pub const NAME: &str = "Nodus Draw";

/// The types of files that its File > Open reads.  These are from `FILE_KINDS`
/// in its source code, at revision 261c3c029005, and `.jfif`, which its
/// installer registers as well.
#[rustfmt::skip]
const EXTENSIONS: &[&str] = &[
    // Drawings.
    "svg", "svgz", "cdr", "cmx", "dxf", "dwg", "odg", "ai", "pdf",
    "vsd", "vss", "vst", "vdx", "vsdx", "vssx", "vstx", "vsdm", "vssm", "vstm",
    // Diagrams.
    "drawio", "dio", "graphml", "graphmlz", "excalidraw", "tldr", "canvas",
    "mm", "xmind", "mmap", "opml", "mmd", "mermaid",
    "puml", "plantuml", "pu", "iuml", "wsd", "json", "json5",
    // Models.
    "step", "stp", "iges", "igs", "brep", "brp",
    // Circuit boards.
    "gbr", "gbrjob", "ger", "gbx", "drl", "xln", "exc", "fph", "fdr", "tgz", "zip",
    // Pictures.
    "png", "jpg", "jpeg", "jfif", "webp", "gif", "bmp", "avif", "ora",
];

/// Whether it can open a file with this name.
pub fn opens(name: &str) -> bool {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension.to_lowercase());
    extension.is_some_and(|extension| EXTENSIONS.contains(&extension.as_str()))
}

/// Whether this is what Windows calls it.  A browser may add something to the
/// name of a web application, such as which of its profiles it belongs to.
pub fn is_named(name: &str) -> bool {
    let rest = name.trim().strip_prefix(NAME);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '.']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_files() {
        for name in ["a.svg", "Plan.DWG", "a.b.json5", "x.jpeg"] {
            assert!(opens(name), "{name}");
        }
        for name in ["a.txt", "svg", "a.svg.bak", ""] {
            assert!(!opens(name), "{name}");
        }
    }

    #[test]
    fn names_from_windows() {
        for name in ["Nodus Draw", "Nodus Draw (Work)", "Nodus Draw.exe"] {
            assert!(is_named(name), "{name}");
        }
        for name in ["Nodus", "Nodus Drawings", "Draw"] {
            assert!(!is_named(name), "{name}");
        }
    }
}
