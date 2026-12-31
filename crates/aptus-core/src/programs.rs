//! Finding the other programs that menu commands start.
//!
//! Each program has a list of places to look, in order.  Looking is done
//! through [`Lookup`], so that the tests can describe a computer rather than
//! depend on this one.

use crate::i18n::Text;

/// Somewhere that a program might be.  Names between `%` signs are
/// environment variables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A path.
    Path(&'static str),
    /// A path stored in the registry, with something added to the end.
    Registry { key: &'static str, value: &'static str, suffix: &'static str },
    /// The registry's list of installed programs, by file name.
    AppPath(&'static str),
    /// Each folder in the `PATH` variable, by file name.
    Search(&'static str),
    /// An entry in Windows' "Send to" menu whose name contains this.
    SendTo(&'static str),
}

/// What finding programs needs to know about the computer.
pub trait Lookup {
    fn variable(&self, name: &str) -> Option<String>;
    /// Reads text from the registry, for this user or else for all users.
    fn registry(&self, key: &str, value: &str) -> Option<String>;
    fn exists(&self, path: &str) -> bool;
    fn send_to(&self, part: &str) -> Option<String>;
}

macro_rules! define_programs {
    ($($name:ident => $id:literal, $text:ident, [$($place:expr),* $(,)?];)*) => {
        /// A program that Aptus can start.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Program { $($name,)* }

        impl Program {
            pub const ALL: &'static [Program] = &[$(Program::$name,)*];

            /// The name used in `aptus.toml`.
            pub fn id(self) -> &'static str {
                match self { $(Program::$name => $id,)* }
            }

            pub fn text(self) -> Text {
                match self { $(Program::$name => Text::$text,)* }
            }

            fn places(self) -> &'static [Place] {
                use Place::*;
                match self { $(Program::$name => &[$($place),*],)* }
            }
        }
    };
}

define_programs! {
    Vim => "vim", ProgramVim, [
        Registry { key: r"SOFTWARE\Vim\Gvim", value: "path", suffix: "" },
        AppPath("gvim.exe"),
        Path(r"%ProgramFiles%\Vim\vim92\gvim.exe"),
        Path(r"%ProgramFiles%\Vim\vim91\gvim.exe"),
        Path(r"%ProgramFiles%\Vim\vim90\gvim.exe"),
        Path(r"%ProgramFiles(x86)%\Vim\vim82\gvim.exe"),
        Search("gvim.exe"),
    ];
    SevenZip => "7-zip", ProgramSevenZip, [
        Registry { key: r"SOFTWARE\7-Zip", value: "Path64", suffix: r"\7zG.exe" },
        Registry { key: r"SOFTWARE\7-Zip", value: "Path", suffix: r"\7zG.exe" },
        Path(r"%ProgramFiles%\7-Zip\7zG.exe"),
        Path(r"%ProgramFiles(x86)%\7-Zip\7zG.exe"),
    ];
    BeyondCompare => "beyond-compare", ProgramBeyondCompare, [
        Registry {
            key: r"SOFTWARE\Scooter Software\Beyond Compare",
            value: "ExePath",
            suffix: "",
        },
        AppPath("BCompare.exe"),
        Path(r"%ProgramFiles%\Beyond Compare 5\BCompare.exe"),
        Path(r"%ProgramFiles%\Beyond Compare 4\BCompare.exe"),
        Path(r"%ProgramFiles(x86)%\Beyond Compare 4\BCompare.exe"),
        Path(r"%LOCALAPPDATA%\Programs\Beyond Compare 5\BCompare.exe"),
        Search("BCompare.exe"),
    ];
    Cmder => "cmder", ProgramCmder, [
        Path(r"%CMDER_ROOT%\Cmder.exe"),
        Path(r"C:\Cmder\Cmder.exe"),
        Path(r"C:\tools\Cmder\Cmder.exe"),
        Path(r"%ProgramFiles%\Cmder\Cmder.exe"),
        Path(r"%USERPROFILE%\Cmder\Cmder.exe"),
        Path(r"%USERPROFILE%\scoop\apps\cmder\current\Cmder.exe"),
        Search("Cmder.exe"),
    ];
    Cygwin => "cygwin", ProgramCygwin, [
        Registry { key: r"SOFTWARE\Cygwin\setup", value: "rootdir", suffix: r"\bin\mintty.exe" },
        Path(r"C:\cygwin64\bin\mintty.exe"),
        Path(r"C:\cygwin\bin\mintty.exe"),
    ];
    Terminal => "terminal", ProgramTerminal, [
        Path(r"%LOCALAPPDATA%\Microsoft\WindowsApps\wt.exe"),
        Search("wt.exe"),
    ];
    PowerShell => "powershell", ProgramPowerShell, [
        Path(r"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"),
        Search("powershell.exe"),
    ];
    HgWorkbench => "hg-workbench", ProgramHgWorkbench, [
        Registry { key: r"SOFTWARE\TortoiseHg", value: "", suffix: r"\thgw.exe" },
        Path(r"%ProgramFiles%\TortoiseHg\thgw.exe"),
        Search("thgw.exe"),
    ];
    Bluetooth => "bluetooth", ProgramBluetooth, [
        SendTo("bluetooth"),
    ];
}

impl Program {
    pub fn from_id(id: &str) -> Option<Program> {
        Program::ALL.iter().copied().find(|program| program.id() == id)
    }
}

/// The result of looking for one program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    pub program: Program,
    pub path: Option<String>,
    /// Everywhere that was tried without success, for the user to read.
    pub tried: Vec<String>,
}

/// Replaces `%NAME%` with the value of that environment variable, or returns
/// `None` if there is no such variable.
fn expand(text: &str, lookup: &dyn Lookup) -> Option<String> {
    let mut result = String::new();
    for (index, part) in text.split('%').enumerate() {
        // Every second part is between two `%` signs.
        if (index % 2) == 1 {
            result.push_str(&lookup.variable(part)?);
        } else {
            result.push_str(part);
        }
    }
    Some(result)
}

/// Looks for a program.  A path chosen by the user is the only one tried.
pub fn find(program: Program, chosen: Option<&str>, lookup: &dyn Lookup) -> Search {
    let mut tried = Vec::new();
    let mut check = |description: String, path: Option<String>| -> Option<String> {
        let path = path.map(|path| path.trim_matches('"').to_string());
        if let Some(path) = path.as_ref().filter(|path| lookup.exists(path)) {
            return Some(path.clone());
        }
        // Say where the registry pointed as well as which entry was read.
        tried.push(match path.filter(|path| *path != description) {
            Some(path) => format!("{description} → {path}"),
            None => description,
        });
        None
    };
    if let Some(chosen) = chosen {
        let path = expand(chosen, lookup);
        let path = check(chosen.to_string(), path);
        return Search { program, path, tried };
    }
    let path = program.places().iter().find_map(|place| match place {
        Place::Path(path) => check(path.to_string(), expand(path, lookup)),
        Place::Registry { key, value, suffix } => {
            let found = lookup.registry(key, value);
            let path = found.map(|start| format!("{}{suffix}", start.trim_end_matches('\\')));
            check(format!(r"{key}\{value}").trim_end_matches('\\').to_string(), path)
        }
        Place::AppPath(name) => {
            let key = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{name}");
            let path = lookup.registry(&key, "");
            check(key, path)
        }
        Place::Search(name) => {
            let folders = lookup.variable("PATH").unwrap_or_default();
            let path = folders
                .split(';')
                .map(|folder| folder.trim().trim_matches('"').trim_end_matches('\\'))
                .filter(|folder| !folder.is_empty())
                .map(|folder| format!(r"{folder}\{name}"))
                .find(|path| lookup.exists(path));
            check(format!(r"%PATH%\{name}"), path)
        }
        Place::SendTo(part) => {
            let path = lookup.send_to(part);
            check(format!(r"%APPDATA%\Microsoft\Windows\SendTo\*{part}*"), path)
        }
    });
    Search { program, path, tried }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An imaginary computer.
    #[derive(Default)]
    struct Computer {
        variables: Vec<(&'static str, &'static str)>,
        registry: Vec<(&'static str, &'static str)>,
        files: Vec<&'static str>,
    }

    impl Lookup for Computer {
        fn variable(&self, name: &str) -> Option<String> {
            self.variables.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string())
        }

        fn registry(&self, key: &str, value: &str) -> Option<String> {
            let wanted = format!("{key}|{value}");
            self.registry.iter().find(|(key, _)| *key == wanted).map(|(_, value)| value.to_string())
        }

        fn exists(&self, path: &str) -> bool {
            self.files.contains(&path)
        }

        fn send_to(&self, _part: &str) -> Option<String> {
            None
        }
    }

    #[test]
    fn the_registry_is_tried_before_the_usual_folders() {
        let computer = Computer {
            variables: vec![("ProgramFiles", r"C:\Program Files")],
            registry: vec![(r"SOFTWARE\7-Zip|Path64", r"D:\Tools\7-Zip\")],
            files: vec![r"D:\Tools\7-Zip\7zG.exe", r"C:\Program Files\7-Zip\7zG.exe"],
        };
        let found = find(Program::SevenZip, None, &computer);
        assert_eq!(found.path.as_deref(), Some(r"D:\Tools\7-Zip\7zG.exe"));
        // The registry may be out of date.
        let computer = Computer { files: vec![r"C:\Program Files\7-Zip\7zG.exe"], ..computer };
        let found = find(Program::SevenZip, None, &computer);
        assert_eq!(found.path.as_deref(), Some(r"C:\Program Files\7-Zip\7zG.exe"));
        assert_eq!(found.tried[0], r"SOFTWARE\7-Zip\Path64 → D:\Tools\7-Zip\7zG.exe");
    }

    #[test]
    fn path_is_searched() {
        let computer = Computer {
            variables: vec![("PATH", r#"C:\Windows;;"D:\My tools\""#)],
            files: vec![r"D:\My tools\Cmder.exe"],
            ..Computer::default()
        };
        let found = find(Program::Cmder, None, &computer);
        assert_eq!(found.path.as_deref(), Some(r"D:\My tools\Cmder.exe"));
        // Folders named by variables that do not exist are skipped.
        assert!(found.tried.contains(&r"%CMDER_ROOT%\Cmder.exe".to_string()));
    }

    #[test]
    fn a_chosen_path_is_the_only_one_tried() {
        let computer = Computer {
            variables: vec![("TOOLS", r"D:\Tools")],
            files: vec![r"D:\Tools\vim.exe", r"C:\cygwin64\bin\mintty.exe"],
            ..Computer::default()
        };
        let found = find(Program::Vim, Some(r"%TOOLS%\vim.exe"), &computer);
        assert_eq!(found.path.as_deref(), Some(r"D:\Tools\vim.exe"));
        let found = find(Program::Cygwin, Some(r"C:\wrong.exe"), &computer);
        assert_eq!((found.path, found.tried), (None, vec![r"C:\wrong.exe".to_string()]));
    }

    #[test]
    fn identifiers_are_unique_and_every_program_has_somewhere_to_look() {
        for program in Program::ALL {
            assert_eq!(Program::from_id(program.id()), Some(*program));
            assert!(!program.places().is_empty());
        }
    }
}
