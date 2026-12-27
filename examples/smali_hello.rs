//! Embed smali source with `smali!` and run its `main` method.
//!
//! ```sh
//! cargo run --release --example smali_hello
//! ```

#[path = "shared/common.rs"]
#[allow(dead_code)]
mod common;

use std::sync::Arc;

use dalvikvm::interp::execute_method;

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
"#).unwrap_or_else(|err| common::fail("smali_hello", err)));
    let mut vm = common::vm_with_dex(&dex);
    let (proto, code) = common::find_direct_method_or_exit("smali_hello", &dex, "LHello;", "main");
    let args_array_id = common::alloc_string_array(&mut vm, Vec::new());
    common::initialize_class_or_exit("smali_hello", &mut vm, "LHello;");
    if let Err(err) = execute_method(&mut vm, &dex, "LHello;", "main", &proto, &code, &[args_array_id]) { common::fail("smali_hello", format!("main threw: {err}")); }
}
