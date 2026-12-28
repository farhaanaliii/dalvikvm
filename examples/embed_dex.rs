//! Embed the VM in a Rust program and run a dex that never touches disk.
//!
//! The dex bytes are assembled in code by the shared builder in
//! `examples/shared/dexbuild.rs` - no file, no command-line arguments:
//!
//! ```sh
//! cargo run --release --example embed_dex
//! ```

#[path = "shared/common.rs"]
#[allow(dead_code)]
mod common;
#[path = "shared/dexbuild.rs"]
#[allow(dead_code)]
mod dexbuild;

fn main() {
    let bytes = dexbuild::build_example_dex();
    println!("embed_dex: built a {} byte dex in memory", bytes.len());
    let dex = common::parse_dex("embed_dex", &bytes, "the hand-built dex did not parse");
    common::run_main("embed_dex", &dex, dexbuild::CLASS_DESC);
}
