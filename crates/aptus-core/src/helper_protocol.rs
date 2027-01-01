//! Messages between Aptus and its helper process.
//!
//! The helper loads other vendors' shell extensions so that their crashes and
//! delays cannot affect the main window.  The two processes exchange single
//! lines of UTF-8 text over the helper's standard input and output, with
//! fields separated by tabs.  Windows forbids tabs and line breaks in file
//! names, so no escaping is needed; names containing them are refused.

use crate::file_list::Entry;
use std::time::{Duration, UNIX_EPOCH};

/// A request from Aptus to the helper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Show the old-style Windows menu for items in one folder, at a position
    /// on the screen.
    ShowMenu { x: i32, y: i32, paths: Vec<String> },
    /// Show the old-style menu for the empty space in a folder.
    ShowFolderMenu { x: i32, y: i32, path: String },
    /// Open a file with its associated program.
    Open { path: String },
    /// Open files with a particular program, by the name Windows gives it.
    OpenWith { program: String, paths: Vec<String> },
    /// Ask which program should open a file.
    ChooseProgram { path: String },
    /// Show Windows' Properties window.
    Properties { paths: Vec<String> },
    /// Ask which files have a picture over their icon.  This goes to a process
    /// of its own.
    FindOverlays { paths: Vec<String> },
    /// List the phones that are connected.  This and the next go to a process
    /// of their own.
    FindPhones,
    /// List a folder on a phone, given the text of its location.
    ReadPhone { place: String },
    /// Crash deliberately, to demonstrate recovery.
    Crash,
    /// Stop responding deliberately, to demonstrate recovery.
    Hang,
}

/// A report from the helper to Aptus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The helper has started and can accept requests.
    Ready,
    /// The menu is on screen, having taken this long to prepare.
    MenuShown(Duration),
    /// The menu has closed, whether or not anything was chosen.
    MenuClosed,
    /// The pictures that can go over icons, as a file and a position in it.
    OverlayIcons {
        icons: Vec<(String, i32)>,
    },
    /// Which picture each file has, if any, as a position in the list above.
    Overlays {
        found: Vec<(String, Option<usize>)>,
    },
    Phones {
        names: Vec<String>,
    },
    PhoneFolder {
        entries: Vec<Entry>,
    },
    /// A folder on a phone could not be read.
    PhoneFailed {
        /// Whether the phone is there, but the folder is not.
        is_missing: bool,
    },
    /// Something went wrong, described in English for the log.
    Failed(String),
}

impl Request {
    /// Encodes the request, or returns `None` if a path cannot be sent.
    pub fn encode(&self) -> Option<String> {
        let (head, paths): (String, &[String]) = match self {
            Request::ShowMenu { x, y, paths } => (format!("menu\t{x}\t{y}"), paths),
            Request::ShowFolderMenu { x, y, path } => {
                (format!("folder-menu\t{x}\t{y}"), std::slice::from_ref(path))
            }
            Request::Open { path } => ("open".to_string(), std::slice::from_ref(path)),
            Request::OpenWith { program, paths } => {
                if !is_safe(program) {
                    return None;
                }
                (format!("open-with\t{program}"), paths)
            }
            Request::ChooseProgram { path } => ("choose".to_string(), std::slice::from_ref(path)),
            Request::Properties { paths } => ("properties".to_string(), paths),
            Request::FindOverlays { paths } => ("overlays".to_string(), paths),
            Request::FindPhones => return Some("phones".to_string()),
            Request::ReadPhone { place } => ("read-phone".to_string(), std::slice::from_ref(place)),
            Request::Crash => return Some("crash".to_string()),
            Request::Hang => return Some("hang".to_string()),
        };
        let are_safe = (!paths.is_empty()) && paths.iter().all(|path| is_safe(path));
        are_safe.then(|| format!("{head}\t{}", paths.join("\t")))
    }

    /// Decodes one line, or returns `None` if it is not a valid request.
    pub fn decode(line: &str) -> Option<Request> {
        let fields: Vec<&str> = line.split('\t').collect();
        let all = |paths: &[&str]| -> Option<Vec<String>> {
            let are_valid = (!paths.is_empty()) && paths.iter().all(|path| !path.is_empty());
            are_valid.then(|| paths.iter().map(|path| path.to_string()).collect())
        };
        match fields.as_slice() {
            ["menu", x, y, paths @ ..] => Some(Request::ShowMenu {
                x: x.parse().ok()?,
                y: y.parse().ok()?,
                paths: all(paths)?,
            }),
            ["folder-menu", x, y, path] if (!path.is_empty()) => Some(Request::ShowFolderMenu {
                x: x.parse().ok()?,
                y: y.parse().ok()?,
                path: path.to_string(),
            }),
            ["open", path] if (!path.is_empty()) => Some(Request::Open { path: path.to_string() }),
            ["open-with", program, paths @ ..] => {
                Some(Request::OpenWith { program: program.to_string(), paths: all(paths)? })
            }
            ["choose", path] if (!path.is_empty()) => {
                Some(Request::ChooseProgram { path: path.to_string() })
            }
            ["properties", paths @ ..] => Some(Request::Properties { paths: all(paths)? }),
            ["overlays", paths @ ..] => Some(Request::FindOverlays { paths: all(paths)? }),
            ["phones"] => Some(Request::FindPhones),
            ["read-phone", place] if (!place.is_empty()) => {
                Some(Request::ReadPhone { place: place.to_string() })
            }
            ["crash"] => Some(Request::Crash),
            ["hang"] => Some(Request::Hang),
            _ => None,
        }
    }
}

/// Writes an entry as four fields: letters that describe it, the size, the
/// time in seconds since 1970, and the name.
fn encode_entry(entry: &Entry) -> String {
    let folder = if entry.is_folder { "d" } else { "-" };
    let hidden = if entry.hidden { "h" } else { "-" };
    let since = entry.modified.and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    let time = since.map_or("-".to_string(), |since| since.as_secs().to_string());
    format!("\t{folder}{hidden}\t{}\t{time}\t{}", entry.size, entry.name)
}

fn decode_entry([letters, size, time, name]: &[&str; 4]) -> Option<Entry> {
    let modified = match *time {
        "-" => None,
        time => UNIX_EPOCH.checked_add(Duration::from_secs(time.parse().ok()?)),
    };
    Some(Entry {
        name: name.to_string(),
        is_folder: letters.starts_with('d'),
        size: size.parse().ok()?,
        modified,
        hidden: letters.ends_with('h'),
    })
}

impl Event {
    pub fn encode(&self) -> String {
        match self {
            Event::Ready => "ready".to_string(),
            Event::MenuShown(duration) => format!("shown\t{}", duration.as_micros()),
            Event::MenuClosed => "closed".to_string(),
            Event::OverlayIcons { icons } => {
                let pair = |(file, index): &(String, i32)| format!("\t{index}\t{file}");
                format!("overlay-icons{}", icons.iter().map(pair).collect::<String>())
            }
            Event::Overlays { found } => {
                let pair = |(path, overlay): &(String, Option<usize>)| {
                    let overlay = overlay.map_or("-".to_string(), |overlay| overlay.to_string());
                    format!("\t{overlay}\t{path}")
                };
                format!("overlays{}", found.iter().map(pair).collect::<String>())
            }
            Event::Phones { names } => {
                format!(
                    "phones{}",
                    names.iter().map(|name| format!("\t{name}")).collect::<String>()
                )
            }
            Event::PhoneFolder { entries } => {
                format!("folder{}", entries.iter().map(encode_entry).collect::<String>())
            }
            Event::PhoneFailed { is_missing } => format!("folder-failed\t{is_missing}"),
            // An error message is free text, so make it fit on one line.
            Event::Failed(reason) => {
                format!("failed\t{}", reason.replace(['\t', '\r', '\n'], " "))
            }
        }
    }

    pub fn decode(line: &str) -> Option<Event> {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["ready"] => Some(Event::Ready),
            ["shown", micros] => {
                Some(Event::MenuShown(Duration::from_micros(micros.parse().ok()?)))
            }
            ["closed"] => Some(Event::MenuClosed),
            ["overlay-icons", fields @ ..] => {
                let (pairs, []) = fields.as_chunks::<2>() else {
                    return None;
                };
                let pair = |[index, file]: &[&str; 2]| {
                    Some((file.to_string(), index.parse::<i32>().ok()?))
                };
                let icons = pairs.iter().map(pair).collect::<Option<Vec<_>>>()?;
                Some(Event::OverlayIcons { icons })
            }
            ["overlays", fields @ ..] => {
                let (pairs, []) = fields.as_chunks::<2>() else {
                    return None;
                };
                let pair = |[overlay, path]: &[&str; 2]| {
                    let overlay = match *overlay {
                        "-" => None,
                        number => Some(number.parse::<usize>().ok()?),
                    };
                    Some((path.to_string(), overlay))
                };
                let found = pairs.iter().map(pair).collect::<Option<Vec<_>>>()?;
                Some(Event::Overlays { found })
            }
            ["phones", names @ ..] => {
                Some(Event::Phones { names: names.iter().map(|name| name.to_string()).collect() })
            }
            ["folder", fields @ ..] => {
                let (entries, []) = fields.as_chunks::<4>() else {
                    return None;
                };
                let entries = entries.iter().map(decode_entry).collect::<Option<Vec<_>>>()?;
                Some(Event::PhoneFolder { entries })
            }
            ["folder-failed", is_missing] => {
                Some(Event::PhoneFailed { is_missing: is_missing.parse().ok()? })
            }
            ["failed", reason] => Some(Event::Failed(reason.to_string())),
            _ => None,
        }
    }
}

fn is_safe(path: &str) -> bool {
    (!path.is_empty()) && (!path.contains(['\t', '\r', '\n']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_survive_a_round_trip() {
        let requests = [
            Request::ShowMenu {
                x: -5,
                y: 700,
                paths: vec![r"H:\café\a b.txt".to_string(), r"H:\café\c".to_string()],
            },
            Request::ShowFolderMenu { x: 1, y: 2, path: r"C:\".to_string() },
            Request::OpenWith { program: "a b.exe".to_string(), paths: vec!["x".to_string()] },
            Request::ChooseProgram { path: "x".to_string() },
            Request::Properties { paths: vec!["x".to_string(), "y".to_string()] },
            Request::Open { path: r"\\server\share\x".to_string() },
            Request::FindOverlays { paths: vec!["x".to_string(), "y".to_string()] },
            Request::FindPhones,
            Request::ReadPhone { place: r"phone:P\a b".to_string() },
            Request::Crash,
            Request::Hang,
        ];
        for request in requests {
            assert_eq!(Request::decode(&request.encode().unwrap()), Some(request));
        }
    }

    #[test]
    fn events_survive_a_round_trip() {
        let events = [
            Event::Ready,
            Event::MenuShown(Duration::from_micros(12_345)),
            Event::MenuClosed,
            Event::Failed("not found".to_string()),
            Event::OverlayIcons { icons: vec![] },
            Event::OverlayIcons { icons: vec![(r"C:\a b.ico".to_string(), -3)] },
            Event::Overlays { found: vec![("x".to_string(), None), ("y".to_string(), Some(2))] },
            Event::Phones { names: vec!["Pixel".to_string(), "A b".to_string()] },
            Event::PhoneFolder { entries: vec![] },
            Event::PhoneFolder {
                entries: vec![
                    Entry { name: "DCIM".to_string(), is_folder: true, ..Entry::default() },
                    Entry {
                        name: "a b.jpg".to_string(),
                        size: 5_000_000_000,
                        modified: Some(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
                        hidden: true,
                        ..Entry::default()
                    },
                ],
            },
            Event::PhoneFailed { is_missing: true },
        ];
        for event in events {
            assert_eq!(Event::decode(&event.encode()), Some(event));
        }
    }

    #[test]
    fn unsafe_paths_and_malformed_lines_are_refused() {
        assert_eq!(Request::Open { path: "a\nmenu".to_string() }.encode(), None);
        assert_eq!(Request::Open { path: String::new() }.encode(), None);
        assert_eq!(Request::Properties { paths: vec![] }.encode(), None);
        for line in ["", "menu\t1\t2", "menu\t1\t2\ta\t", "menu\tx\t2\tC:\\", "open\t", "unknown"] {
            assert_eq!(Request::decode(line), None, "{line:?}");
        }
        assert_eq!(Event::Failed("a\tb\nc".to_string()).encode(), "failed\ta b c");
    }
}
