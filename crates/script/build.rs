//! Compiles `native/codegen.cpp`, which reaches what Luau's code generator offers in C++
//! alone, against the sources of the Luau that `mlua` builds.
//!
//! It runs on the machine that builds, where the crate's own rules do not hold.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// The crate that carries Luau's sources. Its folder is named for it and its version
/// in Cargo's registry, and for it alone among vendored crates.
const SOURCES: &str = "luau0-src";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=native/codegen.cpp");
    // A browser runs no code but its own.
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("wasm32") {
        return;
    }
    let luau = luau().expect("the sources of Luau that `mlua` depends on");
    println!("cargo:rerun-if-changed={}", luau.display());
    // The flags `luau0-src` is given, which change what Luau's headers say.
    println!("cargo:rerun-if-env-changed=LUAU_CXXFLAGS");
    let mut build = cc::Build::new();
    for flag in std::env::var("LUAU_CXXFLAGS")
        .iter()
        .flat_map(|flags| flags.split_whitespace())
    {
        build.flag(flag);
    }
    build
        .cpp(true)
        .std("c++17")
        .warnings(false)
        // As `luau0-src` compiles the rest of it.
        .define("LUAI_MAXCSTACK", "1000000")
        .define("LUA_VECTOR_SIZE", "3")
        .define("LUA_API", "extern \"C\"")
        .include(luau.join("CodeGen/include"))
        .include(luau.join("Common/include"))
        .include(luau.join("VM/include"))
        .include(luau.join("VM/src"))
        .file("native/codegen.cpp")
        .compile("placewright_codegen");
}

/// Where the sources are, as Cargo tells.
fn luau() -> Option<PathBuf> {
    // Off the network it needs every crate of every platform to be here, which a machine that
    // has built for one alone lacks.
    let told = metadata(&["--offline"]).or_else(|| metadata(&[]))?;
    let manifest = told
        .split("\"manifest_path\":\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .map(|path| path.replace("\\\\", "/"))
        .find(|path| {
            let folder = Path::new(path).parent().and_then(Path::file_name);
            folder.is_some_and(|name| {
                let name = name.to_string_lossy();
                let version = name.strip_prefix(SOURCES);
                version.is_some_and(|version| version.is_empty() || version.starts_with('-'))
            })
        })?;
    Some(Path::new(&manifest).parent()?.join("luau"))
}

fn metadata(more: &[&str]) -> Option<String> {
    let told = Command::new(std::env::var_os("CARGO")?)
        .args(["metadata", "--format-version", "1", "--locked"])
        .args(more)
        .output()
        .ok()?;
    let text = String::from_utf8(told.stdout).ok()?;
    told.status.success().then_some(text)
}
