//! Starts the helper process and talks to it.

use aptus_core::helper_protocol::{Event, Request};
use aptus_core::i18n::Text;
use std::cell::{Cell, RefCell};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, KillTimer, SetTimer};

use crate::app::{App, HELPER_TIMER, WM_HELPER_EVENT};
use crate::log;
use crate::win::{time_since_process_start, Mailbox};

/// What the reader thread posts to the main window.
pub struct HelperMessage {
    /// Which helper sent it, so that messages from a replaced one are ignored.
    pub generation: u32,
    /// `None` means that the helper has exited.
    pub event: Option<Event>,
}

/// A running helper process.  Dropping it ends the process.
pub struct Helper {
    child: Child,
    requests: ChildStdin,
}

impl Helper {
    /// Starts Aptus again with some options that make it a helper.  Its events
    /// are posted to `mailbox` as `message`.
    pub fn start(
        options: &[&str],
        generation: u32,
        mailbox: Mailbox,
        message: u32,
    ) -> std::io::Result<Helper> {
        let mut child = Command::new(std::env::current_exe()?)
            .args(options)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()?;
        let (Some(requests), Some(events)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(std::io::Error::other("the helper has no pipes"));
        };

        // Reading blocks, so it has its own thread, which ends when the helper
        // does because the pipe then closes.
        std::thread::spawn(move || {
            for line in BufReader::new(events).lines() {
                let Ok(line) = line else { break };
                if let Some(event) = Event::decode(&line) {
                    mailbox.post(message, HelperMessage { generation, event: Some(event) });
                }
            }
            mailbox.post(message, HelperMessage { generation, event: None });
        });
        Ok(Helper { child, requests })
    }

    /// Sends a request, returning whether it was sent.
    pub fn send(&mut self, request: &Request) -> bool {
        let Some(line) = request.encode() else {
            return false;
        };
        // Windows lets a background process show a menu only with permission
        // from the program the user is currently working in.
        // SAFETY: the call has no memory safety requirements.
        let _ = unsafe { AllowSetForegroundWindow(self.child.id()) };
        writeln!(self.requests, "{line}").and_then(|()| self.requests.flush()).is_ok()
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// How long the helper may take to show a menu before it is replaced.
const TIMEOUT_MS: u32 = 10_000;
/// After this many failures, stop restarting the helper.
const MAXIMUM_FAILURES: u32 = 5;

/// The main window's side of the helper process.
#[derive(Default)]
pub struct HelperState {
    process: RefCell<Option<Helper>>,
    generation: Cell<u32>,
    pub failures: Cell<u32>,
    pub is_ready: Cell<bool>,
}

impl App {
    pub fn start_helper(&self) {
        let generation = self.helper.generation.get() + 1;
        self.helper.generation.set(generation);
        self.helper.is_ready.set(false);
        let mailbox = Mailbox::new(self.window.get());
        // Replacing the old value ends any previous helper.
        match Helper::start(&[crate::HELPER_OPTION], generation, mailbox, WM_HELPER_EVENT) {
            Ok(helper) => drop(self.helper.process.replace(Some(helper))),
            Err(error) => {
                log::write(&format!("Could not start the helper: {error}"));
                self.stop_helper();
            }
        }
    }

    pub fn stop_helper(&self) {
        drop(self.helper.process.replace(None));
    }

    /// Sends a request.  Showing a menu must be answered within the time limit.
    pub fn ask_helper(&self, request: &Request) {
        let sent =
            self.helper.process.borrow_mut().as_mut().is_some_and(|helper| helper.send(request));
        if !sent {
            let reason = self.translations.get(Text::HelperNotRunning);
            self.tell(self.translations.format(Text::StatusHelperProblem, &[("reason", reason)]));
            return;
        }
        // Only menus report when they appear, so only they can be timed.
        let is_menu = matches!(request, Request::ShowMenu { .. } | Request::ShowFolderMenu { .. });
        let is_test = matches!(request, Request::Crash | Request::Hang);
        if is_menu || is_test {
            // SAFETY: the timer belongs to our window.
            unsafe { SetTimer(Some(self.window.get()), HELPER_TIMER, TIMEOUT_MS, None) };
        }
    }

    fn stop_waiting_for_helper(&self) {
        // SAFETY: the timer belongs to our window.  It may not be running.
        let _ = unsafe { KillTimer(Some(self.window.get()), HELPER_TIMER) };
    }

    pub fn helper_reported(&self, message: HelperMessage) {
        if message.generation != self.helper.generation.get() {
            return;
        }
        match message.event {
            Some(Event::Ready) => {
                self.helper.is_ready.set(true);
                log::timing("Start to helper ready", time_since_process_start());
            }
            Some(Event::MenuShown(preparation)) => {
                self.stop_waiting_for_helper();
                log::timing("Old Windows menu, in the helper", preparation);
            }
            Some(Event::MenuClosed) => self.stop_waiting_for_helper(),
            Some(Event::Failed(reason)) => {
                self.stop_waiting_for_helper();
                log::write(&format!("Helper reported a problem: {reason}"));
                // Never fail silently: the user is waiting for something.
                let values = [("reason", reason.as_str())];
                self.tell(self.translations.format(Text::StatusHelperProblem, &values));
            }
            // These come from a process of their own.
            Some(
                Event::OverlayIcons { .. }
                | Event::Overlays { .. }
                | Event::Phones { .. }
                | Event::PhoneFolder { .. }
                | Event::PhoneFailed { .. },
            ) => {}
            None => self.replace_helper("exited unexpectedly"),
        }
    }

    pub fn replace_helper(&self, reason: &str) {
        self.stop_waiting_for_helper();
        log::write(&format!("Helper {reason}"));
        let failures = self.helper.failures.get() + 1;
        self.helper.failures.set(failures);
        if failures > MAXIMUM_FAILURES {
            self.stop_helper();
        } else {
            self.start_helper();
        }
        self.tell(self.translations.get(Text::StatusHelperFailed).to_string());
    }
}
