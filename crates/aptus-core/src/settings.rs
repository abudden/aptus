//! The contents of `aptus.toml`: settings that the user edits.

use crate::menu::{self, MenuKind};
use crate::programs::Program;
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
}

/// The items of each menu, in order.  `None` keeps the usual ones.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Menus {
    pub file: Option<Vec<String>>,
    pub folder: Option<Vec<String>>,
    pub background: Option<Vec<String>>,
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
        let program = self.program().to_lowercase();
        let name = program.rsplit(['\\', '/']).next().unwrap_or_default();
        matches!(name, "cmd" | "cmd.exe")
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
        let settings: Settings = match toml::from_str(text) {
            Ok(settings) => settings,
            Err(error) => {
                return (Settings::default(), vec![Problem::Unreadable(error.to_string())]);
            }
        };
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
    pub fn example() -> String {
        // The text of the file is documentation, so unlike the rest of the
        // user interface it is a file of its own, for each language.
        let mut text = include_str!("../locales/en-GB.aptus.toml").to_string();
        for kind in MenuKind::ALL {
            let mut list = String::from("[\n");
            for line in kind.usual_items().split(|item| *item == "-") {
                let items: Vec<String> = line.iter().map(|item| format!("\"{item}\"")).collect();
                list.push_str(&format!("#     {}, \"-\",\n", items.join(", ")));
            }
            let list = format!("{}\n# ]", list.trim_end_matches(", \"-\",\n"));
            text = text.replace(&format!("<{}>", kind.id()), &list);
        }
        text
    }
}

fn usual(kind: MenuKind) -> Vec<String> {
    kind.usual_items().iter().map(|item| item.to_string()).collect()
}

impl CustomCommand {
    /// The arguments with the placeholders filled in.
    pub fn arguments_for(&self, folder: &str, paths: &[String]) -> Vec<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_complete_file() {
        let text = r#"
            [programs]
            vim = 'D:\vim\gvim.exe'
            [menus]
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
        let (settings, problems) =
            Settings::from_text("[programs]\nemacs = 'x'\n[menus]\nfile = ['open', 'opne']");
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
        let example = Settings::example();
        assert_eq!(Settings::from_text(&example), (Settings::default(), vec![]));
        // With its settings uncommented, it still describes the usual menus.
        let lines = example.lines().map(|line| line.strip_prefix("# ").unwrap_or(line));
        let text = lines.collect::<Vec<_>>().join("\n");
        let (settings, problems) = Settings::from_text(&text);
        assert_eq!(problems, [], "{text}");
        for kind in MenuKind::ALL {
            assert_eq!(settings.menu_items(*kind), kind.usual_items());
        }
        assert!(!settings.commands.is_empty());
    }
}
