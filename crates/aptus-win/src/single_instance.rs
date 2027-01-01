//! Keeps to one window: a second copy passes its folder to the first.

use aptus_core::location::Location;
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, SendMessageTimeoutW,
    SMTO_ABORTIFHUNG, WM_COPYDATA,
};

use crate::app::WINDOW_CLASS;

/// Proof of being the only copy.  Windows releases it when the program ends.
pub struct Only {
    _mutex: Option<HANDLE>,
}

/// Returns `None` if another copy is running and has taken over `folders`.
pub fn claim(folders: &[Location]) -> Option<Only> {
    // SAFETY: the names are static, and the data sent stays alive until the
    // receiver has replied.
    unsafe {
        let mutex = CreateMutexW(None, false, w!("Local\\AptusExplorer")).ok();
        if (mutex.is_none()) || (GetLastError() != ERROR_ALREADY_EXISTS) {
            return Some(Only { _mutex: mutex });
        }
        // The other copy may have started only a moment ago.
        const ATTEMPTS: u32 = 20;
        for _ in 0..ATTEMPTS {
            if let Ok(window) = FindWindowW(WINDOW_CLASS, None) {
                // Let the other copy come to the front.
                let mut process = 0;
                GetWindowThreadProcessId(window, Some(&mut process));
                let _ = AllowSetForegroundWindow(process);
                let paths = folders.iter().filter_map(Location::as_path).map(Some);
                // With no folders, still ask it to come forward.
                let messages: Vec<Option<&str>> =
                    if folders.is_empty() { vec![None] } else { paths.collect() };
                let is_accepted = messages.iter().all(|path| {
                    let text = path.unwrap_or_default();
                    let data = COPYDATASTRUCT {
                        dwData: 0,
                        cbData: text.len() as u32,
                        lpData: text.as_ptr() as *mut _,
                    };
                    const TIMEOUT_MS: u32 = 5_000;
                    let data = LPARAM(&data as *const _ as isize);
                    let flags = SMTO_ABORTIFHUNG;
                    let to = (window, WM_COPYDATA, WPARAM(0));
                    SendMessageTimeoutW(to.0, to.1, to.2, data, flags, TIMEOUT_MS, None).0 != 0
                });
                // If the other copy has hung, a second window is better than
                // nothing happening.
                return if is_accepted { None } else { Some(Only { _mutex: mutex }) };
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Some(Only { _mutex: mutex })
    }
}
