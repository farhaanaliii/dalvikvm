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

use dalvikvm::interp::execute_method;

fn main() {
    let bytes = dexbuild::build_example_dex();
    println!("embed_dex: built a {} byte dex in memory", bytes.len());

    let dex = common::parse_dex("embed_dex", &bytes, "the hand-built dex did not parse");

    let mut vm = common::vm_with_dex(&dex);

    let (proto, code) =
        common::find_direct_method_or_exit("embed_dex", &dex, dexbuild::CLASS_DESC, "main");

    let args_array_id = common::alloc_string_array(&mut vm, Vec::new());

    common::initialize_class_or_exit("embed_dex", &mut vm, dexbuild::CLASS_DESC);

    if let Err(err) = execute_method(
        &mut vm,
        &dex,
        dexbuild::CLASS_DESC,
        "main",
        &proto,
        &code,
        &[args_array_id],
    ) {
        common::fail("embed_dex", format!("main threw: {err}"));
    }
}
