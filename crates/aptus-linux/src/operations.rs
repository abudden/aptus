//! Changes to files: what the user asks for, and what happens afterwards.
//!
//! The work itself is in `change.rs`, on a thread for each operation.

use aptus_core::file_list::Entry;
use aptus_core::format;
use aptus_core::i18n::Text;
use aptus_core::linux_files;
use aptus_core::linux_path;
use aptus_core::location::Location;
use aptus_core::operation::{
    check_name, drop_effect, BadName, Change, Done, Effect, Operation, Outcome, Undo,
};
use aptus_core::system::System;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::app::{say, say_with, send, App, Event};
use crate::bridge::ffi;
use crate::change::{self, Answer, Choice, Progress, Question, Version};
use crate::files::{self, path_of, text_of};

/// How many operations can be undone.
const MAXIMUM_UNDO: usize = 50;
/// How long an operation can take before its progress is shown.
const PATIENCE: Duration = Duration::from_millis(700);
/// How often to update the progress.
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);

/// What a background thread reports when a change has been made.
pub enum Finished {
    Operation {
        number: i32,
        operation: Operation,
        outcome: Outcome,
        /// Undoing something cannot itself be undone.
        is_undo: bool,
        /// Whether the clipboard should be emptied, having been cut from.
        was_cut: bool,
    },
    Renamed {
        change: Change,
        result: io::Result<()>,
        is_undo: bool,
    },
    Created {
        result: io::Result<String>,
        /// Whether to let the user name it straight away.
        rename: bool,
    },
    /// Whether the chosen items could be brought back from the wastebasket.
    Checked {
        items: Vec<Location>,
        has_bin: bool,
        is_from_tree: bool,
    },
    /// The names of two files are the same.
    Conflict {
        question: Question,
        reply: Sender<Answer>,
    },
    /// The text of a Properties window has been worked out further.
    Described {
        number: i32,
        text: String,
        is_wanted: Arc<AtomicBool>,
    },
}

/// Something that is to be selected as soon as it appears in the list.
#[derive(Clone, Debug)]
struct Awaited {
    folder: Location,
    names: Vec<String>,
    /// Whether to let the user type a new name for it straight away.
    rename: bool,
}

/// An operation that has not finished.
struct Running {
    title: String,
    started: Instant,
    progress: Arc<Progress>,
}

/// What to do when a question is answered.
enum Waiting {
    /// Carry this out if the answer is yes.
    Operation(Operation),
    /// The flag is whether replacing was offered.
    Conflict(Sender<Answer>, bool),
}

/// The state of all changes to files.
#[derive(Default)]
pub struct Operations {
    done: Vec<Done>,
    running: HashMap<i32, Running>,
    waiting: HashMap<i32, Waiting>,
    awaited: Option<Awaited>,
    /// The file or folder being renamed.
    renaming: Option<Location>,
    /// Files being dragged over the window.
    dragged: Vec<Location>,
    /// Files that were cut and not yet pasted, which are shown faintly.
    pub cut: HashSet<Location>,
    /// The last number given to an operation, question or window.
    last_number: i32,
}

impl Operations {
    fn next_number(&mut self) -> i32 {
        self.last_number += 1;
        self.last_number
    }

    pub fn is_busy(&self) -> bool {
        !self.running.is_empty()
    }

    /// Whether the user is typing a new name.
    pub fn is_renaming(&self) -> bool {
        self.renaming.is_some()
    }

    /// The number of the question on screen, for the self-test.
    pub fn question(&self) -> Option<i32> {
        self.waiting.keys().max().copied()
    }
}

/// The paths of some places, as they are given to an operation.
fn texts_of(locations: &[Location]) -> Vec<String> {
    locations.iter().filter_map(Location::as_path).map(str::to_string).collect()
}

impl App {
    /// Runs an operation on a thread of its own.
    pub fn operate(&mut self, operation: Operation, is_undo: bool, was_cut: bool) {
        let number = self.operations.next_number();
        let title = match operation {
            _ if is_undo => Text::ProgressUndoing,
            Operation::Copy { .. } => Text::ProgressCopying,
            Operation::Move { .. } => Text::ProgressMoving,
            _ => Text::ProgressDeleting,
        };
        let progress = Arc::new(Progress::default());
        let running =
            Running { title: say(title), started: Instant::now(), progress: progress.clone() };
        self.operations.running.insert(number, running);
        let (mounts, time) = (self.io.mounts(), ffi::local_time());
        std::thread::spawn(move || {
            let mut ask = |question| {
                let (reply, answers) = channel();
                send(Event::Finished(Finished::Conflict { question, reply }));
                // If nobody can answer, change nothing.
                answers.recv().unwrap_or((Choice::Cancel, true))
            };
            let outcome = change::perform(&operation, &progress, &mut ask, &mounts, &time);
            let finished = Finished::Operation { number, operation, outcome, is_undo, was_cut };
            send(Event::Finished(finished));
        });
    }

    /// Shows the result of a change, and remembers how to undo it.
    pub fn change_finished(&mut self, finished: Finished) {
        match finished {
            Finished::Operation { number, operation, outcome, is_undo, was_cut } => {
                self.operations.running.remove(&number);
                ffi::hide_progress(number);
                for folder in operation.folders() {
                    self.folder_changed(&folder);
                }
                if let Some(reason) = &outcome.failure {
                    self.tell_failure(reason);
                }
                if was_cut && outcome.failure.is_none() && (!outcome.changes.is_empty()) {
                    ffi::clear_clipboard();
                }
                let folder = match &operation {
                    Operation::Copy { folder, .. } | Operation::Move { folder, .. } => {
                        Some(Location::from_text(folder))
                    }
                    _ => None,
                };
                if let Some(folder) = folder {
                    // Files that went into a folder that was already there are
                    // not in this one.
                    let name = |change: &Change| {
                        let place = Location::from_text(&change.to);
                        let is_here = place.parent().as_ref() == Some(&folder);
                        place.name().filter(|_| is_here).map(str::to_string)
                    };
                    let names = outcome.changes.iter().filter_map(name).collect();
                    self.await_items(Awaited { folder, names, rename: false });
                }
                if !is_undo {
                    self.remember_done(Done::after(&operation, &outcome));
                }
                self.stop_if_closed();
            }
            Finished::Renamed { change, result, is_undo } => match result {
                Ok(()) => {
                    let (from, to) =
                        (Location::path(change.from.as_str()), Location::path(change.to.as_str()));
                    // Tabs inside a renamed folder follow it.
                    self.bookmarks.relocate(&from, &to);
                    self.change(|session| session.relocate(&from, &to));
                    self.select_when_shown(&to, false);
                    if !is_undo {
                        self.remember_done(Some(Done::Renamed(change)));
                    }
                }
                Err(error) => self.tell_failure(&change::describe(&error)),
            },
            Finished::Created { result, rename } => match result {
                Ok(path) => {
                    self.select_when_shown(&Location::path(path.as_str()), rename);
                    self.remember_done(Some(Done::Created { path }));
                }
                Err(error) => self.tell_failure(&change::describe(&error)),
            },
            Finished::Checked { items, has_bin, is_from_tree } => {
                let paths = texts_of(&items);
                if !has_bin {
                    self.ask_to_delete(&items, true);
                } else if is_from_tree {
                    // It is easy to forget that a folder in the tree has the
                    // keyboard.
                    let question =
                        self.describe(&items, Text::ConfirmRecycleOne, Text::ConfirmRecycleOne);
                    self.confirm(&question, Operation::Recycle { items: paths });
                } else {
                    self.operate(Operation::Recycle { items: paths }, false, false);
                }
            }
            Finished::Conflict { question, reply } => self.ask_about_conflict(&question, reply),
            Finished::Described { number, text, is_wanted } => {
                if !ffi::update_report(number, &text) {
                    is_wanted.store(false, Ordering::Relaxed);
                }
            }
        }
    }

    /// Shows a folder again after Aptus itself has changed it.
    fn folder_changed(&mut self, folder: &Location) {
        if !self.listings.is_unknown(folder) {
            self.read(folder);
        }
    }

    fn select_when_shown(&mut self, place: &Location, rename: bool) {
        if let (Some(folder), Some(name)) = (place.parent(), place.name()) {
            let names = vec![name.to_string()];
            self.folder_changed(&folder);
            self.await_items(Awaited { folder, names, rename });
        }
    }

    fn tell_failure(&mut self, reason: &str) {
        files::log(&format!("A change to files failed: {reason}"));
        self.tell(say_with(Text::StatusChangeFailed, &[("reason", reason)]));
    }

    fn remember_done(&mut self, done: Option<Done>) {
        let all = &mut self.operations.done;
        all.extend(done);
        let excess = all.len().saturating_sub(MAXIMUM_UNDO);
        all.drain(..excess);
    }

    /// The name of the command that undoes the last change, if there is one.
    pub fn undo_text(&self) -> Option<Text> {
        self.operations.done.last().map(|done| match done {
            Done::Created { .. } => Text::UndoCreate,
            Done::Renamed(_) => Text::UndoRename,
            Done::Copied(_) => Text::UndoCopy,
            Done::Moved(_) => Text::UndoMove,
            Done::Recycled(_) => Text::UndoDelete,
        })
    }

    pub fn undo(&mut self) {
        match self.operations.done.pop().map(Done::undo) {
            Some(Undo::Operate(operation)) => self.operate(operation, true, false),
            Some(Undo::Rename(change)) => self.rename(change, true),
            None => {}
        }
    }

    // ----- Progress -----

    /// Shows how far each operation has got, if it is taking long.
    pub fn show_progress(&self) {
        let mut questions = self.operations.waiting.values();
        if questions.any(|waiting| matches!(waiting, Waiting::Conflict(..))) {
            // It would cover the question, which has to be answered first.
            return;
        }
        for (number, running) in &self.operations.running {
            if running.started.elapsed() >= PATIENCE {
                let name = linux_path::shown(&running.progress.name());
                let permille = running.progress.permille();
                ffi::show_progress(*number, &running.title, &name, permille);
            }
        }
    }

    pub fn cancel_operation(&self, number: i32) {
        if let Some(running) = self.operations.running.get(&number) {
            running.progress.is_cancelled.store(true, Ordering::Relaxed);
        }
    }

    // ----- Questions -----

    fn confirm(&mut self, question: &str, operation: Operation) {
        let number = self.operations.next_number();
        self.operations.waiting.insert(number, Waiting::Operation(operation));
        let buttons = [say(Text::ButtonYes), say(Text::ButtonNo)];
        ffi::ask(number, &say(Text::ConfirmTitle), question, &buttons, "");
    }

    fn ask_about_conflict(&mut self, question: &Question, reply: Sender<Answer>) {
        let number = self.operations.next_number();
        self.operations.waiting.insert(number, Waiting::Conflict(reply, question.can_replace));
        let describe = |version: &Version| {
            let time = version.modified.map(time_text).unwrap_or_default();
            let size =
                if version.is_folder { say(Text::TypeFolder) } else { format::size(version.size) };
            format!("{size}, {time}")
        };
        let name = linux_path::shown(&question.name);
        let text = [
            say_with(Text::ConflictTaken, &[("name", &name)]),
            String::new(),
            say_with(Text::ConflictNew, &[("details", &describe(&question.new))]),
            say_with(Text::ConflictExisting, &[("details", &describe(&question.existing))]),
        ];
        let buttons: Vec<String> =
            conflict_buttons(question.can_replace).into_iter().map(|(text, _)| say(text)).collect();
        let (title, for_all) = (say(Text::ConfirmTitle), say(Text::ConflictForAll));
        ffi::ask(number, &title, &text.join("\n"), &buttons, &for_all);
    }

    /// The user has pressed a button, or closed the question, which counts as
    /// the last one.
    pub fn question_answered(&mut self, number: i32, button: usize, is_for_all: bool) {
        match self.operations.waiting.remove(&number) {
            Some(Waiting::Operation(operation)) if button == 0 => {
                self.operate(operation, false, false);
            }
            Some(Waiting::Conflict(reply, can_replace)) => {
                let buttons = conflict_buttons(can_replace);
                let choice = buttons.get(button).map_or(Choice::Cancel, |(_, choice)| *choice);
                let _ = reply.send((choice, is_for_all));
            }
            _ => {}
        }
    }

    // ----- The clipboard -----

    pub fn copy_selection(&mut self, is_cut: bool) {
        let items: Vec<Location> =
            self.selection().into_iter().map(|(location, _)| location).collect();
        let paths = texts_of(&items);
        if paths.is_empty() {
            return;
        }
        let effect = if is_cut { Effect::Move } else { Effect::Copy };
        ffi::copy_files(
            &linux_files::uri_list(&paths),
            &linux_files::clipboard_text(&paths, effect),
            &paths.iter().map(|path| linux_path::shown(path)).collect::<Vec<String>>().join("\n"),
            is_cut,
        );
        self.operations.cut = if is_cut { items.into_iter().collect() } else { HashSet::new() };
        self.refresh_cut();
    }

    /// Something else is on the clipboard now.
    pub fn clipboard_changed(&mut self) {
        if !self.operations.cut.is_empty() {
            self.operations.cut.clear();
            self.refresh_cut();
        }
    }

    pub fn copy_as_path(&self) {
        let selection = self.selection();
        let places = if selection.is_empty() {
            vec![self.location()]
        } else {
            selection.into_iter().map(|(location, _)| location).collect()
        };
        ffi::copy_text(&texts_of(&places).join("\n"));
    }

    pub fn paste_into(&mut self, folder: &Location) {
        let (paths, effect) = linux_files::read_files(&ffi::clipboard_files());
        let items: Vec<Location> = paths.into_iter().map(Location::Path).collect();
        self.transfer(&items, folder, effect, effect == Effect::Move);
    }

    /// Copies or moves files into a folder.
    fn transfer(&mut self, items: &[Location], folder: &Location, effect: Effect, was_cut: bool) {
        let Some(folder) = folder.as_path().map(str::to_string) else {
            return;
        };
        let items = texts_of(items);
        if items.is_empty() {
            return;
        }
        let operation = match effect {
            Effect::Copy => Operation::Copy { items, folder },
            Effect::Move => Operation::Move { items, folder },
        };
        self.operate(operation, false, was_cut);
    }

    // ----- Dragging -----

    /// The selected files, for dragging out of the list.
    pub fn dragged_files(&self) -> String {
        let items: Vec<Location> =
            self.selection().into_iter().map(|(location, _)| location).collect();
        let is_drive = |item: &Location| item.parent() == Some(Location::ThisPc);
        if items.iter().any(is_drive) {
            return String::new();
        }
        linux_files::uri_list(&texts_of(&items))
    }

    pub fn drag_started(&mut self, uris: &str) {
        let (paths, _) = linux_files::read_files(uris);
        self.operations.dragged = paths.into_iter().map(Location::Path).collect();
    }

    /// What dropping the files on a folder would do.
    pub fn drag_effect(&self, folder: &Location, control: bool, shift: bool) -> Option<Effect> {
        let drive = |place: &Location| self.io.root_of(place);
        drop_effect(&self.operations.dragged, folder, control, shift, &drive)
    }

    pub fn dropped(&mut self, folder: &Location, effect: Effect) {
        let items = std::mem::take(&mut self.operations.dragged);
        self.transfer(&items, folder, effect, false);
    }

    // ----- Deleting -----

    /// Names what is about to be deleted, in the way that suits its number.
    fn describe(&self, items: &[Location], one: Text, many: Text) -> String {
        match items {
            [item] => say_with(one, &[("name", &self.short_name(item))]),
            _ => say_with(many, &[("count", &format::count(items.len() as u64))]),
        }
    }

    fn ask_to_delete(&mut self, items: &[Location], has_no_bin: bool) {
        let mut question = self.describe(items, Text::ConfirmDeleteOne, Text::ConfirmDeleteMany);
        if has_no_bin {
            question.push_str("\n\n");
            question.push_str(&say(Text::ConfirmNoBin));
        }
        self.confirm(&question, Operation::Delete { items: texts_of(items) });
    }

    /// Deletes the selection, asking first if it could not be brought back.
    ///
    /// The wastebasket and deleting permanently are separate commands from
    /// start to finish.  Neither looks at the Shift key once it has been
    /// chosen.
    pub fn delete_selection(&mut self, is_permanent: bool) {
        let items: Vec<Location> =
            self.selection().into_iter().map(|(location, _)| location).collect();
        if items.is_empty() || items.iter().any(|item| self.is_drive(item)) {
            return;
        }
        if is_permanent {
            self.ask_to_delete(&items, false);
            return;
        }
        let (mounts, is_from_tree) = (self.io.mounts(), self.menu_folder.is_some());
        // Looking at the drive could take time.
        std::thread::spawn(move || {
            let has_bin =
                texts_of(&items).iter().all(|path| change::has_wastebasket(path, &mounts));
            send(Event::Finished(Finished::Checked { items, has_bin, is_from_tree }));
        });
    }

    /// Whether something is the top of a drive.
    fn is_drive(&self, place: &Location) -> bool {
        (place.as_path() == Some("/")) || (self.io.root_of(place) == place.text())
    }

    // ----- New items -----

    /// Creates a folder or an empty text file in the current folder, and then
    /// lets the user name it.
    pub fn create_item(&mut self, is_folder: bool) {
        let Some(folder) = self.location().as_path().map(path_of) else {
            return;
        };
        let name = say(if is_folder { Text::NewFolderName } else { Text::NewTextFileName });
        std::thread::spawn(move || {
            // Neither of these ever replaces anything.
            let make = |path: &Path| {
                if is_folder {
                    fs::create_dir(path)
                } else {
                    fs::File::create_new(path).map(drop)
                }
            };
            let result = change::create(&folder, &name, is_folder, &make);
            send(Event::Finished(Finished::Created { result, rename: true }));
        });
    }

    /// Creates a link to each selected item, beside it.
    pub fn create_links(&mut self) {
        for (place, entry) in self.selection() {
            let (Some(target), Some(folder)) = (place.as_path(), place.parent()) else {
                continue;
            };
            let (target, folder) = (path_of(target), path_of(folder.text()));
            let name = say_with(Text::ShortcutTo, &[("name", &entry.name)]);
            std::thread::spawn(move || {
                let make = |path: &Path| std::os::unix::fs::symlink(&target, path);
                let result = change::create(&folder, &name, entry.is_folder, &make);
                send(Event::Finished(Finished::Created { result, rename: false }));
            });
        }
    }

    /// Selects some items, now if they are there and otherwise when they
    /// appear.
    fn await_items(&mut self, awaited: Awaited) {
        if !awaited.names.is_empty() {
            self.operations.awaited = Some(awaited);
            self.select_awaited();
        }
    }

    /// Selects what was waited for, if it has now appeared.
    pub fn select_awaited(&mut self) {
        let Some(awaited) = self.operations.awaited.clone() else {
            return;
        };
        if awaited.folder != self.location() {
            // The user has gone elsewhere, so leave the selection alone.
            self.operations.awaited = None;
            return;
        }
        let shown: HashSet<String> = self.shown_names().into_iter().collect();
        if !awaited.names.iter().all(|name| shown.contains(name)) {
            return;
        }
        self.operations.awaited = None;
        let names: Vec<&str> = awaited.names.iter().map(String::as_str).collect();
        self.select_names(&names);
        if awaited.rename {
            ffi::focus_list();
            self.start_renaming();
        }
    }

    // ----- Renaming -----

    /// Shows a box over the selected name, or over a folder in the tree.
    pub fn start_renaming(&mut self) {
        let selection = self.selection();
        let [(location, entry)] = selection.as_slice() else {
            return;
        };
        if self.is_drive(location) {
            return;
        }
        let name = location.name().unwrap_or_default();
        // Select the part before the extension, as that usually stays.
        let stem = match name.rfind('.').filter(|dot| (*dot > 0) && (!entry.is_folder)) {
            Some(dot) => &name[..dot],
            None => name,
        };
        let tree_place = self.menu_folder.as_ref().map_or("", |folder| folder.text());
        self.operations.renaming = Some(location.clone());
        ffi::edit_name(tree_place, name, stem.encode_utf16().count() as i32);
    }

    /// Renames to what was typed, keeping the box open if it is not allowed,
    /// unless the user has already left it.
    pub fn name_entered(&mut self, name: &str, has_left: bool) {
        let Some(location) = self.operations.renaming.clone() else {
            return;
        };
        let (Some(from), Some(folder)) = (location.as_path(), location.parent()) else {
            return;
        };
        let is_changed = (location.name() != Some(name)) && (!name.is_empty());
        if is_changed {
            if let Err(problem) = check_name(name, System::Linux) {
                let text = match problem {
                    BadName::Empty => say(Text::NameEmpty),
                    BadName::Ending => say(Text::NameEnding),
                    BadName::Letter(letter) => {
                        let letter = linux_path::shown(&letter.to_string());
                        say_with(Text::NameLetter, &[("letter", &letter)])
                    }
                };
                self.tell(text);
                if !has_left {
                    return;
                }
            } else if let Some(to) = folder.child(name).as_path() {
                self.rename(Change { from: from.to_string(), to: to.to_string() }, false);
            }
        }
        self.operations.renaming = None;
        if !has_left {
            ffi::end_editing();
        }
    }

    fn rename(&mut self, change: Change, is_undo: bool) {
        std::thread::spawn(move || {
            let result = change::rename(&path_of(&change.from), &path_of(&change.to));
            send(Event::Finished(Finished::Renamed { change, result, is_undo }));
        });
    }

    // ----- Properties -----

    /// Shows what is known about the selection, or else about the folder.
    pub fn show_properties(&mut self) {
        let mut items = self.selection();
        if items.is_empty() {
            let place = self.location();
            let name = place.name().unwrap_or_default().to_string();
            items.push((place, Entry { name, is_folder: true, ..Entry::default() }));
        }
        let paths = texts_of(&items.into_iter().map(|(place, _)| place).collect::<Vec<Location>>());
        if paths.is_empty() {
            return;
        }
        let number = self.operations.next_number();
        ffi::show_report(number, &self.command_text(aptus_core::command::Command::Properties), "");
        let is_wanted = Arc::new(AtomicBool::new(true));
        std::thread::spawn(move || describe_files(number, &paths, &is_wanted));
    }
}

fn conflict_buttons(can_replace: bool) -> Vec<(Text, Choice)> {
    let mut buttons = vec![
        (Text::ButtonReplace, Choice::Replace),
        (Text::ButtonKeepBoth, Choice::KeepBoth),
        (Text::ButtonSkip, Choice::Skip),
        (Text::ButtonCancel, Choice::Cancel),
    ];
    if !can_replace {
        buttons.remove(0);
    }
    buttons
}

fn time_text(time: std::time::SystemTime) -> String {
    let since = time.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    ffi::time_text(since.as_secs() as i64)
}

/// Works out the text of a Properties window, updating it while counting.
fn describe_files(number: i32, paths: &[String], is_wanted: &Arc<AtomicBool>) {
    /// How often to show the size so far.
    const INTERVAL: Duration = Duration::from_millis(300);
    let mut lines: Vec<(Text, String)> = Vec::new();
    if let [path] = paths {
        let full = path_of(path);
        let place = Location::path(path.as_str());
        lines.push((Text::PropertiesName, place.name().unwrap_or(path).to_string()));
        if let Some(folder) = place.parent().as_ref().and_then(Location::as_path) {
            lines.push((Text::PropertiesFolder, folder.to_string()));
        }
        if let Ok(target) = fs::read_link(&full) {
            lines.push((Text::PropertiesLink, text_of(&target)));
        }
        if let Ok(details) = fs::metadata(&full).or_else(|_| fs::symlink_metadata(&full)) {
            let kind = if details.is_dir() {
                say(Text::TypeFolder)
            } else {
                ffi::type_name(place.name().unwrap_or_default())
            };
            lines.push((Text::PropertiesType, kind));
            if let Ok(time) = details.modified() {
                lines.push((Text::PropertiesModified, time_text(time)));
            }
            lines.push((Text::PropertiesAllowed, permissions_text(details.mode())));
            lines.push((Text::PropertiesOwner, owner_text(details.uid(), details.gid())));
        }
    }
    let show = |size: String| {
        let shown = lines.iter().cloned().chain([(Text::PropertiesSize, size)]);
        let text: Vec<String> = shown
            .map(|(name, value)| format!("{}\t{}", say(name), linux_path::shown(&value)))
            .collect();
        let (text, is_wanted) = (text.join("\n"), is_wanted.clone());
        send(Event::Finished(Finished::Described { number, text, is_wanted }));
    };
    show(say(Text::PropertiesCounting));
    let mut shown = Instant::now();
    let (mut size, mut count) = (0, 0);
    let mut left: Vec<std::path::PathBuf> = paths.iter().map(|path| path_of(path)).collect();
    while let Some(path) = left.pop() {
        if !is_wanted.load(Ordering::Relaxed) {
            return;
        }
        let Ok(details) = fs::symlink_metadata(&path) else {
            continue;
        };
        count += 1;
        if details.is_dir() {
            left.extend(
                fs::read_dir(&path).into_iter().flatten().flatten().map(|item| item.path()),
            );
        } else {
            size += details.len();
        }
        if shown.elapsed() >= INTERVAL {
            shown = Instant::now();
            show(format!("{} {}", size_text(size, count), say(Text::PropertiesCounting)));
        }
    }
    show(size_text(size, count));
}

fn size_text(size: u64, count: u64) -> String {
    if count <= 1 {
        return format::size(size);
    }
    let (size, count) = (format::size(size), format::count(count));
    say_with(Text::PropertiesContents, &[("size", &size), ("count", &count)])
}

/// Writes permissions in the way that `ls` does, such as `rwxr-x---`.
fn permissions_text(mode: u32) -> String {
    let letter = |position: u32| {
        let is_allowed = (mode & (0o400 >> position)) != 0;
        if is_allowed {
            ['r', 'w', 'x'][(position % 3) as usize]
        } else {
            '-'
        }
    };
    (0..9).map(letter).collect()
}

/// The names of a user and group, or their numbers if they have none here.
fn owner_text(user: u32, group: u32) -> String {
    let name = |file: &str, number: u32| {
        let text = fs::read_to_string(file).unwrap_or_default();
        let found = text.lines().find_map(|line| {
            let mut fields = line.split(':');
            let name = fields.next()?;
            (fields.nth(1)?.parse() == Ok(number)).then(|| name.to_string())
        });
        found.unwrap_or_else(|| number.to_string())
    };
    format!("{}, {}", name("/etc/passwd", user), name("/etc/group", group))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_are_written_out() {
        assert_eq!(permissions_text(0o100_750), "rwxr-x---");
        assert_eq!(permissions_text(0o604), "rw----r--");
    }
}
