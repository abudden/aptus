//! The programs installed on a Linux desktop, and the types of file that each
//! can open.
//!
//! Every program has a small text file, called a desktop entry.  Others say
//! which program the user prefers for each type of file.  The forms of both are
//! standards of freedesktop.org, so this works on every desktop:
//! <https://specifications.freedesktop.org/desktop-entry-spec/latest/> and
//! <https://specifications.freedesktop.org/mime-apps-spec/latest/>.

use crate::linux_files;
use std::collections::{BTreeMap, HashMap, HashSet};

/// A program with a desktop entry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Application {
    /// The name of its entry, such as `org.gnome.gedit.desktop`.
    pub id: String,
    /// The name for menus, in the user's language.
    pub name: String,
    /// A name from the icon theme, or a path.
    pub icon: String,
    /// What to run, with places for the files marked.
    pub arguments: Vec<String>,
    /// Where its entry is.
    pub file: String,
    /// The folder to start it in, if it insists on one.
    pub folder: Option<String>,
    /// Whether it has no window of its own.
    pub needs_terminal: bool,
    /// Whether menus of programs leave it out.  It can still open files.
    pub is_hidden: bool,
    /// The types of file that it says it can open.
    pub types: Vec<String>,
}

/// The codes in a command that stand for files.
const FILE_CODES: &[&str] = &["%f", "%F", "%u", "%U"];

/// Replaces the codes that stand for letters which would be awkward to write
/// in an entry.
fn unescape(text: &str) -> String {
    let mut result = String::new();
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        if letter != '\\' {
            result.push(letter);
            continue;
        }
        match letters.next() {
            Some('s') => result.push(' '),
            Some('n') => result.push('\n'),
            Some('t') => result.push('\t'),
            Some('r') => result.push('\r'),
            Some('\\') => result.push('\\'),
            Some(other) => result.extend(['\\', other]),
            None => result.push('\\'),
        }
    }
    result
}

/// Splits the command of an entry into arguments.
fn split_arguments(command: &str) -> Vec<String> {
    let mut result = Vec::new();
    // `None` between arguments, as an argument can be empty.
    let mut current: Option<String> = None;
    let mut is_quoted = false;
    let mut letters = command.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '"' => {
                is_quoted = !is_quoted;
                current.get_or_insert_default();
            }
            '\\' => current.get_or_insert_default().extend(letters.next()),
            ' ' | '\t' | '\n' if !is_quoted => result.extend(current.take()),
            _ => current.get_or_insert_default().push(letter),
        }
    }
    result.extend(current);
    result
}

/// The lines of one section of an entry, by name.
fn section<'a>(text: &'a str, name: &str) -> HashMap<&'a str, &'a str> {
    let mut is_inside = false;
    let mut values = HashMap::new();
    for line in text.lines().map(str::trim) {
        if let Some(heading) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            is_inside = heading == name;
        } else if let Some((key, value)) = line.split_once('=').filter(|_| is_inside) {
            if !line.starts_with('#') {
                values.entry(key.trim()).or_insert(value.trim());
            }
        }
    }
    values
}

impl Application {
    /// Reads an entry.  Returns `None` if it is not for a program, or says that
    /// the program has been removed.
    ///
    /// `language` is the user's, in the form of the variable `LANG`, such as
    /// `en_GB.UTF-8`.  `exists` says whether a program is installed.
    pub fn read(
        id: &str,
        file: &str,
        text: &str,
        language: &str,
        exists: &dyn Fn(&str) -> bool,
    ) -> Option<Application> {
        let values = section(text, "Desktop Entry");
        let value = |key: &str| values.get(key).map(|value| unescape(value));
        let is_true = |key: &str| values.get(key) == Some(&"true");
        if (values.get("Type") != Some(&"Application")) || is_true("Hidden") {
            return None;
        }
        if value("TryExec").is_some_and(|program| !exists(&program)) {
            return None;
        }
        let locale = language.split(['.', '@']).next().unwrap_or_default();
        let general = locale.split('_').next().unwrap_or_default();
        let name = value(&format!("Name[{locale}]"))
            .or_else(|| value(&format!("Name[{general}]")))
            .or_else(|| value("Name"))?;
        let arguments = split_arguments(&value("Exec")?);
        if arguments.is_empty() {
            return None;
        }
        Some(Application {
            id: id.to_string(),
            name,
            icon: value("Icon").unwrap_or_default(),
            arguments,
            file: file.to_string(),
            folder: value("Path").filter(|folder| !folder.is_empty()),
            needs_terminal: is_true("Terminal"),
            is_hidden: is_true("NoDisplay"),
            types: split_list(values.get("MimeType").unwrap_or(&"")),
        })
    }

    /// Whether the program says that it can be given files.
    pub fn accepts_files(&self) -> bool {
        self.arguments.iter().any(|argument| FILE_CODES.contains(&argument.as_str()))
    }

    /// The name of the program's own file, without its folder.
    pub fn program(&self) -> &str {
        let first = self.arguments.first().map_or("", String::as_str);
        first.rsplit('/').next().unwrap_or_default()
    }

    /// The arguments for each time that the program has to be started to open
    /// some files: once for all of them if it can take several, and otherwise
    /// once for each.
    pub fn starts(&self, paths: &[String]) -> Vec<Vec<String>> {
        let has = |code: &str| self.arguments.iter().any(|argument| argument == code);
        let takes_one = (has("%f") || has("%u") || (!self.accepts_files())) && (!paths.is_empty());
        if takes_one {
            paths.iter().map(|path| self.fill(std::slice::from_ref(path))).collect()
        } else {
            vec![self.fill(paths)]
        }
    }

    fn fill(&self, paths: &[String]) -> Vec<String> {
        let mut result = Vec::new();
        for argument in &self.arguments {
            match argument.as_str() {
                "%f" | "%F" => result.extend(paths.iter().cloned()),
                "%u" | "%U" => {
                    result.extend(paths.iter().map(|path| linux_files::to_uri(path)));
                }
                "%i" if self.icon.is_empty() => {}
                "%i" => result.extend(["--icon".to_string(), self.icon.clone()]),
                _ => result.push(self.fill_codes(argument, paths)),
            }
        }
        if !self.accepts_files() {
            // An old entry that lists types of file without saying where the
            // files go means the end.
            result.extend(paths.iter().cloned());
        }
        result
    }

    /// Replaces codes that are only part of an argument.
    fn fill_codes(&self, argument: &str, paths: &[String]) -> String {
        let first = paths.first().map_or("", String::as_str);
        let mut result = String::new();
        let mut letters = argument.chars();
        while let Some(letter) = letters.next() {
            if letter != '%' {
                result.push(letter);
                continue;
            }
            match letters.next() {
                Some('%') => result.push('%'),
                Some('c') => result.push_str(&self.name),
                Some('k') => result.push_str(&self.file),
                Some('f' | 'F') => result.push_str(first),
                Some('u' | 'U') if !first.is_empty() => {
                    result.push_str(&linux_files::to_uri(first));
                }
                // The others are obsolete, and the standard says to remove
                // them.
                _ => {}
            }
        }
        result
    }
}

/// What one place says about the programs for types of file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Layer {
    defaults: HashMap<String, Vec<String>>,
    added: HashMap<String, Vec<String>>,
    removed: HashMap<String, Vec<String>>,
}

fn split_list(list: &str) -> Vec<String> {
    list.split(';').map(str::trim).filter(|part| !part.is_empty()).map(str::to_string).collect()
}

/// Reads lines such as `text/plain=vim.desktop;org.gnome.gedit.desktop;`.
fn lists(text: &str, name: &str) -> HashMap<String, Vec<String>> {
    let lines = section(text, name).into_iter();
    lines.map(|(kind, list)| (kind.to_string(), split_list(list))).collect()
}

/// Every program, and which of them open each type of file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Applications {
    by_id: BTreeMap<String, Application>,
    /// The user's own choices first, and then the system's.
    layers: Vec<Layer>,
    /// What the entries themselves say.  Systems normally collect this in the
    /// files for `layers`, but those can be missing or out of date.
    declared: HashMap<String, Vec<String>>,
}

impl Applications {
    /// Adds a program, unless there is one with the same id already.  The
    /// user's own entries come first and replace those of the system.
    pub fn add(&mut self, application: Application) {
        if self.by_id.contains_key(&application.id) {
            return;
        }
        for kind in &application.types {
            self.declared.entry(kind.clone()).or_default().push(application.id.clone());
        }
        self.by_id.insert(application.id.clone(), application);
    }

    /// Adds the contents of a `mimeapps.list`, after those of more importance.
    pub fn add_choices(&mut self, text: &str) {
        self.layers.push(Layer {
            defaults: lists(text, "Default Applications"),
            added: lists(text, "Added Associations"),
            removed: lists(text, "Removed Associations"),
        });
    }

    /// Adds the contents of a `mimeinfo.cache`, which lists what the entries in
    /// its folder say that they can open.
    pub fn add_cache(&mut self, text: &str) {
        self.layers.push(Layer { added: lists(text, "MIME Cache"), ..Layer::default() });
    }

    pub fn get(&self, id: &str) -> Option<&Application> {
        self.by_id.get(id)
    }

    pub fn all(&self) -> impl Iterator<Item = &Application> {
        self.by_id.values()
    }

    /// The programs to offer to a user who wants to choose any, by name.
    pub fn choices(&self) -> Vec<&Application> {
        let mut choices: Vec<&Application> =
            self.all().filter(|application| !application.is_hidden).collect();
        choices.sort_by_key(|application| (application.name.to_lowercase(), &application.id));
        choices
    }

    /// The programs for one type, without considering more general ones.
    fn exactly_for(&self, kind: &str) -> Vec<&str> {
        let mut found: Vec<&str> = Vec::new();
        let mut removed: HashSet<String> = HashSet::new();
        let nothing = Layer::default();
        let layers = self.layers.iter().map(|layer| (&layer.added, &layer.removed));
        for (added, unwanted) in layers.chain([(&self.declared, &nothing.removed)]) {
            for id in added.get(kind).into_iter().flatten() {
                let is_known = self.by_id.contains_key(id);
                if is_known && (!removed.contains(id.as_str())) && (!found.contains(&id.as_str())) {
                    found.push(id);
                }
            }
            // This only affects less important places.
            removed.extend(unwanted.get(kind).into_iter().flatten().cloned());
        }
        found
    }

    /// The usual program for a file.  `types` are all those that it belongs to,
    /// starting with the most exact.
    pub fn usual_for(&self, types: &[String]) -> Option<&Application> {
        let chosen = |kind: &String| {
            let mut lists = self.layers.iter().filter_map(|layer| layer.defaults.get(kind));
            lists.find_map(|ids| ids.iter().find_map(|id| self.by_id.get(id)))
        };
        let any = |kind: &String| self.by_id.get(*self.exactly_for(kind).first()?);
        types.iter().find_map(|kind| chosen(kind).or_else(|| any(kind)))
    }

    /// Every program that can open a file, with the usual one first.
    pub fn for_types(&self, types: &[String]) -> Vec<&Application> {
        let mut found: Vec<&Application> = self.usual_for(types).into_iter().collect();
        for id in types.iter().flat_map(|kind| self.exactly_for(kind)) {
            if let Some(application) = self.by_id.get(id) {
                if !found.iter().any(|known| known.id == application.id) {
                    found.push(application);
                }
            }
        }
        found
    }
}

/// The id of an entry, from its path inside the folder of entries.
pub fn id_of(path: &str) -> String {
    path.trim_start_matches('/').replace('/', "-")
}

/// The entry that adds Aptus itself to the desktop's menu.
pub fn own_entry(name: &str, comment: &str, program: &str) -> String {
    let mut quoted = String::new();
    for letter in program.chars() {
        if "\"`$\\".contains(letter) {
            quoted.push('\\');
        }
        quoted.push(letter);
        if letter == '%' {
            quoted.push('%');
        }
    }
    // The whole value is escaped once more.
    let quoted = quoted.replace('\\', "\\\\");
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name={name}\n\
         Comment={comment}\n\
         Exec=\"{quoted}\" %F\n\
         Icon=aptus-explorer\n\
         Terminal=false\n\
         Categories=System;FileTools;FileManager;\n\
         MimeType=inode/directory;\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn application(id: &str, exec: &str) -> Application {
        let text = format!("[Desktop Entry]\nType=Application\nName={id}\nExec={exec}\n");
        Application::read(id, "/a.desktop", &text, "en_GB.UTF-8", &|_| true).expect("it is valid")
    }

    fn strings(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|text| text.to_string()).collect()
    }

    #[test]
    fn entries_are_read() {
        let text = "# A comment\n[Desktop Entry]\nType=Application\nName=Editor\n\
            Name[de]=Editor auf Deutsch\nName[en_GB]=Colour editor\nExec=edit --new %F\n\
            TryExec=edit\nIcon=edit-icon\nTerminal=true\nNoDisplay=true\n\
            [Desktop Action New]\nName=New\nExec=other\n";
        let read = |language: &str, exists: bool| {
            Application::read("e.desktop", "/e.desktop", text, language, &|_| exists)
        };
        let found = read("en_GB.UTF-8", true).expect("it is installed");
        assert_eq!(found.name, "Colour editor");
        assert_eq!(found.arguments, ["edit", "--new", "%F"]);
        assert_eq!(found.program(), "edit");
        assert!(found.needs_terminal && found.is_hidden && found.accepts_files());
        assert_eq!(read("de_AT", true).expect("it is installed").name, "Editor auf Deutsch");
        assert_eq!(read("C", true).expect("it is installed").name, "Editor");
        assert_eq!(read("C", false), None);
        for bad in ["", "[Desktop Entry]\nType=Link\nName=a\nExec=a", "Type=Application"] {
            assert_eq!(Application::read("a", "/a", bad, "C", &|_| true), None);
        }
        let removed = "[Desktop Entry]\nType=Application\nName=a\nExec=a\nHidden=true";
        assert_eq!(Application::read("a", "/a", removed, "C", &|_| true), None);
    }

    #[test]
    fn commands_are_split() {
        let cases: &[(&str, &[&str])] = &[
            ("a b  c", &["a", "b", "c"]),
            (r#""/opt/Nodus Draw/nodus" %U"#, &["/opt/Nodus Draw/nodus", "%U"]),
            (r#"a "b \"c\" \$d" "" e"#, &["a", r#"b "c" $d"#, "", "e"]),
        ];
        for (command, expected) in cases {
            assert_eq!(split_arguments(command), *expected, "{command}");
        }
    }

    #[test]
    fn files_go_where_the_entry_says() {
        let files = strings(&["/a b", "/50%.txt"]);
        let starts = |exec: &str| application("x", exec).starts(&files);
        assert_eq!(starts("edit %F"), [strings(&["edit", "/a b", "/50%.txt"])]);
        assert_eq!(starts("edit %U"), [strings(&["edit", "file:///a%20b", "file:///50%25.txt"])]);
        assert_eq!(
            starts("edit -f %f"),
            [strings(&["edit", "-f", "/a b"]), strings(&["edit", "-f", "/50%.txt"]),]
        );
        assert_eq!(starts("edit").len(), 2);
        assert_eq!(starts("edit --name=%c 100%% %m %F")[0][..4], ["edit", "--name=x", "100%", ""]);
        assert_eq!(application("x", "edit %F").starts(&[]), [strings(&["edit"])]);
    }

    #[test]
    fn the_users_choices_come_first() {
        let mut all = Applications::default();
        for id in ["a", "b", "c", "d"] {
            all.add(application(id, "run %f"));
        }
        all.add_choices(
            "[Default Applications]\ntext/x-c=missing;c\n[Added Associations]\ntext/plain=b;\n\
             [Removed Associations]\ntext/plain=d;",
        );
        all.add_cache("[MIME Cache]\ntext/plain=a;b;d;missing;\n");
        let ids = |types: &[&str]| -> Vec<String> {
            let found = all.for_types(&strings(types));
            found.iter().map(|application| application.id.clone()).collect()
        };
        assert_eq!(ids(&["text/plain"]), ["b", "a"]);
        // A type with no program of its own uses those of the one it is based
        // on.
        assert_eq!(ids(&["text/x-c", "text/plain"]), ["c", "b", "a"]);
        assert_eq!(ids(&["text/x-python", "text/plain"]), ["b", "a"]);
        assert_eq!(ids(&["image/png"]), Vec::<String>::new());
    }

    #[test]
    fn entries_say_what_they_open() {
        let text = "[Desktop Entry]\nType=Application\nName=a\nExec=a %f\nMimeType=a/b;c/d;";
        let mut all = Applications::default();
        for id in ["x", "y"] {
            all.add(Application::read(id, "/", text, "C", &|_| true).expect("it is valid"));
        }
        all.add_choices("[Removed Associations]\nc/d=x;");
        assert_eq!(all.for_types(&strings(&["a/b"])).len(), 2);
        assert_eq!(all.for_types(&strings(&["c/d"]))[0].id, "y");
    }

    #[test]
    fn ids_include_folders() {
        assert_eq!(id_of("/kde/edit.desktop"), "kde-edit.desktop");
    }

    #[test]
    fn our_own_entry_can_be_read_back() {
        for program in ["/opt/aptus", r#"/home/a b/50% "$x" \ `y`/aptus"#] {
            let text = own_entry("Aptus", "Files", program);
            let read = Application::read("x", "/x", &text, "C", &|_| true).expect("it is valid");
            assert_eq!(read.starts(&strings(&["/a"])), [strings(&[program, "/a"])]);
        }
    }
}
