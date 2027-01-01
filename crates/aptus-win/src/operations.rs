//! Changing files: the main window's side.

use aptus_core::i18n::Text;
use aptus_core::location::Location;
use aptus_core::operation::{
    check_name, numbered_name, BadName, Change, Done, Effect, Operation, Outcome, Undo,
};
use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::{App, WM_FINISHED};
use crate::clipboard;
use crate::log;
use crate::shell;
use crate::win::{pointer, send, wide, Mailbox};

/// How many operations can be undone.
const MAXIMUM_UNDO: usize = 50;

/// What a background thread posts when a change has been made.
pub enum Finished {
    Operation {
        operation: Operation,
        outcome: Outcome,
        /// Undoing something cannot itself be undone.
        is_undo: bool,
        /// Whether the clipboard should be emptied, having been cut from.
        was_cut: bool,
    },
    Renamed {
        change: Change,
        result: std::io::Result<()>,
        is_undo: bool,
    },
    Created {
        result: std::io::Result<String>,
        /// Whether to let the user name it straight away.
        rename: bool,
    },
    /// Another program was started, or could not be.
    Launched {
        program: String,
        result: std::io::Result<()>,
    },
}

/// Something that is to be selected as soon as it appears in the list.
#[derive(Clone, Debug)]
pub struct Awaited {
    pub folder: Location,
    pub names: Vec<String>,
    /// Whether to let the user type a new name for it straight away.
    pub rename: bool,
}

/// Progress of changes to files.
#[derive(Default)]
pub struct Operations {
    done: RefCell<Vec<Done>>,
    pub awaited: RefCell<Option<Awaited>>,
    /// The file or folder being renamed.
    pub renaming: RefCell<Option<Location>>,
    /// The self-test cannot press buttons, so it answers questions here, and
    /// checks how many were asked.
    pub answer: Cell<Option<bool>>,
    pub questions: Cell<u32>,
}

impl App {
    fn paths_of(locations: &[Location]) -> Vec<String> {
        locations.iter().filter_map(Location::as_path).map(str::to_string).collect()
    }

    /// Runs an operation in a process of its own.
    pub fn operate(&self, operation: Operation, is_undo: bool, was_cut: bool) {
        let mailbox = Mailbox::new(self.window.get());
        std::thread::spawn(move || {
            let outcome = run_process(&operation).unwrap_or_else(|error| Outcome {
                changes: Vec::new(),
                failure: Some(error.to_string()),
            });
            let finished = Finished::Operation { operation, outcome, is_undo, was_cut };
            mailbox.post(WM_FINISHED, finished);
        });
    }

    /// Shows the result of a change, and remembers how to undo it.
    pub fn change_finished(&self, finished: Finished) {
        match finished {
            Finished::Operation { operation, outcome, is_undo, was_cut } => {
                for folder in operation.folders() {
                    self.folder_changed(&folder);
                }
                if let Some(reason) = &outcome.failure {
                    self.tell_failure(reason);
                }
                if was_cut && outcome.failure.is_none() && (!outcome.changes.is_empty()) {
                    clipboard::clear(self.window.get());
                }
                let folder = match &operation {
                    Operation::Copy { folder, .. } | Operation::Move { folder, .. } => {
                        Some(Location::path(folder.as_str()))
                    }
                    _ => None,
                };
                if let Some(folder) = folder {
                    let name = |change: &Change| {
                        Location::path(change.to.as_str()).name().map(str::to_string)
                    };
                    let names = outcome.changes.iter().filter_map(name).collect();
                    self.await_items(Awaited { folder, names, rename: false });
                }
                if !is_undo {
                    self.remember_done(Done::after(&operation, &outcome));
                }
            }
            Finished::Renamed { change, result, is_undo } => {
                let (from, to) =
                    (Location::path(change.from.as_str()), Location::path(change.to.as_str()));
                match result {
                    Ok(()) => {
                        // Tabs inside a renamed folder follow it.
                        self.bookmarks.borrow_mut().relocate(&from, &to);
                        self.change(|session| session.relocate(&from, &to));
                        if let (Some(folder), Some(name)) = (to.parent(), to.name()) {
                            let names = vec![name.to_string()];
                            self.folder_changed(&folder);
                            self.await_items(Awaited { folder, names, rename: false });
                        }
                        if !is_undo {
                            self.remember_done(Some(Done::Renamed(change)));
                        }
                    }
                    Err(error) => self.tell_failure(&error.to_string()),
                }
            }
            Finished::Launched { program, result } => {
                if let Err(error) = result {
                    self.tell_cannot_run(&program, &error.to_string());
                }
            }
            Finished::Created { result, rename } => match result {
                Ok(path) => {
                    let location = Location::path(path.as_str());
                    if let (Some(folder), Some(name)) = (location.parent(), location.name()) {
                        let names = vec![name.to_string()];
                        self.folder_changed(&folder);
                        self.await_items(Awaited { folder, names, rename });
                    }
                    self.remember_done(Some(Done::Created { path }));
                }
                Err(error) => self.tell_failure(&error.to_string()),
            },
        }
    }

    fn tell_failure(&self, reason: &str) {
        log::write(&format!("A change to files failed: {reason}"));
        self.tell(self.translations.format(Text::StatusChangeFailed, &[("reason", reason)]));
    }

    fn remember_done(&self, done: Option<Done>) {
        let mut all = self.operations.done.borrow_mut();
        all.extend(done);
        let excess = all.len().saturating_sub(MAXIMUM_UNDO);
        all.drain(..excess);
    }

    /// The name of the command that undoes the last change, if there is one.
    pub fn undo_text(&self) -> Option<Text> {
        self.operations.done.borrow().last().map(|done| match done {
            Done::Created { .. } => Text::UndoCreate,
            Done::Renamed(_) => Text::UndoRename,
            Done::Copied(_) => Text::UndoCopy,
            Done::Moved(_) => Text::UndoMove,
            Done::Recycled(_) => Text::UndoDelete,
        })
    }

    pub fn undo(&self) {
        let done = self.operations.done.borrow_mut().pop();
        match done.map(Done::undo) {
            Some(Undo::Operate(operation)) => self.operate(operation, true, false),
            Some(Undo::Rename(change)) => self.rename(change, true),
            None => {}
        }
    }

    // ----- The clipboard -----

    pub fn copy_selection(&self, is_cut: bool) {
        let items: Vec<Location> =
            self.selection().into_iter().map(|(location, _)| location).collect();
        let paths = Self::paths_of(&items);
        if !paths.is_empty() {
            let effect = if is_cut { Effect::Move } else { Effect::Copy };
            clipboard::copy_files(self.window.get(), &paths, effect);
        }
    }

    pub fn paste_into(&self, folder: &Location) {
        if let Some((paths, effect)) = clipboard::files(self.window.get()) {
            let items: Vec<Location> = paths.into_iter().map(Location::Path).collect();
            self.transfer(&items, folder, effect, effect == Effect::Move);
        }
    }

    /// Copies or moves files into a folder.
    pub fn transfer(&self, items: &[Location], folder: &Location, effect: Effect, was_cut: bool) {
        let Some(folder) = folder.as_path().map(str::to_string) else {
            return;
        };
        let items = Self::paths_of(items);
        let operation = match effect {
            Effect::Copy => Operation::Copy { items, folder },
            Effect::Move => Operation::Move { items, folder },
        };
        self.operate(operation, false, was_cut);
    }

    // ----- Deleting -----

    /// Asks a question that has serious consequences.
    fn confirm(&self, question: &str) -> bool {
        if let Some(answer) = self.operations.answer.get() {
            self.operations.questions.set(self.operations.questions.get() + 1);
            return answer;
        }
        let title = wide(self.translations.get(Text::ConfirmTitle));
        let question = wide(question);
        let style = MB_YESNO | MB_ICONWARNING;
        // SAFETY: the texts are live and end with zeros.
        let answer = unsafe {
            MessageBoxW(Some(self.window.get()), pointer(&question), pointer(&title), style)
        };
        answer == IDYES
    }

    /// Names what is about to be deleted, in the way that suits its number.
    fn describe(&self, items: &[Location], one: Text, many: Text) -> String {
        match items {
            [item] => self.translations.format(one, &[("name", &self.short_name(item))]),
            _ => {
                let count = aptus_core::format::count(items.len() as u64);
                self.translations.format(many, &[("count", &count)])
            }
        }
    }

    /// Deletes the selection, asking first if it could not be brought back.
    ///
    /// Recycling and deleting permanently are separate commands from start to
    /// finish.  Neither looks at the Shift key once it has been chosen.
    pub fn delete_selection(&self, is_permanent: bool) {
        let items: Vec<Location> =
            self.selection().into_iter().map(|(location, _)| location).collect();
        // A whole drive can be selected in This PC, but not deleted.
        let is_drive = |item: &Location| item.parent() == Some(Location::ThisPc);
        if items.is_empty() || items.iter().any(is_drive) {
            return;
        }
        let has_bin = items.iter().all(shell::has_recycle_bin);
        let is_from_tree = self.menu_target.borrow().is_some();
        let paths = Self::paths_of(&items);
        if is_permanent || (!has_bin) {
            let mut question =
                self.describe(&items, Text::ConfirmDeleteOne, Text::ConfirmDeleteMany);
            if !is_permanent {
                question.push_str("\n\n");
                question.push_str(self.translations.get(Text::ConfirmNoBin));
            }
            if self.confirm(&question) {
                self.operate(Operation::Delete { items: paths }, false, false);
            }
            return;
        }
        // It is easy to forget that a folder in the tree has the focus.
        let question = self.describe(&items, Text::ConfirmRecycleOne, Text::ConfirmRecycleOne);
        if (!is_from_tree) || self.confirm(&question) {
            self.operate(Operation::Recycle { items: paths }, false, false);
        }
    }

    // ----- New items -----

    /// Creates a folder or an empty text file in the current folder, and then
    /// lets the user name it.
    pub fn create_item(&self, is_folder: bool) {
        let here = self.session.borrow().tab().pane().location.clone();
        let Some(folder) = here.as_path().map(str::to_string) else {
            return;
        };
        let name = if is_folder { Text::NewFolderName } else { Text::NewTextFileName };
        let name = self.translations.get(name);
        let mailbox = Mailbox::new(self.window.get());
        std::thread::spawn(move || {
            let result = create(Path::new(&folder), name, is_folder);
            mailbox.post(WM_FINISHED, Finished::Created { result, rename: true });
        });
    }

    /// Selects some items, now if they are there and otherwise when they
    /// appear.
    pub fn await_items(&self, awaited: Awaited) {
        if !awaited.names.is_empty() {
            if awaited.rename {
                // A new file must be visible for its name to be typed.
                self.clear_filter();
            }
            self.operations.awaited.replace(Some(awaited));
            self.select_awaited();
        }
    }

    /// Selects what was waited for, if it has now appeared.
    pub fn select_awaited(&self) {
        let here = self.session.borrow().tab().pane().location.clone();
        let Some(awaited) = self.operations.awaited.borrow().clone() else {
            return;
        };
        if awaited.folder != here {
            // The user has gone elsewhere, so leave the selection alone.
            self.operations.awaited.replace(None);
            return;
        }
        let shown = self.shown_names(self.active_side());
        let is_shown = |name: &String| shown.iter().any(|other| other == name);
        if !awaited.names.iter().all(is_shown) {
            return;
        }
        self.operations.awaited.replace(None);
        let names: Vec<&str> = awaited.names.iter().map(String::as_str).collect();
        self.select_names(&names);
        if awaited.rename {
            self.focus_list();
            self.start_renaming();
        }
    }

    // ----- Renaming -----

    /// Shows a box over the selected name, or over a folder in the tree.
    pub fn start_renaming(&self) {
        self.finish_editing(false);
        let selection = self.selection();
        let [(location, entry)] = selection.as_slice() else {
            return;
        };
        let area = if self.menu_target.borrow().is_some() {
            self.tree_name_area(location)
        } else {
            self.list_name_area(&entry.name)
        };
        let is_drive = location.parent() == Some(Location::ThisPc);
        let Some(area) = area.filter(|_| !is_drive) else {
            return;
        };
        let name = location.name().unwrap_or_default().to_string();
        // SAFETY: the control is created, filled and focused here, and
        // destroyed by `finish_editing`.
        unsafe {
            let Some(edit) = self.show_edit(area, &name) else {
                return;
            };
            // Select the part before the extension, as that usually stays.
            let stem = match name.rfind('.').filter(|dot| (*dot > 0) && (!entry.is_folder)) {
                Some(dot) => &name[..dot],
                None => name.as_str(),
            };
            send(edit, EM_SETSEL, 0, stem.encode_utf16().count() as isize);
            self.operations.renaming.replace(Some(location.clone()));
            let _ = SetFocus(Some(edit));
        }
    }

    /// Renames to what was typed, keeping the box open if it is not allowed.
    /// Returns whether the box should close.
    pub fn accept_new_name(&self, name: &str, is_leaving: bool) -> bool {
        let Some(location) = self.operations.renaming.borrow().clone() else {
            return true;
        };
        let (Some(from), Some(folder)) = (location.as_path(), location.parent()) else {
            return true;
        };
        if (location.name() == Some(name)) || (name.is_empty()) {
            return true;
        }
        if let Err(problem) = check_name(name) {
            let text = match problem {
                BadName::Empty => self.translations.get(Text::NameEmpty).to_string(),
                BadName::Ending => self.translations.get(Text::NameEnding).to_string(),
                BadName::Letter(letter) => {
                    let letter = letter.to_string();
                    self.translations.format(Text::NameLetter, &[("letter", &letter)])
                }
            };
            self.tell(text);
            return is_leaving;
        }
        if let Some(to) = folder.child(name).as_path() {
            self.rename(Change { from: from.to_string(), to: to.to_string() }, false);
        }
        true
    }

    fn rename(&self, change: Change, is_undo: bool) {
        let mailbox = Mailbox::new(self.window.get());
        std::thread::spawn(move || {
            let (from, to) = (wide(&change.from), wide(&change.to));
            // With no flags, this never replaces a file that already exists.
            // SAFETY: both texts are live and end with zeros.
            let result = unsafe { MoveFileExW(pointer(&from), pointer(&to), MOVE_FILE_FLAGS(0)) }
                .map_err(|error| std::io::Error::other(error.message()));
            mailbox.post(WM_FINISHED, Finished::Renamed { change, result, is_undo });
        });
    }
}

/// Creates an item, adding a number if the name is taken.
fn create(folder: &Path, name: &str, is_folder: bool) -> std::io::Result<String> {
    const ATTEMPTS: u32 = 10_000;
    for number in 1..ATTEMPTS {
        let path = folder.join(numbered_name(name, number, is_folder));
        // Neither of these ever replaces anything.
        let result = if is_folder {
            std::fs::create_dir(&path)
        } else {
            std::fs::File::create_new(&path).map(drop)
        };
        match result {
            Ok(()) => return Ok(path.to_string_lossy().into_owned()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

/// Starts the process for an operation and waits for its outcome.
fn run_process(operation: &Operation) -> std::io::Result<Outcome> {
    let request = operation.encode().ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut child = Command::new(std::env::current_exe()?)
        .arg(crate::OPERATION_OPTION)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
    // Let its dialogues come to the front.
    // SAFETY: the call has no memory safety requirements.
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    if let Some(mut input) = child.stdin.take() {
        input.write_all(request.as_bytes())?;
    }
    let output = child.stdout.take().map(BufReader::new);
    let lines: Vec<String> =
        output.into_iter().flat_map(BufRead::lines).map_while(Result::ok).collect();
    let status = child.wait()?;
    if !status.success() {
        return Err(std::io::Error::other(format!("the process ended early ({status})")));
    }
    Ok(Outcome::decode(&lines))
}
