//! The Options window.
//!
//! Everything in it changes a draft.  Choosing OK applies the draft, and
//! writes it to `aptus.toml` in the background.  Each page is a set of ordinary
//! Windows controls, which are created from the draft whenever the page is
//! shown, so the draft is the only copy of what the user has chosen.

use aptus_core::command::Command;
use aptus_core::i18n::Text;
use aptus_core::menu::{self, MenuKind, ITEM_LINE, SUBMENUS};
use aptus_core::pattern;
use aptus_core::programs::Program;
use aptus_core::settings::{CustomCommand, Problem, Settings};
use aptus_core::settings_edit;
use aptus_core::windows_menu::Found;
use std::cell::{Cell, RefCell};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, GetKeyState, SetFocus, VIRTUAL_KEY, VK_RETURN, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::app::{App, APP};
use crate::win::{
    app_icon, draw_text, pointer, receive, send, text_of_control, wide, Mailbox, HANDLED,
};
use crate::{file_chooser, theme, windows_menu};

const CLASS: PCWSTR = w!("AptusOptions");
/// The draft has been written, or could not be.
const WM_SAVED: u32 = WM_APP + 1;
const WM_FILE_CHOSEN: u32 = WM_APP + 2;
/// Create the page again.
const WM_REBUILD: u32 = WM_APP + 3;
/// The commands in Windows' own menus have been read.
const WM_FOUND: u32 = WM_APP + 4;

// Sizes for a standard screen.
const WIDTH: i32 = 740;
const HEIGHT: i32 = 500;
const MARGIN: i32 = 14;
const PAGES_WIDTH: i32 = 168;
const LINE_HEIGHT: i32 = 19;
const EDIT_HEIGHT: i32 = 24;
const BUTTON_HEIGHT: i32 = 27;
/// Where the contents of a page start, and their width.
const LEFT: i32 = MARGIN + PAGES_WIDTH + 18;
const PAGE_WIDTH: i32 = WIDTH - LEFT - MARGIN;
/// The lowest that the contents of a page may reach.
const PAGE_BOTTOM: i32 = HEIGHT - MARGIN - BUTTON_HEIGHT - 30;

/// Makes a label show "&" as it is (`SS_NOPREFIX`).
const SHOW_AMPERSANDS: u32 = 0x80;

/// The numbers that Windows uses for these buttons, and sends for Enter and
/// Escape.
const OK: usize = 1;
const CANCEL: usize = 2;
const FIRST_ID: usize = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    General,
    Programs,
    Menu(MenuKindOnPage),
    Commands,
    AddressBox,
}

/// The same as `MenuKind`, in the order of the pages.
type MenuKindOnPage = usize;

const PAGES: &[(Page, Text)] = &[
    (Page::General, Text::OptionsGeneral),
    (Page::Programs, Text::OptionsPrograms),
    (Page::Menu(0), Text::OptionsMenuFile),
    (Page::Menu(1), Text::OptionsMenuFolder),
    (Page::Menu(2), Text::OptionsMenuBackground),
    (Page::Commands, Text::OptionsCommands),
    (Page::AddressBox, Text::OptionsAddressBox),
];

/// A choice that is either on or off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    Dark,
    Condensed,
    Hidden,
    Overlays,
    Sounds,
    /// Whether the chosen command is in a menu.
    InMenu(MenuKind),
}

/// What a control is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Pages,
    Switch(Switch),
    Program(Program),
    /// The items of the menu, and those that can be added to it.
    Items,
    Choices,
    AddItem,
    RemoveItem,
    MoveUp,
    MoveDown,
    UsualItems,
    Commands,
    NewCommand,
    DeleteCommand,
    /// Shows the commands in Windows' own menus.
    FromWindows,
    WindowsCommands,
    CopyCommand,
    CommandName,
    CommandProgram,
    CommandArguments,
    CommandFiles,
    ShellProgram,
    ShellArguments,
    /// Chooses a file for the control just before it.
    Browse,
    EditAsText,
}

#[derive(Clone, Default)]
struct Draft {
    settings: Settings,
    dark: bool,
    condensed: bool,
    show_hidden: bool,
}

/// The state of the window, if it is open.
#[derive(Default)]
pub struct OptionsWindow {
    window: Cell<HWND>,
    page: Cell<Page>,
    draft: RefCell<Draft>,
    /// The draft before any changes.
    before: RefCell<Draft>,
    /// The controls of the page, with what each is for.  Their numbers in
    /// Windows are their positions here, after `FIRST_ID`.
    controls: RefCell<Vec<(HWND, Field)>>,
    /// The identifier of the command being edited.
    command: RefCell<Option<String>>,
    /// The commands in Windows' own menus, while choosing one to copy.
    found: RefCell<Option<Vec<Found>>>,
    /// Set while the program changes controls, which Windows also reports.
    is_filling: Cell<bool>,
    /// The line at the bottom that says what is wrong.
    warning: Cell<HWND>,
    /// Where the keyboard goes after the page is created again.
    next_focus: Cell<Option<Field>>,
    /// The box that is waiting for a file to be chosen.
    browsing: Cell<HWND>,
}

/// Passes keys such as Tab, Enter and Escape to the window.  Returns whether
/// the message was for it.
pub fn handle_message(app: &App, message: &MSG) -> bool {
    let window = app.options.window.get();
    // SAFETY: the window is ours, or there is none.
    let is_ours = (!window.is_invalid()) && unsafe { IsChild(window, message.hwnd) }.as_bool();
    if is_ours && (message.message == WM_KEYDOWN) {
        // Windows does these itself only for its own kind of dialogue.
        match VIRTUAL_KEY(message.wParam.0 as u16) {
            VK_TAB => {
                move_focus(window, message.hwnd);
                return true;
            }
            VK_RETURN if kind_of(message.hwnd) & (PUSH_BUTTON | OK_BUTTON) != 0 => {
                send(message.hwnd, BM_CLICK, 0, 0);
                return true;
            }
            _ => {}
        }
    }
    // SAFETY: the window is ours and the message is live.
    (!window.is_invalid()) && unsafe { IsDialogMessageW(window, message) }.as_bool()
}

/// What a control says about itself, for the keyboard.
const PUSH_BUTTON: u32 = DLGC_UNDEFPUSHBUTTON;
const OK_BUTTON: u32 = DLGC_DEFPUSHBUTTON;

fn kind_of(control: HWND) -> u32 {
    send(control, WM_GETDLGCODE, 0, 0) as u32
}

/// Moves to the next control, or to the one before if Shift is held down.  A
/// box for several lines would otherwise keep the Tab key for itself.
fn move_focus(window: HWND, from: HWND) {
    // SAFETY: the windows are ours.
    unsafe {
        let is_backwards = GetKeyState(VK_SHIFT.0 as i32) < 0;
        let Ok(next) = GetNextDlgTabItem(window, Some(from), is_backwards) else {
            return;
        };
        let _ = SetFocus(Some(next));
        // As usual, typing replaces what is already there.
        if (kind_of(next) & DLGC_HASSETSEL) != 0 {
            send(next, EM_SETSEL, 0, -1);
        }
    }
}

impl App {
    /// Shows the window.
    pub fn show_options(&self) {
        let options = &self.options;
        if !options.window.get().is_invalid() {
            return;
        }
        let draft = {
            let layout = self.layout.borrow();
            Draft {
                settings: self.external.settings.borrow().clone(),
                dark: layout.dark,
                condensed: layout.condensed,
                show_hidden: layout.show_hidden,
            }
        };
        options.before.replace(draft.clone());
        options.command.replace(draft.settings.commands.keys().next().cloned());
        options.draft.replace(draft);
        options.page.set(Page::General);
        options.found.replace(None);
        // SAFETY: ordinary window creation on the main thread.
        if let Err(error) = unsafe { self.create_options() } {
            crate::log::write(&format!("Could not show the options: {error}"));
            self.close_options();
        }
    }

    unsafe fn create_options(&self) -> Result<()> {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: app_icon(SM_CXICON),
            ..Default::default()
        };
        // This fails harmlessly if the window has been shown before.
        RegisterClassW(&class);
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN;
        let extended = WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT;
        let mut area =
            RECT { left: 0, top: 0, right: self.scale(WIDTH), bottom: self.scale(HEIGHT) };
        AdjustWindowRectEx(&mut area, style, false, extended)?;
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let mut owner = RECT::default();
        GetWindowRect(self.window.get(), &mut owner)?;
        let title = wide(self.translations.get(Text::OptionsTitle));
        let window = CreateWindowExW(
            extended,
            CLASS,
            pointer(&title),
            style,
            owner.left + (((owner.right - owner.left) - width) / 2).max(0),
            owner.top + (((owner.bottom - owner.top) - height) / 2).max(0),
            width,
            height,
            Some(self.window.get()),
            None,
            Some(instance.into()),
            None,
        )?;
        self.options.window.set(window);
        theme::apply_to_frame(window, self.theme().is_dark);
        self.create_page();
        // The main window waits, so that nothing changes behind the draft.
        let _ = EnableWindow(self.window.get(), false);
        let _ = ShowWindow(window, SW_SHOW);
        self.focus_field(Field::Pages);
        Ok(())
    }

    fn close_options(&self) {
        let window = self.options.window.replace(HWND::default());
        self.options.controls.borrow_mut().clear();
        // SAFETY: the windows are ours.  The main one has to be enabled first,
        // or Windows would bring some other program to the front.
        unsafe {
            let _ = EnableWindow(self.window.get(), true);
            if !window.is_invalid() {
                let _ = DestroyWindow(window);
            }
        }
        self.focus_list();
    }

    // ----- Creating controls -----

    /// Creates one control, at a position for a standard screen.
    fn add_control(
        &self,
        class: PCWSTR,
        text: &str,
        style: u32,
        id: usize,
        (left, top, width, height): (i32, i32, i32, i32),
    ) -> HWND {
        let text = wide(text);
        // SAFETY: ordinary window creation on the main thread.
        let control = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                pointer(&text),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                self.scale(left),
                self.scale(top),
                self.scale(width),
                self.scale(height),
                Some(self.options.window.get()),
                Some(HMENU(id as *mut _)),
                GetModuleHandleW(None).ok().map(|module| module.into()),
                None,
            )
        };
        let control = control.unwrap_or_default();
        theme::apply_to_control(control, self.theme().is_dark);
        send(control, WM_SETFONT, self.fonts().regular.0 as usize, 0);
        control
    }

    fn add_field(
        &self,
        field: Field,
        class: PCWSTR,
        text: &str,
        style: u32,
        place: (i32, i32, i32, i32),
    ) -> HWND {
        let id = FIRST_ID + self.options.controls.borrow().len();
        let control = self.add_control(class, text, style | WS_TABSTOP.0, id, place);
        self.options.controls.borrow_mut().push((control, field));
        control
    }

    fn add_label(&self, text: &str, place: (i32, i32, i32, i32)) -> HWND {
        self.add_control(w!("STATIC"), text, SHOW_AMPERSANDS, 0, place)
    }

    fn add_button(&self, field: Field, text: Text, left: i32, top: i32, width: i32) {
        let text = self.translations.get(text);
        self.add_field(field, w!("BUTTON"), text, 0, (left, top, width, BUTTON_HEIGHT));
    }

    /// A box for one line of text.  The hint is shown while it is empty.
    fn add_edit(&self, field: Field, text: &str, hint: &str, left: i32, top: i32, width: i32) {
        let style = (ES_AUTOHSCROLL as u32) | WS_BORDER.0;
        let place = (left, top, width, EDIT_HEIGHT);
        let control = self.add_field(field, w!("EDIT"), text, style, place);
        let hint = wide(hint);
        send(control, EM_SETCUEBANNER, 1, hint.as_ptr() as isize);
    }

    /// A box with an argument on each line, which avoids any rules about
    /// quotation marks.
    fn add_arguments(&self, field: Field, arguments: &[String], place: (i32, i32, i32, i32)) {
        let style = ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL | ES_AUTOHSCROLL;
        let style = (style as u32) | WS_BORDER.0 | WS_VSCROLL.0;
        self.add_field(field, w!("EDIT"), &arguments.join("\r\n"), style, place);
    }

    fn add_list(&self, field: Field, items: &[String], place: (i32, i32, i32, i32)) -> HWND {
        let style = (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT) as u32;
        let style = style | WS_BORDER.0 | WS_VSCROLL.0;
        let list = self.add_field(field, w!("LISTBOX"), "", style, place);
        send(list, LB_SETITEMHEIGHT, 0, self.scale(LINE_HEIGHT - 1) as isize);
        fill_list(list, items);
        list
    }

    fn add_switch(&self, switch: Switch, text: &str, top: i32) {
        let style = BS_AUTOCHECKBOX as u32;
        let width = PAGE_WIDTH.min(self.unscale(self.text_width(text)) + 30);
        let place = (LEFT, top, width, LINE_HEIGHT + 4);
        let control = self.add_field(Field::Switch(switch), w!("BUTTON"), text, style, place);
        send(control, BM_SETCHECK, usize::from(self.is_on(switch)), 0);
        // Windows cannot draw the names of these in dark mode.
        // SAFETY: the procedure has the right signature.
        let _ = unsafe { SetWindowSubclass(control, Some(switch_procedure), 1, 0) };
    }

    /// The size on a standard screen of something measured on this one.
    fn unscale(&self, size: i32) -> i32 {
        const MEASURE: i32 = 1000;
        ((size * MEASURE) / self.scale(MEASURE).max(1)) + 1
    }

    // ----- Pages -----

    /// Replaces every control with those of the current page.
    fn create_page(&self) {
        let options = &self.options;
        options.is_filling.set(true);
        options.controls.borrow_mut().clear();
        let window = options.window.get();
        // SAFETY: the windows are ours.  Painting waits until all are ready.
        unsafe {
            send(window, WM_SETREDRAW, 0, 0);
            while let Ok(child) = GetWindow(window, GW_CHILD) {
                if DestroyWindow(child).is_err() {
                    break;
                }
            }
        }
        let names: Vec<String> =
            PAGES.iter().map(|(_, name)| self.translations.get(*name).to_string()).collect();
        let pages_height = HEIGHT - (MARGIN * 3) - BUTTON_HEIGHT;
        let place = (MARGIN, MARGIN, PAGES_WIDTH, pages_height);
        let pages = self.add_list(Field::Pages, &names, place);
        let page = options.page.get();
        let position = PAGES.iter().position(|(each, _)| *each == page).unwrap_or(0);
        send(pages, LB_SETCURSEL, position, 0);

        match page {
            Page::General => self.create_general(),
            Page::Programs => self.create_programs(),
            Page::Menu(kind) => self.create_menu_page(MenuKind::ALL[kind]),
            Page::Commands => self.create_commands(),
            Page::AddressBox => self.create_address_box(),
        }

        let top = HEIGHT - MARGIN - BUTTON_HEIGHT;
        let warning = self.add_label("", (LEFT, top - 26, PAGE_WIDTH, LINE_HEIGHT));
        options.warning.set(warning);
        self.add_button(Field::EditAsText, Text::OptionsEditAsText, MARGIN, top, 150);
        for (id, text, from_right) in [(OK, Text::OptionsOk, 2), (CANCEL, Text::OptionsCancel, 1)] {
            let style = if id == OK { BS_DEFPUSHBUTTON as u32 } else { 0 };
            let left = WIDTH - MARGIN - (96 * from_right) + 6;
            let place = (left, top, 90, BUTTON_HEIGHT);
            let text = self.translations.get(text);
            self.add_control(w!("BUTTON"), text, style | WS_TABSTOP.0, id, place);
        }
        self.update_buttons();
        options.is_filling.set(false);
        // SAFETY: the window is ours.
        unsafe {
            send(window, WM_SETREDRAW, 1, 0);
            let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
            let _ = RedrawWindow(Some(window), None, None, flags);
        }
    }

    fn create_general(&self) {
        let translations = &self.translations;
        let switches = [
            (Switch::Dark, translations.command(Command::DarkMode)),
            (Switch::Condensed, translations.command(Command::CondensedText)),
            (Switch::Hidden, translations.command(Command::ShowHidden)),
            (Switch::Overlays, translations.get(Text::OptionsOverlays)),
            (Switch::Sounds, translations.get(Text::OptionsSounds)),
        ];
        let mut top = MARGIN;
        for (switch, text) in switches {
            self.add_switch(switch, text, top);
            top += 30;
        }
    }

    fn create_programs(&self) {
        let note = self.translations.get(Text::OptionsProgramsNote);
        self.add_label(note, (LEFT, MARGIN, PAGE_WIDTH, LINE_HEIGHT * 2));
        let mut top = MARGIN + (LINE_HEIGHT * 2) + 10;
        // Windows provides the command for Bluetooth, so its place is fixed.
        for program in Program::ALL.iter().filter(|program| **program != Program::Bluetooth) {
            let name = self.translations.get(program.text());
            let chosen = self.options.draft.borrow().settings.programs.get(program.id()).cloned();
            // What is known about a chosen path is not about finding it.
            let was_chosen =
                self.options.before.borrow().settings.programs.contains_key(program.id());
            let hint = match self.external.path_of(*program).filter(|_| !was_chosen) {
                Some(path) => path,
                None if was_chosen => self.translations.get(Text::OptionsAutomatic).to_string(),
                None => self.translations.get(Text::OptionsNotFound).to_string(),
            };
            self.add_label(name, (LEFT, top + 3, 140, LINE_HEIGHT));
            let (left, width) = (LEFT + 142, PAGE_WIDTH - 142 - 86);
            let text = chosen.unwrap_or_default();
            self.add_edit(Field::Program(*program), &text, &hint, left, top, width);
            self.add_button(Field::Browse, Text::OptionsBrowse, left + width + 6, top - 1, 80);
            top += 33;
        }
    }

    fn create_menu_page(&self, kind: MenuKind) {
        const MIDDLE: i32 = 100;
        let list_width = (PAGE_WIDTH - MIDDLE - 16) / 2;
        let right = LEFT + PAGE_WIDTH - list_width;
        let heading = |text: Text, left: i32| {
            self.add_label(self.translations.get(text), (left, MARGIN, list_width, LINE_HEIGHT));
        };
        heading(Text::OptionsInMenu, LEFT);
        let top = MARGIN + LINE_HEIGHT + 4;
        let bottom = PAGE_BOTTOM - BUTTON_HEIGHT - 8;
        let items = self.item_names(kind);
        self.add_list(Field::Items, &items, (LEFT, top, list_width, bottom - top));
        let middle = LEFT + list_width + 8;
        for (position, (field, text)) in [
            (Field::AddItem, Text::OptionsAdd),
            (Field::RemoveItem, Text::OptionsRemove),
            (Field::MoveUp, Text::OptionsUp),
            (Field::MoveDown, Text::OptionsDown),
        ]
        .into_iter()
        .enumerate()
        {
            let top = top + 40 + ((position as i32) * (BUTTON_HEIGHT + 6));
            self.add_button(field, text, middle, top, MIDDLE);
        }
        heading(Text::OptionsChoices, right);
        let choices: Vec<String> = self.choices().into_iter().map(|(name, _)| name).collect();
        self.add_list(Field::Choices, &choices, (right, top, list_width, bottom - top));
        let width = list_width.min(150);
        self.add_button(Field::UsualItems, Text::OptionsUsual, LEFT, bottom + 8, width);
    }

    fn create_commands(&self) {
        const LIST_WIDTH: i32 = 160;
        let commands = self.options.draft.borrow().settings.commands.clone();
        let chosen = self.options.command.borrow().clone();
        let names: Vec<String> = commands.values().map(|command| command.name.clone()).collect();
        // There are two rows of buttons under the list.
        let bottom = PAGE_BOTTOM - ((BUTTON_HEIGHT + 6) * 2) - 2;
        let place = (LEFT, MARGIN, LIST_WIDTH, bottom - MARGIN);
        let list = self.add_list(Field::Commands, &names, place);
        let position = commands.keys().position(|id| Some(id) == chosen.as_ref());
        if let Some(position) = position {
            send(list, LB_SETCURSEL, position, 0);
        }
        let half = (LIST_WIDTH - 6) / 2;
        self.add_button(Field::NewCommand, Text::OptionsNew, LEFT, bottom + 8, half);
        let second = LEFT + half + 6;
        self.add_button(Field::DeleteCommand, Text::OptionsDelete, second, bottom + 8, half);
        let top = bottom + 8 + BUTTON_HEIGHT + 6;
        self.add_button(Field::FromWindows, Text::OptionsFromWindows, LEFT, top, LIST_WIDTH);

        let (left, width) = (LEFT + LIST_WIDTH + 14, PAGE_WIDTH - LIST_WIDTH - 14);
        if let Some(found) = self.options.found.borrow().as_ref() {
            self.create_found(found, left, width);
            return;
        }
        let Some(command) = chosen.and_then(|id| commands.get(&id).cloned()) else {
            let note = self.translations.get(Text::OptionsCommandsNote);
            self.add_label(note, (left, MARGIN, width, LINE_HEIGHT * 5));
            return;
        };
        let label = |text: Text, top: i32, lines: i32| {
            let text = self.translations.get(text);
            self.add_label(text, (left, top, width, LINE_HEIGHT * lines));
        };
        let mut top = MARGIN;
        label(Text::OptionsName, top, 1);
        top += LINE_HEIGHT + 1;
        self.add_edit(Field::CommandName, &command.name, "", left, top, width);
        top += EDIT_HEIGHT + 8;
        label(Text::OptionsProgram, top, 1);
        top += LINE_HEIGHT + 1;
        self.add_edit(Field::CommandProgram, &command.program, "", left, top, width - 86);
        self.add_button(Field::Browse, Text::OptionsBrowse, left + width - 80, top - 1, 80);
        top += EDIT_HEIGHT + 8;
        label(Text::OptionsArguments, top, 1);
        top += LINE_HEIGHT + 1;
        self.add_arguments(Field::CommandArguments, &command.arguments, (left, top, width, 74));
        top += 78;
        label(Text::OptionsArgumentsNote, top, 3);
        top += (LINE_HEIGHT * 3) + 6;
        label(Text::OptionsFiles, top, 1);
        top += LINE_HEIGHT + 1;
        let hint = self.translations.get(Text::OptionsFilesHint);
        let files = pattern::to_line(&command.files);
        self.add_edit(Field::CommandFiles, &files, hint, left, top, width);
        top += EDIT_HEIGHT + 8;
        for (kind, text) in MenuKind::ALL.iter().zip([
            Text::OptionsInMenuFile,
            Text::OptionsInMenuFolder,
            Text::OptionsInMenuBackground,
        ]) {
            self.add_switch_at(Switch::InMenu(*kind), self.translations.get(text), left, top);
            top += 22;
        }
    }

    /// The commands in Windows' own menus, in place of the details of one.
    fn create_found(&self, found: &[Found], left: i32, width: i32) {
        let note = if found.is_empty() {
            Text::OptionsFromWindowsNone
        } else {
            Text::OptionsFromWindowsNote
        };
        let note = self.translations.get(note);
        self.add_label(note, (left, MARGIN, width, LINE_HEIGHT * 2));
        if found.is_empty() {
            return;
        }
        let describe = |found: &Found| {
            let place = if found.command.files.is_empty() {
                let (_, name) = PAGES
                    .iter()
                    .find(|(page, _)| {
                        matches!(page, Page::Menu(kind) if MenuKind::ALL[*kind] == found.kind)
                    })
                    .unwrap_or(&PAGES[0]);
                self.translations.get(*name).to_string()
            } else {
                pattern::to_line(&found.command.files)
            };
            let parts = [("name", found.command.name.as_str()), ("place", place.as_str())];
            self.translations.format(Text::OptionsFromWindowsItem, &parts)
        };
        let names: Vec<String> = found.iter().map(describe).collect();
        let top = MARGIN + (LINE_HEIGHT * 2) + 6;
        let bottom = PAGE_BOTTOM - BUTTON_HEIGHT - 8;
        let list = self.add_list(Field::WindowsCommands, &names, (left, top, width, bottom - top));
        send(list, LB_SETCURSEL, 0, 0);
        self.add_button(Field::CopyCommand, Text::OptionsCopy, left, bottom + 8, 100);
    }

    fn create_address_box(&self) {
        let shell = self.options.draft.borrow().settings.shell.clone();
        let (program, arguments) = shell.chosen();
        let mut top = MARGIN;
        let note = self.translations.get(Text::OptionsShellNote);
        self.add_label(note, (LEFT, top, PAGE_WIDTH, LINE_HEIGHT * 2));
        top += (LINE_HEIGHT * 2) + 12;
        let label = |text: Text, top: i32, lines: i32| {
            let text = self.translations.get(text);
            self.add_label(text, (LEFT, top, PAGE_WIDTH, LINE_HEIGHT * lines));
        };
        label(Text::OptionsProgram, top, 1);
        top += LINE_HEIGHT + 1;
        let text = program.cloned().unwrap_or_default();
        let width = PAGE_WIDTH - 86;
        self.add_edit(
            Field::ShellProgram,
            &text,
            &Settings::default().shell.program(),
            LEFT,
            top,
            width,
        );
        self.add_button(Field::Browse, Text::OptionsBrowse, LEFT + width + 6, top - 1, 80);
        top += EDIT_HEIGHT + 8;
        label(Text::OptionsArguments, top, 1);
        top += LINE_HEIGHT + 1;
        let arguments = arguments.cloned().unwrap_or_default();
        self.add_arguments(Field::ShellArguments, &arguments, (LEFT, top, PAGE_WIDTH, 90));
        top += 96;
        label(Text::OptionsShellArgumentsNote, top, 3);
    }

    // ----- What the controls show -----

    fn is_on(&self, switch: Switch) -> bool {
        let draft = self.options.draft.borrow();
        match switch {
            Switch::Dark => draft.dark,
            Switch::Condensed => draft.condensed,
            Switch::Hidden => draft.show_hidden,
            Switch::Overlays => draft.settings.icons.overlays,
            Switch::Sounds => draft.settings.sounds.questions,
            Switch::InMenu(kind) => {
                let command = self.options.command.borrow();
                command.as_ref().is_some_and(|id| draft.settings.menu_items(kind).contains(id))
            }
        }
    }

    fn item_names(&self, kind: MenuKind) -> Vec<String> {
        let settings = &self.options.draft.borrow().settings;
        let items = settings.menu_items(kind);
        items.iter().map(|id| menu::item_name(id, settings, &self.translations)).collect()
    }

    /// Everything that can be put in a menu, by name: the dividing line, the
    /// user's own commands, and then the rest in alphabetical order.
    fn choices(&self) -> Vec<(String, String)> {
        let settings = &self.options.draft.borrow().settings;
        let named = |id: &str| (menu::item_name(id, settings, &self.translations), id.to_string());
        let mut result = vec![named(ITEM_LINE)];
        result.extend(settings.commands.keys().map(|id| named(id)));
        let commands = Command::ALL.iter().map(|command| command.id());
        let mut others: Vec<_> = SUBMENUS.iter().copied().chain(commands).map(named).collect();
        others.sort_by_key(|(name, _)| name.to_lowercase());
        result.extend(others);
        result
    }

    fn control_of(&self, field: Field) -> Option<HWND> {
        let controls = self.options.controls.borrow();
        controls.iter().find(|(_, each)| *each == field).map(|(control, _)| *control)
    }

    fn focus_field(&self, field: Field) {
        if let Some(control) = self.control_of(field) {
            // SAFETY: the control is ours.
            let _ = unsafe { SetFocus(Some(control)) };
        }
    }

    fn selected(&self, field: Field) -> Option<usize> {
        usize::try_from(send(self.control_of(field)?, LB_GETCURSEL, 0, 0)).ok()
    }

    /// Allows only the buttons that would do something.
    fn update_buttons(&self) {
        let count = match self.control_of(Field::Items) {
            Some(list) => send(list, LB_GETCOUNT, 0, 0) as usize,
            None => 0,
        };
        let item = self.selected(Field::Items);
        for (field, is_enabled) in [
            (Field::AddItem, self.selected(Field::Choices).is_some()),
            (Field::RemoveItem, item.is_some()),
            (Field::MoveUp, item.is_some_and(|item| item > 0)),
            (Field::MoveDown, item.is_some_and(|item| (item + 1) < count)),
            (Field::DeleteCommand, self.options.command.borrow().is_some()),
        ] {
            let Some(control) = self.control_of(field) else {
                continue;
            };
            // SAFETY: the control is ours.
            unsafe {
                // A button that is switched off would take the keyboard away.
                if (!is_enabled) && (GetFocus() == control) {
                    self.focus_field(Field::Items);
                }
                let _ = EnableWindow(control, is_enabled);
            }
        }
    }

    fn warn(&self, text: &str) {
        let text = wide(text);
        send(self.options.warning.get(), WM_SETTEXT, 0, text.as_ptr() as isize);
    }

    // ----- Changing the draft -----

    /// Deals with a message from a control.
    fn options_command(&self, id: usize, notification: u32, control: HWND) {
        match id {
            OK => return self.accept_options(),
            CANCEL => return self.close_options(),
            _ => {}
        }
        if self.options.is_filling.get() {
            return;
        }
        let field = {
            let controls = self.options.controls.borrow();
            id.checked_sub(FIRST_ID).and_then(|index| controls.get(index)).map(|(_, field)| *field)
        };
        let Some(field) = field else {
            return;
        };
        match field {
            Field::Pages if notification == LBN_SELCHANGE => {
                let page = self.selected(Field::Pages).and_then(|index| PAGES.get(index));
                if let Some((page, _)) = page {
                    self.options.page.set(*page);
                    self.options.found.replace(None);
                    self.rebuild_later(Field::Pages);
                }
            }
            Field::Commands if notification == LBN_SELCHANGE => {
                let position = self.selected(Field::Commands).unwrap_or_default();
                let id = {
                    let draft = self.options.draft.borrow();
                    draft.settings.commands.keys().nth(position).cloned()
                };
                self.options.command.replace(id);
                self.options.found.replace(None);
                self.rebuild_later(Field::Commands);
            }
            Field::Items | Field::Choices if notification == LBN_SELCHANGE => {
                self.update_buttons();
            }
            Field::Choices if notification == LBN_DBLCLK => self.change_menu(Field::AddItem),
            Field::WindowsCommands if notification == LBN_DBLCLK => self.copy_found_command(),
            Field::CopyCommand => self.copy_found_command(),
            Field::FromWindows => {
                // There are thousands of places to look in.
                let mailbox = Mailbox::new(self.options.window.get());
                std::thread::spawn(move || mailbox.post(WM_FOUND, windows_menu::read()));
            }
            Field::Pages
            | Field::Commands
            | Field::Items
            | Field::Choices
            | Field::WindowsCommands => {}
            Field::Switch(switch) if notification == BN_CLICKED => {
                let is_on = send(control, BM_GETCHECK, 0, 0) != 0;
                self.change_switch(switch, is_on);
            }
            Field::Switch(_) => {}
            Field::AddItem
            | Field::RemoveItem
            | Field::MoveUp
            | Field::MoveDown
            | Field::UsualItems => self.change_menu(field),
            Field::NewCommand => self.add_custom_command(),
            Field::DeleteCommand => self.delete_custom_command(),
            Field::Browse => self.browse_for(id),
            Field::EditAsText => {
                self.close_options();
                self.edit_settings();
            }
            _ if notification == EN_CHANGE => self.text_was_typed(field, control),
            _ => {}
        }
    }

    /// Creates the page again once Windows has finished with the control whose
    /// message is being handled, as that control will be destroyed.
    fn rebuild_later(&self, focus: Field) {
        self.options.next_focus.set(Some(focus));
        let window = Some(self.options.window.get());
        // SAFETY: the window is ours.
        let _ = unsafe { PostMessageW(window, WM_REBUILD, WPARAM(0), LPARAM(0)) };
    }

    fn rebuild(&self) {
        // Several changes in a row need only one new page.
        let Some(focus) = self.options.next_focus.take() else {
            return;
        };
        self.create_page();
        self.focus_field(focus);
        if let Some(name) = self.control_of(Field::CommandName) {
            send(name, EM_SETSEL, 0, -1);
        }
    }

    pub fn show_page(&self, page: Page) {
        self.options.page.set(page);
        self.create_page();
        self.focus_field(Field::Pages);
    }

    pub fn change_switch(&self, switch: Switch, is_on: bool) {
        let mut draft = self.options.draft.borrow_mut();
        match switch {
            Switch::Dark => draft.dark = is_on,
            Switch::Condensed => draft.condensed = is_on,
            Switch::Hidden => draft.show_hidden = is_on,
            Switch::Overlays => draft.settings.icons.overlays = is_on,
            Switch::Sounds => draft.settings.sounds.questions = is_on,
            Switch::InMenu(kind) => {
                let Some(id) = self.options.command.borrow().clone() else {
                    return;
                };
                let mut items = draft.settings.menu_items(kind);
                items.retain(|item| *item != id);
                if is_on {
                    items.push(id);
                }
                draft.settings.set_menu_items(kind, items);
            }
        }
    }

    fn text_was_typed(&self, field: Field, control: HWND) {
        let text = text_of_control(control);
        let line = text.trim().to_string();
        // A path copied with "Copy as path" may have quotation marks.
        let path = line.trim_matches('"').to_string();
        let arguments = || -> Vec<String> {
            text.lines().filter(|line| !line.is_empty()).map(str::to_string).collect()
        };
        {
            let mut draft = self.options.draft.borrow_mut();
            let settings = &mut draft.settings;
            let id = self.options.command.borrow().clone().unwrap_or_default();
            match field {
                Field::Program(program) if path.is_empty() => {
                    settings.programs.remove(program.id());
                }
                Field::Program(program) => {
                    settings.programs.insert(program.id().to_string(), path);
                }
                Field::ShellProgram | Field::ShellArguments => {
                    let (program, old) = settings.shell.chosen();
                    let (program, old) = (program.cloned(), old.cloned());
                    if field == Field::ShellProgram {
                        settings.shell.choose(&path, old.unwrap_or_default());
                    } else {
                        settings.shell.choose(&program.unwrap_or_default(), arguments());
                    }
                }
                _ => {
                    let Some(command) = settings.commands.get_mut(&id) else {
                        return;
                    };
                    match field {
                        Field::CommandName => command.name = line.clone(),
                        Field::CommandProgram => command.program = path,
                        Field::CommandArguments => command.arguments = arguments(),
                        Field::CommandFiles => command.files = pattern::from_line(&line),
                        _ => {}
                    }
                }
            }
        }
        if field == Field::CommandName {
            self.rename_in_list(&line);
        }
    }

    /// Shows the new name of a command in the list beside it.
    fn rename_in_list(&self, name: &str) {
        let list = self.control_of(Field::Commands);
        let Some((list, position)) = list.zip(self.selected(Field::Commands)) else {
            return;
        };
        let name = wide(name);
        send(list, LB_DELETESTRING, position, 0);
        send(list, LB_INSERTSTRING, position, name.as_ptr() as isize);
        send(list, LB_SETCURSEL, position, 0);
    }

    fn change_menu(&self, field: Field) {
        let Page::Menu(kind) = self.options.page.get() else {
            return;
        };
        let kind = MenuKind::ALL[kind];
        let mut items = self.options.draft.borrow().settings.menu_items(kind);
        let chosen = self.selected(Field::Items);
        let last = items.len().saturating_sub(1);
        // The item to select afterwards.
        let next = match (field, chosen) {
            (Field::AddItem, _) => {
                let choice = self.selected(Field::Choices);
                let Some((_, id)) = choice.and_then(|index| self.choices().into_iter().nth(index))
                else {
                    return;
                };
                // Add it after the selected one, or at the end.
                let position = chosen.map_or(items.len(), |chosen| chosen + 1);
                items.insert(position, id);
                Some(position)
            }
            (Field::RemoveItem, Some(chosen)) => {
                items.remove(chosen);
                (!items.is_empty()).then(|| chosen.min(items.len() - 1))
            }
            (Field::MoveUp, Some(chosen)) if chosen > 0 => {
                items.swap(chosen, chosen - 1);
                Some(chosen - 1)
            }
            (Field::MoveDown, Some(chosen)) if chosen < last => {
                items.swap(chosen, chosen + 1);
                Some(chosen + 1)
            }
            (Field::UsualItems, _) => {
                items = kind.usual_items().iter().map(|item| item.to_string()).collect();
                None
            }
            _ => return,
        };
        self.options.draft.borrow_mut().settings.set_menu_items(kind, items);
        if let Some(list) = self.control_of(Field::Items) {
            let top = send(list, LB_GETTOPINDEX, 0, 0) as usize;
            send(list, WM_SETREDRAW, 0, 0);
            fill_list(list, &self.item_names(kind));
            send(list, LB_SETTOPINDEX, top, 0);
            send(list, LB_SETCURSEL, next.unwrap_or(usize::MAX), 0);
            send(list, WM_SETREDRAW, 1, 0);
            // SAFETY: the control is ours.
            let _ = unsafe { InvalidateRect(Some(list), None, true) };
        }
        self.update_buttons();
    }

    fn add_custom_command(&self) {
        let command = CustomCommand {
            name: self.translations.get(Text::OptionsNewName).to_string(),
            program: String::new(),
            arguments: vec!["{paths}".to_string()],
            files: Vec::new(),
        };
        self.start_command(command, MenuKind::File);
    }

    /// Copies the chosen command from Windows' own menus, to be changed.
    fn copy_found_command(&self) {
        let found = {
            let found = self.options.found.borrow();
            let chosen = self.selected(Field::WindowsCommands);
            chosen.and_then(|index| found.as_ref()?.get(index).cloned())
        };
        if let Some(Found { command, kind }) = found {
            self.start_command(command, kind);
        }
    }

    fn show_found_commands(&self, found: Vec<Found>) {
        // Another page may have been chosen since.
        if self.options.page.get() == Page::Commands {
            self.options.found.replace(Some(found));
            self.rebuild_later(Field::WindowsCommands);
        }
    }

    /// Adds a command to the draft, and shows its details.
    fn start_command(&self, command: CustomCommand, kind: MenuKind) {
        self.options.found.replace(None);
        {
            let mut draft = self.options.draft.borrow_mut();
            let id = settings_edit::new_command_id(&command.name, &draft.settings);
            draft.settings.commands.insert(id.clone(), command);
            self.options.command.replace(Some(id));
        }
        // It would otherwise seem to have no effect.
        self.change_switch(Switch::InMenu(kind), true);
        self.rebuild_later(Field::CommandName);
    }

    fn delete_custom_command(&self) {
        self.options.found.replace(None);
        let Some(id) = self.options.command.take() else {
            return;
        };
        {
            let mut draft = self.options.draft.borrow_mut();
            draft.settings.commands.remove(&id);
            for kind in MenuKind::ALL {
                let mut items = draft.settings.menu_items(*kind);
                items.retain(|item| *item != id);
                draft.settings.set_menu_items(*kind, items);
            }
            self.options.command.replace(draft.settings.commands.keys().next().cloned());
        }
        self.rebuild_later(Field::Commands);
    }

    /// Asks for the file whose path belongs in the box before a button.
    fn browse_for(&self, id: usize) {
        let edit = {
            let controls = self.options.controls.borrow();
            let before = (id - FIRST_ID).checked_sub(1);
            before.and_then(|index| controls.get(index)).map(|(control, _)| *control)
        };
        if let Some(edit) = edit {
            self.options.browsing.set(edit);
            file_chooser::ask(self.options.window.get(), WM_FILE_CHOSEN);
        }
    }

    fn file_was_chosen(&self, path: &str) {
        let edit = self.options.browsing.take();
        // Another page may have been chosen since.
        let is_shown = self.options.controls.borrow().iter().any(|(control, _)| *control == edit);
        if is_shown && (!path.is_empty()) {
            let path = wide(path);
            send(edit, WM_SETTEXT, 0, path.as_ptr() as isize);
        }
    }

    // ----- Applying the draft -----

    /// Writes the settings, and closes the window if that works.
    pub fn accept_options(&self) {
        let (before, mut after) = {
            let (before, after) = (self.options.before.borrow(), self.options.draft.borrow());
            (before.settings.clone(), after.settings.clone())
        };
        if let Some(Problem::ShellWithoutCommand) = after.shell.problem() {
            self.show_page(Page::AddressBox);
            self.warn(self.translations.get(Text::OptionsShellProblem));
            self.focus_field(Field::ShellArguments);
            return;
        }
        let unfinished = after
            .commands
            .iter()
            .find(|(_, command)| command.name.is_empty() || command.program.is_empty());
        if let Some((id, _)) = unfinished {
            self.options.command.replace(Some(id.clone()));
            self.options.found.replace(None);
            self.show_page(Page::Commands);
            self.warn(self.translations.get(Text::OptionsCommandProblem));
            return;
        }
        if before == after {
            self.options_were_saved(Ok(()));
            return;
        }
        settings_edit::name_new_commands(&before, &mut after);
        // The file may be on a slow drive.
        let mailbox = Mailbox::new(self.options.window.get());
        let file = self.external.settings_file.clone();
        std::thread::spawn(move || {
            let text = match std::fs::read_to_string(&file) {
                Ok(text) => Ok(text),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    Ok(Settings::example(aptus_core::system::System::Windows).replace('\n', "\r\n"))
                }
                Err(error) => Err(error.to_string()),
            };
            let result = text
                .and_then(|text| {
                    let text = text.trim_start_matches('\u{feff}');
                    settings_edit::edited(text, &before, &after)
                })
                .and_then(|text| {
                    aptus_core::store::save(&file, &text).map_err(|error| error.to_string())
                });
            mailbox.post(WM_SAVED, result);
        });
    }

    fn options_were_saved(&self, result: std::result::Result<(), String>) {
        if let Err(reason) = result {
            crate::log::write(&format!("Could not save the settings: {reason}"));
            // Only the first line of a long explanation fits.
            let reason = reason.lines().next().unwrap_or_default();
            let text = self.translations.format(Text::OptionsNotSaved, &[("reason", reason)]);
            self.warn(&text);
            return;
        }
        let (before, after) = (self.options.before.take(), self.options.draft.take());
        self.close_options();
        for (command, is_changed) in [
            (Command::DarkMode, before.dark != after.dark),
            (Command::CondensedText, before.condensed != after.condensed),
            (Command::ShowHidden, before.show_hidden != after.show_hidden),
        ] {
            if is_changed {
                self.run(command);
            }
        }
        self.check_settings();
    }

    /// Whether the window is open, for the self-test.
    pub fn has_options(&self) -> bool {
        !self.options.window.get().is_invalid()
    }

    fn add_switch_at(&self, switch: Switch, text: &str, left: i32, top: i32) {
        self.add_switch(switch, text, top);
        if let Some(control) = self.control_of(Field::Switch(switch)) {
            let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            let (left, top) = (self.scale(left), self.scale(top));
            // SAFETY: the control is ours.
            let _ = unsafe { SetWindowPos(control, None, left, top, 0, 0, flags) };
        }
    }
}

/// Finds the window, for the self-test.
pub fn find() -> Result<HWND> {
    // SAFETY: the name is a static string.
    unsafe { FindWindowW(CLASS, None) }
}

fn fill_list(list: HWND, items: &[String]) {
    send(list, LB_RESETCONTENT, 0, 0);
    for item in items {
        let item = wide(item);
        send(list, LB_ADDSTRING, 0, item.as_ptr() as isize);
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let Some(app) = APP.get() else {
        return DefWindowProcW(window, message, wparam, lparam);
    };
    match message {
        WM_COMMAND => {
            let (id, notification) = (wparam.0 & 0xFFFF, ((wparam.0 >> 16) & 0xFFFF) as u32);
            app.options_command(id, notification, HWND(lparam.0 as *mut _));
            HANDLED
        }
        WM_SAVED => {
            app.options_were_saved(receive(lparam));
            HANDLED
        }
        WM_FILE_CHOSEN => {
            app.file_was_chosen(&receive::<String>(lparam));
            HANDLED
        }
        WM_FOUND => {
            app.show_found_commands(receive(lparam));
            HANDLED
        }
        WM_REBUILD => {
            app.rebuild();
            HANDLED
        }
        WM_CLOSE => {
            app.close_options();
            HANDLED
        }
        WM_ERASEBKGND => {
            let mut area = RECT::default();
            let _ = GetClientRect(window, &mut area);
            FillRect(HDC(wparam.0 as *mut _), &area, app.theme().panel);
            LRESULT(1)
        }
        // Labels and buttons stand on the window, and boxes are lighter.
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let theme = app.theme();
            let dc = HDC(wparam.0 as *mut _);
            let is_box = (message == WM_CTLCOLOREDIT) || (message == WM_CTLCOLORLISTBOX);
            let is_warning = lparam.0 == (app.options.warning.get().0 as isize);
            let (brush, background) = if is_box {
                (theme.background, theme.colours.background)
            } else {
                (theme.panel, theme.colours.panel)
            };
            let text = if is_warning { theme.colours.pin } else { theme.colours.text };
            SetTextColor(dc, text);
            SetBkColor(dc, background);
            LRESULT(brush.0 as isize)
        }
        _ => DefWindowProcW(window, message, wparam, lparam),
    }
}

/// Draws a box that can be ticked, and its name, in the colours of Aptus.
unsafe fn draw_switch(app: &App, control: HWND, dc: HDC) {
    let (theme, fonts) = (app.theme(), app.fonts());
    let mut area = RECT::default();
    let _ = GetClientRect(control, &mut area);
    FillRect(dc, &area, theme.panel);
    let (size, middle) = (app.scale(15), (area.top + area.bottom) / 2);
    let top = middle - (size / 2);
    let square = RECT { left: app.scale(2), top, right: app.scale(2) + size, bottom: top + size };
    FillRect(dc, &square, theme.background);
    let border = CreateSolidBrush(theme.colours.faint_text);
    FrameRect(dc, &square, border);
    let _ = DeleteObject(border.into());
    if send(control, BM_GETCHECK, 0, 0) != 0 {
        let (x, step) = (square.left + app.scale(4), app.scale(3));
        let tick = [(x, middle), (x + step, middle + step), (x + (step * 3), middle - step)];
        app.draw_lines(dc, &tick, theme.colours.text, app.scale(2));
    }
    let name = text_of_control(control);
    let place = RECT { left: square.right + app.scale(7), ..area };
    let format = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX;
    draw_text(dc, &name, fonts.regular, theme.colours.text, place, format);
    if GetFocus() == control {
        let right = place.left + app.text_width(&name) + app.scale(3);
        let around = RECT { left: place.left - app.scale(3), right, ..area };
        SetTextColor(dc, theme.colours.text);
        SetBkColor(dc, theme.colours.panel);
        let _ = DrawFocusRect(dc, &around);
    }
}

unsafe extern "system" fn switch_procedure(
    control: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let Some(app) = APP.get() else {
        return DefSubclassProc(control, message, wparam, lparam);
    };
    match message {
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(control, &mut paint);
            draw_switch(app, control, dc);
            let _ = EndPaint(control, &paint);
            HANDLED
        }
        WM_ERASEBKGND => LRESULT(1),
        // Windows draws some changes at once, so draw over them.
        BM_SETCHECK | BM_SETSTATE | WM_SETFOCUS | WM_KILLFOCUS | WM_LBUTTONDOWN | WM_LBUTTONUP
        | WM_MOUSEMOVE | WM_MOUSELEAVE | WM_ENABLE => {
            let result = DefSubclassProc(control, message, wparam, lparam);
            if IsWindow(Some(control)).as_bool() {
                let _ = InvalidateRect(Some(control), None, false);
            }
            result
        }
        _ => DefSubclassProc(control, message, wparam, lparam),
    }
}
