//! The application: what is open, what is known about the disks, and what each
//! thing that the user does means.
//!
//! Everything that happens is an [`Event`], handled one at a time on the main
//! thread.  Qt can report something while an earlier event is still being
//! handled, for example when a control loses the keyboard because it was
//! hidden.  Such events wait their turn.

use aptus_core::address::{self as core_address, Completion};
use aptus_core::bookmarks::{self, Bookmarks};
use aptus_core::command::Command;
use aptus_core::file_list::{Arrangement, Entry, FileList, SortKey};
use aptus_core::format;
use aptus_core::i18n::{Text, Translations};
use aptus_core::linux_places::{DriveKind, UserFolder};
use aptus_core::listings::{Failure, Listings};
use aptus_core::location::Location;
use aptus_core::menu::{self, Action, MenuItem};
use aptus_core::operation::Effect;
use aptus_core::session::{Memory, Session, Step, Tab};
use aptus_core::state::{Layout, State, WindowPlacement};
use aptus_core::system::System;
use aptus_core::tree::{self, NodeState, TreeRow};
use aptus_core::{linux_path, store};
use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::address::{self, Found};
use crate::bridge::{ffi, ListData};
use crate::files;
use crate::io::{self, Drive, Io, Job, Reply};
use crate::launch;
use crate::operations::{Finished, Operations, PROGRESS_INTERVAL};
use crate::programs::Programs;
use crate::watch::{Changed, Watcher};

/// How long to collect changes before reading the folders again.
const CHANGE_DELAY: Duration = Duration::from_millis(100);
/// The same while files are only growing, which can go on for hours.
const CONTENTS_DELAY: Duration = Duration::from_millis(1000);
/// How often to see whether any folder is due to be checked.
const CHECK_INTERVAL: Duration = Duration::from_secs(1);
/// How long to wait after a change before saving, so that several quick
/// changes are saved together.
const SAVE_DELAY: Duration = Duration::from_millis(500);
/// How long to look for a typed path before going there anyway.  The tab then
/// shows that the drive is not responding.
const PATIENCE: Duration = Duration::from_millis(400);

const COLUMNS: [SortKey; 4] = [SortKey::Name, SortKey::Modified, SortKey::Type, SortKey::Size];

/// Something that has happened.
pub enum Event {
    Reply(Reply),
    Changed(Changed),
    SecondCopy {
        token: String,
        folders: Vec<String>,
        connection: UnixStream,
    },
    Timer,
    /// The user has come back to the window.
    Activated,
    Closing,
    Layout {
        tree_width: i32,
        columns: Vec<i32>,
    },
    /// The folder is set if it was chosen in the tree.
    Command {
        command: Command,
        folder: Option<Location>,
    },
    MenuChoice {
        number: usize,
        is_bar: bool,
    },
    /// A right-click menu has gone, whether or not anything was chosen.
    MenuClosed,
    Tab {
        action: TabAction,
        index: usize,
    },
    Tree {
        action: TreeAction,
        place: Location,
    },
    List {
        action: ListAction,
        row: i32,
    },
    /// The heading of a column was clicked.
    Sort(i32),
    AddressEntered(String),
    AddressTab(String),
    AddressLeft,
    /// The user has finished editing the title of a tab.
    Edited(String),
    /// A background thread has changed a file, or needs to ask something.
    Finished(Finished),
    Answered {
        number: i32,
        button: usize,
        is_for_all: bool,
    },
    CancelOperation(i32),
    /// Another program could not be started.
    CannotStart {
        program: String,
        reason: String,
    },
    /// A program was chosen to open a file with.
    ProgramChosen {
        index: usize,
        is_always: bool,
    },
    ClipboardChanged,
    /// A new name was typed for a file.
    NameEntered {
        name: String,
        has_left: bool,
    },
    /// Files are being dragged over the window.
    Drag(String),
    Drop {
        folder: Location,
        effect: Effect,
    },
}

#[derive(Clone, Copy, Debug)]
pub enum TabAction {
    Activate,
    Close,
    Menu,
    MoveTo(usize),
    New,
}

#[derive(Clone, Copy, Debug)]
pub enum TreeAction {
    Go,
    Toggle,
    Open,
    Close,
    NewTab,
    Menu,
}

#[derive(Clone, Copy, Debug)]
pub enum ListAction {
    Open,
    NewTab,
    Menu,
    BackgroundMenu,
    /// Different files are selected.
    Selected,
    /// The buttons shown when a folder cannot be opened.
    Nearest,
    Retry,
}

// ----- Passing on events -----

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static WAITING: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
    static TRANSLATIONS: Translations = Translations::uk_english(System::Linux);
}

/// Events from other threads.
static ARRIVING: Mutex<Vec<Event>> = Mutex::new(Vec::new());

/// Sends an event to the main thread from any other.
pub fn send(event: Event) {
    ARRIVING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(event);
    ffi::wake();
}

/// Handles the events from other threads.
pub fn handle_waiting() {
    let events =
        std::mem::take(&mut *ARRIVING.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    for event in events {
        handle(event);
    }
}

/// Handles an event, or leaves it for later if another is being handled.
pub fn handle(event: Event) {
    WAITING.with_borrow_mut(|waiting| waiting.push_back(event));
    handle_queue();
}

fn handle_queue() {
    APP.with(|app| {
        let Ok(mut app) = app.try_borrow_mut() else {
            return;
        };
        let Some(app) = app.as_mut() else {
            return;
        };
        while let Some(event) = WAITING.with_borrow_mut(VecDeque::pop_front) {
            app.handle(event);
        }
        app.set_timer();
    });
}

/// Uses the application directly, for the self-test.
pub fn with<T>(act: impl FnOnce(&mut App) -> T) -> T {
    let result = APP.with_borrow_mut(|app| act(app.as_mut().expect("the application is running")));
    handle_queue();
    result
}

/// Asks the application something, unless it is busy with an event.
pub fn ask<T>(look: impl FnOnce(&App) -> T) -> Option<T> {
    APP.with(|app| app.try_borrow().ok()?.as_ref().map(look))
}

/// Text from the language file.
pub fn text(key: &str) -> &'static str {
    let text = Text::ALL.iter().find(|text| text.key() == key);
    TRANSLATIONS.with(|translations| text.map_or("", |text| translations.get(*text)))
}

pub fn say(text: Text) -> String {
    TRANSLATIONS.with(|translations| translations.get(text).to_string())
}

pub fn say_with(text: Text, values: &[(&str, &str)]) -> String {
    TRANSLATIONS.with(|translations| translations.format(text, values))
}

/// The names of the items in a menu, one to a line, for the self-test.
pub fn menu_text(items: &[MenuItem]) -> String {
    let name = |item: &MenuItem| match item {
        MenuItem::Command(command) => {
            TRANSLATIONS.with(|translations| translations.command(*command).to_string())
        }
        MenuItem::Named(name, _) => name.clone(),
        MenuItem::Separator => "-".to_string(),
        MenuItem::Submenu(text, items) => format!("{}\n{}", say(*text), menu_text(items)),
    };
    items.iter().map(|item| name(item) + "\n").collect()
}

// ----- Answers that the window needs at once -----

pub fn menu_titles() -> Vec<String> {
    let bar = menu::menu_bar(&|_| false, &[], System::Linux);
    bar.iter().map(|(text, _)| say(*text)).collect()
}

/// The items of a menu in the menu bar, as they are when it opens.
pub fn bar_menu(index: usize) -> Vec<ffi::MenuLook> {
    APP.with(|app| {
        let mut app = app.try_borrow_mut().ok();
        let app = app.as_mut().and_then(|app| app.as_mut());
        app.map(|app| app.open_bar_menu(index)).unwrap_or_default()
    })
}

pub fn shortcuts() -> Vec<ffi::Keys> {
    let mut all = Vec::new();
    for command in Command::ALL.iter().filter(|command| command.exists_on(System::Linux)) {
        for keys in command.shortcuts() {
            let is_for_lists =
                aptus_core::command::Shortcut::parse(keys).is_for_editing() || (*keys == "Escape");
            all.push(ffi::Keys {
                command: command.id().to_string(),
                keys: keys.to_string(),
                is_for_lists,
            });
        }
    }
    all
}

// ----- The application -----

/// The folder and arrangement that the list shows.
#[derive(Clone)]
struct Shown {
    /// Which tab this is for, so that its selection can be kept.
    tab: usize,
    location: Location,
    entries: Option<Rc<Vec<Entry>>>,
    arrangement: Arrangement,
    files: Rc<FileList>,
}

/// Text that is being looked up.
struct PendingAddress {
    typed: String,
    /// Where it leads, if it is a full path.
    place: Option<Location>,
    /// When to stop waiting.
    until: Instant,
}

pub struct App {
    pub session: Session,
    pub layout: Layout,
    pub bookmarks: Bookmarks,
    pub listings: Listings,
    pub io: Io,
    watcher: Watcher,
    drives: Vec<Drive>,
    user_folders: Vec<UserFolder>,
    shown: Option<Shown>,
    /// The folder that the tree last made visible.
    sought: Option<Location>,
    /// Folders in which something has changed, and when to read them.
    changed: HashSet<Location>,
    changed_at: Option<Instant>,
    save_at: Option<Instant>,
    check_at: Instant,
    pending_address: Option<PendingAddress>,
    /// Shown in the status bar until the user does something else.
    message: Option<(String, bool)>,
    bar_actions: Vec<Action>,
    menu_actions: Vec<Action>,
    /// The folder whose menu is open, if it is not the one being viewed.
    pub menu_folder: Option<Location>,
    /// The folder in the list whose menu is open.  It is also selected.
    menu_item: Option<Location>,
    pub operations: Operations,
    pub programs: Programs,
    /// The window has been closed, but files are still being changed.
    is_closed: bool,
    /// The tab whose title is being edited.
    edited_tab: Option<usize>,
    has_started: bool,
    state_file: PathBuf,
}

/// How to start.
pub struct Options {
    /// Folders to open in new tabs.
    pub folders: Vec<Location>,
    /// Where the files of Aptus are.
    pub own_folder: PathBuf,
}

/// Creates the window and reads what was open last time.
pub fn create(options: Options) {
    let state_file = options.own_folder.join("aptus-state.toml");
    let state = store::load(&state_file, |text| State::from_text(text, files::home()))
        .unwrap_or_else(|| State::new(files::home()));
    let place = state.layout.window.map(|window| ffi::WindowPlace {
        left: window.left,
        top: window.top,
        width: window.width,
        height: window.height,
        is_maximised: window.maximised,
    });
    ffi::start(
        include_bytes!("../../aptus-win/fonts/AtkinsonHyperlegible-Regular.ttf"),
        include_bytes!("../../aptus-win/fonts/AtkinsonHyperlegible-Bold.ttf"),
        include_bytes!("../../aptus-win/fonts/AptusCondensed-Regular.ttf"),
        include_bytes!("../../aptus-win/fonts/AptusCondensed-Bold.ttf"),
    );
    ffi::apply_theme(state.layout.dark, state.layout.condensed);
    ffi::create_window(
        include_bytes!("../icon/aptus.png"),
        place.unwrap_or_default(),
        state.layout.tree_width,
        &state.layout.columns,
    );
    let mut app = App {
        session: state.session,
        layout: state.layout,
        bookmarks: state.bookmarks,
        listings: Listings::default(),
        io: Io::new(),
        watcher: Watcher::new(),
        drives: Vec::new(),
        user_folders: Vec::new(),
        shown: None,
        sought: None,
        changed: HashSet::new(),
        changed_at: None,
        save_at: None,
        check_at: Instant::now() + CHECK_INTERVAL,
        pending_address: None,
        message: None,
        bar_actions: Vec::new(),
        menu_actions: Vec::new(),
        menu_folder: None,
        menu_item: None,
        operations: Operations::default(),
        programs: Programs::new(&options.own_folder),
        is_closed: false,
        edited_tab: None,
        has_started: false,
        state_file,
    };
    for folder in options.folders {
        app.session.open_in_new_tab(folder);
    }
    app.read(&Location::ThisPc);
    app.show();
    app.check_programs();
    ffi::focus_list();
    APP.set(Some(app));
}

impl App {
    fn handle(&mut self, event: Event) {
        match event {
            Event::Reply(reply) => self.received(reply),
            Event::Changed(changed) => self.note_change(changed),
            Event::SecondCopy { token, folders, mut connection } => {
                for folder in folders {
                    self.session.open_in_new_tab(Location::from_text(&folder));
                }
                self.show();
                self.is_closed = false;
                ffi::come_forward(&token);
                // If the other copy has given up, there is nobody to tell.
                let _ = connection.write_all(b"1");
            }
            Event::Timer => self.time_has_passed(),
            Event::Activated => {
                self.check_all();
                self.check_programs();
            }
            Event::Closing => {
                self.is_closed = true;
                self.stop_if_closed();
            }
            Event::Finished(finished) => self.change_finished(finished),
            Event::Answered { number, button, is_for_all } => {
                self.question_answered(number, button, is_for_all);
            }
            Event::CannotStart { program, reason } => self.tell_cannot_run(&program, &reason),
            Event::ProgramChosen { index, is_always } => self.program_chosen(index, is_always),
            Event::CancelOperation(number) => self.cancel_operation(number),
            Event::ClipboardChanged => self.clipboard_changed(),
            Event::NameEntered { name, has_left } => self.name_entered(&name, has_left),
            Event::Drag(uris) => self.drag_started(&uris),
            Event::Drop { folder, effect } => self.dropped(&folder, effect),
            Event::Layout { tree_width, columns } => {
                self.layout.tree_width = tree_width;
                if let Ok(columns) = columns.try_into() {
                    self.layout.columns = columns;
                }
                self.save_soon();
            }
            Event::Command { command, folder } => {
                self.menu_folder = folder.filter(|_| command.is_for_items());
                self.run(command);
                self.menu_folder = None;
            }
            Event::MenuChoice { number, is_bar } => {
                let actions = if is_bar { &self.bar_actions } else { &self.menu_actions };
                if let Some(action) = actions.get(number).cloned() {
                    self.act(action);
                }
                self.forget_menu();
            }
            Event::MenuClosed => self.forget_menu(),
            Event::Tab { action, index } => self.tab_event(action, index),
            Event::Tree { action, place } => self.tree_event(action, place),
            Event::List { action, row } => self.list_event(action, row),
            Event::Sort(column) => {
                if let Some(key) = COLUMNS.get(column as usize) {
                    self.change(|session| {
                        let pane = session.tab_mut().pane_mut();
                        pane.sort = pane.sort.clicked(*key);
                    });
                }
            }
            Event::AddressEntered(typed) => self.address_entered(typed),
            Event::AddressTab(typed) => self.complete_address(typed),
            Event::AddressLeft => {
                self.show_address();
                ffi::focus_list();
            }
            Event::Edited(text) => {
                if let Some(tab) =
                    self.edited_tab.take().and_then(|index| self.session.tab_at_mut(index))
                {
                    tab.custom_name = Some(text).filter(|text| !text.trim().is_empty());
                    self.show();
                    self.save_soon();
                }
            }
        }
    }

    // ----- Time -----

    /// Asks to be told when the next thing is due.
    fn set_timer(&self) {
        let pending = self.pending_address.as_ref().map(|pending| pending.until);
        let others = [self.changed_at, self.save_at, pending];
        let mut next = others.into_iter().flatten().fold(self.check_at, Instant::min);
        if self.operations.is_busy() {
            next = next.min(Instant::now() + PROGRESS_INTERVAL);
        }
        let wait = next.saturating_duration_since(Instant::now());
        // Rounding down would only mean being told too early.
        ffi::set_timer(wait.as_millis() as i32 + 1);
    }

    fn time_has_passed(&mut self) {
        self.show_progress();
        let now = Instant::now();
        let is_due = |time: Option<Instant>| time.is_some_and(|time| time <= now);
        if is_due(self.changed_at) {
            self.changed_at = None;
            let visible = self.visible_folders();
            for folder in std::mem::take(&mut self.changed) {
                // Other tabs read their folders when they are next shown.
                if visible.contains(&folder) {
                    self.read(&folder);
                }
            }
        }
        if is_due(self.save_at) {
            self.save_at = None;
            if let Some(text) = self.state_text() {
                self.io.start(Job::Save { path: self.state_file.clone(), text });
            }
        }
        if is_due(self.pending_address.as_ref().map(|pending| pending.until)) {
            self.stop_waiting_for_address();
        }
        if is_due(Some(self.check_at)) {
            self.check_at = now + CHECK_INTERVAL;
            if self.io.check_mounts() {
                // A drive has been connected or removed.
                self.read(&Location::ThisPc);
                self.check_all();
            }
            self.check_unwatched(now);
        }
    }

    // ----- Saving -----

    pub fn save_soon(&mut self) {
        // Each change puts it off a little, but not for ever.
        self.save_at.get_or_insert(Instant::now() + SAVE_DELAY);
    }

    fn state_text(&mut self) -> Option<String> {
        let place = ffi::window_place();
        self.layout.window = Some(WindowPlacement {
            left: place.left,
            top: place.top,
            width: place.width,
            height: place.height,
            maximised: place.is_maximised,
        });
        let state = State {
            layout: self.layout.clone(),
            bookmarks: self.bookmarks.clone(),
            session: self.session.clone(),
        };
        state.to_text().map_err(|error| files::log(&format!("Could not save: {error}"))).ok()
    }

    /// Ends Aptus if its window has been closed, but not in the middle of
    /// changing files.  Their progress stays on screen.
    pub fn stop_if_closed(&mut self) {
        if !self.is_closed {
            return;
        }
        if self.operations.is_busy() {
            // In case the computer is turned off before the end.
            self.save_soon();
        } else {
            self.save_finally();
            ffi::stop();
        }
    }

    /// Saves everything before returning, because Aptus is about to end.
    fn save_finally(&mut self) {
        if let Some(text) = self.state_text() {
            io::save(&self.state_file, &text, true);
        }
    }

    // ----- Reading folders -----

    pub fn location(&self) -> Location {
        self.session.tab().pane().location.clone()
    }

    /// Starts reading a folder, unless that is already happening.
    pub fn read(&mut self, location: &Location) {
        if self.listings.request(location) {
            self.io.start(Job::Read(location.clone()));
        }
    }

    fn received(&mut self, reply: Reply) {
        match reply {
            Reply::Read { location, result, taken } => {
                files::timing("Read a folder", taken);
                let received = self.listings.receive(&location, result, taken);
                if received.read_again {
                    self.read(&location);
                }
                if received.is_changed {
                    self.show_known();
                } else {
                    // It may have been replaced by another of the same name.
                    self.watcher.set_interest(self.visible_folders());
                }
                if (!self.has_started) && (location == self.location()) {
                    self.has_started = true;
                    if let Some(time) = files::time_since_start() {
                        files::timing("Start to first folder shown", time);
                    }
                }
            }
            Reply::Drives { drives, folders, taken } => {
                let entry = |drive: &Drive| Entry {
                    name: drive_name(drive),
                    is_folder: true,
                    ..Entry::default()
                };
                let entries = drives.iter().map(entry).collect();
                let places = drives.iter().map(|drive| Location::path(&drive.path)).collect();
                self.drives = drives;
                self.user_folders = folders;
                self.listings.receive(&Location::ThisPc, Ok(entries), taken);
                self.listings.set_subfolders(&Location::ThisPc, places);
                self.show_known();
            }
            Reply::Nearest { wanted, found } => {
                // The user may have gone elsewhere while this was happening.
                if self.location() == wanted {
                    self.navigate(found);
                }
            }
            Reply::Looked { typed, found } => self.address_was_looked_up(&typed, found),
            Reply::Completing { typed, entries } => self.address_was_completed(&typed, &entries),
            Reply::Programs(news) => self.programs_were_found(*news),
            Reply::Saved(Ok(())) => {}
            Reply::Saved(Err(error)) => {
                let reason = error.to_string();
                self.tell(say_with(Text::StatusCannotSave, &[("reason", &reason)]));
            }
        }
    }

    // ----- Keeping up to date -----

    /// The folders in the active tab: that listed, and those open in the tree.
    fn visible_folders(&self) -> HashSet<Location> {
        let mut folders = HashSet::from([self.location()]);
        if self.session.tab().tree_visible {
            let rows = self.tree_rows(&mut Vec::new()).into_iter();
            let open = rows.filter(|row| (row.state != NodeState::Closed) && (!row.is_pinned));
            folders.extend(open.map(|row| row.location));
        }
        folders.remove(&Location::ThisPc);
        folders
    }

    /// The visible folders on drives that report changes.
    fn watch_visible_folders(&self) {
        let mut folders = self.visible_folders();
        folders.retain(|folder| !self.io.is_remote(folder));
        self.watcher.set_interest(folders);
    }

    /// Another program has changed something.
    fn note_change(&mut self, changed: Changed) {
        match changed.folder {
            Some(folder) => {
                self.changed.insert(folder);
            }
            // If details were lost, any visible folder could have changed.
            None => self.changed.extend(self.visible_folders()),
        }
        let delay = if changed.is_contents { CONTENTS_DELAY } else { CHANGE_DELAY };
        let at = Instant::now() + delay;
        // Never put it off, or constant changes would never be shown.
        self.changed_at = Some(self.changed_at.map_or(at, |earlier| earlier.min(at)));
    }

    /// Checks folders on drives that do not report changes, and tries again
    /// those that could not be opened.
    fn check_unwatched(&mut self, now: Instant) {
        let listed = self.location();
        let mut due: Vec<Location> = Vec::new();
        // For the tree, try only one failed folder on each drive, because each
        // attempt could keep that drive busy for a long time.
        let mut tried = HashSet::new();
        if self.listings.failure(&listed).is_some() {
            tried.insert(self.io.root_of(&listed));
        }
        if self.listings.failure(&listed).is_some() || (!self.watcher.is_watched(&listed)) {
            due.push(listed.clone());
        }
        for folder in self.visible_folders() {
            let has_failed = self.listings.failure(&folder).is_some();
            if has_failed
                && self.listings.is_due(&folder, now)
                && tried.insert(self.io.root_of(&folder))
            {
                due.push(folder);
            }
        }
        due.retain(|folder| self.listings.is_due(folder, now));
        for folder in due {
            self.read(&folder);
        }
    }

    /// Checks everything on screen, as changes may have been missed.
    fn check_all(&mut self) {
        if self.has_started {
            for folder in self.visible_folders() {
                self.read(&folder);
            }
        }
    }

    /// Forgets folders that no tab shows, so that memory use stays small.
    fn forget_unused_folders(&mut self) {
        let mut wanted = HashSet::from([Location::ThisPc]);
        for pane in self.session.tabs().iter().flat_map(|tab| &tab.panes) {
            wanted.insert(pane.location.clone());
            wanted.extend(pane.expanded.iter().cloned());
        }
        self.listings.retain(&wanted);
    }

    // ----- Showing things -----

    /// Changes the tabs, and then shows the result.
    pub fn change(&mut self, change: impl FnOnce(&mut Session)) {
        self.remember();
        change(&mut self.session);
        self.message = None;
        self.show();
        self.save_soon();
    }

    /// Keeps the selection and position of the list, for returning to it.
    fn remember(&mut self) {
        let Some(shown) = self.shown.as_ref().filter(|shown| shown.entries.is_some()) else {
            return;
        };
        let state = ffi::list_state();
        let name =
            |row: &i32| Some(shown.files.entry_at(usize::try_from(*row).ok()?)?.name.clone());
        let memory = Memory {
            selected: state.selected.iter().filter_map(name).collect(),
            focused: name(&state.focused),
            top_row: state.top.max(0) as usize,
            scroll: 0,
        };
        let location = shown.location.clone();
        if let Some(tab) = self.session.tab_at_mut(shown.tab) {
            if tab.pane().location == location {
                tab.pane_mut().memory = memory;
            }
        }
    }

    /// Shows the active tab, and reads its folders if necessary.
    pub fn show(&mut self) {
        let location = self.location();
        // Show what is known at once, and check whether it is still right.
        self.show_known_keeping(false);
        if location != Location::ThisPc {
            self.read(&location);
        }
        self.show_address();
    }

    /// Shows the active tab afresh after something has been read.
    pub fn show_known(&mut self) {
        self.show_known_keeping(true);
    }

    fn show_known_keeping(&mut self, keep: bool) {
        if keep {
            self.remember();
        }
        self.show_tabs();
        self.show_tree();
        self.show_list();
        self.show_buttons();
        self.show_status();
        self.watch_visible_folders();
    }

    fn show_tabs(&self) {
        let look = |tab: &Tab| ffi::TabLook {
            title: self.tab_title(tab),
            tip: linux_path::shown(&self.place_name(&tab.pane().location)),
            icon: self.icon_of(&tab.pane().location),
            is_locked: tab.locked,
        };
        let tabs: Vec<ffi::TabLook> = self.session.tabs().iter().map(look).collect();
        ffi::show_tabs(&tabs, self.session.active_index() as i32);
        let folder = self.tab_title(self.session.tab());
        ffi::show_title(&say_with(Text::WindowTitleFolder, &[("folder", &folder)]));
    }

    /// Works out the rows of the tree.
    fn tree_rows(&self, unread: &mut Vec<Location>) -> Vec<TreeRow> {
        let pane = self.session.tab().pane();
        let mut tops: Vec<Location> =
            self.user_folders.iter().map(|folder| Location::path(&folder.path)).collect();
        tops.push(Location::ThisPc);
        let subfolders = |location: &Location| -> Option<Vec<Location>> {
            let folders = self.listings.subfolders(location)?.iter();
            let is_shown = |folder: &&aptus_core::listings::Subfolder| {
                self.layout.show_hidden
                    || (!folder.hidden)
                    || pane.location.is_within(&folder.location)
            };
            Some(folders.filter(is_shown).map(|folder| folder.location.clone()).collect())
        };
        tree::rows(&self.bookmarks.pinned, &tops, &pane.expanded, &subfolders, unread)
    }

    fn show_tree(&mut self) {
        let mut unread = Vec::new();
        let rows = self.tree_rows(&mut unread);
        let tab = self.session.tab();
        let current = &tab.pane().location;
        let look = |row: &TreeRow| ffi::TreeLook {
            place: row.location.text().to_string(),
            name: self.short_name(&row.location),
            icon: self.icon_of(&row.location),
            depth: row.depth as i32,
            is_pinned: row.is_pinned,
            has_arrow: row.state != NodeState::Empty,
            is_open: row.state == NodeState::Open,
            is_current: row.location == *current,
        };
        let looks: Vec<ffi::TreeLook> = rows.iter().map(look).collect();
        // Move the tree only when going somewhere, and not until the rows
        // leading there are known.
        let is_listed = rows.iter().any(|row| (row.location == *current) && (!row.is_pinned));
        let reveal = is_listed && (self.sought.as_ref() != Some(current));
        ffi::show_tree(&looks, tab.tree_visible, tab.pins_stay_visible, reveal);
        if reveal {
            self.sought = Some(current.clone());
        }
        if self.session.tab().tree_visible {
            for location in unread {
                if self.listings.is_unknown(&location) {
                    self.read(&location);
                }
            }
        }
    }

    fn show_list(&mut self) {
        let location = self.location();
        if let Some(failure) = self.listings.failure(&location) {
            let title = match failure {
                Failure::Missing => Text::FolderMissing,
                Failure::Unavailable => Text::FolderUnavailable,
                Failure::Denied => Text::FolderDenied,
            };
            ffi::show_explanation(&ffi::Explanation {
                title: say(title),
                place: linux_path::shown(&self.place_name(&location)),
                advice: say(Text::FolderWaiting),
                nearest: say(Text::ButtonNearest),
                retry: say(Text::ButtonRetry),
            });
        } else {
            ffi::hide_explanation();
        }
        let pane = self.session.tab().pane();
        let arrangement = Arrangement {
            sort: pane.sort,
            show_hidden: self.layout.show_hidden,
            ..Arrangement::default()
        };
        let entries = self.listings.entries(&location);
        let tab = self.session.active_index();
        let is_same = self.shown.as_ref().is_some_and(|shown| {
            let has_same_entries = match (&shown.entries, &entries) {
                (Some(shown), Some(entries)) => Rc::ptr_eq(shown, entries),
                (None, None) => true,
                _ => false,
            };
            has_same_entries
                && (shown.location == location)
                && (shown.arrangement == arrangement)
                && (shown.tab == tab)
        });
        if is_same {
            return;
        }
        let list = entries.as_deref().cloned().unwrap_or_default();
        let files = Rc::new(FileList::new(list, &arrangement));
        let memory = &pane.memory;
        let row = |name: &String| files.row_of(name).map(|row| row as i32);
        let state = ffi::ListState {
            selected: memory.selected.iter().filter_map(row).collect(),
            focused: memory.focused.as_ref().and_then(row).unwrap_or(-1),
            top: memory.top_row as i32,
        };
        let sort = pane.sort;
        let column = COLUMNS.iter().position(|key| *key == sort.key).unwrap_or_default() as i32;
        ffi::show_list(Box::new(ListData(files.clone())), &state, column, sort.descending);
        self.shown = Some(Shown { tab, location, entries, arrangement, files });
        self.refresh_cut();
        self.select_awaited();
    }

    /// The names in the list, for the self-test.
    pub fn shown_names(&self) -> Vec<String> {
        let files = self.shown.as_ref().filter(|shown| shown.entries.is_some());
        let files = files.map(|shown| shown.files.clone()).unwrap_or_default();
        let name = |row| files.entry_at(row).map(|entry| entry.name.clone());
        (0..files.row_count()).filter_map(name).collect()
    }

    /// Selects files by name, for the self-test.
    pub fn select_names(&self, names: &[&str]) {
        let shown = self.shown_names();
        let row = |name: &&str| shown.iter().position(|shown| shown == name);
        let mut rows: Vec<i32> = names.iter().filter_map(row).map(|row| row as i32).collect();
        rows.sort_unstable();
        ffi::select_rows(&rows);
    }

    /// The message in the status bar, if there is one.
    pub fn message(&self) -> Option<&str> {
        self.message.as_ref().map(|(message, _)| message.as_str())
    }

    /// Shows the files that have been cut faintly.
    pub fn refresh_cut(&self) {
        let cut = &self.operations.cut;
        let here = self.location();
        let names = cut.iter().filter(|place| place.parent().as_ref() == Some(&here));
        let files = self.shown.as_ref().map(|shown| &shown.files);
        let row = |place: &Location| Some(files?.row_of(place.name()?)? as i32);
        ffi::show_cut(&names.filter_map(row).collect::<Vec<i32>>());
    }

    /// The folder that files would be dropped in.  See `bridge.rs`.
    pub fn drop_folder(&self, place: &str, tab: i32, row: i32) -> Option<Location> {
        if !place.is_empty() {
            return Some(Location::from_text(place));
        }
        if let Ok(tab) = usize::try_from(tab) {
            return self.session.tabs().get(tab).map(|tab| tab.pane().location.clone());
        }
        let item = self.item_at(row).filter(|(_, entry)| entry.is_folder);
        Some(item.map_or_else(|| self.location(), |(folder, _)| folder))
    }

    fn show_buttons(&self) {
        let buttons: Vec<ffi::Button> = [
            (Command::Back, "go-previous"),
            (Command::Forward, "go-next"),
            (Command::Up, "go-up"),
            (Command::NewFolder, "folder-new"),
            (Command::NewTextFile, "document-new"),
        ]
        .into_iter()
        .map(|(command, icon)| ffi::Button {
            command: command.id().to_string(),
            tip: self.command_tip(command),
            icon: icon.to_string(),
            is_enabled: self.state_of(command).0,
        })
        .collect();
        ffi::show_buttons(&buttons);
    }

    fn command_tip(&self, command: Command) -> String {
        let name = self.command_text(command);
        match command.shortcuts().first() {
            Some(keys) => say_with(Text::ToolbarTip, &[("name", &name), ("shortcut", keys)]),
            None => name,
        }
    }

    fn show_status(&self) {
        if let Some((message, is_warning)) = &self.message {
            ffi::show_status(message, *is_warning);
            return;
        }
        let Some(shown) = self.shown.as_ref().filter(|shown| shown.entries.is_some()) else {
            let is_waiting = self.listings.failure(&self.location()).is_none();
            let text = if is_waiting { say(Text::StatusReading) } else { String::new() };
            ffi::show_status(&text, false);
            return;
        };
        let count = shown.files.entry_count();
        let text = if count == 1 { Text::StatusItem } else { Text::StatusItems };
        let mut parts = vec![say_with(text, &[("count", &format::count(count as u64))])];
        let selected = self.selection();
        if !selected.is_empty() {
            let count = format::count(selected.len() as u64);
            parts.push(say_with(Text::StatusSelected, &[("count", &count)]));
            if selected.iter().any(|(_, entry)| !entry.is_folder) {
                let size = selected.iter().map(|(_, entry)| entry.size).sum();
                parts.push(format::size(size));
            }
        }
        ffi::show_status(&parts.join("   "), false);
    }

    /// Shows information in the status bar until the user does something else.
    pub fn mention(&mut self, message: String) {
        self.message = Some((message, false));
        self.show_status();
    }

    /// Does the same for a problem, in a colour that stands out.
    pub fn tell(&mut self, message: String) {
        self.message = Some((message, true));
        self.show_status();
    }

    fn show_address(&self) {
        ffi::show_address(&self.place_name(&self.location()));
    }

    // ----- Names and pictures -----

    /// The full path of a place, or whatever stands in for one.
    fn place_name(&self, location: &Location) -> String {
        location.as_path().map_or_else(|| say(Text::PlaceThisPc), str::to_string)
    }

    /// The short name of a place, without the folders leading to it.
    pub fn short_name(&self, location: &Location) -> String {
        let drive =
            self.drives.iter().find(|drive| Some(drive.path.as_str()) == location.as_path());
        let name = match drive {
            Some(drive) => drive_name(drive),
            None => location.name().map_or_else(|| self.place_name(location), str::to_string),
        };
        linux_path::shown(&name)
    }

    fn tab_title(&self, tab: &Tab) -> String {
        tab.custom_name.clone().unwrap_or_else(|| self.short_name(&tab.pane().location))
    }

    /// The name of the icon for a folder.
    fn icon_of(&self, location: &Location) -> String {
        let Some(path) = location.as_path() else {
            return "computer".to_string();
        };
        let folder = self.user_folders.iter().find(|folder| folder.path == path);
        let drive = self.drives.iter().find(|drive| drive.path == path);
        let icon = match (folder, drive.map(|drive| drive.kind)) {
            (Some(folder), _) => folder.icon,
            (None, Some(DriveKind::System | DriveKind::Disk)) => "drive-harddisk",
            (None, Some(DriveKind::Removable)) => "drive-removable-media",
            (None, Some(DriveKind::Network)) => "folder-remote",
            (None, None) => "folder",
        };
        icon.to_string()
    }

    // ----- Going places -----

    pub fn navigate(&mut self, location: Location) {
        self.change(|session| {
            session.open(location);
        });
    }

    fn open_in_new_tabs(&mut self, folders: Vec<Location>) {
        if !folders.is_empty() {
            self.change(|session| {
                for folder in folders {
                    session.open_in_new_tab(folder);
                }
            });
        }
    }

    /// The selected files and folders, or the one whose menu is open.
    pub fn selection(&self) -> Vec<(Location, Entry)> {
        if let Some(folder) = &self.menu_folder {
            let name = folder.name().unwrap_or_default().to_string();
            return vec![(folder.clone(), Entry { name, is_folder: true, ..Entry::default() })];
        }
        let rows = ffi::list_state().selected;
        rows.into_iter().filter_map(|row| self.item_at(row)).collect()
    }

    /// What a row of the list stands for.
    fn item_at(&self, row: i32) -> Option<(Location, Entry)> {
        let shown = self.shown.as_ref()?;
        let entry = shown.files.entry_at(usize::try_from(row).ok()?)?;
        let location = match &shown.location {
            // Drives are shown with names that differ from their paths.
            Location::ThisPc => {
                let drive = self.drives.iter().find(|drive| drive_name(drive) == entry.name)?;
                Location::path(&drive.path)
            }
            folder => folder.child(&entry.name),
        };
        Some((location, entry.clone()))
    }

    /// Opens folders and files: folders in Aptus, files in their own program.
    fn open_items(&mut self, items: Vec<(Location, Entry)>) {
        let (folders, files): (Vec<_>, Vec<_>) =
            items.into_iter().partition(|(_, entry)| entry.is_folder);
        for (file, _) in files {
            self.open_document(&file);
        }
        match folders.as_slice() {
            [] => {}
            [(folder, _)] => self.navigate(folder.clone()),
            _ => self.open_in_new_tabs(folders.into_iter().map(|(folder, _)| folder).collect()),
        }
    }

    /// Opens a file, or shows a folder in the usual file manager.
    fn open_document(&mut self, location: &Location) {
        self.launch(launch::usual(location.as_path().unwrap_or("/")));
    }

    // ----- What the user does with each part of the window -----

    fn tab_event(&mut self, action: TabAction, index: usize) {
        match action {
            TabAction::Activate => self.change(|session| session.activate(index)),
            TabAction::Close => self.close_tab(index),
            TabAction::New => self.run(Command::NewTab),
            TabAction::MoveTo(to) => {
                // What is shown stays the same, but its tab has a new number.
                self.remember();
                self.session.move_tab(index, to);
                if let Some(shown) = &mut self.shown {
                    shown.tab = self.session.active_index();
                }
                self.show_tabs();
                self.save_soon();
            }
            TabAction::Menu => {
                self.change(|session| session.activate(index));
                self.show_menu(menu::tab_menu());
            }
        }
    }

    fn close_tab(&mut self, index: usize) {
        self.remember();
        // The numbers of the tabs are about to change.
        self.shown = None;
        self.change(|session| {
            session.close(index);
        });
        self.forget_unused_folders();
    }

    fn tree_event(&mut self, action: TreeAction, place: Location) {
        let set_open = |app: &mut App, is_open: bool| {
            let expanded = &mut app.session.tab_mut().pane_mut().expanded;
            if is_open {
                expanded.insert(place.clone());
            } else {
                expanded.remove(&place);
            }
            // It may have changed since it was last open.
            if is_open && (place != Location::ThisPc) {
                app.read(&place);
            }
            app.show_known();
            app.save_soon();
        };
        match action {
            TreeAction::Go => self.navigate(place),
            TreeAction::NewTab => self.open_in_new_tabs(vec![place]),
            TreeAction::Open => set_open(self, true),
            TreeAction::Close => set_open(self, false),
            TreeAction::Toggle => {
                let is_open = self.session.tab().pane().expanded.contains(&place);
                set_open(self, !is_open);
            }
            TreeAction::Menu => {
                self.forget_menu();
                self.menu_folder = Some(place);
                self.show_context_menu();
            }
        }
    }

    fn list_event(&mut self, action: ListAction, row: i32) {
        match action {
            ListAction::Open => {
                let item = self.item_at(row).into_iter().collect();
                self.open_items(item);
            }
            ListAction::NewTab => {
                let item = self.item_at(row).filter(|(_, entry)| entry.is_folder);
                self.open_in_new_tabs(item.into_iter().map(|(folder, _)| folder).collect());
            }
            ListAction::Menu | ListAction::BackgroundMenu => {
                self.forget_menu();
                self.menu_item = match self.selection().as_slice() {
                    [(folder, entry)] if entry.is_folder => Some(folder.clone()),
                    _ => None,
                };
                self.show_context_menu();
            }
            ListAction::Selected => {
                self.message = None;
                self.show_status();
            }
            ListAction::Nearest => self.io.start(Job::FindNearest(self.location())),
            ListAction::Retry => {
                self.io.check_mounts();
                self.read(&self.location());
            }
        }
    }

    // ----- Menus -----

    fn open_bar_menu(&mut self, index: usize) -> Vec<ffi::MenuLook> {
        self.forget_menu();
        let named = |place: &Location| (self.short_name(place), self.place_name(place));
        let places: Vec<(String, String)> = self.bookmarks.favourites.iter().map(named).collect();
        let names = bookmarks::menu_names(&places).into_iter();
        let favourites: Vec<(String, Location)> =
            names.zip(self.bookmarks.favourites.iter().cloned()).collect();
        let bar = menu::menu_bar(
            &|program| self.programs.is_available(program),
            &favourites,
            System::Linux,
        );
        let Some((_, items)) = bar.into_iter().nth(index) else {
            return Vec::new();
        };
        let (looks, actions) = self.describe_menu(&items);
        self.bar_actions = actions;
        looks
    }

    fn show_menu(&mut self, items: Vec<MenuItem>) {
        let (looks, actions) = self.describe_menu(&items);
        self.menu_actions = actions;
        ffi::show_menu(&looks);
    }

    /// From now on, commands apply to what is selected in the list.
    fn forget_menu(&mut self) {
        self.menu_folder = None;
        self.menu_item = None;
    }

    fn show_context_menu(&mut self) {
        let items = self.context_menu();
        self.show_menu(items);
    }

    /// The menu for whatever was clicked.
    fn context_menu(&mut self) -> Vec<MenuItem> {
        let (menu, usual_icon) = self.menu_and_icon();
        self.programs.usual_icon = usual_icon;
        menu
    }

    /// The same, for the self-test.
    pub fn menu_for_selection(&self) -> Vec<MenuItem> {
        self.menu_and_icon().0
    }

    /// The menu, and the icon of the program that the "Open" item uses.
    fn menu_and_icon(&self) -> (Vec<MenuItem>, String) {
        let items: Vec<(Location, bool)> = self
            .selection()
            .into_iter()
            .map(|(location, entry)| (location, entry.is_folder))
            .collect();
        let is_files = items.iter().all(|(_, is_folder)| !is_folder);
        let paths = if is_files { self.selected_paths() } else { Vec::new() };
        let openers = self.programs.openers(&paths);
        let usual = openers.handlers.first().filter(|_| openers.usual.is_some());
        let usual_icon = usual.map(|usual| self.programs.icon_of(&usual.id));
        let menu = TRANSLATIONS.with(|translations| {
            let context = menu::Context {
                translations,
                settings: &self.programs.settings,
                items: &items,
                handlers: &openers.handlers,
                usual_handler: openers.usual.as_deref(),
                nodus_is_usual: openers.nodus_is_usual,
                // Here a web application is found like any other program.
                nodus_handler: None,
                left: self.programs.left.as_ref(),
                is_available: &|program| self.programs.is_available(program),
                is_on_phone: false,
                system: System::Linux,
            };
            context.menu()
        });
        (menu, usual_icon.unwrap_or_default())
    }

    /// Writes out a menu for the window, with what each item does.
    fn describe_menu(&self, items: &[MenuItem]) -> (Vec<ffi::MenuLook>, Vec<Action>) {
        let (mut looks, mut actions) = (Vec::new(), Vec::new());
        self.describe_items(items, &mut looks, &mut actions);
        (looks, actions)
    }

    fn describe_items(
        &self,
        items: &[MenuItem],
        looks: &mut Vec<ffi::MenuLook>,
        actions: &mut Vec<Action>,
    ) {
        let part = |kind: ffi::MenuPart, text: String| ffi::MenuLook {
            kind,
            text,
            shortcut: String::new(),
            icon: String::new(),
            is_program: false,
            number: -1,
            is_enabled: true,
            has_tick: false,
            is_ticked: false,
        };
        for item in items {
            let (text, action) = match item {
                MenuItem::Separator => {
                    looks.push(part(ffi::MenuPart::Line, String::new()));
                    continue;
                }
                MenuItem::Submenu(text, items) => {
                    looks.push(part(ffi::MenuPart::Start, say(*text)));
                    self.describe_items(items, looks, actions);
                    looks.push(part(ffi::MenuPart::End, String::new()));
                    continue;
                }
                MenuItem::Command(command) => {
                    (self.command_text(*command), Action::Command(*command))
                }
                MenuItem::Named(text, action) => (text.clone(), action.clone()),
            };
            let mut look = part(ffi::MenuPart::Item, text);
            look.number = actions.len() as i32;
            match &action {
                Action::Command(command) => {
                    let (is_enabled, tick) = self.state_of(*command);
                    look.is_enabled = is_enabled;
                    look.has_tick = tick.is_some();
                    look.is_ticked = tick.unwrap_or_default();
                    look.shortcut = command.shortcuts().first().unwrap_or(&"").to_string();
                    look.icon = match command {
                        // The bar has the same item for anything selected.
                        Command::Open => self.programs.usual_icon.clone(),
                        _ => self.programs.icon_for(*command),
                    };
                    look.is_program = true;
                }
                Action::Go(place) => look.icon = self.icon_of(place),
                Action::OpenWith(id) => {
                    look.icon = self.programs.icon_of(id);
                    look.is_program = true;
                }
                _ => {}
            }
            actions.push(action);
            looks.push(look);
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Command(command) => self.run(command),
            Action::Go(place) => self.navigate(place),
            Action::OpenWith(id) => self.open_selection_with(&id),
            Action::Custom(id) => self.run_custom(&id),
            // Linux has programs of its own for archives.
            Action::Archive(_) => {}
        }
    }

    // ----- Commands -----

    /// The folder whose menu is open, or the one being viewed.
    pub fn chosen_folder(&self) -> Location {
        let chosen = self.menu_folder.as_ref().or(self.menu_item.as_ref());
        chosen.cloned().unwrap_or_else(|| self.location())
    }

    /// On a folder in the tree, paste into that folder.  Otherwise paste into
    /// the current one, whatever is selected.
    fn paste_folder(&self) -> Location {
        self.menu_folder.clone().unwrap_or_else(|| self.location())
    }

    pub fn command_text(&self, command: Command) -> String {
        let folder = self.chosen_folder();
        let undo = self.undo_text().filter(|_| command == Command::Undo);
        let text = match command {
            _ if undo.is_some() => return undo.map(say).unwrap_or_default(),
            Command::LockTab if self.session.tab().locked => Text::UnlockTab,
            Command::ToggleFavourite if self.bookmarks.favourites.contains(&folder) => {
                Text::RemoveFavourite
            }
            Command::TogglePin if self.bookmarks.pinned.contains(&folder) => Text::UnpinFolder,
            _ => {
                return TRANSLATIONS.with(|translations| translations.command(command).to_string());
            }
        };
        say(text)
    }

    /// Whether a command can be used at the moment, and whether it is ticked
    /// if it can be.
    pub fn state_of(&self, command: Command) -> (bool, Option<bool>) {
        let tab = self.session.tab();
        let pane = tab.pane();
        let is_enabled = match command {
            Command::Back => !pane.back.is_empty(),
            Command::Forward => !pane.forward.is_empty(),
            Command::Up => pane.location.parent().is_some(),
            Command::CloseTab => (!tab.locked) && (self.session.tabs().len() > 1),
            Command::UndoCloseTab => self.session.can_undo_close(),
            Command::Undo => self.undo_text().is_some(),
            Command::NewFolder | Command::NewTextFile => pane.location != Location::ThisPc,
            Command::Paste => {
                (self.paste_folder() != Location::ThisPc) && ffi::clipboard_has_files()
            }
            Command::Cut | Command::Copy | Command::Delete | Command::DeletePermanently => {
                !self.selection().is_empty()
            }
            Command::Rename => self.selection().len() == 1,
            _ => true,
        };
        let tick = match command {
            Command::ShowTree => Some(tab.tree_visible),
            Command::KeepPinsVisible => Some(tab.pins_stay_visible),
            Command::ShowHidden => Some(self.layout.show_hidden),
            Command::DarkMode => Some(self.layout.dark),
            Command::CondensedText => Some(self.layout.condensed),
            Command::SortByName => Some(pane.sort.key == SortKey::Name),
            Command::SortByModified => Some(pane.sort.key == SortKey::Modified),
            Command::SortByType => Some(pane.sort.key == SortKey::Type),
            Command::SortBySize => Some(pane.sort.key == SortKey::Size),
            Command::SortDescending => Some(pane.sort.descending),
            _ => None,
        };
        (is_enabled, tick)
    }

    pub fn run(&mut self, command: Command) {
        if !self.state_of(command).0 {
            return;
        }
        let sort_by = |app: &mut App, key: SortKey| {
            app.change(|session| session.tab_mut().pane_mut().sort.key = key);
        };
        match command {
            Command::NewTab => {
                let folder = self.location();
                self.change(|session| session.open_in_new_tab(folder));
            }
            Command::CloseTab => self.close_tab(self.session.active_index()),
            Command::UndoCloseTab => {
                self.remember();
                self.shown = None;
                self.change(|session| {
                    session.undo_close();
                });
            }
            Command::RenameTab => {
                let index = self.session.active_index();
                self.edited_tab = Some(index);
                ffi::edit_tab(index as i32, &self.tab_title(self.session.tab()));
            }
            Command::LockTab => self.change(|session| {
                let tab = session.tab_mut();
                tab.locked = !tab.locked;
            }),
            Command::NextTab => self.change(|session| session.activate_neighbour(true)),
            Command::PreviousTab => self.change(|session| session.activate_neighbour(false)),
            Command::OpenInExplorer => {
                let folder = self.selection().into_iter().find(|(_, entry)| entry.is_folder);
                let folder = folder.map_or_else(|| self.chosen_folder(), |(folder, _)| folder);
                self.open_document(&folder);
            }
            Command::Exit => ffi::quit(),
            Command::Back => self.change(|session| {
                session.step(Step::Back);
            }),
            Command::Forward => self.change(|session| {
                session.step(Step::Forward);
            }),
            Command::Up => self.change(|session| {
                session.up();
            }),
            Command::Refresh => {
                self.message = None;
                self.io.check_mounts();
                self.read(&Location::ThisPc);
                for folder in self.visible_folders() {
                    self.read(&folder);
                }
                self.show_status();
            }
            Command::EditAddress => ffi::edit_address(),
            Command::SelectAll => {
                let rows = self.shown.as_ref().map_or(0, |shown| shown.files.row_count());
                ffi::select_rows(&(0..(rows as i32)).collect::<Vec<i32>>());
            }
            Command::SelectNone => ffi::select_rows(&[]),
            Command::ShowTree => self.change(|session| {
                let tab = session.tab_mut();
                tab.tree_visible = !tab.tree_visible;
            }),
            Command::KeepPinsVisible => self.change(|session| {
                let tab = session.tab_mut();
                tab.pins_stay_visible = !tab.pins_stay_visible;
            }),
            Command::ShowHidden => {
                self.layout.show_hidden = !self.layout.show_hidden;
                self.show_known();
                self.save_soon();
            }
            Command::DarkMode | Command::CondensedText => {
                let layout = &mut self.layout;
                if command == Command::DarkMode {
                    layout.dark = !layout.dark;
                } else {
                    layout.condensed = !layout.condensed;
                }
                ffi::apply_theme(layout.dark, layout.condensed);
                // It has a colour of its own.
                self.show_status();
                self.save_soon();
            }
            Command::SortByName => sort_by(self, SortKey::Name),
            Command::SortByModified => sort_by(self, SortKey::Modified),
            Command::SortByType => sort_by(self, SortKey::Type),
            Command::SortBySize => sort_by(self, SortKey::Size),
            Command::SortDescending => self.change(|session| {
                let sort = &mut session.tab_mut().pane_mut().sort;
                sort.descending = !sort.descending;
            }),
            Command::Open => {
                let items = self.selection();
                self.open_items(items);
            }
            Command::OpenInNewTab => {
                let items = self.selection().into_iter();
                let folders = items.filter(|(_, entry)| entry.is_folder);
                self.open_in_new_tabs(folders.map(|(folder, _)| folder).collect());
            }
            Command::ToggleFavourite | Command::TogglePin => {
                let folder = self.chosen_folder();
                let list = if command == Command::TogglePin {
                    &mut self.bookmarks.pinned
                } else {
                    &mut self.bookmarks.favourites
                };
                bookmarks::toggle(list, folder);
                self.show_known();
                self.save_soon();
            }
            Command::NewFolder => self.create_item(true),
            Command::NewTextFile => self.create_item(false),
            Command::CreateShortcut => self.create_links(),
            Command::Undo => self.undo(),
            Command::Cut => self.copy_selection(true),
            Command::Copy => self.copy_selection(false),
            Command::Paste => self.paste_into(&self.paste_folder()),
            Command::CopyAsPath => self.copy_as_path(),
            Command::Delete => self.delete_selection(false),
            Command::DeletePermanently => self.delete_selection(true),
            Command::Rename => self.start_renaming(),
            Command::Properties => self.show_properties(),
            Command::ChooseProgram => self.choose_program(),
            Command::EditSettings => self.edit_settings(),
            Command::CheckPrograms => self.report_programs(),
            Command::ShowShortcuts => {
                ffi::show_report(0, &self.command_text(command), &self.shortcuts_report());
            }
            Command::About => {
                let text = say_with(Text::AboutText, &[("version", env!("APTUS_VERSION"))]);
                ffi::show_report(0, &self.command_text(command), &text.replace('|', "\n\n"));
            }
            command if command.program().is_some() => self.run_program(command),
            _ => {}
        }
    }

    /// Every command that has a shortcut, one to a line.
    fn shortcuts_report(&self) -> String {
        let commands = Command::ALL.iter().filter(|command| {
            command.exists_on(System::Linux) && (!command.shortcuts().is_empty())
        });
        let line = |command: &Command| {
            let name = TRANSLATIONS.with(|translations| translations.command(*command));
            format!("{}\t{name}", command.shortcuts().join(", "))
        };
        commands.map(line).collect::<Vec<String>>().join("\n")
    }

    // ----- The address box -----

    fn address_entered(&mut self, typed: String) {
        ffi::focus_list();
        if typed.trim().eq_ignore_ascii_case(&say(Text::PlaceThisPc)) {
            self.navigate(Location::ThisPc);
            return;
        }
        if typed.trim().is_empty() {
            self.show_address();
            return;
        }
        let folder = self.location();
        let place = address::resolve(&typed, &folder).filter(|_| linux_path::is_absolute(&typed));
        self.pending_address = Some(PendingAddress {
            typed: typed.clone(),
            place: place.clone(),
            until: Instant::now() + PATIENCE,
        });
        self.io.start(Job::Look { typed, folder, place });
    }

    /// Looking has taken too long.  A path can be shown as unavailable, but
    /// other text needs an answer first.
    fn stop_waiting_for_address(&mut self) {
        let Some(mut pending) = self.pending_address.take() else {
            return;
        };
        match pending.place {
            Some(place) => self.navigate(place),
            None => {
                /// Long enough never to matter.
                const AGE: Duration = Duration::from_secs(24 * 60 * 60);
                pending.until += AGE;
                self.pending_address = Some(pending);
            }
        }
    }

    fn address_was_looked_up(&mut self, typed: &str, found: Found) {
        // The user may have typed something else since, or given up waiting.
        if self.pending_address.as_ref().is_none_or(|pending| pending.typed != typed) {
            return;
        }
        self.pending_address = None;
        match found {
            Found::Folder(place) | Found::Missing(place) => {
                self.navigate(place);
                // It may have been the same folder, typed in another way.
                self.show_address();
            }
            Found::Document(place) => {
                self.show_address();
                self.open_document(&place);
            }
            Found::Command(command) => {
                self.show_address();
                self.run_typed(&command);
            }
        }
    }

    /// Completes the path being typed, like the Tab key in a shell.
    fn complete_address(&mut self, typed: String) {
        if core_address::forced_command(&typed).is_some() {
            return;
        }
        let (folder, _) = core_address::split_path(&typed, System::Linux);
        let viewed = self.location();
        let folder =
            if folder.is_empty() { Some(viewed) } else { address::resolve(folder, &viewed) };
        if let Some(folder) = folder.filter(|folder| *folder != Location::ThisPc) {
            self.io.start(Job::Complete { typed, folder });
        }
    }

    fn address_was_completed(&mut self, typed: &str, entries: &[Entry]) {
        // Ignore the answer if the text has changed or been left.
        if (!ffi::address_has_focus()) || (ffi::address_text() != typed) {
            return;
        }
        match core_address::complete(typed, entries, System::Linux) {
            None => self.mention(say(Text::StatusNoMatches)),
            Some(Completion { text, choices }) => {
                ffi::show_address(&text);
                if !choices.is_empty() {
                    self.mention(linux_path::shown(&choices.join("   ")));
                } else if self.message.take().is_some() {
                    self.show_status();
                }
            }
        }
    }
}

fn drive_name(drive: &Drive) -> String {
    drive.name.clone().unwrap_or_else(|| say(Text::DriveSystem))
}
