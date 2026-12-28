//! Print a dex file's structure: version, table counts, and the
//! classes it defines. Reads only, runs nothing.
//!
//! ```sh
//! cargo run --release --example inspect_dex -- <file.dex>
//! ```

#[path = "shared/common.rs"]
#[allow(dead_code)]
mod common;

use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.len() != 2 {
        common::usage("usage: cargo run --example inspect_dex -- <file.dex>");
    }

    let dex = common::read_dex_file("inspect_dex", &args[1]);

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
