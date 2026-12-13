//! Regression tests for the threading safety batch: wait/notify,
//! interrupt wakeups, synchronized methods, and GIL fairness.
//!
//! The GIL is process-global, so every test in this file serializes
//! on one mutex; otherwise parallel tests would contend for the same
//! GIL and disturb each other's thread ordering.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[test]
fn thrsec2_blocker_interrupt_wakes_promptly() {
    let _serial = serial();
    let blocker = dalvikvm::threading::Blocker::new();
    let waker = Arc::clone(&blocker);
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        waker.wake_interrupted();
    });

    let started = Instant::now();
    let outcome = blocker.block(Some(Duration::from_secs(30)));
    handle.join().unwrap();

    assert_eq!(outcome, dalvikvm::threading::BlockOutcome::Interrupted);
    assert!(started.elapsed() < Duration::from_secs(5), "interrupt must wake the blocker, not wait out the timeout");
}

#[test]
fn thrsec2_blocker_notify_and_timeout_outcomes() {
    let _serial = serial();
    let blocker = dalvikvm::threading::Blocker::new();
    let waker = Arc::clone(&blocker);
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        waker.wake_notified();
    });

    assert_eq!(blocker.block(None), dalvikvm::threading::BlockOutcome::Notified);
    handle.join().unwrap();

    let timed = dalvikvm::threading::Blocker::new();
    let started = Instant::now();
    assert_eq!(timed.block(Some(Duration::from_millis(60))), dalvikvm::threading::BlockOutcome::Timeout);
    assert!(started.elapsed() >= Duration::from_millis(50), "timeout must not return early");
}

#[test]
fn thrsec2_gil_acquisition_is_fifo() {
    let _serial = serial();
    dalvikvm::threading::acquire();
    let order = Arc::new(Mutex::new(Vec::new()));
    let mut handles = Vec::new();

    for index in 0..3 {
        let order = Arc::clone(&order);
        handles.push(std::thread::spawn(move || {
            dalvikvm::threading::acquire();
            order.lock().unwrap().push(index);
            dalvikvm::threading::release();
        }));

        std::thread::sleep(Duration::from_millis(60));
    }

    dalvikvm::threading::release();
    for handle in handles {
        handle.join().unwrap();
    }

    assert_eq!(*order.lock().unwrap(), vec![0, 1, 2], "GIL waiters must be served in arrival order");
}

use dalvikvm::native::invoke_native;
use dalvikvm::vm::{DalvikObject, Vm};
use std::sync::atomic::{AtomicBool, Ordering};

fn thrsec2_instance(vm: &mut Vm, class_name: &str, fields: &[(&str, u32)]) -> u32 {
    let mut map = dalvikvm::fast_hash::FastHashMap::default();
    for (name, value) in fields {
        map.insert(name.to_string(), *value);
    }

    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name(class_name),
        fields: map.into(),
    })
}

fn thrsec2_thread(vm: &mut Vm) -> u32 {
    thrsec2_instance(vm, "Ljava/lang/Thread;", &[("started", 1), ("alive", 1), ("interrupted", 0), ("daemon", 0), ("target", 0)])
}

fn thrsec2_spawn(vm_ptr: usize, thread_id: u32, body: impl FnOnce(&mut Vm) + Send + 'static) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        dalvikvm::threading::run_guest_thread(move || {
            dalvikvm::threading::set_current_thread(thread_id);
            // SAFETY: the boxed Vm outlives every spawned guest thread in
            // these tests, and run_guest_thread holds the GIL for the
            // whole body so only one thread touches the Vm at a time.
            let vm = unsafe { &mut *(vm_ptr as *mut Vm) };
            body(vm);
        });
    })
}

fn thrsec2_with_gil<R>(vm_ptr: usize, thread_id: u32, body: impl FnOnce(&mut Vm) -> R) -> R {
    let mut result = None;
    dalvikvm::threading::run_guest_thread(|| {
        dalvikvm::threading::set_current_thread(thread_id);
        // SAFETY: same boxed-Vm and GIL argument as thrsec2_spawn.
        let vm = unsafe { &mut *(vm_ptr as *mut Vm) };
        result = Some(body(vm));
    });

    result.unwrap()
}

fn thrsec2_wait_until(flag: &AtomicBool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if flag.load(Ordering::SeqCst) {
            return true;
        }

        std::thread::sleep(Duration::from_millis(5));
    }

    flag.load(Ordering::SeqCst)
}

#[test]
fn thrsec2_wait_releases_only_that_monitor_and_notify_wakes() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let lock_a = thrsec2_instance(&mut vm, "Ljava/lang/Object;", &[]);
    let lock_b = thrsec2_instance(&mut vm, "Ljava/lang/Object;", &[]);
    let lock_c = thrsec2_instance(&mut vm, "Ljava/lang/Object;", &[]);
    let main_thread = thrsec2_thread(&mut vm);
    let waiter_thread = thrsec2_thread(&mut vm);
    let contender_thread = thrsec2_thread(&mut vm);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let waiter_ready = Arc::new(AtomicBool::new(false));
    let waiter_done = Arc::new(AtomicBool::new(false));
    let waiter_held_both = Arc::new(AtomicBool::new(false));
    let contender_got_b = Arc::new(AtomicBool::new(false));

    let ready = Arc::clone(&waiter_ready);
    let done = Arc::clone(&waiter_done);
    let held_both = Arc::clone(&waiter_held_both);
    let waiter = thrsec2_spawn(vm_ptr, waiter_thread, move |vm| {
        vm.monitor_enter(lock_a);
        vm.monitor_enter(lock_a);
        vm.monitor_enter(lock_b);
        ready.store(true, Ordering::SeqCst);
        let res = invoke_native(vm, "java/lang/Object", "wait", "V", None, false, &[lock_a]);
        assert!(res.is_ok(), "wait must return after notify: {res:?}");
        held_both.store(vm.monitor_hold_count(lock_a) == 2 && vm.holds_monitor(lock_b), Ordering::SeqCst);
        done.store(true, Ordering::SeqCst);
        vm.monitor_exit(lock_b);
        vm.monitor_exit(lock_a);
        vm.monitor_exit(lock_a);
    });

    assert!(thrsec2_wait_until(&waiter_ready, Duration::from_secs(5)), "waiter must start");
    std::thread::sleep(Duration::from_millis(150));

    let got_b = Arc::clone(&contender_got_b);
    let contender = thrsec2_spawn(vm_ptr, contender_thread, move |vm| {
        vm.monitor_enter(lock_b);
        got_b.store(true, Ordering::SeqCst);
        vm.monitor_exit(lock_b);
    });

    std::thread::sleep(Duration::from_millis(150));
    assert!(!contender_got_b.load(Ordering::SeqCst), "wait must not release the other monitor");
    assert!(!waiter_done.load(Ordering::SeqCst), "wait with no timeout must park until notify");

    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        let bad_notify = invoke_native(vm, "java/lang/Object", "notify", "V", None, false, &[lock_c]);
        assert!(bad_notify.unwrap_err().contains("IllegalMonitorStateException"), "notify without the monitor must throw");

        let bad_wait = invoke_native(vm, "java/lang/Object", "wait", "V", None, false, &[lock_c]);
        assert!(bad_wait.unwrap_err().contains("IllegalMonitorStateException"), "wait without the monitor must throw");

        vm.monitor_enter(lock_a);
        let holds_a = invoke_native(vm, "java/lang/Thread", "holdsLock", "ZL", None, true, &[lock_a]).unwrap();
        assert_eq!(holds_a, Some(1), "holdsLock must report the held monitor");
        let holds_b = invoke_native(vm, "java/lang/Thread", "holdsLock", "ZL", None, true, &[lock_b]).unwrap();
        assert_eq!(holds_b, Some(0), "holdsLock must not claim another thread's monitor");
        invoke_native(vm, "java/lang/Object", "notify", "V", None, false, &[lock_a]).unwrap();
        vm.monitor_exit(lock_a);
    });

    assert!(thrsec2_wait_until(&waiter_done, Duration::from_secs(5)), "notify must wake the waiter");
    waiter.join().unwrap();
    assert!(waiter_held_both.load(Ordering::SeqCst), "wait must restore the full hold count and keep other monitors");
    assert!(thrsec2_wait_until(&contender_got_b, Duration::from_secs(5)), "contender must get the second monitor after the waiter exits it");
    contender.join().unwrap();
}

#[test]
fn thrsec2_notify_wakes_one_notify_all_wakes_rest() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let lock = thrsec2_instance(&mut vm, "Ljava/lang/Object;", &[]);
    let main_thread = thrsec2_thread(&mut vm);
    let first_thread = thrsec2_thread(&mut vm);
    let second_thread = thrsec2_thread(&mut vm);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let first_done = Arc::new(AtomicBool::new(false));
    let second_done = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();

    for (thread_id, done) in [(first_thread, Arc::clone(&first_done)), (second_thread, Arc::clone(&second_done))] {
        handles.push(thrsec2_spawn(vm_ptr, thread_id, move |vm| {
            vm.monitor_enter(lock);
            let res = invoke_native(vm, "java/lang/Object", "wait", "V", None, false, &[lock]);
            assert!(res.is_ok(), "wait must return after notify: {res:?}");
            done.store(true, Ordering::SeqCst);
            vm.monitor_exit(lock);
        }));
        std::thread::sleep(Duration::from_millis(100));
    }

    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        vm.monitor_enter(lock);
        invoke_native(vm, "java/lang/Object", "notify", "V", None, false, &[lock]).unwrap();
        vm.monitor_exit(lock);
    });

    std::thread::sleep(Duration::from_millis(250));
    let woken = first_done.load(Ordering::SeqCst) as u32 + second_done.load(Ordering::SeqCst) as u32;
    assert_eq!(woken, 1, "notify must wake exactly one waiter");

    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        vm.monitor_enter(lock);
        invoke_native(vm, "java/lang/Object", "notifyAll", "V", None, false, &[lock]).unwrap();
        vm.monitor_exit(lock);
    });

    assert!(thrsec2_wait_until(&first_done, Duration::from_secs(5)));
    assert!(thrsec2_wait_until(&second_done, Duration::from_secs(5)));
    for handle in handles {
        handle.join().unwrap();
    }
}

#[test]
fn thrsec2_interrupt_wakes_wait_and_restores_monitor() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let lock = thrsec2_instance(&mut vm, "Ljava/lang/Object;", &[]);
    let main_thread = thrsec2_thread(&mut vm);
    let waiter_thread = thrsec2_thread(&mut vm);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let waiter_ready = Arc::new(AtomicBool::new(false));
    let waiter_interrupted = Arc::new(AtomicBool::new(false));
    let ready = Arc::clone(&waiter_ready);
    let interrupted = Arc::clone(&waiter_interrupted);
    let waiter = thrsec2_spawn(vm_ptr, waiter_thread, move |vm| {
        vm.monitor_enter(lock);
        ready.store(true, Ordering::SeqCst);
        let started = Instant::now();
        let res = invoke_native(vm, "java/lang/Object", "wait", "VJ", None, false, &[lock, 30000, 0]);
        assert!(started.elapsed() < Duration::from_secs(5), "interrupt must wake wait promptly");
        assert!(res.unwrap_err().contains("InterruptedException"));
        assert!(vm.holds_monitor(lock), "monitor must be reacquired before InterruptedException");
        assert!(!vm.thread_interrupted(waiter_thread), "interrupt flag must be cleared by wait");
        interrupted.store(true, Ordering::SeqCst);
        vm.monitor_exit(lock);
    });

    assert!(thrsec2_wait_until(&waiter_ready, Duration::from_secs(5)));
    std::thread::sleep(Duration::from_millis(150));
    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        invoke_native(vm, "java/lang/Thread", "interrupt", "V", None, false, &[waiter_thread]).unwrap();
    });

    assert!(thrsec2_wait_until(&waiter_interrupted, Duration::from_secs(5)), "interrupt must wake the waiter");
    waiter.join().unwrap();

    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        vm.monitor_enter(lock);
        let started = Instant::now();
        invoke_native(vm, "java/lang/Object", "wait", "VJ", None, false, &[lock, 80, 0]).unwrap();
        assert!(started.elapsed() >= Duration::from_millis(60), "timed wait must not return early");
        assert!(vm.holds_monitor(lock), "timed wait must reacquire the monitor");
        vm.monitor_exit(lock);
    });
}

#[test]
fn thrsec2_interrupt_wakes_sleep_and_join() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let main_thread = thrsec2_thread(&mut vm);
    let sleeper_thread = thrsec2_thread(&mut vm);
    let joiner_thread = thrsec2_thread(&mut vm);
    let target_thread = thrsec2_thread(&mut vm);
    let dead_thread = thrsec2_instance(&mut vm, "Ljava/lang/Thread;", &[("started", 1), ("alive", 0), ("interrupted", 0)]);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    let sleeper_done = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&sleeper_done);
    let sleeper = thrsec2_spawn(vm_ptr, sleeper_thread, move |vm| {
        let started = Instant::now();
        let res = invoke_native(vm, "java/lang/Thread", "sleep", "VJ", None, true, &[30000, 0]);
        assert!(started.elapsed() < Duration::from_secs(5), "interrupt must wake sleep promptly");
        assert!(res.unwrap_err().contains("InterruptedException"));
        assert!(!vm.thread_interrupted(sleeper_thread), "interrupt flag must be cleared by sleep");
        done.store(true, Ordering::SeqCst);
    });

    std::thread::sleep(Duration::from_millis(150));
    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        invoke_native(vm, "java/lang/Thread", "interrupt", "V", None, false, &[sleeper_thread]).unwrap();
    });
    assert!(thrsec2_wait_until(&sleeper_done, Duration::from_secs(5)), "interrupt must wake the sleeper");
    sleeper.join().unwrap();

    let joiner_done = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&joiner_done);
    let joiner = thrsec2_spawn(vm_ptr, joiner_thread, move |vm| {
        let started = Instant::now();
        let res = invoke_native(vm, "java/lang/Thread", "join", "V", None, false, &[target_thread]);
        assert!(started.elapsed() < Duration::from_secs(5), "interrupt must wake join promptly");
        assert!(res.unwrap_err().contains("InterruptedException"));
        done.store(true, Ordering::SeqCst);
    });

    std::thread::sleep(Duration::from_millis(150));
    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        invoke_native(vm, "java/lang/Thread", "interrupt", "V", None, false, &[joiner_thread]).unwrap();
    });
    assert!(thrsec2_wait_until(&joiner_done, Duration::from_secs(5)), "interrupt must wake the joiner");
    joiner.join().unwrap();

    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        vm.interrupt_thread(main_thread);
        let res = invoke_native(vm, "java/lang/Thread", "join", "V", None, false, &[dead_thread]);
        assert!(res.is_ok(), "join on a dead thread must return even when interrupted");
        assert!(vm.thread_interrupted(main_thread), "join on a dead thread must not clear the interrupt flag");

        let res = invoke_native(vm, "java/lang/Thread", "sleep", "VJ", None, true, &[10, 0]);
        assert!(res.unwrap_err().contains("InterruptedException"), "sleep with the flag set must throw immediately");
        assert!(!vm.thread_interrupted(main_thread), "sleep must clear the interrupt flag");
    });
}

#[test]
fn thrsec2_synchronized_instance_method_blocks_on_receiver_monitor() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let dex_bytes = std::fs::read("tests/fixtures/ConcurrencyBehavior.dex").unwrap();
    vm.add_dex(std::sync::Arc::new(dalvikvm::dex::DexFile::parse(&dex_bytes).unwrap()));
    let counter = thrsec2_instance(&mut vm, "LConcurrencyBehavior$Counter;", &[("v", 0)]);
    let main_thread = thrsec2_thread(&mut vm);
    let worker_thread = thrsec2_thread(&mut vm);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        vm.monitor_enter(counter);
    });

    let done = Arc::new(AtomicBool::new(false));
    let done_flag = Arc::clone(&done);
    let worker = thrsec2_spawn(vm_ptr, worker_thread, move |vm| {
        dalvikvm::interp::invoke_instance_method(vm, counter, "inc", &[]).unwrap();
        done_flag.store(true, Ordering::SeqCst);
    });

    std::thread::sleep(Duration::from_millis(250));
    assert!(!done.load(Ordering::SeqCst), "synchronized inc must block while the receiver monitor is held");

    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        vm.monitor_exit(counter);
    });

    assert!(thrsec2_wait_until(&done, Duration::from_secs(5)), "synchronized inc must run once the monitor is released");
    worker.join().unwrap();

    let value = thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        dalvikvm::interp::invoke_instance_method(vm, counter, "get", &[]).unwrap()
    });
    assert_eq!(value, 1, "the blocked synchronized inc must still execute exactly once");
}

#[test]
fn thrsec2_synchronized_static_method_blocks_on_class_monitor() {
    let _serial = serial();
    let mut vm = Box::new(Vm::new());
    let dex_bytes = std::fs::read("tests/fixtures/KnownThreadDouble.dex").unwrap();
    vm.add_dex(std::sync::Arc::new(dalvikvm::dex::DexFile::parse(&dex_bytes).unwrap()));
    let class_object = vm.get_or_create_class_object("LKnownThreadDouble;");
    let main_thread = thrsec2_thread(&mut vm);
    let worker_thread = thrsec2_thread(&mut vm);
    let vm_ptr = &mut *vm as *mut Vm as usize;

    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        vm.monitor_enter(class_object);
    });

    let done = Arc::new(AtomicBool::new(false));
    let done_flag = Arc::clone(&done);
    let worker = thrsec2_spawn(vm_ptr, worker_thread, move |vm| {
        let (dex, method, proto) = vm.find_method("LKnownThreadDouble;", "bump", None).unwrap();
        let code = method.code.clone().unwrap();
        dalvikvm::interp::execute_method(vm, &dex, "LKnownThreadDouble;", "bump", &proto, &code, &[]).unwrap();
        done_flag.store(true, Ordering::SeqCst);
    });

    std::thread::sleep(Duration::from_millis(250));
    assert!(!done.load(Ordering::SeqCst), "static synchronized bump must block while the class monitor is held");

    thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        vm.monitor_exit(class_object);
    });

    assert!(thrsec2_wait_until(&done, Duration::from_secs(5)), "static synchronized bump must run once the class monitor is released");
    worker.join().unwrap();

    let counter = thrsec2_with_gil(vm_ptr, main_thread, |vm| {
        vm.get_static_field("LKnownThreadDouble;", "counter")
    });
    assert_eq!(counter, 1000, "the blocked static synchronized bump must still execute");
}
