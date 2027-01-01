//! Aptus Explorer for Linux.

#[cfg(target_os = "linux")]
mod address;
#[cfg(target_os = "linux")]
mod app;
#[cfg(target_os = "linux")]
mod bridge;
#[cfg(target_os = "linux")]
mod change;
#[cfg(target_os = "linux")]
mod files;
#[cfg(target_os = "linux")]
mod io;
#[cfg(target_os = "linux")]
mod launch;
#[cfg(target_os = "linux")]
mod operations;
#[cfg(target_os = "linux")]
mod programs;
#[cfg(target_os = "linux")]
mod self_test;
#[cfg(target_os = "linux")]
mod single_instance;
#[cfg(target_os = "linux")]
mod watch;

/// Records how long things take in the log.
#[cfg(target_os = "linux")]
const TIMINGS_OPTION: &str = "--timings";

/// Adds Aptus to the menu of the desktop, then exits.
#[cfg(target_os = "linux")]
const ADD_TO_MENU_OPTION: &str = "--add-to-menu";

/// Checks the program by operating it, then exits.
#[cfg(target_os = "linux")]
const SELF_TEST_OPTION: &str = "--self-test";

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    use aptus_core::i18n::Text;
    use aptus_core::linux_path;
    use aptus_core::location::Location;
    use std::path::Path;
    use std::process::ExitCode;

    let arguments: Vec<String> =
        std::env::args_os().skip(1).map(|argument| files::text_of(Path::new(&argument))).collect();
    let has = |option: &str| arguments.iter().any(|argument| argument == option);
    files::record_crashes();
    if has(SELF_TEST_OPTION) {
        return self_test::run_all();
    }
    if has(ADD_TO_MENU_OPTION) {
        return match programs::add_to_menu() {
            Ok(()) => {
                println!("{}", app::say(Text::OwnEntryAdded));
                ExitCode::SUCCESS
            }
            Err(error) => {
                let reason = error.to_string();
                eprintln!("{}", app::say_with(Text::OwnEntryFailed, &[("reason", &reason)]));
                ExitCode::FAILURE
            }
        };
    }
    if has(TIMINGS_OPTION) {
        files::enable_timings();
    }
    let current = std::env::current_dir().map(|folder| files::text_of(&folder));
    let current = current.unwrap_or_else(|_| "/".to_string());
    let folders: Vec<Location> = arguments
        .iter()
        .filter(|argument| !argument.starts_with("--"))
        .filter_map(|argument| linux_path::resolve(argument, &current, files::home().text()))
        .map(Location::Path)
        .collect();
    if !single_instance::claim(&folders) {
        return ExitCode::SUCCESS;
    }
    app::create(app::Options { folders, own_folder: files::own_folder().to_path_buf() });
    bridge::ffi::show_window();
    bridge::ffi::run();
    ExitCode::SUCCESS
}

#[cfg(not(target_os = "linux"))]
fn main() {
    // Lets `cargo check` cover the whole workspace on Windows.
    eprintln!("aptus-linux runs only on Linux");
}
