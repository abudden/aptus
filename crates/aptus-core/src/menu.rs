//! The contents of the menus, independently of how they are drawn.

use crate::archive::{self, ArchiveAction};
use crate::command::Command;
use crate::i18n::{Text, Translations};
use crate::location::Location;
use crate::nodus_draw;
use crate::programs::Program;
use crate::settings::Settings;
use crate::system::System;

/// What choosing a menu item does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Command(Command),
    Archive(ArchiveAction),
    /// Go to a folder.
    Go(Location),
    /// Open the selection with a program, by the name Windows gives it.
    OpenWith(String),
    /// Run a command from `aptus.toml`, by its identifier.
    Custom(String),
}

/// One item of a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Command(Command),
    /// An item whose name depends on what is selected.
    Named(String, Action),
    Separator,
    Submenu(Text, Vec<MenuItem>),
}

fn commands(list: &[Command]) -> Vec<MenuItem> {
    list.iter().copied().map(MenuItem::Command).collect()
}

/// Joins groups of items with separators, leaving out empty groups.
fn groups(groups: Vec<Vec<MenuItem>>) -> Vec<MenuItem> {
    let mut items = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !items.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.extend(group);
    }
    items
}

/// Leaves out the commands that a system does not have, and any submenus and
/// separators that are then of no use.
fn for_system(items: Vec<MenuItem>, system: System) -> Vec<MenuItem> {
    let keep = |item: MenuItem| match item {
        MenuItem::Command(command) | MenuItem::Named(_, Action::Command(command))
            if !command.exists_on(system) =>
        {
            None
        }
        MenuItem::Submenu(text, items) => {
            let items = for_system(items, system);
            (!items.is_empty()).then_some(MenuItem::Submenu(text, items))
        }
        item => Some(item),
    };
    let items: Vec<MenuItem> = items.into_iter().filter_map(keep).collect();
    let parts = items.split(|item| *item == MenuItem::Separator);
    groups(parts.map(<[MenuItem]>::to_vec).collect())
}

fn sort_by() -> MenuItem {
    use Command::*;
    MenuItem::Submenu(
        Text::MenuSortBy,
        groups(vec![
            commands(&[SortByName, SortByModified, SortByType, SortBySize]),
            commands(&[SortDescending]),
        ]),
    )
}

fn group_by() -> MenuItem {
    use Command::*;
    MenuItem::Submenu(Text::MenuGroupBy, commands(&[GroupByNone, GroupByType]))
}

fn view() -> MenuItem {
    use Command::*;
    MenuItem::Submenu(Text::MenuView, commands(&[ViewDetails, ViewLargeIcons]))
}

/// The commands that open another program in a folder.
const HERE: &[Command] = &[
    Command::CmderHere,
    Command::CygwinHere,
    Command::TerminalHere,
    Command::PowerShellHere,
    Command::HgWorkbench,
];

/// The menu bar, from left to right.
///
/// `favourites` holds the folders of the Favourites menu with their names.
pub fn menu_bar(
    is_available: &dyn Fn(Program) -> bool,
    favourites: &[(String, Location)],
    system: System,
) -> Vec<(Text, Vec<MenuItem>)> {
    use Command::*;
    let go = |(name, place): &(String, Location)| {
        MenuItem::Named(name.clone(), Action::Go(place.clone()))
    };
    let here = HERE.iter().copied().filter(|command| command.program().is_none_or(is_available));
    // Until there is an Options window on every system, the settings have to be
    // edited as text there.
    let settings = if Options.exists_on(system) { Options } else { EditSettings };
    let bar = vec![
        (
            Text::MenuFile,
            groups(vec![
                commands(&[NewTab, CloseTab, UndoCloseTab]),
                commands(&[NewFolder, NewTextFile, NewShortcut]),
                commands(&[RenameTab, LockTab]),
                commands(&[OpenInExplorer, Properties]),
                commands(&[Exit]),
            ]),
        ),
        (
            Text::MenuEdit,
            groups(vec![
                commands(&[Undo]),
                commands(&[Cut, Copy, Paste]),
                commands(&[Delete, DeletePermanently, Rename]),
                commands(&[CopyAsPath]),
                commands(&[SelectAll, SelectNone]),
                commands(&[EditAddress, Filter]),
            ]),
        ),
        (
            Text::MenuView,
            groups(vec![
                commands(&[ViewDetails, ViewLargeIcons]),
                vec![sort_by(), group_by()],
                commands(&[SplitView, OtherSide]),
                commands(&[ShowTree, KeepPinsVisible, ShowHidden]),
                commands(&[DarkMode, CondensedText]),
                commands(&[Back, Forward, Up, Refresh]),
                commands(&[NextTab, PreviousTab]),
            ]),
        ),
        (
            Text::MenuFavourites,
            groups(vec![
                commands(&[ToggleFavourite, TogglePin]),
                favourites.iter().map(go).collect(),
            ]),
        ),
        (
            Text::MenuTools,
            groups(vec![commands(&here.collect::<Vec<_>>()), commands(&[settings, CheckPrograms])]),
        ),
        (Text::MenuHelp, commands(&[ShowShortcuts, About])),
    ];
    bar.into_iter().map(|(text, items)| (text, for_system(items, system))).collect()
}

/// The menu for a tab.
pub fn tab_menu() -> Vec<MenuItem> {
    use Command::*;
    groups(vec![
        commands(&[CloseTab, UndoCloseTab, NewTab]),
        commands(&[RenameTab, LockTab]),
        commands(&[Refresh, OpenInExplorer]),
    ])
}

/// The right-click menus that can be customised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    /// For selected files, or files and folders together.
    File,
    /// For selected folders, in the list or the tree.
    Folder,
    /// For the empty space in a folder.
    Background,
}

impl MenuKind {
    pub const ALL: &'static [MenuKind] = &[MenuKind::File, MenuKind::Folder, MenuKind::Background];

    pub fn id(self) -> &'static str {
        match self {
            MenuKind::File => "file",
            MenuKind::Folder => "folder",
            MenuKind::Background => "background",
        }
    }

    /// The contents of the menu, unless the user has chosen others.
    #[rustfmt::skip]
    pub fn usual_items(self) -> &'static [&'static str] {
        match self {
            MenuKind::File => &[
                "open", "open-with", "edit-with-vim", "open-with-nodus-draw", "-",
                "7-zip", "select-left", "compare-to-left", "compare-selected", "-",
                "cut", "copy", "paste", "copy-as-path", "-",
                "delete", "delete-permanently", "rename", "-",
                "create-shortcut", "send-to-bluetooth", "-",
                "properties", "show-more-options",
            ],
            MenuKind::Folder => &[
                "open", "open-in-new-tab", "open-in-explorer", "-",
                "favourite", "pin-folder", "-",
                "7-zip", "select-left", "compare-to-left", "compare-selected", "-",
                "cmder-here", "cygwin-here", "terminal-here", "powershell-here",
                "hg-workbench", "-",
                "cut", "copy", "paste", "copy-as-path", "-",
                "delete", "delete-permanently", "rename", "-",
                "create-shortcut", "-",
                "properties", "show-more-options",
            ],
            MenuKind::Background => &[
                "new-folder", "new-text-file", "new-shortcut", "-",
                "view", "sort-by", "group-by", "refresh", "-",
                "paste", "undo", "-",
                "cmder-here", "cygwin-here", "terminal-here", "powershell-here",
                "hg-workbench", "open-in-explorer", "-",
                "properties", "show-more-options",
            ],
        }
    }
}

/// An item that was added to the usual ones after the first version.
pub struct Newcomer {
    /// The version of the menus that has it.
    pub version: u32,
    pub kind: MenuKind,
    pub item: &'static str,
    /// The items to put it after: the first of these that the menu has.
    pub after: &'static [&'static str],
}

/// Increase this when adding to `NEWCOMERS`.
pub const MENUS_VERSION: u32 = 2;

/// A menu that the user has arranged would otherwise never gain new items.
pub const NEWCOMERS: &[Newcomer] = &[Newcomer {
    version: 2,
    kind: MenuKind::File,
    item: "open-with-nodus-draw",
    after: &["edit-with-vim", "open-with", "open"],
}];

/// The item that is a dividing line.
pub const ITEM_LINE: &str = "-";

/// The names of items that are not commands.
pub const SUBMENUS: &[&str] = &["open-with", "7-zip", "view", "sort-by", "group-by"];

/// What to call an item in the Options window.
pub fn item_name(id: &str, settings: &Settings, translations: &Translations) -> String {
    if let Some(custom) = settings.commands.get(id) {
        return custom.name.clone();
    }
    let text = match id {
        ITEM_LINE => Text::OptionsLine,
        "open-with" => Text::MenuOpenWith,
        "7-zip" => Text::MenuSevenZip,
        "view" => Text::MenuView,
        "sort-by" => Text::MenuSortBy,
        "group-by" => Text::MenuGroupBy,
        _ => {
            let command = Command::from_id(id);
            return command.map_or(id, |command| translations.command(command)).to_string();
        }
    };
    translations.get(text).to_string()
}

/// Whether a system has an item of a right-click menu.
pub fn exists_on(item: &str, system: System) -> bool {
    match item {
        // Linux has programs of its own for archives, under "Open with".
        "7-zip" | "view" | "group-by" => system == System::Windows,
        _ => Command::from_id(item).is_none_or(|command| command.exists_on(system)),
    }
}

pub fn is_known_item(item: &str) -> bool {
    (item == ITEM_LINE) || SUBMENUS.contains(&item) || Command::from_id(item).is_some()
}

/// A program that can open the selected file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Handler {
    /// The name for menus.
    pub name: String,
    /// What Windows calls it, normally its path.
    pub id: String,
}

/// Everything that decides what a menu contains.
pub struct Context<'a> {
    pub translations: &'a Translations,
    pub settings: &'a Settings,
    /// The selected files and folders, and whether each is a folder.
    pub items: &'a [(Location, bool)],
    pub handlers: &'a [Handler],
    /// The usual program for the selected file.
    pub usual_handler: Option<&'a str>,
    /// Whether Nodus Draw is the usual program for every selected file.
    pub nodus_is_usual: bool,
    /// What Windows calls Nodus Draw, if it lists it for every selected file.
    pub nodus_handler: Option<&'a str>,
    /// The file remembered for comparing.
    pub left: Option<&'a Location>,
    pub is_available: &'a dyn Fn(Program) -> bool,
    /// Whether this is on a phone, where many commands cannot work.
    pub is_on_phone: bool,
    pub system: System,
}

impl Context<'_> {
    pub fn kind(&self) -> MenuKind {
        if self.items.is_empty() {
            MenuKind::Background
        } else if self.items.iter().all(|(_, is_folder)| *is_folder) {
            MenuKind::Folder
        } else {
            MenuKind::File
        }
    }

    /// Builds the menu, leaving out whatever does not apply.
    pub fn menu(&self) -> Vec<MenuItem> {
        let mut result = vec![Vec::new()];
        for item in self.settings.menu_items(self.kind()) {
            if item == "-" {
                result.push(Vec::new());
            } else if let (Some(item), Some(group)) = (self.item(&item), result.last_mut()) {
                group.push(item);
            }
        }
        for_system(groups(result), self.system)
    }

    fn item(&self, id: &str) -> Option<MenuItem> {
        let is_drive = |(item, _): &(Location, bool)| item.parent() == Some(Location::ThisPc);
        match id {
            "view" => return Some(view()),
            "sort-by" => return Some(sort_by()),
            "group-by" => return Some(group_by()),
            "open-with" | "7-zip" if self.is_on_phone => return None,
            "open-with" => return self.open_with(),
            "open-with-nodus-draw" => return self.nodus_draw(),
            "7-zip" => return self.seven_zip().filter(|_| !self.items.iter().any(is_drive)),
            _ => {}
        }
        if let Some(custom) = self.settings.commands.get(id) {
            let items = self.items.iter();
            let names: Vec<(&str, bool)> = items
                .map(|(place, is_folder)| (place.name().unwrap_or_default(), *is_folder))
                .collect();
            if self.is_on_phone || (!custom.is_for(&names)) {
                return None;
            }
            return Some(MenuItem::Named(custom.name.clone(), Action::Custom(id.to_string())));
        }
        let command = Command::from_id(id).filter(|command| self.applies(*command))?;
        let text = match (command, self.usual_handler, self.left) {
            (Command::Open, Some(name), _) => {
                Some(self.translations.format(Text::OpenWithProgram, &[("name", name)]))
            }
            (Command::CompareToLeft, _, Some(left)) => {
                let name = left.name().unwrap_or_default();
                Some(self.translations.format(Text::CompareToNamed, &[("name", name)]))
            }
            _ => None,
        };
        Some(match text {
            Some(text) => MenuItem::Named(text, Action::Command(command)),
            None => MenuItem::Command(command),
        })
    }

    /// Whether a command makes sense for the selection.
    fn applies(&self, command: Command) -> bool {
        if self.is_on_phone && command.needs_path() {
            return false;
        }
        if command.program().is_some_and(|program| !(self.is_available)(program)) {
            return false;
        }
        let count = self.items.len();
        let has_folder = self.items.iter().any(|(_, is_folder)| *is_folder);
        // Comparing needs two of the same kind.
        let is_like_left = || {
            let is_left = |(item, _): &(Location, bool)| Some(item) == self.left;
            self.left.is_some() && (count == 1) && (!self.items.iter().any(is_left))
        };
        // Some apply to one folder: the current one, or that selected.
        let is_one_folder = (count == 0) || ((count == 1) && has_folder);
        match command {
            Command::EditWithVim | Command::SendToBluetooth => (count > 0) && (!has_folder),
            Command::SelectLeft => count == 1,
            Command::CompareToLeft => is_like_left(),
            Command::CompareSelected => count == 2,
            Command::OpenInNewTab => has_folder,
            Command::OpenInExplorer | Command::ToggleFavourite | Command::TogglePin => {
                is_one_folder
            }
            command if HERE.contains(&command) => is_one_folder,
            _ => true,
        }
    }

    /// The item for Nodus Draw, unless opening the files uses it anyway.
    ///
    /// The desktop application is given any file that it supports.  The web
    /// application can only be started by Windows, and only for the types that
    /// the browser has registered.
    fn nodus_draw(&self) -> Option<MenuItem> {
        let is_supported = |(item, is_folder): &(Location, bool)| {
            (!is_folder) && nodus_draw::opens(item.name().unwrap_or_default())
        };
        let are_supported = (!self.items.is_empty()) && self.items.iter().all(is_supported);
        if self.is_on_phone || self.nodus_is_usual || (!are_supported) {
            return None;
        }
        let command = Command::OpenWithNodusDraw;
        if (self.is_available)(Program::NodusDraw) {
            return Some(MenuItem::Command(command));
        }
        let text = self.translations.command(command).to_string();
        self.nodus_handler.map(|id| MenuItem::Named(text, Action::OpenWith(id.to_string())))
    }

    fn open_with(&self) -> Option<MenuItem> {
        if self.items.iter().any(|(_, is_folder)| *is_folder) || self.items.is_empty() {
            return None;
        }
        let named = |handler: &Handler| {
            MenuItem::Named(handler.name.clone(), Action::OpenWith(handler.id.clone()))
        };
        let handlers = self.handlers.iter().map(named).collect();
        // Windows can only ask about one file at a time.
        let other = if self.items.len() == 1 { &[Command::ChooseProgram][..] } else { &[] };
        let items = groups(vec![handlers, commands(other)]);
        (!items.is_empty()).then_some(MenuItem::Submenu(Text::MenuOpenWith, items))
    }

    fn seven_zip(&self) -> Option<MenuItem> {
        use ArchiveAction::*;
        if self.items.is_empty() || (!(self.is_available)(Program::SevenZip)) {
            return None;
        }
        let item = |text: Text, name: &str, action: ArchiveAction| {
            let text = self.translations.format(text, &[("name", name)]);
            MenuItem::Named(text, Action::Archive(action))
        };
        let are_archives = self.items.iter().all(|(location, is_folder)| {
            (!is_folder) && archive::is_archive(location.name().unwrap_or_default())
        });
        let name = archive::archive_name(self.items);
        let mut extracting = Vec::new();
        if are_archives {
            // Each archive has a folder of its own.
            let folder = if self.items.len() == 1 { name.as_str() } else { "*" };
            if self.items.len() == 1 {
                extracting.push(item(Text::ArchiveOpen, "", Open));
            }
            extracting.extend([
                item(Text::ArchiveExtract, "", ExtractWithOptions),
                item(Text::ArchiveExtractHere, "", ExtractHere),
                item(Text::ArchiveExtractTo, folder, ExtractToFolder),
                item(Text::ArchiveTest, "", Test),
            ]);
        }
        let adding = vec![
            item(Text::ArchiveAdd, "", AddWithOptions),
            item(Text::ArchiveAddTo, &format!("{name}.7z"), Add7z),
            item(Text::ArchiveAddTo, &format!("{name}.zip"), AddZip),
        ];
        Some(MenuItem::Submenu(Text::MenuSevenZip, groups(vec![extracting, adding])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_groups_leave_no_stray_separators() {
        let items = groups(vec![
            vec![],
            commands(&[Command::Open]),
            vec![],
            commands(&[Command::Exit]),
            vec![],
        ]);
        let expected = [
            MenuItem::Command(Command::Open),
            MenuItem::Separator,
            MenuItem::Command(Command::Exit),
        ];
        assert_eq!(items, expected);
    }

    #[test]
    fn linux_leaves_out_what_it_lacks() {
        use Command::*;
        let separator = MenuItem::Separator;
        let command = MenuItem::Command;
        let items = vec![
            command(ShowMoreOptions),
            separator.clone(),
            view(),
            group_by(),
            separator.clone(),
            command(Copy),
            separator.clone(),
            MenuItem::Submenu(Text::MenuView, commands(&[ViewDetails, Up])),
        ];
        let expected =
            [command(Copy), separator, MenuItem::Submenu(Text::MenuView, commands(&[Up]))];
        assert_eq!(for_system(items.clone(), System::Linux), expected);
        assert_eq!(for_system(items.clone(), System::Windows), items);
        let has = |system: System, wanted: Command| {
            let bar = menu_bar(&|_| true, &[], system);
            bar.iter().any(|(_, items)| items.contains(&MenuItem::Command(wanted)))
        };
        assert!(has(System::Linux, EditSettings) && (!has(System::Linux, Options)));
        assert!(has(System::Windows, Options) && (!has(System::Windows, EditSettings)));
    }

    struct Example {
        items: Vec<(Location, bool)>,
        left: Option<Location>,
        settings: Settings,
        handlers: Vec<Handler>,
        missing: Vec<Program>,
        is_on_phone: bool,
        nodus_is_usual: bool,
        nodus_handler: Option<&'static str>,
    }

    /// Names ending in `\` are folders.
    fn selecting(names: &[&str]) -> Example {
        let item = |name: &&str| {
            (Location::path(r"C:\work").child(name.trim_end_matches('\\')), name.ends_with('\\'))
        };
        Example {
            items: names.iter().map(item).collect(),
            left: None,
            settings: Settings::default(),
            handlers: vec![Handler { name: "Notepad".to_string(), id: "np".to_string() }],
            missing: vec![],
            is_on_phone: false,
            nodus_is_usual: false,
            nodus_handler: None,
        }
    }

    impl Example {
        /// The menu as text, with the items of submenus following a `>`.
        fn menu(&self) -> Vec<String> {
            fn names(items: &[MenuItem]) -> Vec<String> {
                let name = |item: &MenuItem| match item {
                    MenuItem::Command(command) => command.id().to_string(),
                    MenuItem::Named(name, _) => name.clone(),
                    MenuItem::Separator => "-".to_string(),
                    MenuItem::Submenu(text, items) => {
                        format!("{} > {}", text.key(), names(items).join(", "))
                    }
                };
                items.iter().map(name).collect()
            }
            let context = Context {
                translations: &Translations::uk_english(System::Windows),
                settings: &self.settings,
                items: &self.items,
                handlers: &self.handlers,
                usual_handler: (self.items.len() == 1).then_some("Notepad"),
                nodus_is_usual: self.nodus_is_usual,
                nodus_handler: self.nodus_handler,
                left: self.left.as_ref(),
                is_available: &|program| !self.missing.contains(&program),
                is_on_phone: self.is_on_phone,
                system: System::Windows,
            };
            names(&context.menu())
        }

        fn has(&self, item: &str) -> bool {
            self.menu().iter().any(|name| name == item)
        }
    }

    #[test]
    fn a_file() {
        let example = selecting(&["notes.txt"]);
        let menu = example.menu();
        assert_eq!(menu[0], "Open with Notepad");
        assert_eq!(menu[1], "menu.open-with > Notepad, -, choose-program");
        let archive = "menu.seven-zip > Add to archive…, Add to “notes.7z”, Add to “notes.zip”";
        assert!(example.has(archive), "{menu:?}");
        assert!(example.has("edit-with-vim") && example.has("select-left"));
        assert!((!example.has("compare-selected")) && (!example.has("cmder-here")));
    }

    #[test]
    fn nodus_draw_as_an_application() {
        const ITEM: &str = "open-with-nodus-draw";
        let menu = selecting(&["plan.svg"]).menu();
        let vim = menu.iter().position(|item| item == "edit-with-vim").unwrap();
        assert_eq!(menu[vim + 1], ITEM);
        assert!(selecting(&["plan.svg", "photo.JPG"]).has(ITEM));
        for names in [&["a.txt"][..], &["a.svg", "a.txt"], &["a.svg", "b\\"], &["a.svg\\"], &[]] {
            assert!(!selecting(names).has(ITEM), "{names:?}");
        }
        // "Open" already uses it.
        assert!(!Example { nodus_is_usual: true, ..selecting(&["plan.svg"]) }.has(ITEM));
        assert!(!Example { is_on_phone: true, ..selecting(&["plan.svg"]) }.has(ITEM));
    }

    #[test]
    fn nodus_draw_as_a_web_application() {
        const TEXT: &str = "Open with Nodus Draw";
        let missing = || vec![Program::NodusDraw];
        let example = Example { missing: missing(), ..selecting(&["plan.svg"]) };
        assert!((!example.has(TEXT)) && (!example.has("open-with-nodus-draw")));
        let example = Example { nodus_handler: Some("x"), ..example };
        assert!(example.has(TEXT));
        assert!(!Example { nodus_is_usual: true, ..example }.has(TEXT));
    }

    #[test]
    fn newcomers_are_in_the_usual_menus() {
        for newcomer in NEWCOMERS {
            assert!(newcomer.kind.usual_items().contains(&newcomer.item));
            assert!((2..=MENUS_VERSION).contains(&newcomer.version));
        }
    }

    #[test]
    fn a_file_on_a_phone() {
        let example = Example { is_on_phone: true, ..selecting(&["photo.jpg"]) };
        let expected =
            ["Open with Notepad", "-", "copy", "paste", "-", "delete", "delete-permanently"];
        assert_eq!(example.menu(), expected);
    }

    #[test]
    fn everything_required_is_in_the_menus() {
        // With every program present, nothing usual may be missing for good.
        let mut example = selecting(&["notes.txt"]);
        example.left = Some(Location::path(r"C:\other.txt"));
        for item in ["Compare to “other.txt”", "send-to-bluetooth", "create-shortcut"] {
            assert!(example.has(item), "{item}");
        }
        for item in ["copy-as-path", "delete", "delete-permanently", "rename", "properties"] {
            assert!(example.has(item), "{item}");
        }
        let background = selecting(&[]);
        for item in ["new-shortcut", "cygwin-here", "hg-workbench", "open-in-explorer"] {
            assert!(background.has(item), "{item}");
        }
        for kind in MenuKind::ALL {
            assert!(kind.usual_items().iter().all(|item| is_known_item(item)));
        }
    }

    #[test]
    fn missing_programs_are_left_out() {
        let mut example = selecting(&["a.zip"]);
        assert!(example.menu().iter().any(|item| item.contains("Extract to “a\\”")));
        example.missing = Program::ALL.to_vec();
        let menu = example.menu();
        assert!((!example.has("edit-with-vim")) && (!menu.iter().any(|item| item.contains("zip"))));
        assert!(!menu.windows(2).any(|pair| (pair[0] == "-") && (pair[1] == "-")));
        let mut example = selecting(&[]);
        example.missing = Program::ALL.to_vec();
        assert!((!example.has("cmder-here")) && example.has("open-in-explorer"));
    }

    #[test]
    fn folders_and_mixtures() {
        let folder = selecting(&["src\\"]);
        assert!(folder.has("open-in-new-tab") && folder.has("terminal-here"));
        assert!(!folder.has("edit-with-vim"));
        let two = selecting(&["src\\", "docs\\"]);
        assert!(two.has("compare-selected") && (!two.has("terminal-here")));
        let mixture = selecting(&["src\\", "a.zip"]);
        assert!((!mixture.has("edit-with-vim")) && mixture.has("open-in-new-tab") == false);
        assert!(!mixture.menu().iter().any(|item| item.contains("Extract")));
    }

    #[test]
    fn customised_menus() {
        let mut example = selecting(&["a.txt"]);
        let text = "[menus]\nfile = ['cut', '-', 'mine', '-', '-']\n\
                    [commands.mine]\nname = 'Mine'\nprogram = 'x'";
        example.settings = Settings::from_text(text).0;
        assert_eq!(example.menu(), ["cut", "-", "Mine"]);
    }
}
