//! Writes `crates/engine/src/props/catalog.rs` from voidtools' ES headers.
//!
//! ```text
//! cargo run -p gf-engine --example gen_props -- reference/src-es/ES-1.1.1.40/src
//! ```
//!
//! The folder holds `Everything3.h` and `property_name_to_id_macro.h` (ES
//! 1.1.1.40, MIT licensed). Only the two headers are read; nothing in the
//! folder is run.

use std::path::Path;

#[path = "../src/props/generate.rs"]
mod generate;

fn main() {
    let Some(dir) = std::env::args().nth(1) else {
        eprintln!("usage: gen_props <folder with Everything3.h and property_name_to_id_macro.h>");
        std::process::exit(2);
    };
    let dir = Path::new(&dir);
    let read = |name: &str| {
        std::fs::read_to_string(dir.join(name)).unwrap_or_else(|e| {
            eprintln!("{}: {e}", dir.join(name).display());
            std::process::exit(1);
        })
    };
    let source =
        match generate::generate(&read("Everything3.h"), &read("property_name_to_id_macro.h")) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        };
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/props/catalog.rs");
    if let Err(e) = std::fs::write(&out, source) {
        eprintln!("{}: {e}", out.display());
        std::process::exit(1);
    }
    println!("wrote {}", out.display());
}
