//! Aptus Explorer for Windows: the M0 prototype.
//!
//! The prototype exists to measure speed and to test the riskiest parts of the
//! design (see `docs/prototype.md`).  It is not yet a usable file explorer.
//!
//! The same executable runs in two modes: normally, as the main window, and
//! with a hidden option, as the helper that loads other vendors' extensions.

// Without this, Windows would open a console alongside the window.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod diagnose;
#[cfg(windows)]
mod files;
#[cfg(windows)]
mod helper_client;
#[cfg(windows)]
mod helper_process;
#[cfg(windows)]
mod measure;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod timing_log;
#[cfg(windows)]
mod win;

/// The hidden option that selects the helper mode.
#[cfg(windows)]
const HELPER_OPTION: &str = "--shell-helper";

/// Takes all the measurements, then exits.  Used by the automated UI test.
#[cfg(windows)]
const MEASURE_OPTION: &str = "--measure";

/// Finds out which part of the program fails on this PC.
#[cfg(windows)]
const DIAGNOSE_OPTION: &str = "--diagnose";

#[cfg(windows)]
fn main() {
    let first_argument = std::env::args_os().nth(1);
    let is_option = |option: &str| first_argument.as_deref() == Some(std::ffi::OsStr::new(option));

    if is_option(HELPER_OPTION) {
        helper_process::run();
        return;
    }
    diagnose::record_crashes();
    if is_option(DIAGNOSE_OPTION) {
        diagnose::run();
    } else if is_option(diagnose::PROBE_OPTION) {
        diagnose::start_probe(&std::env::args().nth(2).unwrap_or_default());
        app::run(None, false);
    } else if is_option(MEASURE_OPTION) {
        app::run(None, true);
    } else {
        app::run(first_argument.map(std::path::PathBuf::from), false);
    }
}

#[cfg(not(windows))]
fn main() {
    // Lets `cargo check` cover the whole workspace on Linux.
    eprintln!("aptus-win runs only on Windows");
}
