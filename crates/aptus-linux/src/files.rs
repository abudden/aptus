//! Aptus's own files, and its log.

use aptus_core::linux_path;
use aptus_core::location::Location;
use std::ffi::OsString;
use std::fs::File;
use std::io::Write;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

const LOG_NAME: &str = "aptus-log.txt";

static TIMINGS: AtomicBool = AtomicBool::new(false);

/// Converts a path from the form used by the core to that used by Linux.
pub fn path_of(text: &str) -> PathBuf {
    PathBuf::from(OsString::from_vec(linux_path::to_bytes(text)))
}

/// Converts a path from the form used by Linux to that used by the core.
pub fn text_of(path: &Path) -> String {
    linux_path::from_bytes(path.as_os_str().as_bytes())
}

/// The user's own folder.
pub fn home() -> Location {
    let home = std::env::var_os("HOME").filter(|home| Path::new(home).is_absolute());
    let home = home.map_or_else(|| "/".to_string(), |home| text_of(Path::new(&home)));
    Location::Path(linux_path::resolve(&home, "/", "/").unwrap_or_else(|| "/".to_string()))
}

/// The folder for one kind of the user's files, from a variable if it is set.
pub fn user_folder(variable: &str, usual: &str) -> PathBuf {
    let chosen = std::env::var_os(variable).map(PathBuf::from).filter(|path| path.is_absolute());
    chosen.unwrap_or_else(|| path_of(home().text()).join(usual))
}

/// The folder for the settings and state.
///
/// This is next to the program, as on Windows, so that nothing needs to be
/// installed.  If the program is somewhere that only the administrator can
/// change, it is the usual place for settings instead.
pub fn own_folder() -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        let beside =
            std::env::current_exe().ok().and_then(|path| Some(path.parent()?.to_path_buf()));
        let can_write =
            |folder: &PathBuf| rustix::fs::access(folder, rustix::fs::Access::WRITE_OK).is_ok();
        beside.filter(can_write).unwrap_or_else(|| {
            let folder = user_folder("XDG_CONFIG_HOME", ".config").join("aptus");
            // If this fails, saving will say so.
            let _ = std::fs::create_dir_all(&folder);
            folder
        })
    })
}

// ----- The log -----
//
// It is written for developers, in English, and only when something goes wrong
// or when Aptus is started with `--timings`.

/// Also records how long things take.
pub fn enable_timings() {
    TIMINGS.store(true, Ordering::Relaxed);
}

/// Records how long something took, if timings were asked for.
pub fn timing(what: &str, duration: Duration) {
    if TIMINGS.load(Ordering::Relaxed) {
        log(&format!("{what}: {}", aptus_core::timing::milliseconds(duration)));
    }
}

/// Adds a line to the log, next to the settings if possible and in the
/// temporary folder otherwise.
pub fn log(line: &str) {
    let folders = [own_folder().join(LOG_NAME), std::env::temp_dir().join(LOG_NAME)];
    let open = |path: &PathBuf| File::options().create(true).append(true).open(path).ok();
    if let Some(mut file) = folders.iter().find_map(open) {
        let _ = writeln!(file, "{line}");
    }
}

pub fn record_crashes() {
    std::panic::set_hook(Box::new(|panic| {
        log(&format!("CRASH: {panic}"));
        eprintln!("{panic}");
    }));
}

/// How long ago this process started.
pub fn time_since_start() -> Option<Duration> {
    // The 22nd field is the time of starting, in ticks since the computer
    // started.  The second is the name, which may contain spaces.
    let status = std::fs::read_to_string("/proc/self/stat").ok()?;
    let started: f64 = status.rsplit(')').next()?.split_whitespace().nth(19)?.parse().ok()?;
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Boottime);
    let now = (now.tv_sec as f64) + ((now.tv_nsec as f64) / 1e9);
    let ticks = rustix::param::clock_ticks_per_second() as f64;
    Some(Duration::from_secs_f64((now - (started / ticks)).max(0.0)))
}
