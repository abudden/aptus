//! Keyboard shortcuts and extra mouse buttons.

use aptus_core::command::{Command, Shortcut};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::App;

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: the call has no memory safety requirements.
    unsafe { GetKeyState(key.0 as i32) < 0 }
}

/// The Windows code for a key named in the list of commands.
fn code_of(key: &str) -> Option<u16> {
    Some(match key {
        "Enter" => VK_RETURN.0,
        "Delete" => VK_DELETE.0,
        "Backspace" => VK_BACK.0,
        "Tab" => VK_TAB.0,
        "Escape" => VK_ESCAPE.0,
        "Left" => VK_LEFT.0,
        "Right" => VK_RIGHT.0,
        "Up" => VK_UP.0,
        "Down" => VK_DOWN.0,
        _ => {
            let (first, rest) = key.split_at_checked(1)?;
            match (first, rest.parse::<u16>()) {
                ("F", Ok(number)) => VK_F1.0 + number - 1,
                // The codes of letters and digits are the characters themselves.
                _ if rest.is_empty() => first.bytes().next()? as u16,
                _ => return None,
            }
        }
    })
}

/// Finds the command for a key press.
fn command_for(code: u16, is_editing: bool) -> Option<Command> {
    let (control, shift, alt) = (is_down(VK_CONTROL), is_down(VK_SHIFT), is_down(VK_MENU));
    Command::ALL.iter().copied().find(|command| {
        command.shortcuts().iter().map(|text| Shortcut::parse(text)).any(|shortcut| {
            (code_of(shortcut.key) == Some(code))
                && (shortcut.control == control)
                && (shortcut.shift == shift)
                && (shortcut.alt == alt)
                && (!(is_editing && shortcut.is_for_editing()))
        })
    })
}

/// Acts on a message if it is a shortcut, returning whether it was.
pub fn handle(app: &App, message: &MSG) -> bool {
    match message.message {
        WM_XBUTTONUP => {
            const FIRST: usize = 1;
            let button = (message.wParam.0 >> 16) & 0xFFFF;
            app.run(if button == FIRST { Command::Back } else { Command::Forward });
            true
        }
        // Releasing Alt opens the menu bar, but not after it was used in a
        // shortcut such as Alt+D.
        WM_KEYUP | WM_SYSKEYUP if (message.wParam.0 as u16) == VK_MENU.0 => {
            app.alt_was_used.replace(false)
        }
        // Alt and a letter opens a menu.  Left alone, the message would reach
        // whichever control has the focus instead of the window.
        WM_SYSCHAR => {
            let letter = char::from_u32(message.wParam.0 as u32).unwrap_or_default();
            match app.bar_menu_for(letter).filter(|_| letter.is_alphabetic()) {
                Some(index) => {
                    app.alt_was_used.set(true);
                    app.show_bar_menu(index);
                    true
                }
                None => false,
            }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let code = message.wParam.0 as u16;
            let is_address = message.hwnd == app.address.get();
            let is_edit = message.hwnd == app.edit.get();
            if is_address && (code == VK_RETURN.0) {
                app.open_typed_address();
                return true;
            }
            let is_plain = !(is_down(VK_CONTROL) || is_down(VK_SHIFT) || is_down(VK_MENU));
            if is_address && is_plain && (code == VK_TAB.0) {
                app.complete_address();
                return true;
            }
            if is_address && (code == VK_ESCAPE.0) {
                app.show_address();
                app.focus_list();
                return true;
            }
            let is_filter = message.hwnd == app.filter.get();
            if is_filter && is_plain {
                match VIRTUAL_KEY(code) {
                    VK_ESCAPE => {
                        app.clear_filter();
                        app.focus_list();
                        return true;
                    }
                    // Move on to the files, keeping the filter.
                    VK_RETURN | VK_DOWN | VK_TAB => {
                        app.focus_list();
                        return true;
                    }
                    _ => {}
                }
            }
            if is_edit && ((code == VK_RETURN.0) || (code == VK_ESCAPE.0)) {
                app.finish_editing(code == VK_RETURN.0);
                return true;
            }
            if let Some(side) = app.tree_side_of(message.hwnd).filter(|_| is_plain) {
                if app.tree_key(side, code) {
                    return true;
                }
            }
            match command_for(code, is_address || is_filter || is_edit) {
                Some(command) => {
                    app.alt_was_used.set(is_down(VK_MENU));
                    match app.tree_side_of(message.hwnd) {
                        Some(side) if command.is_for_items() => app.run_in_tree(side, command),
                        _ => app.run(command),
                    }
                    true
                }
                None => false,
            }
        }
        _ => false,
    }
}
