//! Links the libghostty-vt static library that `fetch-libghostty.sh` built
//! under the target directory, and generates the bindings from its
//! headers. Never downloads or builds libghostty itself.

use std::path::{Path, PathBuf};

const FETCH: &str = "editor/term/fetch-libghostty.sh";

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let pin_file = manifest.join("GHOSTTY_COMMIT");
    println!("cargo:rerun-if-changed={}", pin_file.display());
    println!("cargo:rerun-if-env-changed=GHOSTTY_VT_DIR");
    let pin = std::fs::read_to_string(&pin_file).expect("editor/term/GHOSTTY_COMMIT is missing");
    let pin = pin.trim();

    let install = install_dir();
    let stamp = install.join("ghostty-commit");
    let lib = install.join("lib/libghostty-vt.a");
    println!("cargo:rerun-if-changed={}", stamp.display());
    println!("cargo:rerun-if-changed={}", lib.display());
    let built = std::fs::read_to_string(&stamp).ok();
    match built.as_deref().map(str::trim) {
        Some(commit) if commit == pin && lib.is_file() => {}
        Some(commit) if commit != pin => fail(&format!(
            "libghostty-vt under {} is {commit}, the pin is {pin}: run CARGO_TARGET_DIR=<target> {FETCH}",
            install.display()
        )),
        _ => fail(&format!("libghostty-vt is not built at {}: run CARGO_TARGET_DIR=<target> {FETCH}", install.display())),
    }

    // The install's lib/ also holds the dylib, which the macOS linker would
    // prefer: link from a directory that has only the static archive.
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let static_dir = out_dir.join("static");
    let _ = std::fs::remove_dir_all(&static_dir);
    std::fs::create_dir_all(&static_dir).expect("creating OUT_DIR/static");
    std::os::unix::fs::symlink(&lib, static_dir.join("libghostty-vt.a")).expect("linking libghostty-vt.a into OUT_DIR");
    println!("cargo:rustc-link-search=native={}", static_dir.display());
    println!("cargo:rustc-link-lib=static=ghostty-vt");

    let include = install.join("include");
    let out = out_dir.join("ghostty_vt.rs");
    bindgen::Builder::default()
        .header(include.join("ghostty/vt.h").to_string_lossy())
        .clang_arg(format!("-I{}", include.display()))
        .clang_arg("-DGHOSTTY_STATIC")
        .allowlist_function("ghostty_.*")
        .allowlist_type("Ghostty.*")
        .allowlist_var("GHOSTTY_.*")
        .default_enum_style(bindgen::EnumVariation::Consts)
        .prepend_enum_name(false)
        .derive_default(true)
        .layout_tests(true)
        // Evaluates the casted macros (`GHOSTTY_STYLE_FLAG_*`) with clang.
        .clang_macro_fallback()
        .generate()
        .unwrap_or_else(|e| fail(&format!("generating bindings from {}: {e}", include.display())))
        .write_to_file(&out)
        .expect("writing bindings");
}

/// `$GHOSTTY_VT_DIR`, else the first `libghostty/install` that has been
/// built in the target directory or above it, else where it should be.
fn install_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("GHOSTTY_VT_DIR") {
        return PathBuf::from(dir);
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let target = std::env::var("CARGO_TARGET_DIR").map(PathBuf::from).ok();
    let starts: Vec<&Path> = target.iter().map(PathBuf::as_path).chain([out.as_path()]).collect();
    for start in &starts {
        for dir in start.ancestors() {
            let install = dir.join("libghostty/install");
            if install.join("ghostty-commit").is_file() {
                return install;
            }
        }
    }
    match target {
        Some(target) => target.join("libghostty/install"),
        None => out.ancestors().nth(4).unwrap_or(&out).join("libghostty/install"),
    }
}

fn fail(message: &str) -> ! {
    eprintln!("error: {message}");
    println!("cargo:warning={message}");
    std::process::exit(1)
}
