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

use dalvikvm::Vm;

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

    let mut vm = Vm::builder().dex(dex).build();
    vm.run_main("LHello;", &[]).expect("smali_hello: main threw");
}
