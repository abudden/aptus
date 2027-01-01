//! Starting other programs, and finding out what is installed.

use aptus_core::archive::{self, ArchiveAction, Items};
use aptus_core::command::Command;
use aptus_core::i18n::Text;
use aptus_core::location::Location;
use aptus_core::menu::{Action, Context, Handler, MenuItem};
use aptus_core::nodus_draw;
use aptus_core::programs::{self, Lookup, Program, Search};
use aptus_core::settings::{self, Problem, Settings};
use aptus_core::system::System;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::core::{w, PWSTR};
use windows::Win32::Foundation::{NO_ERROR, POINT};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, REG_ROUTINE_FLAGS, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6432KEY,
    RRF_SUBKEY_WOW6464KEY,
};
use windows::Win32::System::Threading::CREATE_NEW_CONSOLE;
use windows::Win32::UI::Shell::{
    AssocQueryStringW, IAssocHandler, SHAssocEnumHandlers, ShellExecuteW,
    Shell_GetCachedImageIndexW, ASSOCF_NONE, ASSOCSTR, ASSOCSTR_EXECUTABLE,
    ASSOCSTR_FRIENDLYAPPNAME, ASSOC_FILTER_RECOMMENDED,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::app::{App, WM_FINISHED};
use crate::io::Job;
use crate::operations::Finished;
use crate::shell;
use crate::win::{pointer, wide, Mailbox};

/// What is known about the programs on this computer.
#[derive(Default)]
pub struct External {
    pub settings: RefCell<Settings>,
    pub problems: RefCell<Vec<Problem>>,
    pub settings_file: PathBuf,
    /// When the settings were last changed, or `None` if they have not been
    /// read yet.  The time is itself `None` if there is no file.
    settings_time: Cell<Option<Option<SystemTime>>>,
    pub found: RefCell<Vec<Search>>,
    /// The programs for each extension, or `None` while being looked up.
    handlers: RefCell<HashMap<String, Option<Handlers>>>,
    /// The file remembered for comparing.
    pub left: RefCell<Option<Location>>,
    /// Whether to show the report when the search finishes.
    pub wants_report: Cell<bool>,
    /// The commands started, for the self-test to check instead of running.
    pub recorded: RefCell<Option<Vec<Launch>>>,
}

/// How many programs the "Open with" menu lists.
const MOST_HANDLERS: usize = 12;

/// The programs that can open one type of file.
#[derive(Clone, Debug, Default)]
pub struct Handlers {
    pub usual: Option<String>,
    /// The path of the usual program, if it has one.
    usual_path: Option<String>,
    pub all: Vec<Handler>,
    /// The icons of `all`, by identifier, and that of the usual one.
    icons: HashMap<String, i32>,
    usual_icon: Option<i32>,
}

/// A program to start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub program: String,
    pub arguments: Vec<String>,
    /// Added after the arguments exactly as it is, without quotation marks.
    pub raw: String,
    /// The folder to start in.
    pub folder: String,
    pub variables: Vec<(&'static str, &'static str)>,
}

/// This computer, as seen by the search for programs.
pub struct Computer;

impl Lookup for Computer {
    fn variable(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }

    fn registry(&self, key: &str, value: &str) -> Option<String> {
        text_in_registry(key, value)
    }

    fn exists(&self, path: &str) -> bool {
        // Windows Terminal is found through a special kind of link that can be
        // run but not followed, so do not try to follow it.
        std::fs::symlink_metadata(path).is_ok_and(|details| !details.is_dir())
    }

    fn send_to(&self, part: &str) -> Option<String> {
        let folder = Path::new(&self.variable("APPDATA")?).join(r"Microsoft\Windows\SendTo");
        let entries = std::fs::read_dir(folder).ok()?.flatten();
        let is_wanted = |name: &str| name.to_lowercase().contains(part);
        let mut paths = entries.map(|entry| entry.path());
        let found = paths
            .find(|path| path.file_name().is_some_and(|name| is_wanted(&name.to_string_lossy())))?;
        Some(found.to_string_lossy().into_owned())
    }

    fn verbs(&self) -> Vec<String> {
        commands_of("*")
    }

    fn folder_verbs(&self) -> Vec<String> {
        let classes = [r"Directory\Background", "Directory", "Folder"];
        classes.into_iter().flat_map(commands_of).collect()
    }

    fn shortcuts(&self, part: &str) -> Vec<String> {
        crate::shortcut::targets(part)
    }

    fn folders(&self, path: &str) -> Vec<String> {
        let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
        let folders = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
        folders.map(|entry| entry.path().to_string_lossy().into_owned()).collect()
    }

    fn opener(&self, extension: &str) -> Option<String> {
        association(extension, ASSOCSTR_EXECUTABLE)
    }
}

/// The commands on the right-click menu of a type of file or folder.
fn commands_of(class: &str) -> Vec<String> {
    let command = |name: String| text_in_classes(&format!(r"{class}\shell\{name}\command"), "");
    subkeys(&format!(r"{class}\shell")).into_iter().filter_map(command).collect()
}

/// Asks Windows something about the program that opens a type of file, given
/// with its dot.
fn association(extension: &str, question: ASSOCSTR) -> Option<String> {
    let name = wide(extension);
    let mut buffer = [0u16; 512];
    let mut length = buffer.len() as u32;
    let target = Some(PWSTR(buffer.as_mut_ptr()));
    // SAFETY: the text and buffer are live, and the length is the buffer's.
    unsafe {
        AssocQueryStringW(ASSOCF_NONE, question, pointer(&name), w!("open"), target, &mut length)
    }
    .ok()
    .ok()?;
    let end = buffer.iter().position(|unit| *unit == 0).unwrap_or(0);
    Some(String::from_utf16_lossy(&buffer[..end])).filter(|text| !text.is_empty())
}

/// Reads a text from the registry, for this user or else for all users.
pub fn text_in_registry(key: &str, value: &str) -> Option<String> {
    // 32-bit programs have a separate part of the registry.
    let views = [RRF_SUBKEY_WOW6464KEY, RRF_SUBKEY_WOW6432KEY];
    let roots = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter();
    let mut places = roots.flat_map(|root| views.map(|view| (root, view)));
    places.find_map(|(root, view)| read_text(root, key, value, view))
}

/// Reads a text from the part of the registry about types of files.
pub fn text_in_classes(key: &str, value: &str) -> Option<String> {
    text_in_registry(&format!(r"{CLASSES}\{key}"), value)
}

/// Reads a text, unless it is empty.
fn read_text(root: HKEY, key: &str, value: &str, view: REG_ROUTINE_FLAGS) -> Option<String> {
    let (key, value) = (wide(key), wide(value));
    let mut buffer = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    // Windows expands any variables in the text, which makes it an ordinary
    // one.  Asking for the kind with variables as well (`RRF_RT_REG_EXPAND_SZ`)
    // would be refused, for every value.
    let flags = RRF_RT_REG_SZ | view;
    // SAFETY: the buffer is live and `size` is its length in bytes.
    let result = unsafe {
        RegGetValueW(
            root,
            pointer(&key),
            pointer(&value),
            flags,
            None,
            Some(buffer.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    if result != NO_ERROR {
        return None;
    }
    let length = buffer.iter().position(|unit| *unit == 0).unwrap_or(0);
    (length > 0).then(|| String::from_utf16_lossy(&buffer[..length]))
}

/// Where types of files are registered, for this user and for all users.
const CLASSES: &str = r"Software\Classes";

/// The names directly inside a key of the part of the registry about types of
/// files, for this user and for all users together.
///
/// Windows offers a combined view of the two, but what it combines depends on
/// how it is used, so this looks in both places.
pub fn subkeys(key: &str) -> Vec<String> {
    let key = format!(r"{CLASSES}\{key}");
    let mut names = Vec::new();
    let mut known = HashSet::new();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let found = subkeys_in(root, key.trim_end_matches('\\'));
        // Upper and lower case are the same here.
        names.extend(found.into_iter().filter(|name| known.insert(name.to_lowercase())));
    }
    names
}

fn subkeys_in(root: HKEY, key: &str) -> Vec<String> {
    let key = wide(key);
    let mut names = Vec::new();
    // SAFETY: the key is closed once, and the buffers are live.
    unsafe {
        let mut opened = HKEY::default();
        if RegOpenKeyExW(root, pointer(&key), None, KEY_READ, &mut opened) != NO_ERROR {
            return names;
        }
        for position in 0.. {
            let mut name = [0u16; 256];
            let mut length = name.len() as u32;
            let target = Some(PWSTR(name.as_mut_ptr()));
            if RegEnumKeyExW(opened, position, target, &mut length, None, None, None, None)
                != NO_ERROR
            {
                break;
            }
            names.push(String::from_utf16_lossy(&name[..length as usize]));
        }
        let _ = RegCloseKey(opened);
    }
    names
}

/// The settings, and the programs found by using them.
pub struct SettingsNews {
    settings: Settings,
    problems: Vec<Problem>,
    found: Vec<Search>,
    /// When the file was last changed, or `None` if there is no file.
    time: Option<SystemTime>,
}

/// Reads the settings and looks for every program, unless the file is as it
/// was at the `known` time.  Any of this may involve slow drives, so it must
/// run on a background thread.
pub fn read_settings(path: &Path, known: Option<Option<SystemTime>>) -> Option<SettingsNews> {
    let time = std::fs::metadata(path).and_then(|file| file.modified()).ok();
    if known == Some(time) {
        return None;
    }
    // A missing file is the same as an empty one.
    let text = std::fs::read_to_string(path).unwrap_or_default();
    // Some editors start the file with an invisible mark.
    let (settings, problems) = Settings::from_text(text.trim_start_matches('\u{feff}'));
    let find = |program: &Program| {
        let chosen = settings.programs.get(program.id()).map(String::as_str);
        programs::find(*program, chosen, &Computer)
    };
    let found = Program::ALL.iter().map(find).collect();
    Some(SettingsNews { settings, problems, found, time })
}

/// Copies text allocated by Windows, and frees it.
unsafe fn take_text(text: PWSTR) -> Option<String> {
    let copy = text.to_string().ok();
    CoTaskMemFree(Some(text.0 as *const _));
    copy.filter(|text| !text.is_empty())
}

/// Lists the programs that can open a type of file, given with its dot.
pub fn handlers_for(extension: &str) -> Handlers {
    let query = |question| association(extension, question);
    // SAFETY: COM is ready on this thread.
    unsafe {
        // With no program chosen, Windows gives the one that asks for one.
        // Programs open by themselves, not with another.
        let is_program =
            [".exe", ".com", ".bat", ".cmd", ".msi", ".lnk", ".scr"].contains(&extension);
        let is_real = (!is_program)
            && query(ASSOCSTR_EXECUTABLE)
                .is_none_or(|path| !path.to_lowercase().ends_with(r"\openwith.exe"));
        let usual = query(ASSOCSTR_FRIENDLYAPPNAME).filter(|_| is_real);
        let (mut all, mut icons) = (Vec::new(), HashMap::new());
        for handler in each_handler(extension) {
            let Some(described) = describe(&handler) else {
                continue;
            };
            if let Some(icon) = icon_of_handler(&handler, &described.id) {
                icons.insert(described.id.clone(), icon);
            }
            all.push(described);
        }
        // Programs from the Windows Store have names but no useful path, so
        // look for the same name first.
        let same = all.iter().find(|handler| Some(&handler.name) == usual.as_ref());
        let usual_icon = same.and_then(|handler| icons.get(&handler.id).copied()).or_else(|| {
            let path = query(ASSOCSTR_EXECUTABLE).filter(|_| usual.is_some())?;
            shell::own_icon(&path)
        });
        let usual_path = query(ASSOCSTR_EXECUTABLE).filter(|_| is_real);
        Handlers { usual, usual_path, all, icons, usual_icon }
    }
}

unsafe fn describe(handler: &IAssocHandler) -> Option<Handler> {
    let id = handler.GetName().ok().and_then(|text| take_text(text))?;
    let name = handler.GetUIName().ok().and_then(|text| take_text(text))?;
    Some(Handler { name, id })
}

/// The icon that a program asks for, or otherwise that of its file.
unsafe fn icon_of_handler(handler: &IAssocHandler, id: &str) -> Option<i32> {
    let (mut place, mut index) = (PWSTR::null(), 0);
    let result = handler.GetIconLocation(&mut place, &mut index);
    let place = if place.is_null() { None } else { take_text(place) };
    // Programs from the Windows Store give a reference to a picture, which
    // Windows' list of icons cannot use.
    let place = place.filter(|place| result.is_ok() && (!place.starts_with('@')));
    if let Some(place) = place {
        let place = wide(&place);
        let icon = Shell_GetCachedImageIndexW(pointer(&place), index, 0);
        if icon >= 0 {
            return Some(icon);
        }
    }
    if id.contains('\\') {
        shell::own_icon(id)
    } else {
        shell::store_icon(id)
    }
}

/// Windows' own list of the programs recommended for a type of file.
pub unsafe fn each_handler(extension: &str) -> Vec<IAssocHandler> {
    // Nodus Draw has to be found even if many others can open pictures.
    const MOST: usize = 50;
    let name = wide(extension);
    let Ok(list) = SHAssocEnumHandlers(pointer(&name), ASSOC_FILTER_RECOMMENDED) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    while result.len() < MOST {
        let mut next = [None];
        let mut count = 0;
        if list.Next(&mut next, Some(&mut count)).is_err() || (count == 0) {
            break;
        }
        result.extend(next.into_iter().flatten());
    }
    result
}

/// The extension of a name with its dot, as Windows' functions expect.
fn dotted_extension(name: &str) -> Option<String> {
    let (_, extension) = name.rsplit_once('.')?;
    (!extension.is_empty()).then(|| format!(".{}", extension.to_lowercase()))
}

fn start(launch: &Launch) -> std::io::Result<()> {
    let is_link = launch.program.to_lowercase().ends_with(".lnk");
    if is_link {
        // Only the shell can follow a shortcut.
        let quoted: Vec<String> =
            launch.arguments.iter().map(|argument| format!("\"{argument}\"")).collect();
        let (program, arguments) = (wide(&launch.program), wide(&quoted.join(" ")));
        // SAFETY: the texts are live and end with zeros.
        let result = unsafe {
            let (program, arguments) = (pointer(&program), pointer(&arguments));
            ShellExecuteW(None, w!("open"), program, arguments, None, SW_SHOWNORMAL).0 as isize
        };
        // Values of 32 or below are errors.
        return if result > 32 { Ok(()) } else { Err(std::io::Error::last_os_error()) };
    }
    std::process::Command::new(&launch.program)
        .args(&launch.arguments)
        .raw_arg(&launch.raw)
        .current_dir(&launch.folder)
        .envs(launch.variables.iter().copied())
        // Without this, programs without a window of their own would be hidden,
        // as Aptus has no console to share with them.
        .creation_flags(CREATE_NEW_CONSOLE.0)
        .spawn()
        .map(drop)
}

impl External {
    pub fn new(settings_file: PathBuf) -> External {
        External { settings_file, ..External::default() }
    }

    pub fn path_of(&self, program: Program) -> Option<String> {
        let found = self.found.borrow();
        found.iter().find(|search| search.program == program)?.path.clone()
    }

    pub fn is_available(&self, program: Program) -> bool {
        self.path_of(program).is_some()
    }
}

impl App {
    // ----- Settings -----

    /// Reads the settings again if the file has changed, in the background.
    pub fn check_settings(&self) {
        let path = self.external.settings_file.clone();
        self.io().start(Job::ReadSettings { path, known: self.external.settings_time.get() });
    }

    pub fn settings_were_read(&self, news: SettingsNews) {
        self.external.settings_time.set(Some(news.time));
        if !news.problems.is_empty() {
            self.tell(self.translations.get(Text::StatusSettings).to_string());
        }
        self.external.settings.replace(news.settings);
        self.external.problems.replace(news.problems);
        self.external.found.replace(news.found);
        self.start_overlays();
        self.learn_program_icons();
        if self.external.wants_report.take() {
            let title = self.translations.command(Command::CheckPrograms);
            crate::report::show(self, title, &self.programs_report());
        }
    }

    /// Opens the settings in an editor, creating the file if necessary.
    pub fn edit_settings(&self) {
        let file = self.external.settings_file.clone();
        let vim = self.external.path_of(Program::Vim);
        let launch = Launch {
            program: vim.unwrap_or_else(|| "notepad.exe".to_string()),
            arguments: vec![file.to_string_lossy().into_owned()],
            folder: file.parent().unwrap_or(Path::new("")).to_string_lossy().into_owned(),
            ..Launch::default()
        };
        self.launch_after(launch, move || {
            // Older versions of Notepad need Windows' line endings.
            let text = Settings::example(System::Windows).replace('\n', "\r\n");
            match std::fs::File::create_new(&file) {
                Ok(mut created) => created.write_all(text.as_bytes()),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
                Err(error) => Err(error),
            }
        });
    }

    /// Looks for the programs again, and then lists the results.
    pub fn check_programs(&self) {
        self.external.settings_time.set(None);
        self.external.wants_report.set(true);
        self.check_settings();
    }

    pub fn programs_report(&self) -> String {
        let translations = &self.translations;
        let mut lines: Vec<String> = Vec::new();
        for problem in self.external.problems.borrow().iter() {
            match problem {
                Problem::Unreadable(reason) => {
                    lines.push(translations.get(Text::SettingsUnreadable).to_string());
                    lines.extend(reason.lines().map(str::to_string));
                }
                Problem::UnknownProgram(name) => {
                    lines
                        .push(translations.format(Text::SettingsUnknownProgram, &[("name", name)]));
                }
                Problem::ShellWithoutCommand => {
                    lines.push(translations.get(Text::SettingsShell).to_string());
                }
                Problem::UnknownItem(name) => {
                    lines.push(translations.format(Text::SettingsUnknownItem, &[("name", name)]));
                }
            }
            lines.push(String::new());
        }
        let found = self.external.found.borrow();
        for search in found.iter() {
            let name = translations.get(search.program.text());
            match &search.path {
                Some(path) => {
                    lines.push(translations.format(Text::ReportFound, &[("name", name)]));
                    lines.push(format!("    {path}"));
                }
                None => {
                    lines.push(translations.format(Text::ReportNotFound, &[("name", name)]));
                    lines.extend(search.tried.iter().map(|place| format!("    {place}")));
                    let id = search.program.id();
                    lines.push(translations.format(Text::ReportAdvice, &[("id", id)]));
                }
            }
            lines.push(String::new());
        }
        lines.join("\r\n")
    }

    // ----- Menus -----

    /// Finds out which programs open the types of file in a folder, so that
    /// this is already known when a menu is opened.
    pub fn learn_handlers<'a>(&self, names: impl Iterator<Item = &'a str>) {
        const MOST: usize = 50;
        let extensions: HashSet<String> = names.filter_map(dotted_extension).take(MOST).collect();
        for extension in extensions {
            let is_new = !self.external.handlers.borrow().contains_key(&extension);
            if is_new {
                self.external.handlers.borrow_mut().insert(extension.clone(), None);
                self.io().start(Job::FindHandlers(extension));
            }
        }
    }

    pub fn handlers_found(&self, extension: String, handlers: Handlers) {
        self.external.handlers.borrow_mut().insert(extension, Some(handlers));
    }

    /// Windows opens some type of file with another program than before, so its
    /// icon and menus may be different.
    pub fn associations_changed(&self) {
        self.types.forget();
        self.icons.borrow_mut().clear();
        self.learn_program_icons();
        self.external.handlers.borrow_mut().clear();
        let locations: Vec<Location> = (0..2).filter_map(|side| self.location_of(side)).collect();
        for entries in locations.iter().filter_map(|location| self.entries_of(location)) {
            let files = entries.iter().filter(|entry| !entry.is_folder);
            self.learn_handlers(files.map(|entry| entry.name.as_str()));
        }
        self.repaint_lists();
        self.repaint_chrome();
    }

    /// The programs for the selected files, if they are all of one type.
    fn handlers_of(&self, items: &[(Location, bool)]) -> Handlers {
        let extension = |(location, is_folder): &(Location, bool)| {
            location.name().filter(|_| !is_folder).and_then(dotted_extension)
        };
        let first = items.first().and_then(extension);
        if !items.iter().all(|item| extension(item) == first) {
            return Handlers::default();
        }
        let known = self.external.handlers.borrow();
        first.and_then(|extension| known.get(&extension).cloned().flatten()).unwrap_or_default()
    }

    /// The icon of the program that opens the selection.
    pub fn icon_for_opening(&self) -> Option<i32> {
        let items = self.selected_places();
        match items.as_slice() {
            [(_, true)] => Some(self.types.folder().icon),
            _ => self.handlers_of(&items).usual_icon,
        }
    }

    /// The icon of a program in the "Open with" menu.
    pub fn handler_icon(&self, id: &str) -> Option<i32> {
        // The files may be of several types, all opened by the same program.
        let items = self.selected_places();
        let first = items.get(..1)?;
        self.handlers_of(first).icons.get(id).copied()
    }

    /// Whether Nodus Draw is the usual program for all of these files, and what
    /// Windows calls it if it lists it for all of them.
    fn nodus_draw_for(&self, items: &[(Location, bool)]) -> (bool, Option<String>) {
        let application = self.external.path_of(Program::NodusDraw);
        let each: Vec<Handlers> =
            items.iter().map(|item| self.handlers_of(std::slice::from_ref(item))).collect();
        let is_usual = |handlers: &Handlers| {
            let is_same_path = match (&application, &handlers.usual_path) {
                (Some(ours), Some(usual)) => ours.eq_ignore_ascii_case(usual),
                _ => false,
            };
            is_same_path || handlers.usual.as_deref().is_some_and(nodus_draw::is_named)
        };
        let id_in = |handlers: &Handlers| {
            let found = handlers.all.iter().find(|handler| nodus_draw::is_named(&handler.name));
            found.map(|handler| handler.id.clone())
        };
        let id = each.first().and_then(id_in).filter(|id| {
            each.iter().all(|handlers| handlers.all.iter().any(|handler| handler.id == *id))
        });
        ((!each.is_empty()) && each.iter().all(is_usual), id)
    }

    /// Shows the right-click menu for some items, or for the empty space.
    pub fn show_context_menu(&self, position: POINT) {
        self.menu_position.set(position);
        if let Some(action) = self.show_menu(&self.context_menu(), position) {
            self.act(action);
        }
    }

    /// The right-click menu that suits the selection.
    pub fn context_menu(&self) -> Vec<MenuItem> {
        let items = self.selected_places();
        let handlers = self.handlers_of(&items);
        let left = self.external.left.borrow().clone();
        let (nodus_is_usual, nodus_handler) = self.nodus_draw_for(&items);
        Context {
            translations: &self.translations,
            settings: &self.external.settings.borrow(),
            items: &items,
            // More would make the menu too long.
            handlers: &handlers.all[..handlers.all.len().min(MOST_HANDLERS)],
            usual_handler: handlers.usual.as_deref().filter(|_| items.len() == 1),
            nodus_is_usual,
            nodus_handler: nodus_handler.as_deref(),
            left: left.as_ref(),
            is_available: &|program| self.external.is_available(program),
            is_on_phone: self.is_on_phone(),
            system: System::Windows,
        }
        .menu()
    }

    fn selected_places(&self) -> Vec<(Location, bool)> {
        self.selection().into_iter().map(|(location, entry)| (location, entry.is_folder)).collect()
    }

    pub fn selected_paths(&self) -> Vec<String> {
        let items = self.selected_places();
        items.iter().filter_map(|(item, _)| item.as_path()).map(str::to_string).collect()
    }

    /// The folder being viewed, or the one whose menu was opened in the tree.
    fn current_folder(&self) -> Option<String> {
        let target = self.menu_target.borrow().clone();
        let folder = match target {
            Some(target) => target.parent()?,
            None => self.session.borrow().tab().pane().location.clone(),
        };
        folder.as_path().map(str::to_string)
    }

    /// Carries out the choice made in a menu.
    pub fn act(&self, action: Action) {
        match action {
            Action::Command(command) => self.run(command),
            Action::Go(place) => {
                self.navigate(place);
                self.focus_list();
            }
            Action::Archive(action) => self.run_archive(action),
            Action::OpenWith(program) => {
                let paths = self.selected_paths();
                self.ask_helper(&aptus_core::helper_protocol::Request::OpenWith { program, paths });
            }
            Action::Custom(id) => {
                let custom = self.external.settings.borrow().commands.get(&id).cloned();
                if let Some(custom) = custom {
                    let folder = self.current_folder().unwrap_or_default();
                    for mut arguments in custom.starts(&folder, &self.selected_paths()) {
                        let mut raw = String::new();
                        if settings::is_cmd(&custom.program) {
                            raw = settings::cmd_line(&arguments);
                            arguments.clear();
                        }
                        self.launch(Launch {
                            program: custom.program.clone(),
                            arguments,
                            raw,
                            folder: folder.clone(),
                            ..Launch::default()
                        });
                    }
                }
            }
        }
    }

    // ----- Starting programs -----

    /// Starts a program in the background, as Windows may need to check it for
    /// viruses first.
    pub fn launch(&self, launch: Launch) {
        self.launch_after(launch, || Ok(()));
    }

    /// Starts a program once something else has been done.
    fn launch_after(
        &self,
        launch: Launch,
        prepare: impl FnOnce() -> std::io::Result<()> + Send + 'static,
    ) {
        if let Some(recorded) = self.external.recorded.borrow_mut().as_mut() {
            recorded.push(launch);
            return;
        }
        let mailbox = Mailbox::new(self.window.get());
        std::thread::spawn(move || {
            let result = prepare().and_then(|()| start(&launch));
            mailbox.post(WM_FINISHED, Finished::Launched { program: launch.program, result });
        });
    }

    /// Runs a command that starts one of the known programs.
    pub fn run_program(&self, command: Command) {
        let Some(program) = command.program() else {
            return;
        };
        let Some(path) = self.external.path_of(program) else {
            // It may have been uninstalled, or run by a shortcut.
            self.check_programs();
            return;
        };
        let selected = self.selected_paths();
        let Some(folder) = self.current_folder().or_else(|| selected.first().cloned()) else {
            return;
        };
        let text = |arguments: &[&str]| -> Vec<String> {
            arguments.iter().map(|argument| argument.to_string()).collect()
        };
        // A folder chosen from a menu, as opposed to the one being viewed.
        let chosen = self
            .menu_folder
            .borrow()
            .as_ref()
            .and_then(|folder| folder.as_path().map(str::to_string));
        let here = chosen.unwrap_or_else(|| folder.clone());
        let launch = Launch { program: path, folder: here, ..Launch::default() };
        let launch = match command {
            Command::EditWithVim => {
                // `--` stops Vim from taking a name as an option.
                let arguments = [text(&["--"]), selected].concat();
                Launch { arguments, folder, ..launch }
            }
            Command::OpenWithNodusDraw => Launch { arguments: selected, folder, ..launch },
            Command::SelectLeft => {
                if let Some((left, _)) = self.selected_places().first() {
                    self.external.left.replace(Some(left.clone()));
                    let name = self.short_name(left);
                    self.mention(
                        self.translations.format(Text::StatusLeftSelected, &[("name", &name)]),
                    );
                }
                return;
            }
            Command::CompareToLeft => {
                let left = self.external.left.borrow().clone();
                let left = left.and_then(|left| left.as_path().map(str::to_string));
                let (Some(left), Some(right)) = (left, selected.first()) else {
                    return;
                };
                Launch { arguments: vec![left, right.clone()], folder, ..launch }
            }
            Command::CompareSelected => Launch { arguments: selected, folder, ..launch },
            Command::SendToBluetooth => Launch { arguments: selected, folder, ..launch },
            Command::CmderHere => {
                let arguments = vec!["/START".to_string(), launch.folder.clone()];
                Launch { arguments, ..launch }
            }
            Command::CygwinHere => Launch {
                arguments: text(&["-i", "/Cygwin-Terminal.ico", "-"]),
                // Tells its shell to stay in this folder.
                variables: vec![("CHERE_INVOKING", "1")],
                ..launch
            },
            // `.` avoids Terminal's special treatment of `;` in paths.
            Command::TerminalHere => Launch { arguments: text(&["-d", "."]), ..launch },
            Command::PowerShellHere => launch,
            Command::HgWorkbench => Launch { arguments: text(&["workbench"]), ..launch },
            _ => return,
        };
        self.launch(launch);
    }

    fn run_archive(&self, action: ArchiveAction) {
        /// Windows allows about 32,000 letters in all.
        const LONGEST: usize = 24_000;
        let Some(program) = self.external.path_of(Program::SevenZip) else {
            return;
        };
        let Some(folder) = self.current_folder() else {
            return;
        };
        let (items, paths) = (self.selected_places(), self.selected_paths());
        let name = archive::archive_name(&items);
        let length: usize = paths.iter().map(|path| path.len() + 8).sum();
        let arguments = if length < LONGEST {
            archive::arguments(action, &folder, &name, &Items::Each(&paths))
        } else {
            let list = std::env::temp_dir().join(format!("aptus-list-{}.txt", std::process::id()));
            if let Err(error) = std::fs::write(&list, paths.join("\r\n")) {
                self.tell_cannot_run(&program, &error.to_string());
                return;
            }
            let list = list.to_string_lossy();
            archive::arguments(action, &folder, &name, &Items::ListedIn(&list))
        };
        let program = if archive::uses_main_window(action) {
            Path::new(&program).with_file_name("7zFM.exe").to_string_lossy().into_owned()
        } else {
            program
        };
        self.launch(Launch { program, arguments, folder, ..Launch::default() });
    }

    pub fn tell_cannot_run(&self, program: &str, reason: &str) {
        crate::log::write(&format!("Could not start {program}: {reason}"));
        let name = Path::new(program).file_name().unwrap_or_default().to_string_lossy();
        let values = [("name", name.as_ref()), ("reason", reason)];
        self.tell(self.translations.format(Text::StatusCannotRun, &values));
    }
}
