//! Hello from the fluent IR builder: build a program in Rust,
//! no dex file and no smali, then run it through
//! `DexFile::from_program`. Nothing shared with the other
//! examples - this one file is the whole program. Pick this
//! door when you generate programs from Rust; pick
//! `smali_hello` when you already have smali text.
//!
//! Run:
//!
//! ```sh
//! cargo run --example hello_builder
//! ```
//!
//! Expected output:
//!
//! ```text
//! Hello, world!
//! ```

use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::ir::{Access, ProgramBuilder};
use dalvikvm::vm::{ArrayData, DalvikObject, Vm, intern_class_name};

fn main() {
    let mut builder = ProgramBuilder::new();

    builder.class("LHello;", Access::PUBLIC, |class| {
        class.method("main", "([Ljava/lang/String;)V", Access::PUBLIC | Access::STATIC, |method| {
            let out = method.local();
            let text = method.local();

            method
                .sget_object(out, "Ljava/lang/System;", "out", "Ljava/io/PrintStream;")
                .const_string(text, "Hello, world!")
                .invoke_virtual("Ljava/io/PrintStream;", "println", "(Ljava/lang/String;)V", &[out, text])
                .return_void();
        });
    });

    let program = builder.build().expect("hello_builder: program did not validate");
    let dex = Arc::new(DexFile::from_program(&program).expect("hello_builder: program did not link"));
    run_main(&dex, "LHello;");
}

/// The whole run sequence, visible: build a VM, give it the dex,
/// find `main`, pass an empty `String[]`, initialize, execute.
fn run_main(dex: &Arc<DexFile>, class_desc: &str) {
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(dex));

    let def = dex.find_class(class_desc).expect("hello_builder: class not found");
    let main = def.direct_methods.iter().find(|method| {
        dex.get_method(method.method_idx).is_some_and(|(_, name, _)| name == "main")
    }).expect("hello_builder: main not found");
    let (_, _, proto) = dex.get_method(main.method_idx).expect("hello_builder: main not found");
    let proto = proto.clone();
    let code = Arc::clone(main.code.as_ref().expect("hello_builder: main has no code"));

    let args = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });

    ensure_class_initialized(&mut vm, class_desc).expect("hello_builder: class init failed");
    execute_method(&mut vm, dex, class_desc, "main", &proto, &code, &[args])
        .expect("hello_builder: main threw");
}
