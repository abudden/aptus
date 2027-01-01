//! Copying, moving and deleting files.
//!
//! Losing files is the worst thing that Aptus could do, so these rules come
//! before speed:
//!
//! - Nothing is replaced unless the user has just said so.  Linux itself
//!   refuses, so a file that appears at the last moment is safe too.
//! - A file is copied under a temporary name, and only gets its real one when
//!   it is complete.
//! - When something is moved to another drive, nothing is deleted until all of
//!   it has been copied.  Then only the files that were copied are deleted, and
//!   only if they have not changed since.
//! - Links are never followed, so only the link itself is copied or deleted.
//! - Nothing that holds another drive can be moved or deleted.

use aptus_core::i18n::Text;
use aptus_core::linux_files;
use aptus_core::linux_places::{self, Mount};
use aptus_core::operation::{numbered_name, Change, Operation, Outcome};
use rustix::fs::{RenameFlags, CWD};
use rustix::io::Errno;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::SystemTime;

use crate::app::{say, say_with};
use crate::files::{path_of, text_of, user_folder};

/// How much to copy before looking whether the user has cancelled.
const CHUNK: u64 = 4 * 1024 * 1024;
/// What each file adds to the progress besides its contents, as creating many
/// small files takes time too.
const FILE_COST: u64 = 16 * 1024;
/// How often to try another name when somebody else has just taken it.
const ATTEMPTS: u32 = 10_000;

/// How far an operation has got.  The window looks at this regularly.
#[derive(Default)]
pub struct Progress {
    pub is_cancelled: AtomicBool,
    done: AtomicU64,
    total: AtomicU64,
    /// The name of the file being handled.
    name: Mutex<String>,
}

impl Progress {
    /// The part that is done, out of 1,000.
    pub fn permille(&self) -> i32 {
        let total = self.total.load(Ordering::Relaxed);
        let done = self.done.load(Ordering::Relaxed).min(total);
        if total == 0 {
            return 0;
        }
        ((u128::from(done) * 1000) / u128::from(total)) as i32
    }

    pub fn name(&self) -> String {
        self.name.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    fn set_name(&self, path: &Path) {
        let name = name_of(path);
        *self.name.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = name;
    }

    fn add(&self, amount: u64) {
        self.done.fetch_add(amount, Ordering::Relaxed);
    }
}

/// What the user is told about a file when two have the same name.
#[derive(Clone, Debug)]
pub struct Version {
    pub is_folder: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// Asks what to do because a name is already taken.
#[derive(Clone, Debug)]
pub struct Question {
    pub name: String,
    pub new: Version,
    pub existing: Version,
    /// A folder cannot replace a file, nor the reverse.
    pub can_replace: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Replace,
    KeepBoth,
    Skip,
    Cancel,
}

/// What the user chose, and whether that is for all other files too.
pub type Answer = (Choice, bool);

/// Why something could not be done.
enum Problem {
    System(io::Error),
    /// A folder cannot be put inside itself.
    IntoItself,
    /// It is a pipe, a device or the like.
    Special,
    /// Another drive is connected there.
    HoldsDrive,
    NoWastebasket,
}

impl From<io::Error> for Problem {
    fn from(error: io::Error) -> Problem {
        Problem::System(error)
    }
}

impl From<Errno> for Problem {
    fn from(error: Errno) -> Problem {
        Problem::System(error.into())
    }
}

impl Problem {
    /// Whether everything after it would fail as well.
    fn is_final(&self) -> bool {
        let Problem::System(error) = self else {
            return false;
        };
        matches!(
            error.kind(),
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::ReadOnlyFilesystem
        )
    }

    fn describe(&self) -> String {
        match self {
            Problem::System(error) => describe(error),
            Problem::IntoItself => say(Text::ProblemIntoItself),
            Problem::Special => say(Text::ProblemSpecial),
            Problem::HoldsDrive => say(Text::ProblemHoldsDrive),
            Problem::NoWastebasket => say(Text::ProblemNoWastebasket),
        }
    }
}

/// The description of an error, without its number, which helps nobody.
pub fn describe(error: &io::Error) -> String {
    let text = error.to_string();
    text.split(" (os error").next().unwrap_or_default().to_string()
}

fn name_of(path: &Path) -> String {
    path.file_name().map(|name| text_of(Path::new(name))).unwrap_or_else(|| text_of(path))
}

/// Ends the whole operation, either because the user cancelled it or because
/// the rest would fail too.
struct Stop;

/// What is left to do for an item whose name may be taken.
enum Target {
    /// Nothing has this path.
    New(PathBuf),
    /// The user wants this file to be replaced.
    Replace(PathBuf),
    /// Both are folders, so put the contents of one into the other.
    Merge,
    Skip,
}

/// Something that has been copied, and is to be deleted if all goes well.
struct Copied {
    path: PathBuf,
    /// For a file, what it was like when it was copied.
    details: Option<Metadata>,
}

/// An operation in progress.
struct Work<'a> {
    progress: &'a Progress,
    ask: &'a mut dyn FnMut(Question) -> Answer,
    mounts: &'a [Mount],
    /// Whether what is being copied is to be deleted afterwards.
    is_moving: bool,
    /// The user's choice for all other files.
    choice: Option<Choice>,
    changes: Vec<Change>,
    /// The first thing that went wrong, and how many others did.
    failure: Option<String>,
    other_failures: u64,
}

/// Carries out an operation.  `ask` is called when a name is taken, and `time`
/// is the local time to record in the wastebasket.
pub fn perform(
    operation: &Operation,
    progress: &Progress,
    ask: &mut dyn FnMut(Question) -> Answer,
    mounts: &[Mount],
    time: &str,
) -> Outcome {
    let mut work = Work {
        progress,
        ask,
        mounts,
        is_moving: false,
        choice: None,
        changes: Vec::new(),
        failure: None,
        other_failures: 0,
    };
    // Stopping is not itself a failure.  If there was one, it is in `work`.
    let _ = work.perform(operation, time);
    let failure = work.failure.map(|reason| match work.other_failures {
        0 => reason,
        others => {
            let count = aptus_core::format::count(others);
            say_with(Text::ProblemOthers, &[("reason", &reason), ("count", &count)])
        }
    });
    Outcome { changes: work.changes, failure }
}

impl Work<'_> {
    fn perform(&mut self, operation: &Operation, time: &str) -> Result<(), Stop> {
        match operation {
            Operation::Copy { items, folder } | Operation::Move { items, folder } => {
                let is_move = matches!(operation, Operation::Move { .. });
                let folder = path_of(folder);
                if !is_move {
                    for item in items {
                        self.count(&path_of(item))?;
                    }
                }
                for item in items {
                    let from = path_of(item);
                    let Some(name) = from.file_name() else {
                        // The top of everything.
                        self.fail(&from, Problem::HoldsDrive)?;
                        continue;
                    };
                    let to = folder.join(name);
                    if let Err(problem) = check_outside(&from, &folder) {
                        self.fail(&from, problem)?;
                    } else if is_move {
                        self.move_item(&from, &to)?;
                    } else {
                        self.copy(&from, &to, true, &mut Vec::new())?;
                    }
                }
            }
            Operation::Recycle { items } => {
                for item in items {
                    let path = path_of(item);
                    self.start_item(&path)?;
                    match self.recycle(&path, time) {
                        Ok(to) => self.record(&path, &to),
                        Err(problem) => self.fail(&path, problem)?,
                    }
                }
            }
            Operation::Delete { items } => {
                self.progress.total.store(items.len() as u64, Ordering::Relaxed);
                for item in items {
                    let path = path_of(item);
                    self.start_item(&path)?;
                    match self.check_no_drives(&path) {
                        Ok(()) => self.delete(&path)?,
                        Err(problem) => self.fail(&path, problem)?,
                    }
                    self.progress.add(1);
                }
            }
            Operation::Restore { changes } => {
                for change in changes {
                    let (from, to) = (path_of(&change.from), path_of(&change.to));
                    self.start_item(&from)?;
                    self.restore(&from, &to)?;
                }
            }
        }
        Ok(())
    }

    // ----- Keeping track -----

    fn start_item(&self, path: &Path) -> Result<(), Stop> {
        self.progress.set_name(path);
        if self.progress.is_cancelled.load(Ordering::Relaxed) {
            return Err(Stop);
        }
        Ok(())
    }

    fn record(&mut self, from: &Path, to: &Path) {
        self.changes.push(Change { from: text_of(from), to: text_of(to) });
    }

    /// Notes a problem with one item, and carries on with the others unless
    /// they would fail too.
    fn fail(&mut self, path: &Path, problem: Problem) -> Result<(), Stop> {
        if self.failure.is_some() {
            self.other_failures += 1;
        } else {
            let (name, reason) = (name_of(path), problem.describe());
            let values = [("name", name.as_str()), ("reason", reason.as_str())];
            self.failure = Some(say_with(Text::ProblemWith, &values));
        }
        if problem.is_final() {
            return Err(Stop);
        }
        Ok(())
    }

    /// Adds up how much there is to copy.
    fn count(&mut self, path: &Path) -> Result<(), Stop> {
        self.start_item(path)?;
        // Anything that cannot be read is reported when it is copied.
        let Ok(details) = fs::symlink_metadata(path) else {
            return Ok(());
        };
        let size = if details.is_file() { details.len() } else { 0 };
        self.progress.total.fetch_add(size + FILE_COST, Ordering::Relaxed);
        if details.is_dir() {
            for item in fs::read_dir(path).into_iter().flatten().flatten() {
                self.count(&item.path())?;
            }
        }
        Ok(())
    }

    // ----- Names that are taken -----

    /// Decides where an item goes, asking if necessary.
    fn choose_target(&mut self, from: &Path, new: &Metadata, to: &Path) -> Result<Target, Stop> {
        let Ok(existing) = fs::symlink_metadata(to) else {
            // If the reason is anything but that there is nothing there, it
            // will fail again when something is put there.
            return Ok(Target::New(to.to_path_buf()));
        };
        let is_same = (new.dev() == existing.dev()) && (new.ino() == existing.ino());
        if is_same {
            // Copying something to where it is makes a second copy.
            return Ok(Target::New(free_name(to, new.is_dir())));
        }
        if new.is_dir() && existing.is_dir() {
            return Ok(Target::Merge);
        }
        let can_replace = (!new.is_dir()) && (!existing.is_dir());
        let choice = match self.choice.filter(|choice| can_replace || (*choice != Choice::Replace))
        {
            Some(choice) => choice,
            None => {
                let version = |details: &Metadata| Version {
                    is_folder: details.is_dir(),
                    size: details.len(),
                    modified: details.modified().ok(),
                };
                let (new, existing) = (version(new), version(&existing));
                let question = Question { name: name_of(from), new, existing, can_replace };
                let (choice, is_for_all) = (self.ask)(question);
                if is_for_all {
                    self.choice = Some(choice);
                }
                choice
            }
        };
        match choice {
            Choice::Replace if can_replace => Ok(Target::Replace(to.to_path_buf())),
            Choice::Replace | Choice::Skip => Ok(Target::Skip),
            Choice::KeepBoth => Ok(Target::New(free_name(to, new.is_dir()))),
            Choice::Cancel => Err(Stop),
        }
    }

    // ----- Copying -----

    /// Copies an item and everything in it.  Returns whether all of it was.
    ///
    /// `is_top` is whether to record this item, rather than a folder that it
    /// is in, as what has changed.
    fn copy(
        &mut self,
        from: &Path,
        to: &Path,
        is_top: bool,
        copied: &mut Vec<Copied>,
    ) -> Result<bool, Stop> {
        self.start_item(from)?;
        let details = match fs::symlink_metadata(from) {
            Ok(details) => details,
            Err(error) => {
                self.fail(from, error.into())?;
                return Ok(false);
            }
        };
        let mut to = to.to_path_buf();
        for _ in 0..ATTEMPTS {
            let target = self.choose_target(from, &details, &to)?;
            let (path, is_replacing) = match target {
                Target::Skip => return Ok(false),
                Target::Merge => return self.copy_contents(from, &details, &to, is_top, copied),
                Target::New(path) => (path, false),
                Target::Replace(path) => (path, true),
            };
            let result = if details.is_dir() {
                fs::DirBuilder::new().mode(0o700).create(&path).map_err(Problem::from)
            } else {
                self.copy_single(from, &details, &path, is_replacing)
            };
            match result {
                Ok(()) => {
                    // Undoing deletes the copy, which must not be all that is
                    // left of what it replaced.
                    if is_top && (!is_replacing) {
                        self.record(from, &path);
                    }
                    if !details.is_dir() {
                        copied.push(Copied { path: from.to_path_buf(), details: Some(details) });
                        return Ok(true);
                    }
                    return self.copy_contents(from, &details, &path, false, copied);
                }
                // The user cancelled in the middle of a file.
                Err(Problem::System(error)) if error.kind() == ErrorKind::Interrupted => {
                    return Err(Stop);
                }
                // Something else has just taken the name, so decide again.
                Err(Problem::System(error)) if error.kind() == ErrorKind::AlreadyExists => {
                    to = path;
                }
                Err(problem) => {
                    self.fail(from, problem)?;
                    return Ok(false);
                }
            }
        }
        self.fail(from, io::Error::from(ErrorKind::AlreadyExists).into())?;
        Ok(false)
    }

    /// Copies what is in one folder into another.
    fn copy_contents(
        &mut self,
        from: &Path,
        details: &Metadata,
        to: &Path,
        is_top: bool,
        copied: &mut Vec<Copied>,
    ) -> Result<bool, Stop> {
        self.progress.add(FILE_COST);
        let names = match names_in(from) {
            Ok(names) => names,
            Err(error) => {
                self.fail(from, error.into())?;
                return Ok(false);
            }
        };
        let mut is_complete = true;
        for name in names {
            is_complete &= self.copy(&from.join(&name), &to.join(&name), is_top, copied)?;
        }
        if !is_top {
            // Last, because the folder might not allow changes, and because
            // each file in it changed its time.  Some drives cannot record
            // these, which is no reason to fail.
            if let Ok(folder) = File::open(to) {
                let _ = set_details(&folder, details);
            }
        }
        copied.push(Copied { path: from.to_path_buf(), details: None });
        Ok(is_complete)
    }

    /// Copies a file or a link.
    fn copy_single(
        &mut self,
        from: &Path,
        details: &Metadata,
        to: &Path,
        is_replacing: bool,
    ) -> Result<(), Problem> {
        let kind = details.file_type();
        if kind.is_fifo() || kind.is_socket() || kind.is_block_device() || kind.is_char_device() {
            return Err(Problem::Special);
        }
        let folder = to.parent().unwrap_or(Path::new("/"));
        let temporary = if kind.is_symlink() {
            let target = fs::read_link(from)?;
            create_temporary(folder, |path| std::os::unix::fs::symlink(&target, path))?.0
        } else {
            self.copy_file(from, details, folder)?
        };
        let result =
            if is_replacing { fs::rename(&temporary, to) } else { rename_new(&temporary, to) };
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        self.progress.add(FILE_COST);
        Ok(result?)
    }

    /// Copies a file to a temporary name in a folder.
    fn copy_file(
        &mut self,
        from: &Path,
        details: &Metadata,
        folder: &Path,
    ) -> Result<PathBuf, Problem> {
        // These matter if it has been swapped for a link or a pipe just now.
        let flags = rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK;
        let source = OpenOptions::new().read(true).custom_flags(flags.bits() as i32).open(from)?;
        if !source.metadata()?.is_file() {
            return Err(Problem::Special);
        }
        let (temporary, target) = create_temporary(folder, |path| {
            OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)
        })?;
        let result = self.copy_bytes(&source, &target).and_then(|()| {
            let _ = set_details(&target, details);
            // The original is deleted next, and the power could fail.  This is
            // slow, so do not do it for ordinary copies.
            if self.is_moving {
                target.sync_data()
            } else {
                Ok(())
            }
        });
        match result {
            Ok(()) => Ok(temporary),
            Err(error) => {
                let _ = fs::remove_file(&temporary);
                Err(error.into())
            }
        }
    }

    fn copy_bytes(&mut self, source: &File, mut target: &File) -> io::Result<()> {
        loop {
            // This asks Linux to copy directly from one file to the other.
            let count = io::copy(&mut source.take(CHUNK), &mut target)?;
            self.progress.add(count);
            if self.progress.is_cancelled.load(Ordering::Relaxed) {
                return Err(ErrorKind::Interrupted.into());
            }
            if count == 0 {
                return target.flush();
            }
        }
    }

    // ----- Moving -----

    /// Moves an item and everything in it.  Returns whether all of it was.
    fn move_item(&mut self, from: &Path, to: &Path) -> Result<bool, Stop> {
        self.start_item(from)?;
        let details = match fs::symlink_metadata(from) {
            Ok(details) => details,
            Err(error) => {
                self.fail(from, error.into())?;
                return Ok(false);
            }
        };
        if let Err(problem) = self.check_no_drives(from) {
            self.fail(from, problem)?;
            return Ok(false);
        }
        let is_already_there = fs::symlink_metadata(to).is_ok_and(|existing| {
            (existing.dev() == details.dev()) && (existing.ino() == details.ino())
        });
        if is_already_there {
            return Ok(true);
        }
        let mut to = to.to_path_buf();
        for _ in 0..ATTEMPTS {
            let target = self.choose_target(from, &details, &to)?;
            let (path, is_replacing) = match target {
                Target::Skip => return Ok(false),
                Target::Merge => return self.move_contents(from, &to),
                Target::New(path) => (path, false),
                Target::Replace(path) => (path, true),
            };
            let result =
                if is_replacing { fs::rename(from, &path) } else { rename_new(from, &path) };
            match result {
                Ok(()) => {
                    self.record(from, &path);
                    return Ok(true);
                }
                Err(error) if error.kind() == ErrorKind::CrossesDevices => {
                    return self.move_to_drive(from, &path, is_replacing);
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => to = path,
                Err(error) => {
                    self.fail(from, error.into())?;
                    return Ok(false);
                }
            }
        }
        self.fail(from, io::Error::from(ErrorKind::AlreadyExists).into())?;
        Ok(false)
    }

    /// Moves what is in one folder into another, and then deletes the first if
    /// nothing is left.
    fn move_contents(&mut self, from: &Path, to: &Path) -> Result<bool, Stop> {
        let names = match names_in(from) {
            Ok(names) => names,
            Err(error) => {
                self.fail(from, error.into())?;
                return Ok(false);
            }
        };
        let mut is_complete = true;
        for name in names {
            is_complete &= self.move_item(&from.join(&name), &to.join(&name))?;
        }
        if is_complete {
            // This never deletes a folder with anything in it.
            if let Err(error) = fs::remove_dir(from) {
                self.fail(from, error.into())?;
                return Ok(false);
            }
        }
        Ok(is_complete)
    }

    /// Moves something to another drive, by copying it and then deleting it.
    fn move_to_drive(&mut self, from: &Path, to: &Path, is_replacing: bool) -> Result<bool, Stop> {
        self.count(from)?;
        // The user has already agreed to replace this one.
        let choice = self.choice;
        if is_replacing {
            self.choice = Some(Choice::Replace);
        }
        let mut copied = Vec::new();
        let changes = self.changes.len();
        self.is_moving = true;
        let result = self.copy(from, to, true, &mut copied);
        self.is_moving = false;
        self.choice = choice;
        // Until the original has gone, undoing could only make things worse.
        let recorded = self.changes.split_off(changes);
        if !result? {
            return Ok(false);
        }
        // Folders come after what was in them.
        for item in copied {
            let result = match &item.details {
                None => fs::remove_dir(&item.path),
                Some(details) => {
                    let is_unchanged = fs::symlink_metadata(&item.path)
                        .is_ok_and(|now| is_same_version(&now, details));
                    if is_unchanged {
                        fs::remove_file(&item.path)
                    } else {
                        Err(ErrorKind::ResourceBusy.into())
                    }
                }
            };
            if let Err(error) = result {
                self.fail(&item.path, error.into())?;
                return Ok(false);
            }
        }
        self.changes.extend(recorded);
        Ok(true)
    }

    // ----- Deleting -----

    /// Refuses anything that another drive is connected to or inside of.
    fn check_no_drives(&self, path: &Path) -> Result<(), Problem> {
        let full = match (path.parent(), path.file_name()) {
            // Do not follow the item itself if it is a link.
            (Some(folder), Some(name)) => fs::canonicalize(folder)?.join(name),
            _ => return Err(Problem::HoldsDrive),
        };
        let holds = |mount: &Mount| path_of(&mount.path).starts_with(&full);
        if self.mounts.iter().any(holds) {
            return Err(Problem::HoldsDrive);
        }
        Ok(())
    }

    /// Deletes something for good.
    fn delete(&mut self, path: &Path) -> Result<(), Stop> {
        let result = fs::symlink_metadata(path).and_then(|details| {
            if !details.is_dir() {
                return fs::remove_file(path);
            }
            // One item at a time, so that the user can stop it.
            for name in names_in(path)? {
                if self.progress.is_cancelled.load(Ordering::Relaxed) {
                    return Err(ErrorKind::Interrupted.into());
                }
                let item = path.join(name);
                if fs::symlink_metadata(&item)?.is_dir() {
                    // This is careful never to follow a link.
                    fs::remove_dir_all(&item)?;
                } else {
                    fs::remove_file(&item)?;
                }
            }
            fs::remove_dir(path)
        });
        match result {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == ErrorKind::Interrupted => Err(Stop),
            Err(error) => self.fail(path, error.into()),
        }
    }

    /// Moves something to the wastebasket, and returns its path there.
    fn recycle(&mut self, path: &Path, time: &str) -> Result<PathBuf, Problem> {
        self.check_no_drives(path)?;
        let bin = Wastebasket::for_item(path, self.mounts).ok_or(Problem::NoWastebasket)?;
        for folder in ["info", "files"] {
            create_private_folder(&bin.folder.join(folder))?;
        }
        let recorded = match &bin.top {
            Some(top) => path.strip_prefix(top).unwrap_or(path).to_path_buf(),
            None => path.to_path_buf(),
        };
        let record = linux_files::trash_info(&text_of(&recorded), time);
        let is_folder = fs::symlink_metadata(path)?.is_dir();
        let name = name_of(path);
        for number in 1..ATTEMPTS {
            let name = path_of(&numbered_name(&name, number, is_folder));
            // The record comes first, and reserves the name.
            let info = bin.info_for(&name);
            let file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&info);
            let mut file = match file {
                Ok(file) => file,
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.into()),
            };
            let target = bin.folder.join("files").join(&name);
            let result = file.write_all(record.as_bytes()).and_then(|()| rename_new(path, &target));
            match result {
                Ok(()) => return Ok(target),
                Err(error) => {
                    let _ = fs::remove_file(&info);
                    match error.kind() {
                        ErrorKind::AlreadyExists => {}
                        ErrorKind::CrossesDevices => return Err(Problem::NoWastebasket),
                        _ => return Err(error.into()),
                    }
                }
            }
        }
        Err(io::Error::from(ErrorKind::AlreadyExists).into())
    }

    // ----- Undoing -----

    /// Moves something back to exactly where it was.
    fn restore(&mut self, from: &Path, to: &Path) -> Result<(), Stop> {
        let prepare = || -> io::Result<()> {
            if let Some(folder) = to.parent() {
                // Moving the last file out of a folder can have deleted it.
                fs::create_dir_all(folder)?;
            }
            rename_new(from, to)
        };
        let is_back = match prepare() {
            Ok(()) => {
                self.record(from, to);
                true
            }
            Err(error) if error.kind() == ErrorKind::CrossesDevices => {
                self.move_to_drive(from, to, false)?
            }
            Err(error) => {
                self.fail(from, error.into())?;
                false
            }
        };
        if let (true, Some(info)) = (is_back, Wastebasket::info_of(from)) {
            // At worst, this leaves a record of something that is not there.
            let _ = fs::remove_file(info);
        }
        Ok(())
    }
}

// ----- The wastebasket -----

/// One of the folders described by freedesktop.org's specification.  There is
/// one in the user's home folder, and one on each other drive.
struct Wastebasket {
    folder: PathBuf,
    /// The top of the drive, if it is not the one in the home folder.
    top: Option<PathBuf>,
}

impl Wastebasket {
    /// The wastebasket that an item belongs in, if its drive has one or can
    /// have one.
    fn for_item(path: &Path, mounts: &[Mount]) -> Option<Wastebasket> {
        // The drive that the folder is on, as the item itself can be a link.
        let parent = fs::canonicalize(path.parent()?).ok()?;
        let drive = fs::metadata(&parent).ok()?.dev();
        let home = user_folder("XDG_DATA_HOME", ".local/share").join("Trash");
        let nearest = home.ancestors().find_map(|folder| fs::metadata(folder).ok())?;
        if nearest.dev() == drive {
            return Some(Wastebasket { folder: home, top: None });
        }
        let mount = linux_places::mount_of(&text_of(&parent), mounts)?;
        if mount.is_remote() {
            return None;
        }
        let top = path_of(&mount.path);
        let user = rustix::process::getuid().as_raw();
        // One that the administrator has made for everyone is used only if
        // nobody can interfere with the folders of others.
        const STICKY: u32 = 0o1000;
        let shared = top.join(".Trash");
        let is_safe = fs::symlink_metadata(&shared)
            .is_ok_and(|details| details.is_dir() && ((details.mode() & STICKY) != 0));
        let own = top.join(format!(".Trash-{user}"));
        let folder = if is_safe { shared.join(user.to_string()) } else { own };
        let can_be_used = match fs::symlink_metadata(&folder) {
            Ok(details) => details.is_dir() && (details.uid() == user),
            Err(_) => {
                let parent = folder.parent().unwrap_or(&top);
                rustix::fs::access(parent, rustix::fs::Access::WRITE_OK).is_ok()
            }
        };
        let is_same_drive = fs::metadata(&top).is_ok_and(|details| details.dev() == drive);
        (can_be_used && is_same_drive).then_some(Wastebasket { folder, top: Some(top) })
    }

    /// The record that belongs to an item in the wastebasket.
    fn info_for(&self, name: &Path) -> PathBuf {
        let mut name = name.as_os_str().to_owned();
        name.push(".trashinfo");
        self.folder.join("info").join(name)
    }

    /// The same, if a path is that of something in a wastebasket.
    fn info_of(path: &Path) -> Option<PathBuf> {
        let files = path.parent().filter(|folder| folder.ends_with("files"))?;
        let bin = Wastebasket { folder: files.parent()?.to_path_buf(), top: None };
        let info = bin.info_for(Path::new(path.file_name()?));
        let text = fs::read(&info).ok()?;
        text.starts_with(b"[Trash Info]").then_some(info)
    }
}

/// Whether deleting something can be undone.
pub fn has_wastebasket(path: &str, mounts: &[Mount]) -> bool {
    Wastebasket::for_item(&path_of(path), mounts).is_some()
}

fn create_private_folder(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(path)
}

// ----- Single steps -----

/// The names in a folder, all read before anything there is changed.
fn names_in(folder: &Path) -> io::Result<Vec<std::ffi::OsString>> {
    fs::read_dir(folder)?.map(|item| Ok(item?.file_name())).collect()
}

/// Refuses to put a folder inside itself, by whatever path it is reached.
fn check_outside(from: &Path, folder: &Path) -> Result<(), Problem> {
    let is_folder = fs::symlink_metadata(from).is_ok_and(|details| details.is_dir());
    if is_folder && fs::canonicalize(folder)?.starts_with(fs::canonicalize(from)?) {
        return Err(Problem::IntoItself);
    }
    Ok(())
}

/// Whether a file is still as it was when it was copied.
fn is_same_version(now: &Metadata, then: &Metadata) -> bool {
    let version =
        |details: &Metadata| (details.ino(), details.len(), details.mtime(), details.mtime_nsec());
    version(now) == version(then)
}

/// Gives a copy the permissions and time of the original.
fn set_details(target: &File, details: &Metadata) -> io::Result<()> {
    // Without the special rights that some programs have, because the copy
    // belongs to another user.
    const ORDINARY: u32 = 0o777;
    target.set_permissions(fs::Permissions::from_mode(details.mode() & ORDINARY))?;
    target.set_modified(details.modified()?)
}

/// Creates something under a name that nothing else has.
fn create_temporary<T>(
    folder: &Path,
    create: impl Fn(&Path) -> io::Result<T>,
) -> io::Result<(PathBuf, T)> {
    static NUMBER: AtomicU64 = AtomicU64::new(0);
    for _ in 0..ATTEMPTS {
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = folder.join(format!(".aptus-{}-{number}.part", std::process::id()));
        match create(&path) {
            Ok(created) => return Ok((path, created)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// Renames without ever replacing anything.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    match rustix::fs::renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        // Some kinds of network drive do not know how to promise this.
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => {
            if fs::symlink_metadata(to).is_ok() {
                return Err(ErrorKind::AlreadyExists.into());
            }
            fs::rename(from, to)
        }
        result => Ok(result?),
    }
}

/// Renames something that the user has given a new name.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let result = rename_new(from, to);
    let is_taken = result.as_ref().is_err_and(|error| error.kind() == ErrorKind::AlreadyExists);
    if is_taken {
        // On a drive where capital letters do not matter, changing only those
        // finds the file itself in the way.
        let (old, new) = (fs::symlink_metadata(from)?, fs::symlink_metadata(to)?);
        let is_same = (old.dev(), old.ino()) == (new.dev(), new.ino());
        let has_same_letters = name_of(from).to_lowercase() == name_of(to).to_lowercase();
        if is_same && has_same_letters && (old.nlink() == 1) {
            return fs::rename(from, to);
        }
    }
    result
}

/// A path like the one given that nothing has, by adding a number.
fn free_name(path: &Path, is_folder: bool) -> PathBuf {
    let name = name_of(path);
    let numbered = |number| path.with_file_name(path_of(&numbered_name(&name, number, is_folder)));
    (1..ATTEMPTS)
        .map(numbered)
        .find(|path| fs::symlink_metadata(path).is_err())
        .unwrap_or_else(|| path.to_path_buf())
}

/// Creates an item in a folder, adding a number if the name is taken, and
/// returns its path.
pub fn create(
    folder: &Path,
    name: &str,
    is_folder: bool,
    create: &dyn Fn(&Path) -> io::Result<()>,
) -> io::Result<String> {
    for number in 1..ATTEMPTS {
        let path = folder.join(path_of(&numbered_name(name, number, is_folder)));
        match create(&path) {
            Ok(()) => return Ok(text_of(&path)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
#[path = "change_tests.rs"]
mod tests;
