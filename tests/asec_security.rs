//! Regression tests for security slice A: monitor validation, class-init
//! locking, and interpreter preemption. Hand-crafted dex (shared builder in
//! tests/common) because monitor-exit on a non-owner and
//! similar shapes cannot be produced by a Java compiler.

use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::vm::Vm;

mod common;

use common::{CodeSpec, DexBuilder, MethodSpec};

fn const4(reg: u16, lit: i32) -> u16 {
    0x12 | (reg << 8) | (((lit & 0xf) as u16) << 12)
}

fn ret(reg: u16) -> u16 {
    0x0f | (reg << 8)
}

fn move_ex(reg: u16) -> u16 {
    0x0d | (reg << 8)
}

fn asec_setup(vm: &mut Vm, builder: &mut DexBuilder) -> Arc<DexFile> {
    let bytes = builder.build();
    let dex = Arc::new(DexFile::parse(&bytes).expect("crafted dex must parse"));
    vm.dex_files.push(dex.clone());
    dex
}

fn asec_run(vm: &mut Vm, dex: &Arc<DexFile>, class: &str, method: &str, args: &[u32]) -> Result<u64, String> {
    let def = dex.find_class(class).expect("crafted class");
    for encoded in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
        let (_, name, proto) = dex.get_method(encoded.method_idx).expect("crafted method");
        if name == method {
            let code = encoded.code.as_ref().expect("crafted code");
            return dalvikvm::interp::execute_method(vm, dex, class, method, proto, code, args);
        }
    }
    panic!("crafted method {} not found", method);
}

fn asec_instance(vm: &mut Vm, desc: &str) -> u32 {
    vm.alloc_instance(desc, dalvikvm::vm::InstanceFields::default())
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn asec_spawn(vm_ptr: usize, body: impl FnOnce(&mut Vm) + Send + 'static) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        dalvikvm::threading::run_guest_thread(move || {
            // SAFETY: the boxed Vm outlives every spawned guest thread in
            // these tests, and run_guest_thread holds the GIL for the
            // whole body so only one thread touches the Vm at a time.
            let vm = unsafe { &mut *(vm_ptr as *mut Vm) };
            body(vm);
        });
    })
}

fn asec_wait_until(flag: &AtomicBool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if flag.load(Ordering::SeqCst) {
            return true;
        }

        std::thread::sleep(Duration::from_millis(5));
    }

    flag.load(Ordering::SeqCst)
}

fn monitor_enter(reg: u16) -> u16 {
    0x1d | (reg << 8)
}

fn monitor_exit(reg: u16) -> u16 {
    0x1e | (reg << 8)
}

// try { <op> v1; return 1; } catch (<catch_type>) { return 7; }
fn asec_monitor_op_code(op: u16, catch_type: &str) -> CodeSpec {
    let insns = vec![op, const4(0, 1), ret(0), move_ex(0), const4(0, 7), ret(0)];
    CodeSpec::new(2, 1, insns).catching(0, 3, catch_type, 3)
}

fn asec_monitor_vm(op: u16, catch_type: &str) -> (Vm, Arc<DexFile>) {
    let mut builder = DexBuilder::new();
    let method_idx = builder.method_idx("LMain;", "probe", "I", &["Ljava/lang/Object;"]);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx, code: asec_monitor_op_code(op, catch_type) }]);

    let mut vm = Vm::new();
    let dex = asec_setup(&mut vm, &mut builder);
    (vm, dex)
}

#[test]
fn asec_monitor_enter_null_throws_catchable_npe() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_enter(1), "Ljava/lang/NullPointerException;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[0]).unwrap(), 7, "monitor-enter on null must throw NullPointerException");
}

#[test]
fn asec_monitor_exit_null_throws_catchable_npe() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_exit(1), "Ljava/lang/NullPointerException;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[0]).unwrap(), 7, "monitor-exit on null must throw NullPointerException");
}

#[test]
fn asec_monitor_enter_forged_id_throws_catchable_npe() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_enter(1), "Ljava/lang/NullPointerException;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[999_999]).unwrap(), 7, "monitor-enter on a forged id must not create a phantom monitor");
    assert_eq!(vm.monitor_hold_count(999_999), 0);
}

#[test]
fn asec_monitor_exit_non_owner_throws_catchable_imse() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_exit(1), "Ljava/lang/IllegalMonitorStateException;");
    let lock = asec_instance(&mut vm, "Ljava/lang/Object;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[lock]).unwrap(), 7, "monitor-exit without owning must throw IllegalMonitorStateException");
}

#[test]
fn asec_monitor_exit_non_owner_catchable_as_runtime_exception() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_exit(1), "Ljava/lang/RuntimeException;");
    let lock = asec_instance(&mut vm, "Ljava/lang/Object;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[lock]).unwrap(), 7, "IllegalMonitorStateException must be catchable as RuntimeException");
}

#[test]
fn asec_monitor_reentrant_enter_exit_then_extra_exit_throws() {
    let _serial = serial();
    let mut builder = DexBuilder::new();
    let method_idx = builder.method_idx("LMain;", "probe", "I", &["Ljava/lang/Object;"]);
    let insns = vec![monitor_enter(1), monitor_enter(1), monitor_exit(1), monitor_exit(1), monitor_exit(1), const4(0, 1), ret(0), move_ex(0), const4(0, 7), ret(0)];
    let code = CodeSpec::new(2, 1, insns).catching(0, 7, "Ljava/lang/IllegalMonitorStateException;", 7);
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx, code }]);

    let mut vm = Vm::new();
    let dex = asec_setup(&mut vm, &mut builder);
    let lock = asec_instance(&mut vm, "Ljava/lang/Object;");

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[lock]).unwrap(), 7, "balanced reentrant enter/exit must work and the extra exit must throw");
    assert_eq!(vm.monitor_hold_count(lock), 0, "monitor must be fully released after balanced exits");
}

#[test]
fn asec_monitor_exit_other_threads_monitor_throws_and_keeps_lock() {
    let _serial = serial();
    let (mut vm, dex) = asec_monitor_vm(monitor_exit(1), "Ljava/lang/IllegalMonitorStateException;");
    let lock = asec_instance(&mut vm, "Ljava/lang/Object;");
    let vm_ptr = &mut vm as *mut Vm as usize;

    let held = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let held_flag = Arc::clone(&held);
    let release_flag = Arc::clone(&release);
    let owner = asec_spawn(vm_ptr, move |vm| {
        vm.monitor_enter(lock);
        held_flag.store(true, Ordering::SeqCst);
        while !release_flag.load(Ordering::SeqCst) {
            dalvikvm::threading::sleep_releasing(Duration::from_millis(5));
        }

        vm.monitor_exit(lock);
    });

    assert!(asec_wait_until(&held, Duration::from_secs(5)), "owner thread must take the monitor");
    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[lock]).unwrap(), 7, "exiting another thread's monitor must throw");

    release.store(true, Ordering::SeqCst);
    owner.join().unwrap();
}

fn sget(reg: u16, field_idx: u32) -> [u16; 2] {
    [0x60 | (reg << 8), field_idx as u16]
}

fn sput(reg: u16, field_idx: u32) -> [u16; 2] {
    [0x67 | (reg << 8), field_idx as u16]
}

fn add_int_lit8(dst: u16, src: u16, lit: i32) -> [u16; 2] {
    [0xd8 | (dst << 8), src | (((lit & 0xff) as u16) << 8)]
}

fn invoke_static0(method_idx: u32) -> [u16; 3] {
    [0x71, method_idx as u16, 0]
}

fn return_void() -> u16 {
    0x0e
}

// <clinit> { count = count + 1; } plus an empty static touch().
fn asec_counting_class(builder: &mut DexBuilder, desc: &str, superclass: &str) {
    let count_idx = builder.field_idx(desc, "I", "count");
    let clinit_idx = builder.method_idx(desc, "<clinit>", "V", &[]);
    let touch_idx = builder.method_idx(desc, "touch", "V", &[]);
    let mut clinit = Vec::new();
    clinit.extend_from_slice(&sget(0, count_idx));
    clinit.extend_from_slice(&add_int_lit8(0, 0, 1));
    clinit.extend_from_slice(&sput(0, count_idx));
    clinit.push(return_void());
    builder.add_class(desc, Some(superclass), &[], vec![count_idx], vec![
        MethodSpec { method_idx: clinit_idx, code: CodeSpec::new(1, 0, clinit) },
        MethodSpec { method_idx: touch_idx, code: CodeSpec::new(0, 0, vec![return_void()]) },
    ]);
}

#[test]
fn asec_clinit_runs_exactly_once_superclass_first() {
    let _serial = serial();
    let mut builder = DexBuilder::new();
    asec_counting_class(&mut builder, "LBase;", "Ljava/lang/Object;");
    asec_counting_class(&mut builder, "LSub;", "LBase;");
    let touch_idx = builder.method_idx("LSub;", "touch", "V", &[]);
    let base_count_idx = builder.field_idx("LBase;", "I", "count");
    let sub_count_idx = builder.field_idx("LSub;", "I", "count");
    let probe_idx = builder.method_idx("LMain;", "probe", "I", &[]);
    let mut probe = Vec::new();
    probe.extend_from_slice(&invoke_static0(touch_idx));
    probe.extend_from_slice(&invoke_static0(touch_idx));
    probe.extend_from_slice(&sget(0, base_count_idx));
    probe.extend_from_slice(&sget(1, sub_count_idx));
    probe.extend_from_slice(&[0x90 | (0 << 8), 0 | (1 << 8)]); // add-int v0, v0, v1
    probe.push(ret(0));
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx: probe_idx, code: CodeSpec::new(2, 0, probe) }]);

    let mut vm = Vm::new();
    let dex = asec_setup(&mut vm, &mut builder);

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[]).unwrap(), 2, "base and sub <clinit> must each run exactly once across repeated active use");
    assert!(vm.is_class_initialized("LSub;"));
}

#[test]
fn asec_clinit_failure_then_no_class_def_found() {
    let _serial = serial();
    let mut builder = DexBuilder::new();
    let clinit_idx = builder.method_idx("LBad;", "<clinit>", "V", &[]);
    let touch_idx = builder.method_idx("LBad;", "touch", "V", &[]);
    // div-int v0, v0, v1 with v1 = 0: ArithmeticException in <clinit>.
    let clinit = vec![const4(0, 1), const4(1, 0), 0x93, 0 | (1 << 8), return_void()];
    builder.add_class("LBad;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![
        MethodSpec { method_idx: clinit_idx, code: CodeSpec::new(2, 0, clinit) },
        MethodSpec { method_idx: touch_idx, code: CodeSpec::new(0, 0, vec![return_void()]) },
    ]);
    let probe_idx = builder.method_idx("LMain;", "probe", "I", &[]);
    let mut probe = Vec::new();
    probe.extend_from_slice(&invoke_static0(touch_idx));
    probe.push(const4(0, 1));
    probe.push(ret(0));
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx: probe_idx, code: CodeSpec::new(1, 0, probe) }]);

    let mut vm = Vm::new();
    let dex = asec_setup(&mut vm, &mut builder);

    let first = asec_run(&mut vm, &dex, "LMain;", "probe", &[]).unwrap_err();
    assert!(first.contains("ExceptionInInitializerError"), "first active use must surface ExceptionInInitializerError, got: {first}");
    assert!(!vm.is_class_initialized("LBad;"), "failed class must not be published as initialized");

    let second = asec_run(&mut vm, &dex, "LMain;", "probe", &[]).unwrap_err();
    assert!(second.contains("NoClassDefFoundError"), "later active use of an erroneous class must throw NoClassDefFoundError, got: {second}");
}

#[test]
fn asec_clinit_recursive_active_use_returns() {
    let _serial = serial();
    let mut builder = DexBuilder::new();
    let count_idx = builder.field_idx("LSelf;", "I", "count");
    let clinit_idx = builder.method_idx("LSelf;", "<clinit>", "V", &[]);
    let touch_idx = builder.method_idx("LSelf;", "touch", "V", &[]);
    let mut clinit = Vec::new();
    clinit.extend_from_slice(&invoke_static0(touch_idx));
    clinit.push(const4(0, 5));
    clinit.extend_from_slice(&sput(0, count_idx));
    clinit.push(return_void());
    builder.add_class("LSelf;", Some("Ljava/lang/Object;"), &[], vec![count_idx], vec![
        MethodSpec { method_idx: clinit_idx, code: CodeSpec::new(1, 0, clinit) },
        MethodSpec { method_idx: touch_idx, code: CodeSpec::new(0, 0, vec![return_void()]) },
    ]);
    let probe_idx = builder.method_idx("LMain;", "probe", "I", &[]);
    let mut probe = Vec::new();
    probe.extend_from_slice(&invoke_static0(touch_idx));
    probe.extend_from_slice(&sget(0, count_idx));
    probe.push(ret(0));
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx: probe_idx, code: CodeSpec::new(1, 0, probe) }]);

    let mut vm = Vm::new();
    let dex = asec_setup(&mut vm, &mut builder);

    assert_eq!(asec_run(&mut vm, &dex, "LMain;", "probe", &[]).unwrap(), 5, "recursive active use from the initializing thread must return, not deadlock");
}

#[test]
fn asec_clinit_concurrent_initializer_waits_and_runs_once() {
    let _serial = serial();
    let mut builder = DexBuilder::new();
    let count_idx = builder.field_idx("LSlow;", "I", "count");
    let slow_type_idx = builder.type_idx("LSlow;");
    let clinit_idx = builder.method_idx("LSlow;", "<clinit>", "V", &[]);
    let touch_idx = builder.method_idx("LSlow;", "touch", "V", &[]);
    // <clinit> blocks on the LSlow class-object monitor (held by the
    // test), then publishes count = count + 1.
    let mut clinit = Vec::new();
    clinit.extend_from_slice(&[0x1c, slow_type_idx as u16]); // const-class v0, LSlow;
    clinit.push(monitor_enter(0));
    clinit.extend_from_slice(&sget(1, count_idx));
    clinit.extend_from_slice(&add_int_lit8(1, 1, 1));
    clinit.extend_from_slice(&sput(1, count_idx));
    clinit.push(monitor_exit(0));
    clinit.push(return_void());
    builder.add_class("LSlow;", Some("Ljava/lang/Object;"), &[], vec![count_idx], vec![
        MethodSpec { method_idx: clinit_idx, code: CodeSpec::new(2, 0, clinit) },
        MethodSpec { method_idx: touch_idx, code: CodeSpec::new(0, 0, vec![return_void()]) },
    ]);
    let probe_idx = builder.method_idx("LMain;", "probe", "I", &[]);
    let mut probe = Vec::new();
    probe.extend_from_slice(&invoke_static0(touch_idx));
    probe.extend_from_slice(&sget(0, count_idx));
    probe.push(ret(0));
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], Vec::new(), vec![MethodSpec { method_idx: probe_idx, code: CodeSpec::new(1, 0, probe) }]);

    let mut vm = Box::new(Vm::new());
    let dex = asec_setup(&mut vm, &mut builder);
    let class_object = vm.get_or_create_class_object("LSlow;");
    vm.monitor_enter(class_object);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let first_done = Arc::new(AtomicBool::new(false));
    let second_done = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();
    for done in [Arc::clone(&first_done), Arc::clone(&second_done)] {
        let dex = Arc::clone(&dex);
        handles.push(asec_spawn(vm_ptr, move |vm| {
            let result = asec_run(vm, &dex, "LMain;", "probe", &[]).unwrap();
            assert_eq!(result, 1, "both threads must observe the single completed initialization");
            done.store(true, Ordering::SeqCst);
        }));
        std::thread::sleep(Duration::from_millis(150));
    }

    assert!(!first_done.load(Ordering::SeqCst), "initializer must block inside <clinit>");
    assert!(!second_done.load(Ordering::SeqCst), "concurrent active use must wait for initialization, not run against half-initialized statics");
    assert!(!vm.is_class_initialized("LSlow;"), "class must not be published before <clinit> completes");

    vm.monitor_exit(class_object);
    for handle in handles {
        handle.join().unwrap();
    }
    assert!(first_done.load(Ordering::SeqCst) && second_done.load(Ordering::SeqCst));
}

fn if_eqz(reg: u16, offset: i32) -> [u16; 2] {
    [0x38 | (reg << 8), offset as u16]
}

// spin: while (stop == 0) { count++; } return count;
fn asec_spin_vm() -> (Box<Vm>, Arc<DexFile>) {
    let mut builder = DexBuilder::new();
    let stop_idx = builder.field_idx("LMain;", "I", "stop");
    let count_a_idx = builder.field_idx("LMain;", "I", "countA");
    let count_b_idx = builder.field_idx("LMain;", "I", "countB");
    let spin_a = builder.method_idx("LMain;", "countA", "I", &[]);
    let spin_b = builder.method_idx("LMain;", "countB", "I", &[]);
    let stop_method = builder.method_idx("LMain;", "requestStop", "V", &[]);
    let mut stop_insns = vec![const4(0, 1)];
    stop_insns.extend_from_slice(&sput(0, stop_idx));
    stop_insns.push(return_void());
    builder.add_class("LMain;", Some("Ljava/lang/Object;"), &[], vec![stop_idx, count_a_idx, count_b_idx], vec![
        MethodSpec { method_idx: spin_a, code: CodeSpec::new(1, 0, {
            let mut insns = Vec::new();
            insns.extend_from_slice(&sget(0, stop_idx));
            insns.extend_from_slice(&if_eqz(0, 5));
            insns.extend_from_slice(&sget(0, count_a_idx));
            insns.push(ret(0));
            insns.extend_from_slice(&sget(0, count_a_idx));
            insns.extend_from_slice(&add_int_lit8(0, 0, 1));
            insns.extend_from_slice(&sput(0, count_a_idx));
            insns.push(0x28 | (((-13i32 & 0xff) as u16) << 8));
            insns
        }) },
        MethodSpec { method_idx: spin_b, code: CodeSpec::new(1, 0, {
            let mut insns = Vec::new();
            insns.extend_from_slice(&sget(0, stop_idx));
            insns.extend_from_slice(&if_eqz(0, 5));
            insns.extend_from_slice(&sget(0, count_b_idx));
            insns.push(ret(0));
            insns.extend_from_slice(&sget(0, count_b_idx));
            insns.extend_from_slice(&add_int_lit8(0, 0, 1));
            insns.extend_from_slice(&sput(0, count_b_idx));
            insns.push(0x28 | (((-13i32 & 0xff) as u16) << 8));
            insns
        }) },
        MethodSpec { method_idx: stop_method, code: CodeSpec::new(1, 0, stop_insns) },
    ]);

    let mut vm = Box::new(Vm::new());
    let dex = asec_setup(&mut vm, &mut builder);
    (vm, dex)
}

#[test]
fn asec_preempt_busy_guest_thread_does_not_starve_others() {
    let _serial = serial();
    let (mut vm, dex) = asec_spin_vm();
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let spinner_done = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&spinner_done);
    let spinner_dex = Arc::clone(&dex);
    let spinner = asec_spawn(vm_ptr, move |vm| {
        let count = asec_run(vm, &spinner_dex, "LMain;", "countA", &[]).unwrap();
        assert!(count > 0, "spinner must have made progress");
        done.store(true, Ordering::SeqCst);
    });

    std::thread::sleep(Duration::from_millis(200));
    assert!(!spinner_done.load(Ordering::SeqCst), "spinner runs until stop is set");

    // This active use needs the GIL: without preemption the busy
    // spinner holds it forever and this never runs.
    let stopper_done = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&stopper_done);
    let stopper = asec_spawn(vm_ptr, move |vm| {
        asec_run(vm, &dex, "LMain;", "requestStop", &[]).unwrap();
        done.store(true, Ordering::SeqCst);
    });

    assert!(asec_wait_until(&stopper_done, Duration::from_secs(5)), "stopper must get a GIL slice while another guest thread busy-loops");
    assert!(asec_wait_until(&spinner_done, Duration::from_secs(5)), "spinner must observe stop and finish");
    spinner.join().unwrap();
    stopper.join().unwrap();
}

#[test]
fn asec_preempt_two_busy_threads_both_progress() {
    let _serial = serial();
    let (mut vm, dex) = asec_spin_vm();
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let mut handles = Vec::new();
    let counts = Arc::new(Mutex::new(Vec::new()));
    for name in ["countA", "countB"] {
        let dex = Arc::clone(&dex);
        let counts = Arc::clone(&counts);
        handles.push(asec_spawn(vm_ptr, move |vm| {
            let count = asec_run(vm, &dex, "LMain;", name, &[]).unwrap();
            counts.lock().unwrap().push(count);
        }));
    }

    std::thread::sleep(Duration::from_millis(400));
    asec_run(&mut vm, &dex, "LMain;", "requestStop", &[]).unwrap();
    for handle in handles {
        handle.join().unwrap();
    }

    let counts = counts.lock().unwrap();
    assert_eq!(counts.len(), 2);
    assert!(counts.iter().all(|&count| count > 100), "both busy threads must receive slices, got counts {counts:?}");
}
