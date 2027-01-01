//! Embeds the application manifest and icon in the Windows executable, and
//! tells it which version it is.

use std::path::Path;
use std::process::Command;

// The core cannot be used here without compiling it twice.
#[path = "../aptus-core/src/version.rs"]
#[allow(dead_code)]
mod version;

/// The top of the repository, seen from this crate.
const TOP: &str = "../..";

fn main() {
    println!("cargo:rerun-if-changed=aptus.rc");
    println!("cargo:rerun-if-changed=aptus.manifest");
    println!("cargo:rerun-if-changed=icon/aptus.ico");
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        embed_resource::compile("aptus.rc", embed_resource::NONE).manifest_required().unwrap();
    }

    let described = git(&["describe", "--tags", "--long", "--always", "--abbrev=12", "--dirty=+"]);
    println!("cargo:rustc-env=APTUS_VERSION={}", version::from_git(described.as_deref()));
    watch_for_new_versions();
}

/// Runs Git, and returns what it says if it succeeds.
fn git(arguments: &[&str]) -> Option<String> {
    let result = Command::new("git")
        // In a container, the files can seem to belong to somebody else, which
        // Git would refuse.  This only reads.
        .args(["-c", "safe.directory=*"])
        .args(arguments)
        .current_dir(TOP)
        // Leave the repository exactly as it is.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .ok()?;
    result.status.success().then(|| String::from_utf8_lossy(&result.stdout).trim().to_string())
}

/// Has Cargo run this again when the version may have changed: after a commit,
/// a change of branch, a new tag, or a change to the source code.
fn watch_for_new_versions() {
    let mut paths = ["crates", "Cargo.toml", "Cargo.lock"].map(str::to_string).to_vec();
    for name in ["HEAD", "logs/HEAD", "refs/tags", "packed-refs"] {
        // These are somewhere else if this is one of several working trees.
        paths.extend(git(&["rev-parse", "--git-path", name]));
    }
    for path in paths {
        let path = Path::new(TOP).join(path);
        // Cargo would run this every time for a path that does not exist.
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
}
