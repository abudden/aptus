//! Compiles the C++ part of the window, and tells the program its version.

#[path = "../git_version.rs"]
mod git_version;

fn main() {
    git_version::set_version();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("linux") {
        return;
    }
    // The program only works on computers with at least the version of Qt that
    // it was built with, so the scripts use an old one.
    let qt = pkg_config::Config::new()
        .atleast_version("6.4")
        .probe("Qt6Widgets")
        .expect("Qt 6.4 or later is needed: see docs/building.md");
    let sources = ["window.cpp", "list.cpp", "tree.cpp", "tabs.cpp", "theme.cpp", "files.cpp"];
    cxx_build::bridge("src/bridge.rs")
        .files(sources.iter().map(|name| format!("qt/{name}")))
        .includes(&qt.include_paths)
        .std("c++17")
        .flag("-fPIC")
        .warnings(true)
        .define("QT_NO_KEYWORDS", None)
        .compile("aptus-qt");
    println!("cargo:rerun-if-changed=qt");
    println!("cargo:rerun-if-changed=src/bridge.rs");
}
