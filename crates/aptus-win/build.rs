//! Embeds the application manifest and icon in the Windows executable, and
//! tells it which version it is.

#[path = "../git_version.rs"]
mod git_version;

fn main() {
    println!("cargo:rerun-if-changed=aptus.rc");
    println!("cargo:rerun-if-changed=aptus.manifest");
    println!("cargo:rerun-if-changed=icon/aptus.ico");
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        embed_resource::compile("aptus.rc", embed_resource::NONE).manifest_required().unwrap();
    }

    git_version::set_version();
}
