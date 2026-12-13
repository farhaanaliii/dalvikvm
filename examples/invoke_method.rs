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

#[path = "shared/dexbuild.rs"]
#[allow(dead_code)]
mod dexbuild;

use std::process;
use std::sync::Arc;

use dalvikvm::dex::{CodeItem, DexFile, ProtoId};
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::vm::{DalvikObject, Vm};

fn find_method(dex: &DexFile, class_desc: &str, name: &str) -> (ProtoId, Arc<CodeItem>) {
    let def = dex.find_class(class_desc).unwrap_or_else(|| {
        eprintln!("invoke_method: class {class_desc} not found in the built dex");
        process::exit(1);
    });

    for method in &def.direct_methods {
        if let Some((_, method_name, proto)) = dex.get_method(method.method_idx) {
            if method_name == name {
                if let Some(code) = &method.code {
                    return (proto.clone(), Arc::clone(code));
                }
            }
        }
    }

    eprintln!("invoke_method: method {name} not found in {class_desc}");
    process::exit(1);
}

fn main() {
    let bytes = dexbuild::build_example_dex();

    let dex = Arc::new(DexFile::parse(&bytes).unwrap_or_else(|err| {
        eprintln!("invoke_method: the hand-built dex did not parse: {err}");
        process::exit(1);
    }));

    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(&dex));

    if let Err(err) = ensure_class_initialized(&mut vm, dexbuild::CLASS_DESC) {
        eprintln!("invoke_method: class initialization failed: {err}");
        process::exit(1);
    }

    let (proto, code) = find_method(&dex, dexbuild::CLASS_DESC, "add");
    match execute_method(&mut vm, &dex, dexbuild::CLASS_DESC, "add", &proto, &code, &[19, 23]) {
        Ok(value) => println!("add(19, 23) = {}", value as i32),
        Err(err) => {
            eprintln!("invoke_method: add threw: {err}");
            process::exit(1);
        }
    }

    let (proto, code) = find_method(&dex, dexbuild::CLASS_DESC, "greet");
    match execute_method(&mut vm, &dex, dexbuild::CLASS_DESC, "greet", &proto, &code, &[]) {
        Ok(object_id) => match vm.heap.get(object_id as u32) {
            Some(DalvikObject::String(value)) => println!("greet() = \"{value}\""),
            other => {
                eprintln!("invoke_method: greet returned an unexpected heap object: {other:?}");
                process::exit(1);
            }
        },
        Err(err) => {
            eprintln!("invoke_method: greet threw: {err}");
            process::exit(1);
        }
    }

    let (proto, code) = find_method(&dex, dexbuild::CLASS_DESC, "boom");
    match execute_method(&mut vm, &dex, dexbuild::CLASS_DESC, "boom", &proto, &code, &[]) {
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
