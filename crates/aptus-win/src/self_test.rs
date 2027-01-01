//! Checks the program by operating its real window: `aptus.exe --self-test`.
//!
//! Everything happens in a new temporary folder, with its own settings, so the
//! user's files and tabs are not touched.  Results go to `aptus-log.txt`, and
//! the exit code says whether everything passed.

use aptus_core::command::Command;
use aptus_core::helper_protocol::Request;
use aptus_core::listings::Failure;
use aptus_core::location::Location;
use aptus_core::menu::{Action, MenuItem};
use aptus_core::programs::{Lookup, Program, Search};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, GetWindow, PostMessageW, SetTimer, GW_CHILD, WM_CLOSE, WM_KEYDOWN, WM_SETTEXT,
};

use crate::app::{App, Options, TEST_TIMER};
use crate::options::{Page, Switch};
use crate::{log, shell};

/// How often to look whether a step has had its effect.
const INTERVAL_MS: u32 = 20;
const TIME_LIMIT: Duration = Duration::from_secs(20);

/// One thing to do, and what must become true as a result.
struct Check {
    name: &'static str,
    act: fn(&App, &Path),
    expect: fn(&App, &Path) -> bool,
}

/// Progress through the checks.
struct Progress {
    folder: PathBuf,
    next: Cell<usize>,
    /// When the current step was performed, if it has been.
    started: Cell<Option<Instant>>,
    has_passed: Cell<bool>,
}

thread_local! {
    /// Measurements from before a check.
    static TEXT_WIDTH: Cell<i32> = const { Cell::new(0) };
    static TABS_BOTTOM: Cell<i32> = const { Cell::new(0) };
    /// How many items were in the Recycle Bin before a check.
    static BIN_COUNT: Cell<Option<i64>> = const { Cell::new(None) };
    static PROGRESS: RefCell<Option<&'static Progress>> = const { RefCell::new(None) };
}

fn here(app: &App) -> Location {
    app.session.borrow().tab().pane().location.clone()
}

fn at(folder: &Path, name: &str) -> Location {
    Location::Path(folder.join(name).to_string_lossy().into_owned())
}

fn is_at(app: &App, folder: &Path, name: &str) -> bool {
    here(app) == at(folder, name)
}

/// The items of the right-click menu for the selection.
fn menu_texts(app: &App) -> Vec<String> {
    let text = |item: &MenuItem| match item {
        MenuItem::Command(command) => app.command_text(*command),
        MenuItem::Named(text, _) => text.clone(),
        MenuItem::Submenu(text, _) => app.translations.get(*text).to_string(),
        MenuItem::Separator => String::new(),
    };
    app.context_menu().iter().map(text).collect()
}

/// Replaces the text in the address box.
fn type_address(app: &App, text: &str) {
    let text = crate::win::wide(text);
    crate::win::send(app.address.get(), WM_SETTEXT, 0, text.as_ptr() as isize);
}

/// The names shown on the active side, headings excluded.
fn names(app: &App) -> Vec<String> {
    app.shown_names(app.active_side())
}

const CHECKS: &[Check] = &[
    Check {
        name: "shows the folder, with numbers in order",
        act: |app, folder| app.navigate(at(folder, "files")),
        expect: |app, _| names(app) == ["sub", "file2.txt", "file10.txt", "other.dat"],
    },
    Check {
        name: "sorts by size, largest first",
        act: |app, _| {
            app.run(Command::SortBySize);
            app.run(Command::SortDescending);
        },
        expect: |app, _| names(app) == ["sub", "other.dat", "file2.txt", "file10.txt"],
    },
    Check {
        name: "groups by type",
        act: |app, _| {
            app.run(Command::SortDescending);
            app.run(Command::SortByName);
            app.run(Command::GroupByType);
        },
        expect: |app, _| {
            (names(app) == ["sub", "other.dat", "file2.txt", "file10.txt"])
                && (app.row_count(app.active_side()) == 7)
        },
    },
    Check {
        name: "opens a selected folder",
        act: |app, _| {
            app.run(Command::GroupByNone);
            app.select_names(&["sub"]);
            app.run(Command::Open);
        },
        expect: |app, folder| is_at(app, folder, r"files\sub") && (names(app) == ["inside.txt"]),
    },
    Check {
        name: "goes up and selects the folder just left",
        act: |app, _| app.run(Command::Up),
        expect: |app, folder| {
            let selected = app.selection();
            is_at(app, folder, "files") && (selected.len() == 1) && (selected[0].1.name == "sub")
        },
    },
    Check {
        name: "selects nothing",
        act: |app, _| app.run(Command::SelectNone),
        expect: |app, _| app.selection().is_empty(),
    },
    Check {
        name: "notices that a type of file has another program",
        act: |app, _| {
            app.types.times_forgotten.set(0);
            // SAFETY: the call has no memory safety requirements.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        },
        expect: |app, _| app.types.times_forgotten.get() > 0,
    },
    Check {
        name: "has pictures for commands and programs",
        act: |app, _| {
            app.external.found.borrow_mut().insert(
                0,
                Search {
                    program: Program::Cmder,
                    path: Some(r"C:\windows\regedit.exe".to_string()),
                    tried: Vec::new(),
                },
            )
        },
        expect: |app, _| {
            let is_new = app.command_picture(Command::NewFolder).is_some_and(|new| new.has_plus);
            is_new
                && app.command_picture(Command::CmderHere).is_some_and(|picture| !picture.has_plus)
                && app.command_picture(Command::Refresh).is_none()
        },
    },
    Check {
        name: "changes the width of the text",
        act: |app, _| {
            // The program from the previous check does not really exist.
            app.external.found.borrow_mut().remove(0);
            let before = app.text_width("The width of some text");
            TEXT_WIDTH.set(before);
            app.run(Command::CondensedText);
        },
        expect: |app, _| app.text_width("The width of some text") > TEXT_WIDTH.get(),
    },
    Check {
        name: "puts tabs on further rows, without shortening them",
        act: |app, _| {
            app.run(Command::CondensedText);
            TABS_BOTTOM.set(app.areas().tabs.bottom);
            for _ in 0..40 {
                app.run(Command::NewTab);
            }
        },
        expect: |app, _| {
            let (first, last) = (app.tab_area(0), app.tab_area(40));
            first.zip(last).is_some_and(|(first, last)| {
                let has_same_width = (first.right - first.left) == (last.right - last.left);
                (last.top > first.top) && has_same_width
            }) && (app.areas().tabs.bottom > TABS_BOTTOM.get())
        },
    },
    Check {
        name: "goes back to one row of tabs",
        act: |app, _| {
            for _ in 0..40 {
                app.run(Command::CloseTab);
            }
        },
        expect: |app, _| app.areas().tabs.bottom == TABS_BOTTOM.get(),
    },
    Check {
        name: "goes back",
        act: |app, _| app.run(Command::Back),
        expect: |app, folder| is_at(app, folder, r"files\sub"),
    },
    Check {
        name: "a locked tab keeps its folder",
        act: |app, folder| {
            app.run(Command::LockTab);
            app.navigate(at(folder, "files"));
        },
        expect: |app, folder| {
            let session = app.session.borrow();
            (session.active_index() == 1)
                && (session.tabs().len() == 2)
                && (session.tabs()[0].pane().location == at(folder, r"files\sub"))
        },
    },
    Check {
        name: "a locked tab cannot be closed",
        act: |app, _| app.close_tab(0),
        expect: |app, _| app.session.borrow().tabs().len() == 2,
    },
    Check {
        name: "closes a tab and brings it back",
        act: |app, _| {
            app.run(Command::CloseTab);
            app.run(Command::UndoCloseTab);
        },
        expect: |app, folder| {
            (app.session.borrow().tabs().len() == 2) && is_at(app, folder, "files")
        },
    },
    Check {
        name: "remembers the selection of each tab",
        act: |app, _| {
            app.select_names(&["file2.txt", "other.dat"]);
            app.run(Command::NextTab);
            app.run(Command::PreviousTab);
        },
        expect: |app, _| app.selection().len() == 2,
    },
    Check {
        name: "adds up the selected sizes",
        act: |_, _| {},
        expect: |app, _| {
            let summary = app.summary();
            (summary.items == 4) && (summary.selected == 2) && (summary.selected_size == 303)
        },
    },
    Check {
        name: "shows the way to the current folder in the tree",
        act: |app, folder| app.navigate(at(folder, r"files\sub")),
        expect: |app, folder| {
            let rows = app.tree_rows(app.active_side());
            ["files", r"files\sub"]
                .iter()
                .all(|name| rows.iter().any(|row| row.location == at(folder, name)))
        },
    },
    Check {
        name: "clicking in the tree opens exactly the folder clicked",
        act: |app, _| {
            // Tablacus sometimes gets this wrong, so try every folder shown.
            let side = app.active_side();
            let locations: Vec<_> =
                app.tree_rows(side).into_iter().map(|row| row.location).collect();
            for location in locations {
                let before = app.tree_rows(side);
                let row = before.iter().rposition(|row| row.location == location);
                app.click_tree_row(side, row.unwrap_or_default());
                // Nothing may have closed: every row must still be there.
                let after = app.tree_rows(side);
                let is_kept =
                    before.iter().all(|old| after.iter().any(|new| new.location == old.location));
                if (here(app) != location) || (!is_kept) {
                    log::write(&format!("FAILED: clicked {location:?}, got {:?}", here(app)));
                }
            }
        },
        expect: |app, _| app.session.borrow().tabs().len() == 2,
    },
    Check {
        name: "notices a new file without being told",
        act: |app, folder| {
            app.navigate(at(folder, "live"));
            create_later(folder.join(r"live\new.txt"));
        },
        expect: |app, _| names(app) == ["new.txt"],
    },
    Check {
        name: "keeps the selection when a file appears above it",
        act: |app, folder| {
            app.select_names(&["new.txt"]);
            create_later(folder.join(r"live\another.txt"));
        },
        expect: |app, _| {
            let selected = app.selection();
            (names(app) == ["another.txt", "new.txt"])
                && (selected.len() == 1)
                && (selected[0].1.name == "new.txt")
        },
    },
    Check {
        name: "notices a deleted file",
        act: |_, folder| {
            let _ = fs::remove_file(folder.join(r"live\another.txt"));
        },
        expect: |app, _| names(app) == ["new.txt"],
    },
    Check {
        name: "says when a folder does not exist",
        act: |app, folder| app.navigate(at(folder, "nowhere")),
        expect: |app, _| app.failure_of(&here(app)) == Some(Failure::Missing),
    },
    Check {
        name: "shows the folder when it comes back",
        act: |_, folder| {
            let _ = fs::create_dir(folder.join("nowhere"));
        },
        expect: |app, folder| app.failure_of(&here(app)).is_none() && is_at(app, folder, "nowhere"),
    },
    Check {
        name: "creates a folder and starts naming it",
        act: |app, folder| {
            app.operations.answer.set(Some(true));
            app.navigate(at(folder, "work"));
            app.run(Command::NewFolder);
        },
        expect: |app, _| (!app.edit.get().is_invalid()) && (names(app).len() == 2),
    },
    Check {
        name: "gives it the name typed",
        act: |app, _| {
            crate::win::set_text_of_control(app.edit.get(), "made here");
            app.finish_editing(true);
        },
        expect: |app, _| names(app) == ["made here", "original.txt"],
    },
    Check {
        name: "refuses to rename over another file",
        act: |app, _| {
            app.run(Command::NewTextFile);
        },
        expect: |app, _| {
            if (!app.edit.get().is_invalid()) && (names(app).len() == 3) {
                crate::win::set_text_of_control(app.edit.get(), "original.txt");
                app.finish_editing(true);
            }
            let has_failed = app.message.borrow().is_some();
            has_failed && (names(app).len() == 3)
        },
    },
    Check {
        name: "undoes creating the text file",
        act: |app, _| app.run(Command::Undo),
        expect: |app, _| names(app) == ["made here", "original.txt"],
    },
    Check {
        name: "copies and pastes a file",
        act: |app, folder| {
            app.select_names(&["original.txt"]);
            app.run(Command::Copy);
            app.navigate(at(folder, r"work\made here"));
            app.run(Command::Paste);
        },
        expect: |app, folder| {
            let text = fs::read_to_string(folder.join(r"work\made here\original.txt"));
            (names(app) == ["original.txt"])
                && (app.selection().len() == 1)
                && text.is_ok_and(|text| text == "contents")
                && folder.join(r"work\original.txt").exists()
        },
    },
    Check {
        name: "cuts and pastes a file",
        act: |app, folder| {
            app.navigate(at(folder, "work"));
            app.select_names(&["moving.txt"]);
            let _ = fs::write(folder.join(r"work\moving.txt"), "moved");
            app.navigate(at(folder, "work"));
        },
        expect: |app, folder| {
            if is_at(app, folder, "work") && names(app).contains(&"moving.txt".to_string()) {
                app.select_names(&["moving.txt"]);
                app.run(Command::Cut);
                app.navigate(at(folder, r"work\made here"));
                app.run(Command::Paste);
            }
            (names(app) == ["moving.txt", "original.txt"])
                && (!folder.join(r"work\moving.txt").exists())
        },
    },
    Check {
        name: "undoes the move",
        act: |app, _| app.run(Command::Undo),
        expect: |app, folder| {
            (names(app) == ["original.txt"]) && folder.join(r"work\moving.txt").exists()
        },
    },
    Check {
        name: "tabs follow a renamed folder",
        act: |app, folder| {
            app.run(Command::Up);
            app.run(Command::LockTab);
            app.open_in_new_tabs(vec![at(folder, r"work\made here")]);
            app.run(Command::PreviousTab);
            app.select_names(&["made here"]);
            app.run(Command::Rename);
            crate::win::set_text_of_control(app.edit.get(), "renamed");
            app.finish_editing(true);
        },
        expect: |app, folder| {
            let session = app.session.borrow();
            let next = &session.tabs()[session.active_index() + 1];
            next.pane().location == at(folder, r"work\renamed")
        },
    },
    Check {
        name: "deletes to the Recycle Bin without asking",
        act: |app, _| {
            app.run(Command::LockTab);
            app.run(Command::NextTab);
            app.run(Command::CloseTab);
            app.navigate(Location::ThisPc);
        },
        expect: |app, folder| {
            let bin = || shell::recycle_bin_count(&here(app)).unwrap_or(0);
            let file = folder.join(r"work\moving.txt");
            if here(app) == Location::ThisPc {
                app.navigate(at(folder, "work"));
                return false;
            }
            if file.exists() {
                if BIN_COUNT.get().is_none() && names(app).contains(&"moving.txt".to_string()) {
                    BIN_COUNT.set(Some(bin()));
                    app.operations.questions.set(0);
                    app.select_names(&["moving.txt"]);
                    app.run(Command::Delete);
                }
                return false;
            }
            // Wine does not count what is in its bin.
            let is_counted = (bin() == 0) || (Some(bin() - 1) == BIN_COUNT.get());
            is_counted && (app.operations.questions.get() == 0)
        },
    },
    Check {
        name: "Shift+Delete deletes permanently, asking once",
        act: |app, _| {
            BIN_COUNT.set(shell::recycle_bin_count(&here(app)));
            app.operations.questions.set(0);
            app.select_names(&["original.txt"]);
            app.run(Command::DeletePermanently);
        },
        expect: |app, folder| {
            (!folder.join(r"work\original.txt").exists())
                && (names(app) == ["renamed"])
                && (shell::recycle_bin_count(&here(app)) == BIN_COUNT.get())
                && (app.operations.questions.get() == 1)
        },
    },
    Check {
        name: "does nothing if the answer is no",
        act: |app, _| {
            app.operations.answer.set(Some(false));
            app.select_names(&["renamed"]);
            app.run(Command::DeletePermanently);
        },
        expect: |app, folder| {
            (app.operations.questions.get() == 2) && folder.join(r"work\renamed").exists()
        },
    },
    Check {
        name: "reads the registry, where programs say where they are",
        act: |_, _| {},
        expect: |_, _| {
            let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
            let read = |key: &str, value: &str| crate::external::Computer.registry(key, value);
            // This one contains variables.
            let environment = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
            let shell = read(environment, "ComSpec").unwrap_or_default();
            read(key, "SystemRoot").is_some()
                && shell.to_lowercase().ends_with("cmd.exe")
                && (!shell.contains('%'))
        },
    },
    Check {
        name: "looks for other programs",
        act: |app, _| app.navigate(Location::ThisPc),
        expect: |app, _| !app.external.found.borrow().is_empty(),
    },
    Check {
        name: "leaves out programs that are missing",
        act: |app, folder| {
            app.navigate(at(folder, "work"));
        },
        expect: |app, folder| {
            if !is_at(app, folder, "work") || names(app).is_empty() {
                return false;
            }
            app.select_names(&["renamed"]);
            let menu = menu_texts(app);
            menu.contains(&"Copy as path".to_string())
                && (!menu.contains(&"Cmder here".to_string()))
        },
    },
    Check {
        name: "uses the settings as soon as they are saved",
        act: |app, folder| {
            let settings = format!(
                "[programs]\n7-zip = '{0}'\nbeyond-compare = '{0}'\ncygwin = '{0}'\n\
                 [menus]\nversion = 2\nfile = ['mine', 'compare-to-left', '7-zip', 'cygwin-here', 'open', 'two']\n\
                 [commands.mine]\nname = 'Mine'\nprogram = 'mine.exe'\narguments = ['{{path}}']\n\
                 [commands.two]\nname = 'Two'\nprogram = 'cmd.exe'\n\
                 arguments = ['/c', 'two', '{{path}}']\nfiles = ['FILE2*']",
                folder.join(r"files\file2.txt").display(),
            );
            let _ = fs::write(folder.join("aptus.toml"), settings);
            app.check_settings();
        },
        expect: |app, _| {
            app.external.settings.borrow().commands.contains_key("mine")
                && app.external.is_available(aptus_core::programs::Program::Cygwin)
        },
    },
    Check {
        name: "changes settings in the Options window, keeping the rest",
        act: |app, _| {
            app.run(Command::Options);
            for page in
                [Page::Programs, Page::Menu(0), Page::Commands, Page::AddressBox, Page::General]
            {
                app.show_page(page);
            }
            app.change_switch(Switch::Sounds, true);
            app.change_switch(Switch::Hidden, true);
            app.accept_options();
        },
        expect: |app, folder| {
            let text = fs::read_to_string(folder.join("aptus.toml")).unwrap_or_default();
            (!app.has_options())
                && app.external.settings.borrow().sounds.questions
                && app.external.settings.borrow().commands.contains_key("mine")
                && app.layout.borrow().show_hidden
                && text.contains("questions = true")
                && text.contains("file = ['mine', 'compare-to-left'")
        },
    },
    Check {
        name: "changes nothing if the Options window is cancelled",
        act: |app, _| {
            app.run(Command::ShowHidden);
            app.run(Command::Options);
            app.change_switch(Switch::Sounds, false);
            // SAFETY: the window belongs to this program.
            unsafe {
                let window = crate::options::find().unwrap_or_default();
                let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        },
        expect: |app, _| {
            (!app.has_options())
                && (!app.layout.borrow().show_hidden)
                && app.external.settings.borrow().sounds.questions
        },
    },
    Check {
        name: "starts programs with the right files",
        act: |app, folder| {
            app.external.recorded.replace(Some(Vec::new()));
            app.navigate(at(folder, "files"));
        },
        expect: |app, folder| {
            let folder = &folder.join("files");
            if !names(app).contains(&"file10.txt".to_string()) {
                return false;
            }
            app.external.recorded.replace(Some(Vec::new()));
            app.select_names(&["file2.txt"]);
            // This one is only for files with certain names.
            let is_offered = menu_texts(app).contains(&"Two".to_string());
            app.act(Action::Custom("two".to_string()));
            let two = app.external.recorded.replace(Some(Vec::new())).unwrap_or_default();
            let line = format!("/s /c \"two {}\"", folder.join("file2.txt").display());
            let is_right = two.iter().map(|launch| &launch.raw).eq([&line]);
            app.run(Command::SelectLeft);
            app.run(Command::CygwinHere);
            app.select_names(&["file10.txt"]);
            let texts = menu_texts(app);
            app.run(Command::CompareToLeft);
            app.act(Action::Archive(aptus_core::archive::ArchiveAction::AddZip));
            app.act(Action::Custom("mine".to_string()));
            let recorded = app.external.recorded.take().unwrap_or_default();
            let path = |name: &str| folder.join(name).to_string_lossy().into_owned();
            let arguments: Vec<_> =
                recorded.iter().map(|launch| launch.arguments.clone()).collect();
            is_offered
                && is_right
                && (texts == ["Mine", "Compare to “file2.txt”", "7-Zip", "Open"])
                && recorded.iter().all(|launch| launch.folder == folder.to_string_lossy())
                && (arguments
                    == [
                        vec!["-i".into(), "/Cygwin-Terminal.ico".into(), "-".into()],
                        vec![path("file2.txt"), path("file10.txt")],
                        vec![
                            "a".into(),
                            "-tzip".into(),
                            "--".into(),
                            path("file10.zip"),
                            path("file10.txt"),
                        ],
                        vec![path("file10.txt")],
                    ])
        },
    },
    Check {
        name: "lists what was found",
        act: |app, _| app.run(Command::CheckPrograms),
        expect: |app, _| {
            let report = app.programs_report();
            crate::report::find().is_ok()
                && report.contains("Beyond Compare: found")
                && report.contains("Cmder: NOT FOUND")
        },
    },
    Check {
        name: "Escape closes the list",
        act: |_, _| {
            // SAFETY: the calls accept any window handle.
            unsafe {
                if let Ok(edit) =
                    crate::report::find().and_then(|window| GetWindow(window, GW_CHILD))
                {
                    let _ = PostMessageW(
                        Some(edit),
                        WM_KEYDOWN,
                        WPARAM(VK_ESCAPE.0 as usize),
                        LPARAM(0),
                    );
                }
            }
        },
        expect: |_, _| crate::report::find().is_err(),
    },
    Check {
        name: "creates a shortcut",
        act: |app, _| {
            app.select_names(&["file2.txt"]);
            app.run(Command::CreateShortcut);
        },
        expect: |app, _| names(app).contains(&"file2.txt - Shortcut.lnk".to_string()),
    },
    Check {
        name: "lists the drives",
        act: |app, _| app.navigate(Location::ThisPc),
        expect: |app, _| !names(app).is_empty(),
    },
    Check {
        name: "switches to dark mode and back",
        act: |app, _| app.run(Command::DarkMode),
        expect: |app, _| {
            app.run(Command::DarkMode);
            !app.theme().is_dark
        },
    },
    Check {
        name: "completes a path with Tab",
        act: |app, folder| {
            app.run(Command::EditAddress);
            type_address(app, &format!(r"{}\LI", folder.display()));
            app.complete_address();
        },
        expect: |app, folder| {
            let text = crate::win::text_of_control(app.address.get());
            text == format!(r"{}\live\", folder.display())
        },
    },
    Check {
        name: "goes to a typed folder, relative to the current one",
        act: |app, folder| {
            app.navigate(at(folder, r"files\sub"));
            type_address(app, "../../live");
            app.open_typed_address();
        },
        expect: |app, folder| is_at(app, folder, "live"),
    },
    Check {
        name: "goes to a typed folder that does not exist",
        act: |app, folder| {
            type_address(app, &format!("{}/none/", folder.display()));
            app.open_typed_address();
        },
        expect: |app, folder| is_at(app, folder, "none"),
    },
    Check {
        name: "runs a typed command in the current folder",
        act: |app, folder| {
            app.navigate(at(folder, "live"));
            app.external.recorded.replace(Some(Vec::new()));
            type_address(app, "dir \"a b\" /w");
            app.open_typed_address();
        },
        expect: |app, folder| {
            let is_right = app.external.recorded.borrow().iter().flatten().any(|launch| {
                (launch.program == "cmd.exe")
                    && (launch.raw == r#"/s /k "dir "a b" /w""#)
                    && (launch.folder == folder.join("live").to_string_lossy())
            });
            if is_right {
                app.external.recorded.replace(None);
            }
            is_right && is_at(app, folder, "live")
        },
    },
    Check {
        name: "starts a program that has its own window without a console",
        act: |app, _| {
            app.external.recorded.replace(Some(Vec::new()));
            type_address(app, "> notepad a b.txt");
            app.open_typed_address();
        },
        expect: |app, _| {
            let is_right = app.external.recorded.borrow().iter().flatten().any(|launch| {
                launch.program.to_lowercase().ends_with(r"\notepad.exe")
                    && (launch.raw == "a b.txt")
            });
            if is_right {
                app.external.recorded.replace(None);
            }
            is_right
        },
    },
    Check {
        name: "filters a folder, and forgets that on leaving",
        act: |app, folder| {
            app.navigate(at(folder, "files"));
            let text = crate::win::wide("LE10");
            crate::win::send(app.filter.get(), WM_SETTEXT, 0, text.as_ptr() as isize);
        },
        expect: |app, folder| {
            let is_filtered = names(app) == ["file10.txt"];
            if is_filtered {
                app.navigate(at(folder, "live"));
                app.navigate(at(folder, "files"));
            }
            is_filtered && (names(app).len() > 1)
        },
    },
    Check {
        name: "clears the filter to show a new file",
        act: |app, folder| {
            app.navigate(at(folder, "live"));
            let text = crate::win::wide("zzz");
            crate::win::send(app.filter.get(), WM_SETTEXT, 0, text.as_ptr() as isize);
            app.run(Command::NewTextFile);
        },
        expect: |app, _| {
            let is_renaming = !app.edit.get().is_invalid();
            if is_renaming {
                app.finish_editing(false);
            }
            is_renaming && app.session.borrow().tab().pane().filter.is_empty()
        },
    },
    Check {
        name: "adds a favourite and goes to it",
        act: |app, folder| {
            app.navigate(at(folder, "live"));
            app.run(Command::ToggleFavourite);
            app.navigate(at(folder, "files"));
            let bar = app.menu_bar();
            let favourites =
                bar.iter().find(|(title, _)| *title == aptus_core::i18n::Text::MenuFavourites);
            let last = favourites.and_then(|(_, items)| items.last().cloned());
            if let Some(MenuItem::Named(_, action)) = last {
                app.act(action);
            }
        },
        expect: |app, folder| is_at(app, folder, "live") && (!names(app).is_empty()),
    },
    Check {
        name: "keeps pinned folders above the tree, or in it",
        act: |app, _| app.run(Command::TogglePin),
        expect: |app, folder| {
            let live = at(folder, "live");
            let is_first = |app: &App| {
                app.tree_rows(0).first().is_some_and(|row| row.is_pinned && (row.location == live))
            };
            let is_fixed = app.fixed_pins(0).iter().any(|(_, pin)| *pin == live);
            let is_fixed_only = is_fixed && (!is_first(app));
            app.run(Command::KeepPinsVisible);
            let is_in_tree = app.fixed_pins(0).is_empty() && is_first(app);
            app.run(Command::KeepPinsVisible);
            app.run(Command::TogglePin);
            is_fixed_only && is_in_tree && app.fixed_pins(0).is_empty() && (!is_first(app))
        },
    },
    Check {
        name: "splits the tab, and uses the other side",
        act: |app, folder| {
            app.navigate(at(folder, "files"));
            app.run(Command::SplitView);
            app.run(Command::OtherSide);
            app.navigate(at(folder, "live"));
        },
        expect: |app, folder| {
            (app.active_side() == 1)
                && (app.location_of(0) == Some(at(folder, "files")))
                && is_at(app, folder, "live")
                && app.shown_names(0).contains(&"file2.txt".to_string())
                && (!names(app).is_empty())
                && (app.list_area(0).right <= app.side_area(1).left)
        },
    },
    Check {
        name: "keeps the active side when joined",
        act: |app, _| app.run(Command::SplitView),
        expect: |app, folder| is_at(app, folder, "live") && app.location_of(1).is_none(),
    },
    Check {
        name: "shows large icons, and returns to details",
        act: |app, _| {
            app.run(Command::GroupByType);
            app.run(Command::ViewLargeIcons);
        },
        expect: |app, _| {
            // There are no headings among icons.
            let has_only_files = app.row_count(app.active_side()) == names(app).len();
            let is_large = app.command_state(Command::ViewLargeIcons).is_checked;
            app.run(Command::ViewDetails);
            let has_headings = app.row_count(app.active_side()) > names(app).len();
            app.run(Command::GroupByNone);
            has_only_files && is_large && has_headings
        },
    },
    Check {
        name: "asks about pictures over icons",
        act: |app, folder| {
            let _ = fs::write(folder.join(r"live\a marked file.txt"), "x");
            app.navigate(at(folder, "live"));
        },
        expect: |app, folder| {
            let path = |name: &str| folder.join("live").join(name).to_string_lossy().into_owned();
            // Asking also starts looking, in case nothing has been drawn.
            app.overlay_of(&path("a marked file.txt")).is_some()
                && app.overlay_of(&path("other.txt")).is_none()
        },
    },
    Check {
        name: "lists phones with the drives",
        act: |app, _| app.navigate(Location::ThisPc),
        expect: |app, _| names(app).contains(&"Test phone".to_string()),
    },
    Check {
        name: "looks inside a phone",
        act: |app, _| {
            let phone = Location::from_text(r"phone:Test phone\Storage");
            app.navigate(phone);
        },
        expect: |app, _| names(app) == ["DCIM", "photo.txt"],
    },
    Check {
        name: "offers only what works on a phone",
        act: |app, _| app.select_names(&["photo.txt"]),
        expect: |app, _| {
            let is_possible = |command: Command| app.command_state(command).is_enabled;
            is_possible(Command::Copy)
                && is_possible(Command::Delete)
                && (!is_possible(Command::Cut))
                && (!is_possible(Command::Rename))
                && (!is_possible(Command::NewFolder))
        },
    },
    Check {
        name: "copies from a phone",
        act: |app, folder| {
            app.run(Command::Copy);
            app.navigate(at(folder, "live"));
            app.run(Command::Paste);
        },
        expect: |app, folder| {
            let copy = folder.join(r"live\photo.txt");
            fs::read_to_string(copy).is_ok_and(|text| text == "a photo")
                && names(app).contains(&"photo.txt".to_string())
        },
    },
    Check {
        name: "copies to a phone, even if the file was cut",
        act: |app, _| {
            app.select_names(&["new.txt"]);
            app.run(Command::Cut);
            app.navigate(Location::from_text(r"phone:Test phone\Storage\DCIM"));
            app.run(Command::Paste);
        },
        expect: |app, folder| (names(app) == ["new.txt"]) && folder.join(r"live\new.txt").exists(),
    },
    Check {
        name: "never deletes the whole storage of a phone",
        act: |app, _| {
            app.operations.answer.set(Some(true));
            app.operations.questions.set(0);
            app.navigate(Location::from_text("phone:Test phone"));
        },
        expect: |app, folder| {
            if names(app) != ["Storage"] {
                return false;
            }
            app.select_names(&["Storage"]);
            app.run(Command::Delete);
            app.run(Command::DeletePermanently);
            let is_safe = (app.operations.questions.get() == 0)
                && folder.join(r"phones\Test phone\Storage").exists();
            app.navigate(Location::from_text(r"phone:Test phone\Storage\DCIM"));
            is_safe
        },
    },
    Check {
        name: "deletes from a phone, asking once",
        act: |app, _| {
            app.operations.questions.set(0);
        },
        expect: |app, folder| {
            // The folder may still be opening.
            if names(app) == ["new.txt"] && (app.operations.questions.get() == 0) {
                app.select_names(&["new.txt"]);
                app.run(Command::Delete);
                return false;
            }
            let file = folder.join(r"phones\Test phone\Storage\DCIM\new.txt");
            (!file.exists()) && names(app).is_empty() && (app.operations.questions.get() == 1)
        },
    },
    Check {
        name: "opens a copy of a file on a phone",
        act: |app, _| {
            app.navigate(Location::from_text(r"phone:Test phone\Storage"));
            let photo = Location::from_text(r"phone:Test phone\Storage\photo.txt");
            app.open_from_phone(vec![photo]);
        },
        // Wine may have nothing that opens it, so look for the copy instead.
        expect: |_, _| remove_photo_copy(),
    },
    Check {
        name: "waits for a phone that is not connected",
        act: |app, _| app.navigate(Location::from_text(r"phone:Another\Storage\DCIM")),
        expect: |app, _| app.failure_of(&here(app)) == Some(Failure::Unavailable),
    },
    Check {
        name: "saves the tabs",
        act: |app, folder| app.navigate(at(folder, r"files\sub")),
        expect: |app, _| {
            let text = fs::read_to_string(app.state_file()).unwrap_or_default();
            aptus_core::state::State::from_text(&text, Location::ThisPc)
                .is_some_and(|state| state.session.tab().pane().location == here(app))
        },
    },
    Check { name: "starts the helper", act: |_, _| {}, expect: |app, _| app.helper.is_ready.get() },
    Check {
        name: "recovers when the helper crashes",
        act: |app, _| app.ask_helper(&Request::Crash),
        expect: |app, _| (app.helper.failures.get() == 1) && app.helper.is_ready.get(),
    },
    Check {
        name: "opens a folder of 10,000 files",
        act: |app, folder| app.navigate(at(folder, "many")),
        expect: |app, _| app.summary().items == 10_000,
    },
];

/// Creates a file a moment later, as another program might.
fn create_later(path: PathBuf) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        let _ = fs::write(path, "x");
    });
}

/// Creates the files used by the checks.
fn prepare(folder: &Path) -> std::io::Result<()> {
    // This fails if the folder exists, so we can never fill, and later
    // delete, a folder that belongs to something else.
    fs::create_dir(folder)?;
    fs::create_dir_all(folder.join(r"files\sub"))?;
    fs::create_dir(folder.join("live"))?;
    fs::create_dir(folder.join("work"))?;
    fs::write(folder.join(r"work\original.txt"), "contents")?;
    fs::write(folder.join(r"files\sub\inside.txt"), "x")?;
    fs::write(folder.join(r"files\file2.txt"), "abc")?;
    fs::write(folder.join(r"files\file10.txt"), "a")?;
    fs::write(folder.join(r"files\other.dat"), "x".repeat(300))?;
    fs::create_dir(folder.join("many"))?;
    // This takes several seconds, so do it while the earlier checks run.
    let many = folder.join("many");
    std::thread::spawn(move || {
        for index in 0..10_000 {
            if fs::File::create(many.join(format!("file {index}.txt"))).is_err() {
                return;
            }
        }
    });
    Ok(())
}

/// Finds the copy of a photo made for opening it, and removes it.
fn remove_photo_copy() -> bool {
    let is_copy = |folder: &std::path::PathBuf| {
        let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let photo = folder.join("photo.txt");
        name.starts_with("aptus-phone-")
            && fs::metadata(&photo).is_ok_and(|details| details.permissions().readonly())
            && fs::read_to_string(&photo).is_ok_and(|text| text == "a photo")
    };
    let Ok(items) = fs::read_dir(std::env::temp_dir()) else {
        return false;
    };
    let Some(folder) = items.flatten().map(|item| item.path()).find(is_copy) else {
        return false;
    };
    // Files that are read-only cannot be removed.
    let photo = folder.join("photo.txt");
    if let Ok(details) = fs::metadata(&photo) {
        let mut permissions = details.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        let _ = fs::set_permissions(&photo, permissions);
    }
    let _ = fs::remove_file(&photo);
    let _ = fs::remove_dir(&folder);
    true
}

/// Runs every check, then ends the program.
pub fn run() {
    let folder = std::env::temp_dir().join(format!("aptus-self-test-{}", std::process::id()));
    if let Err(error) = prepare(&folder) {
        log::write(&format!("Self-test FAILED: could not create the test files: {error}"));
        std::process::exit(1);
    }
    let progress: &'static Progress = Box::leak(Box::new(Progress {
        folder: folder.clone(),
        next: Cell::new(0),
        started: Cell::new(None),
        has_passed: Cell::new(false),
    }));
    PROGRESS.set(Some(progress));
    let phones = folder.join("phones");
    let storage = phones.join(r"Test phone\Storage");
    let _ = fs::create_dir_all(storage.join("DCIM"));
    let _ = fs::write(storage.join("photo.txt"), "a photo");
    std::env::set_var(crate::phone_process::TEST_VARIABLE, &phones);
    let state_file = folder.join("aptus-state.toml");
    let settings_file = folder.join("aptus.toml");
    crate::app::run(Options { folders: Vec::new(), state_file, settings_file, is_self_test: true });
    let _ = fs::remove_dir_all(&folder);
    let passed = progress.has_passed.get();
    log::write(if passed { "Self-test passed" } else { "Self-test FAILED" });
    std::process::exit(if passed { 0 } else { 1 });
}

/// Begins working through the checks once the window exists.
pub fn start(app: &App) {
    // SAFETY: the timer belongs to our window.
    unsafe { SetTimer(Some(app.window.get()), TEST_TIMER, INTERVAL_MS, None) };
}

/// Performs the next step, or looks whether the current one has worked.
pub fn tick(app: &App) {
    let Some(progress) = PROGRESS.with(|progress| *progress.borrow()) else {
        return;
    };
    let index = progress.next.get();
    let Some(check) = CHECKS.get(index) else {
        progress.has_passed.set(true);
        finish(app);
        return;
    };
    let Some(started) = progress.started.get() else {
        progress.started.set(Some(Instant::now()));
        (check.act)(app, &progress.folder);
        return;
    };
    if (check.expect)(app, &progress.folder) {
        log::timing(&format!("Passed: {}", check.name), started.elapsed());
        progress.started.set(None);
        progress.next.set(index + 1);
    } else if started.elapsed() > TIME_LIMIT {
        log::write(&format!("FAILED: {}", check.name));
        log::write(&format!("  At {:?}, showing {:?}", here(app), names(app).iter().take(9)));
        finish(app);
    }
}

fn finish(app: &App) {
    // SAFETY: the window is ours and this is the thread that made it.
    let _ = unsafe { DestroyWindow(app.window.get()) };
}
