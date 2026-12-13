//! Embed the VM in a Rust program and run a dex that never touches disk.
//!
//! The dex bytes are assembled in code by the shared builder in
//! `examples/shared/dexbuild.rs` - no file, no command-line arguments:
//!
//! ```sh
//! cargo run --release --example embed_dex
//! ```

#[path = "shared/dexbuild.rs"]
#[allow(dead_code)]
mod dexbuild;

use std::process;
use std::sync::Arc;

use dalvikvm::dex::{CodeItem, DexFile, ProtoId};
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::vm::{ArrayData, DalvikObject, Vm};

fn find_method(dex: &DexFile, class_desc: &str, name: &str) -> (ProtoId, Arc<CodeItem>) {
    let def = dex.find_class(class_desc).unwrap_or_else(|| {
        eprintln!("embed_dex: class {class_desc} not found in the built dex");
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

    eprintln!("embed_dex: method {name} not found in {class_desc}");
    process::exit(1);
}

fn main() {
    let bytes = dexbuild::build_example_dex();
    println!("embed_dex: built a {} byte dex in memory", bytes.len());

    let dex = Arc::new(DexFile::parse(&bytes).unwrap_or_else(|err| {
        eprintln!("embed_dex: the hand-built dex did not parse: {err}");
        process::exit(1);
    }));

    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(&dex));

    let (proto, code) = find_method(&dex, dexbuild::CLASS_DESC, "main");

    let args_array_id = vm.heap.alloc(DalvikObject::Array { element_type: dalvikvm::vm::intern_class_name("Ljava/lang/String;"), data: ArrayData::Object(Vec::new()) });

    if let Err(err) = ensure_class_initialized(&mut vm, dexbuild::CLASS_DESC) {
        eprintln!("embed_dex: class initialization failed: {err}");
        process::exit(1);
    }

    if let Err(err) = execute_method(&mut vm, &dex, dexbuild::CLASS_DESC, "main", &proto, &code, &[args_array_id]) {
        eprintln!("embed_dex: main threw: {err}");
        process::exit(1);
    }
}
