//! Call individual dex methods from Rust and read the results back.
//!
//! Uses the same hand-built dex as `embed_dex` (see
//! `examples/shared/dexbuild.rs`): `add` returns an int, `greet` returns a
//! String object on the VM heap, and `boom` throws - which is how a Java
//! exception surfaces on the Rust side, as the `Err` of `execute_method`.
//!
//! ```sh
//! cargo run --release --example invoke_method
//! ```

#[path = "shared/common.rs"]
#[allow(dead_code)]
mod common;
#[path = "shared/dexbuild.rs"]
#[allow(dead_code)]
mod dexbuild;

use std::process;
use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::execute_method;
use dalvikvm::vm::{DalvikObject, Vm};

fn call(vm: &mut Vm, dex: &Arc<DexFile>, name: &str, args: &[u32]) -> u64 {
    let (proto, code) =
        common::find_direct_method_or_exit("invoke_method", dex, dexbuild::CLASS_DESC, name);

    execute_method(vm, dex, dexbuild::CLASS_DESC, name, &proto, &code, args)
        .unwrap_or_else(|err| common::fail("invoke_method", format!("{name} threw: {err}")))
}

fn main() {
    let bytes = dexbuild::build_example_dex();

    let dex = common::parse_dex("invoke_method", &bytes, "the hand-built dex did not parse");

    let mut vm = common::vm_with_dex(&dex);

    common::initialize_class_or_exit("invoke_method", &mut vm, dexbuild::CLASS_DESC);

    let value = call(&mut vm, &dex, "add", &[19, 23]);
    println!("add(19, 23) = {}", value as i32);

    let object_id = call(&mut vm, &dex, "greet", &[]);
    match vm.heap.get(object_id as u32) {
        Some(DalvikObject::String(value)) => println!("greet() = \"{value}\""),
        other => common::fail(
            "invoke_method",
            format!("greet returned an unexpected heap object: {other:?}"),
        ),
    }

    let (proto, code) =
        common::find_direct_method_or_exit("invoke_method", &dex, dexbuild::CLASS_DESC, "boom");
    match execute_method(
        &mut vm,
        &dex,
        dexbuild::CLASS_DESC,
        "boom",
        &proto,
        &code,
        &[],
    ) {
        Ok(_) => {
            eprintln!("invoke_method: boom returned normally, expected a throw");
            process::exit(1);
        }
        Err(err) => {
            let headline = err.lines().next().unwrap_or("");
            println!("boom() surfaced in Rust as Err: {headline}");
        }
    }
}
