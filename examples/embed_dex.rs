//! Advanced: embed the VM in a Rust program and run a dex
//! that never touches disk. The dex bytes are assembled in
//! code by the shared builder in `examples/shared/dexbuild.rs`
//! (the one shared piece left, because hand-assembling a dex
//! is the advanced part) - no file, no arguments.
//!
//! Run:
//!
//! ```sh
//! cargo run --example embed_dex
//! ```
//!
//! Expected output:
//!
//! ```text
//! embed_dex: built a 952 byte dex in memory
//! Hello from a hand-built dex!
//! ```

#[path = "shared/dexbuild.rs"]
#[allow(dead_code)]
mod dexbuild;

use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::Vm;

fn main() {
    let bytes = dexbuild::build_example_dex();
    println!("embed_dex: built a {} byte dex in memory", bytes.len());

    let dex = Arc::new(DexFile::parse(&bytes).expect("embed_dex: hand-built dex did not parse"));
    let mut vm = Vm::builder().dex(dex).build();
    vm.run_main(dexbuild::CLASS_DESC, &[]).expect("embed_dex: main threw");
}
