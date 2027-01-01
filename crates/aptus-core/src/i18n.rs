//! User-visible text.
//!
//! Every string shown to the user is looked up here by a [`Text`] identifier.
//! The wording lives in `locales/*.lang`, one `key = text` pair per line, so
//! that a translation is a new file rather than a code change.

use crate::command::Command;
use crate::system::System;
use std::collections::HashMap;

/// The UK English text built into the program.
const EN_GB: &str = include_str!("../locales/en-GB.lang");

/// What the keys start with for wording that only applies on Linux.  It takes
/// the place of the usual wording there.
const LINUX: &str = "linux.";

/// Defines the identifiers together with their keys in the language files, so
/// that the two lists cannot drift apart.
macro_rules! define_text {
    ($($name:ident => $key:literal,)*) => {
        /// Identifies one piece of user-visible text.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Text { $($name,)* }

        impl Text {
            /// Every identifier, used to check that translations are complete.
            pub const ALL: &'static [Text] = &[$(Text::$name,)*];

            /// The key used in the language files.
            pub fn key(self) -> &'static str {
                match self { $(Text::$name => $key,)* }
            }
        }
    };
}

define_text! {
    WindowTitle => "window.title",
    WindowTitleFolder => "window.title-folder",
    FilterHint => "filter.hint",
    ColumnName => "column.name",
    ColumnModified => "column.modified",
    ColumnType => "column.type",
    ColumnSize => "column.size",
    MenuFile => "menu.file",
    MenuEdit => "menu.edit",
    MenuView => "menu.view",
    MenuSortBy => "menu.sort-by",
    MenuGroupBy => "menu.group-by",
    MenuFavourites => "menu.favourites",
    UnlockTab => "menu.unlock-tab",
    RemoveFavourite => "menu.remove-favourite",
    UnpinFolder => "menu.unpin-folder",
    PlaceThisPc => "place.this-pc",
    DriveNamed => "drive.named",
    DriveLocal => "drive.local",
    DriveSystem => "drive.system",
    TypeFolder => "type.folder",
    TypeFile => "type.file",
    DriveRemovable => "drive.removable",
    DriveNetwork => "drive.network",
    DriveOptical => "drive.optical",
    DrivePhone => "drive.phone",
    GroupFolders => "group.folders",
    GroupPlain => "group.plain",
    GroupExtension => "group.extension",
    StatusItem => "status.item",
    StatusItems => "status.items",
    StatusFiltered => "status.filtered",
    StatusSelected => "status.selected",
    StatusReading => "status.reading",
    StatusCannotSave => "status.cannot-save",
    StatusHelperFailed => "status.helper-failed",
    StatusHelperProblem => "status.helper-problem",
    HelperNotRunning => "helper.not-running",
    UndoCreate => "undo.create",
    UndoRename => "undo.rename",
    UndoCopy => "undo.copy",
    UndoMove => "undo.move",
    UndoDelete => "undo.delete",
    NewFolderName => "new.folder",
    NewTextFileName => "new.text-file",
    ProblemWith => "problem.with",
    ProblemOthers => "problem.others",
    ProblemIntoItself => "problem.into-itself",
    ProblemSpecial => "problem.special",
    ProblemHoldsDrive => "problem.holds-drive",
    ProblemNoWastebasket => "problem.no-wastebasket",
    ConflictTaken => "conflict.taken",
    ConflictNew => "conflict.new",
    ConflictExisting => "conflict.existing",
    ConflictForAll => "conflict.for-all",
    ButtonReplace => "button.replace",
    ButtonKeepBoth => "button.keep-both",
    ButtonSkip => "button.skip",
    ButtonCancel => "button.cancel",
    ButtonYes => "button.yes",
    ButtonNo => "button.no",
    ProgressCopying => "progress.copying",
    ProgressMoving => "progress.moving",
    ProgressDeleting => "progress.deleting",
    ProgressUndoing => "progress.undoing",
    PropertiesName => "properties.name",
    PropertiesFolder => "properties.folder",
    PropertiesType => "properties.type",
    PropertiesSize => "properties.size",
    PropertiesCounting => "properties.counting",
    PropertiesContents => "properties.contents",
    PropertiesModified => "properties.modified",
    PropertiesAllowed => "properties.allowed",
    PropertiesOwner => "properties.owner",
    PropertiesLink => "properties.link",
    ConfirmTitle => "confirm.title",
    ConfirmDeleteOne => "confirm.delete-one",
    ConfirmDeleteMany => "confirm.delete-many",
    ConfirmNoBin => "confirm.no-bin",
    ConfirmRecycleOne => "confirm.recycle-one",
    NameEmpty => "name.empty",
    NameEnding => "name.ending",
    NameLetter => "name.letter",
    StatusChangeFailed => "status.change-failed",
    MenuTools => "menu.tools",
    MenuHelp => "menu.help",
    MenuOpenWith => "menu.open-with",
    MenuSevenZip => "menu.seven-zip",
    OpenWithProgram => "open.with-program",
    CompareToNamed => "compare.to-named",
    ToolbarTip => "toolbar.tip",
    OptionsLine => "options.line",
    OptionsTitle => "options.title",
    OptionsOk => "options.ok",
    OptionsCancel => "options.cancel",
    OptionsEditAsText => "options.edit-as-text",
    OptionsGeneral => "options.general",
    OptionsPrograms => "options.programs",
    OptionsMenuFile => "options.menu-file",
    OptionsMenuFolder => "options.menu-folder",
    OptionsMenuBackground => "options.menu-background",
    OptionsCommands => "options.commands",
    OptionsAddressBox => "options.address-box",
    OptionsOverlays => "options.overlays",
    OptionsSounds => "options.sounds",
    OptionsProgramsNote => "options.programs-note",
    OptionsAutomatic => "options.automatic",
    OptionsNotFound => "options.not-found",
    OptionsBrowse => "options.browse",
    OptionsInMenu => "options.in-menu",
    OptionsChoices => "options.choices",
    OptionsAdd => "options.add",
    OptionsRemove => "options.remove",
    OptionsUp => "options.up",
    OptionsDown => "options.down",
    OptionsUsual => "options.usual",
    OptionsNew => "options.new",
    OptionsDelete => "options.delete",
    OptionsNewName => "options.new-name",
    OptionsCommandsNote => "options.commands-note",
    OptionsName => "options.name",
    OptionsProgram => "options.program",
    OptionsArguments => "options.arguments",
    OptionsArgumentsNote => "options.arguments-note",
    OptionsFiles => "options.files",
    OptionsFilesHint => "options.files-hint",
    OptionsFromWindows => "options.from-windows",
    OptionsFromWindowsNote => "options.from-windows-note",
    OptionsFromWindowsNone => "options.from-windows-none",
    OptionsFromWindowsItem => "options.from-windows-item",
    OptionsCopy => "options.copy",
    OptionsInMenuFile => "options.in-menu-file",
    OptionsInMenuFolder => "options.in-menu-folder",
    OptionsInMenuBackground => "options.in-menu-background",
    OptionsShellNote => "options.shell-note",
    OptionsShellArgumentsNote => "options.shell-arguments-note",
    OptionsShellProblem => "options.shell-problem",
    OptionsCommandProblem => "options.command-problem",
    OptionsNotSaved => "options.not-saved",
    ChooserTitle => "chooser.title",
    ChooserPrograms => "chooser.programs",
    ChooserAll => "chooser.all",
    ArchiveOpen => "archive.open",
    ArchiveExtract => "archive.extract",
    ArchiveExtractHere => "archive.extract-here",
    ArchiveExtractTo => "archive.extract-to",
    ArchiveTest => "archive.test",
    ArchiveAdd => "archive.add",
    ArchiveAddTo => "archive.add-to",
    ButtonOpen => "button.open",
    ProgramAlways => "program.always",
    OwnEntryComment => "entry.comment",
    OwnEntryAdded => "entry.added",
    OwnEntryFailed => "entry.failed",
    ProgramVim => "program.vim",
    ProgramNodusDraw => "program.nodus-draw",
    ProgramSevenZip => "program.seven-zip",
    ProgramBeyondCompare => "program.beyond-compare",
    ProgramCmder => "program.cmder",
    ProgramCygwin => "program.cygwin",
    ProgramTerminal => "program.terminal",
    ProgramPowerShell => "program.powershell",
    ProgramHgWorkbench => "program.hg-workbench",
    ProgramBluetooth => "program.bluetooth",
    ReportFound => "report.found",
    ReportNotFound => "report.not-found",
    ReportAdvice => "report.advice",
    SettingsUnreadable => "settings.unreadable",
    SettingsUnknownProgram => "settings.unknown-program",
    SettingsShell => "settings.shell",
    SettingsUnknownItem => "settings.unknown-item",
    StatusSettings => "status.settings",
    StatusCannotRun => "status.cannot-run",
    StatusNoMatches => "status.no-matches",
    StatusCommandNeedsFolder => "status.command-needs-folder",
    StatusCommandNeedsDrive => "status.command-needs-drive",
    StatusPhoneCopy => "status.phone-copy",
    StatusPhoneManyCopies => "status.phone-copies",
    StatusLeftSelected => "status.left-selected",
    ShortcutName => "new.shortcut",
    ShortcutTo => "new.shortcut-to",
    AboutText => "about.text",
    FolderMissing => "folder.missing",
    FolderUnavailable => "folder.unavailable",
    FolderDenied => "folder.denied",
    FolderWaiting => "folder.waiting",
    ButtonNearest => "button.nearest",
    ButtonRetry => "button.retry",
}

/// A loaded set of translations.
pub struct Translations {
    entries: HashMap<&'static str, &'static str>,
}

impl Translations {
    /// Loads the built-in UK English text, as worded for a system.
    pub fn uk_english(system: System) -> Translations {
        let mut entries = parse(EN_GB);
        let special =
            entries.iter().filter_map(|(key, text)| Some((key.strip_prefix(LINUX)?, *text)));
        let special: Vec<(&str, &str)> = special.collect();
        entries.retain(|key, _| !key.starts_with(LINUX));
        if system == System::Linux {
            entries.extend(special);
        }
        Translations { entries }
    }

    /// Returns the text, or its key if missing, so that gaps are visible
    /// rather than fatal.
    pub fn get(&self, text: Text) -> &'static str {
        self.entries.get(text.key()).copied().unwrap_or(text.key())
    }

    /// Returns the name of a command, as shown in menus.
    pub fn command(&self, command: Command) -> &'static str {
        let key = format!("command.{}", command.id());
        self.entries.get(key.as_str()).copied().unwrap_or(command.id())
    }

    /// Returns the text with each `{name}` placeholder replaced by its value.
    pub fn format(&self, text: Text, values: &[(&str, &str)]) -> String {
        let mut result = self.get(text).to_string();
        for (name, value) in values {
            result = result.replace(&format!("{{{name}}}"), value);
        }
        result
    }
}

/// Parses a language file.  Blank lines and lines starting with `#` are
/// comments.
fn parse(source: &'static str) -> HashMap<&'static str, &'static str> {
    source
        .lines()
        .map(str::trim)
        .filter(|line| (!line.is_empty()) && (!line.starts_with('#')))
        .filter_map(|line| line.split_once('='))
        .map(|(key, text)| (key.trim(), text.trim()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uk_english_is_complete_and_has_nothing_unused() {
        for system in [System::Windows, System::Linux] {
            // Special wording under a key that does not exist would make the
            // number of entries differ.
            check_entries(&Translations::uk_english(system));
        }
    }

    fn check_entries(translations: &Translations) {
        for text in Text::ALL {
            assert!(translations.entries.contains_key(text.key()), "missing {}", text.key());
        }
        for command in Command::ALL {
            let key = format!("command.{}", command.id());
            assert!(translations.entries.contains_key(key.as_str()), "missing {key}");
        }
        assert_eq!(translations.entries.len(), Text::ALL.len() + Command::ALL.len());
    }

    #[test]
    fn some_wording_depends_on_the_system() {
        let name = |system| Translations::uk_english(system).command(Command::OpenInExplorer);
        assert_eq!(name(System::Windows), "Open in Explorer");
        assert_eq!(name(System::Linux), "Open in file manager");
    }

    #[test]
    fn placeholders_are_replaced() {
        let text = Translations::uk_english(System::Windows)
            .format(Text::StatusItems, &[("count", "1,234")]);
        assert_eq!(text, "1,234 items");
    }
}
