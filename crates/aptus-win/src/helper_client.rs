//! Starts the helper process and talks to it.

use aptus_core::helper_protocol::{Event, Request};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

use crate::win::Mailbox;

/// What the reader thread posts to the main window.
pub struct HelperMessage {
    /// Which helper sent it, so that messages from a replaced one are ignored.
    pub generation: u32,
    /// `None` means that the helper has exited.
    pub event: Option<Event>,
}

/// A running helper process.  Dropping it ends the process.
pub struct Helper {
    pub generation: u32,
    child: Child,
    requests: ChildStdin,
}

impl Helper {
    /// Starts a helper, whose events are posted to `mailbox` as `message`.
    pub fn start(generation: u32, mailbox: Mailbox, message: u32) -> std::io::Result<Helper> {
        let mut child = Command::new(std::env::current_exe()?)
            .arg(crate::HELPER_OPTION)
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
        Ok(Helper { generation, child, requests })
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
