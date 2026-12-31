//! Saving text files so that a crash cannot destroy them.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Adds to the end of a file's name, as in `aptus-state.toml.backup`.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Replaces a file, keeping the previous version as a backup.
///
/// The new text is written to a separate file first.  At every moment either
/// the file or its backup is complete.
pub fn save(path: &Path, text: &str) -> io::Result<()> {
    let temporary = with_suffix(path, ".new");
    let mut file = File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    // Without this, a power failure could leave an empty file behind.
    file.sync_all()?;
    drop(file);
    if path.exists() {
        fs::rename(path, with_suffix(path, ".backup"))?;
    }
    fs::rename(&temporary, path)
}

/// Loads a file with `parse`, falling back to its backup if the file is
/// missing or `parse` rejects it.
pub fn load<T>(path: &Path, parse: impl Fn(&str) -> Option<T>) -> Option<T> {
    [path.to_path_buf(), with_suffix(path, ".backup")]
        .iter()
        .find_map(|candidate| parse(&fs::read_to_string(candidate).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new folder that is removed at the end of the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("aptus-{}-{name}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn parse(text: &str) -> Option<String> {
        text.starts_with("good").then(|| text.to_string())
    }

    #[test]
    fn saves_and_falls_back_to_the_backup() {
        let folder = Folder::new("store");
        let path = folder.0.join("state.toml");
        assert_eq!(load(&path, parse), None);
        save(&path, "good 1").unwrap();
        save(&path, "good 2").unwrap();
        assert_eq!(load(&path, parse).as_deref(), Some("good 2"));
        // A damaged file.
        fs::write(&path, "ba").unwrap();
        assert_eq!(load(&path, parse).as_deref(), Some("good 1"));
        // A crash between the two renames leaves only the backup.
        fs::remove_file(&path).unwrap();
        assert_eq!(load(&path, parse).as_deref(), Some("good 1"));
    }
}
