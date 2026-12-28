//! Tiny first example: embed smali source with `smali!` and run
//! its `main`. No dex file, no arguments, nothing shared with
//! the other examples - this one file is the whole program.
//!
//! Run:
//!
//! ```sh
//! cargo run --example smali_hello
//! ```
//!
//! Expected output:
//!
//! ```text
//! hello
//! ```

use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::vm::{ArrayData, DalvikObject, Vm, intern_class_name};

fn main() {
    let dex = Arc::new(dalvikvm::smali!(r#"
.class public LHello;
.super Ljava/lang/Object;
.source "Hello.java"

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public static main([Ljava/lang/String;)V
    .registers 3
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "hello"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    return-void
.end method
"#).expect("smali_hello: smali source did not assemble"));

    run_main(&dex, "LHello;");
}

/// The whole run sequence, visible: build a VM, give it the dex,
/// find `main`, pass an empty `String[]`, initialize, execute.
fn run_main(dex: &Arc<DexFile>, class_desc: &str) {
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(dex));

    let def = dex.find_class(class_desc).expect("smali_hello: class not found");
    let main = def.direct_methods.iter().find(|method| {
        dex.get_method(method.method_idx).is_some_and(|(_, name, _)| name == "main")
    }).expect("smali_hello: main not found");
    let (_, _, proto) = dex.get_method(main.method_idx).expect("smali_hello: main not found");
    let proto = proto.clone();
    let code = Arc::clone(main.code.as_ref().expect("smali_hello: main has no code"));

    let args = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });

    ensure_class_initialized(&mut vm, class_desc).expect("smali_hello: class init failed");
    execute_method(&mut vm, dex, class_desc, "main", &proto, &code, &[args])
        .expect("smali_hello: main threw");
}
