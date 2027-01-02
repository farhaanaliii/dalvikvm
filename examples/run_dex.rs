//! Run a dex file's `main` method with command-line
//! arguments. The class name may be dotted
//! (`com.example.Main`) or a descriptor (`Lcom/example/Main;`).
//! This one needs a dex file; the repository ships one you
//! can point it at.
//!
//! Run:
//!
//! ```sh
//! cargo run --example run_dex -- tests/fixtures/ir/Hello.dex Hello
//! ```
//!
//! Expected output:
//!
//! ```text
//! hello
//! ```

use std::env;
use std::fs;
use std::process;
use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::Vm;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: cargo run --example run_dex -- <file.dex> <ClassName> [args...]");
        process::exit(2);
    }

    let bytes = fs::read(&args[1])
        .unwrap_or_else(|err| panic!("run_dex: cannot read {}: {err}", args[1]));
    let dex = Arc::new(DexFile::parse(&bytes)
        .unwrap_or_else(|err| panic!("run_dex: {} did not parse: {err}", args[1])));

    let guest_args: Vec<&str> = args[3..].iter().map(String::as_str).collect();
    let mut vm = Vm::builder().dex(dex).build();
    if let Err(err) = vm.run_main(&args[2], &guest_args) {
        eprintln!("Exception in thread \"main\" {}", err);
        process::exit(1);
    }
}
