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
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::vm::{ArrayData, DalvikObject, Vm, intern_class_name};

fn main() {
    let bytes = dexbuild::build_example_dex();
    println!("embed_dex: built a {} byte dex in memory", bytes.len());

    let dex = Arc::new(DexFile::parse(&bytes).expect("embed_dex: hand-built dex did not parse"));
    run_main(&dex, dexbuild::CLASS_DESC);
}

/// The whole run sequence, visible: build a VM, give it the dex,
/// find `main`, pass an empty `String[]`, initialize, execute.
fn run_main(dex: &Arc<DexFile>, class_desc: &str) {
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(dex));

    let def = dex.find_class(class_desc).expect("embed_dex: class not found");
    let main = def.direct_methods.iter().find(|method| {
        dex.get_method(method.method_idx).is_some_and(|(_, name, _)| name == "main")
    }).expect("embed_dex: main not found");
    let (_, _, proto) = dex.get_method(main.method_idx).expect("embed_dex: main not found");
    let proto = proto.clone();
    let code = Arc::clone(main.code.as_ref().expect("embed_dex: main has no code"));

    let args = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });

    ensure_class_initialized(&mut vm, class_desc).expect("embed_dex: class init failed");
    execute_method(&mut vm, dex, class_desc, "main", &proto, &code, &[args])
        .expect("embed_dex: main threw");
}
