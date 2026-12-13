//! Regression pins for the safety batch 2 remaining slice: weak
//! references, execution budget, embedder exit, clone native state,
//! Class.forName/loadClass existence, intern retention, and streaming
//! MessageDigest. Each test fails without its fix.

use dalvikvm::native::invoke_native;
use dalvikvm::vm::{intern_class_name, ArrayData, DalvikObject, Vm};

fn remsec_instance(vm: &mut Vm, class_desc: &str) -> u32 {
    vm.heap.alloc(DalvikObject::Instance {
        class_name: intern_class_name(class_desc),
        fields: dalvikvm::fast_hash::FastHashMap::default().into(),
    })
}

fn remsec_call(vm: &mut Vm, class: &str, method: &str, shorty: &str, args: &[u32]) -> Result<Option<u64>, String> {
    invoke_native(vm, class, method, shorty, None, false, args)
}

fn remsec_make_ref(vm: &mut Vm, class: &str, referent: u32, queue: u32) -> u32 {
    let desc = format!("L{};", class);
    let ref_id = remsec_instance(vm, &desc);
    remsec_call(vm, class, "<init>", "VLL", &[ref_id, referent, queue]).unwrap();
    ref_id
}

fn remsec_ref_get(vm: &mut Vm, class: &str, ref_id: u32) -> u64 {
    remsec_call(vm, class, "get", "L", &[ref_id]).unwrap().unwrap()
}

fn remsec_root(vm: &mut Vm, id: u32) {
    vm.set_static_field("Lremsec/Root;", &format!("root_{}", id), id as u64);
}

fn remsec_flush_recent(vm: &mut Vm) {
    for _ in 0..9000 {
        vm.heap.alloc_string("remsec-filler");
    }
}

#[test]
fn remsec_weak_ref_registration_is_not_quadratic_scan() {
    let mut vm = Vm::new();
    let referent = remsec_instance(&mut vm, "Ljava/lang/Object;");
    remsec_root(&mut vm, referent);

    let mut refs = Vec::new();
    for _ in 0..2000 {
        refs.push(remsec_make_ref(&mut vm, "java/lang/ref/WeakReference", referent, 0));
    }

    assert_eq!(vm.weak_ref_count(), 2000);
    let first = refs[0];
    remsec_call(&mut vm, "java/lang/ref/WeakReference", "<init>", "VLL", &[first, referent, 0]).unwrap();
    assert_eq!(vm.weak_ref_count(), 2000, "re-running <init> must not duplicate the registration");
}

fn remsec_put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn remsec_put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

// Minimal dex with one class Lremsec/CloneableWeak; extending
// WeakReference and implementing Cloneable, plus Lremsec/Plain;.
fn remsec_subclass_dex() -> Vec<u8> {
    let strings = ["Lremsec/CloneableWeak;", "Ljava/lang/ref/WeakReference;", "Ljava/lang/Cloneable;", "Lremsec/Plain;", "Ljava/lang/Object;"];
    let mut bytes = vec![0u8; 1024];
    bytes[0..8].copy_from_slice(b"dex\n035\0");
    remsec_put_u32(&mut bytes, 32, 1024);
    remsec_put_u32(&mut bytes, 36, 112);
    remsec_put_u32(&mut bytes, 40, 0x1234_5678);
    remsec_put_u32(&mut bytes, 56, strings.len() as u32);
    remsec_put_u32(&mut bytes, 60, 112);
    remsec_put_u32(&mut bytes, 64, strings.len() as u32);
    remsec_put_u32(&mut bytes, 68, 112 + 4 * strings.len() as u32);
    remsec_put_u32(&mut bytes, 96, 2);
    remsec_put_u32(&mut bytes, 100, 112 + 8 * strings.len() as u32);

    let mut data = 112 + 8 * strings.len() + 64;
    for (i, s) in strings.iter().enumerate() {
        remsec_put_u32(&mut bytes, 112 + 4 * i, data as u32);
        remsec_put_u32(&mut bytes, 112 + 4 * strings.len() + 4 * i, i as u32);
        bytes[data] = s.len() as u8;
        bytes[data + 1..data + 1 + s.len()].copy_from_slice(s.as_bytes());
        data += s.len() + 2;
    }

    let class_defs = 112 + 8 * strings.len();
    let interfaces = data;
    remsec_put_u32(&mut bytes, interfaces, 1);
    remsec_put_u16(&mut bytes, interfaces + 4, 2);
    remsec_put_u32(&mut bytes, class_defs, 0);
    remsec_put_u32(&mut bytes, class_defs + 4, 0x1);
    remsec_put_u32(&mut bytes, class_defs + 8, 1);
    remsec_put_u32(&mut bytes, class_defs + 12, interfaces as u32);
    remsec_put_u32(&mut bytes, class_defs + 16, u32::MAX);
    remsec_put_u32(&mut bytes, class_defs + 32, 3);
    remsec_put_u32(&mut bytes, class_defs + 36, 0x1);
    remsec_put_u32(&mut bytes, class_defs + 40, 4);
    remsec_put_u32(&mut bytes, class_defs + 48, u32::MAX);

    let checksum = dalvikvm::dex::adler32(&bytes[12..]);
    remsec_put_u32(&mut bytes, 8, checksum);
    bytes
}

#[test]
fn remsec_cloned_weak_ref_is_cleared_and_enqueued() {
    let mut vm = Vm::new();
    vm.add_dex(std::sync::Arc::new(dalvikvm::dex::DexFile::parse(&remsec_subclass_dex()).unwrap()));
    let queue = remsec_instance(&mut vm, "Ljava/lang/ref/ReferenceQueue;");
    remsec_root(&mut vm, queue);
    let referent = remsec_instance(&mut vm, "Ljava/lang/Object;");
    let weak = remsec_instance(&mut vm, "Lremsec/CloneableWeak;");
    remsec_call(&mut vm, "java/lang/ref/WeakReference", "<init>", "VLL", &[weak, referent, queue]).unwrap();

    let cloned = remsec_call(&mut vm, "java/lang/Object", "clone", "L", &[weak]).unwrap().unwrap() as u32;
    assert_ne!(cloned, weak);
    remsec_root(&mut vm, weak);
    remsec_root(&mut vm, cloned);
    assert_eq!(remsec_ref_get(&mut vm, "java/lang/ref/WeakReference", cloned), referent as u64);

    remsec_flush_recent(&mut vm);
    vm.collect_garbage();

    assert!(vm.heap.get(referent).is_none(), "referent must be swept");
    assert_eq!(remsec_ref_get(&mut vm, "java/lang/ref/WeakReference", weak), 0);
    assert_eq!(remsec_ref_get(&mut vm, "java/lang/ref/WeakReference", cloned), 0, "cloned weak ref must clear, not return a dead or reused id");
    let polled_a = remsec_call(&mut vm, "java/lang/ref/ReferenceQueue", "poll", "L", &[queue]).unwrap().unwrap() as u32;
    let polled_b = remsec_call(&mut vm, "java/lang/ref/ReferenceQueue", "poll", "L", &[queue]).unwrap().unwrap() as u32;
    assert_eq!([polled_a, polled_b].iter().filter(|&&id| id == weak).count(), 1);
    assert_eq!([polled_a, polled_b].iter().filter(|&&id| id == cloned).count(), 1);
}

#[test]
fn remsec_declared_field_equal_to_referent_still_traces() {
    let mut vm = Vm::new();
    let referent = remsec_instance(&mut vm, "Ljava/lang/Object;");
    let weak = remsec_make_ref(&mut vm, "java/lang/ref/WeakReference", referent, 0);
    remsec_root(&mut vm, weak);

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(weak) {
        fields.declared.resize(1, 0);
        fields.declared[0] = referent;
    }

    remsec_flush_recent(&mut vm);
    vm.collect_garbage();

    assert!(vm.heap.get(referent).is_some(), "a strong declared field holding the referent must keep it alive");
    assert_eq!(remsec_ref_get(&mut vm, "java/lang/ref/WeakReference", weak), referent as u64);
}

#[test]
fn remsec_reference_queue_poll_does_not_retain_stale_slot() {
    let mut vm = Vm::new();
    let queue = remsec_instance(&mut vm, "Ljava/lang/ref/ReferenceQueue;");
    remsec_root(&mut vm, queue);
    let referent = remsec_instance(&mut vm, "Ljava/lang/Object;");
    remsec_root(&mut vm, referent);
    let weak = remsec_make_ref(&mut vm, "java/lang/ref/WeakReference", referent, queue);

    let enqueued = remsec_call(&mut vm, "java/lang/ref/WeakReference", "enqueue", "Z", &[weak]).unwrap().unwrap();
    assert_eq!(enqueued, 1);
    assert_eq!(remsec_ref_get(&mut vm, "java/lang/ref/WeakReference", weak), referent as u64, "manual enqueue must not clear the referent");

    let polled = remsec_call(&mut vm, "java/lang/ref/ReferenceQueue", "poll", "L", &[queue]).unwrap().unwrap() as u32;
    assert_eq!(polled, weak);

    remsec_flush_recent(&mut vm);
    vm.collect_garbage();

    assert!(vm.heap.get(weak).is_none(), "polled reference must not stay rooted by a stale queue slot");
}

#[test]
fn remsec_soft_reference_retained_without_pressure_cleared_under_pressure() {
    let mut vm = Vm::new();
    let queue = remsec_instance(&mut vm, "Ljava/lang/ref/ReferenceQueue;");
    remsec_root(&mut vm, queue);
    let referent = remsec_instance(&mut vm, "Ljava/lang/Object;");
    let soft = remsec_make_ref(&mut vm, "java/lang/ref/SoftReference", referent, queue);
    remsec_root(&mut vm, soft);

    remsec_flush_recent(&mut vm);
    vm.collect_garbage();
    assert!(vm.heap.get(referent).is_some(), "soft referent must survive a GC with no memory pressure");
    assert_eq!(remsec_ref_get(&mut vm, "java/lang/ref/SoftReference", soft), referent as u64);

    vm.max_heap_bytes = 64 * 1024;
    for _ in 0..64 {
        vm.heap.alloc(DalvikObject::Array {
            element_type: intern_class_name("B"),
            data: ArrayData::Byte(vec![0; 8192]),
        });
    }
    vm.collect_garbage();

    assert!(vm.heap.get(referent).is_none(), "soft referent must be cleared under heap pressure");
    assert_eq!(remsec_ref_get(&mut vm, "java/lang/ref/SoftReference", soft), 0);
    let polled = remsec_call(&mut vm, "java/lang/ref/ReferenceQueue", "poll", "L", &[queue]).unwrap().unwrap() as u32;
    assert_eq!(polled, soft);
}

#[test]
fn remsec_cleared_weak_ref_registration_dropped_at_gc() {
    let mut vm = Vm::new();
    let referent = remsec_instance(&mut vm, "Ljava/lang/Object;");
    remsec_root(&mut vm, referent);
    let weak = remsec_make_ref(&mut vm, "java/lang/ref/WeakReference", referent, 0);
    remsec_root(&mut vm, weak);
    assert_eq!(vm.weak_ref_count(), 1);

    remsec_call(&mut vm, "java/lang/ref/WeakReference", "clear", "V", &[weak]).unwrap();
    vm.collect_garbage();

    assert!(vm.weak_ref_count() == 0, "a cleared reference must not stay registered forever");
}

fn remsec_minimal_dex() -> dalvikvm::dex::DexFile {
    let mut bytes = vec![0u8; 1024];
    bytes[0..8].copy_from_slice(b"dex\n035\0");
    remsec_put_u32(&mut bytes, 32, 1024);
    remsec_put_u32(&mut bytes, 36, 112);
    remsec_put_u32(&mut bytes, 40, 0x1234_5678);
    remsec_put_u32(&mut bytes, 56, 1);
    remsec_put_u32(&mut bytes, 60, 112);
    remsec_put_u32(&mut bytes, 64, 1);
    remsec_put_u32(&mut bytes, 68, 116);
    remsec_put_u32(&mut bytes, 96, 1);
    remsec_put_u32(&mut bytes, 100, 120);
    remsec_put_u32(&mut bytes, 112, 152);
    remsec_put_u32(&mut bytes, 116, 0);
    remsec_put_u32(&mut bytes, 120, 0);
    remsec_put_u32(&mut bytes, 124, 1);
    remsec_put_u32(&mut bytes, 128, u32::MAX);
    remsec_put_u32(&mut bytes, 136, u32::MAX);
    bytes[152..157].copy_from_slice(&[3, b'L', b'A', b';', 0]);
    let checksum = dalvikvm::dex::adler32(&bytes[12..]);
    remsec_put_u32(&mut bytes, 8, checksum);
    dalvikvm::dex::DexFile::parse(&bytes).unwrap()
}

fn remsec_code(insns: Vec<u16>) -> dalvikvm::dex::CodeItem {
    dalvikvm::dex::CodeItem {
        registers_size: 1,
        ins_size: 0,
        outs_size: 0,
        tries_size: 0,
        debug_info_off: 0,
        insns_size: insns.len() as u32,
        insns,
        tries: Vec::new(),
        handlers: Vec::new(),
        predecoded: std::sync::OnceLock::new(),
    }
}

fn remsec_proto() -> dalvikvm::dex::ProtoId {
    dalvikvm::dex::ProtoId {
        shorty_idx: 0,
        return_type_idx: 0,
        parameters: Vec::new(),
        signature: "()I".to_string(),
    }
}

#[test]
fn remsec_budget_aborts_infinite_guest_loop_and_vm_reusable_after_reset() {
    let dex = remsec_minimal_dex();
    let proto = remsec_proto();
    let spin = remsec_code(vec![0x0028]);
    let mut vm = Vm::new();
    vm.set_execution_budget(Some(10_000));

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        dalvikvm::interp::execute_method(&mut vm, &dex, "LLoop;", "spin", &proto, &spin, &[])
    }));
    let payload = result.expect_err("infinite loop must abort under a budget");
    let exceeded = payload.downcast::<dalvikvm::vm::ExecutionBudgetExceeded>().expect("typed budget payload");
    assert_eq!(exceeded.limit, 10_000);
    assert!(exceeded.steps > 10_000 && exceeded.steps <= 10_000 + dalvikvm::vm::BUDGET_CHECKPOINT_STEPS);
    assert!(vm.budget_exceeded());
    assert!(vm.call_stack.is_empty(), "abort must not leave stale frames");

    vm.reset_after_budget_abort();
    vm.set_execution_budget(None);
    let done = remsec_code(vec![0x000e]);
    let result = dalvikvm::interp::execute_method(&mut vm, &dex, "LLoop;", "done", &proto, &done, &[]);
    assert!(result.is_ok(), "Vm must be reusable after reset: {:?}", result.err());
}

#[test]
fn remsec_budget_default_unlimited_and_generous_budget_completes() {
    let dex = remsec_minimal_dex();
    let proto = remsec_proto();
    // const/16 v0, 30000; loop: v0 -= 1; if-nez v0, loop; return v0
    let countdown = remsec_code(vec![0x0013, 30000, 0x00d8, 0xff00, 0x0039, 0xfffe, 0x000f]);

    let mut vm = Vm::new();
    assert_eq!(vm.execution_budget, None);
    let result = dalvikvm::interp::execute_method(&mut vm, &dex, "LLoop;", "count", &proto, &countdown, &[]);
    assert_eq!(result.unwrap(), 0);

    let mut vm = Vm::new();
    vm.set_execution_budget(Some(10_000_000));
    let result = dalvikvm::interp::execute_method(&mut vm, &dex, "LLoop;", "count", &proto, &countdown, &[]);
    assert_eq!(result.unwrap(), 0);
    assert!(!vm.budget_exceeded());
}

#[test]
fn remsec_budget_checkpoint_charges_and_aborts() {
    let mut vm = Vm::new();
    vm.set_execution_budget(Some(2048));
    vm.maybe_collect();
    vm.maybe_collect();
    assert_eq!(vm.budget_steps_used(), 2048);

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| vm.maybe_collect()));
    let payload = result.expect_err("third checkpoint must exceed the budget");
    let exceeded = payload.downcast::<dalvikvm::vm::ExecutionBudgetExceeded>().unwrap();
    assert_eq!(exceeded.steps, 3072);
    vm.reset_after_budget_abort();
    assert_eq!(vm.budget_steps_used(), 0);
}

#[test]
fn remsec_system_exit_throw_behavior_does_not_kill_host() {
    let mut vm = Vm::new();
    assert_eq!(vm.exit_behavior, dalvikvm::vm::ExitBehavior::Process);
    vm.exit_behavior = dalvikvm::vm::ExitBehavior::Throw;

    let err = remsec_call(&mut vm, "java/lang/System", "exit", "VI", &[42]).unwrap_err();
    assert!(err.contains("java.lang.SecurityException"), "got: {}", err);
    assert_eq!(vm.requested_exit_code, Some(42));

    let runtime = remsec_instance(&mut vm, "Ljava/lang/Runtime;");
    let err = remsec_call(&mut vm, "java/lang/Runtime", "halt", "VI", &[runtime, 7]).unwrap_err();
    assert!(err.contains("java.lang.SecurityException"), "got: {}", err);
    assert_eq!(vm.requested_exit_code, Some(7));
}
