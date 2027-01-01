//! Finding out why the program fails on a particular PC.
//!
//! `aptus.exe --diagnose` runs several copies of the program, each with one
//! suspect part switched off, and records how each of them ends.  Comparing
//! them shows which part is responsible without needing a debugger.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, SetErrorMode, EXCEPTION_POINTERS, SEM_FAILCRITICALERRORS,
    SEM_NOGPFAULTERRORBOX,
};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows::Win32::System::Threading::{SetThreadStackGuarantee, CREATE_NO_WINDOW};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};

use crate::timing_log::TimingLog;
use aptus_core::i18n::{Text, Translations};

/// The hidden option for one test copy, followed by the part to switch off.
pub const PROBE_OPTION: &str = "--probe";

/// A part of the program that can be switched off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Nothing is switched off, to confirm that the failure happens.
    Nothing,
    /// The built-in font; Windows substitutes another.
    Font,
    /// The undocumented dark mode functions.
    DarkFunctions,
    /// The Windows themes applied to the title bar and controls.
    Themes,
    /// Our own drawing of column headers and group headings.
    ListDrawing,
    /// All text drawn by us.
    Text,
}

const PARTS: [Part; 6] =
    [Part::Nothing, Part::Font, Part::DarkFunctions, Part::Themes, Part::ListDrawing, Part::Text];

/// How long a copy may take before it counts as hung.
const TIME_LIMIT: Duration = Duration::from_secs(12);

static SKIPPED: OnceLock<Part> = OnceLock::new();

/// Whether a part is switched off in this process.
pub fn is_skipped(part: Part) -> bool {
    SKIPPED.get() == Some(&part)
}

/// Whether this process is one of the test copies.
pub fn is_probe() -> bool {
    SKIPPED.get().is_some()
}

/// Switches off the part named on the command line.
pub fn start_probe(name: &str) {
    let part = PARTS.into_iter().find(|part| format!("{part:?}") == name).unwrap_or(Part::Nothing);
    let _ = SKIPPED.set(part);
}

/// Records a step reached during start-up, so that the log shows where a
/// failed copy stopped.  Does nothing in normal use.
pub fn step(name: &str) {
    if is_probe() {
        let time = aptus_core::timing::milliseconds(crate::win::time_since_process_start());
        append(&format!("  {time}: {name}"));
    }
}

/// Runs every test copy in turn and records the results.
pub fn run() {
    append("Diagnosis");
    for part in PARTS {
        append(&format!("Without {part:?}:"));
        let result = run_probe(part).unwrap_or_else(|error| format!("could not start: {error}"));
        append(&format!("  Result: {result}"));
    }
    append("Diagnosis finished");

    let path = TimingLog::new().path().display().to_string();
    let translations = Translations::uk_english();
    let message =
        crate::win::wide(&translations.format(Text::DiagnosisFinished, &[("path", path.as_str())]));
    let title = crate::win::wide(translations.get(Text::WindowTitle));
    // SAFETY: both strings are live and end with a zero.
    unsafe {
        let (message, title) = (crate::win::pointer(&message), crate::win::pointer(&title));
        MessageBoxW(None, message, title, MB_OK | MB_ICONINFORMATION);
    }
}

fn run_probe(part: Part) -> std::io::Result<String> {
    // The copies inherit this, which avoids a message and a delay for each.
    // SAFETY: the call has no memory safety requirements.
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    let mut child = Command::new(std::env::current_exe()?)
        .arg(PROBE_OPTION)
        .arg(format!("{part:?}"))
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            let code = status.code().unwrap_or_default() as u32;
            let outcome = if status.success() { "worked" } else { "FAILED" };
            return Ok(format!("{outcome}, exit code {code:#010x}"));
        }
        if started.elapsed() > TIME_LIMIT {
            child.kill()?;
            child.wait()?;
            return Ok("FAILED, still running at the time limit".to_string());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Adds a line to the log.  Opens it afresh, as several processes share it.
fn append(line: &str) {
    let path = TimingLog::new().path().clone();
    if let Ok(mut file) = std::fs::File::options().create(true).append(true).open(path) {
        let _ = write!(file, "{line}\r\n");
    }
}

/// Records crashes in the log, in normal use as well as during diagnosis.
pub fn record_crashes() {
    std::panic::set_hook(Box::new(|panic| append(&format!("CRASH: {panic}"))));
    // SAFETY: the filter only reads the information it is given.
    unsafe {
        // Leave enough room to write the log after running out of stack.
        let mut reserve = 64 * 1024;
        let _ = SetThreadStackGuarantee(&mut reserve);
        // This kind of handler is told first.  The more usual unhandled
        // exception filter can miss faults inside window procedures, because
        // Windows itself catches those.
        AddVectoredExceptionHandler(1, Some(record_fault));
    }
}

unsafe extern "system" fn record_fault(information: *mut EXCEPTION_POINTERS) -> i32 {
    /// Lets Windows handle the fault as it normally would.
    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
    /// Enough to diagnose a problem without filling the disk if it repeats.
    const MAXIMUM_RECORDS: u32 = 5;
    static RECORDED: AtomicU32 = AtomicU32::new(0);
    if let Some(record) = information.as_ref().and_then(|both| both.ExceptionRecord.as_ref()) {
        // Codes starting with C are errors.  Others are used for signalling
        // between parts of Windows and are harmless.
        let is_error = (record.ExceptionCode.0 as u32) >= 0xC000_0000;
        if (!is_error) || (RECORDED.fetch_add(1, Ordering::Relaxed) >= MAXIMUM_RECORDS) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let address = record.ExceptionAddress as usize;
        append(&format!(
            "FAULT: code {:#010x} at {}, details {:x?}",
            record.ExceptionCode.0,
            describe_address(address),
            &record.ExceptionInformation[..(record.NumberParameters as usize).min(4)]
        ));
    }
    EXCEPTION_CONTINUE_SEARCH
}

/// Gives an address as a file name and an offset, which can be looked up.
unsafe fn describe_address(address: usize) -> String {
    let mut module = HMODULE::default();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    if GetModuleHandleExW(flags, PCWSTR(address as *const u16), &mut module).is_err() {
        return format!("{address:#x}");
    }
    let mut name = [0u16; 260];
    let length = GetModuleFileNameW(Some(module), &mut name) as usize;
    let name = String::from_utf16_lossy(&name[..length]);
    // The folder could contain a user name and is not needed.
    let name = name.rsplit('\\').next().unwrap_or_default().to_string();
    format!("{name}+{:#x}", address - (module.0 as usize))
}
