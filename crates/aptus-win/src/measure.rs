//! Folder reading measurements, run on a background thread.

use aptus_core::file_list::{Arrangement, FileList};
use aptus_core::timing;
use std::fs::{self, File};
use std::io;
use std::path::PathBuf;
use std::time::Instant;

const RUNS: usize = 5;

/// A temporary folder that is removed when dropped, even after an error.
struct TemporaryFolder(PathBuf);

impl TemporaryFolder {
    fn create(label: usize) -> io::Result<TemporaryFolder> {
        let name = format!("aptus-measure-{}-{label}", std::process::id());
        let path = std::env::temp_dir().join(name);
        // This fails if the folder exists, so we can never fill, and later
        // delete, a folder that belongs to something else.
        fs::create_dir(&path)?;
        Ok(TemporaryFolder(path))
    }
}

impl Drop for TemporaryFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Times reading and sorting folders of 1,000 and 10,000 empty files.
///
/// Returns lines for the log.  The files were only just created, so Windows
/// has them cached: a folder not visited recently will be slower.
pub fn folder_reading() -> io::Result<Vec<String>> {
    let mut lines = Vec::new();
    for count in [1_000, 10_000] {
        let folder = TemporaryFolder::create(count)?;
        for index in 0..count {
            File::create(folder.0.join(format!("file {index:05}.txt")))?;
        }
        let mut samples = Vec::new();
        for _ in 0..RUNS {
            let start = Instant::now();
            let list =
                FileList::new(crate::files::read_folder(&folder.0)?, &Arrangement::default());
            samples.push(start.elapsed());
            if list.entry_count() != count {
                return Err(io::Error::other("the folder listing was incomplete"));
            }
        }
        lines.push(format!(
            "Read and sort {} files: {}",
            aptus_core::format::count(count as u64),
            timing::summary(&samples).unwrap_or_default()
        ));
    }
    Ok(lines)
}
