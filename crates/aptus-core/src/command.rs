//! Everything the user can ask for, whether by menu, button or keyboard.

use crate::programs::Program;
use crate::system::System;

/// Defines the commands with their identifiers and default shortcuts.
macro_rules! define_commands {
    ($($name:ident => $id:literal, [$($shortcut:literal),*];)*) => {
        /// Something the user can do.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Command { $($name,)* }

        impl Command {
            pub const ALL: &'static [Command] = &[$(Command::$name,)*];

            /// The name used in the language and configuration files.
            pub fn id(self) -> &'static str {
                match self { $(Command::$name => $id,)* }
            }

            /// The keys that run it.  Menus show the first.
            pub fn shortcuts(self) -> &'static [&'static str] {
                match self { $(Command::$name => &[$($shortcut),*],)* }
            }
        }
    };
}

define_commands! {
    NewTab => "new-tab", ["Ctrl+T"];
    CloseTab => "close-tab", ["Ctrl+W"];
    UndoCloseTab => "undo-close-tab", ["Ctrl+Shift+W", "Ctrl+Shift+T"];
    RenameTab => "rename-tab", [];
    LockTab => "lock-tab", [];
    NextTab => "next-tab", ["Ctrl+Tab"];
    PreviousTab => "previous-tab", ["Ctrl+Shift+Tab"];
    OpenInExplorer => "open-in-explorer", [];
    Exit => "exit", ["Alt+F4"];
    Back => "back", ["Alt+Left", "Backspace"];
    Forward => "forward", ["Alt+Right"];
    Up => "up", ["Alt+Up"];
    Refresh => "refresh", ["F5"];
    EditAddress => "edit-address", ["Ctrl+L", "Alt+D", "Ctrl+E"];
    Filter => "filter", ["Ctrl+F"];
    Undo => "undo", ["Ctrl+Z"];
    Cut => "cut", ["Ctrl+X"];
    Copy => "copy", ["Ctrl+C"];
    Paste => "paste", ["Ctrl+V"];
    Delete => "delete", ["Delete"];
    DeletePermanently => "delete-permanently", ["Shift+Delete"];
    Rename => "rename", ["F2"];
    NewFolder => "new-folder", ["Ctrl+Shift+N"];
    NewTextFile => "new-text-file", ["Ctrl+N"];
    SelectAll => "select-all", ["Ctrl+A"];
    SelectNone => "select-none", ["Escape"];
    SplitView => "split-view", ["F8"];
    OtherSide => "other-side", ["F6"];
    ViewDetails => "view-details", [];
    ViewLargeIcons => "view-large-icons", [];
    ShowTree => "show-tree", ["F9"];
    ShowHidden => "show-hidden", ["Ctrl+H"];
    DarkMode => "dark-mode", [];
    CondensedText => "condensed-text", [];
    SortByName => "sort-by-name", [];
    SortByModified => "sort-by-modified", [];
    SortByType => "sort-by-type", [];
    SortBySize => "sort-by-size", [];
    SortDescending => "sort-descending", [];
    GroupByNone => "group-by-none", [];
    GroupByType => "group-by-type", [];
    Open => "open", ["Enter"];
    OpenInNewTab => "open-in-new-tab", ["Ctrl+Enter"];
    CopyAsPath => "copy-as-path", ["Ctrl+Shift+C"];
    ShowMoreOptions => "show-more-options", ["Shift+F10"];
    ChooseProgram => "choose-program", [];
    EditWithVim => "edit-with-vim", [];
    OpenWithNodusDraw => "open-with-nodus-draw", [];
    SelectLeft => "select-left", [];
    CompareToLeft => "compare-to-left", [];
    CompareSelected => "compare-selected", [];
    CreateShortcut => "create-shortcut", [];
    SendToBluetooth => "send-to-bluetooth", [];
    Properties => "properties", ["Alt+Enter"];
    NewShortcut => "new-shortcut", [];
    CmderHere => "cmder-here", [];
    CygwinHere => "cygwin-here", [];
    TerminalHere => "terminal-here", [];
    PowerShellHere => "powershell-here", [];
    HgWorkbench => "hg-workbench", [];
    ToggleFavourite => "favourite", ["Ctrl+D"];
    TogglePin => "pin-folder", [];
    KeepPinsVisible => "keep-pins-visible", [];
    Options => "options", [];
    EditSettings => "edit-settings", [];
    CheckPrograms => "check-programs", [];
    ShowShortcuts => "show-shortcuts", ["F1"];
    About => "about", [];
}

impl Command {
    /// Whether it acts on the selected files or folders.
    pub fn is_for_items(self) -> bool {
        use Command::*;
        matches!(
            self,
            Cut | Copy
                | Delete
                | DeletePermanently
                | Rename
                | Open
                | OpenInNewTab
                | CopyAsPath
                | ShowMoreOptions
                | Properties
        )
    }

    /// The program that the command starts, if it needs one that might be
    /// missing.
    pub fn program(self) -> Option<Program> {
        match self {
            Command::EditWithVim => Some(Program::Vim),
            Command::OpenWithNodusDraw => Some(Program::NodusDraw),
            Command::SelectLeft | Command::CompareToLeft | Command::CompareSelected => {
                Some(Program::BeyondCompare)
            }
            Command::SendToBluetooth => Some(Program::Bluetooth),
            Command::CmderHere => Some(Program::Cmder),
            Command::CygwinHere => Some(Program::Cygwin),
            Command::TerminalHere => Some(Program::Terminal),
            Command::PowerShellHere => Some(Program::PowerShell),
            Command::HgWorkbench => Some(Program::HgWorkbench),
            _ => None,
        }
    }

    /// Whether this needs files with real paths, which those on a phone lack.
    pub fn needs_path(self) -> bool {
        let is_direct = matches!(
            self,
            Command::Cut
                | Command::CopyAsPath
                | Command::Rename
                | Command::NewFolder
                | Command::NewTextFile
                | Command::NewShortcut
                | Command::CreateShortcut
                | Command::Properties
                | Command::ShowMoreOptions
                | Command::ChooseProgram
                | Command::OpenInExplorer
        );
        is_direct || self.program().is_some()
    }

    /// Whether a system has the command.
    ///
    /// On Linux some would make no sense, and others have yet to be written.
    pub fn exists_on(self, system: System) -> bool {
        use Command::*;
        let depends_on_windows = matches!(
            self,
            ShowMoreOptions
                | SendToBluetooth
                | NewShortcut
                | CmderHere
                | CygwinHere
                | PowerShellHere
        );
        let is_unwritten = matches!(
            self,
            SplitView
                | OtherSide
                | ViewDetails
                | ViewLargeIcons
                | GroupByNone
                | GroupByType
                | Filter
                | Options
        );
        match system {
            System::Windows => true,
            System::Linux => !(depends_on_windows || is_unwritten),
        }
    }

    pub fn from_id(id: &str) -> Option<Command> {
        Command::ALL.iter().copied().find(|command| command.id() == id)
    }
}

/// A key press, split into its parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shortcut<'a> {
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
    /// The name of the main key, such as `F5` or `T`.
    pub key: &'a str,
}

impl<'a> Shortcut<'a> {
    /// Splits text such as `Ctrl+Shift+T`.
    pub fn parse(text: &'a str) -> Shortcut<'a> {
        let mut shortcut = Shortcut { control: false, shift: false, alt: false, key: "" };
        for part in text.split('+') {
            match part {
                "Ctrl" => shortcut.control = true,
                "Shift" => shortcut.shift = true,
                "Alt" => shortcut.alt = true,
                key => shortcut.key = key,
            }
        }
        shortcut
    }

    /// Whether the keys mean something else while editing text, in which case
    /// the text box should have them.
    pub fn is_for_editing(&self) -> bool {
        let is_editing_key = matches!(
            self.key,
            "A" | "C" | "V" | "X" | "Z" | "Enter" | "Delete" | "Backspace" | "Left" | "Right"
        );
        is_editing_key && (!self.alt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn shortcuts_are_split_into_parts() {
        let shortcut = Shortcut::parse("Ctrl+Shift+T");
        assert!(shortcut.control && shortcut.shift && (!shortcut.alt));
        assert_eq!(shortcut.key, "T");
        assert!(Shortcut::parse("Ctrl+C").is_for_editing());
        assert!(!Shortcut::parse("Alt+Left").is_for_editing());
    }

    #[test]
    fn identifiers_and_shortcuts_are_unique() {
        let ids: HashSet<_> = Command::ALL.iter().map(|command| command.id()).collect();
        assert_eq!(ids.len(), Command::ALL.len());
        let shortcuts: Vec<_> =
            Command::ALL.iter().flat_map(|command| command.shortcuts()).collect();
        assert_eq!(shortcuts.iter().collect::<HashSet<_>>().len(), shortcuts.len());
        assert_eq!(Command::from_id("new-tab"), Some(Command::NewTab));
        assert_eq!(Command::from_id("nonsense"), None);
    }
}
