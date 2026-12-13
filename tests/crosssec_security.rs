use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::native::invoke_native;
use dalvikvm::vm::{ArrayData, DalvikObject, Vm};

fn crosssec_instance(vm: &mut Vm, class_name: &str, fields: &[(&str, u32)]) -> u32 {
    let mut map = dalvikvm::fast_hash::FastHashMap::default();
    for (name, value) in fields {
        map.insert(name.to_string(), *value);
    }

    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name(class_name),
        fields: map.into(),
    })
}

fn crosssec_run_main(vm: &mut Vm, dex: &Arc<DexFile>, class_desc: &str) -> String {
    vm.stdout_buffer = Some(String::new());
    let def = dex.find_class(class_desc).unwrap();
    let mut found = None;
    for method in &def.direct_methods {
        if let Some((_, name, proto)) = dex.get_method(method.method_idx) {
            if name == "main" {
                found = Some((proto.clone(), Arc::clone(method.code.as_ref().unwrap())));
            }
        }
    }

    let (proto, code) = found.unwrap();
    let args_id = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });

    ensure_class_initialized(vm, class_desc).unwrap();
    execute_method(vm, dex, class_desc, "main", &proto, &code, &[args_id]).unwrap();
    vm.stdout_buffer.take().unwrap()
}

#[test]
fn crosssec_shared_dex_caches_keyed_by_vm() {
    let bytes = std::fs::read("tests/fixtures/ArrayInstanceofBehavior.dex").unwrap();
    let expected = std::fs::read_to_string("tests/fixtures/ArrayInstanceofBehavior.expected").unwrap();
    let dex = Arc::new(DexFile::parse(&bytes).unwrap());

    let mut vm1 = Vm::new();
    vm1.add_dex(Arc::clone(&dex));
    assert_eq!(crosssec_run_main(&mut vm1, &dex, "LArrayInstanceofBehavior;"), expected);

    let mut vm2 = Vm::new();
    for i in 0..64 {
        vm2.heap.alloc_string(&format!("crosssec-filler-{}", i));
    }

    vm2.add_dex(Arc::clone(&dex));
    assert_eq!(crosssec_run_main(&mut vm2, &dex, "LArrayInstanceofBehavior;"), expected);
    assert_eq!(crosssec_run_main(&mut vm1, &dex, "LArrayInstanceofBehavior;"), expected);
    assert_eq!(crosssec_run_main(&mut vm2, &dex, "LArrayInstanceofBehavior;"), expected);
}

