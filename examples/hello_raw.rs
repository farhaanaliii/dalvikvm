//! Hello from raw IR opcode numbers: the builder escape hatch,
//! no typed instruction helpers. Nothing shared with the other
//! examples - this one file is the whole program.
//!
//! The numbers are the frozen IR opcode numbers, not Dalvik
//! opcode bytes: StaticGet is 25, ConstString is 6, Invoke is
//! 27 and Return is 4. Operand shapes and validation are the
//! same central ones the typed helpers use.
//!
//! Run:
//!
//! ```sh
//! cargo run --example hello_raw
//! ```
//!
//! Expected output:
//!
//! ```text
//! hello from raw opcodes
//! ```

use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::ir::{Access, ProgramBuilder, RawRef};
use dalvikvm::vm::{ArrayData, DalvikObject, Vm, intern_class_name};

fn main() {
    let mut builder = ProgramBuilder::new();

    builder.class("LHello;", Access::PUBLIC, |class| {
        class.method("main", "([Ljava/lang/String;)V", Access::PUBLIC | Access::STATIC, |method| {
            let out = method.local();
            let text = method.local();

            method
                .raw(25, out, RawRef::Field(
                    "Ljava/lang/System;".to_string(),
                    "out".to_string(),
                    "Ljava/io/PrintStream;".to_string(),
                ), 2, &[])
                .raw(6, text, RawRef::Text("hello from raw opcodes".to_string()), 0, &[])
                .raw(27, 0, RawRef::Method(
                    "Ljava/io/PrintStream;".to_string(),
                    "println".to_string(),
                    "(Ljava/lang/String;)V".to_string(),
                ), 0, &[out, text])
                .raw(4, 0, RawRef::None, 3, &[]);
        });
    });

    let program = builder.build().expect("hello_raw: program did not validate");
    let dex = Arc::new(DexFile::from_program(&program).expect("hello_raw: program did not link"));
    run_main(&dex, "LHello;");
}

/// The whole run sequence, visible: build a VM, give it the dex,
/// find `main`, pass an empty `String[]`, initialize, execute.
fn run_main(dex: &Arc<DexFile>, class_desc: &str) {
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(dex));

    let def = dex.find_class(class_desc).expect("hello_raw: class not found");
    let main = def.direct_methods.iter().find(|method| {
        dex.get_method(method.method_idx).is_some_and(|(_, name, _)| name == "main")
    }).expect("hello_raw: main not found");
    let (_, _, proto) = dex.get_method(main.method_idx).expect("hello_raw: main not found");
    let proto = proto.clone();
    let code = Arc::clone(main.code.as_ref().expect("hello_raw: main has no code"));

    let args = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });

    ensure_class_initialized(&mut vm, class_desc).expect("hello_raw: class init failed");
    execute_method(&mut vm, dex, class_desc, "main", &proto, &code, &[args])
        .expect("hello_raw: main threw");
}
