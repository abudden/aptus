//! Aptus Explorer for Windows.
//!
//! The same executable runs in three modes: normally, as the main window, and
//! with hidden options, as the helper that loads other vendors' extensions, or
//! to copy, move or delete files.

// Without this, Windows would open a console alongside the window.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod address;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod chrome;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod drag;
#[cfg(windows)]
mod external;
#[cfg(windows)]
mod file_chooser;
#[cfg(windows)]
mod helper_client;
#[cfg(windows)]
mod helper_process;
#[cfg(windows)]
mod io;
#[cfg(windows)]
mod keyboard;
#[cfg(windows)]
mod list;
#[cfg(windows)]
mod log;
#[cfg(windows)]
mod operation_process;
#[cfg(windows)]
mod operations;
#[cfg(windows)]
mod options;
#[cfg(windows)]
mod overlay_process;
#[cfg(windows)]
mod overlays;
#[cfg(windows)]
mod phone_process;
#[cfg(windows)]
mod phones;
#[cfg(windows)]
mod pictures;
#[cfg(windows)]
mod popup;
#[cfg(windows)]
mod report;
#[cfg(windows)]
mod self_test;
#[cfg(windows)]
mod shell;
#[cfg(windows)]
mod shortcut;
#[cfg(windows)]
mod single_instance;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod tree_view;
#[cfg(windows)]
mod watch;
#[cfg(windows)]
mod win;
#[cfg(windows)]
mod windows_menu;

/// The hidden option that selects the helper mode.
#[cfg(windows)]
const HELPER_OPTION: &str = "--shell-helper";

/// The hidden option that looks for pictures to put over icons.
#[cfg(windows)]
const OVERLAY_OPTION: &str = "--icon-overlays";

/// The hidden option that looks at phones.
#[cfg(windows)]
const PHONE_OPTION: &str = "--phones";

/// The hidden option that carries out one file operation.
#[cfg(windows)]
const OPERATION_OPTION: &str = "--file-operation";

/// The hidden option that asks the user for a file.
#[cfg(windows)]
const CHOOSER_OPTION: &str = "--choose-file";

/// Records how long things take in the log.
#[cfg(windows)]
const TIMINGS_OPTION: &str = "--timings";

/// Checks the program by operating it, then exits.
#[cfg(windows)]
const SELF_TEST_OPTION: &str = "--self-test";

#[cfg(windows)]
fn main() {
    use app::Options;

    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let has = |option: &str| arguments.iter().any(|argument| argument == option);
    if has(HELPER_OPTION) {
        helper_process::run();
        return;
    }
    if has(OVERLAY_OPTION) {
        overlay_process::run(has(SELF_TEST_OPTION));
        return;
    }
    if has(PHONE_OPTION) {
        phone_process::run();
        return;
    }
    if has(OPERATION_OPTION) {
        operation_process::run();
        return;
    }
    if has(CHOOSER_OPTION) {
        file_chooser::run(arguments.get(1));
        return;
    }
    log::record_crashes();
    if has(TIMINGS_OPTION) || has(SELF_TEST_OPTION) {
        log::enable_timings();
    }
    if has(SELF_TEST_OPTION) {
        self_test::run();
        return;
    }
    let folders: Vec<_> = arguments
        .iter()
        .filter(|argument| !argument.starts_with("--"))
        .filter_map(|argument| app::typed_location(argument))
        .collect();
    // Held until the program ends.
    let Some(_only) = single_instance::claim(&folders) else {
        return;
    };
    let state_file = win::beside_executable("aptus-state.toml");
    let settings_file = win::beside_executable("aptus.toml");
    app::run(Options { folders, state_file, settings_file, is_self_test: false });
}

#[cfg(not(windows))]
fn main() {
    // Lets `cargo check` cover the whole workspace on Linux.
    eprintln!("aptus-win runs only on Windows");
}
