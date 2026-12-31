//! The contents of the menus, independently of how they are drawn.

use crate::command::Command;
use crate::i18n::Text;

/// One item of a menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItem {
    Command(Command),
    Separator,
    Submenu(Text, Vec<MenuItem>),
}

fn commands(list: &[Command]) -> Vec<MenuItem> {
    list.iter().copied().map(MenuItem::Command).collect()
}

/// Joins groups of items with separators, leaving out empty groups.
fn groups(groups: Vec<Vec<MenuItem>>) -> Vec<MenuItem> {
    let mut items = Vec::new();
    for group in groups.into_iter().filter(|group| !group.is_empty()) {
        if !items.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.extend(group);
    }
    items
}

fn sort_by() -> MenuItem {
    use Command::*;
    MenuItem::Submenu(
        Text::MenuSortBy,
        groups(vec![
            commands(&[SortByName, SortByModified, SortByType, SortBySize]),
            commands(&[SortDescending]),
        ]),
    )
}

fn group_by() -> MenuItem {
    use Command::*;
    MenuItem::Submenu(Text::MenuGroupBy, commands(&[GroupByNone, GroupByType]))
}

/// The menu bar, from left to right.
pub fn menu_bar() -> Vec<(Text, Vec<MenuItem>)> {
    use Command::*;
    vec![
        (
            Text::MenuFile,
            groups(vec![
                commands(&[NewTab, CloseTab, UndoCloseTab]),
                commands(&[NewFolder, NewTextFile]),
                commands(&[RenameTab, LockTab]),
                commands(&[OpenInExplorer]),
                commands(&[Exit]),
            ]),
        ),
        (
            Text::MenuEdit,
            groups(vec![
                commands(&[Undo]),
                commands(&[Cut, Copy, Paste]),
                commands(&[Delete, DeletePermanently, Rename]),
                commands(&[CopyAsPath, SelectAll]),
                commands(&[EditAddress]),
            ]),
        ),
        (
            Text::MenuView,
            groups(vec![
                vec![sort_by(), group_by()],
                commands(&[ShowTree, ShowHidden, DarkMode]),
                commands(&[Back, Forward, Up, Refresh]),
                commands(&[NextTab, PreviousTab]),
            ]),
        ),
    ]
}

/// The menu for a tab.
pub fn tab_menu() -> Vec<MenuItem> {
    use Command::*;
    groups(vec![
        commands(&[CloseTab, UndoCloseTab, NewTab]),
        commands(&[RenameTab, LockTab]),
        commands(&[Refresh, OpenInExplorer]),
    ])
}

/// The menu for selected files or folders.
pub fn item_menu() -> Vec<MenuItem> {
    use Command::*;
    groups(vec![
        commands(&[Open, OpenInNewTab]),
        commands(&[Cut, Copy, Paste]),
        commands(&[Delete, DeletePermanently, Rename]),
        commands(&[CopyAsPath]),
        commands(&[ShowMoreOptions]),
    ])
}

/// The menu for the empty space in a folder.
pub fn background_menu() -> Vec<MenuItem> {
    use Command::*;
    groups(vec![
        commands(&[NewFolder, NewTextFile]),
        vec![sort_by(), group_by()],
        commands(&[Paste, Undo]),
        commands(&[Refresh]),
        commands(&[OpenInExplorer]),
        commands(&[ShowMoreOptions]),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_groups_leave_no_stray_separators() {
        let items = groups(vec![
            vec![],
            commands(&[Command::Open]),
            vec![],
            commands(&[Command::Exit]),
            vec![],
        ]);
        let expected = [
            MenuItem::Command(Command::Open),
            MenuItem::Separator,
            MenuItem::Command(Command::Exit),
        ];
        assert_eq!(items, expected);
    }
}
