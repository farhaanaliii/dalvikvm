//! Phase 2 DexFile boundary: the parsed model inspects without a
//! Vm and shares across Vms, while runtime ids and static slots
//! stay in each Vm's own DexRuntime.

use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::vm::Vm;

const COUNTER_SMALI: &str = r#"
.class public LCounter;
.super Ljava/lang/Object;

.field public static count:I

.method public static bump()I
    .registers 2
    sget v0, LCounter;->count:I
    add-int/lit8 v0, v0, 1
    sput v0, LCounter;->count:I
    const-string v1, "bump"
    const-class v1, LCounter;
    return v0
.end method
"#;

fn bump(vm: &mut Vm, dex: &Arc<DexFile>) -> u64 {
    let def = dex.find_class("LCounter;").unwrap();
    let method = def.direct_methods.iter().find(|m| dex.get_method(m.method_idx).is_some_and(|(_, name, _)| name == "bump")).unwrap();
    let (_, _, proto) = dex.get_method(method.method_idx).unwrap();
    let proto = proto.clone();
    let code = Arc::clone(method.code.as_ref().unwrap());
    ensure_class_initialized(vm, "LCounter;").unwrap();
    execute_method(vm, dex, "LCounter;", "bump", &proto, &code, &[]).unwrap()
}

#[test]
fn parsed_dex_inspects_without_vm() {
    let dex = dalvikvm::parse_smali(COUNTER_SMALI).unwrap();
    assert_eq!(dex.class_names().collect::<Vec<_>>(), vec!["LCounter;"]);
    let def = dex.find_class("LCounter;").unwrap();
    assert_eq!(def.static_fields.len(), 1);
    assert!(dex.fields.iter().enumerate().any(|(i, _)| dex.get_field(i as u32) == Some(("LCounter;", "I", "count"))));
    assert!(dex.methods.iter().enumerate().any(|(i, _)| dex.get_method(i as u32).is_some_and(|(cls, name, _)| cls == "LCounter;" && name == "bump")));
}

#[test]
fn shared_parsed_dex_runtime_state_stays_per_vm() {
    let dex = Arc::new(dalvikvm::parse_smali(COUNTER_SMALI).unwrap());

    let mut vm1 = Vm::new();
    vm1.add_dex(Arc::clone(&dex));
    assert_eq!(bump(&mut vm1, &dex), 1);
    assert_eq!(bump(&mut vm1, &dex), 2);

    // A second Vm sharing the same parsed dex starts from its own
    // runtime state: its static count is fresh, and neither Vm
    // sees the other's interned string or class object ids.
    let mut vm2 = Vm::new();
    for i in 0..64 {
        vm2.heap.alloc_string(&format!("boundary-filler-{}", i));
    }
    vm2.add_dex(Arc::clone(&dex));
    assert_eq!(bump(&mut vm2, &dex), 1);
    assert_eq!(bump(&mut vm1, &dex), 3);
    assert_eq!(bump(&mut vm2, &dex), 2);

    // Inspection still works after both Vms ran against it.
    assert_eq!(dex.class_names().collect::<Vec<_>>(), vec!["LCounter;"]);
}
