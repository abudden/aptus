//! Where the Rust and C++ parts meet.
//!
//! The C++ part owns the window and only does what it is told.  Whatever the
//! user does arrives here as a call, and becomes an [`Event`] for the
//! application.  The opposite calls are made only from the main thread, apart
//! from `wake`.

use aptus_core::file_list::{Entry, FileList};
use aptus_core::location::Location;
use aptus_core::operation::Effect;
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
        /// Whether the icon is that of a program, which may be missing.
        is_program: bool,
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

        /// The selected files as a list of addresses, for dragging them.
        fn dragged_files() -> String;
        /// Files are being dragged over the window.
        fn on_drag(uris: &str);
        /// What dropping them would do: 0 for nothing, 1 to copy, 2 to move.
        /// The folder is a place in the tree, or else the one in a tab, or
        /// else that in a row of the list, or else the current one.
        fn drop_action(place: &str, tab: i32, row: i32, control: bool, shift: bool) -> i32;
        fn on_drop(place: &str, tab: i32, row: i32, action: i32);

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
        /// A right-click menu has gone.  This comes after any choice.
        fn on_menu_closed();
        fn on_tab(action: &str, index: i32, other: i32);
        fn on_tree(action: &str, place: &str);
        fn on_list(action: &str, row: i32);
        fn on_sort(column: i32);
        fn on_address(text: &str);
        fn on_address_tab(text: &str);
        fn on_address_left();
        fn on_edited(text: &str);
        /// A new name was typed for a file.  `has_left` is whether the box has
        /// already gone.
        fn on_name(text: &str, has_left: bool);
        fn on_answer(number: i32, button: i32, is_for_all: bool);
        fn on_cancel(number: i32);
        /// A program was chosen from the list, by its position.
        fn on_program(index: i32, is_always: bool);
        fn on_clipboard();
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
        /// Closes the window.  `on_closing` then decides when to stop.
        fn quit();
        fn stop();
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
        /// Shows some rows faintly, because those files have been cut.
        fn show_cut(rows: &[i32]);
        fn show_status(text: &str, is_warning: bool);

        // ----- Asking the user -----

        /// Shows a menu at the pointer.
        fn show_menu(items: &[MenuLook]);
        /// Lets the user edit the title of a tab.  The result arrives in
        /// `on_edited`.
        fn edit_tab(index: i32, text: &str);
        /// Lets the user edit the name of a folder in the tree, or of a file
        /// in the list if `tree_place` is empty.  The first letters are
        /// selected.  The result arrives in `on_name`.
        fn edit_name(tree_place: &str, name: &str, selected: i32);
        /// Takes away the box for a new name.
        fn end_editing();
        /// Shows text in a window, with two columns if it has tabs.
        fn show_report(number: i32, title: &str, text: &str);
        /// Replaces the text.  Returns whether the window is still open.
        fn update_report(number: i32, text: &str) -> bool;
        /// Asks a question.  The result arrives in `on_answer`.  The last
        /// button is also for closing the window.  `for_all` is the name of a
        /// box to tick, if there is to be one.
        fn ask(number: i32, title: &str, text: &str, buttons: &[String], for_all: &str);
        /// Lets the user choose one of these programs.  The result arrives in
        /// `on_program`.  `always` is the name of a box to tick.
        fn choose_program(title: &str, names: &[String], icons: &[String], always: &str);
        fn show_progress(number: i32, title: &str, name: &str, permille: i32);
        fn hide_progress(number: i32);

        // ----- The clipboard -----

        /// Puts files on the clipboard in each of the usual forms.
        fn copy_files(uris: &str, desktop_text: &str, plain_text: &str, is_cut: bool);
        fn copy_text(text: &str);
        fn clear_clipboard();
        fn clipboard_has_files() -> bool;
        /// The files on the clipboard, in one of the forms that
        /// `linux_files::read_files` knows.
        fn clipboard_files() -> String;

        // ----- Information, which any thread can ask for -----

        /// The time now, such as `2026-04-20T17:00:00`.
        fn local_time() -> String;
        /// A time in seconds since 1970, in the form for the list.
        fn time_text(seconds: i64) -> String;
        /// The types that a file belongs to, starting with the most exact, or
        /// nothing if its name does not say.
        fn mime_types(path: &str, looks_inside: bool) -> Vec<String>;
        /// What the desktop calls a type of file.
        fn type_name(name: &str) -> String;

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

fn on_menu_closed() {
    app::handle(Event::MenuClosed);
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

fn dragged_files() -> String {
    app::ask(|app| app.dragged_files()).unwrap_or_default()
}

fn on_drag(uris: &str) {
    app::handle(Event::Drag(uris.to_string()));
}

fn drop_action(place: &str, tab: i32, row: i32, control: bool, shift: bool) -> i32 {
    let effect = app::ask(|app| {
        let folder = app.drop_folder(place, tab, row)?;
        app.drag_effect(&folder, control, shift)
    });
    match effect.flatten() {
        None => 0,
        Some(Effect::Copy) => 1,
        Some(Effect::Move) => 2,
    }
}

fn on_drop(place: &str, tab: i32, row: i32, action: i32) {
    let effect = if action == 2 { Effect::Move } else { Effect::Copy };
    if let Some(folder) = app::ask(|app| app.drop_folder(place, tab, row)).flatten() {
        app::handle(Event::Drop { folder, effect });
    }
}

fn on_name(text: &str, has_left: bool) {
    app::handle(Event::NameEntered { name: text.to_string(), has_left });
}

fn on_answer(number: i32, button: i32, is_for_all: bool) {
    let button = button as usize;
    app::handle(Event::Answered { number, button, is_for_all });
}

fn on_program(index: i32, is_always: bool) {
    app::handle(Event::ProgramChosen { index: index as usize, is_always });
}

fn on_cancel(number: i32) {
    app::handle(Event::CancelOperation(number));
}

fn on_clipboard() {
    app::handle(Event::ClipboardChanged);
}

fn on_edited(text: &str) {
    app::handle(Event::Edited(text.to_string()));
}
