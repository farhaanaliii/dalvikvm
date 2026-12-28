//! Embed smali source with `smali!` and run its `main` method.
//! Prints `hello`.
//!
//! ```sh
//! cargo run --release --example smali_hello
//! ```

#[path = "shared/common.rs"]
#[allow(dead_code)]
mod common;

use std::sync::Arc;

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
    common::run_main("smali_hello", &dex, "LHello;");
}
