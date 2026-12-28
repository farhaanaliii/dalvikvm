//! Entry and setup helpers shared by the examples: reading and parsing a
//! dex, finding a direct method, and preparing a VM to run it. Each
//! example passes its own name as `prefix` so error messages keep naming
//! the program that failed.

use std::fs;
use std::process;
use std::sync::Arc;

use dalvikvm::dex::{CodeItem, DexFile, ProtoId};
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::vm::{ArrayData, DalvikObject, Vm, intern_class_name};

pub fn fail(prefix: &str, message: String) -> ! {
    eprintln!("{prefix}: {message}");
    process::exit(1);
}

pub fn usage(message: &str) -> ! {
    eprintln!("{message}");
    process::exit(2);
}

pub fn parse_dex(prefix: &str, bytes: &[u8], label: &str) -> Arc<DexFile> {
    Arc::new(DexFile::parse(bytes).unwrap_or_else(|err| fail(prefix, format!("{label}: {err}"))))
}

pub fn read_dex_file(prefix: &str, path: &str) -> Arc<DexFile> {
    let bytes =
        fs::read(path).unwrap_or_else(|err| fail(prefix, format!("cannot read {path}: {err}")));

    parse_dex(prefix, &bytes, path)
}

pub fn find_direct_method(
    dex: &DexFile,
    class_desc: &str,
    name: &str,
) -> Option<(ProtoId, Arc<CodeItem>)> {
    let def = dex.find_class(class_desc)?;

    for method in &def.direct_methods {
        if let Some((_, method_name, proto)) = dex.get_method(method.method_idx)
            && method_name == name
            && let Some(code) = &method.code
        {
            return Some((proto.clone(), Arc::clone(code)));
        }
    }

    None
}

pub fn find_direct_method_or_exit(
    prefix: &str,
    dex: &DexFile,
    class_desc: &str,
    name: &str,
) -> (ProtoId, Arc<CodeItem>) {
    if dex.find_class(class_desc).is_none() {
        fail(
            prefix,
            format!("class {class_desc} not found in the built dex"),
        );
    }

    find_direct_method(dex, class_desc, name)
        .unwrap_or_else(|| fail(prefix, format!("method {name} not found in {class_desc}")))
}

pub fn vm_with_dex(dex: &Arc<DexFile>) -> Vm {
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(dex));

    vm
}

pub fn alloc_string_array(vm: &mut Vm, arg_ids: Vec<u32>) -> u32 {
    vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(arg_ids),
    })
}

pub fn initialize_class_or_exit(prefix: &str, vm: &mut Vm, class_desc: &str) {
    if let Err(err) = ensure_class_initialized(vm, class_desc) {
        fail(prefix, format!("class initialization failed: {err}"));
    }
}

/// Run `main(String[])` of a class already in a dex image, with no
/// arguments. The embed, builder, structs, and smali examples all
/// end here; only how they built the image differs.
pub fn run_main(prefix: &str, dex: &Arc<DexFile>, class_desc: &str) {
    let mut vm = vm_with_dex(dex);
    let (proto, code) = find_direct_method_or_exit(prefix, dex, class_desc, "main");
    let args_array_id = alloc_string_array(&mut vm, Vec::new());
    initialize_class_or_exit(prefix, &mut vm, class_desc);
    if let Err(err) = execute_method(&mut vm, dex, class_desc, "main", &proto, &code, &[args_array_id]) {
        fail(prefix, format!("main threw: {err}"));
    }
}
