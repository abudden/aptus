//! Copying, moving and deleting files, and undoing it.
//!
//! The work is done by a separate process, which is sent an [`Operation`] and
//! replies with an [`Outcome`].  Both travel as lines of text, with fields
//! separated by tabs, which Windows does not allow in names.

use crate::location::Location;
use crate::system::System;

/// A path before and after an operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub from: String,
    pub to: String,
}

/// Something to be done to files or folders, given by their paths, or by the
/// text of their locations if they are on a phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    /// Copies into a folder.
    Copy { items: Vec<String>, folder: String },
    /// Moves into a folder.
    Move { items: Vec<String>, folder: String },
    /// Moves to the Recycle Bin.
    Recycle { items: Vec<String> },
    /// Deletes permanently.  Nothing asks again after this has been sent.
    Delete { items: Vec<String> },
    /// Moves each item back to an exact path, when undoing.
    Restore { changes: Vec<Change> },
}

/// How an operation went.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// What was actually changed, even if the rest failed or was cancelled.
    pub changes: Vec<Change>,
    /// Why it failed.  Cancelling is not a failure.
    pub failure: Option<String>,
}

const END: &str = "end";

/// Joins fields into lines, or returns `None` if any would break the format.
fn encode(lines: &[Vec<&str>]) -> Option<String> {
    let is_safe = |field: &&str| (!field.is_empty()) && (!field.contains(['\t', '\r', '\n']));
    if !lines.iter().flatten().all(is_safe) {
        return None;
    }
    let mut text = String::new();
    for line in lines {
        text.push_str(&line.join("\t"));
        text.push('\n');
    }
    text.push_str(END);
    text.push('\n');
    Some(text)
}

impl Operation {
    pub fn encode(&self) -> Option<String> {
        let with_items = |head: Vec<&'static str>, items: &[String]| {
            let mut lines: Vec<Vec<String>> = vec![head.into_iter().map(str::to_string).collect()];
            lines.extend(items.iter().map(|item| vec!["item".to_string(), item.clone()]));
            lines
        };
        let mut lines = match self {
            Operation::Copy { items, .. } => with_items(vec!["copy"], items),
            Operation::Move { items, .. } => with_items(vec!["move"], items),
            Operation::Recycle { items } => with_items(vec!["recycle"], items),
            Operation::Delete { items } => with_items(vec!["delete"], items),
            Operation::Restore { .. } => with_items(vec!["restore"], &[]),
        };
        match self {
            Operation::Copy { folder, .. } | Operation::Move { folder, .. } => {
                lines[0].push(folder.clone());
            }
            Operation::Restore { changes } => lines.extend(
                changes
                    .iter()
                    .map(|change| vec!["change".into(), change.from.clone(), change.to.clone()]),
            ),
            _ => {}
        }
        let lines: Vec<Vec<&str>> =
            lines.iter().map(|line| line.iter().map(String::as_str).collect()).collect();
        encode(&lines)
    }

    /// Decodes the lines of an operation.  Anything unexpected, or a missing
    /// end, gives `None`: a request cut short must not be carried out.
    pub fn decode(lines: &[String]) -> Option<Operation> {
        let (first, rest) = lines.split_first()?;
        let (last, body) = rest.split_last()?;
        if last != END {
            return None;
        }
        let items = || -> Option<Vec<String>> {
            let items: Option<Vec<String>> =
                body.iter().map(|line| line.strip_prefix("item\t").map(str::to_string)).collect();
            items.filter(|items| !items.is_empty())
        };
        let fields: Vec<&str> = first.split('\t').collect();
        match fields.as_slice() {
            ["copy", folder] => {
                Some(Operation::Copy { items: items()?, folder: folder.to_string() })
            }
            ["move", folder] => {
                Some(Operation::Move { items: items()?, folder: folder.to_string() })
            }
            ["recycle"] => Some(Operation::Recycle { items: items()? }),
            ["delete"] => Some(Operation::Delete { items: items()? }),
            ["restore"] => {
                let changes: Option<Vec<Change>> =
                    body.iter().map(|line| decode_change(line)).collect();
                Some(Operation::Restore { changes: changes? })
            }
            _ => None,
        }
    }

    /// The folders whose contents this may change.
    pub fn folders(&self) -> Vec<Location> {
        let parent = |path: &String| Location::from_text(path).parent();
        let mut folders: Vec<Location> = match self {
            Operation::Copy { folder, .. } => vec![Location::from_text(folder)],
            Operation::Move { items, folder } => {
                items.iter().filter_map(parent).chain([Location::from_text(folder)]).collect()
            }
            Operation::Recycle { items } | Operation::Delete { items } => {
                items.iter().filter_map(parent).collect()
            }
            Operation::Restore { changes } => {
                let paths = changes.iter().flat_map(|change| [&change.from, &change.to]);
                paths.filter_map(parent).collect()
            }
        };
        folders.sort();
        folders.dedup();
        folders
    }
}

fn decode_change(line: &str) -> Option<Change> {
    match line.split('\t').collect::<Vec<_>>().as_slice() {
        ["change", from, to] => Some(Change { from: from.to_string(), to: to.to_string() }),
        _ => None,
    }
}

impl Outcome {
    pub fn encode(&self) -> String {
        let failure = self.failure.as_ref().map(|text| text.replace(['\t', '\r', '\n'], " "));
        let mut lines: Vec<Vec<&str>> = self
            .changes
            .iter()
            .map(|change| vec!["change", change.from.as_str(), change.to.as_str()])
            // An item whose new path is unknown cannot be undone, so leave it
            // out rather than spoil the rest.
            .filter(|line| encode(std::slice::from_ref(line)).is_some())
            .collect();
        if let Some(failure) = failure.as_deref().filter(|text| !text.is_empty()) {
            lines.push(vec!["failed", failure]);
        }
        encode(&lines).unwrap_or_default()
    }

    pub fn decode(lines: &[String]) -> Outcome {
        Outcome {
            changes: lines.iter().filter_map(|line| decode_change(line)).collect(),
            failure: lines
                .iter()
                .find_map(|line| line.strip_prefix("failed\t").map(str::to_string)),
        }
    }
}

/// Something that has been done and can be undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    Created { path: String },
    Renamed(Change),
    Copied(Vec<Change>),
    Moved(Vec<Change>),
    Recycled(Vec<Change>),
}

/// What is needed to undo something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Undo {
    Rename(Change),
    Operate(Operation),
}

impl Done {
    /// Works out what can be undone after an operation, if anything.
    pub fn after(operation: &Operation, outcome: &Outcome) -> Option<Done> {
        let changes = outcome.changes.clone();
        // Nothing on a phone can be recycled, and undoing never deletes.
        let is_on_phone =
            changes.iter().any(|change| Location::from_text(&change.to).is_on_phone());
        if changes.is_empty() || is_on_phone {
            return None;
        }
        match operation {
            Operation::Copy { .. } => Some(Done::Copied(changes)),
            Operation::Move { .. } => Some(Done::Moved(changes)),
            Operation::Recycle { .. } => Some(Done::Recycled(changes)),
            // Gone for good, or already an undo.
            Operation::Delete { .. } | Operation::Restore { .. } => None,
        }
    }

    pub fn undo(self) -> Undo {
        let reversed = |changes: Vec<Change>| {
            let reverse = |change: Change| Change { from: change.to, to: change.from };
            // Last first, in case one depended on another.
            let changes = changes.into_iter().rev().map(reverse).collect();
            Undo::Operate(Operation::Restore { changes })
        };
        match self {
            // Recycling rather than deleting means that undoing is itself safe.
            Done::Created { path } => Undo::Operate(Operation::Recycle { items: vec![path] }),
            Done::Copied(changes) => {
                let items = changes.into_iter().map(|change| change.to).collect();
                Undo::Operate(Operation::Recycle { items })
            }
            Done::Renamed(Change { from, to }) => Undo::Rename(Change { from: to, to: from }),
            Done::Moved(changes) | Done::Recycled(changes) => reversed(changes),
        }
    }
}

/// What dropping or pasting files should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Copy,
    Move,
}

/// Chooses what a drop does, following Windows' own rules: move within a
/// drive, copy between drives, with Ctrl to copy and Shift to move.
///
/// `drive` says which drive something is on.  Returns `None` if it makes no
/// sense, such as a folder into itself.
pub fn drop_effect(
    items: &[Location],
    folder: &Location,
    control: bool,
    shift: bool,
    drive: &dyn Fn(&Location) -> String,
) -> Option<Effect> {
    let is_from_phone = items.iter().any(Location::is_on_phone);
    if items.is_empty() || (*folder == Location::ThisPc) {
        return None;
    }
    if is_from_phone || folder.is_on_phone() {
        // Windows cannot copy from one place on a phone to another.  Moving is
        // not offered, as a lost connection part of the way could lose files.
        return (is_from_phone != folder.is_on_phone()).then_some(Effect::Copy);
    }
    if items.iter().any(|item| folder.is_within(item)) {
        return None;
    }
    let is_same_drive = items.iter().all(|item| drive(item) == drive(folder));
    let effect = match (control, shift) {
        (true, false) => Effect::Copy,
        (false, true) => Effect::Move,
        _ if is_same_drive => Effect::Move,
        _ => Effect::Copy,
    };
    // Moving something to where it already is would do nothing.
    let is_already_there = items.iter().all(|item| item.parent().as_ref() == Some(folder));
    ((effect == Effect::Copy) || (!is_already_there)).then_some(effect)
}

/// Why a name cannot be used for a file or folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadName {
    Empty,
    /// It contains a letter with a special meaning.
    Letter(char),
    /// It ends with a dot or space, which Windows would silently remove.
    Ending,
}

/// Checks a name typed by the user.  Windows itself refuses the few reserved
/// names, such as `CON`, that are not checked here.
pub fn check_name(name: &str, system: System) -> Result<(), BadName> {
    if name.trim().is_empty() {
        return Err(BadName::Empty);
    }
    if system == System::Linux {
        // Linux would also allow new lines and the like, but they are only ever
        // pasted by mistake.
        let is_bad = |letter: &char| (*letter == '/') || letter.is_control();
        return match name.chars().find(is_bad) {
            Some(letter) => Err(BadName::Letter(letter)),
            // These mean this folder, and the one above.
            None if matches!(name, "." | "..") => Err(BadName::Ending),
            None => Ok(()),
        };
    }
    let is_bad = |letter: &char| (*letter < ' ') || r#"\/:*?"<>|"#.contains(*letter);
    if let Some(letter) = name.chars().find(is_bad) {
        return Err(BadName::Letter(letter));
    }
    if name.ends_with(['.', ' ']) {
        return Err(BadName::Ending);
    }
    Ok(())
}

/// Adds a number to a name that is taken: `name.txt`, `name (2).txt`, …
pub fn numbered_name(name: &str, number: u32, is_folder: bool) -> String {
    if number <= 1 {
        return name.to_string();
    }
    match name.rfind('.').filter(|dot| (*dot > 0) && (!is_folder)) {
        Some(dot) => format!("{} ({number}){}", &name[..dot], &name[dot..]),
        None => format!("{name} ({number})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(from: &str, to: &str) -> Change {
        Change { from: from.to_string(), to: to.to_string() }
    }

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_string).collect()
    }

    #[test]
    fn phones_only_copy_and_are_never_undone() {
        let (file, photo) = (Location::path(r"C:\a.txt"), Location::from_text(r"phone:P\S\a.jpg"));
        let (disk, storage) = (Location::path(r"C:\b"), Location::from_text(r"phone:P\S"));
        let effect = |item: &Location, folder: &Location, shift: bool| {
            drop_effect(std::slice::from_ref(item), folder, false, shift, &Location::root)
        };
        assert_eq!(effect(&file, &storage, true), Some(Effect::Copy));
        assert_eq!(effect(&photo, &disk, true), Some(Effect::Copy));
        assert_eq!(effect(&photo, &storage.child("other"), false), None);
        let operation =
            Operation::Copy { items: vec![file.text().into()], folder: storage.text().into() };
        assert_eq!(
            Operation::decode(&lines(&operation.encode().unwrap())),
            Some(operation.clone())
        );
        let change = Change { from: file.text().into(), to: storage.child("a.txt").text().into() };
        let outcome = Outcome { changes: vec![change], failure: None };
        assert_eq!(Done::after(&operation, &outcome), None);
    }

    #[test]
    fn operations_survive_encoding() {
        let items = vec![r"C:\a é".to_string(), r"C:\b".to_string()];
        let folder = r"H:\x".to_string();
        for operation in [
            Operation::Copy { items: items.clone(), folder: folder.clone() },
            Operation::Move { items: items.clone(), folder },
            Operation::Recycle { items: items.clone() },
            Operation::Delete { items },
            Operation::Restore { changes: vec![change(r"C:\a", r"C:\b")] },
        ] {
            let text = operation.encode().unwrap();
            assert_eq!(Operation::decode(&lines(&text)), Some(operation));
        }
    }

    #[test]
    fn incomplete_operations_are_refused() {
        let items = vec![r"C:\a".to_string(), r"C:\b".to_string()];
        let text = lines(&Operation::Delete { items }.encode().unwrap());
        for length in 0..text.len() {
            assert_eq!(Operation::decode(&text[..length]), None, "{length} lines");
        }
        assert_eq!(Operation::decode(&lines("delete\nend")), None);
        assert_eq!(Operation::decode(&lines("delete\nnonsense\nend")), None);
        // A name that could be mistaken for the end of the message.
        let items = vec!["C:\\a\nend".to_string()];
        assert_eq!(Operation::Delete { items }.encode(), None);
    }

    #[test]
    fn outcomes_survive_encoding() {
        let outcome = Outcome {
            changes: vec![change(r"C:\a", r"C:\b")],
            failure: Some("Access denied".to_string()),
        };
        assert_eq!(Outcome::decode(&lines(&outcome.encode())), outcome);
        let empty = Outcome::default();
        assert_eq!(Outcome::decode(&lines(&empty.encode())), empty);
        // Unknown new paths do not affect the others.
        let outcome = Outcome { changes: vec![change("a", ""), change("b", "c")], failure: None };
        assert_eq!(Outcome::decode(&lines(&outcome.encode())).changes, [change("b", "c")]);
    }

    #[test]
    fn undoing() {
        let changes = vec![change(r"C:\a", r"D:\a"), change(r"C:\b", r"D:\b (2)")];
        let back = vec![change(r"D:\b (2)", r"C:\b"), change(r"D:\a", r"C:\a")];
        let restore = Undo::Operate(Operation::Restore { changes: back });
        assert_eq!(Done::Moved(changes.clone()).undo(), restore);
        assert_eq!(Done::Recycled(changes.clone()).undo(), restore);
        let copies = vec![r"D:\a".to_string(), r"D:\b (2)".to_string()];
        let recycle = Undo::Operate(Operation::Recycle { items: copies });
        assert_eq!(Done::Copied(changes).undo(), recycle);
        assert_eq!(Done::Renamed(change("a", "b")).undo(), Undo::Rename(change("b", "a")));
    }

    #[test]
    fn only_what_happened_can_be_undone() {
        let operation = Operation::Recycle { items: vec!["a".into(), "b".into()] };
        let mut outcome = Outcome { changes: vec![change("a", "bin")], failure: None };
        assert_eq!(
            Done::after(&operation, &outcome),
            Some(Done::Recycled(vec![change("a", "bin")]))
        );
        outcome.changes.clear();
        assert_eq!(Done::after(&operation, &outcome), None);
        let outcome = Outcome { changes: vec![change("a", "a")], failure: None };
        assert_eq!(Done::after(&Operation::Delete { items: vec!["a".into()] }, &outcome), None);
    }

    #[test]
    fn choosing_between_copying_and_moving() {
        let at = |path: &str| Location::path(path);
        let items = [at(r"C:\a\file"), at(r"C:\a\folder")];
        let effect = |folder: &str, control: bool, shift: bool| {
            drop_effect(&items, &at(folder), control, shift, &Location::root)
        };
        assert_eq!(effect(r"C:\b", false, false), Some(Effect::Move));
        assert_eq!(effect(r"H:\b", false, false), Some(Effect::Copy));
        assert_eq!(effect(r"C:\b", true, false), Some(Effect::Copy));
        assert_eq!(effect(r"H:\b", false, true), Some(Effect::Move));
        // Where they are already: copying makes duplicates.
        assert_eq!(effect(r"C:\a", false, false), None);
        assert_eq!(effect(r"C:\a", true, false), Some(Effect::Copy));
        // A folder into itself, or into something inside it.
        assert_eq!(effect(r"C:\a\folder", true, false), None);
        assert_eq!(effect(r"C:\a\folder\inside", false, false), None);
        assert_eq!(drop_effect(&items, &Location::ThisPc, false, false, &Location::root), None);
    }

    #[test]
    fn names() {
        let check_name = |name: &str| super::check_name(name, System::Windows);
        assert_eq!(check_name("file.txt"), Ok(()));
        assert_eq!(check_name(".gitignore"), Ok(()));
        assert_eq!(check_name(" "), Err(BadName::Empty));
        assert_eq!(check_name("a/b"), Err(BadName::Letter('/')));
        assert_eq!(check_name("a."), Err(BadName::Ending));
        let check_name = |name: &str| super::check_name(name, System::Linux);
        assert_eq!(check_name("What? a:b."), Ok(()));
        assert_eq!(check_name("a/b"), Err(BadName::Letter('/')));
        assert_eq!(check_name("a\nb"), Err(BadName::Letter('\n')));
        assert_eq!(check_name(".."), Err(BadName::Ending));
        assert_eq!(numbered_name("New.txt", 1, false), "New.txt");
        assert_eq!(numbered_name("New.txt", 2, false), "New (2).txt");
        assert_eq!(numbered_name("v1.2", 3, true), "v1.2 (3)");
    }

    #[test]
    fn affected_folders() {
        let items = vec![r"C:\a\x".to_string(), r"C:\a\y".to_string()];
        let operation = Operation::Move { items, folder: r"D:\b".to_string() };
        assert_eq!(operation.folders(), [Location::path(r"C:\a"), Location::path(r"D:\b")]);
    }
}
