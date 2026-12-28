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
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::vm::{ArrayData, DalvikObject, Vm, intern_class_name};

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

    let class_name = &args[2];
    let target_desc = if class_name.starts_with('L') && class_name.ends_with(';') {
        class_name.clone()
    } else {
        format!("L{};", class_name.replace('.', "/"))
    };

    let def = dex.find_class(&target_desc)
        .unwrap_or_else(|| panic!("run_dex: class '{class_name}' not found in {}", args[1]));
    let main = def.direct_methods.iter().find(|method| {
        dex.get_method(method.method_idx).is_some_and(|(_, name, _)| name == "main")
    }).unwrap_or_else(|| panic!("run_dex: class '{class_name}' does not contain public static void main(String[] args)"));
    let (_, _, proto) = dex.get_method(main.method_idx).expect("run_dex: main not found");
    let proto = proto.clone();
    let code = Arc::clone(main.code.as_ref().expect("run_dex: main has no code"));

    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(&dex));

    let arg_ids: Vec<u32> = args[3..].iter().map(|value| vm.heap.alloc_string(value)).collect();
    let args_array_id = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(arg_ids),
    });

    let _ = ensure_class_initialized(&mut vm, &target_desc);
    if let Err(err) = execute_method(&mut vm, &dex, &target_desc, "main", &proto, &code, &[args_array_id]) {
        eprintln!("Exception in thread \"main\" {}", err);
        process::exit(1);
    }
}
