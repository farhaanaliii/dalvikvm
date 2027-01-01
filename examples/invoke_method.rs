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

use dalvikvm::dex::{CodeItem, DexFile, ProtoId};
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::vm::{DalvikObject, Vm};

fn find_method(dex: &DexFile, class_desc: &str, name: &str) -> (ProtoId, Arc<CodeItem>) {
    let def = dex.find_class(class_desc).expect("invoke_method: class not found");
    let method = def.direct_methods.iter().find(|method| {
        dex.get_method(method.method_idx).is_some_and(|(_, method_name, _)| method_name == name)
    }).expect("invoke_method: method not found");
    let (_, _, proto) = dex.get_method(method.method_idx).expect("invoke_method: method not found");

    (proto.clone(), Arc::clone(method.code.as_ref().expect("invoke_method: method has no code")))
}

fn call(vm: &mut Vm, dex: &Arc<DexFile>, name: &str, args: &[u32]) -> u64 {
    let (proto, code) = find_method(dex, dexbuild::CLASS_DESC, name);

    execute_method(vm, dex, dexbuild::CLASS_DESC, name, &proto, &code, args)
        .unwrap_or_else(|err| panic!("invoke_method: {name} threw: {err}"))
}

fn main() {
    let bytes = dexbuild::build_example_dex();
    let dex = Arc::new(DexFile::parse(&bytes).expect("invoke_method: hand-built dex did not parse"));

    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(&dex));
    ensure_class_initialized(&mut vm, dexbuild::CLASS_DESC)
        .expect("invoke_method: class init failed");

    let value = call(&mut vm, &dex, "add", &[19, 23]);
    println!("add(19, 23) = {}", value as i32);

    let object_id = call(&mut vm, &dex, "greet", &[]);
    match vm.heap.get(object_id as u32) {
        Some(DalvikObject::String(value)) => println!("greet() = \"{value}\""),
        other => panic!("invoke_method: greet returned an unexpected heap object: {other:?}"),
    }

    let (proto, code) = find_method(&dex, dexbuild::CLASS_DESC, "boom");
    match execute_method(&mut vm, &dex, dexbuild::CLASS_DESC, "boom", &proto, &code, &[]) {
        Ok(_) => panic!("invoke_method: boom returned normally, expected a throw"),
        Err(err) => {
            let guest = err.guest().expect("invoke_method: boom must fail as a guest error, not a host trap");
            let headline = guest.lines().next().unwrap_or("");
            println!("boom() surfaced in Rust as Err: {headline}");
        }
    }
}
