//! The diagnostic log, `aptus-log.txt`.
//!
//! It is written for developers, in English, and only when something goes
//! wrong or when Aptus is started with `--timings`.

use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::Diagnostics::Debug::{AddVectoredExceptionHandler, EXCEPTION_POINTERS};
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};
use windows::Win32::System::Threading::SetThreadStackGuarantee;

const FILE_NAME: &str = "aptus-log.txt";

static TIMINGS: AtomicBool = AtomicBool::new(false);

/// Also records how long things take.
pub fn enable_timings() {
    TIMINGS.store(true, Ordering::Relaxed);
}

/// Records how long something took, if timings were asked for.
pub fn timing(what: &str, duration: Duration) {
    if TIMINGS.load(Ordering::Relaxed) {
        write(&format!("{what}: {}", aptus_core::timing::milliseconds(duration)));
    }
}

/// Adds a line to the log, next to the program if Windows allows it and in the
/// temporary folder otherwise.
pub fn write(line: &str) {
    let folders: [PathBuf; 2] =
        [crate::win::beside_executable(FILE_NAME), std::env::temp_dir().join(FILE_NAME)];
    let open = |path: &PathBuf| File::options().create(true).append(true).open(path).ok();
    if let Some(mut file) = folders.iter().find_map(open) {
        let _ = write!(file, "{line}\r\n");
    }
}

/// Records crashes in the log.
pub fn record_crashes() {
    std::panic::set_hook(Box::new(|panic| write(&format!("CRASH: {panic}"))));
    // SAFETY: the handler only reads the information it is given.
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
    // Only memory faults, illegal instructions and running out of stack.  Other
    // codes are used for signalling inside Windows and are harmless.
    const SERIOUS: [u32; 3] = [0xC000_0005, 0xC000_001D, 0xC000_00FD];

    if let Some(record) = information.as_ref().and_then(|both| both.ExceptionRecord.as_ref()) {
        let code = record.ExceptionCode.0 as u32;
        if SERIOUS.contains(&code) && (RECORDED.fetch_add(1, Ordering::Relaxed) < MAXIMUM_RECORDS) {
            let place = describe_address(record.ExceptionAddress as usize);
            let count = (record.NumberParameters as usize).min(record.ExceptionInformation.len());
            let details = &record.ExceptionInformation[..count];
            write(&format!("FAULT: code {code:#010x} at {place}, details {details:x?}"));
        }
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
