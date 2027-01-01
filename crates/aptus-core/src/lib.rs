//! Platform-independent logic for Aptus Explorer.
//!
//! Nothing in this crate may depend on Windows, so that all of it can be
//! tested on Linux and shared by the front ends for Windows and Linux.

pub mod address;
pub mod archive;
pub mod bookmarks;
pub mod command;
pub mod file_list;
pub mod format;
pub mod helper_protocol;
pub mod i18n;
pub mod linux_apps;
pub mod linux_files;
pub mod linux_path;
pub mod linux_places;
pub mod linux_programs;
pub mod listings;
pub mod location;
pub mod menu;
pub mod nodus_draw;
pub mod operation;
pub mod pattern;
pub mod phone;
pub mod programs;
pub mod session;
pub mod settings;
pub mod settings_edit;
pub mod state;
pub mod store;
pub mod system;
pub mod tab_rows;
pub mod timing;
pub mod tree;
pub mod version;
pub mod windows_menu;
pub mod windows_path;
