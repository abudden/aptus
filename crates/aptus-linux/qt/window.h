// The functions that the Rust part calls.  Each is described in
// src/bridge.rs.
#pragma once

#include "rust/cxx.h"

namespace aptus {

// These are defined in src/bridge.rs.
struct TabLook;
struct TreeLook;
struct MenuLook;
struct Button;
struct ListState;
struct WindowPlace;
struct Explanation;
struct ListData;

void start(rust::Slice<const std::uint8_t> regular, rust::Slice<const std::uint8_t> bold,
           rust::Slice<const std::uint8_t> condensed,
           rust::Slice<const std::uint8_t> condensed_bold);
void create_window(rust::Slice<const std::uint8_t> icon, WindowPlace place,
                   std::int32_t tree_width, rust::Slice<const std::int32_t> columns);
void show_window();
void run();
void quit();
void stop();
void wake();
void set_timer(std::int32_t milliseconds);
void come_forward(rust::Str token);
WindowPlace window_place();
void apply_theme(bool is_dark, bool is_condensed);

void show_title(rust::Str text);
void show_buttons(rust::Slice<const Button> buttons);
void show_address(rust::Str text);
rust::String address_text();
bool address_has_focus();
void edit_address();
void show_tabs(rust::Slice<const TabLook> tabs, std::int32_t active);
void show_tree(rust::Slice<const TreeLook> rows, bool is_visible, bool pins_stay, bool reveal);
void show_list(rust::Box<ListData> list, const ListState &state, std::int32_t sort_column,
               bool descending);
void show_explanation(const Explanation &explanation);
void hide_explanation();
ListState list_state();
void select_rows(rust::Slice<const std::int32_t> rows);
void focus_list();
void show_cut(rust::Slice<const std::int32_t> rows);
void show_status(rust::Str text, bool is_warning);

void show_menu(rust::Slice<const MenuLook> items);
void edit_tab(std::int32_t index, rust::Str text);
void edit_name(rust::Str tree_place, rust::Str name, std::int32_t selected);
void end_editing();
void show_report(std::int32_t number, rust::Str title, rust::Str text);
bool update_report(std::int32_t number, rust::Str text);
void ask(std::int32_t number, rust::Str title, rust::Str text,
         rust::Slice<const rust::String> buttons, rust::Str for_all);
void choose_program(rust::Str title, rust::Slice<const rust::String> names,
                    rust::Slice<const rust::String> icons, rust::Str always);
void show_progress(std::int32_t number, rust::Str title, rust::Str name, std::int32_t permille);
void hide_progress(std::int32_t number);

void copy_files(rust::Str uris, rust::Str desktop_text, rust::Str plain_text, bool is_cut);
void copy_text(rust::Str text);
void clear_clipboard();
bool clipboard_has_files();
rust::String clipboard_files();

rust::String local_time();
rust::String time_text(std::int64_t seconds);
rust::Vec<rust::String> mime_types(rust::Str path, bool looks_inside);
rust::String type_name(rust::Str name);

void process_events(std::int32_t milliseconds);
void press_keys(rust::Str keys);
void type_address(rust::Str text);
bool save_picture(rust::Str path);

} // namespace aptus
