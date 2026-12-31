//! Small pictures over icons, supplied by programs such as TortoiseHg.
//!
//! A file is drawn without one at first.  Its path is then sent to a separate
//! process, and the file is drawn again if the answer calls for it.  Nothing
//! ever waits for that process, and if it keeps failing it is not restarted.

use aptus_core::helper_protocol::{Event, Request};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::HDC;
use windows::Win32::UI::Shell::SHDefExtractIconW;
use windows::Win32::UI::WindowsAndMessaging::{DrawIconEx, KillTimer, SetTimer, DI_NORMAL, HICON};

use crate::app::{App, OVERLAY_TIMER, WM_OVERLAY_EVENT};
use crate::helper_client::{Helper, HelperMessage};
use crate::io::Job;
use crate::log;
use crate::win::{pointer, wide, Mailbox};

/// How long to collect paths before asking about them.
const DELAY_MS: u32 = 40;
/// How many paths to ask about at once.  Any others are asked about later, if
/// they are still on screen.
const MOST_AT_ONCE: usize = 100;
/// Forget everything after this many files, so that memory use stays small.
const MOST_KNOWN: usize = 20_000;
const MAXIMUM_FAILURES: u32 = 3;

/// One picture at the sizes of both views.
#[derive(Clone, Copy)]
pub struct OverlayIcon {
    small: HICON,
    large: HICON,
}

// SAFETY: icon handles can be used from any thread.
unsafe impl Send for OverlayIcon {}

/// The answer for one file.
#[derive(Clone, Copy)]
struct Known {
    /// A position in the list of pictures.
    overlay: Option<usize>,
    /// When it was found, as a value of `Overlays::age`.
    age: u32,
}

#[derive(Default)]
pub struct Overlays {
    process: RefCell<Option<Helper>>,
    generation: Cell<u32>,
    failures: Cell<u32>,
    icons: RefCell<Vec<Option<OverlayIcon>>>,
    known: RefCell<HashMap<String, Known>>,
    wanted: RefCell<Vec<String>>,
    /// Whether some paths were left out of the last question.
    were_left_out: Cell<bool>,
    /// Whether a question is about to be asked.
    is_timer_running: Cell<bool>,
    /// Whether an answer is on its way.
    is_waiting: Cell<bool>,
    /// Increased whenever earlier answers may have become wrong.
    age: Cell<u32>,
    /// Use the extension for tests instead of any real ones.
    pub is_test: Cell<bool>,
}

/// Loads the pictures.  This reads files, so it must run on a background
/// thread.
pub fn load_icons(files: &[(String, i32)], small: u32, large: u32) -> Vec<Option<OverlayIcon>> {
    let load = |(file, index): &(String, i32)| {
        let file = wide(file);
        let mut icon = OverlayIcon { small: HICON::default(), large: HICON::default() };
        let sizes = (small << 16) | large;
        let (large, small) = (Some(&mut icon.large as *mut _), Some(&mut icon.small as *mut _));
        // SAFETY: the text ends with a zero, and both handles are live.
        let result = unsafe { SHDefExtractIconW(pointer(&file), *index, 0, large, small, sizes) };
        let is_loaded = result.is_ok() && (!icon.small.is_invalid()) && (!icon.large.is_invalid());
        is_loaded.then_some(icon)
    };
    files.iter().map(load).collect()
}

impl App {
    /// Starts the process, unless the user has turned overlays off.
    pub fn start_overlays(&self) {
        let is_running = self.overlays.process.borrow().is_some();
        let is_wanted = self.external.settings.borrow().icons.overlays;
        if !is_wanted {
            drop(self.overlays.process.replace(None));
            self.overlays.icons.borrow_mut().clear();
            self.repaint_lists();
            return;
        }
        if is_running || (self.overlays.failures.get() >= MAXIMUM_FAILURES) {
            return;
        }
        let generation = self.overlays.generation.get() + 1;
        self.overlays.generation.set(generation);
        self.overlays.is_waiting.set(false);
        let mailbox = Mailbox::new(self.window.get());
        let mut options = vec![crate::OVERLAY_OPTION];
        if self.overlays.is_test.get() {
            options.push(crate::SELF_TEST_OPTION);
        }
        match Helper::start(&options, generation, mailbox, WM_OVERLAY_EVENT) {
            Ok(helper) => drop(self.overlays.process.replace(Some(helper))),
            Err(error) => log::write(&format!("Could not start looking for overlays: {error}")),
        }
    }

    pub fn overlays_reported(&self, message: HelperMessage) {
        let state = &self.overlays;
        if message.generation != state.generation.get() {
            return;
        }
        match message.event {
            Some(Event::OverlayIcons { icons }) if (!icons.is_empty()) => {
                self.io().start(Job::OverlayIcons { files: icons, dpi: self.dpi.get() });
            }
            Some(Event::OverlayIcons { .. }) => {
                // No program supplies any, so nothing is lost by stopping.
                state.failures.set(MAXIMUM_FAILURES);
                state.generation.set(state.generation.get() + 1);
                drop(state.process.replace(None));
            }
            Some(Event::Overlays { found }) => {
                state.is_waiting.set(false);
                let age = state.age.get();
                let mut is_changed = false;
                let mut known = state.known.borrow_mut();
                for (path, overlay) in found {
                    let old = known.insert(path, Known { overlay, age });
                    is_changed |= old.and_then(|old| old.overlay) != overlay;
                }
                drop(known);
                let is_more = !state.wanted.borrow().is_empty();
                if is_changed || is_more || state.were_left_out.take() {
                    // Drawing again also asks about anything still unknown.
                    self.repaint_lists();
                }
                if is_more {
                    self.ask_soon();
                }
            }
            Some(_) => {}
            None => {
                state.failures.set(state.failures.get() + 1);
                log::write("The process that finds overlays exited unexpectedly");
                drop(state.process.replace(None));
                // One bad file could cause this every time, so ask afresh.
                state.wanted.borrow_mut().clear();
                self.start_overlays();
            }
        }
    }

    pub fn overlay_icons_loaded(&self, icons: Vec<Option<OverlayIcon>>) {
        self.overlays.icons.replace(icons);
        self.repaint_lists();
    }

    /// Asks again about every file as it is next drawn.  Until the answers
    /// come, the old pictures stay.
    pub fn overlays_may_have_changed(&self) {
        self.overlays.age.set(self.overlays.age.get().wrapping_add(1));
        if !self.overlays.icons.borrow().is_empty() {
            self.repaint_lists();
        }
    }

    fn ask_soon(&self) {
        // Restarting the timer for every file drawn could delay it for ever.
        let is_needed = !self.overlays.is_waiting.get();
        if is_needed && (!self.overlays.is_timer_running.replace(true)) {
            // SAFETY: the timer belongs to our window.
            unsafe { SetTimer(Some(self.window.get()), OVERLAY_TIMER, DELAY_MS, None) };
        }
    }

    pub fn ask_about_overlays(&self) {
        // SAFETY: the timer belongs to our window.
        let _ = unsafe { KillTimer(Some(self.window.get()), OVERLAY_TIMER) };
        let state = &self.overlays;
        state.is_timer_running.set(false);
        let mut paths = state.wanted.take();
        state.were_left_out.set(paths.len() > MOST_AT_ONCE);
        // Those asked for last are the most likely to be on screen still.
        let paths = paths.split_off(paths.len().saturating_sub(MOST_AT_ONCE));
        let mut process = state.process.borrow_mut();
        let is_sent =
            process.as_mut().is_some_and(|helper| helper.send(&Request::FindOverlays { paths }));
        state.is_waiting.set(is_sent);
    }

    /// The picture for a file, as far as is known.  If necessary, this arranges
    /// for the answer to arrive later.
    pub fn overlay_of(&self, path: &str) -> Option<usize> {
        let state = &self.overlays;
        if state.icons.borrow().is_empty() {
            return None;
        }
        let known = state.known.borrow().get(path).copied();
        if known.is_none_or(|known| known.age != state.age.get()) {
            if state.known.borrow().len() > MOST_KNOWN {
                state.known.borrow_mut().clear();
            }
            let mut wanted = state.wanted.borrow_mut();
            if !wanted.iter().any(|other| other == path) {
                wanted.push(path.to_string());
            }
            drop(wanted);
            self.ask_soon();
        }
        known.and_then(|known| known.overlay)
    }

    /// Draws the picture for a file, if it has one, over its icon.
    pub unsafe fn draw_overlay(&self, dc: HDC, path: &str, icon: RECT, is_large: bool) {
        let Some(overlay) = self.overlay_of(path) else {
            return;
        };
        let picture = self.overlays.icons.borrow().get(overlay).copied().flatten();
        let Some(picture) = picture else {
            return;
        };
        let handle = if is_large { picture.large } else { picture.small };
        let (width, height) = (icon.right - icon.left, icon.bottom - icon.top);
        let _ = DrawIconEx(dc, icon.left, icon.top, handle, width, height, 0, None, DI_NORMAL);
    }
}
