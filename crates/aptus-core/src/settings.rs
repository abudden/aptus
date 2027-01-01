//! The contents of `aptus.toml`: settings that the user edits.

use crate::menu::{self, MenuKind};
use crate::pattern;
use crate::programs::Program;
use crate::system::System;
use serde::Deserialize;
use std::collections::BTreeMap;

/// A command added by the user.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomCommand {
    /// What the menu shows.
    pub name: String,
    /// The program to start.
    pub program: String,
    /// `{path}` stands for the selected file.  An argument that is exactly
    /// `{paths}` is replaced by one argument for each selected file, and
    /// `{folder}` stands for the current folder.
    #[serde(default)]
    pub arguments: Vec<String>,
    /// Patterns for the names of the files that it is for, such as
    /// `Photos*.zip`.  If there are none, it is for everything.
    #[serde(default)]
    pub files: Vec<String>,
}

/// The most files for which a command is started separately.  Windows has the
/// same limit, as opening hundreds of windows by accident would be unpleasant.
pub const MOST_STARTS: usize = 15;

/// The items of each menu, in order.  `None` keeps the usual ones.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Menus {
    pub file: Option<Vec<String>>,
    pub folder: Option<Vec<String>>,
    pub background: Option<Vec<String>>,
    /// Which version of the usual items the lists were made from.  Aptus adds
    /// any newer items to them, once.  `None` means the first version.
    pub version: Option<u32>,
}

/// What runs the commands typed in the address box.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shell {
    program: Option<String>,
    /// `{command}` stands for what was typed.
    arguments: Option<Vec<String>>,
}

impl Shell {
    pub fn program(&self) -> String {
        self.program.clone().unwrap_or_else(|| "cmd.exe".to_string())
    }

    /// Whether it is Windows' own command interpreter, which has rules of its
    /// own for quotation marks and network folders.
    pub fn is_cmd(&self) -> bool {
        is_cmd(&self.program())
    }

    pub fn arguments_for(&self, command: &str) -> Vec<String> {
        // `/k` keeps the window open afterwards, so that the results can be
        // read.  With `/s`, only the outer quotation marks are removed.
        let usual = || ["/s", "/k", "\"{command}\""].map(str::to_string).to_vec();
        let arguments = self.arguments.clone().unwrap_or_else(usual);
        arguments.iter().map(|argument| argument.replace("{command}", command)).collect()
    }

    /// The program and arguments in the file, if it has any.
    pub fn chosen(&self) -> (Option<&String>, Option<&Vec<String>>) {
        (self.program.as_ref(), self.arguments.as_ref())
    }

    /// Chooses a program and arguments.  Empty ones mean the usual.
    pub fn choose(&mut self, program: &str, arguments: Vec<String>) {
        self.program = Some(program.to_string()).filter(|program| !program.is_empty());
        self.arguments = Some(arguments).filter(|arguments| !arguments.is_empty());
    }

    /// What is wrong if a command would not actually reach the program.
    pub fn problem(&self) -> Option<Problem> {
        let is_usable = match &self.arguments {
            Some(arguments) => arguments.iter().any(|argument| argument.contains("{command}")),
            None => self.is_cmd(),
        };
        (!is_usable).then_some(Problem::ShellWithoutCommand)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Icons {
    /// Whether programs such as TortoiseHg may add pictures to icons.
    pub overlays: bool,
}

impl Default for Icons {
    fn default() -> Icons {
        Icons { overlays: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sounds {
    /// Whether questions make a sound.
    pub questions: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Where programs are, for those not found automatically.
    pub programs: BTreeMap<String, String>,
    pub menus: Menus,
    pub commands: BTreeMap<String, CustomCommand>,
    pub shell: Shell,
    pub icons: Icons,
    pub sounds: Sounds,
}

/// Something wrong with the file.  Each part names what the user wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The file could not be understood, for the reason given.
    Unreadable(String),
    UnknownProgram(String),
    UnknownItem(String),
    /// The arguments of the shell do not say where the command goes.
    ShellWithoutCommand,
}

impl Settings {
    /// Reads the file.  A mistake in one place does not affect the rest,
    /// unless the file as a whole cannot be understood.
    pub fn from_text(text: &str) -> (Settings, Vec<Problem>) {
        let mut settings: Settings = match toml::from_str(text) {
            Ok(settings) => settings,
            Err(error) => {
                return (Settings::default(), vec![Problem::Unreadable(error.to_string())]);
            }
        };
        settings.add_newcomers();
        let programs = settings.programs.keys().filter(|id| Program::from_id(id).is_none());
        let mut problems: Vec<Problem> = programs.cloned().map(Problem::UnknownProgram).collect();
        for kind in MenuKind::ALL {
            let unknown = settings.menu_items(*kind).into_iter().filter(|item| {
                (!menu::is_known_item(item)) && (!settings.commands.contains_key(item))
            });
            problems.extend(unknown.map(Problem::UnknownItem));
        }
        problems.extend(settings.shell.problem());
        (settings, problems)
    }

    /// Whether the lists in the file lack items that are in the usual ones.
    pub fn has_old_menus(&self) -> bool {
        self.menus.version.unwrap_or(1) < menu::MENUS_VERSION
    }

    /// Adds items that did not exist when the user arranged the menus.  The
    /// file only changes when the user next changes a menu in the Options
    /// window, and then says which version it has, so that an item that the
    /// user removes does not come back.
    fn add_newcomers(&mut self) {
        let version = self.menus.version.unwrap_or(1);
        for newcomer in menu::NEWCOMERS.iter().filter(|newcomer| newcomer.version > version) {
            let Some(mut items) = self.chosen_items(newcomer.kind).cloned() else {
                continue;
            };
            if items.iter().any(|item| item == newcomer.item) {
                continue;
            }
            let position_of = |wanted: &&str| items.iter().position(|item| item == wanted);
            let before = newcomer.after.iter().find_map(position_of);
            let position = before.map_or(0, |position| position + 1);
            items.insert(position, newcomer.item.to_string());
            self.set_menu_items(newcomer.kind, items);
        }
    }

    /// The items of a menu, as they are named in the file.
    pub fn menu_items(&self, kind: MenuKind) -> Vec<String> {
        self.chosen_items(kind).cloned().unwrap_or_else(|| usual(kind))
    }

    /// The items of a menu if the user has chosen them.
    pub fn chosen_items(&self, kind: MenuKind) -> Option<&Vec<String>> {
        match kind {
            MenuKind::File => self.menus.file.as_ref(),
            MenuKind::Folder => self.menus.folder.as_ref(),
            MenuKind::Background => self.menus.background.as_ref(),
        }
    }

    /// Chooses the items of a menu.  The usual ones are not written down, so
    /// that the menu gains any that a later version of Aptus adds.
    pub fn set_menu_items(&mut self, kind: MenuKind, items: Vec<String>) {
        let items = Some(items).filter(|items| *items != usual(kind));
        match kind {
            MenuKind::File => self.menus.file = items,
            MenuKind::Folder => self.menus.folder = items,
            MenuKind::Background => self.menus.background = items,
        }
    }

    /// The file given to a user who has none: every setting, commented out.
    pub fn example(system: System) -> String {
        // The text of the file is documentation, so unlike the rest of the
        // user interface it is a file of its own, for each language.
        let mut text = match system {
            System::Windows => include_str!("../locales/en-GB.aptus.toml"),
            System::Linux => include_str!("../locales/en-GB.aptus.linux.toml"),
        }
        .to_string();
        for kind in MenuKind::ALL {
            let mut list = String::from("[\n");
            for line in kind.usual_items().split(|item| *item == "-") {
                let items: Vec<String> = line
                    .iter()
                    .filter(|item| menu::exists_on(item, system))
                    .map(|item| format!("\"{item}\""))
                    .collect();
                if items.is_empty() {
                    continue;
                }
                list.push_str(&format!("#     {}, \"-\",\n", items.join(", ")));
            }
            let list = format!("{}\n# ]", list.trim_end_matches(", \"-\",\n"));
            text = text.replace(&format!("<{}>", kind.id()), &list);
        }
        text.replace("<version>", &menu::MENUS_VERSION.to_string())
    }
}

pub fn is_cmd(program: &str) -> bool {
    let program = program.to_lowercase();
    let name = program.rsplit(['\\', '/']).next().unwrap_or_default();
    matches!(name, "cmd" | "cmd.exe")
}

fn usual(kind: MenuKind) -> Vec<String> {
    kind.usual_items().iter().map(|item| item.to_string()).collect()
}

impl CustomCommand {
    /// Whether the command is for these files and folders, which are given by
    /// name and whether each is a folder.
    pub fn is_for(&self, items: &[(&str, bool)]) -> bool {
        if self.is_for_each() && (items.len() > MOST_STARTS) {
            return false;
        }
        let is_wanted = |(name, is_folder): &(&str, bool)| {
            (!is_folder) && self.files.iter().any(|file| pattern::matches(file, name))
        };
        self.files.is_empty() || ((!items.is_empty()) && items.iter().all(is_wanted))
    }

    /// Whether the program is started once for each file, because it is given
    /// one file and not all of them.
    fn is_for_each(&self) -> bool {
        self.arguments.iter().any(|argument| argument.contains("{path}"))
            && (!self.arguments.iter().any(|argument| argument == "{paths}"))
    }

    /// The arguments for each time that the program is to be started.
    pub fn starts(&self, folder: &str, paths: &[String]) -> Vec<Vec<String>> {
        if self.is_for_each() && (!paths.is_empty()) {
            paths
                .iter()
                .map(|path| self.arguments_for(folder, std::slice::from_ref(path)))
                .collect()
        } else {
            vec![self.arguments_for(folder, paths)]
        }
    }

    /// The arguments with the placeholders filled in.
    fn arguments_for(&self, folder: &str, paths: &[String]) -> Vec<String> {
        let first = paths.first().map_or(folder, String::as_str);
        let mut result = Vec::new();
        for argument in &self.arguments {
            if argument == "{paths}" {
                result.extend(paths.iter().cloned());
            } else {
                // Split first, so that a name containing `{folder}` is safe.
                let parts: Vec<String> =
                    argument.split("{path}").map(|part| part.replace("{folder}", folder)).collect();
                result.push(parts.join(first));
            }
        }
        result
    }
}

/// The arguments of Windows' command interpreter as one text, for a command
/// that follows `/c` or `/k`.
///
/// It does not understand the usual rules for quotation marks, and would act on
/// symbols such as `&` in the name of a file.
pub fn cmd_line(arguments: &[String]) -> String {
    let is_start = |argument: &String| ["/c", "/k"].contains(&argument.to_lowercase().as_str());
    let position = arguments.iter().position(is_start).map_or(0, |position| position + 1);
    let (options, command) = arguments.split_at(position);
    if options.is_empty() {
        return arguments.join(" ");
    }
    // Leave symbols that stand alone, such as `>`, so that they still work.
    let quoted = |argument: &String| {
        let is_symbol = argument.chars().all(|letter| "&|<>()".contains(letter));
        let is_plain = (!argument.is_empty())
            && argument
                .chars()
                .all(|letter| (!letter.is_whitespace()) && (!"&|<>()^,;=".contains(letter)));
        if is_plain || (is_symbol && (!argument.is_empty())) {
            argument.clone()
        } else {
            format!("\"{argument}\"")
        }
    };
    let command: Vec<String> = command.iter().map(quoted).collect();
    // With `/s`, only the outer quotation marks are removed.
    format!("/s {} \"{}\"", options.join(" "), command.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_for_some_files() {
        let text = "[commands.a]\nname = 'A'\nprogram = 'a.exe'\nfiles = ['Photos*.zip', '*.jpg']";
        let (settings, problems) = Settings::from_text(text);
        assert_eq!(problems, []);
        let command = &settings.commands["a"];
        assert!(command.is_for(&[("photos 1.zip", false)]));
        assert!(command.is_for(&[("Photos.zip", false), ("b.jpg", false)]));
        assert!(!command.is_for(&[("Photos.zip", false), ("b.zip", false)]));
        // The patterns are for files, so not for a folder or an empty space.
        assert!(!command.is_for(&[("Photos.zip", true)]));
        assert!(!command.is_for(&[]));
        let any = CustomCommand { files: Vec::new(), ..command.clone() };
        assert!(any.is_for(&[("x", true)]) && any.is_for(&[]));
    }

    #[test]
    fn a_command_for_one_file_starts_for_each() {
        let command = |arguments: &[&str]| CustomCommand {
            name: "A".to_string(),
            program: "a.exe".to_string(),
            arguments: arguments.iter().map(|argument| argument.to_string()).collect(),
            files: Vec::new(),
        };
        let paths = ["p1".to_string(), "p2".to_string()];
        let one = command(&["-x", "{path}"]);
        assert_eq!(one.starts("f", &paths), [["-x", "p1"], ["-x", "p2"]]);
        assert_eq!(one.starts("f", &[]), [["-x", "f"]]);
        assert_eq!(command(&["{paths}"]).starts("f", &paths), [["p1", "p2"]]);
        assert_eq!(command(&["{folder}"]).starts("f", &paths), [["f"]]);
        let many = vec![("a", false); MOST_STARTS + 1];
        assert!(!one.is_for(&many));
        assert!(one.is_for(&many[1..]) && command(&["{paths}"]).is_for(&many));
    }

    #[test]
    fn arguments_for_the_command_interpreter() {
        let line = |arguments: &[&str]| {
            cmd_line(&arguments.iter().map(|argument| argument.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(
            line(&["/K", "py", r"C:\a b.py", r"C:\a&b.zip", ">", "x.txt"]),
            r#"/s /K "py "C:\a b.py" "C:\a&b.zip" > x.txt""#
        );
        assert_eq!(line(&["/?"]), "/?");
    }

    #[test]
    fn a_complete_file() {
        let text = r#"
            [programs]
            vim = 'D:\vim\gvim.exe'
            [menus]
            version = 2
            file = ["open", "-", "print-it"]
            [commands.print-it]
            name = "Print it"
            program = 'C:\print.exe'
            arguments = ["/in={path}", "{paths}", "{folder}"]
        "#;
        let (settings, problems) = Settings::from_text(text);
        assert_eq!(problems, []);
        assert_eq!(settings.programs["vim"], r"D:\vim\gvim.exe");
        assert_eq!(settings.menu_items(MenuKind::File), ["open", "-", "print-it"]);
        let paths = [r"C:\a\{folder}".to_string(), r"C:\a\b".to_string()];
        assert_eq!(
            settings.commands["print-it"].arguments_for(r"C:\a", &paths),
            [r"/in=C:\a\{folder}", r"C:\a\{folder}", r"C:\a\b", r"C:\a"]
        );
    }

    #[test]
    fn menus_gain_new_items_once() {
        let items = |text: &str| Settings::from_text(text).0.menu_items(MenuKind::File);
        let new = "open-with-nodus-draw";
        assert_eq!(
            items("menus.file = ['open', 'edit-with-vim', '-', 'cut']"),
            ["open", "edit-with-vim", new, "-", "cut"]
        );
        assert_eq!(items("menus.file = ['cut', 'open']"), ["cut", "open", new]);
        assert_eq!(items("menus.file = ['cut']"), [new, "cut"]);
        assert_eq!(items(&format!("menus.file = ['{new}', 'open']")), [new, "open"]);
        // This one was arranged when the item existed, so it is not wanted.
        assert_eq!(items("menus.file = ['open']\nmenus.version = 2"), ["open"]);
    }

    #[test]
    fn the_shell_can_be_changed() {
        let (settings, _) = Settings::from_text("");
        assert!(settings.shell.is_cmd());
        assert_eq!(settings.shell.arguments_for("dir").join(" "), r#"/s /k "dir""#);
        let text = "[shell]\nprogram = 'C:\\p\\pwsh.exe'\narguments = ['-Command', '{command}']";
        assert!(settings.icons.overlays);
        let (settings, problems) = Settings::from_text(text);
        assert_eq!(problems, []);
        assert!(!settings.shell.is_cmd());
        assert_eq!(settings.shell.arguments_for("ls -r"), ["-Command", "ls -r"]);
        let (_, problems) = Settings::from_text("[shell]\nprogram = 'bash.exe'");
        assert_eq!(problems, [Problem::ShellWithoutCommand]);
    }

    #[test]
    fn mistakes_are_reported() {
        let (settings, problems) = Settings::from_text(
            "[programs]\nemacs = 'x'\n[menus]\nversion = 2\nfile = ['open', 'opne']",
        );
        let expected = [
            Problem::UnknownProgram("emacs".to_string()),
            Problem::UnknownItem("opne".to_string()),
        ];
        assert_eq!(problems, expected);
        // The rest still counts.
        assert_eq!(settings.menu_items(MenuKind::File).len(), 2);
        let (settings, problems) = Settings::from_text("[menu]\nfile = []");
        assert_eq!(settings, Settings::default());
        assert!(matches!(problems.as_slice(), [Problem::Unreadable(_)]));
    }

    #[test]
    fn the_example_changes_nothing_until_edited() {
        for system in [System::Windows, System::Linux] {
            let example = Settings::example(system);
            assert_eq!(Settings::from_text(&example), (Settings::default(), vec![]));
            // With its settings uncommented, it still describes the usual
            // menus.
            let lines = example.lines().map(|line| line.strip_prefix("# ").unwrap_or(line));
            let text = lines.collect::<Vec<_>>().join("\n");
            let (settings, problems) = Settings::from_text(&text);
            assert_eq!(problems, [], "{text}");
            for kind in MenuKind::ALL {
                let usual = kind.usual_items().iter().copied();
                let usual: Vec<&str> = usual.filter(|item| menu::exists_on(item, system)).collect();
                assert_eq!(settings.menu_items(*kind), usual);
            }
            assert!(!settings.commands.is_empty());
        }
    }
}
