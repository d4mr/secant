//! Compiles the few lines of C the host needs: the system's log and its
//! signposts are macros, not functions.

fn main() {
    println!("cargo:rerun-if-changed=src/c/log.c");
    println!("cargo:rerun-if-changed=build.rs");
    // docs.rs has no iOS SDK to compile it with, and nothing links there.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") && std::env::var_os("DOCS_RS").is_none() {
        cc::Build::new().file("src/c/log.c").compile("secant_ios_log");
    }
}
