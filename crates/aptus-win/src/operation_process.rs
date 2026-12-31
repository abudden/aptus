//! The process that copies, moves and deletes files.
//!
//! Each operation has a process of its own, started with a hidden option.  It
//! uses Windows' own file operations, with their usual progress, conflict and
//! permission dialogues.  These can load other vendors' extensions, so a crash
//! must not affect the main window.  A copy also continues if Aptus is closed.

use aptus_core::location::Location;
use aptus_core::operation::{Change, Operation, Outcome};
use std::cell::RefCell;
use std::io::{BufRead, Write};
use std::path::Path;
use std::rc::Rc;
use windows::core::{implement, Ref, Result, HRESULT, PCWSTR};
use windows::Win32::Foundation::E_NOTIMPL;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows::Win32::UI::Shell::{
    FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl,
    IShellItem, SHCreateItemFromParsingName, SHFileOperationW, FILEOPERATION_FLAGS,
    FOFX_ADDUNDORECORD, FOFX_PRESERVEFILEEXTENSIONS, FOFX_RECYCLEONDELETE,
    FOFX_SHOWELEVATIONPROMPT, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR,
    FOF_RENAMEONCOLLISION, FOF_WANTNUKEWARNING, FO_COPY, FO_DELETE, FO_MOVE, SHFILEOPSTRUCTW,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH,
};

use crate::phone_process::Finder;
use crate::win::{pointer, wide};

/// Carries out the operation given on standard input and reports the outcome
/// on standard output.
pub fn run() {
    let lines: Vec<String> = std::io::stdin().lock().lines().map_while(|line| line.ok()).collect();
    let outcome = match Operation::decode(&lines) {
        // SAFETY: OLE is started on this thread and stopped after use.
        Some(operation) => unsafe {
            let _ = OleInitialize(None);
            let outcome = perform(&operation);
            OleUninitialize();
            outcome
        },
        None => Outcome {
            failure: Some("the request was incomplete".to_string()),
            ..Outcome::default()
        },
    };
    // Aptus may have been closed meanwhile, in which case nobody is listening.
    let _ = std::io::stdout().lock().write_all(outcome.encode().as_bytes());
}

unsafe fn perform(operation: &Operation) -> Outcome {
    let changes = Rc::new(RefCell::new(Vec::new()));
    // Moving things back normally needs only a rename.  Anything that cannot
    // be done so simply is left for Windows' own file operations, which can
    // move between drives and ask about conflicts.
    let mut remaining = operation.clone();
    if let Operation::Restore { changes: wanted } = &mut remaining {
        wanted.retain(|change| {
            let is_done = rename(change).is_ok();
            if is_done {
                changes.borrow_mut().push(change.clone());
            }
            !is_done
        });
        if wanted.is_empty() {
            changes.borrow().iter().for_each(remove_bin_record);
            return Outcome { changes: changes.take(), failure: None };
        }
    }
    let operation = &remaining;
    let mut result = perform_with_shell(operation, changes.clone());
    if result.as_ref().is_err_and(|error| error.code() == E_NOTIMPL) {
        // Wine lacks the modern interface.  Windows always has it.
        result = perform_with_older_shell(operation, &changes);
    }
    if let Operation::Restore { .. } = operation {
        changes.borrow().iter().for_each(remove_bin_record);
    }
    let failure = result.err().map(|error| error.message());
    let mut changes = changes.take();
    if let Operation::Copy { folder, .. } = operation {
        let folder = Location::from_text(folder);
        if folder.is_on_phone() {
            // Windows gives new items on a phone meaningless names.
            for change in &mut changes {
                change.to = folder.child(split(&change.from).1).text().to_string();
            }
        }
    }
    Outcome { changes, failure }
}

/// Renames an item, without ever replacing another.
unsafe fn rename(change: &Change) -> Result<()> {
    let (from, to) = (wide(&change.from), wide(&change.to));
    MoveFileExW(pointer(&from), pointer(&to), MOVE_FILE_FLAGS(0))
}

/// The flags for an operation.  Every one is explicit, because the difference
/// between recycling and deleting must not depend on defaults.
fn flags(operation: &Operation) -> FILEOPERATION_FLAGS {
    let common = FOF_NOCONFIRMMKDIR | FOFX_SHOWELEVATIONPROMPT;
    match operation {
        Operation::Copy { items, folder } => {
            let is_same_folder = items.iter().any(|item| {
                Location::from_text(item).parent() == Some(Location::from_text(folder))
            });
            if is_same_folder {
                // Make a duplicate with another name instead of asking.
                common | FOF_ALLOWUNDO | FOF_RENAMEONCOLLISION | FOFX_PRESERVEFILEEXTENSIONS
            } else {
                common | FOF_ALLOWUNDO
            }
        }
        Operation::Move { .. } | Operation::Restore { .. } => common | FOF_ALLOWUNDO,
        Operation::Recycle { .. } => {
            // Ask only if something is about to be deleted permanently.
            common
                | FOF_ALLOWUNDO
                | FOFX_ADDUNDORECORD
                | FOFX_RECYCLEONDELETE
                | FOF_NOCONFIRMATION
                | FOF_WANTNUKEWARNING
        }
        // Aptus has already asked.  Without `FOF_ALLOWUNDO` or
        // `FOFX_RECYCLEONDELETE`, this never uses the Recycle Bin.
        Operation::Delete { .. } => common | FOF_NOCONFIRMATION,
    }
}

unsafe fn item(finder: &mut Finder, path: &str) -> Result<IShellItem> {
    let location = Location::from_text(path);
    if location.is_on_phone() {
        return finder.find(&location);
    }
    let path = wide(path);
    SHCreateItemFromParsingName(pointer(&path), None)
}

unsafe fn perform_with_shell(
    operation: &Operation,
    changes: Rc<RefCell<Vec<Change>>>,
) -> Result<()> {
    let mut finder = Finder::default();
    let mut item = |path: &str| item(&mut finder, path);
    let shell: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
    shell.SetOperationFlags(flags(operation))?;
    let sink: IFileOperationProgressSink = Sink { changes }.into();
    shell.Advise(&sink)?;
    match operation {
        Operation::Copy { items, folder } => {
            let folder = item(folder.as_str())?;
            for path in items {
                shell.CopyItem(&item(path)?, &folder, None, None)?;
            }
        }
        Operation::Move { items, folder } => {
            let folder = item(folder)?;
            for path in items {
                shell.MoveItem(&item(path)?, &folder, None, None)?;
            }
        }
        Operation::Recycle { items } | Operation::Delete { items } => {
            for path in items {
                shell.DeleteItem(&item(path)?, None)?;
            }
        }
        Operation::Restore { changes } => {
            for change in changes {
                let (folder, name) = split(&change.to);
                let name = wide(name);
                shell.MoveItem(&item(&change.from)?, &item(folder)?, pointer(&name), None)?;
            }
        }
    }
    let result = shell.PerformOperations();
    let was_cancelled = shell.GetAnyOperationsAborted().is_ok_and(|aborted| aborted.as_bool());
    if was_cancelled {
        return Ok(());
    }
    result
}

/// Splits a path into its folder and name.
fn split(path: &str) -> (&str, &str) {
    let (folder, name) = path.rsplit_once('\\').unwrap_or(("", path));
    // The top of a drive needs its separator.
    let end = if folder.ends_with(':') { folder.len() + 1 } else { folder.len() };
    (&path[..end], name)
}

/// The older interface cannot say what names were used, so assume that they
/// did not change.
unsafe fn perform_with_older_shell(
    operation: &Operation,
    changes: &RefCell<Vec<Change>>,
) -> Result<()> {
    // Only the self-test's phones have paths, which are all this can use.
    let mut finder = Finder::default();
    let mut path_of = |text: &str| -> Result<String> {
        let location = Location::from_text(text);
        if location.is_on_phone() {
            finder.path_of(&location)
        } else {
            Ok(text.to_string())
        }
    };
    let mut run = |kind: u32, from: &[String], to: &str| {
        let from = from.iter().map(|text| path_of(text)).collect::<Result<Vec<_>>>()?;
        let to = path_of(to)?;
        let list = |paths: &[String]| -> Vec<u16> {
            let mut list: Vec<u16> = paths.iter().flat_map(|path| wide(path)).collect();
            list.push(0);
            list
        };
        let (from, to) = (list(&from), list(&[to]));
        // The older flags are the lower half of the newer ones.
        let mut request = SHFILEOPSTRUCTW {
            wFunc: kind,
            pFrom: PCWSTR(from.as_ptr()),
            pTo: PCWSTR(to.as_ptr()),
            fFlags: (flags(operation).0 & 0xFFFF) as u16,
            ..Default::default()
        };
        match SHFileOperationW(&mut request) {
            0 => Ok(()),
            code => Err(windows::core::Error::from_hresult(HRESULT::from_win32(code as u32))),
        }
    };
    let new_path = |path: &String, folder: &String| Change {
        from: path.clone(),
        to: format!(r"{}\{}", folder.trim_end_matches('\\'), split(path).1),
    };
    match operation {
        Operation::Copy { items, folder } | Operation::Move { items, folder } => {
            let is_copy = matches!(operation, Operation::Copy { .. });
            run(if is_copy { FO_COPY } else { FO_MOVE }, items, folder)?;
            changes.borrow_mut().extend(items.iter().map(|path| new_path(path, folder)));
        }
        Operation::Recycle { items } | Operation::Delete { items } => {
            run(FO_DELETE, items, "")?;
        }
        Operation::Restore { changes: wanted } => {
            for change in wanted {
                run(FO_MOVE, std::slice::from_ref(&change.from), &change.to)?;
                changes.borrow_mut().push(change.clone());
            }
        }
    }
    Ok(())
}

/// Removes the Recycle Bin's note about an item that has been taken out.
///
/// A deleted file is kept as `$Rxxxxxx.txt`, and where it came from is noted
/// in `$Ixxxxxx.txt`.  Windows normally removes both.
fn remove_bin_record(change: &Change) {
    let (folder, name) = split(&change.from);
    let is_in_bin = folder.to_lowercase().contains(r":\$recycle.bin\");
    if let Some(rest) = name.strip_prefix("$R").filter(|_| is_in_bin) {
        if !Path::new(&change.from).exists() {
            let _ = std::fs::remove_file(Path::new(folder).join(format!("$I{rest}")));
        }
    }
}

/// Listens to Windows' file operations, to learn what names were used.
#[implement(IFileOperationProgressSink)]
struct Sink {
    changes: Rc<RefCell<Vec<Change>>>,
}

impl Sink {
    fn note(&self, result: HRESULT, from: Ref<IShellItem>, to: Ref<IShellItem>) {
        if result.is_err() {
            return;
        }
        let path = |item: Ref<IShellItem>| {
            // SAFETY: Windows allocates the text, which is freed after copying.
            item.as_ref().and_then(|item| unsafe {
                // Items in the Recycle Bin may only offer the second form.
                let text = item
                    .GetDisplayName(SIGDN_FILESYSPATH)
                    .or_else(|_| item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING))
                    .ok()?;
                let path = text.to_string().ok();
                CoTaskMemFree(Some(text.0 as *const _));
                path
            })
        };
        if let (Some(from), Some(to)) = (path(from), path(to)) {
            self.changes.borrow_mut().push(Change { from, to });
        }
    }
}

// The methods take many arguments because Windows defines them that way.
#[allow(non_snake_case, clippy::too_many_arguments)]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn PostRenameItem(
        &self,
        _flags: u32,
        item: Ref<IShellItem>,
        _name: &PCWSTR,
        result: HRESULT,
        created: Ref<IShellItem>,
    ) -> Result<()> {
        self.note(result, item, created);
        Ok(())
    }

    fn PostMoveItem(
        &self,
        _flags: u32,
        item: Ref<IShellItem>,
        _folder: Ref<IShellItem>,
        _name: &PCWSTR,
        result: HRESULT,
        created: Ref<IShellItem>,
    ) -> Result<()> {
        self.note(result, item, created);
        Ok(())
    }

    fn PostCopyItem(
        &self,
        _flags: u32,
        item: Ref<IShellItem>,
        _folder: Ref<IShellItem>,
        _name: &PCWSTR,
        result: HRESULT,
        created: Ref<IShellItem>,
    ) -> Result<()> {
        self.note(result, item, created);
        Ok(())
    }

    fn PostDeleteItem(
        &self,
        _flags: u32,
        item: Ref<IShellItem>,
        result: HRESULT,
        created: Ref<IShellItem>,
    ) -> Result<()> {
        // `created` is the item in the Recycle Bin, if it went there.
        self.note(result, item, created);
        Ok(())
    }

    // Nothing is needed before each item, or for progress.

    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }

    fn FinishOperations(&self, _result: HRESULT) -> Result<()> {
        Ok(())
    }

    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }

    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }

    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }

    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }

    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }

    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }

    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}
