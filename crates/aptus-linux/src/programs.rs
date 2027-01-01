//! The user's settings, and starting other programs from menus and from the
//! address box.
//!
//! What is installed is found on a background thread, and again when something
//! has changed by the time that the user comes back to the window.

use aptus_core::command::Command;
use aptus_core::i18n::Text;
use aptus_core::linux_apps::{self, Application, Applications};
use aptus_core::linux_programs::{self, Lookup, Search, Start, PROGRAMS};
use aptus_core::location::Location;
use aptus_core::menu::Handler;
use aptus_core::nodus_draw;
use aptus_core::programs::Program;
use aptus_core::settings::{Problem, Settings};
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, SystemTime};

use crate::app::{say, say_with, App};
use crate::bridge::ffi;
use crate::files::{path_of, text_of, user_folder};
use crate::io::Job;
use crate::launch::{self, Launch};

/// More would make the menu too long.
const MOST_HANDLERS: usize = 15;
/// How long a menu may wait to find out what is inside a file.
const PATIENCE: Duration = Duration::from_millis(150);

/// The real computer, for looking for programs.
pub struct Computer;

impl Lookup for Computer {
    fn variable(&self, name: &str) -> Option<String> {
        std::env::var_os(name).map(|value| text_of(Path::new(&value)))
    }

    fn is_program(&self, path: &str) -> bool {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path_of(path))
            .is_ok_and(|details| details.is_file() && ((details.permissions().mode() & 0o111) != 0))
    }

    fn target(&self, path: &str) -> String {
        std::fs::canonicalize(path_of(path))
            .map_or_else(|_| path.to_string(), |target| text_of(&target))
    }

    fn names(&self, folder: &str) -> Vec<String> {
        let entries = std::fs::read_dir(path_of(folder)).into_iter().flatten().flatten();
        entries.map(|entry| text_of(Path::new(&entry.file_name()))).collect()
    }
}

// ----- Reading the settings and what is installed -----

/// When each file and folder that matters was last changed.
pub type Times = Vec<(PathBuf, Option<SystemTime>)>;

/// The settings, and everything found with them.
pub struct News {
    times: Times,
    settings: Settings,
    problems: Vec<Problem>,
    applications: Applications,
    found: Vec<Search>,
}

/// The folders in a variable, or the usual ones.
fn folders_in(variable: &str, usual: &str) -> Vec<PathBuf> {
    let chosen = std::env::var_os(variable).filter(|value| !value.is_empty());
    let folders = chosen.unwrap_or_else(|| usual.into());
    std::env::split_paths(&folders).filter(|folder| folder.is_absolute()).collect()
}

/// The folders of desktop entries, with the most important first.
fn application_folders() -> Vec<PathBuf> {
    let mut folders = vec![user_folder("XDG_DATA_HOME", ".local/share")];
    folders.extend(folders_in("XDG_DATA_DIRS", "/usr/local/share:/usr/share"));
    folders.iter().map(|folder| folder.join("applications")).collect()
}

/// The files that say which programs open each type of file, with the most
/// important first.  A desktop can have a file of its own before the general
/// one.
fn choice_files() -> Vec<PathBuf> {
    let mut folders = vec![user_folder("XDG_CONFIG_HOME", ".config")];
    folders.extend(folders_in("XDG_CONFIG_DIRS", "/etc/xdg"));
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    let names: Vec<String> = desktops
        .split(':')
        .filter(|desktop| !desktop.is_empty())
        .map(|desktop| format!("{desktop}-mimeapps.list"))
        .chain(["mimeapps.list".to_string()])
        .collect();
    let all_in =
        |folder: &PathBuf| -> Vec<PathBuf> { names.iter().map(|name| folder.join(name)).collect() };
    let mut files: Vec<PathBuf> = folders.iter().flat_map(all_in).collect();
    for folder in application_folders() {
        files.extend(all_in(&folder));
        // An older form, which some systems still use.
        files.push(folder.join("defaults.list"));
        files.push(folder.join("mimeinfo.cache"));
    }
    files
}

/// Adds every entry in a folder and in the folders inside it.
fn add_entries(folder: &Path, top: &Path, depth: usize, language: &str, all: &mut Applications) {
    /// Deeper than any real one, in case a link leads back to the top.
    const DEEPEST: usize = 4;
    let exists = |program: &str| linux_programs::search(program, &Computer).is_some();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|extension| extension == "desktop") {
            let id = linux_apps::id_of(&text_of(path.strip_prefix(top).unwrap_or(&path)));
            let Ok(text) = std::fs::read(&path) else {
                continue;
            };
            let text = String::from_utf8_lossy(&text);
            let found = Application::read(&id, &text_of(&path), &text, language, &exists);
            if let Some(application) = found {
                all.add(application);
            }
        } else if path.is_dir() && (depth < DEEPEST) {
            add_entries(&path, top, depth + 1, language, all);
        }
    }
}

fn read_applications() -> Applications {
    // The same order as for the rest of the user's programs.
    let language = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()));
    let mut all = Applications::default();
    for folder in application_folders() {
        add_entries(&folder, &folder, 0, language.as_deref().unwrap_or_default(), &mut all);
    }
    for file in choice_files() {
        if let Ok(text) = std::fs::read(&file) {
            let text = String::from_utf8_lossy(&text);
            if file.ends_with("mimeinfo.cache") {
                all.add_cache(&text);
            } else {
                all.add_choices(&text);
            }
        }
    }
    all
}

/// Reads everything, unless nothing has changed since `known`.
pub fn read(settings_file: &Path, known: Option<&Times>) -> Option<News> {
    let mut watched = vec![settings_file.to_path_buf()];
    watched.extend(application_folders());
    watched.extend(choice_files());
    let time_of =
        |path: &PathBuf| std::fs::metadata(path).and_then(|details| details.modified()).ok();
    let times: Times = watched
        .into_iter()
        .map(|path| {
            let time = time_of(&path);
            (path, time)
        })
        .collect();
    if known == Some(&times) {
        return None;
    }
    let (settings, mut problems) = match std::fs::read_to_string(settings_file) {
        Ok(text) => Settings::from_text(&text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(error) => (Settings::default(), vec![Problem::Unreadable(error.to_string())]),
    };
    // Here the usual arguments suit any shell, so a program alone is enough.
    if settings.shell.chosen().1.is_none() {
        problems.retain(|problem| *problem != Problem::ShellWithoutCommand);
    }
    let applications = read_applications();
    let found = PROGRAMS
        .iter()
        .map(|program| {
            let chosen = settings.programs.get(program.id()).map(String::as_str);
            linux_programs::find(*program, chosen, &applications, &Computer)
        })
        .collect();
    Some(News { times, settings, problems, applications, found })
}

/// The types that a file belongs to, starting with the most exact.
///
/// Names say enough for most files.  Otherwise this looks inside, but a drive
/// that does not answer must not hold up the menu.
fn types_of(path: &str, looks_inside: bool) -> Vec<String> {
    let by_name = ffi::mime_types(path, false);
    if (!by_name.is_empty()) || (!looks_inside) {
        return by_name;
    }
    let (sender, receiver) = channel();
    let path = path.to_string();
    std::thread::spawn(move || sender.send(ffi::mime_types(&path, true)));
    receiver.recv_timeout(PATIENCE).unwrap_or_default()
}

/// What the application remembers about other programs.
#[derive(Default)]
pub struct Programs {
    settings_file: PathBuf,
    times: Option<Times>,
    pub settings: Settings,
    problems: Vec<Problem>,
    pub applications: Applications,
    found: Vec<Search>,
    /// Whether the user has asked for the list of programs.
    wants_report: bool,
    /// The file or folder to compare the next one to.
    pub left: Option<Location>,
    /// The ids in the list from which the user is choosing, and the files to
    /// open.
    choosing: Option<(Vec<String>, Vec<String>)>,
    /// The icon of the program that the "Open" item of a menu uses.
    pub usual_icon: String,
    /// The self-test records what would be started here, instead of doing so.
    pub recorded: Option<Vec<Launch>>,
}

/// What can open the selected files.
#[derive(Default)]
pub struct Openers {
    pub handlers: Vec<Handler>,
    /// The name of the usual program, if there is one file.
    pub usual: Option<String>,
    pub nodus_is_usual: bool,
}

impl Programs {
    pub fn new(own_folder: &Path) -> Programs {
        Programs { settings_file: own_folder.join("aptus.toml"), ..Programs::default() }
    }

    fn start_of(&self, program: Program) -> Option<Start> {
        self.found.iter().find(|search| search.program == program)?.start.clone()
    }

    pub fn is_available(&self, program: Program) -> bool {
        match self.start_of(program) {
            // It is of no use without a terminal.
            Some(Start::InTerminal(_)) => self.start_of(Program::Terminal).is_some(),
            start => start.is_some(),
        }
    }

    /// Finds the programs that can open every one of these files.
    pub fn openers(&self, paths: &[String]) -> Openers {
        // Files of the same type only need looking up once.
        let mut known: HashMap<Vec<String>, Vec<&Application>> = HashMap::new();
        let mut common: Option<Vec<&Application>> = None;
        let mut nodus_is_usual = !paths.is_empty();
        // Any more would take a noticeable time, and hardly ever differ.
        for path in paths.iter().take(200) {
            let types = types_of(path, paths.len() == 1);
            let all =
                known.entry(types).or_insert_with_key(|types| self.applications.for_types(types));
            nodus_is_usual &= all.first().is_some_and(|usual| nodus_draw::is_named(&usual.name));
            match &mut common {
                None => common = Some(all.clone()),
                Some(common) => {
                    common.retain(|application| all.iter().any(|other| other.id == application.id))
                }
            }
        }
        let common = common.unwrap_or_default();
        let usual = common.first().filter(|_| paths.len() == 1).map(|usual| usual.name.clone());
        let handler =
            |found: &&Application| Handler { name: found.name.clone(), id: found.id.clone() };
        let handlers = common.iter().take(MOST_HANDLERS).map(handler).collect();
        Openers { handlers, usual, nodus_is_usual }
    }

    /// The icon of a program that has a desktop entry, by its id.
    pub fn icon_of(&self, id: &str) -> String {
        self.applications.get(id).map(|found| found.icon.clone()).unwrap_or_default()
    }

    /// The icon for a command that starts a program.
    pub fn icon_for(&self, command: Command) -> String {
        let program = match command {
            // One picture is enough for the three about comparing.
            Command::SelectLeft | Command::CompareToLeft => None,
            _ => command.program(),
        };
        let Some(start) = program.and_then(|program| self.start_of(program)) else {
            return String::new();
        };
        let found = match &start {
            Start::Application(id) => self.applications.get(id),
            Start::Path(path) | Start::InTerminal(path) => {
                // The desktop's general name for its terminal is a link.
                let target = Computer.target(path);
                let names = [path.as_str(), &target].map(|path| {
                    let name = path.rsplit('/').next().unwrap_or_default();
                    name.strip_suffix(".wrapper").unwrap_or(name).to_string()
                });
                let is_it = |application: &&Application| {
                    names.iter().any(|name| application.program() == name)
                };
                self.applications.all().find(is_it)
            }
        };
        found.map(|application| application.icon.clone()).unwrap_or_default()
    }
}

impl App {
    /// Reads the settings and looks for programs, if anything has changed.
    pub fn check_programs(&mut self) {
        let (path, known) = (self.programs.settings_file.clone(), self.programs.times.clone());
        self.io.start(Job::FindPrograms { path, known });
    }

    pub fn programs_were_found(&mut self, news: News) {
        let News { times, settings, problems, applications, found } = news;
        if !problems.is_empty() {
            self.tell(say(Text::StatusSettings));
        }
        let programs = &mut self.programs;
        programs.times = Some(times);
        programs.settings = settings;
        programs.problems = problems;
        programs.applications = applications;
        programs.found = found;
        if std::mem::take(&mut programs.wants_report) {
            let title = self.command_text(Command::CheckPrograms);
            ffi::show_report(0, &title, &self.programs_report());
        }
    }

    /// Looks for the programs again, and then lists the results.
    pub fn report_programs(&mut self) {
        self.programs.times = None;
        self.programs.wants_report = true;
        self.check_programs();
    }

    pub fn programs_report(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        for problem in &self.programs.problems {
            match problem {
                Problem::Unreadable(reason) => {
                    lines.push(say(Text::SettingsUnreadable));
                    lines.extend(reason.lines().map(str::to_string));
                }
                Problem::UnknownProgram(name) => {
                    lines.push(say_with(Text::SettingsUnknownProgram, &[("name", name)]));
                }
                Problem::ShellWithoutCommand => lines.push(say(Text::SettingsShell)),
                Problem::UnknownItem(name) => {
                    lines.push(say_with(Text::SettingsUnknownItem, &[("name", name)]));
                }
            }
            lines.push(String::new());
        }
        for search in &self.programs.found {
            let name = say(search.program.text());
            let place = match &search.start {
                Some(Start::Path(path) | Start::InTerminal(path)) => Some(path.clone()),
                Some(Start::Application(id)) => {
                    self.programs.applications.get(id).map(|found| found.file.clone())
                }
                None => None,
            };
            if let Some(place) = place {
                lines.push(say_with(Text::ReportFound, &[("name", &name)]));
                lines.push(format!("    {place}"));
            } else {
                lines.push(say_with(Text::ReportNotFound, &[("name", &name)]));
                lines.extend(search.tried.iter().map(|place| format!("    {place}")));
                lines.push(say_with(Text::ReportAdvice, &[("id", search.program.id())]));
            }
            lines.push(String::new());
        }
        lines.join("\n")
    }

    /// Opens the settings in an editor, creating the file if necessary.
    pub fn edit_settings(&mut self) {
        let file = self.programs.settings_file.clone();
        let created = std::fs::File::create_new(&file).and_then(|mut created| {
            let text = Settings::example(aptus_core::system::System::Linux);
            created.write_all(text.as_bytes())
        });
        match created {
            Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => {
                let reason = error.to_string();
                self.tell(say_with(Text::StatusCannotSave, &[("reason", &reason)]));
            }
            _ => {
                let path = text_of(&file);
                match self.programs.start_of(Program::Vim) {
                    Some(start) => self.start_program(&start, &["--".to_string(), path], None),
                    None => self.launch(launch::usual(&path)),
                }
            }
        }
    }

    // ----- Starting programs -----

    /// Starts a program in the background, as its drive could be slow.
    pub fn launch(&mut self, launch: Launch) {
        match &mut self.programs.recorded {
            Some(recorded) => recorded.push(launch),
            None => launch::start(launch),
        }
    }

    pub fn tell_cannot_run(&mut self, program: &str, reason: &str) {
        crate::files::log(&format!("Could not start {program}: {reason}"));
        let name = program.rsplit('/').next().unwrap_or_default();
        self.tell(say_with(Text::StatusCannotRun, &[("name", name), ("reason", reason)]));
    }

    /// Runs something in a terminal, or only opens one if it is empty.
    fn launch_in_terminal(&mut self, command: &[String], folder: Option<&str>) {
        let Some(Start::Path(terminal)) = self.programs.start_of(Program::Terminal) else {
            // This explains what is missing.
            self.report_programs();
            return;
        };
        let home = crate::files::home();
        let folder = folder.unwrap_or(home.text());
        let arguments = linux_programs::in_terminal(&terminal, folder, command, &Computer);
        self.launch(Launch { arguments, folder: Some(folder.to_string()) });
    }

    /// Starts one of the known programs with some files.
    fn start_program(&mut self, start: &Start, files: &[String], folder: Option<&str>) {
        match start {
            Start::Path(path) => {
                let arguments = [std::slice::from_ref(path), files].concat();
                self.launch(Launch { arguments, folder: folder.map(str::to_string) });
            }
            Start::InTerminal(path) => {
                self.launch_in_terminal(&[std::slice::from_ref(path), files].concat(), folder);
            }
            Start::Application(id) => self.open_with(id, files, folder),
        }
    }

    /// Opens files with a program that has a desktop entry.
    fn open_with(&mut self, id: &str, files: &[String], folder: Option<&str>) {
        let Some(application) = self.programs.applications.get(id).cloned() else {
            return;
        };
        let folder = application.folder.clone().or_else(|| folder.map(str::to_string));
        for arguments in application.starts(files) {
            if application.needs_terminal {
                self.launch_in_terminal(&arguments, folder.as_deref());
            } else {
                self.launch(Launch { arguments, folder: folder.clone() });
            }
        }
    }

    pub fn selected_paths(&self) -> Vec<String> {
        let places = self.selection().into_iter();
        places.filter_map(|(place, _)| place.as_path().map(str::to_string)).collect()
    }

    /// The folder that holds what is selected.
    fn folder_of_selection(&self) -> Option<String> {
        let folder = match &self.menu_folder {
            Some(folder) => folder.parent()?,
            None => self.location(),
        };
        folder.as_path().map(str::to_string)
    }

    pub fn open_selection_with(&mut self, id: &str) {
        let (files, folder) = (self.selected_paths(), self.folder_of_selection());
        self.open_with(id, &files, folder.as_deref());
    }

    /// Runs a command that the user has added in the settings.
    pub fn run_custom(&mut self, id: &str) {
        let Some(custom) = self.programs.settings.commands.get(id).cloned() else {
            return;
        };
        let folder = self.folder_of_selection();
        let chosen = linux_programs::expand(&custom.program, &Computer);
        let program = linux_programs::search(&chosen, &Computer).unwrap_or(chosen);
        for arguments in
            custom.starts(folder.as_deref().unwrap_or_default(), &self.selected_paths())
        {
            let arguments = [vec![program.clone()], arguments].concat();
            self.launch(Launch { arguments, folder: folder.clone() });
        }
    }

    /// Runs a command that starts one of the known programs.
    pub fn run_program(&mut self, command: Command) {
        let Some(start) = command.program().and_then(|program| self.programs.start_of(program))
        else {
            // It may have been uninstalled.
            self.report_programs();
            return;
        };
        let (files, folder) = (self.selected_paths(), self.folder_of_selection());
        // The folder whose menu is open, or the one being viewed.
        let here = self.chosen_folder().as_path().map(str::to_string);
        match command {
            Command::EditWithVim => {
                // `--` stops Vim from taking a name as an option.
                let arguments = [vec!["--".to_string()], files].concat();
                self.start_program(&start, &arguments, folder.as_deref());
            }
            Command::OpenWithNodusDraw | Command::CompareSelected => {
                self.start_program(&start, &files, folder.as_deref());
            }
            Command::SelectLeft => {
                if let Some((left, _)) = self.selection().into_iter().next() {
                    let name = self.short_name(&left);
                    self.programs.left = Some(left);
                    self.mention(say_with(Text::StatusLeftSelected, &[("name", &name)]));
                }
            }
            Command::CompareToLeft => {
                let left = self.programs.left.as_ref().and_then(Location::as_path);
                if let (Some(left), Some(right)) = (left, files.first()) {
                    let both = [left.to_string(), right.clone()];
                    self.start_program(&start, &both, folder.as_deref());
                }
            }
            Command::TerminalHere => {
                if let Some(here) = here {
                    self.launch_in_terminal(&[], Some(&here));
                }
            }
            Command::HgWorkbench => {
                self.start_program(&start, &["workbench".to_string()], here.as_deref());
            }
            _ => {}
        }
    }

    // ----- Choosing any program -----

    pub fn choose_program(&mut self) {
        let files = self.selected_paths();
        let choices = self.programs.applications.choices();
        let ids: Vec<String> = choices.iter().map(|found| found.id.clone()).collect();
        let names: Vec<String> = choices.iter().map(|found| found.name.clone()).collect();
        let icons: Vec<String> = choices.iter().map(|found| found.icon.clone()).collect();
        self.programs.choosing = Some((ids, files));
        let title = self.command_text(Command::ChooseProgram);
        // The dots say that more follows, which is now here.
        ffi::choose_program(title.trim_end_matches('…'), &names, &icons, &say(Text::ProgramAlways));
    }

    /// The user has chosen from the list.
    pub fn program_chosen(&mut self, index: usize, is_always: bool) {
        let Some((ids, files)) = self.programs.choosing.take() else {
            return;
        };
        let Some(id) = ids.get(index) else {
            return;
        };
        let kind = files.first().and_then(|file| types_of(file, true).into_iter().next());
        if let Some(kind) = kind.filter(|_| is_always) {
            // This belongs to every desktop, and knows which file each reads.
            let arguments = ["xdg-mime", "default", id, &kind].map(str::to_string).to_vec();
            self.launch(Launch { arguments, folder: None });
        }
        let folder = files.first().and_then(|file| Location::path(file).parent());
        let folder = folder.as_ref().and_then(Location::as_path);
        self.open_with(id, &files, folder);
    }

    // ----- Commands in the address box -----

    /// Runs what was typed, in the folder being viewed.
    pub fn run_typed(&mut self, command: &str) {
        let Some(folder) = self.location().as_path().map(str::to_string) else {
            self.tell(say(Text::StatusCommandNeedsFolder));
            return;
        };
        if command.is_empty() {
            return;
        }
        let shell = Computer.variable("SHELL").filter(|shell| Computer.is_program(shell));
        let shell = shell.unwrap_or_else(|| "/bin/sh".to_string());
        if linux_programs::has_window(command, &self.programs.applications) {
            // A shell still has to understand quotation marks and so on.
            let arguments = vec![shell, "-c".to_string(), command.to_string()];
            self.launch(Launch { arguments, folder: Some(folder) });
            return;
        }
        let settings = &self.programs.settings.shell;
        let arguments = match settings.chosen() {
            (None, None) => linux_programs::shell_command(&shell, command),
            (Some(program), None) => {
                linux_programs::shell_command(&linux_programs::expand(program, &Computer), command)
            }
            (program, Some(_)) => {
                let program = program.map(|program| linux_programs::expand(program, &Computer));
                [vec![program.unwrap_or(shell)], settings.arguments_for(command)].concat()
            }
        };
        self.launch_in_terminal(&arguments, Some(&folder));
    }
}

/// Adds Aptus to the menu of the desktop, for this user.
pub fn add_to_menu() -> std::io::Result<()> {
    let data = user_folder("XDG_DATA_HOME", ".local/share");
    let program = text_of(&std::env::current_exe()?);
    let icons = data.join("icons/hicolor/128x128/apps");
    std::fs::create_dir_all(&icons)?;
    std::fs::write(icons.join("aptus-explorer.png"), include_bytes!("../icon/aptus.png"))?;
    let entries = data.join("applications");
    std::fs::create_dir_all(&entries)?;
    let entry =
        linux_apps::own_entry(&say(Text::ConfirmTitle), &say(Text::OwnEntryComment), &program);
    let file = entries.join("aptus-explorer.desktop");
    std::fs::write(file, aptus_core::linux_path::to_bytes(&entry))?;
    // This lists Aptus among the programs that open folders.  Not every system
    // has it, and the menu works without.
    let _ = std::process::Command::new("update-desktop-database").arg(&entries).status();
    Ok(())
}
