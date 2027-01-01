//! Platform-independent logic for Aptus Explorer.
//!
//! Nothing in this crate may depend on Windows, so that all of it can be
//! tested on Linux and reused by a future Linux front end.

pub mod file_list;
pub mod format;
pub mod helper_protocol;
pub mod i18n;
pub mod timing;
pub mod windows_path;
