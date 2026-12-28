//! Build a Hello program with the fluent IR builder, no dex
//! file and no smali, then run it through `DexFile::from_program`.
//! Prints `Hello, world!`.
//!
//! ```sh
//! cargo run --release --example hello_builder
//! ```

#[path = "shared/common.rs"]
#[allow(dead_code)]
mod common;

use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::ir::{Access, ProgramBuilder};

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
    let program = builder.build().unwrap_or_else(|err| common::fail("hello_builder", err));
    let dex = Arc::new(DexFile::from_program(&program).unwrap_or_else(|err| common::fail("hello_builder", err)));
    common::run_main("hello_builder", &dex, "LHello;");
}
