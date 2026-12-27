//! Build a Hello program with the fluent IR builder, no dex
//! file and no smali, then run it through DexFile::from_program.

use std::process;
use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::execute_method;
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
    let program = builder.build().unwrap_or_else(|err| {
        eprintln!("hello_builder: {err}");
        process::exit(1);
    });
    let dex = Arc::new(DexFile::from_program(&program).unwrap_or_else(|err| {
        eprintln!("hello_builder: {err}");
        process::exit(1);
    }));
    let def = dex.find_class("LHello;").expect("Hello class built");
    let method = &def.direct_methods[0];
    let (_, _, proto) = dex.get_method(method.method_idx).expect("main method built");
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(&dex));
    let args = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });
    if let Err(err) = execute_method(&mut vm, &dex, "LHello;", "main", &proto,
                                     method.code.as_ref().expect("main has code"), &[args]) {
        eprintln!("Exception in thread \"main\" {err}");
        process::exit(1);
    }
}
