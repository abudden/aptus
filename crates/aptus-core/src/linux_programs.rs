//! Finding the programs that menu commands start on Linux, and running things
//! in a terminal.
//!
//! Programs are normally in the folders listed in `PATH`, so this is much
//! simpler than [`crate::programs`], which does the same for Windows.

use crate::linux_apps::{Application, Applications};
use crate::nodus_draw;
use crate::programs::Program;

/// The programs that Linux has commands for.
pub const PROGRAMS: &[Program] = &[
    Program::Vim,
    Program::NodusDraw,
    Program::BeyondCompare,
    Program::Terminal,
    Program::HgWorkbench,
];

/// How to start a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    /// By its path.
    Path(String),
    /// By its path, in a terminal as it has no window of its own.
    InTerminal(String),
    /// Through its desktop entry, by its id.  Web applications have only that.
    Application(String),
}

/// The result of looking for one program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    pub program: Program,
    pub start: Option<Start>,
    /// Everywhere that was tried without success, for the user to read.
    pub tried: Vec<String>,
}

/// What finding programs needs to know about the computer.
pub trait Lookup {
    fn variable(&self, name: &str) -> Option<String>;
    /// Whether a path leads to a file that can be run.
    fn is_program(&self, path: &str) -> bool;
    /// Where a link leads in the end, or the same path if it is not a link.
    fn target(&self, path: &str) -> String;
    /// The names in a folder.
    fn names(&self, folder: &str) -> Vec<String>;
}

/// Terminals to look for, if the system does not say which it prefers.  Those
/// that belong to a desktop come first.
const TERMINALS: &[&str] = &[
    "xfce4-terminal",
    "mate-terminal",
    "gnome-terminal",
    "ptyxis",
    "kgx",
    "konsole",
    "tilix",
    "terminator",
    "alacritty",
    "kitty",
    "foot",
    "wezterm",
    "lxterminal",
    "qterminal",
    "xterm",
];

/// Versions of Vim without a window of their own.
const VIMS_IN_TERMINALS: &[&str] = &["vim", "nvim", "vi"];

/// Finds a program by name as a shell would, and then in the two folders for
/// the user's own programs, which desktops often leave out of `PATH`.
pub fn search(name: &str, lookup: &dyn Lookup) -> Option<String> {
    if name.contains('/') {
        return Some(name.to_string()).filter(|path| lookup.is_program(path));
    }
    let path = lookup.variable("PATH").unwrap_or_default();
    let home = lookup.variable("HOME").unwrap_or_default();
    let own = [format!("{home}/.local/bin"), format!("{home}/bin")];
    path.split(':')
        .filter(|folder| folder.starts_with('/'))
        .map(str::to_string)
        .chain(own)
        .map(|folder| format!("{}/{name}", folder.trim_end_matches('/')))
        .find(|path| lookup.is_program(path))
}

/// Replaces `~` at the start of a path that the user wrote.
pub fn expand(path: &str, lookup: &dyn Lookup) -> String {
    match path.strip_prefix("~/") {
        Some(rest) => format!("{}/{rest}", lookup.variable("HOME").unwrap_or_default()),
        None => path.to_string(),
    }
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Looks for a program.  One chosen by the user is the only one tried.
pub fn find(
    program: Program,
    chosen: Option<&str>,
    applications: &Applications,
    lookup: &dyn Lookup,
) -> Search {
    let mut tried = Vec::new();
    let start = |path: String| {
        if (program == Program::Vim) && VIMS_IN_TERMINALS.contains(&name_of(&path)) {
            Start::InTerminal(path)
        } else {
            Start::Path(path)
        }
    };
    if let Some(chosen) = chosen {
        let path = search(&expand(chosen, lookup), lookup);
        if path.is_none() {
            tried.push(chosen.to_string());
        }
        return Search { program, start: path.map(start), tried };
    }
    let mut named = |names: &[&str]| {
        let found = names.iter().find_map(|name| search(name, lookup));
        if found.is_none() {
            tried.extend(names.iter().map(|name| format!("$PATH: {name}")));
        }
        found.map(start)
    };
    let start = match program {
        Program::Vim => named(&["gvim", "vim", "nvim"]),
        Program::BeyondCompare => named(&["bcompare"]),
        Program::HgWorkbench => named(&["thg"]),
        Program::Terminal => {
            let preferred = lookup.variable("TERMINAL").filter(|name| !name.is_empty());
            let first = [preferred.as_deref(), Some("x-terminal-emulator")];
            let names: Vec<&str> =
                first.into_iter().flatten().chain(TERMINALS.iter().copied()).collect();
            named(&names)
        }
        Program::NodusDraw => nodus_draw_start(applications, lookup, &mut tried),
        _ => None,
    };
    Search { program, start, tried }
}

/// Nodus Draw can be a package, a single file (an AppImage) in any folder, or a
/// web application, for which a browser writes a desktop entry.
fn nodus_draw_start(
    applications: &Applications,
    lookup: &dyn Lookup,
    tried: &mut Vec<String>,
) -> Option<Start> {
    const PACKAGE: &str = "/opt/Nodus Draw/nodus";
    if lookup.is_program(PACKAGE) {
        return Some(Start::Path(PACKAGE.to_string()));
    }
    tried.push(PACKAGE.to_string());
    let home = lookup.variable("HOME").unwrap_or_default();
    for folder in ["Applications", "AppImages", ".local/bin", "bin", "Downloads", "Desktop"] {
        let folder = format!("{home}/{folder}");
        let is_wanted =
            |name: &String| name.starts_with("Nodus-Draw-") && name.ends_with(".AppImage");
        let names = lookup.names(&folder).into_iter().filter(is_wanted);
        let mut paths: Vec<String> = names
            .map(|name| format!("{folder}/{name}"))
            .filter(|path| lookup.is_program(path))
            .collect();
        // Their names contain the version, so the newest is the last.
        paths.sort_by_key(|path| crate::file_list::natural_key(path));
        if let Some(path) = paths.pop() {
            return Some(Start::Path(path));
        }
        tried.push(format!("{folder}/Nodus-Draw-*.AppImage"));
    }
    let is_nodus = |application: &&Application| {
        nodus_draw::is_named(&application.name) && application.accepts_files()
    };
    let found = applications.all().find(is_nodus);
    if found.is_none() {
        tried.push(format!("*.desktop: {}", nodus_draw::NAME));
    }
    found.map(|application| Start::Application(application.id.clone()))
}

// ----- Terminals -----

/// Which terminal a path really leads to.  Debian has a general name for the
/// one that the user prefers, which can lead to a script that imitates an old
/// terminal.
fn kind_of_terminal(path: &str, lookup: &dyn Lookup) -> String {
    let target = lookup.target(path);
    let name = name_of(&target);
    name.strip_suffix(".wrapper").unwrap_or(name).to_string()
}

/// The command that opens a terminal in a folder, and runs something in it
/// unless `command` is empty.  The folder must also be the current folder of
/// the new process, which is all that most terminals need.
pub fn in_terminal(
    terminal: &str,
    folder: &str,
    command: &[String],
    lookup: &dyn Lookup,
) -> Vec<String> {
    let kind = kind_of_terminal(terminal, lookup);
    // Start the terminal itself rather than a script that imitates another, as
    // those do not pass on every argument.
    let direct = lookup.target(terminal);
    let program = match direct.strip_suffix(".wrapper") {
        Some(real) if lookup.is_program(real) => real.to_string(),
        _ => terminal.to_string(),
    };
    let strings =
        |texts: &[&str]| -> Vec<String> { texts.iter().map(|text| text.to_string()).collect() };
    let mut result = vec![program];
    // These keep one process for all their windows, which has a current folder
    // of its own.
    result.extend(match kind.as_str() {
        "ptyxis" => strings(&["--new-window", "--working-directory", folder]),
        "kgx" | "gnome-console" | "tilix" => strings(&["--working-directory", folder]),
        "wezterm" => strings(&["start", "--cwd", folder]),
        _ => Vec::new(),
    });
    if !command.is_empty() {
        result.extend(match kind.as_str() {
            "gnome-terminal" | "ptyxis" | "kgx" | "gnome-console" | "wezterm" => strings(&["--"]),
            "xfce4-terminal" | "mate-terminal" | "terminator" => strings(&["-x"]),
            "kitty" | "foot" => Vec::new(),
            // Every other terminal copies this from the oldest of them.
            _ => strings(&["-e"]),
        });
        result.extend(command.iter().cloned());
    }
    result
}

// ----- Commands in the address box -----

/// Puts quotation marks round some text if it needs them, so that a shell takes it literally.
pub fn quote(text: &str) -> String {
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "/._-+,:@%".contains(letter);
    if (!text.is_empty()) && text.chars().all(is_plain) {
        return text.to_string();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// What to run in a terminal for a typed command.  A new shell follows, so that
/// the window stays open and the results can be read.
pub fn shell_command(shell: &str, command: &str) -> Vec<String> {
    // On a line of its own, a comment at the end of the command does no harm.
    let text = format!("{command}\nexec {}", quote(shell));
    // `-i` reads the user's own settings, which define shorter names for
    // commands.
    vec![shell.to_string(), "-i".to_string(), "-c".to_string(), text]
}

/// Whether a command starts a program with a window of its own, which needs no
/// terminal.
pub fn has_window(command: &str, applications: &Applications) -> bool {
    /// With these, the command does more than start one program.
    const SPECIAL: &str = "|&;<>\n`(";
    let name = name_of(crate::address::split_command(command).0);
    let is_it = |application: &Application| {
        (application.program() == name) && (!application.needs_terminal)
    };
    // Many entries start a program through one of these, which have no windows.
    let is_general = ["env", "sh", "bash", "python3", "java", "flatpak", "snap"].contains(&name);
    (!is_general) && (!command.contains(|c| SPECIAL.contains(c))) && applications.all().any(is_it)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Computer {
        programs: Vec<&'static str>,
        links: Vec<(&'static str, &'static str)>,
        terminal: Option<&'static str>,
    }

    impl Lookup for Computer {
        fn variable(&self, name: &str) -> Option<String> {
            match name {
                "PATH" => Some("/usr/bin:relative:/bin/".to_string()),
                "HOME" => Some("/home/me".to_string()),
                "TERMINAL" => self.terminal.map(str::to_string),
                _ => None,
            }
        }

        fn is_program(&self, path: &str) -> bool {
            self.programs.contains(&path)
        }

        fn target(&self, path: &str) -> String {
            let link = self.links.iter().find(|(link, _)| *link == path);
            link.map_or(path, |(_, target)| target).to_string()
        }

        fn names(&self, folder: &str) -> Vec<String> {
            let inside = |path: &&str| {
                let (up, name) = path.rsplit_once('/')?;
                (up == folder).then(|| name.to_string())
            };
            self.programs.iter().filter_map(inside).collect()
        }
    }

    fn start_of(
        program: Program,
        chosen: Option<&str>,
        programs: &[&'static str],
    ) -> Option<Start> {
        let computer = Computer { programs: programs.to_vec(), ..Computer::default() };
        find(program, chosen, &Applications::default(), &computer).start
    }

    #[test]
    fn vim_with_a_window_is_preferred() {
        let path = |path: &str| Some(Start::Path(path.to_string()));
        let in_terminal = |path: &str| Some(Start::InTerminal(path.to_string()));
        let both = ["/usr/bin/vim", "/bin/gvim"];
        assert_eq!(start_of(Program::Vim, None, &both), path("/bin/gvim"));
        assert_eq!(start_of(Program::Vim, None, &both[..1]), in_terminal("/usr/bin/vim"));
        assert_eq!(start_of(Program::Vim, Some("vim"), &both), in_terminal("/usr/bin/vim"));
        let own = ["/home/me/x/gvim"];
        assert_eq!(start_of(Program::Vim, Some("~/x/gvim"), &own), path("/home/me/x/gvim"));
        assert_eq!(start_of(Program::Vim, Some("/missing"), &both), None);
        assert_eq!(start_of(Program::Vim, None, &["relative/gvim"]), None);
    }

    #[test]
    fn nodus_draw_is_found_however_it_was_installed() {
        let old = "/home/me/Applications/Nodus-Draw-1.9.0-linux-x86_64.AppImage";
        let new = "/home/me/Applications/Nodus-Draw-1.10.0-linux-x86_64.AppImage";
        assert_eq!(
            start_of(Program::NodusDraw, None, &[new, old]),
            Some(Start::Path(new.to_string()))
        );
        let package = "/opt/Nodus Draw/nodus";
        assert_eq!(
            start_of(Program::NodusDraw, None, &[old, package]),
            Some(Start::Path(package.to_string()))
        );
        // A browser only adds "%U" if it lets the web application open files.
        for (exec, is_found) in [("chrome --app-id=x %U", true), ("chrome --app-id=x", false)] {
            let text = format!("[Desktop Entry]\nType=Application\nName=Nodus Draw\nExec={exec}");
            let mut applications = Applications::default();
            applications.add(
                Application::read("chrome-x.desktop", "/x", &text, "C", &|_| true)
                    .expect("it is valid"),
            );
            let found = find(Program::NodusDraw, None, &applications, &Computer::default());
            let expected = Start::Application("chrome-x.desktop".to_string());
            assert_eq!(found.start, is_found.then_some(expected));
        }
    }

    #[test]
    fn the_preferred_terminal_is_found() {
        let programs = ["/usr/bin/xterm", "/usr/bin/x-terminal-emulator", "/usr/bin/kitty"];
        let mut computer = Computer { programs: programs.to_vec(), ..Computer::default() };
        let found = |computer: &Computer| {
            find(Program::Terminal, None, &Applications::default(), computer).start
        };
        assert_eq!(found(&computer), Some(Start::Path(programs[1].to_string())));
        computer.terminal = Some("kitty");
        assert_eq!(found(&computer), Some(Start::Path(programs[2].to_string())));
    }

    #[test]
    fn terminals_are_told_what_to_run() {
        let general = "/usr/bin/x-terminal-emulator";
        let computer = Computer {
            programs: vec!["/usr/bin/gnome-terminal"],
            links: vec![(general, "/usr/bin/gnome-terminal.wrapper")],
            ..Computer::default()
        };
        let command = ["vim".to_string(), "a b".to_string()];
        let run = |terminal: &str| in_terminal(terminal, "/x", &command, &computer);
        assert_eq!(run(general), ["/usr/bin/gnome-terminal", "--", "vim", "a b"]);
        assert_eq!(run("/usr/bin/xfce4-terminal"), ["/usr/bin/xfce4-terminal", "-x", "vim", "a b"]);
        assert_eq!(run("/usr/bin/xterm"), ["/usr/bin/xterm", "-e", "vim", "a b"]);
        assert_eq!(run("/usr/bin/foot"), ["/usr/bin/foot", "vim", "a b"]);
        assert_eq!(in_terminal(general, "/x", &[], &computer), ["/usr/bin/gnome-terminal"]);
        let kgx = in_terminal("/usr/bin/kgx", "/x", &[], &computer);
        assert_eq!(kgx, ["/usr/bin/kgx", "--working-directory", "/x"]);
    }

    #[test]
    fn commands_keep_their_window_open() {
        let arguments = shell_command("/bin/it's", "ls # all");
        assert_eq!(arguments[3], "ls # all\nexec '/bin/it'\\''s'");
    }

    #[test]
    fn programs_with_windows_need_no_terminal() {
        let mut applications = Applications::default();
        for (id, exec) in [("a", "/usr/bin/gedit %U"), ("b", "env X=1 other")] {
            let text = format!("[Desktop Entry]\nType=Application\nName=a\nExec={exec}");
            applications
                .add(Application::read(id, "/x", &text, "C", &|_| true).expect("it is valid"));
        }
        assert!(has_window("gedit 'a b.txt'", &applications));
        assert!(has_window("/usr/bin/gedit", &applications));
        for other in ["gedit | less", "env", "ls", "gedit a && ls"] {
            assert!(!has_window(other, &applications), "{other}");
        }
    }
}
