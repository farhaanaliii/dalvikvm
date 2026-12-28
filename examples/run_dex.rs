//! Run a dex file's `main` method with command-line arguments.
//! The class name may be dotted (`com.example.Main`) or a
//! descriptor (`Lcom/example/Main;`).
//!
//! ```sh
//! cargo run --release --example run_dex -- <file.dex> <ClassName> [args...]
//! ```

#[path = "shared/common.rs"]
#[allow(dead_code)]
mod common;

use std::env;
use std::process;

use dalvikvm::interp::{ensure_class_initialized, execute_method};

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.len() < 3 {
        common::usage("usage: cargo run --example run_dex -- <file.dex> <ClassName> [args...]");
    }

    let dex = common::read_dex_file("run_dex", &args[1]);

    let class_name = &args[2];
    let target_desc = if class_name.starts_with('L') && class_name.ends_with(';') {
        class_name.clone()
    } else {
        format!("L{};", class_name.replace('.', "/"))
    };

    let (proto, code) =
        common::find_direct_method(&dex, &target_desc, "main").unwrap_or_else(|| {
            common::fail(
                "run_dex",
                format!(
                    "class '{class_name}' does not contain public static void main(String[] args)"
                ),
            )
        });

    let mut vm = common::vm_with_dex(&dex);

    let mut arg_ids = Vec::with_capacity(args.len() - 3);
    for value in &args[3..] {
        arg_ids.push(vm.heap.alloc_string(value));
    }
    let args_array_id = common::alloc_string_array(&mut vm, arg_ids);

    let _ = ensure_class_initialized(&mut vm, &target_desc);

    if let Err(err) = execute_method(
        &mut vm,
        &dex,
        &target_desc,
        "main",
        &proto,
        &code,
        &[args_array_id],
    ) {
        eprintln!("Exception in thread \"main\" {}", err);
        process::exit(1);
    }
}
