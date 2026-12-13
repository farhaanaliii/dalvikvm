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

    let bytes = fs::read(&args[1]).unwrap_or_else(|err| {
        eprintln!("inspect_dex: cannot read {}: {}", args[1], err);
        process::exit(1);
    });

    let dex = DexFile::parse(&bytes).unwrap_or_else(|err| {
        eprintln!("inspect_dex: {}: {}", args[1], err);
        process::exit(1);
    });

    let version = String::from_utf8_lossy(&dex.header.magic[4..7]);
    println!("dex version: {}", version);
    println!("file size:   {} bytes", dex.header.file_size);

    println!("strings:     {}", dex.strings.len());
    println!("types:       {}", dex.type_names.len());
    println!("protos:      {}", dex.protos.len());
    println!("fields:      {}", dex.fields.len());
    println!("methods:     {}", dex.methods.len());
    println!("classes:     {}", dex.class_defs.len());
    println!();

    println!("defined classes:");
    for def in &dex.class_defs {
        println!("  {}", dex.type_names[def.class_idx as usize]);
    }
}
