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

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Where programs are, for those not found automatically.
    pub programs: BTreeMap<String, String>,
    pub menus: Menus,
    pub commands: BTreeMap<String, CustomCommand>,
}

/// Something wrong with the file.  Each part names what the user wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The file could not be understood, for the reason given.
    Unreadable(String),
    UnknownProgram(String),
    UnknownItem(String),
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
        (settings, problems)
    }

    /// The items of a menu, as they are named in the file.
    pub fn menu_items(&self, kind: MenuKind) -> Vec<String> {
        let chosen = match kind {
            MenuKind::File => &self.menus.file,
            MenuKind::Folder => &self.menus.folder,
            MenuKind::Background => &self.menus.background,
        };
        chosen
            .clone()
            .unwrap_or_else(|| kind.usual_items().iter().map(|item| item.to_string()).collect())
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
