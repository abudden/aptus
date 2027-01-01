//! Changing `aptus.toml` from the Options window, without disturbing what the
//! user wrote there.

use crate::menu::{MenuKind, ITEM_LINE, MENUS_VERSION};
use crate::settings::{CustomCommand, Settings};
use toml_edit::{value, Array, DocumentMut, Item, Table, TableLike};

/// Applies the differences between two sets of settings to the text of the
/// file.  Everything else in the text stays as it is, including comments and
/// settings that are the same in both.
///
/// Fails, with the reason, if the text cannot be understood.
pub fn edited(text: &str, before: &Settings, after: &Settings) -> Result<String, String> {
    let has_windows_lines = text.contains("\r\n");
    let mut document: DocumentMut =
        text.replace("\r\n", "\n").parse().map_err(|error: toml_edit::TomlError| {
            // The library's own message shows the line.
            error.to_string()
        })?;

    for id in before.programs.keys().chain(after.programs.keys()) {
        let (old, new) = (before.programs.get(id), after.programs.get(id));
        if old != new {
            set(&mut document, "programs", id, new.map(value))?;
        }
    }
    let is_changed = |kind: &&MenuKind| before.chosen_items(**kind) != after.chosen_items(**kind);
    let has_changes = MenuKind::ALL.iter().any(|kind| is_changed(&kind));
    // Once the file says that its menus are up to date, Aptus no longer adds
    // new items to them, so write down those that it has added to any menu.
    let is_updating = has_changes && before.has_old_menus();
    for kind in MenuKind::ALL.iter().filter(|kind| is_updating || is_changed(kind)) {
        let new = after.chosen_items(*kind);
        set(&mut document, "menus", kind.id(), new.map(|items| value(menu_list(items))))?;
    }
    if is_updating {
        set(&mut document, "menus", "version", Some(value(i64::from(MENUS_VERSION))))?;
    }
    if before.shell != after.shell {
        let (program, arguments) = after.shell.chosen();
        set(&mut document, "shell", "program", program.map(value))?;
        let arguments = arguments.map(|arguments| value(Array::from_iter(arguments)));
        set(&mut document, "shell", "arguments", arguments)?;
    }
    if before.icons != after.icons {
        set(&mut document, "icons", "overlays", Some(value(after.icons.overlays)))?;
    }
    if before.sounds != after.sounds {
        set(&mut document, "sounds", "questions", Some(value(after.sounds.questions)))?;
    }
    for id in before.commands.keys().chain(after.commands.keys()) {
        let (old, new) = (before.commands.get(id), after.commands.get(id));
        if old != new {
            set_command(&mut document, id, new)?;
        }
    }

    let result = document.to_string();
    Ok(if has_windows_lines { result.replace('\n', "\r\n") } else { result })
}

/// Why a part of the file cannot be changed.  The settings could not have been
/// read either, so this is not expected.
fn not_a_table(name: &str) -> String {
    format!("[{name}]")
}

/// Finds a section, adding it if necessary.
fn section<'a>(document: &'a mut DocumentMut, name: &str) -> Result<&'a mut dyn TableLike, String> {
    if !document.contains_key(name) {
        let mut table = Table::new();
        // Comments after the last setting belong to the document, and would
        // follow anything added.  The example file is nothing but comments, so
        // put the new section after them instead.
        let comments = document.trailing().as_str().unwrap_or_default().trim_end().to_string();
        document.set_trailing("");
        let is_first = comments.is_empty() && document.is_empty();
        let gap = if is_first { "" } else { "\n" };
        let comments = if comments.is_empty() { comments } else { format!("{comments}\n") };
        table.decor_mut().set_prefix(format!("{comments}{gap}"));
        document.insert(name, Item::Table(table));
    }
    document[name].as_table_like_mut().ok_or_else(|| not_a_table(name))
}

/// Changes one setting, or removes it.
fn set(document: &mut DocumentMut, name: &str, key: &str, new: Option<Item>) -> Result<(), String> {
    let Some(mut new) = new else {
        // Leave an empty section, as it may have comments.
        if let Some(table) = document.get_mut(name).and_then(Item::as_table_like_mut) {
            table.remove(key);
        }
        return Ok(());
    };
    let table = section(document, name)?;
    match table.get_mut(key).and_then(Item::as_value_mut) {
        Some(old) => {
            // Keep a comment at the end of the line.
            if let Some(new) = new.as_value_mut() {
                *new.decor_mut() = old.decor().clone();
                *old = new.clone();
            }
        }
        None => {
            table.insert(key, new);
        }
    }
    Ok(())
}

fn set_command(
    document: &mut DocumentMut,
    id: &str,
    new: Option<&CustomCommand>,
) -> Result<(), String> {
    let Some(new) = new else {
        if let Some(table) = document.get_mut("commands").and_then(Item::as_table_like_mut) {
            table.remove(id);
        }
        return Ok(());
    };
    if !document.contains_key("commands") {
        section(document, "commands")?;
        if let Some(table) = document["commands"].as_table_mut() {
            // Only the headings of the commands themselves are needed.
            table.set_implicit(true);
        }
    }
    // An implicit section has no heading, so its comments go to the command.
    let comments = match document["commands"].as_table_mut() {
        Some(table) if table.is_empty() && table.is_implicit() => {
            table.decor().prefix().and_then(|prefix| prefix.as_str()).map(str::to_string)
        }
        _ => None,
    };
    let commands = section(document, "commands")?;
    if commands.get(id).is_none() {
        let mut table = Table::new();
        table.decor_mut().set_prefix(comments.unwrap_or_else(|| "\n".to_string()));
        commands.insert(id, Item::Table(table));
    }
    let command = commands.get_mut(id).and_then(Item::as_table_like_mut);
    let command = command.ok_or_else(|| not_a_table("commands"))?;
    command.insert("name", value(&new.name));
    command.insert("program", value(&new.program));
    command.insert("arguments", value(Array::from_iter(&new.arguments)));
    if new.files.is_empty() {
        command.remove("files");
    } else {
        command.insert("files", value(Array::from_iter(&new.files)));
    }
    Ok(())
}

/// Writes a menu as the example file does, with a line for each group.
fn menu_list(items: &[String]) -> Array {
    let mut list = Array::new();
    let mut starts_line = true;
    for item in items {
        list.push(item);
        if let Some(added) = list.iter_mut().last() {
            added.decor_mut().set_prefix(if starts_line { "\n    " } else { " " });
        }
        starts_line = item == ITEM_LINE;
    }
    list.set_trailing(if items.is_empty() { "" } else { "\n" });
    list.set_trailing_comma(!items.is_empty());
    list
}

/// A name for a new command that can be used in the file and in menus.
pub fn new_command_id(name: &str, settings: &Settings) -> String {
    let words: Vec<String> = name
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let base = if words.is_empty() { "command".to_string() } else { words.join("-") };
    let is_free =
        |id: &str| (!settings.commands.contains_key(id)) && (!crate::menu::is_known_item(id));
    if is_free(&base) {
        return base;
    }
    (2..).map(|number| format!("{base}-{number}")).find(|id| is_free(id)).unwrap_or(base)
}

/// Gives each command that was added an identifier that suits its final name,
/// in place of the temporary one it had while being typed.
pub fn name_new_commands(before: &Settings, after: &mut Settings) {
    let is_new = |id: &&String| !before.commands.contains_key(*id);
    let added: Vec<String> = after.commands.keys().filter(is_new).cloned().collect();
    for old in added {
        let Some(command) = after.commands.remove(&old) else {
            continue;
        };
        let new = new_command_id(&command.name, after);
        after.commands.insert(new.clone(), command);
        for kind in MenuKind::ALL {
            let mut items = after.menu_items(*kind);
            for item in items.iter_mut().filter(|item| **item == old) {
                *item = new.clone();
            }
            after.set_menu_items(*kind, items);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::System;

    fn read(text: &str) -> Settings {
        let (settings, problems) = Settings::from_text(text);
        assert_eq!(problems, [], "{text}");
        settings
    }

    /// Makes a change, and checks that reading the result gives it back.
    fn change(text: &str, make: impl Fn(&mut Settings)) -> String {
        let before = read(text);
        let mut after = before.clone();
        make(&mut after);
        let result = edited(text, &before, &after).unwrap();
        // The version is only in the file.
        after.menus.version = read(&result).menus.version;
        assert_eq!(read(&result), after, "{result}");
        result
    }

    fn add_command(settings: &mut Settings) {
        let command = CustomCommand {
            name: "Print \"it\"".to_string(),
            program: r"C:\print.exe".to_string(),
            arguments: vec!["/a".to_string(), "{paths}".to_string()],
            files: vec!["Photos*.zip".to_string()],
        };
        settings.commands.insert("print-it".to_string(), command);
    }

    #[test]
    fn nothing_changes_without_a_reason() {
        let text = "# Mine\n[sounds]\nquestions  =  true # loud\n";
        assert_eq!(change(text, |_| {}), text);
        assert_eq!(change("", |_| {}), "");
        assert_eq!(
            change(&Settings::example(System::Windows), |_| {}),
            Settings::example(System::Windows)
        );
    }

    #[test]
    fn comments_and_other_settings_stay() {
        let text = "# Top\n[programs]\nvim = 'C:\\a.exe' # best\n# Next\ncmder = 'C:\\b.exe'\n";
        let result = change(text, |settings| {
            settings.programs.insert("vim".to_string(), r"D:\c.exe".to_string());
            settings.sounds.questions = true;
        });
        for part in ["# Top\n", "# best\n", "# Next\n", r"cmder = 'C:\b.exe'", "D:", "[sounds]"] {
            assert!(result.contains(part), "{part} in {result}");
        }
        let result = change(text, |settings| {
            settings.programs.remove("vim");
        });
        assert!((!result.contains("vim")) && result.contains("cmder"));
    }

    #[test]
    fn windows_line_endings_stay() {
        let result = change("# Top\r\n[icons]\r\noverlays = true\r\n", |settings| {
            settings.icons.overlays = false;
            settings.sounds.questions = true;
        });
        assert_eq!(result.matches('\n').count(), result.matches("\r\n").count());
    }

    #[test]
    fn additions_to_the_example_follow_its_comments() {
        let result = change(&Settings::example(System::Windows), |settings| {
            settings.sounds.questions = true;
            settings.icons.overlays = false;
            add_command(settings);
        });
        assert!(result.starts_with("## Settings for Aptus Explorer."));
        let added = result.find("\n[sounds]").unwrap();
        assert!(added > result.find("# [commands.count-lines]").unwrap());
        // No comment is lost or repeated.
        let example = Settings::example(System::Windows);
        for line in example.lines().filter(|line| line.len() > 20) {
            assert_eq!(result.matches(line).count(), example.matches(line).count(), "{line}");
        }
        let only_command = change(&Settings::example(System::Windows), add_command);
        assert!(only_command.starts_with("## Settings for Aptus Explorer."));
    }

    #[test]
    fn everything_can_be_changed_and_changed_back() {
        let result = change("", |settings| {
            add_command(settings);
            let items = ["open", "-", "print-it"].map(str::to_string).to_vec();
            settings.set_menu_items(MenuKind::File, items);
            settings.shell.choose("C:\\p.exe", vec!["{command}".to_string()]);
        });
        let result = change(&result, |settings| {
            let command = settings.commands.get_mut("print-it").unwrap();
            command.name = "Another".to_string();
        });
        let result = change(&result, |settings| *settings = Settings::default());
        assert!(!result.contains("print-it"), "{result}");
    }

    #[test]
    fn a_damaged_file_is_left_alone() {
        let settings = Settings::default();
        assert!(edited("[sounds", &settings, &settings).is_err());
    }

    #[test]
    fn a_new_item_that_is_removed_stays_away() {
        let new = "open-with-nodus-draw".to_string();
        let old = "[menus]\nfile = [\"open\"]\nfolder = [\"open\"]\n";
        // Changing one menu must not lose the new item of another.
        let text = change(old, |settings| {
            settings.set_menu_items(MenuKind::Folder, vec!["cut".to_string()]);
        });
        assert!(text.contains("version = 2"), "{text}");
        assert!(read(&text).menu_items(MenuKind::File).contains(&new));
        let text = change(old, |settings| {
            settings.set_menu_items(MenuKind::File, vec!["open".to_string()]);
        });
        assert_eq!(read(&text).menu_items(MenuKind::File), ["open"]);
        // Other changes leave the menus as they are.
        let text = change(old, |settings| settings.sounds.questions = true);
        assert!(!text.contains("version"), "{text}");
    }

    #[test]
    fn added_commands_are_named_at_the_end() {
        let mut before = Settings::default();
        add_command(&mut before);
        let mut after = before.clone();
        // This has the same name as the other.
        let command = after.commands["print-it"].clone();
        after.commands.insert("new-command".to_string(), command);
        let items = ["open", "new-command", "print-it"].map(str::to_string).to_vec();
        after.set_menu_items(MenuKind::Folder, items);
        name_new_commands(&before, &mut after);
        assert_eq!(after.commands.keys().collect::<Vec<_>>(), ["print-it", "print-it-2"]);
        assert_eq!(after.menu_items(MenuKind::Folder), ["open", "print-it-2", "print-it"]);
        assert_eq!(after.chosen_items(MenuKind::File), None);
    }

    #[test]
    fn new_commands_have_names_of_their_own() {
        let mut settings = Settings::default();
        assert_eq!(new_command_id("Print it!", &settings), "print-it");
        add_command(&mut settings);
        assert_eq!(new_command_id("Print it!", &settings), "print-it-2");
        // This is a command of Aptus.
        assert_eq!(new_command_id("Open", &settings), "open-2");
        assert_eq!(new_command_id("…", &settings), "command");
    }
}
