//! Print a dex file's structure: version, table counts, and
//! the classes it defines. Reads only, runs nothing. This
//! one needs a dex file; the repository ships one you can
//! point it at.
//!
//! Run:
//!
//! ```sh
//! cargo run --example inspect_dex -- tests/fixtures/ir/Hello.dex
//! ```
//!
//! Expected output:
//!
//! ```text
//! dex version: 039
//! file size:   708 bytes
//! strings:     14
//! types:       7
//! protos:      3
//! fields:      1
//! methods:     4
//! classes:     1
//!
//! defined classes:
//!   LHello;
//! ```

use std::env;
use std::fs;
use std::process;

use dalvikvm::dex::DexFile;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: cargo run --example inspect_dex -- <file.dex>");
        process::exit(2);
    }

    let bytes = fs::read(&args[1])
        .unwrap_or_else(|err| panic!("inspect_dex: cannot read {}: {err}", args[1]));
    let dex = DexFile::parse(&bytes)
        .unwrap_or_else(|err| panic!("inspect_dex: {} did not parse: {err}", args[1]));

    let version = String::from_utf8_lossy(&dex.header.magic[4..7]);
    println!("dex version: {}", version);
    println!("file size:   {} bytes", dex.header.file_size);

    let counts = [
        ("strings:", dex.strings.len()),
        ("types:", dex.type_names.len()),
        ("protos:", dex.protos.len()),
        ("fields:", dex.fields.len()),
        ("methods:", dex.methods.len()),
        ("classes:", dex.class_defs.len()),
    ];

    for (label, count) in counts {
        println!("{label:<13}{count}");
    }
    println!();

    println!("defined classes:");
    for def in &dex.class_defs {
        println!("  {}", dex.type_names[def.class_idx as usize]);
    }
}
