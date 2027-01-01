//! Where the Rust and C++ parts meet.
//!
//! The C++ part owns the window and only does what it is told.  Whatever the
//! user does arrives here as a call, and becomes an [`Event`] for the
//! application.  The opposite calls are made only from the main thread, apart
//! from `wake`.

use aptus_core::file_list::{Entry, FileList};
use aptus_core::location::Location;
use aptus_core::{linux_path, tab_rows};
use std::rc::Rc;

use crate::app::{self, Event, ListAction, TabAction, TreeAction};

#[cxx::bridge(namespace = "aptus")]
pub mod ffi {
    /// How to draw one tab.
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct TabLook {
        title: String,
        /// The full path, shown when pointing at it.
        tip: String,
        icon: String,
        is_locked: bool,
    }

    struct TabPlace {
        row: i32,
        left: i32,
        width: i32,
    }

    /// How to draw one row of the directory tree.
    #[derive(Clone, Debug, PartialEq, Eq)]
    struct TreeLook {
        /// Identifies the folder when the user does something with the row.
        place: String,
        name: String,
        icon: String,
        depth: i32,
        is_pinned: bool,
        /// Whether it has an arrow, and which way that points.
        has_arrow: bool,
        is_open: bool,
        is_current: bool,
    }

    /// An item of a menu.  Submenus are written out in full between an item
    /// that starts them and one that ends them.
    #[derive(Clone, Debug)]
    struct MenuLook {
        kind: MenuPart,
        text: String,
        shortcut: String,
        icon: String,
        /// What to report when it is chosen.
        number: i32,
        is_enabled: bool,
        has_tick: bool,
        is_ticked: bool,
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum MenuPart {
        Item,
        Line,
        Start,
        End,
    }

    struct Button {
        command: String,
        tip: String,
        icon: String,
        is_enabled: bool,
    }

    /// Keys that run a command.
    struct Keys {
        command: String,
        keys: String,
        /// Whether they only work in the list or tree, because they mean
        /// something else in a box for text.
        is_for_lists: bool,
    }

    /// What the list needs to remember when it is shown again.
    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct ListState {
        selected: Vec<i32>,
        /// The row with the keyboard, or -1.
        focused: i32,
        top: i32,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct WindowPlace {
        left: i32,
        top: i32,
        width: i32,
        height: i32,
        is_maximised: bool,
    }

    /// Why a folder cannot be shown.
    struct Explanation {
        title: String,
        place: String,
        advice: String,
        nearest: String,
        retry: String,
    }

    extern "Rust" {
        type ListData;
        fn row_count(self: &ListData) -> i32;
        /// The name as it should be shown.
        fn name(self: &ListData, row: i32) -> String;
        fn is_folder(self: &ListData, row: i32) -> bool;
        fn is_hidden(self: &ListData, row: i32) -> bool;
        /// Seconds since 1970, or the smallest number if it is not known.
        fn modified(self: &ListData, row: i32) -> i64;
        fn size_text(self: &ListData, row: i32) -> String;
        /// The row whose name starts with some text, starting to look at a
        /// row, or -1.
        fn find(self: &ListData, text: &str, start: i32) -> i32;

        /// Text for a control, by its key in the language file.
        fn text(key: &str) -> String;
        fn arrange_tabs(widths: &[i32], available: i32) -> Vec<TabPlace>;
        fn first_tab_row(active: i32, rows: i32, room: i32) -> i32;
        fn should_move_tab(
            widths: &[i32],
            available: i32,
            from: i32,
            to: i32,
            row: i32,
            x: i32,
        ) -> bool;
        fn menu_titles() -> Vec<String>;
        fn bar_menu(index: i32) -> Vec<MenuLook>;
        fn shortcuts() -> Vec<Keys>;

        fn on_wake();
        fn on_timer();
        fn on_activated();
        fn on_closing();
        /// The size of something has been changed by the user.
        fn on_layout(tree_width: i32, columns: &[i32]);
        /// `tree_place` is the folder chosen in the tree, if that has the
        /// keyboard, and otherwise empty.
        fn on_command(command: &str, tree_place: &str);
        fn on_menu_choice(number: i32, is_bar: bool);
        fn on_tab(action: &str, index: i32, other: i32);
        fn on_tree(action: &str, place: &str);
        fn on_list(action: &str, row: i32);
        fn on_sort(column: i32);
        fn on_address(text: &str);
        fn on_address_tab(text: &str);
        fn on_address_left();
        fn on_edited(text: &str);
    }

    unsafe extern "C++" {
        include!("aptus-linux/qt/window.h");

        // ----- The program as a whole -----

        /// Must be called before anything else.  `fonts` are the contents of
        /// font files.
        fn start(regular: &[u8], bold: &[u8], condensed: &[u8], condensed_bold: &[u8]);
        fn create_window(icon: &[u8], place: WindowPlace, tree_width: i32, columns: &[i32]);
        fn show_window();
        /// Runs until the window is closed.
        fn run();
        fn quit();
        /// Has `on_wake` called on the main thread.  Any thread may use this.
        fn wake();
        /// Has `on_timer` called once, after a time.  Only the last call counts.
        fn set_timer(milliseconds: i32);
        fn come_forward(token: &str);
        fn window_place() -> WindowPlace;
        fn apply_theme(is_dark: bool, is_condensed: bool);

        // ----- The parts of the window -----

        fn show_title(text: &str);
        fn show_buttons(buttons: &[Button]);
        fn show_address(text: &str);
        fn address_text() -> String;
        fn address_has_focus() -> bool;
        fn edit_address();
        fn show_tabs(tabs: &[TabLook], active: i32);
        fn show_tree(rows: &[TreeLook], is_visible: bool, pins_stay: bool, reveal: bool);
        fn show_list(list: Box<ListData>, state: &ListState, sort_column: i32, descending: bool);
        fn show_explanation(explanation: &Explanation);
        fn hide_explanation();
        fn list_state() -> ListState;
        fn select_rows(rows: &[i32]);
        fn focus_list();
        fn show_status(text: &str, is_warning: bool);

        // ----- Asking the user -----

        /// Shows a menu at the pointer.
        fn show_menu(items: &[MenuLook]);
        /// Lets the user edit the title of a tab.  The result arrives in
        /// `on_edited`.
        fn edit_tab(index: i32, text: &str);
        fn show_report(title: &str, text: &str);

        // ----- For the self-test -----

        fn process_events(milliseconds: i32);
        fn press_keys(keys: &str);
        fn type_address(text: &str);
        fn save_picture(path: &str) -> bool;
    }
}

/// The files shown in the list.
pub struct ListData(pub Rc<FileList>);

impl ListData {
    fn entry(&self, row: i32) -> Option<&Entry> {
        self.0.entry_at(usize::try_from(row).ok()?)
    }

    fn row_count(&self) -> i32 {
        self.0.row_count() as i32
    }

    fn name(&self, row: i32) -> String {
        self.entry(row).map(|entry| linux_path::shown(&entry.name)).unwrap_or_default()
    }

    fn is_folder(&self, row: i32) -> bool {
        self.entry(row).is_some_and(|entry| entry.is_folder)
    }

    fn is_hidden(&self, row: i32) -> bool {
        self.entry(row).is_some_and(|entry| entry.hidden)
    }

    fn modified(&self, row: i32) -> i64 {
        let time = self.entry(row).and_then(|entry| entry.modified);
        time.map_or(i64::MIN, |time| match time.duration_since(std::time::UNIX_EPOCH) {
            Ok(after) => after.as_secs() as i64,
            Err(before) => -(before.duration().as_secs() as i64),
        })
    }

    fn size_text(&self, row: i32) -> String {
        let entry = self.entry(row).filter(|entry| !entry.is_folder);
        entry.map(|entry| aptus_core::format::size(entry.size)).unwrap_or_default()
    }

    fn find(&self, text: &str, start: i32) -> i32 {
        let row = self.0.find_prefix(text, usize::try_from(start).unwrap_or_default());
        row.map_or(-1, |row| row as i32)
    }
}

fn text(key: &str) -> String {
    app::text(key).to_string()
}

fn arrange_tabs(widths: &[i32], available: i32) -> Vec<ffi::TabPlace> {
    let places = tab_rows::arrange(widths, available).into_iter();
    places
        .map(|place| ffi::TabPlace { row: place.row as i32, left: place.left, width: place.width })
        .collect()
}

fn first_tab_row(active: i32, rows: i32, room: i32) -> i32 {
    tab_rows::first_row(active as usize, rows as usize, room as usize) as i32
}

fn should_move_tab(widths: &[i32], available: i32, from: i32, to: i32, row: i32, x: i32) -> bool {
    tab_rows::should_move(widths, available, from as usize, to as usize, (row as usize, x))
}

fn menu_titles() -> Vec<String> {
    app::menu_titles()
}

fn bar_menu(index: i32) -> Vec<ffi::MenuLook> {
    app::bar_menu(index as usize)
}

fn shortcuts() -> Vec<ffi::Keys> {
    app::shortcuts()
}

fn on_wake() {
    app::handle_waiting();
}

fn on_timer() {
    app::handle(Event::Timer);
}

fn on_activated() {
    app::handle(Event::Activated);
}

fn on_closing() {
    app::handle(Event::Closing);
}

fn on_layout(tree_width: i32, columns: &[i32]) {
    app::handle(Event::Layout { tree_width, columns: columns.to_vec() });
}

fn on_command(command: &str, tree_place: &str) {
    if let Some(command) = aptus_core::command::Command::from_id(command) {
        let folder = (!tree_place.is_empty()).then(|| Location::from_text(tree_place));
        app::handle(Event::Command { command, folder });
    }
}

fn on_menu_choice(number: i32, is_bar: bool) {
    app::handle(Event::MenuChoice { number: number as usize, is_bar });
}

/// The actions are written out as text because both sides can then read them.
fn on_tab(action: &str, index: i32, other: i32) {
    let index = index as usize;
    let action = match action {
        "activate" => TabAction::Activate,
        "close" => TabAction::Close,
        "menu" => TabAction::Menu,
        "move" => TabAction::MoveTo(other as usize),
        "new" => TabAction::New,
        _ => unreachable!("unknown tab action {action}"),
    };
    app::handle(Event::Tab { action, index });
}

fn on_tree(action: &str, place: &str) {
    let action = match action {
        "go" => TreeAction::Go,
        "toggle" => TreeAction::Toggle,
        "open" => TreeAction::Open,
        "close" => TreeAction::Close,
        "new-tab" => TreeAction::NewTab,
        "menu" => TreeAction::Menu,
        _ => unreachable!("unknown tree action {action}"),
    };
    let place = Location::from_text(place);
    app::handle(Event::Tree { action, place });
}

fn on_list(action: &str, row: i32) {
    let action = match action {
        "open" => ListAction::Open,
        "new-tab" => ListAction::NewTab,
        "menu" => ListAction::Menu,
        "background-menu" => ListAction::BackgroundMenu,
        "selected" => ListAction::Selected,
        "nearest" => ListAction::Nearest,
        "retry" => ListAction::Retry,
        _ => unreachable!("unknown list action {action}"),
    };
    app::handle(Event::List { action, row });
}

fn on_sort(column: i32) {
    app::handle(Event::Sort(column));
}

fn on_address(text: &str) {
    app::handle(Event::AddressEntered(text.to_string()));
}

fn on_address_tab(text: &str) {
    app::handle(Event::AddressTab(text.to_string()));
}

fn on_address_left() {
    app::handle(Event::AddressLeft);
}

fn on_edited(text: &str) {
    app::handle(Event::Edited(text.to_string()));
}
