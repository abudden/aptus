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
    /// A registry key whose text is a command that starts this program.
    Command { key: &'static str, name: &'static str },
    /// A registry key that gives the path of a library, when the program is in
    /// the library's folder or up to two folders above.
    Above { key: &'static str, name: &'static str },
    /// Any command added to the right-click menu of all files that starts this
    /// program.
    Verb(&'static str),
    /// Any command added to the right-click menus of folders that starts this
    /// program.
    FolderVerb(&'static str),
    /// A shortcut to this program in the Start menu, on the desktop or on the
    /// taskbar.  The name of the shortcut must contain that of the program.
    Shortcut(&'static str),
    /// Inside one of the folders at the top of the system's drive, or of the
    /// folders in those, directly or in a folder of this name.  People unpack
    /// programs without an installer in places like `C:\tools\consoles`.
    Unpacked { folder: &'static str, name: &'static str },
    /// The program that opens a type of file, if it is this one.
    Opens { extension: &'static str, name: &'static str },
}

/// What finding programs needs to know about the computer.
pub trait Lookup {
    fn variable(&self, name: &str) -> Option<String>;
    /// Reads text from the registry, for this user or else for all users.
    fn registry(&self, key: &str, value: &str) -> Option<String>;
    fn exists(&self, path: &str) -> bool;
    fn send_to(&self, part: &str) -> Option<String>;
    /// The commands that programs have added to the right-click menu of all
    /// files.
    fn verbs(&self) -> Vec<String>;
    /// The same for the menus of folders and of their empty space.
    fn folder_verbs(&self) -> Vec<String>;
    /// Where shortcuts lead whose names contain this, in lower case.
    fn shortcuts(&self, part: &str) -> Vec<String>;
    /// The paths of the folders directly inside a folder.
    fn folders(&self, path: &str) -> Vec<String>;
    /// The program that opens a type of file, given with its dot.
    fn opener(&self, extension: &str) -> Option<String>;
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
        // The extension that adds "Edit with Vim" to Explorer's menu.
        Above {
            key: r"SOFTWARE\Classes\CLSID\{51EEE242-AD87-11d3-9C1E-0090278BBD99}\InProcServer32",
            name: "gvim.exe",
        },
        Command { key: r"SOFTWARE\Classes\Applications\gvim.exe\shell\edit\command", name: "gvim.exe" },
        Command { key: r"SOFTWARE\Classes\Applications\gvim.exe\shell\open\command", name: "gvim.exe" },
        Verb("gvim.exe"),
        Opens { extension: ".txt", name: "gvim.exe" },
        Opens { extension: ".vim", name: "gvim.exe" },
        Path(r"C:\Vim\gvim.exe"),
        Path(r"C:\Vim\vim92\gvim.exe"),
        Path(r"C:\Vim\vim91\gvim.exe"),
        Path(r"C:\Vim\vim90\gvim.exe"),
        Path(r"%ProgramFiles%\Vim\vim92\gvim.exe"),
        Path(r"%ProgramFiles%\Vim\vim91\gvim.exe"),
        Path(r"%ProgramFiles%\Vim\vim90\gvim.exe"),
        Path(r"%ProgramFiles(x86)%\Vim\vim82\gvim.exe"),
        Search("gvim.exe"),
    ];
    // Only the desktop application.  The web application has no fixed place, and
    // is started through Windows instead.
    NodusDraw => "nodus-draw", ProgramNodusDraw, [
        // Where its installer records the folder.  Its maker, electron-builder,
        // derives this number from the identifier of the application.
        Registry {
            key: r"SOFTWARE\5bfdd82f-1c7a-5d7c-911a-8061341af079",
            value: "InstallLocation",
            suffix: r"\nodus.exe",
        },
        // The type of file that its installer registers.
        Command { key: r"SOFTWARE\Classes\Drawing\shell\open\command", name: "nodus.exe" },
        Path(r"%LOCALAPPDATA%\Programs\Nodus Draw\nodus.exe"),
        Path(r"%ProgramFiles%\Nodus Draw\nodus.exe"),
        Search("nodus.exe"),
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
        // Cmder sets this for programs started from its own window, so it is
        // usually missing.
        Path(r"%CMDER_ROOT%\Cmder.exe"),
        // Its option "/REGISTER" adds a command for folders.
        FolderVerb("Cmder.exe"),
        Shortcut("Cmder.exe"),
        Path(r"C:\Cmder\Cmder.exe"),
        Path(r"C:\tools\Cmder\Cmder.exe"),
        Path(r"%ProgramFiles%\Cmder\Cmder.exe"),
        Path(r"%USERPROFILE%\Cmder\Cmder.exe"),
        Path(r"%USERPROFILE%\scoop\apps\cmder\current\Cmder.exe"),
        Search("Cmder.exe"),
        Unpacked { folder: "Cmder", name: "Cmder.exe" },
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

/// The program at the start of a command, if it has the right name.
fn program_in(command: &str, name: &str) -> Option<String> {
    let (program, _) = crate::address::split_command(command);
    // A path with spaces should be in quotation marks, but is not always.
    let end = command.to_lowercase().find(&name.to_lowercase()).map(|start| start + name.len());
    let unquoted = || command.get(..end?).map(|path| path.trim_start_matches('"').to_string());
    if is_named(program, name) {
        Some(program.to_string())
    } else {
        unquoted().filter(|path| is_named(path, name))
    }
}

/// Whether a path leads to a file of this name.
fn is_named(path: &str, name: &str) -> bool {
    path.rsplit('\\').next().is_some_and(|last| last.eq_ignore_ascii_case(name))
}

/// The same name in the folder of a file, and in the two folders above.
fn above(file: &str, name: &str) -> Vec<String> {
    let folders =
        std::iter::successors(Some(file), |path| path.rsplit_once('\\').map(|(up, _)| up));
    folders.skip(1).take(3).map(|folder| format!(r"{folder}\{name}")).collect()
}

/// The program that a link from the Windows Store leads to, given the contents
/// of the link.
///
/// The contents are a number for the kind of link, sizes, a version, and then
/// texts that each end with a zero: the package, the program's name in Windows,
/// and its path.
pub fn alias_target(data: &[u8]) -> Option<String> {
    const KIND: u32 = 0x8000_001B;
    const TEXTS_START: usize = 12;
    let kind = u32::from_le_bytes(data.get(..4)?.try_into().ok()?);
    if kind != KIND {
        return None;
    }
    let texts = data.get(TEXTS_START..)?;
    let units: Vec<u16> =
        texts.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    let path = units.split(|unit| *unit == 0).nth(2)?;
    Some(String::from_utf16_lossy(path)).filter(|path| path.contains('\\'))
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
        Place::Command { key, name } => {
            let path = lookup.registry(key, "").and_then(|command| program_in(&command, name));
            check(key.to_string(), path)
        }
        Place::Above { key, name } => {
            let library = lookup.registry(key, "");
            let paths = library.map(|library| above(library.trim_matches('"'), name));
            let paths = paths.unwrap_or_default();
            let path = paths.iter().find(|path| lookup.exists(path)).or(paths.first());
            check(key.to_string(), path.cloned())
        }
        Place::Verb(name) => {
            let path = lookup.verbs().iter().find_map(|command| program_in(command, name));
            check(r"SOFTWARE\Classes\*\shell".to_string(), path)
        }
        Place::FolderVerb(name) => {
            let verbs = lookup.folder_verbs();
            let path = verbs.iter().find_map(|command| program_in(command, name));
            check(r"SOFTWARE\Classes\Directory\shell, …\Background\shell".to_string(), path)
        }
        Place::Shortcut(name) => {
            let part = name.rsplit_once('.').map_or(*name, |(stem, _)| stem).to_lowercase();
            let targets = lookup.shortcuts(&part);
            let path = targets.into_iter().find(|target| is_named(target, name));
            check(format!("*{part}*.lnk"), path)
        }
        Place::Unpacked { folder, name } => {
            let drive = lookup.variable("SystemDrive").unwrap_or_else(|| "C:".to_string());
            let top = lookup.folders(&format!(r"{drive}\"));
            // Look in every top-level folder before going further.
            let inside = top.iter().flat_map(|folder| lookup.folders(folder));
            let mut paths = top.iter().cloned().chain(inside).flat_map(|parent| {
                [format!(r"{parent}\{name}"), format!(r"{parent}\{folder}\{name}")]
            });
            let path = paths.find(|path| lookup.exists(path));
            check(format!(r"{drive}\*\{folder}\{name}, {drive}\*\*\{folder}\{name}"), path)
        }
        Place::Opens { extension, name } => {
            let path = lookup.opener(extension).filter(|path| is_named(path, name));
            check(format!("*{extension}"), path)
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
        verbs: Vec<&'static str>,
        opener: Option<&'static str>,
        folder_verbs: Vec<&'static str>,
        shortcuts: Vec<&'static str>,
        folders: Vec<&'static str>,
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

        fn verbs(&self) -> Vec<String> {
            self.verbs.iter().map(|command| command.to_string()).collect()
        }

        fn folder_verbs(&self) -> Vec<String> {
            self.folder_verbs.iter().map(|command| command.to_string()).collect()
        }

        fn shortcuts(&self, part: &str) -> Vec<String> {
            assert_eq!(part, part.to_lowercase());
            self.shortcuts.iter().map(|target| target.to_string()).collect()
        }

        fn folders(&self, path: &str) -> Vec<String> {
            let is_inside = |folder: &&&str| {
                folder.rsplit_once('\\').is_some_and(|(up, _)| up == path.trim_end_matches('\\'))
            };
            self.folders.iter().filter(is_inside).map(|folder| folder.to_string()).collect()
        }

        fn opener(&self, _extension: &str) -> Option<String> {
            self.opener.map(str::to_string)
        }
    }

    #[test]
    fn the_registry_is_tried_before_the_usual_folders() {
        let computer = Computer {
            variables: vec![("ProgramFiles", r"C:\Program Files")],
            registry: vec![(r"SOFTWARE\7-Zip|Path64", r"D:\Tools\7-Zip\")],
            files: vec![r"D:\Tools\7-Zip\7zG.exe", r"C:\Program Files\7-Zip\7zG.exe"],
            ..Computer::default()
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
    fn links_from_the_store_are_followed() {
        let link = |kind: u32, texts: &str| {
            let mut data = kind.to_le_bytes().to_vec();
            data.extend([0; 8]);
            data.extend(texts.encode_utf16().flat_map(u16::to_le_bytes));
            data
        };
        let texts = "Terminal_8we\0Terminal_8we!App\0C:\\Program Files\\wt.exe\00\0";
        let found = alias_target(&link(0x8000_001B, texts));
        assert_eq!(found.as_deref(), Some(r"C:\Program Files\wt.exe"));
        // Another kind of link, and damaged ones.
        assert_eq!(alias_target(&link(0xA000_0003, texts)), None);
        assert_eq!(alias_target(&link(0x8000_001B, "a\0b")), None);
        assert_eq!(alias_target(&[1, 2]), None);
    }

    #[test]
    fn vim_is_found_by_any_of_its_registrations() {
        const FILE: &str = r"E:\my vim\gvim.exe";
        let library =
            r"SOFTWARE\Classes\CLSID\{51EEE242-AD87-11d3-9C1E-0090278BBD99}\InProcServer32|";
        let application = r"SOFTWARE\Classes\Applications\gvim.exe\shell\edit\command|";
        let blank = || Computer { files: vec![FILE], ..Computer::default() };
        let computers = [
            Computer { registry: vec![(library, r"E:\my vim\gvimext.dll")], ..blank() },
            Computer { registry: vec![(library, r"E:\my vim\a\b\gvimext.dll")], ..blank() },
            Computer { registry: vec![(application, r#""E:\my vim\gvim.exe" "%1""#)], ..blank() },
            Computer { verbs: vec!["x.exe", r#"E:\my vim\gvim.exe "%1""#], ..blank() },
            Computer { opener: Some(FILE), ..blank() },
        ];
        for computer in computers {
            assert_eq!(find(Program::Vim, None, &computer).path.as_deref(), Some(FILE));
        }
        let other = Computer { opener: Some(r"C:\notepad.exe"), ..blank() };
        assert_eq!(find(Program::Vim, None, &other).path, None);
    }

    #[test]
    fn cmder_is_found_however_aptus_was_started() {
        const FILE: &str = r"C:\applications\utilities\cmder\Cmder.exe";
        // Names of files are the same in upper and lower case on Windows, but
        // not in this imaginary computer.
        const IN_FOLDER: &str = r"C:\applications\utilities\Cmder\Cmder.exe";
        let blank = || Computer { files: vec![FILE], ..Computer::default() };
        let command = r#""C:\applications\utilities\cmder\Cmder.exe" "%V""#;
        let computers = [
            Computer {
                variables: vec![("CMDER_ROOT", r"C:\applications\utilities\cmder")],
                ..blank()
            },
            Computer { folder_verbs: vec!["x.exe", command], ..blank() },
            Computer { shortcuts: vec![r"C:\Cmder help.txt", FILE], ..blank() },
        ];
        for computer in computers {
            assert_eq!(find(Program::Cmder, None, &computer).path.as_deref(), Some(FILE));
        }
        let computer = Computer {
            folders: vec![r"C:\Windows", r"C:\applications", r"C:\applications\utilities"],
            files: vec![IN_FOLDER],
            ..Computer::default()
        };
        assert_eq!(find(Program::Cmder, None, &computer).path.as_deref(), Some(IN_FOLDER));
        let computer = Computer {
            folders: vec![r"C:\cmder_mini"],
            files: vec![r"C:\cmder_mini\Cmder.exe"],
            ..Computer::default()
        };
        assert!(find(Program::Cmder, None, &computer).path.is_some());
        assert_eq!(find(Program::Cmder, None, &blank()).path, None);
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
