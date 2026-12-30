//! Stand-in for the C compiler, `ar` and `pkg-config` (see cross-check.ps1).
//!
//! `cargo check` only type-checks Rust and never links, but the build scripts of
//! some libraries still insist on compiling a bit of C or asking for system
//! libraries. This program tells them what they want to hear.

use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |flag: &str| args.iter().any(|a| a == flag);

    // pkg-config: every library exists in a very new version, without any flags.
    if has("--modversion") {
        println!("99.0.0");
        return;
    }
    if has("--libs") || has("--cflags") || has("--exists") {
        println!();
        return;
    }
    // Preprocessor run of openssl-sys: "which OpenSSL version is this?"
    if has("-E") {
        println!("RUST_VERSION_NEW_OPENSSL_3_0_0");
        return;
    }
    // Compiler: create the (empty) output file.
    if let Some(i) = args.iter().position(|a| a == "-o")
        && let Some(out) = args.get(i + 1)
    {
        let _ = std::fs::write(out, b"");
        return;
    }
    // ar: create the (empty) archive.
    if let Some(lib) = args.iter().find(|a| a.ends_with(".a")) {
        let _ = std::fs::write(Path::new(lib), b"");
    }
}
