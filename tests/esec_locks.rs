//! Regression tests for slice E: real ReentrantLock and Condition
//! semantics. The previous Lock native was a no-op and ReentrantLock
//! was unimplemented, so mutual exclusion, ownership checks, and
//! interrupt behavior were all fake.
//!
//! The GIL is process-global, so every test serializes on one mutex,
//! matching tests/thrsec2_security.rs.

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dalvikvm::native::invoke_native;
use dalvikvm::vm::{DalvikObject, Vm};

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

const LOCK: &str = "java/util/concurrent/locks/ReentrantLock";
const LOCK_IFACE: &str = "java/util/concurrent/locks/Lock";
const CONDITION: &str = "java/util/concurrent/locks/Condition";

fn esec_instance(vm: &mut Vm, class_name: &str, fields: &[(&str, u32)]) -> u32 {
    let mut map = dalvikvm::fast_hash::FastHashMap::default();
    for (name, value) in fields {
        map.insert(name.to_string(), *value);
    }

    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name(class_name),
        fields: map.into(),
    })
}

fn esec_thread(vm: &mut Vm, name: &str) -> u32 {
    let name_id = vm.heap.alloc_string(name);
    esec_instance(vm, "Ljava/lang/Thread;", &[("name", name_id), ("started", 1), ("alive", 1), ("interrupted", 0), ("daemon", 0), ("target", 0)])
}

fn esec_lock(vm: &mut Vm, fair: bool) -> u32 {
    let lock = esec_instance(vm, "Ljava/util/concurrent/locks/ReentrantLock;", &[]);
    let result = invoke_native(vm, LOCK, "<init>", "VZ", Some("(Z)V"), false, &[lock, fair as u32]);
    assert!(result.is_ok(), "lock init: {result:?}");
    lock
}

fn esec_time_unit(vm: &mut Vm, ordinal: u32) -> u32 {
    esec_instance(vm, "Ljava/util/concurrent/TimeUnit;", &[("ordinal", ordinal)])
}

fn esec_call(vm: &mut Vm, class: &str, method: &str, sig: &str, args: &[u32]) -> Result<Option<u64>, String> {
    invoke_native(vm, class, method, "", Some(sig), false, args)
}

fn esec_lock_call(vm: &mut Vm, lock: u32, method: &str) -> Result<Option<u64>, String> {
    let sig = match method {
        "tryLock" | "isLocked" | "isFair" | "isHeldByCurrentThread" | "hasQueuedThreads" => "()Z",
        "getHoldCount" | "getQueueLength" => "()I",
        "newCondition" => "()Ljava/util/concurrent/locks/Condition;",
        "getOwner" => "()Ljava/lang/Thread;",
        "getQueuedThreads" => "()Ljava/util/Collection;",
        "toString" => "()Ljava/lang/String;",
        _ => "()V",
    };

    esec_call(vm, LOCK, method, sig, &[lock])
}

fn esec_try_lock_timed(vm: &mut Vm, lock: u32, timeout: i64, unit: u32) -> Result<Option<u64>, String> {
    esec_call(vm, LOCK, "tryLock", "(JLjava/util/concurrent/TimeUnit;)Z", &[lock, timeout as u64 as u32, (timeout as u64 >> 32) as u32, unit])
}

fn esec_spawn(vm_ptr: usize, thread_id: u32, body: impl FnOnce(&mut Vm) + Send + 'static) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        dalvikvm::threading::run_guest_thread(move || {
            dalvikvm::threading::set_current_thread(thread_id);
            // SAFETY: the boxed Vm outlives every spawned guest thread
            // in these tests, and run_guest_thread holds the GIL for
            // the whole body so only one thread touches the Vm.
            let vm = unsafe { &mut *(vm_ptr as *mut Vm) };
            body(vm);
        });
    })
}

fn esec_with_gil<R>(vm_ptr: usize, thread_id: u32, body: impl FnOnce(&mut Vm) -> R) -> R {
    let mut result = None;
    dalvikvm::threading::run_guest_thread(|| {
        dalvikvm::threading::set_current_thread(thread_id);
        // SAFETY: same boxed-Vm and GIL argument as esec_spawn.
        let vm = unsafe { &mut *(vm_ptr as *mut Vm) };
        result = Some(body(vm));
    });

    result.unwrap()
}

fn esec_wait_until(flag: &AtomicBool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if flag.load(Ordering::SeqCst) {
            return true;
        }

        std::thread::sleep(Duration::from_millis(5));
    }

    flag.load(Ordering::SeqCst)
}

fn esec_wait_queue(vm_ptr: usize, main_thread: u32, lock: u32, want: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        let length = esec_with_gil(vm_ptr, main_thread, |vm| esec_lock_call(vm, lock, "getQueueLength").unwrap().unwrap());
        if length == want {
            return true;
        }

        std::thread::sleep(Duration::from_millis(5));
    }

    false
}

#[test]
fn esec_reentrant_lock_excludes_other_thread_and_reenters() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let other_thread = esec_thread(&mut vm, "esec-other");
    let lock = esec_lock(&mut vm, false);
    let millis = esec_time_unit(&mut vm, 2);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        esec_lock_call(vm, lock, "lock").unwrap();
        assert_eq!(esec_lock_call(vm, lock, "getHoldCount").unwrap(), Some(2));
        assert_eq!(esec_lock_call(vm, lock, "isLocked").unwrap(), Some(1));
        assert_eq!(esec_lock_call(vm, lock, "isHeldByCurrentThread").unwrap(), Some(1));
        assert_eq!(esec_lock_call(vm, lock, "getOwner").unwrap(), Some(main_thread as u64));
        assert_eq!(esec_lock_call(vm, lock, "tryLock").unwrap(), Some(1), "reentrant tryLock");
        assert_eq!(esec_lock_call(vm, lock, "getHoldCount").unwrap(), Some(3));
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    let acquired = Arc::new(AtomicBool::new(false));
    let acquired_flag = Arc::clone(&acquired);
    let waiter = esec_spawn(vm_ptr, other_thread, move |vm| {
        assert_eq!(esec_lock_call(vm, lock, "tryLock").unwrap(), Some(0), "held lock must refuse tryLock");
        assert_eq!(esec_lock_call(vm, lock, "isHeldByCurrentThread").unwrap(), Some(0));
        assert_eq!(esec_lock_call(vm, lock, "getHoldCount").unwrap(), Some(0));
        let started = Instant::now();
        assert_eq!(esec_try_lock_timed(vm, lock, 60, millis).unwrap(), Some(0), "timed tryLock must time out");
        assert!(started.elapsed() >= Duration::from_millis(45), "timed tryLock returned early: {:?}", started.elapsed());
        esec_lock_call(vm, lock, "lock").unwrap();
        acquired_flag.store(true, Ordering::SeqCst);
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    assert!(esec_wait_queue(vm_ptr, main_thread, lock, 1), "waiter must queue");
    std::thread::sleep(Duration::from_millis(80));
    assert!(!acquired.load(Ordering::SeqCst), "waiter acquired a held lock");

    esec_with_gil(vm_ptr, main_thread, |vm| {
        assert_eq!(esec_lock_call(vm, lock, "hasQueuedThreads").unwrap(), Some(1));
        let queued = esec_call(vm, LOCK, "hasQueuedThread", "(Ljava/lang/Thread;)Z", &[lock, other_thread]).unwrap();
        assert_eq!(queued, Some(1));
        let threads = esec_lock_call(vm, lock, "getQueuedThreads").unwrap().unwrap() as u32;
        match vm.heap.get(threads) {
            Some(DalvikObject::Instance { fields, .. }) => {
                assert_eq!(fields.coll_len(), 1);
                assert_eq!(fields.elem_ref(0).copied(), Some(other_thread));
            }
            _ => panic!("getQueuedThreads must return a list"),
        }

        esec_lock_call(vm, lock, "unlock").unwrap();
        assert_eq!(esec_lock_call(vm, lock, "getHoldCount").unwrap(), Some(1));
    });

    std::thread::sleep(Duration::from_millis(80));
    assert!(!acquired.load(Ordering::SeqCst), "one unlock of two holds must not release the lock");

    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "unlock").unwrap();
        assert_eq!(esec_lock_call(vm, lock, "isLocked").unwrap(), Some(0));
    });

    assert!(esec_wait_until(&acquired, Duration::from_secs(5)), "waiter must acquire after final unlock");
    waiter.join().unwrap();
}

#[test]
fn esec_unlock_by_non_owner_throws() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let other_thread = esec_thread(&mut vm, "esec-other");
    let lock = esec_lock(&mut vm, false);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        let err = esec_lock_call(vm, lock, "unlock").unwrap_err();
        assert!(err.contains("IllegalMonitorStateException"), "unlock of unlocked lock: {err}");
        esec_lock_call(vm, lock, "lock").unwrap();
    });

    let other = esec_spawn(vm_ptr, other_thread, move |vm| {
        let err = esec_lock_call(vm, lock, "unlock").unwrap_err();
        assert!(err.contains("IllegalMonitorStateException"), "unlock by non-owner: {err}");
    });
    other.join().unwrap();

    esec_with_gil(vm_ptr, main_thread, |vm| {
        assert_eq!(esec_lock_call(vm, lock, "getHoldCount").unwrap(), Some(1), "failed unlock must not release");
        esec_lock_call(vm, lock, "unlock").unwrap();
        let err = esec_lock_call(vm, lock, "unlock").unwrap_err();
        assert!(err.contains("IllegalMonitorStateException"), "double unlock: {err}");
    });
}

#[test]
fn esec_timed_try_lock_argument_checks() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let lock = esec_lock(&mut vm, true);
    let millis = esec_time_unit(&mut vm, 2);
    let forged_unit = vm.heap.alloc_string("MILLISECONDS");
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        assert_eq!(esec_lock_call(vm, lock, "isFair").unwrap(), Some(1));
        assert_eq!(esec_try_lock_timed(vm, lock, 0, millis).unwrap(), Some(1), "zero timeout still attempts once");
        esec_lock_call(vm, lock, "unlock").unwrap();
        let err = esec_try_lock_timed(vm, lock, 10, 0).unwrap_err();
        assert!(err.contains("NullPointerException"), "null TimeUnit: {err}");
        let err = esec_try_lock_timed(vm, lock, 10, forged_unit).unwrap_err();
        assert!(err.contains("ClassCastException"), "forged TimeUnit: {err}");
        assert_eq!(esec_lock_call(vm, lock, "isLocked").unwrap(), Some(0), "rejected tryLock must not acquire");
    });
}

#[test]
fn esec_lock_interruptibly_throws_before_acquiring_when_interrupted() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let lock = esec_lock(&mut vm, false);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        vm.interrupt_thread(main_thread);
        let err = esec_lock_call(vm, lock, "lockInterruptibly").unwrap_err();
        assert!(err.contains("InterruptedException"), "pre-interrupted lockInterruptibly: {err}");
        assert_eq!(esec_lock_call(vm, lock, "isLocked").unwrap(), Some(0), "must not acquire a free lock when interrupted");
        assert!(!vm.thread_interrupted(main_thread), "InterruptedException clears the flag");

        esec_lock_call(vm, lock, "lock").unwrap();
        vm.interrupt_thread(main_thread);
        let err = esec_lock_call(vm, lock, "lockInterruptibly").unwrap_err();
        assert!(err.contains("InterruptedException"), "reentrant lockInterruptibly: {err}");
        assert_eq!(esec_lock_call(vm, lock, "getHoldCount").unwrap(), Some(1), "hold count unchanged");
        esec_lock_call(vm, lock, "unlock").unwrap();
    });
}

#[test]
fn esec_lock_interruptibly_wakes_on_interrupt() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let other_thread = esec_thread(&mut vm, "esec-other");
    let lock = esec_lock(&mut vm, false);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
    });

    let outcome = Arc::new(AtomicI32::new(0));
    let outcome_flag = Arc::clone(&outcome);
    let waiter = esec_spawn(vm_ptr, other_thread, move |vm| {
        match esec_lock_call(vm, lock, "lockInterruptibly") {
            Ok(_) => outcome_flag.store(1, Ordering::SeqCst),
            Err(e) if e.contains("InterruptedException") => outcome_flag.store(2, Ordering::SeqCst),
            Err(e) => panic!("unexpected lockInterruptibly error: {e}"),
        }
    });

    assert!(esec_wait_queue(vm_ptr, main_thread, lock, 1), "waiter must queue");
    esec_with_gil(vm_ptr, main_thread, |vm| {
        vm.interrupt_thread(other_thread);
    });

    waiter.join().unwrap();
    assert_eq!(outcome.load(Ordering::SeqCst), 2, "interrupt must wake lockInterruptibly with InterruptedException");

    esec_with_gil(vm_ptr, main_thread, |vm| {
        assert_eq!(esec_lock_call(vm, lock, "getQueueLength").unwrap(), Some(0));
        assert!(!vm.thread_interrupted(other_thread), "flag cleared by InterruptedException");
        esec_lock_call(vm, lock, "unlock").unwrap();
    });
}

#[test]
fn esec_lock_preserves_interrupt_status() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let other_thread = esec_thread(&mut vm, "esec-other");
    let lock = esec_lock(&mut vm, false);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        vm.interrupt_thread(main_thread);
        esec_lock_call(vm, lock, "lock").unwrap();
        assert!(vm.thread_interrupted(main_thread), "lock() must preserve a preset interrupt flag");
        assert!(vm.take_interrupted(main_thread));
    });

    let acquired = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let acquired_flag = Arc::clone(&acquired);
    let release_flag = Arc::clone(&release);
    let waiter = esec_spawn(vm_ptr, other_thread, move |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        acquired_flag.store(true, Ordering::SeqCst);
        while !release_flag.load(Ordering::SeqCst) {
            dalvikvm::threading::sleep_releasing(Duration::from_millis(2));
        }

        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    assert!(esec_wait_queue(vm_ptr, main_thread, lock, 1), "waiter must queue");
    esec_with_gil(vm_ptr, main_thread, |vm| {
        vm.interrupt_thread(other_thread);
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    assert!(esec_wait_until(&acquired, Duration::from_secs(5)), "lock() must acquire despite interrupt");
    esec_with_gil(vm_ptr, main_thread, |vm| {
        assert!(vm.thread_interrupted(other_thread), "interrupt while waiting in lock() stays set after acquisition");
    });

    release.store(true, Ordering::SeqCst);
    waiter.join().unwrap();
}

#[test]
fn esec_fair_lock_serves_waiters_in_order() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let first_thread = esec_thread(&mut vm, "esec-first");
    let second_thread = esec_thread(&mut vm, "esec-second");
    let lock = esec_lock(&mut vm, true);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
    });

    let order = Arc::new(Mutex::new(Vec::new()));
    let first_order = Arc::clone(&order);
    let first = esec_spawn(vm_ptr, first_thread, move |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        first_order.lock().unwrap().push(1);
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    assert!(esec_wait_queue(vm_ptr, main_thread, lock, 1), "first waiter must queue");
    let second_order = Arc::clone(&order);
    let second = esec_spawn(vm_ptr, second_thread, move |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        second_order.lock().unwrap().push(2);
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    assert!(esec_wait_queue(vm_ptr, main_thread, lock, 2), "second waiter must queue");
    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    first.join().unwrap();
    second.join().unwrap();
    assert_eq!(*order.lock().unwrap(), vec![1, 2], "fair lock must serve waiters in arrival order");
}

#[test]
fn esec_barging_rules_match_jdk() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let other_thread = esec_thread(&mut vm, "esec-other");
    let fair_lock = esec_lock(&mut vm, true);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, fair_lock, "lock").unwrap();
    });

    let acquired = Arc::new(AtomicBool::new(false));
    let acquired_flag = Arc::clone(&acquired);
    let waiter = esec_spawn(vm_ptr, other_thread, move |vm| {
        esec_lock_call(vm, fair_lock, "lock").unwrap();
        acquired_flag.store(true, Ordering::SeqCst);
        esec_lock_call(vm, fair_lock, "unlock").unwrap();
    });

    assert!(esec_wait_queue(vm_ptr, main_thread, fair_lock, 1), "waiter must queue");
    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, fair_lock, "unlock").unwrap();
        assert_eq!(esec_lock_call(vm, fair_lock, "tryLock").unwrap(), Some(1), "tryLock barges even on a fair lock");
        assert!(!acquired.load(Ordering::SeqCst), "queued waiter must not run while main holds the GIL");
        esec_lock_call(vm, fair_lock, "unlock").unwrap();
    });

    assert!(esec_wait_until(&acquired, Duration::from_secs(5)), "waiter acquires after barging unlock");
    waiter.join().unwrap();
}

#[test]
fn esec_reinit_does_not_reset_locked_lock() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let other_thread = esec_thread(&mut vm, "esec-other");
    let lock = esec_lock(&mut vm, true);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        esec_call(vm, LOCK, "<init>", "(Z)V", &[lock, 0]).unwrap();
        assert_eq!(esec_lock_call(vm, lock, "isFair").unwrap(), Some(1), "re-init must not change fairness while locked");
        assert_eq!(esec_lock_call(vm, lock, "getHoldCount").unwrap(), Some(1), "re-init must not reset ownership");
    });

    let other = esec_spawn(vm_ptr, other_thread, move |vm| {
        assert_eq!(esec_lock_call(vm, lock, "tryLock").unwrap(), Some(0), "re-init must not break exclusion");
    });
    other.join().unwrap();

    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "unlock").unwrap();
        esec_call(vm, LOCK, "<init>", "(Z)V", &[lock, 0]).unwrap();
        assert_eq!(esec_lock_call(vm, lock, "isFair").unwrap(), Some(0), "re-init of an unlocked lock applies");
    });
}

#[test]
fn esec_forged_dispatch_rejected_and_interface_dispatch_works() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let lock = esec_lock(&mut vm, false);
    let string_id = vm.heap.alloc_string("not a lock");
    let list_id = esec_instance(&mut vm, "Ljava/util/ArrayList;", &[]);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        let err = esec_call(vm, LOCK, "unlock", "(I)V", &[lock, 1]).unwrap_err();
        assert!(err.contains("NoSuchMethodError"), "forged unlock signature: {err}");
        let err = invoke_native(vm, LOCK, "lock", "", Some("()V"), true, &[lock]).unwrap_err();
        assert!(err.contains("NoSuchMethodError"), "static dispatch of instance lock: {err}");
        let err = esec_call(vm, LOCK_IFACE, "lock", "()V", &[string_id]).unwrap_err();
        assert!(err.contains("IncompatibleClassChangeError"), "String receiver for Lock.lock: {err}");
        let err = esec_call(vm, LOCK, "lock", "()V", &[list_id]).unwrap_err();
        assert!(err.contains("IncompatibleClassChangeError"), "ArrayList receiver for ReentrantLock.lock: {err}");
        assert_eq!(esec_lock_call(vm, lock, "isLocked").unwrap(), Some(0));

        esec_call(vm, LOCK_IFACE, "lock", "()V", &[lock]).unwrap();
        assert_eq!(esec_lock_call(vm, lock, "getHoldCount").unwrap(), Some(1), "Lock interface dispatch reaches the same state");
        esec_call(vm, LOCK_IFACE, "unlock", "()V", &[lock]).unwrap();
        assert_eq!(esec_lock_call(vm, lock, "isLocked").unwrap(), Some(0));
    });
}

#[test]
fn esec_condition_await_releases_full_hold_count_and_signal_wakes() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let waiter_thread = esec_thread(&mut vm, "esec-waiter");
    let lock = esec_lock(&mut vm, false);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let condition = esec_with_gil(vm_ptr, main_thread, |vm| esec_lock_call(vm, lock, "newCondition").unwrap().unwrap() as u32);
    let waiting = Arc::new(AtomicBool::new(false));
    let hold_after = Arc::new(AtomicI32::new(0));
    let waiting_flag = Arc::clone(&waiting);
    let hold_flag = Arc::clone(&hold_after);
    let waiter = esec_spawn(vm_ptr, waiter_thread, move |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        esec_lock_call(vm, lock, "lock").unwrap();
        waiting_flag.store(true, Ordering::SeqCst);
        esec_call(vm, CONDITION, "await", "()V", &[condition]).unwrap();
        hold_flag.store(esec_lock_call(vm, lock, "getHoldCount").unwrap().unwrap() as i32, Ordering::SeqCst);
        esec_lock_call(vm, lock, "unlock").unwrap();
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    assert!(esec_wait_until(&waiting, Duration::from_secs(5)), "waiter must start");
    std::thread::sleep(Duration::from_millis(100));

    esec_with_gil(vm_ptr, main_thread, |vm| {
        assert_eq!(esec_lock_call(vm, lock, "tryLock").unwrap(), Some(1), "await must release the full hold count");
        let length = esec_call(vm, LOCK, "getWaitQueueLength", "(Ljava/util/concurrent/locks/Condition;)I", &[lock, condition]).unwrap();
        assert_eq!(length, Some(1));
        let has = esec_call(vm, LOCK, "hasWaiters", "(Ljava/util/concurrent/locks/Condition;)Z", &[lock, condition]).unwrap();
        assert_eq!(has, Some(1));
        let threads = esec_call(vm, LOCK, "getWaitingThreads", "(Ljava/util/concurrent/locks/Condition;)Ljava/util/Collection;", &[lock, condition]).unwrap().unwrap() as u32;
        match vm.heap.get(threads) {
            Some(DalvikObject::Instance { fields, .. }) => assert_eq!(fields.elem_ref(0).copied(), Some(waiter_thread)),
            _ => panic!("getWaitingThreads must return a list"),
        }

        esec_call(vm, CONDITION, "signal", "()V", &[condition]).unwrap();
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    waiter.join().unwrap();
    assert_eq!(hold_after.load(Ordering::SeqCst), 2, "await must restore the full hold count");
}

#[test]
fn esec_condition_ownership_and_preinterrupt_checks() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let lock = esec_lock(&mut vm, false);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        let condition = esec_lock_call(vm, lock, "newCondition").unwrap().unwrap() as u32;
        for method in ["await", "awaitUninterruptibly", "signal", "signalAll"] {
            let err = esec_call(vm, CONDITION, method, "()V", &[condition]).unwrap_err();
            assert!(err.contains("IllegalMonitorStateException"), "{method} without holding the lock: {err}");
        }

        esec_lock_call(vm, lock, "lock").unwrap();
        vm.interrupt_thread(main_thread);
        let err = esec_call(vm, CONDITION, "await", "()V", &[condition]).unwrap_err();
        assert!(err.contains("InterruptedException"), "pre-interrupted await: {err}");
        assert_eq!(esec_lock_call(vm, lock, "getHoldCount").unwrap(), Some(1), "pre-interrupted await keeps the lock");
        assert!(!vm.thread_interrupted(main_thread), "flag cleared");
        esec_call(vm, CONDITION, "signal", "()V", &[condition]).unwrap();
        esec_lock_call(vm, lock, "unlock").unwrap();
    });
}

#[test]
fn esec_condition_await_timeout_variants() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let lock = esec_lock(&mut vm, false);
    let millis = esec_time_unit(&mut vm, 2);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        let condition = esec_lock_call(vm, lock, "newCondition").unwrap().unwrap() as u32;
        esec_lock_call(vm, lock, "lock").unwrap();

        let started = Instant::now();
        let signalled = esec_call(vm, CONDITION, "await", "(JLjava/util/concurrent/TimeUnit;)Z", &[condition, 60, 0, millis]).unwrap();
        assert_eq!(signalled, Some(0), "timed await must report timeout");
        assert!(started.elapsed() >= Duration::from_millis(45), "timed await returned early");
        assert_eq!(esec_lock_call(vm, lock, "getHoldCount").unwrap(), Some(1), "lock reacquired after timeout");

        let remaining = esec_call(vm, CONDITION, "awaitNanos", "(J)J", &[condition, 30_000_000, 0]).unwrap().unwrap() as i64;
        assert!(remaining <= 0, "awaitNanos remaining after timeout: {remaining}");

        let past = esec_instance(vm, "Ljava/util/Date;", &[("time_low", 1), ("time_high", 0)]);
        let signalled = esec_call(vm, CONDITION, "awaitUntil", "(Ljava/util/Date;)Z", &[condition, past]).unwrap();
        assert_eq!(signalled, Some(0), "awaitUntil a past date times out");

        let err = esec_call(vm, CONDITION, "awaitUntil", "(Ljava/util/Date;)Z", &[condition, 0]).unwrap_err();
        assert!(err.contains("NullPointerException"), "awaitUntil null: {err}");
        let err = esec_call(vm, CONDITION, "await", "(JLjava/util/concurrent/TimeUnit;)Z", &[condition, 1, 0, 0]).unwrap_err();
        assert!(err.contains("NullPointerException"), "await null TimeUnit: {err}");
        assert_eq!(esec_lock_call(vm, lock, "getHoldCount").unwrap(), Some(1));
        esec_lock_call(vm, lock, "unlock").unwrap();
    });
}

#[test]
fn esec_condition_await_interrupt_throws_after_reacquiring() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let waiter_thread = esec_thread(&mut vm, "esec-waiter");
    let lock = esec_lock(&mut vm, false);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let condition = esec_with_gil(vm_ptr, main_thread, |vm| esec_lock_call(vm, lock, "newCondition").unwrap().unwrap() as u32);
    let waiting = Arc::new(AtomicBool::new(false));
    let outcome = Arc::new(AtomicI32::new(0));
    let waiting_flag = Arc::clone(&waiting);
    let outcome_flag = Arc::clone(&outcome);
    let waiter = esec_spawn(vm_ptr, waiter_thread, move |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        esec_lock_call(vm, lock, "lock").unwrap();
        waiting_flag.store(true, Ordering::SeqCst);
        match esec_call(vm, CONDITION, "await", "()V", &[condition]) {
            Ok(_) => outcome_flag.store(1, Ordering::SeqCst),
            Err(e) if e.contains("InterruptedException") => {
                let hold = esec_lock_call(vm, lock, "getHoldCount").unwrap().unwrap() as i32;
                outcome_flag.store(10 + hold, Ordering::SeqCst);
            }
            Err(e) => panic!("unexpected await error: {e}"),
        }

        esec_lock_call(vm, lock, "unlock").unwrap();
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    assert!(esec_wait_until(&waiting, Duration::from_secs(5)), "waiter must start");
    std::thread::sleep(Duration::from_millis(100));
    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        vm.interrupt_thread(waiter_thread);
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    waiter.join().unwrap();
    assert_eq!(outcome.load(Ordering::SeqCst), 12, "interrupt throws after reacquiring with hold count 2");
    esec_with_gil(vm_ptr, main_thread, |vm| {
        assert!(!vm.thread_interrupted(waiter_thread), "flag cleared by InterruptedException");
    });
}

#[test]
fn esec_condition_await_uninterruptibly_ignores_interrupt() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let waiter_thread = esec_thread(&mut vm, "esec-waiter");
    let lock = esec_lock(&mut vm, false);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let condition = esec_with_gil(vm_ptr, main_thread, |vm| esec_lock_call(vm, lock, "newCondition").unwrap().unwrap() as u32);
    let waiting = Arc::new(AtomicBool::new(false));
    let returned = Arc::new(AtomicBool::new(false));
    let flag_after = Arc::new(AtomicBool::new(false));
    let waiting_flag = Arc::clone(&waiting);
    let returned_flag = Arc::clone(&returned);
    let flag_flag = Arc::clone(&flag_after);
    let waiter = esec_spawn(vm_ptr, waiter_thread, move |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        waiting_flag.store(true, Ordering::SeqCst);
        esec_call(vm, CONDITION, "awaitUninterruptibly", "()V", &[condition]).unwrap();
        flag_flag.store(vm.thread_interrupted(waiter_thread), Ordering::SeqCst);
        returned_flag.store(true, Ordering::SeqCst);
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    assert!(esec_wait_until(&waiting, Duration::from_secs(5)), "waiter must start");
    std::thread::sleep(Duration::from_millis(100));
    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        vm.interrupt_thread(waiter_thread);
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    std::thread::sleep(Duration::from_millis(120));
    assert!(!returned.load(Ordering::SeqCst), "awaitUninterruptibly must keep waiting after interrupt");

    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        esec_call(vm, CONDITION, "signal", "()V", &[condition]).unwrap();
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    waiter.join().unwrap();
    assert!(returned.load(Ordering::SeqCst));
    assert!(flag_after.load(Ordering::SeqCst), "interrupt flag stays set after awaitUninterruptibly");
}

#[test]
fn esec_condition_signal_wakes_one_and_signal_all_wakes_rest() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let first_thread = esec_thread(&mut vm, "esec-first");
    let second_thread = esec_thread(&mut vm, "esec-second");
    let lock = esec_lock(&mut vm, false);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let condition = esec_with_gil(vm_ptr, main_thread, |vm| esec_lock_call(vm, lock, "newCondition").unwrap().unwrap() as u32);
    let returned = Arc::new(AtomicI32::new(0));
    let mut handles = Vec::new();
    for thread in [first_thread, second_thread] {
        let returned_flag = Arc::clone(&returned);
        handles.push(esec_spawn(vm_ptr, thread, move |vm| {
            esec_lock_call(vm, lock, "lock").unwrap();
            esec_call(vm, CONDITION, "await", "()V", &[condition]).unwrap();
            returned_flag.fetch_add(1, Ordering::SeqCst);
            esec_lock_call(vm, lock, "unlock").unwrap();
        }));

        std::thread::sleep(Duration::from_millis(80));
    }

    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        let length = esec_call(vm, LOCK, "getWaitQueueLength", "(Ljava/util/concurrent/locks/Condition;)I", &[lock, condition]).unwrap();
        assert_eq!(length, Some(2));
        esec_call(vm, CONDITION, "signal", "()V", &[condition]).unwrap();
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while returned.load(Ordering::SeqCst) < 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }

    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(returned.load(Ordering::SeqCst), 1, "signal wakes exactly one waiter");

    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_lock_call(vm, lock, "lock").unwrap();
        esec_call(vm, CONDITION, "signalAll", "()V", &[condition]).unwrap();
        esec_lock_call(vm, lock, "unlock").unwrap();
    });

    for handle in handles {
        handle.join().unwrap();
    }

    assert_eq!(returned.load(Ordering::SeqCst), 2, "signalAll wakes the remaining waiter");
}

#[test]
fn esec_wait_queue_introspection_rejects_foreign_condition() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let lock_a = esec_lock(&mut vm, false);
    let lock_b = esec_lock(&mut vm, false);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        let condition = esec_lock_call(vm, lock_a, "newCondition").unwrap().unwrap() as u32;
        let err = esec_call(vm, LOCK, "getWaitQueueLength", "(Ljava/util/concurrent/locks/Condition;)I", &[lock_b, condition]).unwrap_err();
        assert!(err.contains("IllegalArgumentException"), "foreign condition: {err}");
        let err = esec_call(vm, LOCK, "hasWaiters", "(Ljava/util/concurrent/locks/Condition;)Z", &[lock_a, 0]).unwrap_err();
        assert!(err.contains("NullPointerException"), "null condition: {err}");
        let length = esec_call(vm, LOCK, "getWaitQueueLength", "(Ljava/util/concurrent/locks/Condition;)I", &[lock_a, condition]).unwrap();
        assert_eq!(length, Some(0));
    });
}

#[test]
fn esec_to_string_reports_lock_state() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let lock = esec_lock(&mut vm, false);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    esec_with_gil(vm_ptr, main_thread, |vm| {
        let text_id = esec_lock_call(vm, lock, "toString").unwrap().unwrap() as u32;
        let text = vm.heap.get_string(text_id).unwrap().to_string();
        assert!(text.starts_with("java.util.concurrent.locks.ReentrantLock@"), "toString: {text}");
        assert!(text.ends_with("[Unlocked]"), "toString: {text}");

        esec_lock_call(vm, lock, "lock").unwrap();
        let text_id = esec_lock_call(vm, lock, "toString").unwrap().unwrap() as u32;
        let text = vm.heap.get_string(text_id).unwrap().to_string();
        assert!(text.ends_with("[Locked by thread esec-main]"), "toString: {text}");
        esec_lock_call(vm, lock, "unlock").unwrap();
    });
}

#[test]
fn esec_read_write_lock_views_are_stable_and_exclude() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = esec_thread(&mut vm, "esec-main");
    let other_thread = esec_thread(&mut vm, "esec-other");
    let rw_lock = esec_instance(&mut vm, "Ljava/util/concurrent/locks/ReentrantReadWriteLock;", &[]);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let read_view = esec_with_gil(vm_ptr, main_thread, |vm| {
        let first = esec_call(vm, "java/util/concurrent/locks/ReentrantReadWriteLock", "readLock", "()Ljava/util/concurrent/locks/Lock;", &[rw_lock]).unwrap().unwrap() as u32;
        let second = esec_call(vm, "java/util/concurrent/locks/ReentrantReadWriteLock", "readLock", "()Ljava/util/concurrent/locks/Lock;", &[rw_lock]).unwrap().unwrap() as u32;
        assert_eq!(first, second, "readLock must return the same view object");
        let write = esec_call(vm, "java/util/concurrent/locks/ReentrantReadWriteLock", "writeLock", "()Ljava/util/concurrent/locks/Lock;", &[rw_lock]).unwrap().unwrap() as u32;
        assert_ne!(first, write, "read and write views differ");
        esec_call(vm, LOCK_IFACE, "lock", "()V", &[first]).unwrap();
        first
    });

    let other = esec_spawn(vm_ptr, other_thread, move |vm| {
        assert_eq!(esec_call(vm, LOCK_IFACE, "tryLock", "()Z", &[read_view]).unwrap(), Some(0), "held view must exclude");
    });
    other.join().unwrap();

    esec_with_gil(vm_ptr, main_thread, |vm| {
        esec_call(vm, LOCK_IFACE, "unlock", "()V", &[read_view]).unwrap();
    });
}
