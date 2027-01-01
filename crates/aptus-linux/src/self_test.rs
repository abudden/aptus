//! Checks the program by operating its real window: `aptus --self-test`.
//!
//! Everything happens in a new temporary folder, with its own settings, so the
//! user's files and tabs are not touched.  The exit code says whether
//! everything passed.

use aptus_core::command::Command;
use aptus_core::listings::Failure;
use aptus_core::location::Location;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use crate::app::{self, App, Event, TabAction, TreeAction};
use crate::bridge::ffi;
use crate::files::text_of;

/// How often to look whether a step has had its effect.
const INTERVAL_MS: i32 = 20;
const TIME_LIMIT: Duration = Duration::from_secs(10);

/// One thing to do, and what must become true as a result.
struct Check {
    name: &'static str,
    act: fn(&Path),
    expect: fn(&App, &Path) -> bool,
}

fn at(folder: &Path, name: &str) -> Location {
    Location::path(text_of(&folder.join(name)))
}

fn is_at(app: &App, folder: &Path, name: &str) -> bool {
    app.location() == at(folder, name)
}

fn go(folder: &Path, name: &str) {
    app::with(|app| app.navigate(at(folder, name)));
}

fn run(command: Command) {
    app::handle(Event::Command { command, folder: None });
}

fn select(names: &[&str]) {
    app::with(|app| app.select_names(names));
}

fn selected(app: &App) -> Vec<String> {
    app.selection().into_iter().map(|(_, entry)| entry.name).collect()
}

fn enter_address(text: &str) {
    ffi::type_address(text);
    app::handle(Event::AddressEntered(ffi::address_text()));
}

/// Types a name in the box that is open for it.
fn enter_name(name: &str) {
    app::handle(Event::NameEntered { name: name.to_string(), has_left: false });
}

/// Presses a button of the question on screen.
fn answer(button: usize) {
    if let Some(number) = app::with(|app| app.operations.question()) {
        app::handle(Event::Answered { number, button, is_for_all: true });
    }
}

/// A name that is not text, which Linux allows.
const ODD_NAME: &[u8] = b"caf\xe9";

fn odd_name() -> String {
    text_of(Path::new(std::ffi::OsStr::from_bytes(ODD_NAME)))
}

const CHECKS: &[Check] = &[
    Check {
        name: "shows a folder, with numbers in order and hidden files left out",
        act: |folder| go(folder, "files"),
        expect: |app, _| app.shown_names() == ["sub", "file2.txt", "file10.txt", "other.dat"],
    },
    Check {
        name: "shows hidden files",
        act: |_| run(Command::ShowHidden),
        expect: |app, _| app.shown_names().contains(&".hidden".to_string()),
    },
    Check {
        name: "hides them again",
        act: |_| run(Command::ShowHidden),
        expect: |app, _| app.shown_names().len() == 4,
    },
    Check {
        name: "sorts by size, largest first",
        act: |_| {
            run(Command::SortBySize);
            run(Command::SortDescending);
        },
        expect: |app, _| app.shown_names() == ["sub", "other.dat", "file2.txt", "file10.txt"],
    },
    Check {
        name: "sorts by name after clicking its heading",
        act: |_| app::handle(Event::Sort(0)),
        expect: |app, _| app.shown_names() == ["sub", "file2.txt", "file10.txt", "other.dat"],
    },
    Check {
        name: "selects everything with the keyboard",
        act: |_| {
            ffi::focus_list();
            ffi::press_keys("Ctrl+A");
        },
        expect: |app, _| selected(app).len() == 4,
    },
    Check {
        name: "keeps the selection when something else appears",
        act: |folder| {
            select(&["other.dat"]);
            fs::write(folder.join("files/file1.txt"), "x").expect("the folder can be written to");
        },
        expect: |app, _| (app.shown_names().len() == 5) && (selected(app) == ["other.dat"]),
    },
    Check {
        name: "notices that a file has grown",
        act: |folder| {
            fs::write(folder.join("files/file1.txt"), "longer").expect("the file can be written");
            select(&["file1.txt"]);
        },
        expect: |app, _| app.selection().first().is_some_and(|(_, entry)| entry.size == 6),
    },
    Check {
        name: "notices that a file has gone",
        act: |folder| fs::remove_file(folder.join("files/file1.txt")).expect("it can be removed"),
        expect: |app, _| (app.shown_names().len() == 4) && selected(app).is_empty(),
    },
    Check {
        name: "opens the selected folder with Enter",
        act: |_| {
            select(&["sub"]);
            ffi::focus_list();
            ffi::press_keys("Enter");
        },
        expect: |app, folder| {
            is_at(app, folder, "files/sub") && (app.shown_names() == ["inside.txt"])
        },
    },
    Check {
        name: "goes up and selects the folder just left",
        act: |_| ffi::press_keys("Alt+Up"),
        expect: |app, folder| is_at(app, folder, "files") && (selected(app) == ["sub"]),
    },
    Check {
        name: "goes back",
        act: |_| ffi::press_keys("Backspace"),
        expect: |app, folder| is_at(app, folder, "files/sub"),
    },
    Check {
        name: "goes forward",
        act: |_| run(Command::Forward),
        expect: |app, folder| is_at(app, folder, "files"),
    },
    Check {
        name: "opens a typed path",
        act: |folder| enter_address(at(folder, "other").text()),
        expect: |app, folder| is_at(app, folder, "other"),
    },
    Check {
        name: "opens a path relative to the folder",
        act: |_| enter_address("../files/sub"),
        expect: |app, folder| is_at(app, folder, "files/sub"),
    },
    Check {
        name: "tells capital letters apart",
        act: |folder| go(folder, "FILES"),
        expect: |app, folder| app.listings.failure(&at(folder, "FILES")) == Some(Failure::Missing),
    },
    Check {
        name: "shows the folder as soon as it exists",
        act: |folder| fs::create_dir(folder.join("FILES")).expect("it can be created"),
        expect: |app, folder| {
            app.listings.failure(&at(folder, "FILES")).is_none() && is_at(app, folder, "FILES")
        },
    },
    Check {
        name: "completes a name with Tab",
        act: |folder| {
            ffi::type_address(at(folder, "oth").text());
            app::handle(Event::AddressTab(ffi::address_text()));
        },
        expect: |_, folder| ffi::address_text() == format!("{}/", at(folder, "other").text()),
    },
    Check {
        name: "says that nothing matches",
        act: |folder| {
            ffi::type_address(at(folder, "xyz").text());
            app::handle(Event::AddressTab(ffi::address_text()));
        },
        expect: |app, _| app.message().is_some(),
    },
    Check {
        name: "shows a name that is not text, and opens it",
        act: |folder| {
            let place = at(folder, "odd").child(&odd_name());
            app::with(|app| app.navigate(place));
        },
        expect: |app, _| app.shown_names() == ["within.txt"],
    },
    Check {
        name: "explains when a folder cannot be opened",
        // Nothing is private from the administrator, as in a container.
        act: |folder| go(folder, "files/file2.txt"),
        expect: |app, folder| app.listings.failure(&at(folder, "files/file2.txt")).is_some(),
    },
    Check {
        name: "creates a folder and offers to name it",
        act: |folder| {
            go(folder, "other");
            run(Command::NewFolder);
        },
        expect: |app, _| (app.shown_names().len() == 1) && app.operations.is_renaming(),
    },
    Check {
        name: "refuses a name that is not allowed",
        act: |_| enter_name("a/b"),
        expect: |app, _| app.message().is_some() && app.operations.is_renaming(),
    },
    Check {
        name: "gives it the name that was typed",
        act: |_| enter_name("made"),
        expect: |app, _| (app.shown_names() == ["made"]) && (selected(app) == ["made"]),
    },
    Check {
        name: "undoes the new name and then the new folder",
        act: |_| {
            run(Command::Undo);
            ffi::process_events(200);
            run(Command::Undo);
        },
        expect: |app, _| app.shown_names().is_empty(),
    },
    Check {
        name: "copies and pastes",
        act: |folder| {
            fs::write(folder.join("files/one.txt"), "one").expect("the file can be written");
            go(folder, "files");
            ffi::process_events(200);
            select(&["one.txt", "sub"]);
            run(Command::Copy);
            go(folder, "other");
            run(Command::Paste);
        },
        expect: |app, folder| {
            (app.shown_names() == ["sub", "one.txt"])
                && (selected(app).len() == 2)
                && folder.join("files/one.txt").exists()
        },
    },
    Check {
        name: "asks when a name is taken",
        act: |_| run(Command::Paste),
        expect: |app, _| app.operations.question().is_some(),
    },
    Check {
        name: "keeps both, for every file",
        // The buttons are Replace, Keep both, Skip and Cancel.
        act: |_| answer(1),
        expect: |app, _| app.shown_names().contains(&"one (2).txt".to_string()),
    },
    Check {
        name: "moves to the wastebasket without asking",
        act: |_| {
            select(&["one (2).txt"]);
            run(Command::Delete);
        },
        expect: |app, _| {
            (!app.shown_names().contains(&"one (2).txt".to_string()))
                && app.operations.question().is_none()
        },
    },
    Check {
        name: "brings it back",
        act: |_| run(Command::Undo),
        expect: |app, _| app.shown_names().contains(&"one (2).txt".to_string()),
    },
    Check {
        name: "asks before deleting for good",
        act: |_| {
            select(&["one (2).txt"]);
            run(Command::DeletePermanently);
        },
        expect: |app, _| app.operations.question().is_some(),
    },
    Check {
        name: "does nothing if the answer is no",
        act: |_| {
            answer(1);
            ffi::process_events(200);
        },
        expect: |app, _| app.shown_names().contains(&"one (2).txt".to_string()),
    },
    Check {
        name: "deletes if the answer is yes",
        act: |_| {
            run(Command::DeletePermanently);
            answer(0);
        },
        expect: |app, _| !app.shown_names().contains(&"one (2).txt".to_string()),
    },
    Check {
        name: "cuts and pastes",
        act: |folder| {
            select(&["one.txt"]);
            run(Command::Cut);
            go(folder, "files/sub");
            run(Command::Paste);
        },
        expect: |app, folder| {
            app.shown_names().contains(&"one.txt".to_string())
                && (!folder.join("other/one.txt").exists())
                && app.operations.cut.is_empty()
        },
    },
    Check {
        name: "undoes the move",
        act: |_| run(Command::Undo),
        expect: |app, folder| {
            (app.shown_names() == ["inside.txt"]) && folder.join("other/one.txt").exists()
        },
    },
    Check {
        name: "moves what is dropped on a folder",
        act: |folder| {
            let file = at(folder, "other/one.txt");
            app::handle(Event::Drag(aptus_core::linux_files::to_uri(file.text())));
            let place = at(folder, "other/sub");
            let effect = app::with(|app| app.drag_effect(&place, false, false));
            if let Some(effect) = effect {
                app::handle(Event::Drop { folder: place, effect });
            }
        },
        expect: |_, folder| {
            folder.join("other/sub/one.txt").exists() && (!folder.join("other/one.txt").exists())
        },
    },
    Check {
        name: "forgets the folder whose menu was closed",
        act: |folder| {
            app::handle(Event::Tree { action: TreeAction::Menu, place: at(folder, "other/sub") });
            app::handle(Event::MenuClosed);
        },
        expect: |app, _| app.selection().is_empty() && app.menu_folder.is_none(),
    },
    Check {
        name: "creates a link",
        act: |_| {
            select(&["inside.txt"]);
            run(Command::CreateShortcut);
        },
        expect: |app, folder| {
            let link = folder.join("files/sub/Link to inside.txt");
            (app.shown_names().len() == 2)
                && fs::read_link(link).is_ok_and(|to| to == folder.join("files/sub/inside.txt"))
        },
    },
    Check {
        name: "opens a new tab beside this one",
        act: |folder| {
            go(folder, "files");
            ffi::press_keys("Ctrl+T");
        },
        expect: |app, folder| {
            (app.session.tabs().len() == 2)
                && (app.session.active_index() == 1)
                && is_at(app, folder, "files")
        },
    },
    Check {
        name: "moves the tab",
        act: |folder| {
            go(folder, "other");
            app::handle(Event::Tab { action: TabAction::MoveTo(0), index: 1 });
        },
        expect: |app, folder| (app.session.active_index() == 0) && is_at(app, folder, "other"),
    },
    Check {
        name: "gives the tab a name",
        act: |_| {
            run(Command::RenameTab);
            app::handle(Event::Edited("Mine".to_string()));
        },
        expect: |app, _| app.session.tab().custom_name.as_deref() == Some("Mine"),
    },
    Check {
        name: "closes the tab",
        act: |_| ffi::press_keys("Ctrl+W"),
        expect: |app, folder| (app.session.tabs().len() == 1) && is_at(app, folder, "files"),
    },
    Check {
        name: "opens the closed tab again",
        act: |_| run(Command::UndoCloseTab),
        expect: |app, _| app.session.tab().custom_name.as_deref() == Some("Mine"),
    },
    Check {
        name: "opens a folder in the tree without going there",
        act: |folder| {
            let place = at(folder, "files");
            app::handle(Event::Tree { action: TreeAction::Open, place });
        },
        expect: |app, folder| {
            let pane = app.session.tab().pane();
            pane.expanded.contains(&at(folder, "files"))
                && is_at(app, folder, "other")
                && app.listings.subfolders(&at(folder, "files")).is_some_and(|all| all.len() == 1)
        },
    },
    Check {
        name: "goes to a folder in the tree",
        act: |folder| {
            let place = at(folder, "files/sub");
            app::handle(Event::Tree { action: TreeAction::Go, place });
        },
        expect: |app, folder| is_at(app, folder, "files/sub"),
    },
    Check {
        name: "pins it, and adds it to the favourites",
        act: |_| {
            run(Command::TogglePin);
            run(Command::ToggleFavourite);
        },
        expect: |app, folder| {
            let place = [at(folder, "files/sub")];
            (app.bookmarks.pinned == place) && (app.bookmarks.favourites == place)
        },
    },
    Check {
        name: "lists the drives",
        act: |_| enter_address(app::text("place.this-pc")),
        expect: |app, _| (app.location() == Location::ThisPc) && (!app.shown_names().is_empty()),
    },
    Check {
        name: "opens a drive",
        act: |_| {
            select(&[app::text("drive.system")]);
            run(Command::Open);
        },
        expect: |app, _| {
            (app.location() == Location::path("/"))
                && app.shown_names().contains(&"usr".to_string())
        },
    },
    Check {
        name: "changes the appearance",
        act: |_| {
            run(Command::DarkMode);
            run(Command::ShowTree);
        },
        expect: |app, _| app.layout.dark && (!app.session.tab().tree_visible),
    },
    Check {
        name: "saves what is open",
        act: |_| {},
        expect: |_, folder| {
            let saved = fs::read_to_string(folder.join("aptus-state.toml")).unwrap_or_default();
            saved.contains("dark = true") && saved.contains("Mine")
        },
    },
    Check {
        name: "opens 100,000 files quickly",
        act: |folder| go(folder, "many"),
        expect: |app, _| app.shown_names().len() == MANY,
    },
];

const MANY: usize = 100_000;

/// Creates the files that the checks use.
fn prepare(folder: &Path) -> std::io::Result<()> {
    for name in ["files/sub", "other", "many"] {
        fs::create_dir_all(folder.join(name))?;
    }
    let odd = folder.join("odd").join(std::ffi::OsStr::from_bytes(ODD_NAME));
    fs::create_dir_all(&odd)?;
    fs::write(odd.join("within.txt"), "")?;
    fs::write(folder.join("files/file2.txt"), "22")?;
    fs::write(folder.join("files/file10.txt"), "1")?;
    fs::write(folder.join("files/other.dat"), "other")?;
    fs::write(folder.join("files/.hidden"), "")?;
    fs::write(folder.join("files/sub/inside.txt"), "")?;
    for number in 0..MANY {
        fs::File::create(folder.join(format!("many/file {number}.txt")))?;
    }
    Ok(())
}

/// Creates a folder that nothing else uses.
fn create_folder() -> std::io::Result<PathBuf> {
    let folder = std::env::temp_dir().join(format!("aptus-self-test-{}", std::process::id()));
    fs::create_dir(&folder)?;
    // The system may reach its folder for temporary files through a link.
    fs::canonicalize(folder)
}

fn perform(check: &Check, folder: &Path) -> bool {
    let started = Instant::now();
    (check.act)(folder);
    loop {
        ffi::process_events(INTERVAL_MS);
        if app::with(|app| (check.expect)(app, folder)) {
            println!("passed: {} ({} ms)", check.name, started.elapsed().as_millis());
            return true;
        }
        if started.elapsed() > TIME_LIMIT {
            let state = app::with(|app| (app.location(), app.shown_names().len()));
            println!("FAILED: {} (at {state:?})", check.name);
            return false;
        }
    }
}

pub fn run_all() -> ExitCode {
    let folder = match create_folder().and_then(|folder| prepare(&folder).map(|()| folder)) {
        Ok(folder) => folder,
        Err(error) => {
            println!("FAILED: could not create the files: {error}");
            return ExitCode::FAILURE;
        }
    };
    // Keep what is deleted out of the user's own wastebasket.
    // SAFETY: no other threads have been started yet.
    unsafe { std::env::set_var("XDG_DATA_HOME", folder.join("data")) };
    app::create(app::Options { folders: Vec::new(), own_folder: folder.clone() });
    ffi::show_window();
    // Later checks depend on earlier ones, so stop at the first failure.
    let has_passed = CHECKS.iter().all(|check| perform(check, &folder));
    if let Some(picture) = std::env::var_os("APTUS_TEST_PICTURE") {
        ffi::save_picture(&text_of(Path::new(&picture)));
    }
    // This is the folder created above, whose name nothing else uses.
    if let Err(error) = fs::remove_dir_all(&folder) {
        println!("could not remove {}: {error}", folder.display());
    }
    if has_passed {
        println!("all {} checks passed", CHECKS.len());
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
