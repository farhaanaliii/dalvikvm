//! Advanced: call individual dex methods from Rust and read
//! the results back. Uses the same hand-built dex as
//! `embed_dex` (see `examples/shared/dexbuild.rs`): `add`
//! returns an int, `greet` returns a String object on the VM
//! heap, and `boom` throws - which is how a Java exception
//! surfaces on the Rust side, as the `Err` of
//! `execute_method`.
//!
//! Run:
//!
//! ```sh
//! cargo run --example invoke_method
//! ```
//!
//! Expected output:
//!
//! ```text
//! add(19, 23) = 42
//! greet() = "Hello from a hand-built dex!"
//! boom() surfaced in Rust as Err: java.lang.RuntimeException: boom from a hand-built dex
//! ```

#[path = "shared/dexbuild.rs"]
#[allow(dead_code)]
mod dexbuild;

use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::Vm;

fn main() {
    let bytes = dexbuild::build_example_dex();
    let dex = Arc::new(DexFile::parse(&bytes).expect("invoke_method: hand-built dex did not parse"));

    let mut vm = Vm::builder().dex(dex).build();

    let value = vm.call_static(dexbuild::CLASS_DESC, "add", "(II)I", &[19, 23])
        .expect("invoke_method: add threw");
    println!("add(19, 23) = {}", value as i32);

    let object_id = vm.call_static(dexbuild::CLASS_DESC, "greet", "()Ljava/lang/String;", &[])
        .expect("invoke_method: greet threw");
    let greeting = vm.string_value(object_id as u32).expect("invoke_method: greet did not return a String");
    println!("greet() = \"{greeting}\"");

    match vm.call_static(dexbuild::CLASS_DESC, "boom", "()V", &[]) {
        Ok(_) => panic!("invoke_method: boom returned normally, expected a throw"),
        Err(err) => {
            let guest = err.guest().expect("invoke_method: boom must fail as a guest error, not a host trap");
            let headline = guest.lines().next().unwrap_or("");
            println!("boom() surfaced in Rust as Err: {headline}");
        }
    }
}
