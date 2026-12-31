//! Embeds the application manifest in the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=aptus.rc");
    println!("cargo:rerun-if-changed=aptus.manifest");
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        embed_resource::compile("aptus.rc", embed_resource::NONE).manifest_required().unwrap();
    }
}
