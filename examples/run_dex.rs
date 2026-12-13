use std::env;
use std::fs;
use std::process;
use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::vm::{ArrayData, DalvikObject, Vm};

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.len() < 3 {
        eprintln!("usage: cargo run --example run_dex -- <file.dex> <ClassName> [args...]");
        process::exit(2);
    }

    let bytes = fs::read(&args[1]).unwrap_or_else(|err| {
        eprintln!("run_dex: cannot read {}: {}", args[1], err);
        process::exit(1);
    });

    let dex = Arc::new(DexFile::parse(&bytes).unwrap_or_else(|err| {
        eprintln!("run_dex: {}: {}", args[1], err);
        process::exit(1);
    }));

    let class_name = &args[2];
    let target_desc = if class_name.starts_with('L') && class_name.ends_with(';') {
        class_name.clone()
    } else {
        format!("L{};", class_name.replace('.', "/"))
    };

    let mut found_main = None;
    if let Some(def) = dex.find_class(&target_desc) {
        for method in &def.direct_methods {
            if let Some((_, name, proto)) = dex.get_method(method.method_idx) {
                if name == "main" {
                    if let Some(code) = &method.code {
                        found_main = Some((proto.clone(), code.clone()));
                        break;
                    }
                }
            }
        }
    }
    let (proto, code) = found_main.unwrap_or_else(|| {
        eprintln!("run_dex: class '{}' does not contain public static void main(String[] args)", class_name);
        process::exit(1);
    });

    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(&dex));

    let mut arg_ids = Vec::with_capacity(args.len() - 3);
    for value in &args[3..] {
        arg_ids.push(vm.heap.alloc_string(value));
    }
    let args_array_id = vm.heap.alloc(DalvikObject::Array { element_type: dalvikvm::vm::intern_class_name("Ljava/lang/String;"), data: ArrayData::Object(arg_ids) });

    let _ = ensure_class_initialized(&mut vm, &target_desc);

    if let Err(err) = execute_method(&mut vm, &dex, &target_desc, "main", &proto, &code, &[args_array_id]) {
        eprintln!("Exception in thread \"main\" {}", err);
        process::exit(1);
    }
}
