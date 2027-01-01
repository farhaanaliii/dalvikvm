use crate::interp::{invoke_instance_method, invoke_instance_method_sig};
use crate::native::bodies::{check_receiver, ATOMIC_REFERENCE_RECEIVERS};
use crate::vm::{ArrayData, CollKind, ConditionOutcome, DalvikObject};

use super::super::call::NativeCall;
use super::super::common::{field_u32, set_field};

fn lock_receiver(ctx: &NativeCall) -> Result<u32, String> {
    let this_id = ctx.this();
    if this_id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    Ok(this_id)
}

fn receiver_class(ctx: &NativeCall, this_id: u32) -> String {
    match ctx.vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => super::super::common::clean_class_name(class_name).replace('/', "."),
        _ => ctx.class.replace('/', "."),
    }
}

// TimeUnit.toNanos with the JDK saturation rule, capped at ten years
// so deadline arithmetic on Instant cannot overflow. A null unit is
// a NullPointerException before any interrupt or ownership check,
// matching the JDK call order. A forged non-TimeUnit argument is a
// ClassCastException instead of a read of whatever ordinal field the
// object happens to carry.
fn time_unit_duration(ctx: &NativeCall, timeout: i64, unit_id: u32) -> Result<std::time::Duration, String> {
    if unit_id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let ordinal = match ctx.vm.heap.get(unit_id) {
        Some(DalvikObject::Instance { class_name, fields }) if super::super::common::clean_class_name(class_name) == "java/util/concurrent/TimeUnit" => fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(2),
        _ => return Err("java.lang.ClassCastException: argument is not a java.util.concurrent.TimeUnit".to_string()),
    };

    if timeout <= 0 {
        return Ok(std::time::Duration::ZERO);
    }

    let nanos_per_unit: u64 = match ordinal {
        0 => 1,
        1 => 1_000,
        2 => 1_000_000,
        3 => 1_000_000_000,
        4 => 60_000_000_000,
        5 => 3_600_000_000_000,
        _ => 86_400_000_000_000,
    };

    let nanos = (timeout as u64).saturating_mul(nanos_per_unit).min(315_576_000_000_000_000);
    Ok(std::time::Duration::from_nanos(nanos))
}

fn thread_list(ctx: &mut NativeCall, thread_ids: &[u32]) -> u64 {
    let mut fields = crate::vm::InstanceFields::default();
    for (index, thread_id) in thread_ids.iter().enumerate() {
        fields.set_elem(index, *thread_id);
    }

    fields.set_coll_len(thread_ids.len());
    let id = ctx.vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields,
    });

    id as u64
}

fn executor_mark_shutdown(ctx: &mut NativeCall) {
    let this_id = ctx.this();
    set_field(ctx.vm, this_id, crate::vm::FIELD_SHUTDOWN, 1);
}

// Executor pool helpers. A native pool receiver owns an
// ExecutorPool in the Vm; submit and invokeAll route through the
// receiver's execute method so a guest subclass that overrides
// execute keeps its own semantics, exactly as
// AbstractExecutorService does in the JDK. Only the native pool
// classes below get a pool created for them; an abstract executor
// subclass without an execute implementation stays unimplemented
// instead of silently gaining a pool it never declared.
const MAX_CACHED_WORKERS: usize = 128;

fn receiver_clean_class(ctx: &NativeCall) -> String {
    match ctx.vm.heap.get(ctx.this()) {
        Some(DalvikObject::Instance { class_name, .. }) => super::super::common::clean_class_name(class_name).to_string(),
        _ => ctx.class.to_string(),
    }
}

fn is_native_pool_class(clean: &str) -> bool {
    matches!(clean, "java/util/concurrent/ThreadPoolExecutor" | "java/util/concurrent/ScheduledThreadPoolExecutor" | "java/util/concurrent/ForkJoinPool" | "java/util/concurrent/ExecutorService" | "java/util/concurrent/ScheduledExecutorService")
}

fn pool_for(ctx: &NativeCall) -> Option<std::sync::Arc<crate::vm::ExecutorPool>> {
    ctx.vm.executor_pools.get(&ctx.this()).cloned()
}

fn make_queue_object(vm: &mut crate::vm::Vm, class_name: &str) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    let capacity = if class_name.contains("SynchronousQueue") { 0 } else { i32::MAX as u32 };
    fields.insert(crate::vm::FIELD_CAPACITY.to_string(), capacity);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name(class_name),
        fields: fields.into(),
    })
}

// The guest queue object mirrors the pool queue: queued runnables
// are visible through getQueue, size, peek, and poll, and direct
// queue mutations reach the pool. A zero-capacity handoff queue
// mirrors nothing, matching SynchronousQueue size semantics.
fn queue_mirror_add(vm: &mut crate::vm::Vm, pool: &std::sync::Arc<crate::vm::ExecutorPool>, runnable: u32) {
    let (queue_id, capacity) = {
        let inner = pool.inner.lock().unwrap();
        (inner.queue_id, inner.queue_capacity)
    };
    if queue_id != 0 && capacity > 0
        && let Some(coll) = vm.heap.ensure_coll(queue_id, CollKind::List)
    {
        coll.bump_version_append();
        coll.elems.push(runnable);
    }
}

fn queue_mirror_remove(vm: &mut crate::vm::Vm, pool: &std::sync::Arc<crate::vm::ExecutorPool>, runnable: u32) {
    let queue_id = pool.inner.lock().unwrap().queue_id;
    if queue_id != 0
        && let Some(coll) = vm.heap.coll_mut(queue_id)
        && let Some(pos) = coll.elems.iter().position(|&id| id == runnable)
    {
        coll.bump_version();
        coll.elems.remove(pos);
    }
}

fn pool_for_queue(vm: &crate::vm::Vm, queue_id: u32) -> Option<(u32, std::sync::Arc<crate::vm::ExecutorPool>)> {
    vm.executor_pools.iter().find(|(_, pool)| pool.inner.lock().unwrap().queue_id == queue_id).map(|(&id, pool)| (id, std::sync::Arc::clone(pool)))
}

// A task offered directly to a pool's queue object is queued work:
// workers take it in order. It bypasses the shutdown rejection a
// pool submission gets, matching a direct queue offer in the JDK.
fn pool_enqueue_direct(vm: &mut crate::vm::Vm, executor_id: u32, pool: &std::sync::Arc<crate::vm::ExecutorPool>, runnable: u32) {
    let spawn = {
        let mut inner = pool.inner.lock().unwrap();
        let seq = inner.next_seq;
        inner.next_seq += 1;
        inner.queue.push_back(crate::vm::ExecutorTask { runnable, deadline: std::time::Instant::now(), seq });
        let spawn = inner.workers < inner.core || inner.workers == 0;
        if spawn {
            inner.workers += 1;
        }
        spawn
    };
    if spawn {
        let _ = spawn_worker(vm, executor_id, pool, None);
    } else {
        pool.ready.notify_one();
    }
}

fn pool_dequeue_direct(pool: &std::sync::Arc<crate::vm::ExecutorPool>, runnable: u32) {
    let mut inner = pool.inner.lock().unwrap();
    if let Some(pos) = inner.queue.iter().position(|task| task.runnable == runnable) {
        inner.queue.remove(pos);
    }
}

#[allow(clippy::too_many_arguments)]
fn create_pool(ctx: &mut NativeCall, executor_id: u32, core: usize, max: usize, queue_capacity: usize, keep_alive: std::time::Duration, daemon: bool, common: bool, handler: u32, factory: u32, queue_id: u32) -> std::sync::Arc<crate::vm::ExecutorPool> {
    if let Some(pool) = ctx.vm.executor_pools.get(&executor_id) {
        return std::sync::Arc::clone(pool);
    }

    let queue_id = if queue_id != 0 { queue_id } else { make_queue_object(ctx.vm, "Ljava/util/concurrent/LinkedBlockingQueue;") };
    let pool = crate::vm::ExecutorPool::new(core, max, queue_capacity, keep_alive, daemon, common, handler, factory, queue_id);
    ctx.vm.executor_pools.insert(executor_id, std::sync::Arc::clone(&pool));

    // Tasks already in the guest queue at construction are queued
    // work, not decoration: they run in order once a worker starts,
    // ahead of later submissions. No worker prestarts, as in the JDK.
    let prefilled: Vec<u32> = ctx.vm.heap.coll(queue_id).map(|coll| coll.elems.clone()).unwrap_or_default();
    if !prefilled.is_empty() {
        let mut inner = pool.inner.lock().unwrap();
        for runnable in prefilled {
            let seq = inner.next_seq;
            inner.next_seq += 1;
            inner.queue.push_back(crate::vm::ExecutorTask { runnable, deadline: std::time::Instant::now(), seq });
        }
    }

    pool
}

// ThreadPoolExecutor and ScheduledThreadPoolExecutor constructors
// share the trailing shape: an optional ThreadFactory slot followed
// by an optional RejectedExecutionHandler slot, or the handler alone
// in the factory slot when the signature has no factory. Null in any
// present slot is a NullPointerException, as in the JDK.
fn ctor_factory_handler(ctx: &NativeCall, slot: usize) -> Result<(u32, u32), String> {
    let has_factory = ctx.sig.is_some_and(|sig| sig.contains("ThreadFactory"));
    if ctx.args.len() > slot && ctx.arg(slot) == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let factory = if has_factory && ctx.args.len() > slot { ctx.arg(slot) } else { 0 };
    let handler_index = if has_factory { slot + 1 } else { slot };
    let handler = if ctx.args.len() > handler_index { ctx.arg(handler_index) } else { 0 };
    if ctx.args.len() > handler_index && handler == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    Ok((factory, handler))
}

fn ensure_pool(ctx: &mut NativeCall) -> Option<std::sync::Arc<crate::vm::ExecutorPool>> {
    if let Some(pool) = pool_for(ctx) {
        return Some(pool);
    }

    let clean = receiver_clean_class(ctx);
    if !is_native_pool_class(&clean) {
        return None;
    }

    let daemon = clean == "java/util/concurrent/ForkJoinPool";
    let this_id = ctx.this();
    Some(create_pool(ctx, this_id, 1, 1, usize::MAX, std::time::Duration::ZERO, daemon, false, 0, 0, 0))
}

fn make_future_task(vm: &mut crate::vm::Vm, task_id: u32, is_callable: bool, preset_result: Option<u32>, scheduled_delay: Option<std::time::Duration>) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    fields.insert("task".to_string(), task_id);
    fields.insert("taskIsCallable".to_string(), if is_callable { 1 } else { 0 });
    if let Some(result) = preset_result {
        fields.insert("result".to_string(), result);
    }

    // Scheduled tasks are ScheduledFutureTask, not plain FutureTask:
    // guest code casts the schedule result to ScheduledFuture and
    // reads getDelay. The deadline rides in fields as delay nanos
    // plus creation wall millis, wide values split hi and lo.
    let class_name = if let Some(delay) = scheduled_delay {
        let delay_nanos = delay.as_nanos().min(i64::MAX as u128) as u64;
        let created_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        fields.insert("_delayNanosLo".to_string(), delay_nanos as u32);
        fields.insert("_delayNanosHi".to_string(), (delay_nanos >> 32) as u32);
        fields.insert("_createdMsLo".to_string(), created_ms as u32);
        fields.insert("_createdMsHi".to_string(), (created_ms >> 32) as u32);
        "Ljava/util/concurrent/ScheduledFutureTask;"
    } else {
        "Ljava/util/concurrent/FutureTask;"
    };

    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name(class_name),
        fields: fields.into(),
    })
}

// Remaining delay of a scheduled future in nanoseconds, negative
// once the deadline has passed, as Delayed.getDelay specifies.
fn scheduled_remaining_nanos(vm: &crate::vm::Vm, future_id: u32) -> i64 {
    let (delay_nanos, created_ms) = match vm.heap.get(future_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let lo = fields.get("_delayNanosLo").copied().unwrap_or(0) as u64;
            let hi = fields.get("_delayNanosHi").copied().unwrap_or(0) as u64;
            let created_lo = fields.get("_createdMsLo").copied().unwrap_or(0) as u64;
            let created_hi = fields.get("_createdMsHi").copied().unwrap_or(0) as u64;
            ((hi << 32) | lo, (created_hi << 32) | created_lo)
        }
        _ => (0, 0),
    };
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let elapsed_nanos = now_ms.saturating_sub(created_ms).saturating_mul(1_000_000);
    (delay_nanos as i64).saturating_sub(elapsed_nanos.min(i64::MAX as u64) as i64)
}

fn exception_text(vm: &crate::vm::Vm, error_id: u32) -> String {
    match vm.heap.get(error_id) {
        Some(DalvikObject::Instance { class_name, fields }) => {
            let name = super::super::common::clean_class_name(class_name).replace('/', ".");
            let msg_id = fields.get(crate::vm::FIELD_DETAIL_MESSAGE).copied().unwrap_or(0);
            match vm.heap.get_string(msg_id) {
                Some(msg) => format!("{}: {}", name, msg),
                None => name,
            }
        }
        _ => "java.lang.RuntimeException".to_string(),
    }
}

// The exception object a failed task threw. Guest throws already
// materialized one in caught_exception; a native failure only has
// the error string, so parse its class and message the same way
// the interpreter materializes a native error for a catch handler.
fn capture_exception(vm: &mut crate::vm::Vm, error: &str) -> u32 {
    let first = error.lines().next().unwrap_or("").trim();
    if let Some(id) = vm.caught_exception.take() {
        let live = match vm.heap.get(id) {
            Some(DalvikObject::Instance { class_name, .. }) => first.starts_with(&super::super::common::clean_class_name(class_name).replace('/', ".")),
            _ => false,
        };
        if live {
            return id;
        }
    }

    let (class_name, message) = match first.split_once(':') {
        Some((class, msg)) if class.contains('.') && class.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '$') => (class.trim(), msg.trim()),
        _ if first.contains('.') && first.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '$') => (first, ""),
        _ => ("java.lang.RuntimeException", first),
    };
    let mut fields = crate::hash::InternalMap::default();
    if !message.is_empty() {
        let msg_id = vm.heap.alloc_string(message);
        fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), msg_id);
    }

    vm.alloc_instance(&format!("L{};", class_name.replace('.', "/")), fields.into())
}

fn throw_with_cause(vm: &mut crate::vm::Vm, class_desc: &str, cause_id: u32) -> String {
    let message = exception_text(vm, cause_id);
    let msg_id = vm.heap.alloc_string(&message);
    let mut fields = crate::hash::InternalMap::default();
    fields.insert("cause".to_string(), cause_id);
    fields.insert("exception".to_string(), cause_id);
    fields.insert("causeSet".to_string(), 1);
    fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), msg_id);
    let ex_id = vm.alloc_instance(class_desc, fields.into());
    vm.record_exception_trace(ex_id);
    vm.caught_exception = Some(ex_id);
    format!("{}: {}", super::super::common::clean_class_name(class_desc).replace('/', "."), message)
}

fn spawn_worker(vm: &mut crate::vm::Vm, executor_id: u32, pool: &std::sync::Arc<crate::vm::ExecutorPool>, first_task: Option<u32>) -> Result<(), String> {
    let (pool_daemon, worker_no, factory) = {
        let mut inner = pool.inner.lock().unwrap();
        inner.next_worker += 1;
        (inner.daemon, inner.next_worker, inner.factory)
    };
    // A guest ThreadFactory decides the worker Thread object, its
    // name, daemon flag, and priority included: a daemon-factory
    // pool must not hang CLI exit. The factory receives a Worker
    // runnable like the JDK and returns the Thread to run it on; a
    // null return fails the spawn visibly instead of silently
    // substituting a default thread.
    let (thread_id, daemon) = if factory != 0 {
        let worker_id = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/concurrent/ThreadPoolExecutor$Worker;"),
            fields: crate::hash::InternalMap::default().into(),
        });
        vm.pin_root(worker_id);
        let created = invoke_instance_method(vm, factory, "newThread", &[worker_id]);
        vm.unpin_root(worker_id);
        let thread_id = match created {
            Ok(id) if id != 0 => id as u32,
            Ok(_) => {
                let mut inner = pool.inner.lock().unwrap();
                inner.workers = inner.workers.saturating_sub(1);
                drop(inner);
                pool.ready.notify_all();
                return Err("java.lang.NullPointerException: ThreadFactory returned null".to_string());
            }
            Err(e) => {
                let mut inner = pool.inner.lock().unwrap();
                inner.workers = inner.workers.saturating_sub(1);
                drop(inner);
                pool.ready.notify_all();
                return Err(e);
            }
        };
        let daemon = field_u32(vm, thread_id, "daemon") != 0;
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(thread_id) {
            fields.insert("started".to_string(), 1);
            fields.insert(crate::vm::FIELD_ALIVE.to_string(), 1);
            fields.insert("interrupted".to_string(), 0);
        }
        (thread_id, daemon)
    } else {
        let name_id = vm.heap.alloc_string_owned(format!("pool-{}-thread-{}", executor_id, worker_no));
        let mut fields = crate::hash::InternalMap::default();
        fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
        fields.insert("started".to_string(), 1);
        fields.insert(crate::vm::FIELD_ALIVE.to_string(), 1);
        fields.insert("interrupted".to_string(), 0);
        fields.insert("priority".to_string(), 5);
        fields.insert("daemon".to_string(), if pool_daemon { 1 } else { 0 });
        let thread_id = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/lang/Thread;"),
            fields: fields.into(),
        });
        (thread_id, pool_daemon)
    };
    vm.pin_root(thread_id);
    let vm_ptr = vm as *mut crate::vm::Vm as usize;
    let worker_pool = std::sync::Arc::clone(pool);
    let spawned = std::thread::Builder::new().stack_size(64 * 1024 * 1024).spawn(move || {
        worker_loop(vm_ptr, executor_id, worker_pool, thread_id, first_task);
    });
    match spawned {
        Ok(handle) => {
            pool.inner.lock().unwrap().worker_threads.push(thread_id);
            vm.unpin_root(thread_id);
            crate::threading::register_for(handle, daemon, vm_ptr);
            Ok(())
        }
        Err(e) => {
            vm.unpin_root(thread_id);
            let mut inner = pool.inner.lock().unwrap();
            inner.workers = inner.workers.saturating_sub(1);
            drop(inner);
            pool.ready.notify_all();
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(thread_id) {
                fields.insert(crate::vm::FIELD_ALIVE.to_string(), 0);
                fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
            }
            Err(format!("java.lang.OutOfMemoryError: unable to create new native thread: {}", e))
        }
    }
}

fn mark_worker_dead(vm_ptr: usize, thread_id: u32) {
    crate::threading::acquire();
    // SAFETY: the worker holds the GIL here, so only this thread uses the Vm. The Vm must stay at a stable address while the worker lives; Vm::shutdown and drop stop pools and join workers before the Vm storage is freed, and the CLI exits the process rather than dropping the Vm under daemon workers.
    let vm = unsafe { &mut *(vm_ptr as *mut crate::vm::Vm) };
    crate::vm::exec_enter(vm);
    crate::threading::set_current_thread(thread_id);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(thread_id) {
        fields.insert(crate::vm::FIELD_ALIVE.to_string(), 0);
        fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
    }
    crate::vm::exec_exit();
    crate::threading::release();
    crate::threading::set_current_thread(0);
}

fn worker_loop(vm_ptr: usize, executor_id: u32, pool: std::sync::Arc<crate::vm::ExecutorPool>, thread_id: u32, first_task: Option<u32>) {
    let _live = crate::threading::LiveGuestThread::new();
    let mut first_task = first_task;
    loop {
        // A worker spawned below core size runs its first task
        // directly, ahead of anything already queued, as in the JDK.
        let runnable = if let Some(first) = first_task.take() {
            first
        } else {
            let mut inner = pool.inner.lock().unwrap();
            inner.idle += 1;
            let idle_since = std::time::Instant::now();
            loop {
                let now = std::time::Instant::now();
                if inner.queue.front().is_some_and(|task| task.deadline <= now) {
                    let task = inner.queue.pop_front().unwrap();
                    inner.idle -= 1;
                    inner.running.push(task.runnable);
                    break task.runnable;
                }

                let excess = inner.workers > inner.core;
                if inner.queue.is_empty() && (inner.shutdown || (excess && idle_since.elapsed() >= inner.keep_alive)) {
                    inner.idle -= 1;
                    inner.workers -= 1;
                    inner.worker_threads.retain(|&id| id != thread_id);
                    drop(inner);
                    pool.ready.notify_all();
                    mark_worker_dead(vm_ptr, thread_id);
                    return;
                }

                let mut wait = inner.queue.front().map(|task| task.deadline.saturating_duration_since(now));
                if excess && inner.queue.is_empty() {
                    let remaining = inner.keep_alive.saturating_sub(idle_since.elapsed());
                    wait = Some(wait.map_or(remaining, |deadline| deadline.min(remaining)));
                }

                inner = match wait {
                    Some(timeout) => pool.ready.wait_timeout(inner, timeout).unwrap().0,
                    None => pool.ready.wait(inner).unwrap(),
                };
            }
        };

        crate::threading::acquire();
        // SAFETY: the worker holds the GIL here, so only this thread uses the Vm. The Vm must stay at a stable address while the worker lives; Vm::shutdown and drop stop pools and join workers before the Vm storage is freed, and the CLI exits the process rather than dropping the Vm under daemon workers.
        let vm = unsafe { &mut *(vm_ptr as *mut crate::vm::Vm) };
        crate::vm::exec_enter(vm);
        crate::threading::set_current_thread(thread_id);
        queue_mirror_remove(vm, &pool, runnable);
        vm.take_interrupted(thread_id);
        vm.caught_exception = None;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| invoke_instance_method(vm, runnable, "run", &[])));
        let shutdown = matches!(&result, Err(payload) if payload.downcast_ref::<crate::vm::VmShutdown>().is_some());
        let uncaught = match result {
            Ok(Ok(_)) => None,
            Ok(Err(e)) => Some(e),
            Err(_) if shutdown => None,
            Err(_) => Some("java.lang.Error: host panic caught, thread terminated".to_string()),
        };
        if let Some(error) = &uncaught {
            let name_id = field_u32(vm, thread_id, crate::vm::FIELD_NAME);
            let name = vm.heap.get_string(name_id).unwrap_or("pool").to_string();
            eprintln!("Exception in thread \"{}\" {}", name, error.lines().next().unwrap_or(""));
            vm.caught_exception = None;
        }

        // An uncaught task exception kills this worker, as in the
        // JDK; a replacement spawns when the pool still needs one
        // for its core size or queued work. A FutureTask captures
        // its own exception, so only a plain execute task lands here.
        let replace = {
            let mut inner = pool.inner.lock().unwrap();
            if let Some(pos) = inner.running.iter().position(|&id| id == runnable) {
                inner.running.remove(pos);
            }
            if uncaught.is_none() {
                false
            } else {
                inner.workers = inner.workers.saturating_sub(1);
                inner.worker_threads.retain(|&id| id != thread_id);
                // Shutdown drains the queue, so a worker dying after
                // shutdown still needs a replacement while queued
                // work remains, or the queue strands with no worker.
                let replace = (!inner.shutdown && inner.workers < inner.core) || !inner.queue.is_empty();
                if replace {
                    inner.workers += 1;
                }
                replace
            }
        };
        if uncaught.is_some() {
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(thread_id) {
                fields.insert(crate::vm::FIELD_ALIVE.to_string(), 0);
                fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
            }
            if replace {
                let _ = spawn_worker(vm, executor_id, &pool, None);
            }
            pool.ready.notify_all();
        }
        crate::vm::exec_exit();
        crate::threading::release();
        crate::threading::set_current_thread(0);
        if shutdown {
            mark_worker_dead(vm_ptr, thread_id);
            return;
        }
        if uncaught.is_some() {
            return;
        }
    }
}

fn pool_execute(vm: &mut crate::vm::Vm, executor_id: u32, pool: &std::sync::Arc<crate::vm::ExecutorPool>, task_id: u32, deadline: std::time::Instant, mirror: bool, first_task_allowed: bool) -> Result<(), String> {
    let (spawn, seq, handler, first_task) = {
        let mut inner = pool.inner.lock().unwrap();
        if inner.shutdown {
            (false, u64::MAX, inner.handler, None)
        } else if first_task_allowed && inner.workers < inner.core {
            // Below core size the new worker runs this task directly,
            // ahead of anything already in the queue, as in the JDK.
            // It is rooted as running from submission, not mirrored.
            inner.workers += 1;
            let seq = inner.next_seq;
            inner.next_seq += 1;
            inner.running.push(task_id);
            (true, seq, inner.handler, Some(task_id))
        } else if inner.idle > 0 || inner.queue.len() < inner.queue_capacity || inner.workers < inner.max {
            // A core=0 pool queues the first task with no worker to
            // take it unless submission also spawns one, the JDK
            // recheck after a successful queue offer.
            let spawn = inner.workers == 0 || (inner.idle == 0 && inner.queue.len() >= inner.queue_capacity);
            if spawn {
                inner.workers += 1;
            }
            let seq = inner.next_seq;
            inner.next_seq += 1;
            let task = crate::vm::ExecutorTask { runnable: task_id, deadline, seq };
            let mut pos = inner.queue.len();
            while pos > 0 {
                let prev = &inner.queue[pos - 1];
                if (prev.deadline, prev.seq) <= (task.deadline, task.seq) {
                    break;
                }
                pos -= 1;
            }
            inner.queue.insert(pos, task);
            (spawn, seq, inner.handler, None)
        } else {
            (false, u64::MAX, inner.handler, None)
        }
    };

    if seq == u64::MAX {
        if handler != 0 {
            return invoke_instance_method(vm, handler, "rejectedExecution", &[task_id, executor_id]).map(|_| ());
        }
        return Err("java.util.concurrent.RejectedExecutionException: task rejected".to_string());
    }

    if mirror && first_task.is_none() {
        queue_mirror_add(vm, pool, task_id);
    }

    if spawn {
        if let Err(e) = spawn_worker(vm, executor_id, pool, first_task) {
            let removed = {
                let mut inner = pool.inner.lock().unwrap();
                if let Some(pos) = inner.queue.iter().position(|task| task.seq == seq) {
                    inner.queue.remove(pos);
                    true
                } else {
                    false
                }
            };
            if removed {
                if mirror && first_task.is_none() {
                    queue_mirror_remove(vm, pool, task_id);
                }
                return Err(e);
            }
            if first_task.is_some() {
                let mut inner = pool.inner.lock().unwrap();
                if let Some(pos) = inner.running.iter().position(|&id| id == task_id) {
                    inner.running.remove(pos);
                }
                return Err(e);
            }
        }
    } else {
        pool.ready.notify_one();
    }
    Ok(())
}

fn submit_task(ctx: &mut NativeCall, task_id: u32, is_callable: bool, preset_result: Option<u32>) -> Result<u32, String> {
    if task_id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let executor_id = ctx.this();
    // AbstractExecutorService.submit is defined through the virtual
    // newTaskFor hook: a dex executor overriding it (Guava
    // AbstractListeningExecutorService returning TrustedListenable
    // FutureTask) must get its own task type back, not a native
    // FutureTask the caller then fails to cast.
    let dex_new_task_for = match ctx.vm.heap.get(executor_id) {
        Some(DalvikObject::Instance { class_name, .. }) => {
            let sig = if is_callable {
                "(Ljava/util/concurrent/Callable;)Ljava/util/concurrent/RunnableFuture;"
            } else {
                "(Ljava/lang/Runnable;Ljava/lang/Object;)Ljava/util/concurrent/RunnableFuture;"
            };
            matches!(ctx.vm.find_method(class_name, "newTaskFor", Some(sig)), Some((_, method, _)) if method.code.is_some())
        }
        _ => false,
    };
    let future_id = if dex_new_task_for {
        let (sig, call_args): (&str, Vec<u32>) = if is_callable {
            ("(Ljava/util/concurrent/Callable;)Ljava/util/concurrent/RunnableFuture;", vec![task_id])
        } else {
            ("(Ljava/lang/Runnable;Ljava/lang/Object;)Ljava/util/concurrent/RunnableFuture;", vec![task_id, preset_result.unwrap_or(0)])
        };
        invoke_instance_method_sig(ctx.vm, executor_id, "newTaskFor", &call_args, Some(sig))? as u32
    } else {
        make_future_task(ctx.vm, task_id, is_callable, preset_result, None)
    };
    ctx.vm.pin_root(future_id);
    let result = invoke_instance_method(ctx.vm, executor_id, "execute", &[future_id]);
    ctx.vm.unpin_root(future_id);
    result.map(|_| future_id)
}

fn future_state(vm: &crate::vm::Vm, future_id: u32) -> (bool, bool, u32, u32) {
    match vm.heap.get(future_id) {
        Some(DalvikObject::Instance { fields, .. }) => (
            fields.get(crate::vm::FIELD_DONE).copied().unwrap_or(0) != 0,
            fields.get("cancelled").copied().unwrap_or(0) != 0,
            fields.get("result").copied().unwrap_or(0),
            fields.get("error").copied().unwrap_or(0),
        ),
        _ => (true, false, 0, 0),
    }
}

// One poll step for a waiting caller: interrupt check, then a
// bounded sleep releasing the interpreter lock. Ok(false) means
// the deadline passed; the caller decides what timeout means.
fn poll_wait(ctx: &mut NativeCall, deadline: Option<std::time::Instant>) -> Result<bool, String> {
    let thread_id = ctx.vm.current_thread_object();
    if ctx.vm.take_interrupted(thread_id) {
        return Err("java.lang.InterruptedException".to_string());
    }
    let slice = match deadline {
        Some(deadline) => {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return Ok(false);
            }
            remaining.min(std::time::Duration::from_millis(1))
        }
        None => std::time::Duration::from_millis(1),
    };
    crate::threading::sleep_releasing(slice);
    Ok(true)
}

fn future_get(ctx: &mut NativeCall, timeout: Option<std::time::Duration>) -> Result<u64, String> {
    let future_id = ctx.this();
    let deadline = timeout.map(|duration| std::time::Instant::now() + duration);
    loop {
        let (done, cancelled, result, error) = future_state(ctx.vm, future_id);
        if cancelled {
            return Err("java.util.concurrent.CancellationException".to_string());
        }
        if done {
            if error != 0 {
                return Err(throw_with_cause(ctx.vm, "Ljava/util/concurrent/ExecutionException;", error));
            }
            return Ok(result as u64);
        }

        if !poll_wait(ctx, deadline)? {
            return Err("java.util.concurrent.TimeoutException".to_string());
        }
    }
}

fn cancel_future(ctx: &mut NativeCall, future_id: u32, may_interrupt: bool) -> bool {
    let (done, cancelled, runner) = match ctx.vm.heap.get(future_id) {
        Some(DalvikObject::Instance { fields, .. }) => (
            fields.get(crate::vm::FIELD_DONE).copied().unwrap_or(0) != 0,
            fields.get("cancelled").copied().unwrap_or(0) != 0,
            fields.get("_runner").copied().unwrap_or(0),
        ),
        _ => (true, false, 0),
    };
    if done || cancelled {
        return false;
    }

    set_field(ctx.vm, future_id, "cancelled", 1);
    set_field(ctx.vm, future_id, crate::vm::FIELD_DONE, 1);
    if may_interrupt && runner != 0 {
        ctx.vm.interrupt_thread(runner);
    }
    true
}

// AtomicInteger, AtomicBoolean, and AtomicLong share one u64 storage
// shape: FIELD_VALUE holds the low word and "value_hi" holds the
// AtomicLong high word. Kind deltas stay explicit in atomic_invoke:
// boolean inputs normalize to 0 or 1, int results sign-extend from
// i32, arithmetic wraps at kind width, a non-instance receiver reads
// 0 and writes nothing. The arm list in invoke names exactly the
// combinations that existed per class, so missing methods such as
// AtomicLong.toString still fall through to unimplemented handling.
fn atomic_value(ctx: &NativeCall, wide: bool) -> u64 {
    let lo = field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_VALUE) as u64;
    if wide {
        lo | ((field_u32(ctx.vm, ctx.this(), "value_hi") as u64) << 32)
    } else {
        lo
    }
}

fn atomic_store(ctx: &mut NativeCall, wide: bool, val: u64) {
    let this_id = ctx.this();
    set_field(ctx.vm, this_id, crate::vm::FIELD_VALUE, val as u32);
    if wide {
        set_field(ctx.vm, this_id, "value_hi", (val >> 32) as u32);
    }
}

fn atomic_invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let (wide, boolean) = match ctx.class {
        "java/util/concurrent/atomic/AtomicLong" => (true, false),
        "java/util/concurrent/atomic/AtomicBoolean" => (false, true),
        _ => (false, false),
    };
    let normalize = |val: u64| if boolean { (val != 0) as u64 } else if wide { val } else { val & 0xffff_ffff };
    let pack = |val: u64| if boolean { (val != 0) as u64 } else if wide { val } else { val as u32 as i32 as i64 as u64 };
    let input = |ctx: &NativeCall, idx: usize| normalize(if wide { ctx.arg_u64(idx) } else { ctx.arg(idx) as u64 });
    let is_instance = matches!(ctx.vm.heap.get(ctx.this()), Some(DalvikObject::Instance { .. }));

    match ctx.method {
        "<init>" => {
            let initial = if ctx.args.len() > 1 { input(ctx, 1) } else { 0 };
            atomic_store(ctx, wide, initial);
            Some(ctx.ok_void())
        }
        crate::vm::METHOD_GET | "intValue" | "longValue" => Some(ctx.ok_val(pack(atomic_value(ctx, wide)))),
        "set" | "lazySet" => {
            let val = input(ctx, 1);
            atomic_store(ctx, wide, val);
            Some(ctx.ok_void())
        }
        "getAndSet" => {
            let old_val = atomic_value(ctx, wide);
            let new_val = input(ctx, 1);
            atomic_store(ctx, wide, new_val);
            Some(ctx.ok_val(pack(old_val)))
        }
        "compareAndSet" | "weakCompareAndSet" => {
            let expect = input(ctx, 1);
            let update = input(ctx, if wide { 3 } else { 2 });
            let swapped = is_instance && atomic_value(ctx, wide) == expect;
            if swapped {
                atomic_store(ctx, wide, update);
            }
            Some(ctx.ok_bool(swapped))
        }
        "getAndIncrement" | "getAndDecrement" | "getAndAdd" | "incrementAndGet" | "decrementAndGet" | "addAndGet" => {
            if !is_instance {
                return Some(ctx.ok_val(0));
            }
            let delta = match ctx.method {
                "getAndIncrement" | "incrementAndGet" => 1,
                "getAndDecrement" | "decrementAndGet" => u64::MAX,
                _ if wide => ctx.arg_u64(1),
                _ => ctx.arg_i32(1) as i64 as u64,
            };
            let old_val = atomic_value(ctx, wide);
            let new_val = normalize(old_val.wrapping_add(delta));
            atomic_store(ctx, wide, new_val);
            Some(ctx.ok_val(pack(if ctx.method.starts_with("getAnd") { old_val } else { new_val })))
        }
        "compareAndExchange" | "weakCompareAndExchange" | "compareAndExchangeAcquire" | "compareAndExchangeRelease" => {
            let expect = input(ctx, 1);
            let update = input(ctx, if wide { 3 } else { 2 });
            let old_val = atomic_value(ctx, wide);
            if is_instance && old_val == expect {
                atomic_store(ctx, wide, update);
            }
            Some(ctx.ok_val(pack(old_val)))
        }
        "getAndUpdate" | "updateAndGet" | "getAndAccumulate" | "accumulateAndGet" => {
            let accumulate = matches!(ctx.method, "getAndAccumulate" | "accumulateAndGet");
            let func_at = if accumulate { if wide { 3 } else { 2 } } else { 1 };
            let func_id = ctx.arg(func_at);
            if func_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let old_val = atomic_value(ctx, wide);
            let apply = if wide { "applyAsLong" } else { "applyAsInt" };
            let mut call_args = vec![old_val as u32];
            if wide {
                call_args.push((old_val >> 32) as u32);
            }
            if accumulate {
                let x = input(ctx, 1);
                call_args.push(x as u32);
                if wide {
                    call_args.push((x >> 32) as u32);
                }
            }
            let result = match invoke_instance_method(ctx.vm, func_id, apply, &call_args) {
                Ok(value) => normalize(value),
                Err(e) => return Some(Err(e)),
            };
            atomic_store(ctx, wide, result);
            Some(ctx.ok_val(pack(if ctx.method.starts_with("getAnd") { old_val } else { result })))
        }
        "floatValue" => {
            let val = if wide { atomic_value(ctx, true) as i64 as f32 } else { atomic_value(ctx, false) as u32 as i32 as f32 };
            Some(ctx.ok_val(val.to_bits() as u64))
        }
        "doubleValue" => {
            let val = if wide { atomic_value(ctx, true) as i64 as f64 } else { atomic_value(ctx, false) as u32 as i32 as f64 };
            Some(ctx.ok_val(val.to_bits()))
        }
        crate::vm::METHOD_TO_STRING => {
            let text = if boolean {
                (atomic_value(ctx, false) != 0).to_string()
            } else if wide {
                (atomic_value(ctx, true) as i64).to_string()
            } else {
                (atomic_value(ctx, false) as u32 as i32).to_string()
            };
            Some(ctx.ok_string(&text))
        }
        _ => None,
    }
}


// AtomicLongArray, AtomicIntegerArray, and AtomicReferenceArray share
// one storage shape: collection elems hold the low word (or the
// reference id), "_atomic_hi_<i>" fields hold the AtomicLong high
// word (collection vals would flip the state to Map kind), and
// "_atomic_len" holds the length. Index checks throw
// IndexOutOfBoundsException, matching the JDK.
fn atomic_array_len(ctx: &NativeCall) -> usize {
    field_u32(ctx.vm, ctx.this(), "_atomic_len") as usize
}

fn atomic_array_get(ctx: &NativeCall, wide: bool, idx: usize) -> u64 {
    match ctx.vm.heap.get(ctx.this()) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let lo = fields.elem_ref(idx).copied().unwrap_or(0) as u64;
            if wide { lo | ((fields.get(&format!("_atomic_hi_{idx}")).copied().unwrap_or(0) as u64) << 32) } else { lo }
        }
        _ => 0,
    }
}

fn atomic_array_set(ctx: &mut NativeCall, wide: bool, idx: usize, val: u64) {
    let this_id = ctx.this();
    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
        fields.set_elem(idx, val as u32);
        if wide {
            fields.insert(format!("_atomic_hi_{idx}"), (val >> 32) as u32);
        }
    }
}

fn atomic_array_invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let wide = ctx.class == "java/util/concurrent/atomic/AtomicLongArray";
    let reference = ctx.class == "java/util/concurrent/atomic/AtomicReferenceArray";
    let pack = |val: u64| if wide || reference { val } else { val as u32 as i32 as i64 as u64 };
    let value_at = |ctx: &NativeCall, idx: usize| if wide { ctx.arg_u64(idx) } else { ctx.arg(idx) as u64 };
    let width = if wide { 2 } else { 1 };

    if ctx.method == "<init>" {
        let this_id = ctx.this();
        let values: Vec<u64> = if ctx.args.len() > 1 && ctx.sig.unwrap_or("").starts_with("([") {
            let arr_id = ctx.arg(1);
            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data, .. }) => match data {
                    ArrayData::Long(v) => v.iter().map(|&x| x as u64).collect(),
                    ArrayData::Int(v) => v.iter().map(|&x| x as u32 as u64).collect(),
                    ArrayData::Object(v) => v.iter().map(|&x| x as u64).collect(),
                    _ => Vec::new(),
                },
                _ => Vec::new(),
            }
        } else {
            let len = if ctx.args.len() > 1 { ctx.arg_i32(1) } else { 0 };
            if len < 0 {
                return Some(Err("java.lang.NegativeArraySizeException".to_string()));
            }
            vec![0; len as usize]
        };
        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
            fields.set_coll_len(values.len());
            fields.insert("_atomic_len".to_string(), values.len() as u32);
            for (i, &val) in values.iter().enumerate() {
                fields.set_elem(i, val as u32);
                if wide {
                    fields.insert(format!("_atomic_hi_{i}"), (val >> 32) as u32);
                }
            }
        }
        return Some(ctx.ok_void());
    }

    if ctx.method == "length" {
        return Some(ctx.ok_val(atomic_array_len(ctx) as u64));
    }

    if ctx.method == crate::vm::METHOD_TO_STRING {
        let len = atomic_array_len(ctx);
        let mut text = String::from("[");
        for i in 0..len {
            if i > 0 {
                text.push_str(", ");
            }
            let val = atomic_array_get(ctx, wide, i);
            if reference {
                if val == 0 {
                    text.push_str("null");
                } else if let Some(s) = ctx.vm.heap.get_string(val as u32) {
                    text.push_str(s);
                } else {
                    match invoke_instance_method(ctx.vm, val as u32, crate::vm::METHOD_TO_STRING, &[]) {
                        Ok(id) => text.push_str(ctx.vm.heap.get_string(id as u32).unwrap_or("")),
                        Err(e) => return Some(Err(e)),
                    }
                }
            } else if wide {
                text.push_str(&(val as i64).to_string());
            } else {
                text.push_str(&(val as u32 as i32).to_string());
            }
        }
        text.push(']');
        return Some(ctx.ok_string(&text));
    }

    let idx = ctx.arg_i32(1);
    if idx < 0 || idx as usize >= atomic_array_len(ctx) {
        return Some(Err(format!("java.lang.IndexOutOfBoundsException: Index {idx} out of bounds for length {}", atomic_array_len(ctx))));
    }
    let idx = idx as usize;
    let old_val = atomic_array_get(ctx, wide, idx);

    match ctx.method {
        crate::vm::METHOD_GET => Some(ctx.ok_val(pack(old_val))),
        "set" | "lazySet" => {
            let val = value_at(ctx, 2);
            atomic_array_set(ctx, wide, idx, val);
            Some(ctx.ok_void())
        }
        "getAndSet" => {
            let val = value_at(ctx, 2);
            atomic_array_set(ctx, wide, idx, val);
            Some(ctx.ok_val(pack(old_val)))
        }
        "compareAndSet" | "weakCompareAndSet" | "weakCompareAndSetAcquire" | "weakCompareAndSetRelease" | "weakCompareAndSetPlain" => {
            let expect = value_at(ctx, 2);
            let update = value_at(ctx, 2 + width);
            let swapped = old_val == expect;
            if swapped {
                atomic_array_set(ctx, wide, idx, update);
            }
            Some(ctx.ok_bool(swapped))
        }
        "compareAndExchange" | "weakCompareAndExchange" | "compareAndExchangeAcquire" | "compareAndExchangeRelease" => {
            let expect = value_at(ctx, 2);
            let update = value_at(ctx, 2 + width);
            if old_val == expect {
                atomic_array_set(ctx, wide, idx, update);
            }
            Some(ctx.ok_val(pack(old_val)))
        }
        "getAndIncrement" | "getAndDecrement" | "getAndAdd" | "incrementAndGet" | "decrementAndGet" | "addAndGet" => {
            let delta = match ctx.method {
                "getAndIncrement" | "incrementAndGet" => 1,
                "getAndDecrement" | "decrementAndGet" => u64::MAX,
                _ if wide => ctx.arg_u64(2),
                _ => ctx.arg_i32(2) as i64 as u64,
            };
            let new_val = old_val.wrapping_add(delta);
            let new_val = if wide { new_val } else { new_val & 0xffff_ffff };
            atomic_array_set(ctx, wide, idx, new_val);
            Some(ctx.ok_val(pack(if ctx.method.starts_with("getAnd") { old_val } else { new_val })))
        }
        "getAndUpdate" | "updateAndGet" | "getAndAccumulate" | "accumulateAndGet" => {
            let accumulate = matches!(ctx.method, "getAndAccumulate" | "accumulateAndGet");
            let func_at = if accumulate { 2 + width } else { 2 };
            let func_id = ctx.arg(func_at);
            if func_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let apply = if reference { "apply" } else if wide { "applyAsLong" } else { "applyAsInt" };
            let mut call_args = vec![old_val as u32];
            if wide {
                call_args.push((old_val >> 32) as u32);
            }
            if accumulate {
                let x = value_at(ctx, 2);
                call_args.push(x as u32);
                if wide {
                    call_args.push((x >> 32) as u32);
                }
            }
            let result = match invoke_instance_method(ctx.vm, func_id, apply, &call_args) {
                Ok(value) => if wide || reference { value } else { value & 0xffff_ffff },
                Err(e) => return Some(Err(e)),
            };
            atomic_array_set(ctx, wide, idx, result);
            Some(ctx.ok_val(pack(if ctx.method.starts_with("getAnd") { old_val } else { result })))
        }
        _ => None,
    }
}


// AtomicReferenceFieldUpdater, AtomicIntegerFieldUpdater, and
// AtomicLongFieldUpdater share one shape: the updater instance
// carries "_updater_class" (declaring descriptor), "_updater_field",
// and "_updater_type" strings, and every operation reads/writes the
// target field through the same layout-aware path as reflection.
// newUpdater validates the field exists in the declaring hierarchy
// (dex) or fails by name for a native declaring class, matching the
// JDK IllegalArgumentException for a missing field.
fn updater_field_exists(ctx: &NativeCall, dclass: &str, fname: &str) -> bool {
    let mut current = dclass.to_string();
    for _ in 0..64 {
        let mut found = false;
        let mut superclass = String::new();
        for dex in &ctx.vm.dex_files {
            if let Some(def) = dex.find_class(&current) {
                found = def.instance_fields.iter().chain(def.static_fields.iter()).any(|f| {
                    dex.get_field(f.field_idx).map(|(_, _, name)| name) == Some(fname)
                });
                superclass = if def.superclass_idx == u32::MAX { String::new() } else { dex.get_type_name(def.superclass_idx).unwrap_or("").to_string() };
                break;
            }
        }
        if found {
            return true;
        }
        if superclass.is_empty() || superclass == current {
            return false;
        }
        current = superclass;
    }
    false
}

fn updater_invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let wide = ctx.class == "java/util/concurrent/atomic/AtomicLongFieldUpdater";
    let reference = ctx.class == "java/util/concurrent/atomic/AtomicReferenceFieldUpdater";
    if ctx.method == "newUpdater" {
        // (Class tclass, [Class vclass,] String fieldName)
        let tclass_id = ctx.arg(0);
        let fname_id = if reference { ctx.arg(2) } else { ctx.arg(1) };
        let dclass = match ctx.vm.heap.get(tclass_id) {
            Some(DalvikObject::Class(d)) => d.clone(),
            _ => return Some(Err("java.lang.NullPointerException: newUpdater".to_string())),
        };
        let fname = match ctx.vm.heap.get_string(fname_id) {
            Some(s) => s.to_string(),
            None => return Some(Err("java.lang.NullPointerException: newUpdater field".to_string())),
        };
        if !updater_field_exists(ctx, &dclass, &fname) {
            return Some(Err(format!("java.lang.IllegalArgumentException: field {fname} not found in {}", dclass)));
        }
        let dclass_id = ctx.vm.heap.alloc_string(&dclass);
        let mut fields = crate::hash::InternalMap::default();
        fields.insert("_updater_class".to_string(), dclass_id);
        fields.insert("_updater_field".to_string(), fname_id);
        let desc = format!("L{};", ctx.class);
        let id = ctx.vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name(&desc),
            fields: fields.into(),
        });
        return Some(ctx.ok_val(id as u64));
    }
    let dclass = ctx.vm.heap.get_string(field_u32(ctx.vm, ctx.this(), "_updater_class")).unwrap_or("").to_string();
    let fname = ctx.vm.heap.get_string(field_u32(ctx.vm, ctx.this(), "_updater_field")).unwrap_or("").to_string();
    if dclass.is_empty() || fname.is_empty() {
        return Some(Err("java.lang.IllegalStateException: updater not initialized".to_string()));
    }
    let obj_id = ctx.arg(1);
    if obj_id == 0 {
        return Some(Err("java.lang.NullPointerException: updater target".to_string()));
    }
    let (low, high) = super::super::lang::reflect::read_field_val(ctx.vm, obj_id, &fname, &dclass, 0);
    let current = (low as u64) | ((high as u64) << 32);
    let pack = |val: u64| if wide || reference { val } else { val as u32 as i32 as i64 as u64 };
    let value_at = |ctx: &NativeCall, idx: usize| if wide { ctx.arg_u64(idx) } else { ctx.arg(idx) as u64 };
    let width = if wide { 2 } else { 1 };
    let write = |ctx: &mut NativeCall, val: u64| {
        super::super::lang::reflect::write_field_val(ctx.vm, super::super::lang::reflect::FieldWrite {
            obj_id, fname: &fname, dclass: &dclass, mods: 0,
            low: val as u32, high: (val >> 32) as u32, is_wide: wide,
        });
    };
    match ctx.method {
        crate::vm::METHOD_GET => Some(ctx.ok_val(pack(current))),
        "set" | "lazySet" => {
            let val = value_at(ctx, 2);
            write(ctx, val);
            Some(ctx.ok_void())
        }
        "getAndSet" => {
            let val = value_at(ctx, 2);
            write(ctx, val);
            Some(ctx.ok_val(pack(current)))
        }
        "compareAndSet" | "weakCompareAndSet" | "weakCompareAndSetAcquire" | "weakCompareAndSetRelease" | "weakCompareAndSetPlain" => {
            let expect = value_at(ctx, 2);
            let update = value_at(ctx, 2 + width);
            let swapped = if wide { current == expect } else { low == expect as u32 };
            if swapped {
                write(ctx, update);
            }
            Some(ctx.ok_bool(swapped))
        }
        "compareAndExchange" | "weakCompareAndExchange" | "compareAndExchangeAcquire" | "compareAndExchangeRelease" => {
            let expect = value_at(ctx, 2);
            let update = value_at(ctx, 2 + width);
            if if wide { current == expect } else { low == expect as u32 } {
                write(ctx, update);
            }
            Some(ctx.ok_val(pack(current)))
        }
        "getAndIncrement" | "getAndDecrement" | "getAndAdd" | "incrementAndGet" | "decrementAndGet" | "addAndGet" => {
            let delta = match ctx.method {
                "getAndIncrement" | "incrementAndGet" => 1,
                "getAndDecrement" | "decrementAndGet" => u64::MAX,
                _ if wide => ctx.arg_u64(2),
                _ => ctx.arg_i32(2) as i64 as u64,
            };
            let new_val = current.wrapping_add(delta);
            let new_val = if wide { new_val } else { new_val & 0xffff_ffff };
            write(ctx, new_val);
            Some(ctx.ok_val(pack(if ctx.method.starts_with("getAnd") { current } else { new_val })))
        }
        "getAndUpdate" | "updateAndGet" | "getAndAccumulate" | "accumulateAndGet" => {
            let accumulate = matches!(ctx.method, "getAndAccumulate" | "accumulateAndGet");
            let func_at = if accumulate { 2 + width } else { 2 };
            let func_id = ctx.arg(func_at);
            if func_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let apply = if reference { "apply" } else if wide { "applyAsLong" } else { "applyAsInt" };
            let mut call_args = vec![low];
            if wide {
                call_args.push(high);
            }
            if accumulate {
                let x = value_at(ctx, 2);
                call_args.push(x as u32);
                if wide {
                    call_args.push((x >> 32) as u32);
                }
            }
            let result = match invoke_instance_method(ctx.vm, func_id, apply, &call_args) {
                Ok(value) => if wide || reference { value } else { value & 0xffff_ffff },
                Err(e) => return Some(Err(e)),
            };
            write(ctx, result);
            Some(ctx.ok_val(pack(if ctx.method.starts_with("getAnd") { current } else { result })))
        }
        _ => None,
    }
}

// Phaser state lives in instance fields: parties, arrived count for
// the current phase, phase number, terminated flag, and parent id
// for tiered phasers. A terminated phaser reports its phase with
// the sign bit set, matching the JDK encoding. Phase completion
// calls onAdvance on guest subclasses; the default terminates only
// when no parties remain. A child phaser registers with its parent
// while it has parties, arrives at the parent when its own phase
// completes, and deregisters from the parent when its parties drop
// to zero, in which case the child itself does not terminate.
const PHASER_MAX_PARTIES: i32 = 65535;

fn phaser_field(ctx: &NativeCall, id: u32, name: &str) -> i32 {
    field_u32(ctx.vm, id, name) as i32
}

fn phaser_receiver(ctx: &NativeCall) -> Result<u32, String> {
    let this_id = ctx.this();
    if this_id == 0 || ctx.vm.heap.get(this_id).is_none() {
        return Err("java.lang.NullPointerException".to_string());
    }
    Ok(this_id)
}

fn phaser_phase_value(ctx: &NativeCall, id: u32) -> i32 {
    let phase = phaser_field(ctx, id, "_phaser_phase");
    if phaser_field(ctx, id, "_phaser_terminated") != 0 {
        phase | i32::MIN
    } else {
        phase
    }
}

fn phaser_parent_register(ctx: &mut NativeCall, id: u32) -> Result<(), String> {
    let parent = field_u32(ctx.vm, id, "_phaser_parent");
    if parent == 0 || phaser_field(ctx, id, "_phaser_parent_registered") != 0 {
        return Ok(());
    }
    phaser_register_parties(ctx, parent, 1)?;
    set_field(ctx.vm, id, "_phaser_parent_registered", 1);
    Ok(())
}

fn phaser_parent_deregister(ctx: &mut NativeCall, id: u32) {
    let parent = field_u32(ctx.vm, id, "_phaser_parent");
    if parent == 0 || phaser_field(ctx, id, "_phaser_parent_registered") == 0 {
        return;
    }
    set_field(ctx.vm, id, "_phaser_parent_registered", 0);
    let parties = phaser_field(ctx, parent, "_phaser_parties");
    if parties > 0 {
        set_field(ctx.vm, parent, "_phaser_parties", (parties - 1) as u32);
    }
}

fn phaser_register_parties(ctx: &mut NativeCall, id: u32, count: i32) -> Result<i32, String> {
    if phaser_field(ctx, id, "_phaser_terminated") != 0 {
        return Ok(phaser_phase_value(ctx, id));
    }
    let parties = phaser_field(ctx, id, "_phaser_parties");
    if parties + count > PHASER_MAX_PARTIES {
        return Err("java.lang.IllegalStateException: Attempt to register more than 65535 parties".to_string());
    }
    if parties == 0 && count > 0 {
        phaser_parent_register(ctx, id)?;
    }
    set_field(ctx.vm, id, "_phaser_parties", (parties + count) as u32);
    Ok(phaser_field(ctx, id, "_phaser_phase"))
}

// One arrival, optionally deregistering the arriving party. Returns
// the phase arrived at, or the negative terminated phase. When the
// arrival completes the phase, onAdvance runs and the parent (for a
// tiered phaser) receives an arrival of its own.
fn phaser_arrive(ctx: &mut NativeCall, id: u32, deregister: bool) -> Result<i32, String> {
    if phaser_field(ctx, id, "_phaser_terminated") != 0 {
        return Ok(phaser_phase_value(ctx, id));
    }
    let phase = phaser_field(ctx, id, "_phaser_phase");
    let mut parties = phaser_field(ctx, id, "_phaser_parties");
    if deregister {
        parties -= 1;
        set_field(ctx.vm, id, "_phaser_parties", parties as u32);
    }
    let arrived = phaser_field(ctx, id, "_phaser_arrived") + 1;
    set_field(ctx.vm, id, "_phaser_arrived", arrived as u32);
    if arrived < parties {
        return Ok(phase);
    }
    set_field(ctx.vm, id, "_phaser_arrived", 0);
    set_field(ctx.vm, id, "_phaser_phase", (phase + 1) as u32);
    let terminate = if receiver_class(ctx, id) == "java.util.concurrent.Phaser" {
        parties == 0
    } else {
        invoke_instance_method(ctx.vm, id, "onAdvance", &[phase as u32, parties as u32])? != 0
    };
    let parent = field_u32(ctx.vm, id, "_phaser_parent");
    if parties == 0 && parent != 0 {
        phaser_parent_deregister(ctx, id);
    } else if parent != 0 {
        phaser_arrive(ctx, parent, false)?;
    }
    if terminate && parent == 0 {
        set_field(ctx.vm, id, "_phaser_terminated", 1);
    }
    Ok(phase)
}

fn phaser_await(ctx: &mut NativeCall, id: u32, phase: i32, interruptible: bool, deadline: Option<std::time::Instant>) -> Result<i32, String> {
    if phase < 0 {
        return Ok(phase);
    }
    loop {
        let current = phaser_phase_value(ctx, id);
        if current != phase {
            return Ok(current);
        }
        if interruptible {
            if !poll_wait(ctx, deadline)? {
                return Err("java.util.concurrent.TimeoutException".to_string());
            }
        } else {
            crate::threading::sleep_releasing(std::time::Duration::from_millis(1));
        }
    }
}


// Shared element storage for the blocking queues and
// CopyOnWriteArrayList: native list state on the receiver, the
// same CollState shape the util collection arms read through
// List and Collection identities.
fn queue_elems(ctx: &NativeCall, this_id: u32) -> Vec<u32> {
    ctx.vm.heap.coll_elems(this_id).unwrap_or_default()
}

fn queue_store(ctx: &mut NativeCall, this_id: u32, elems: &[u32]) {
    ctx.vm.heap.coll_replace(this_id, elems);
}

fn queue_push(ctx: &mut NativeCall, this_id: u32, elem: u32) {
    if let Some(coll) = ctx.vm.heap.ensure_coll(this_id, CollKind::List) {
        coll.bump_version_append();
        coll.elems.push(elem);
    }
}

fn queue_pop_head(ctx: &mut NativeCall, this_id: u32) -> Option<u32> {
    let coll = ctx.vm.heap.coll_mut(this_id)?;
    if coll.elems.is_empty() {
        return None;
    }
    coll.bump_version();
    Some(coll.elems.remove(0))
}

// Deadline for a timed blocking call, or None for the untimed
// form. A null unit is a NullPointerException before waiting.
fn timed_deadline(ctx: &NativeCall, timeout_at: usize) -> Result<Option<std::time::Instant>, String> {
    if ctx.sig.is_some_and(|sig| sig.contains("TimeUnit")) {
        let duration = time_unit_duration(ctx, ctx.arg_u64(timeout_at) as i64, ctx.arg(timeout_at + 2))?;
        return Ok(Some(std::time::Instant::now() + duration));
    }
    Ok(None)
}

// Remaining delay of a Delayed element in nanoseconds, through
// its own getDelay. A guest element that does not implement it
// fails visibly instead of reading as expired.
fn delayed_remaining_nanos(ctx: &mut NativeCall, elem: u32) -> Result<i64, String> {
    // TimeUnit.NANOSECONDS is ordinal 0; build the enum instance
    // the way the TimeUnit natives read it.
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_ORDINAL.to_string(), 0);
    let unit_id = ctx.vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/concurrent/TimeUnit;"),
        fields: fields.into(),
    });
    let value = invoke_instance_method(ctx.vm, elem, "getDelay", &[unit_id])?;
    Ok(value as i64)
}

fn sort_delay_queue(ctx: &mut NativeCall, this_id: u32) -> Result<(), String> {
    let mut elems = queue_elems(ctx, this_id);
    let mut delays = Vec::with_capacity(elems.len());
    for &elem in &elems {
        delays.push(delayed_remaining_nanos(ctx, elem)?);
    }
    let mut paired: Vec<(i64, u32)> = delays.into_iter().zip(elems.drain(..)).collect();
    paired.sort_by_key(|&(delay, _)| delay);
    let sorted: Vec<u32> = paired.into_iter().map(|(_, elem)| elem).collect();
    queue_store(ctx, this_id, &sorted);
    Ok(())
}


// ReentrantReadWriteLock state on the parent object: total read
// holds, write hold count, and write owner thread. Per-thread
// read holds ride in a field named by thread id so unlock by a
// thread that never read-locked is an IllegalMonitorStateException
// even while other threads hold the read lock. The read and
// write views carry the parent id and which side they are.
fn rw_read_hold_field(thread_id: u32) -> String {
    format!("_rw_read_hold_{thread_id}")
}

fn rw_try_acquire(ctx: &mut NativeCall, parent: u32, write: bool) -> bool {
    let thread_id = ctx.vm.current_thread_object();
    let reads = field_u32(ctx.vm, parent, "_rw_reads") as i32;
    let writes = field_u32(ctx.vm, parent, "_rw_writes") as i32;
    let owner = field_u32(ctx.vm, parent, "_rw_write_owner");
    if write {
        if owner == thread_id && writes > 0 {
            set_field(ctx.vm, parent, "_rw_writes", (writes + 1) as u32);
            return true;
        }
        if writes == 0 && reads == 0 {
            set_field(ctx.vm, parent, "_rw_writes", 1);
            set_field(ctx.vm, parent, "_rw_write_owner", thread_id);
            return true;
        }
        return false;
    }
    if writes == 0 || owner == thread_id {
        set_field(ctx.vm, parent, "_rw_reads", (reads + 1) as u32);
        let hold_field = rw_read_hold_field(thread_id);
        let holds = field_u32(ctx.vm, parent, &hold_field) as i32;
        set_field(ctx.vm, parent, &hold_field, (holds + 1) as u32);
        return true;
    }
    false
}

fn rw_acquire(ctx: &mut NativeCall, parent: u32, write: bool, interruptible: bool, deadline: Option<std::time::Instant>) -> Result<bool, String> {
    let mut interrupted = false;
    loop {
        if rw_try_acquire(ctx, parent, write) {
            if interrupted {
                let thread_id = ctx.vm.current_thread_object();
                ctx.vm.interrupt_thread(thread_id);
            }
            return Ok(true);
        }
        match poll_wait(ctx, deadline) {
            Ok(true) => {}
            Ok(false) => return Ok(false),
            Err(_) if !interruptible => interrupted = true,
            Err(e) => return Err(e),
        }
    }
}

fn rw_unlock(ctx: &mut NativeCall, parent: u32, write: bool) -> Result<(), String> {
    let thread_id = ctx.vm.current_thread_object();
    if write {
        let writes = field_u32(ctx.vm, parent, "_rw_writes") as i32;
        let owner = field_u32(ctx.vm, parent, "_rw_write_owner");
        if writes == 0 || owner != thread_id {
            return Err("java.lang.IllegalMonitorStateException".to_string());
        }
        set_field(ctx.vm, parent, "_rw_writes", (writes - 1) as u32);
        if writes == 1 {
            set_field(ctx.vm, parent, "_rw_write_owner", 0);
        }
        return Ok(());
    }
    let hold_field = rw_read_hold_field(thread_id);
    let holds = field_u32(ctx.vm, parent, &hold_field) as i32;
    if holds == 0 {
        return Err("java.lang.IllegalMonitorStateException".to_string());
    }
    set_field(ctx.vm, parent, &hold_field, (holds - 1) as u32);
    let reads = field_u32(ctx.vm, parent, "_rw_reads") as i32;
    set_field(ctx.vm, parent, "_rw_reads", (reads - 1).max(0) as u32);
    Ok(())
}

fn rw_view(ctx: &NativeCall) -> Option<(u32, bool)> {
    let this_id = ctx.this();
    let parent = field_u32(ctx.vm, this_id, "_rw_parent");
    if parent == 0 {
        return None;
    }
    Some((parent, field_u32(ctx.vm, this_id, "_rw_write") != 0))
}


pub fn invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/util/concurrent/TimeUnit", "toNanos")
        | ("java/util/concurrent/TimeUnit", "toMicros")
        | ("java/util/concurrent/TimeUnit", "toMillis")
        | ("java/util/concurrent/TimeUnit", "toSeconds")
        | ("java/util/concurrent/TimeUnit", "toMinutes")
        | ("java/util/concurrent/TimeUnit", "toHours")
        | ("java/util/concurrent/TimeUnit", "toDays")
        | ("java/util/concurrent/TimeUnit", "convert") => {
            let this_id = ctx.this();
            let ordinal = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(3),
                _ => 3,
            };

            let nanos_per = |ord: u32| -> i128 {
                match ord {
                    0 => 1,
                    1 => 1_000,
                    2 => 1_000_000,
                    3 => 1_000_000_000,
                    4 => 60_000_000_000,
                    5 => 3_600_000_000_000,
                    _ => 86_400_000_000_000,
                }
            };

            let (duration, source_ordinal) = if ctx.method == "convert" {
                let source_id = ctx.arg(3);
                if source_id == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                let source_ordinal = match ctx.vm.heap.get(source_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(3),
                    _ => 3,
                };

                (ctx.arg_u64(1) as i64, source_ordinal)
            } else {
                (ctx.arg_u64(1) as i64, ordinal)
            };

            let target_ordinal = if ctx.method == "convert" {
                ordinal
            } else {
                match ctx.method {
                    "toNanos" => 0,
                    "toMicros" => 1,
                    "toMillis" => 2,
                    "toSeconds" => 3,
                    "toMinutes" => 4,
                    "toHours" => 5,
                    _ => 6,
                }
            };

            let nanos = duration as i128 * nanos_per(source_ordinal);
            let converted = nanos / nanos_per(target_ordinal);
            let result = converted.clamp(i64::MIN as i128, i64::MAX as i128) as i64;
            Some(Ok(Some(result as u64)))
        }

        ("java/util/concurrent/Semaphore", "<init>") => {
            let this_id = ctx.this();
            let permits = if ctx.args.len() > 1 { ctx.arg_i32(1) } else { 0 };
            set_field(ctx.vm, this_id, crate::vm::FIELD_PERMITS, permits as u32);

            Some(Ok(None))
        }

        ("java/util/concurrent/Semaphore", "acquire")
        | ("java/util/concurrent/Semaphore", "acquireUninterruptibly")
        | ("java/util/concurrent/Semaphore", "tryAcquire") => {
            let this_id = ctx.this();
            let requested = if ctx.args.len() > 1 && ctx.sig.is_some_and(|sig| sig.starts_with("(I")) {
                ctx.arg_i32(1)
            } else {
                1
            };

            if requested < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }
            if ctx.sig.is_some_and(|sig| sig.contains("TimeUnit")) {
                let timeout_at = if ctx.sig.is_some_and(|sig| sig.starts_with("(IJ")) { 2 } else { 1 };
                if let Err(e) = timed_deadline(ctx, timeout_at) {
                    return Some(Err(e));
                }
            }

            let permits = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_PERMITS).copied().unwrap_or(0) as i32,
                _ => 0,
            };

            let mut permits = permits;
            if permits < requested {
                // Timed tryAcquire and the blocking acquire forms
                // wait for a release; plain tryAcquire does not.
                let timed = ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"));
                if ctx.method == "tryAcquire" && !timed {
                    return Some(ctx.ok_bool(false));
                }
                let deadline = if timed {
                    let timeout_at = if ctx.sig.is_some_and(|sig| sig.starts_with("(IJ")) { 2 } else { 1 };
                    match timed_deadline(ctx, timeout_at) {
                        Ok(deadline) => deadline,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    None
                };
                let uninterruptible = ctx.method == "acquireUninterruptibly";
                let mut interrupted = false;
                loop {
                    permits = field_u32(ctx.vm, this_id, crate::vm::FIELD_PERMITS) as i32;
                    if permits >= requested {
                        break;
                    }
                    match poll_wait(ctx, deadline) {
                        Ok(true) => {}
                        Ok(false) => return Some(ctx.ok_bool(false)),
                        Err(_) if uninterruptible => interrupted = true,
                        Err(e) => return Some(Err(e)),
                    }
                }
                if interrupted {
                    let thread_id = ctx.vm.current_thread_object();
                    ctx.vm.interrupt_thread(thread_id);
                }
            }

            set_field(ctx.vm, this_id, crate::vm::FIELD_PERMITS, (permits - requested) as u32);

            if ctx.method == "tryAcquire" {
                Some(ctx.ok_bool(true))
            } else {
                Some(Ok(None))
            }
        }

        ("java/util/concurrent/Semaphore", "release") => {
            let this_id = ctx.this();
            let released = if ctx.args.len() > 1 { ctx.arg_i32(1) } else { 1 };
            if released < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let permits = fields.get(crate::vm::FIELD_PERMITS).copied().unwrap_or(0) as i32;
                fields.insert(crate::vm::FIELD_PERMITS.to_string(), permits.saturating_add(released) as u32);
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/Semaphore", "availablePermits") => {
            let this_id = ctx.this();
            let permits = field_u32(ctx.vm, this_id, crate::vm::FIELD_PERMITS);

            Some(Ok(Some(permits as u64)))
        }

        ("java/util/concurrent/Semaphore", "drainPermits") => {
            let this_id = ctx.this();
            let permits = match ctx.vm.heap.get_mut(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let permits = fields.get(crate::vm::FIELD_PERMITS).copied().unwrap_or(0) as i32;
                    fields.insert(crate::vm::FIELD_PERMITS.to_string(), 0);
                    permits
                }
                _ => 0,
            };

            Some(Ok(Some(permits as u32 as u64)))
        }

        ("java/util/concurrent/ArrayBlockingQueue", "<init>") => {
            let this_id = ctx.this();
            let capacity = if ctx.args.len() > 1 { ctx.arg_i32(1) } else { 0 };
            if capacity <= 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            set_field(ctx.vm, this_id, crate::vm::FIELD_CAPACITY, capacity as u32);

            if ctx.args.len() > 3 {
                let collection_id = ctx.arg(3);
                let elems = super::get_collection_items(ctx.vm, collection_id);
                if elems.len() > capacity as usize {
                    return Some(Err("java.lang.IllegalStateException: Queue full".to_string()));
                }

                for elem in elems {
                    if let Some(coll) = ctx.vm.heap.ensure_coll(this_id, CollKind::List) { coll.bump_version_append(); coll.elems.push(elem); }
                }
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/LinkedBlockingQueue", "<init>") => {
            let this_id = ctx.this();
            // No-arg and collection forms are unbounded; the int form
            // is a bounded capacity. A collection argument is an
            // instance, a capacity is a plain int in the same slot.
            let (capacity, collection_id) = if ctx.args.len() > 1 && ctx.sig.is_some_and(|sig| sig.contains("Collection")) {
                (i32::MAX, ctx.arg(1))
            } else if ctx.args.len() > 1 {
                (ctx.arg_i32(1), 0)
            } else {
                (i32::MAX, 0)
            };
            if capacity <= 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }
            set_field(ctx.vm, this_id, crate::vm::FIELD_CAPACITY, capacity as u32);
            if collection_id != 0 {
                for elem in super::get_collection_items(ctx.vm, collection_id) {
                    if elem == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    if let Some(coll) = ctx.vm.heap.ensure_coll(this_id, CollKind::List) { coll.bump_version_append(); coll.elems.push(elem); }
                }
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/SynchronousQueue", "<init>") => {
            let this_id = ctx.this();
            set_field(ctx.vm, this_id, crate::vm::FIELD_CAPACITY, 0);
            Some(Ok(None))
        }

        // SynchronousQueue handoff: one slot plus a waiting-taker
        // count. offer hands off only to a waiting taker, put
        // waits until its element is taken, take and timed poll
        // register as takers while they wait. Pool workers are
        // not guest takers, so an offer to a pool queue with no
        // guest taker still returns false.
        ("java/util/concurrent/SynchronousQueue", "offer")
        | ("java/util/concurrent/SynchronousQueue", crate::vm::METHOD_ADD)
        | ("java/util/concurrent/SynchronousQueue", crate::vm::METHOD_PUT) => {
            let this_id = ctx.this();
            let elem = ctx.arg(1);
            if elem == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let timed = ctx.method == "offer" && ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"));
            let deadline = if timed {
                match timed_deadline(ctx, 2) {
                    Ok(deadline) => deadline,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                None
            };
            if ctx.method != crate::vm::METHOD_PUT {
                loop {
                    let slot = field_u32(ctx.vm, this_id, "_sq_elem");
                    let takers = field_u32(ctx.vm, this_id, "_sq_takers");
                    if slot == 0 && takers > 0 {
                        set_field(ctx.vm, this_id, "_sq_elem", elem);
                        return Some(ctx.ok_bool(true));
                    }
                    if !timed {
                        if ctx.method == "offer" {
                            return Some(ctx.ok_bool(false));
                        }
                        return Some(Err("java.lang.IllegalStateException: Queue full".to_string()));
                    }
                    match poll_wait(ctx, deadline) {
                        Ok(true) => {}
                        Ok(false) => return Some(ctx.ok_bool(false)),
                        Err(e) => return Some(Err(e)),
                    }
                }
            }
            loop {
                if field_u32(ctx.vm, this_id, "_sq_elem") == 0 {
                    set_field(ctx.vm, this_id, "_sq_elem", elem);
                    break;
                }
                if let Err(e) = poll_wait(ctx, None) {
                    return Some(Err(e));
                }
            }
            while field_u32(ctx.vm, this_id, "_sq_elem") == elem {
                if let Err(e) = poll_wait(ctx, None) {
                    return Some(Err(e));
                }
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/SynchronousQueue", "poll")
        | ("java/util/concurrent/SynchronousQueue", "take") => {
            let this_id = ctx.this();
            let timed = ctx.method == "poll" && ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"));
            let deadline = if timed {
                match timed_deadline(ctx, 1) {
                    Ok(deadline) => deadline,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                None
            };
            if ctx.method == "poll" && !timed {
                let slot = field_u32(ctx.vm, this_id, "_sq_elem");
                if slot != 0 {
                    set_field(ctx.vm, this_id, "_sq_elem", 0);
                }
                return Some(Ok(Some(slot as u64)));
            }
            let takers = field_u32(ctx.vm, this_id, "_sq_takers");
            set_field(ctx.vm, this_id, "_sq_takers", takers + 1);
            let outcome = loop {
                let slot = field_u32(ctx.vm, this_id, "_sq_elem");
                if slot != 0 {
                    set_field(ctx.vm, this_id, "_sq_elem", 0);
                    break Ok(slot);
                }
                match poll_wait(ctx, deadline) {
                    Ok(true) => {}
                    Ok(false) => break Ok(0),
                    Err(e) => break Err(e),
                }
            };
            let takers = field_u32(ctx.vm, this_id, "_sq_takers");
            set_field(ctx.vm, this_id, "_sq_takers", takers.saturating_sub(1));
            match outcome {
                Ok(slot) => Some(Ok(Some(slot as u64))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/concurrent/SynchronousQueue", "peek") => Some(Ok(Some(0))),

        ("java/util/concurrent/SynchronousQueue", crate::vm::METHOD_SIZE)
        | ("java/util/concurrent/SynchronousQueue", "remainingCapacity")
        | ("java/util/concurrent/SynchronousQueue", "drainTo") => Some(Ok(Some(0))),

        ("java/util/concurrent/SynchronousQueue", crate::vm::METHOD_IS_EMPTY) => Some(ctx.ok_bool(true)),

        ("java/util/concurrent/SynchronousQueue", crate::vm::METHOD_CLEAR) => Some(Ok(None)),

        ("java/util/concurrent/SynchronousQueue", crate::vm::METHOD_REMOVE)
        | ("java/util/concurrent/SynchronousQueue", "contains") => Some(ctx.ok_bool(false)),

        ("java/util/concurrent/ArrayBlockingQueue", "offer")
        | ("java/util/concurrent/LinkedBlockingQueue", "offer")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", "offer")
        | ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_ADD)
        | ("java/util/concurrent/LinkedBlockingQueue", crate::vm::METHOD_ADD)
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", crate::vm::METHOD_ADD)
        | ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_PUT)
        | ("java/util/concurrent/LinkedBlockingQueue", crate::vm::METHOD_PUT)
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", crate::vm::METHOD_PUT) => {
            let this_id = ctx.this();
            let elem = ctx.arg(1);
            if elem == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            if ctx.method == "offer" && ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"))
                && let Err(e) = timed_deadline(ctx, 2) {
                return Some(Err(e));
            }

            let capacity = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_CAPACITY).copied().unwrap_or(0) as usize,
                _ => 0,
            };

            let mut size = ctx.vm.heap.coll(this_id).map(|coll| coll.elems.len()).unwrap_or(0);
            if size >= capacity {
                if ctx.method == crate::vm::METHOD_ADD {
                    return Some(Err("java.lang.IllegalStateException: Queue full".to_string()));
                }
                // put waits for space; timed offer waits until its
                // deadline and then returns false; plain offer
                // returns false at once.
                let timed = ctx.method == "offer" && ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"));
                if ctx.method == "offer" && !timed {
                    return Some(ctx.ok_bool(false));
                }
                let deadline = if timed {
                    match timed_deadline(ctx, 2) {
                        Ok(deadline) => deadline,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    None
                };
                loop {
                    size = ctx.vm.heap.coll(this_id).map(|coll| coll.elems.len()).unwrap_or(0);
                    if size < capacity {
                        break;
                    }
                    match poll_wait(ctx, deadline) {
                        Ok(true) => {}
                        Ok(false) => return Some(ctx.ok_bool(false)),
                        Err(e) => return Some(Err(e)),
                    }
                }
            }

            if let Some(coll) = ctx.vm.heap.ensure_coll(this_id, CollKind::List) { coll.bump_version_append(); coll.elems.push(elem); }
            if let Some((executor_id, pool)) = pool_for_queue(ctx.vm, this_id) {
                pool_enqueue_direct(ctx.vm, executor_id, &pool, elem);
            }
            if ctx.method == "offer" || ctx.method == crate::vm::METHOD_ADD {
                Some(ctx.ok_bool(true))
            } else {
                Some(Ok(None))
            }
        }

        ("java/util/concurrent/ArrayBlockingQueue", "poll")
        | ("java/util/concurrent/LinkedBlockingQueue", "poll")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", "poll")
        | ("java/util/concurrent/ArrayBlockingQueue", "take")
        | ("java/util/concurrent/LinkedBlockingQueue", "take")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", "take")
        | ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_REMOVE)
        | ("java/util/concurrent/LinkedBlockingQueue", crate::vm::METHOD_REMOVE)
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", crate::vm::METHOD_REMOVE)
        | ("java/util/concurrent/ArrayBlockingQueue", "peek")
        | ("java/util/concurrent/LinkedBlockingQueue", "peek")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", "peek")
        | ("java/util/concurrent/ArrayBlockingQueue", "element")
        | ("java/util/concurrent/LinkedBlockingQueue", "element")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", "element") => {
            let this_id = ctx.this();
            if ctx.method == "poll" && ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"))
                && let Err(e) = timed_deadline(ctx, 1) {
                return Some(Err(e));
            }
            // remove(Object) removes that element wherever it sits,
            // including from a pool queue it mirrors.
            if ctx.method == crate::vm::METHOD_REMOVE && ctx.args.len() > 1 {
                let elem = ctx.arg(1);
                let removed = match ctx.vm.heap.coll_mut(this_id) {
                    Some(coll) => match coll.elems.iter().position(|&id| id == elem) {
                        Some(pos) => {
                            coll.bump_version();
                            coll.elems.remove(pos);
                            true
                        }
                        None => false,
                    },
                    None => false,
                };
                if removed
                    && let Some((_, pool)) = pool_for_queue(ctx.vm, this_id)
                {
                    pool_dequeue_direct(&pool, elem);
                }
                return Some(ctx.ok_bool(removed));
            }

            let mut head = ctx.vm.heap.coll(this_id).and_then(|coll| coll.elems.first().copied()).unwrap_or(0);
            if head == 0 {
                // take waits for an element; timed poll waits
                // until its deadline and then returns null; plain
                // poll and peek return null at once.
                let timed = ctx.method == "poll" && ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"));
                if ctx.method != "take" && !timed {
                    return match ctx.method {
                        "poll" | "peek" => Some(Ok(Some(0))),
                        _ => Some(Err("java.util.NoSuchElementException".to_string())),
                    };
                }
                let deadline = if timed {
                    match timed_deadline(ctx, 1) {
                        Ok(deadline) => deadline,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    None
                };
                loop {
                    head = ctx.vm.heap.coll(this_id).and_then(|coll| coll.elems.first().copied()).unwrap_or(0);
                    if head != 0 {
                        break;
                    }
                    match poll_wait(ctx, deadline) {
                        Ok(true) => {}
                        Ok(false) => return Some(Ok(Some(0))),
                        Err(e) => return Some(Err(e)),
                    }
                }
            }

            if matches!(ctx.method, "poll" | "take" | crate::vm::METHOD_REMOVE) {
                if let Some(coll) = ctx.vm.heap.coll_mut(this_id) {
                    coll.bump_version();
                    coll.elems.remove(0);
                }
                if let Some((_, pool)) = pool_for_queue(ctx.vm, this_id) {
                    pool_dequeue_direct(&pool, head);
                }
            }

            Some(Ok(Some(head as u64)))
        }

        ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_SIZE)
        | ("java/util/concurrent/LinkedBlockingQueue", crate::vm::METHOD_SIZE)
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", crate::vm::METHOD_SIZE) => {
            let this_id = ctx.this();
            let size = ctx.vm.heap.coll(this_id).map(|coll| coll.elems.len()).unwrap_or(0);
            Some(Ok(Some(size as u64)))
        }

        ("java/util/concurrent/ArrayBlockingQueue", "remainingCapacity")
        | ("java/util/concurrent/LinkedBlockingQueue", "remainingCapacity")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", "remainingCapacity") => {
            let this_id = ctx.this();
            let capacity = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_CAPACITY).copied().unwrap_or(0) as usize,
                _ => 0,
            };

            let size = ctx.vm.heap.coll(this_id).map(|coll| coll.elems.len()).unwrap_or(0);
            Some(Ok(Some(capacity.saturating_sub(size) as u64)))
        }

        ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/concurrent/LinkedBlockingQueue", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", crate::vm::METHOD_IS_EMPTY) => {
            let this_id = ctx.this();
            let size = ctx.vm.heap.coll(this_id).map(|coll| coll.elems.len()).unwrap_or(0);
            Some(ctx.ok_bool(size == 0))
        }

        ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_CLEAR)
        | ("java/util/concurrent/LinkedBlockingQueue", crate::vm::METHOD_CLEAR)
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", crate::vm::METHOD_CLEAR) => {
            let this_id = ctx.this();
            let drained: Vec<u32> = ctx.vm.heap.coll(this_id).map(|coll| coll.elems.clone()).unwrap_or_default();
            if let Some(coll) = ctx.vm.heap.coll_mut(this_id) {
                coll.bump_version();
                coll.elems.clear();
            }
            if let Some((_, pool)) = pool_for_queue(ctx.vm, this_id) {
                for elem in drained {
                    pool_dequeue_direct(&pool, elem);
                }
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/ArrayBlockingQueue", "contains")
        | ("java/util/concurrent/LinkedBlockingQueue", "contains")
        | ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_ITERATOR)
        | ("java/util/concurrent/LinkedBlockingQueue", crate::vm::METHOD_ITERATOR) => {
            let this_id = ctx.this();
            if ctx.method == crate::vm::METHOD_ITERATOR {
                return Some(Ok(Some(super::snapshot_iterator(ctx.vm, this_id, 0))));
            }
            let elem = ctx.arg(1);
            let found = elem != 0 && queue_elems(ctx, this_id).iter().any(|&id| super::super::common::objects_equal(ctx.vm, id, elem));
            Some(ctx.ok_bool(found))
        }

        ("java/util/concurrent/ArrayBlockingQueue", "drainTo")
        | ("java/util/concurrent/LinkedBlockingQueue", "drainTo")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue", "drainTo") => {
            let this_id = ctx.this();
            let target_id = ctx.arg(1);
            if target_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            if target_id == this_id {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }
            let max = if ctx.args.len() > 2 { ctx.arg_i32(2).max(0) as usize } else { usize::MAX };
            let drained: Vec<u32> = ctx.vm.heap.coll(this_id).map(|coll| coll.elems.iter().take(max).copied().collect()).unwrap_or_default();
            if let Some(coll) = ctx.vm.heap.coll_mut(this_id) {
                coll.bump_version();
                coll.elems.drain(..drained.len());
            }
            if let Some(coll) = ctx.vm.heap.ensure_coll(target_id, CollKind::List) {
                coll.bump_version_append();
                coll.elems.extend(drained.iter().copied());
            }
            if let Some((_, pool)) = pool_for_queue(ctx.vm, this_id) {
                for elem in &drained {
                    pool_dequeue_direct(&pool, *elem);
                }
            }
            Some(Ok(Some(drained.len() as u64)))
        }


        // PriorityBlockingQueue: unbounded, elements kept sorted
        // so the head is always the least. Guest threads are
        // serialised by the interpreter lock; take waits by
        // polling with the lock released.
        ("java/util/concurrent/PriorityBlockingQueue", "<init>") => {
            let this_id = ctx.this();
            queue_store(ctx, this_id, &[]);
            set_field(ctx.vm, this_id, crate::vm::FIELD_CAPACITY, i32::MAX as u32);
            let mut comp_id = 0;
            let mut coll_id = 0;
            if ctx.sig.is_some_and(|sig| sig.contains("Comparator")) {
                comp_id = ctx.arg(ctx.args.len() - 1);
            }
            if ctx.sig.is_some_and(|sig| sig.contains("Collection") || sig.contains("PriorityQueue") || sig.contains("SortedSet")) {
                coll_id = ctx.arg(1);
                if coll_id == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }
                let inherited = field_u32(ctx.vm, coll_id, crate::vm::FIELD_COMPARATOR);
                if comp_id == 0 {
                    comp_id = inherited;
                }
            }
            if ctx.sig.is_some_and(|sig| sig.starts_with("(I")) && ctx.arg_i32(1) < 1 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }
            if comp_id != 0 {
                set_field(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR, comp_id);
            }
            if coll_id != 0 {
                let elems = super::get_collection_items(ctx.vm, coll_id);
                for elem in elems {
                    if elem == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    queue_push(ctx, this_id, elem);
                }
                if let Err(e) = super::sort_list(ctx.vm, this_id, comp_id) {
                    return Some(Err(e));
                }
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/PriorityBlockingQueue", "offer")
        | ("java/util/concurrent/PriorityBlockingQueue", crate::vm::METHOD_ADD)
        | ("java/util/concurrent/PriorityBlockingQueue", crate::vm::METHOD_PUT) => {
            let this_id = ctx.this();
            let elem = ctx.arg(1);
            if elem == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            if ctx.method == "offer" && ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"))
                && let Err(e) = timed_deadline(ctx, 2) {
                return Some(Err(e));
            }
            queue_push(ctx, this_id, elem);
            let comp_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR);
            if let Err(e) = super::sort_list(ctx.vm, this_id, comp_id) {
                return Some(Err(e));
            }
            if ctx.method == crate::vm::METHOD_PUT {
                Some(Ok(None))
            } else {
                Some(ctx.ok_bool(true))
            }
        }

        ("java/util/concurrent/PriorityBlockingQueue", "poll")
        | ("java/util/concurrent/PriorityBlockingQueue", "take")
        | ("java/util/concurrent/PriorityBlockingQueue", "peek")
        | ("java/util/concurrent/PriorityBlockingQueue", "element")
        | ("java/util/concurrent/PriorityBlockingQueue", crate::vm::METHOD_REMOVE) => {
            let this_id = ctx.this();
            if ctx.method == crate::vm::METHOD_REMOVE && ctx.args.len() > 1 {
                let elem = ctx.arg(1);
                let mut elems = queue_elems(ctx, this_id);
                let removed = match elems.iter().position(|&id| super::super::common::objects_equal(ctx.vm, id, elem)) {
                    Some(pos) => {
                        elems.remove(pos);
                        queue_store(ctx, this_id, &elems);
                        true
                    }
                    None => false,
                };
                return Some(ctx.ok_bool(removed));
            }
            let timed = ctx.method == "poll" && ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"));
            let deadline = if timed {
                match timed_deadline(ctx, 1) {
                    Ok(deadline) => deadline,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                None
            };
            loop {
                let head = queue_elems(ctx, this_id).first().copied().unwrap_or(0);
                if head != 0 {
                    if matches!(ctx.method, "poll" | "take" | crate::vm::METHOD_REMOVE) {
                        queue_pop_head(ctx, this_id);
                    }
                    return Some(Ok(Some(head as u64)));
                }
                if ctx.method != "take" && !timed {
                    return match ctx.method {
                        "poll" | "peek" => Some(Ok(Some(0))),
                        _ => Some(Err("java.util.NoSuchElementException".to_string())),
                    };
                }
                match poll_wait(ctx, deadline) {
                    Ok(true) => {}
                    Ok(false) => return Some(Ok(Some(0))),
                    Err(e) => return Some(Err(e)),
                }
            }
        }

        ("java/util/concurrent/PriorityBlockingQueue", crate::vm::METHOD_SIZE)
        | ("java/util/concurrent/PriorityBlockingQueue", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/concurrent/PriorityBlockingQueue", "remainingCapacity")
        | ("java/util/concurrent/PriorityBlockingQueue", crate::vm::METHOD_CLEAR)
        | ("java/util/concurrent/PriorityBlockingQueue", "contains")
        | ("java/util/concurrent/PriorityBlockingQueue", crate::vm::METHOD_ITERATOR)
        | ("java/util/concurrent/PriorityBlockingQueue", "comparator")
        | ("java/util/concurrent/PriorityBlockingQueue", "drainTo") => {
            let this_id = ctx.this();
            match ctx.method {
                crate::vm::METHOD_SIZE => Some(Ok(Some(queue_elems(ctx, this_id).len() as u64))),
                crate::vm::METHOD_IS_EMPTY => Some(ctx.ok_bool(queue_elems(ctx, this_id).is_empty())),
                "remainingCapacity" => Some(Ok(Some(i32::MAX as u64))),
                crate::vm::METHOD_CLEAR => {
                    queue_store(ctx, this_id, &[]);
                    Some(Ok(None))
                }
                "contains" => {
                    let elem = ctx.arg(1);
                    let found = elem != 0 && queue_elems(ctx, this_id).iter().any(|&id| super::super::common::objects_equal(ctx.vm, id, elem));
                    Some(ctx.ok_bool(found))
                }
                crate::vm::METHOD_ITERATOR => Some(Ok(Some(super::snapshot_iterator(ctx.vm, this_id, 0)))),
                "comparator" => Some(Ok(Some(field_u32(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR) as u64))),
                _ => {
                    let target_id = ctx.arg(1);
                    if target_id == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    if target_id == this_id {
                        return Some(Err("java.lang.IllegalArgumentException".to_string()));
                    }
                    let max = if ctx.args.len() > 2 { ctx.arg_i32(2).max(0) as usize } else { usize::MAX };
                    let elems = queue_elems(ctx, this_id);
                    let drained: Vec<u32> = elems.iter().take(max).copied().collect();
                    queue_store(ctx, this_id, &elems[drained.len().min(elems.len())..]);
                    for elem in &drained {
                        queue_push(ctx, target_id, *elem);
                    }
                    Some(Ok(Some(drained.len() as u64)))
                }
            }
        }

        // DelayQueue: head is the element with the least remaining
        // delay; poll returns it only once expired, peek returns
        // it regardless, take waits for expiry.
        ("java/util/concurrent/DelayQueue", "<init>") => {
            let this_id = ctx.this();
            queue_store(ctx, this_id, &[]);
            set_field(ctx.vm, this_id, crate::vm::FIELD_CAPACITY, i32::MAX as u32);
            if ctx.args.len() > 1 {
                let coll_id = ctx.arg(1);
                if coll_id == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }
                for elem in super::get_collection_items(ctx.vm, coll_id) {
                    if elem == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    queue_push(ctx, this_id, elem);
                }
                if let Err(e) = sort_delay_queue(ctx, this_id) {
                    return Some(Err(e));
                }
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/DelayQueue", "offer")
        | ("java/util/concurrent/DelayQueue", crate::vm::METHOD_ADD)
        | ("java/util/concurrent/DelayQueue", crate::vm::METHOD_PUT) => {
            let this_id = ctx.this();
            let elem = ctx.arg(1);
            if elem == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            if ctx.method == "offer" && ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"))
                && let Err(e) = timed_deadline(ctx, 2) {
                return Some(Err(e));
            }
            if let Err(e) = delayed_remaining_nanos(ctx, elem) {
                return Some(Err(e));
            }
            queue_push(ctx, this_id, elem);
            if let Err(e) = sort_delay_queue(ctx, this_id) {
                return Some(Err(e));
            }
            if ctx.method == crate::vm::METHOD_PUT {
                Some(Ok(None))
            } else {
                Some(ctx.ok_bool(true))
            }
        }

        ("java/util/concurrent/DelayQueue", "poll")
        | ("java/util/concurrent/DelayQueue", "take")
        | ("java/util/concurrent/DelayQueue", "peek")
        | ("java/util/concurrent/DelayQueue", "element")
        | ("java/util/concurrent/DelayQueue", crate::vm::METHOD_REMOVE) => {
            let this_id = ctx.this();
            if ctx.method == crate::vm::METHOD_REMOVE && ctx.args.len() > 1 {
                let elem = ctx.arg(1);
                let mut elems = queue_elems(ctx, this_id);
                let removed = match elems.iter().position(|&id| super::super::common::objects_equal(ctx.vm, id, elem)) {
                    Some(pos) => {
                        elems.remove(pos);
                        queue_store(ctx, this_id, &elems);
                        true
                    }
                    None => false,
                };
                return Some(ctx.ok_bool(removed));
            }
            let timed = ctx.method == "poll" && ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"));
            let deadline = if timed {
                match timed_deadline(ctx, 1) {
                    Ok(deadline) => deadline,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                None
            };
            loop {
                if let Err(e) = sort_delay_queue(ctx, this_id) {
                    return Some(Err(e));
                }
                let head = queue_elems(ctx, this_id).first().copied().unwrap_or(0);
                if head == 0 {
                    if ctx.method != "take" && !timed {
                        return match ctx.method {
                            "poll" | "peek" => Some(Ok(Some(0))),
                            _ => Some(Err("java.util.NoSuchElementException".to_string())),
                        };
                    }
                } else if matches!(ctx.method, "peek" | "element") {
                    return Some(Ok(Some(head as u64)));
                } else {
                    match delayed_remaining_nanos(ctx, head) {
                        Ok(remaining) if remaining <= 0 => {
                            queue_pop_head(ctx, this_id);
                            return Some(Ok(Some(head as u64)));
                        }
                        Ok(_) if ctx.method == "poll" && !timed => return Some(Ok(Some(0))),
                        Ok(_) => {}
                        Err(e) => return Some(Err(e)),
                    }
                }
                match poll_wait(ctx, deadline) {
                    Ok(true) => {}
                    Ok(false) => return Some(Ok(Some(0))),
                    Err(e) => return Some(Err(e)),
                }
            }
        }

        ("java/util/concurrent/DelayQueue", crate::vm::METHOD_SIZE)
        | ("java/util/concurrent/DelayQueue", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/concurrent/DelayQueue", "remainingCapacity")
        | ("java/util/concurrent/DelayQueue", crate::vm::METHOD_CLEAR)
        | ("java/util/concurrent/DelayQueue", "contains")
        | ("java/util/concurrent/DelayQueue", crate::vm::METHOD_ITERATOR)
        | ("java/util/concurrent/DelayQueue", "drainTo") => {
            let this_id = ctx.this();
            match ctx.method {
                crate::vm::METHOD_SIZE => Some(Ok(Some(queue_elems(ctx, this_id).len() as u64))),
                crate::vm::METHOD_IS_EMPTY => Some(ctx.ok_bool(queue_elems(ctx, this_id).is_empty())),
                "remainingCapacity" => Some(Ok(Some(i32::MAX as u64))),
                crate::vm::METHOD_CLEAR => {
                    queue_store(ctx, this_id, &[]);
                    Some(Ok(None))
                }
                "contains" => {
                    let elem = ctx.arg(1);
                    Some(ctx.ok_bool(elem != 0 && queue_elems(ctx, this_id).iter().any(|&id| super::super::common::objects_equal(ctx.vm, id, elem))))
                }
                crate::vm::METHOD_ITERATOR => Some(Ok(Some(super::snapshot_iterator(ctx.vm, this_id, 0)))),
                _ => {
                    let target_id = ctx.arg(1);
                    if target_id == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    if target_id == this_id {
                        return Some(Err("java.lang.IllegalArgumentException".to_string()));
                    }
                    let max = if ctx.args.len() > 2 { ctx.arg_i32(2).max(0) as usize } else { usize::MAX };
                    if let Err(e) = sort_delay_queue(ctx, this_id) {
                        return Some(Err(e));
                    }
                    let mut drained = Vec::new();
                    while drained.len() < max {
                        let head = queue_elems(ctx, this_id).first().copied().unwrap_or(0);
                        if head == 0 {
                            break;
                        }
                        match delayed_remaining_nanos(ctx, head) {
                            Ok(remaining) if remaining <= 0 => {
                                queue_pop_head(ctx, this_id);
                                drained.push(head);
                            }
                            Ok(_) => break,
                            Err(e) => return Some(Err(e)),
                        }
                    }
                    for elem in &drained {
                        queue_push(ctx, target_id, *elem);
                    }
                    Some(Ok(Some(drained.len() as u64)))
                }
            }
        }

        // CopyOnWriteArrayList: list state on the receiver, and a
        // snapshot iterator, so an iterator never sees a later add
        // and its remove is unsupported. List and Collection
        // identities reach the same state through the util arms.
        ("java/util/concurrent/CopyOnWriteArrayList", "<init>") => {
            let this_id = ctx.this();
            queue_store(ctx, this_id, &[]);
            if ctx.args.len() > 1 {
                let source_id = ctx.arg(1);
                if source_id == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }
                let elems = super::get_collection_items(ctx.vm, source_id);
                queue_store(ctx, this_id, &elems);
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/CopyOnWriteArrayList", crate::vm::METHOD_ADD)
        | ("java/util/concurrent/CopyOnWriteArrayList", "addIfAbsent")
        | ("java/util/concurrent/CopyOnWriteArrayList", "addAll")
        | ("java/util/concurrent/CopyOnWriteArrayList", "addAllAbsent") => {
            let this_id = ctx.this();
            let mut elems = queue_elems(ctx, this_id);
            if ctx.method == "addAll" || ctx.method == "addAllAbsent" {
                let (index, coll_id) = if ctx.args.len() > 2 { (ctx.arg_i32(1), ctx.arg(2)) } else { (elems.len() as i32, ctx.arg(1)) };
                if coll_id == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }
                if index < 0 || index as usize > elems.len() {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }
                let incoming = super::get_collection_items(ctx.vm, coll_id);
                let mut added = 0usize;
                for (offset, elem) in incoming.into_iter().enumerate() {
                    if ctx.method == "addAllAbsent" && elems.iter().any(|&id| super::super::common::objects_equal(ctx.vm, id, elem)) {
                        continue;
                    }
                    elems.insert(index as usize + added + if ctx.method == "addAll" { offset - added } else { 0 }, elem);
                    added += 1;
                }
                queue_store(ctx, this_id, &elems);
                if ctx.method == "addAllAbsent" {
                    return Some(Ok(Some(added as u64)));
                }
                return Some(ctx.ok_bool(added > 0));
            }
            if ctx.args.len() > 2 {
                let index = ctx.arg_i32(1);
                if index < 0 || index as usize > elems.len() {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }
                elems.insert(index as usize, ctx.arg(2));
                queue_store(ctx, this_id, &elems);
                return Some(Ok(None));
            }
            let elem = ctx.arg(1);
            if ctx.method == "addIfAbsent" && elems.iter().any(|&id| super::super::common::objects_equal(ctx.vm, id, elem)) {
                return Some(ctx.ok_bool(false));
            }
            elems.push(elem);
            queue_store(ctx, this_id, &elems);
            Some(ctx.ok_bool(true))
        }

        ("java/util/concurrent/CopyOnWriteArrayList", crate::vm::METHOD_GET)
        | ("java/util/concurrent/CopyOnWriteArrayList", "set")
        | ("java/util/concurrent/CopyOnWriteArrayList", crate::vm::METHOD_REMOVE)
        | ("java/util/concurrent/CopyOnWriteArrayList", crate::vm::METHOD_SIZE)
        | ("java/util/concurrent/CopyOnWriteArrayList", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/concurrent/CopyOnWriteArrayList", "contains")
        | ("java/util/concurrent/CopyOnWriteArrayList", "indexOf")
        | ("java/util/concurrent/CopyOnWriteArrayList", "lastIndexOf")
        | ("java/util/concurrent/CopyOnWriteArrayList", crate::vm::METHOD_CLEAR)
        | ("java/util/concurrent/CopyOnWriteArrayList", crate::vm::METHOD_ITERATOR)
        | ("java/util/concurrent/CopyOnWriteArrayList", "listIterator") => {
            let this_id = ctx.this();
            let mut elems = queue_elems(ctx, this_id);
            match ctx.method {
                crate::vm::METHOD_SIZE => Some(Ok(Some(elems.len() as u64))),
                crate::vm::METHOD_IS_EMPTY => Some(ctx.ok_bool(elems.is_empty())),
                crate::vm::METHOD_CLEAR => {
                    queue_store(ctx, this_id, &[]);
                    Some(Ok(None))
                }
                crate::vm::METHOD_ITERATOR | "listIterator" => {
                    let start = if ctx.args.len() > 1 { ctx.arg(1) } else { 0 };
                    if start as usize > elems.len() {
                        return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                    }
                    Some(Ok(Some(super::snapshot_iterator(ctx.vm, this_id, start))))
                }
                "contains" | "indexOf" | "lastIndexOf" => {
                    let elem = ctx.arg(1);
                    let from = if ctx.args.len() > 2 { ctx.arg_i32(2) } else if ctx.method == "lastIndexOf" { elems.len() as i32 - 1 } else { 0 };
                    let found = if ctx.method == "lastIndexOf" {
                        (0..=from.min(elems.len() as i32 - 1)).rev().find(|&i| i >= 0 && super::super::common::objects_equal(ctx.vm, elems[i as usize], elem))
                    } else {
                        (from.max(0)..elems.len() as i32).find(|&i| super::super::common::objects_equal(ctx.vm, elems[i as usize], elem))
                    };
                    if ctx.method == "contains" {
                        Some(ctx.ok_bool(found.is_some()))
                    } else {
                        Some(Ok(Some(found.unwrap_or(-1) as u32 as u64)))
                    }
                }
                crate::vm::METHOD_REMOVE if ctx.sig.is_some_and(|sig| sig.contains("Object")) => {
                    let elem = ctx.arg(1);
                    match elems.iter().position(|&id| super::super::common::objects_equal(ctx.vm, id, elem)) {
                        Some(pos) => {
                            elems.remove(pos);
                            queue_store(ctx, this_id, &elems);
                            Some(ctx.ok_bool(true))
                        }
                        None => Some(ctx.ok_bool(false)),
                    }
                }
                _ => {
                    let index = ctx.arg_i32(1);
                    if index < 0 || index as usize >= elems.len() {
                        return Some(Err(format!("java.lang.IndexOutOfBoundsException: Index {} out of bounds for length {}", index, elems.len())));
                    }
                    let old = elems[index as usize];
                    if ctx.method == "set" {
                        elems[index as usize] = ctx.arg(2);
                        queue_store(ctx, this_id, &elems);
                    } else if ctx.method == crate::vm::METHOD_REMOVE {
                        elems.remove(index as usize);
                        queue_store(ctx, this_id, &elems);
                    }
                    Some(Ok(Some(old as u64)))
                }
            }
        }

// CopyOnWriteArraySet: same snapshot state as the list,
        // set semantics: add dedupes by guest equals.
        ("java/util/concurrent/CopyOnWriteArraySet", "<init>") => {
            let this_id = ctx.this();
            let mut elems: Vec<u32> = Vec::new();
            if ctx.args.len() > 1 {
                let source_id = ctx.arg(1);
                if source_id == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }
                for elem in super::get_collection_items(ctx.vm, source_id) {
                    if !elems.iter().any(|&id| super::super::common::objects_equal(ctx.vm, id, elem)) {
                        elems.push(elem);
                    }
                }
            }
            queue_store(ctx, this_id, &elems);
            Some(Ok(None))
        }

        ("java/util/concurrent/CopyOnWriteArraySet", crate::vm::METHOD_ADD)
        | ("java/util/concurrent/CopyOnWriteArraySet", "addAll") => {
            let this_id = ctx.this();
            let mut elems = queue_elems(ctx, this_id);
            let incoming = if ctx.method == "addAll" {
                if ctx.arg(1) == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }
                super::get_collection_items(ctx.vm, ctx.arg(1))
            } else {
                vec![ctx.arg(1)]
            };
            let mut added = false;
            for elem in incoming {
                if !elems.iter().any(|&id| super::super::common::objects_equal(ctx.vm, id, elem)) {
                    elems.push(elem);
                    added = true;
                }
            }
            queue_store(ctx, this_id, &elems);
            Some(ctx.ok_bool(added))
        }

        ("java/util/concurrent/CopyOnWriteArraySet", crate::vm::METHOD_REMOVE)
        | ("java/util/concurrent/CopyOnWriteArraySet", "removeAll")
        | ("java/util/concurrent/CopyOnWriteArraySet", "retainAll")
        | ("java/util/concurrent/CopyOnWriteArraySet", "contains")
        | ("java/util/concurrent/CopyOnWriteArraySet", "containsAll")
        | ("java/util/concurrent/CopyOnWriteArraySet", crate::vm::METHOD_SIZE)
        | ("java/util/concurrent/CopyOnWriteArraySet", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/concurrent/CopyOnWriteArraySet", crate::vm::METHOD_CLEAR)
        | ("java/util/concurrent/CopyOnWriteArraySet", crate::vm::METHOD_ITERATOR) => {
            let this_id = ctx.this();
            let mut elems = queue_elems(ctx, this_id);
            match ctx.method {
                crate::vm::METHOD_SIZE => Some(Ok(Some(elems.len() as u64))),
                crate::vm::METHOD_IS_EMPTY => Some(ctx.ok_bool(elems.is_empty())),
                crate::vm::METHOD_CLEAR => {
                    queue_store(ctx, this_id, &[]);
                    Some(Ok(None))
                }
                crate::vm::METHOD_ITERATOR => Some(Ok(Some(super::snapshot_iterator(ctx.vm, this_id, 0)))),
                "contains" => {
                    let elem = ctx.arg(1);
                    Some(ctx.ok_bool(elems.iter().any(|&id| super::super::common::objects_equal(ctx.vm, id, elem))))
                }
                "containsAll" => {
                    if ctx.arg(1) == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    let incoming = super::get_collection_items(ctx.vm, ctx.arg(1));
                    Some(ctx.ok_bool(incoming.iter().all(|&elem| elems.iter().any(|&id| super::super::common::objects_equal(ctx.vm, id, elem)))))
                }
                _ => {
                    if ctx.method != crate::vm::METHOD_REMOVE && ctx.arg(1) == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    let targets = if ctx.method == crate::vm::METHOD_REMOVE {
                        vec![ctx.arg(1)]
                    } else {
                        super::get_collection_items(ctx.vm, ctx.arg(1))
                    };
                    let before = elems.len();
                    elems.retain(|&id| {
                        let hit = targets.iter().any(|&t| super::super::common::objects_equal(ctx.vm, id, t));
                        if ctx.method == "retainAll" { hit } else { !hit }
                    });
                    let changed = elems.len() != before;
                    queue_store(ctx, this_id, &elems);
                    Some(ctx.ok_bool(changed))
                }
            }
        }

        ("java/util/concurrent/atomic/AtomicInteger", "<init>")
        | ("java/util/concurrent/atomic/AtomicInteger", crate::vm::METHOD_GET)
        | ("java/util/concurrent/atomic/AtomicInteger", "intValue")
        | ("java/util/concurrent/atomic/AtomicInteger", "longValue")
        | ("java/util/concurrent/atomic/AtomicInteger", "set")
        | ("java/util/concurrent/atomic/AtomicInteger", "lazySet")
        | ("java/util/concurrent/atomic/AtomicInteger", "getAndSet")
        | ("java/util/concurrent/atomic/AtomicInteger", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicInteger", "weakCompareAndSet")
        | ("java/util/concurrent/atomic/AtomicInteger", "getAndIncrement")
        | ("java/util/concurrent/atomic/AtomicInteger", "getAndDecrement")
        | ("java/util/concurrent/atomic/AtomicInteger", "getAndAdd")
        | ("java/util/concurrent/atomic/AtomicInteger", "incrementAndGet")
        | ("java/util/concurrent/atomic/AtomicInteger", "decrementAndGet")
        | ("java/util/concurrent/atomic/AtomicInteger", "addAndGet")
        | ("java/util/concurrent/atomic/AtomicInteger", "compareAndExchange")
        | ("java/util/concurrent/atomic/AtomicInteger", "weakCompareAndExchange")
        | ("java/util/concurrent/atomic/AtomicInteger", "getAndUpdate")
        | ("java/util/concurrent/atomic/AtomicInteger", "updateAndGet")
        | ("java/util/concurrent/atomic/AtomicInteger", "getAndAccumulate")
        | ("java/util/concurrent/atomic/AtomicInteger", "accumulateAndGet")
        | ("java/util/concurrent/atomic/AtomicInteger", "floatValue")
        | ("java/util/concurrent/atomic/AtomicInteger", "doubleValue")
        | ("java/util/concurrent/atomic/AtomicInteger", crate::vm::METHOD_TO_STRING)
        | ("java/util/concurrent/atomic/AtomicBoolean", "<init>")
        | ("java/util/concurrent/atomic/AtomicBoolean", crate::vm::METHOD_GET)
        | ("java/util/concurrent/atomic/AtomicBoolean", "set")
        | ("java/util/concurrent/atomic/AtomicBoolean", "lazySet")
        | ("java/util/concurrent/atomic/AtomicBoolean", "getAndSet")
        | ("java/util/concurrent/atomic/AtomicBoolean", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicBoolean", "weakCompareAndSet")
        | ("java/util/concurrent/atomic/AtomicBoolean", "compareAndExchange")
        | ("java/util/concurrent/atomic/AtomicBoolean", "weakCompareAndExchange")
        | ("java/util/concurrent/atomic/AtomicBoolean", crate::vm::METHOD_TO_STRING)
        | ("java/util/concurrent/atomic/AtomicLong", "<init>")
        | ("java/util/concurrent/atomic/AtomicLong", crate::vm::METHOD_GET)
        | ("java/util/concurrent/atomic/AtomicLong", "longValue")
        | ("java/util/concurrent/atomic/AtomicLong", "set")
        | ("java/util/concurrent/atomic/AtomicLong", "lazySet")
        | ("java/util/concurrent/atomic/AtomicLong", "getAndSet")
        | ("java/util/concurrent/atomic/AtomicLong", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicLong", "weakCompareAndSet")
        | ("java/util/concurrent/atomic/AtomicLong", "getAndIncrement")
        | ("java/util/concurrent/atomic/AtomicLong", "getAndDecrement")
        | ("java/util/concurrent/atomic/AtomicLong", "getAndAdd")
        | ("java/util/concurrent/atomic/AtomicLong", "incrementAndGet")
        | ("java/util/concurrent/atomic/AtomicLong", "decrementAndGet")
        | ("java/util/concurrent/atomic/AtomicLong", "addAndGet")
        | ("java/util/concurrent/atomic/AtomicLong", "compareAndExchange")
        | ("java/util/concurrent/atomic/AtomicLong", "weakCompareAndExchange")
        | ("java/util/concurrent/atomic/AtomicLong", "getAndUpdate")
        | ("java/util/concurrent/atomic/AtomicLong", "updateAndGet")
        | ("java/util/concurrent/atomic/AtomicLong", "getAndAccumulate")
        | ("java/util/concurrent/atomic/AtomicLong", "accumulateAndGet")
        | ("java/util/concurrent/atomic/AtomicLong", "intValue")
        | ("java/util/concurrent/atomic/AtomicLong", "floatValue")
        | ("java/util/concurrent/atomic/AtomicLong", "doubleValue")
        | ("java/util/concurrent/atomic/AtomicLong", crate::vm::METHOD_TO_STRING) => atomic_invoke(ctx),

        ("java/util/concurrent/atomic/AtomicLongArray", "<init>")
        | ("java/util/concurrent/atomic/AtomicLongArray", "length")
        | ("java/util/concurrent/atomic/AtomicLongArray", "get")
        | ("java/util/concurrent/atomic/AtomicLongArray", "set")
        | ("java/util/concurrent/atomic/AtomicLongArray", "lazySet")
        | ("java/util/concurrent/atomic/AtomicLongArray", "getAndSet")
        | ("java/util/concurrent/atomic/AtomicLongArray", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicLongArray", "weakCompareAndSet")
        | ("java/util/concurrent/atomic/AtomicLongArray", "compareAndExchange")
        | ("java/util/concurrent/atomic/AtomicLongArray", "weakCompareAndExchange")
        | ("java/util/concurrent/atomic/AtomicLongArray", "getAndIncrement")
        | ("java/util/concurrent/atomic/AtomicLongArray", "getAndDecrement")
        | ("java/util/concurrent/atomic/AtomicLongArray", "getAndAdd")
        | ("java/util/concurrent/atomic/AtomicLongArray", "incrementAndGet")
        | ("java/util/concurrent/atomic/AtomicLongArray", "decrementAndGet")
        | ("java/util/concurrent/atomic/AtomicLongArray", "addAndGet")
        | ("java/util/concurrent/atomic/AtomicLongArray", "getAndUpdate")
        | ("java/util/concurrent/atomic/AtomicLongArray", "updateAndGet")
        | ("java/util/concurrent/atomic/AtomicLongArray", "getAndAccumulate")
        | ("java/util/concurrent/atomic/AtomicLongArray", "accumulateAndGet")
        | ("java/util/concurrent/atomic/AtomicLongArray", "toString")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "<init>")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "length")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "get")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "set")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "lazySet")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "getAndSet")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "weakCompareAndSet")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "compareAndExchange")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "weakCompareAndExchange")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "getAndIncrement")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "getAndDecrement")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "getAndAdd")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "incrementAndGet")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "decrementAndGet")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "addAndGet")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "getAndUpdate")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "updateAndGet")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "getAndAccumulate")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "accumulateAndGet")
        | ("java/util/concurrent/atomic/AtomicIntegerArray", "toString")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "<init>")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "length")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "get")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "set")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "lazySet")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "getAndSet")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "weakCompareAndSet")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "compareAndExchange")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "weakCompareAndExchange")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "getAndIncrement")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "getAndDecrement")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "getAndAdd")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "incrementAndGet")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "decrementAndGet")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "addAndGet")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "getAndUpdate")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "updateAndGet")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "getAndAccumulate")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "accumulateAndGet")
        | ("java/util/concurrent/atomic/AtomicReferenceArray", "toString") => atomic_array_invoke(ctx),

        ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "newUpdater")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "get")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "set")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "lazySet")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "getAndSet")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "weakCompareAndSet")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "compareAndExchange")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "weakCompareAndExchange")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "getAndIncrement")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "getAndDecrement")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "getAndAdd")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "incrementAndGet")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "decrementAndGet")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "addAndGet")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "getAndUpdate")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "updateAndGet")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "getAndAccumulate")
        | ("java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "accumulateAndGet")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "newUpdater")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "get")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "set")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "lazySet")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "getAndSet")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "weakCompareAndSet")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "compareAndExchange")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "weakCompareAndExchange")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "getAndIncrement")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "getAndDecrement")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "getAndAdd")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "incrementAndGet")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "decrementAndGet")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "addAndGet")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "getAndUpdate")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "updateAndGet")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "getAndAccumulate")
        | ("java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "accumulateAndGet")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "newUpdater")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "get")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "set")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "lazySet")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "getAndSet")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "weakCompareAndSet")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "compareAndExchange")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "weakCompareAndExchange")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "getAndIncrement")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "getAndDecrement")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "getAndAdd")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "incrementAndGet")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "decrementAndGet")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "addAndGet")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "getAndUpdate")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "updateAndGet")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "getAndAccumulate")
        | ("java/util/concurrent/atomic/AtomicLongFieldUpdater", "accumulateAndGet") => updater_invoke(ctx),

        // AtomicReference
        ("java/util/concurrent/atomic/AtomicReference", "<init>") => {
            let this_id = ctx.this();
            let initial = if ctx.args.len() > 1 { ctx.arg(1) } else { 0 };
            set_field(ctx.vm, this_id, crate::vm::FIELD_VALUE, initial);

            Some(Ok(None))
        }

        ("java/util/concurrent/atomic/AtomicReference", crate::vm::METHOD_GET) => Some(atomic_reference_get(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/util/concurrent/atomic/AtomicReference", "set")
        | ("java/util/concurrent/atomic/AtomicReference", "lazySet") => {
            let this_id = ctx.this();
            let val_id = ctx.arg(1);
            set_field(ctx.vm, this_id, crate::vm::FIELD_VALUE, val_id);

            Some(Ok(None))
        }

        ("java/util/concurrent/atomic/AtomicReference", "getAndSet") => {
            let this_id = ctx.this();
            let new_val = ctx.arg(1);
            let mut old_val = 0;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                old_val = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), new_val);
            }

            Some(Ok(Some(old_val as u64)))
        }

        ("java/util/concurrent/atomic/AtomicReference", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicReference", "weakCompareAndSet") => {
            Some(atomic_reference_compare_and_set(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state))
        }


        ("java/util/concurrent/atomic/AtomicReference", "compareAndExchange")
        | ("java/util/concurrent/atomic/AtomicReference", "weakCompareAndExchange")
        | ("java/util/concurrent/atomic/AtomicReference", "getAndUpdate")
        | ("java/util/concurrent/atomic/AtomicReference", "updateAndGet")
        | ("java/util/concurrent/atomic/AtomicReference", "getAndAccumulate")
        | ("java/util/concurrent/atomic/AtomicReference", "accumulateAndGet") => {
            let this_id = ctx.this();
            let old_val = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE);
            let new_val = match ctx.method {
                "compareAndExchange" | "weakCompareAndExchange" => {
                    if old_val == ctx.arg(1) { ctx.arg(2) } else { old_val }
                }
                "getAndUpdate" | "updateAndGet" => {
                    let func_id = ctx.arg(1);
                    if func_id == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    match invoke_instance_method(ctx.vm, func_id, "apply", &[old_val]) {
                        Ok(value) => value as u32,
                        Err(e) => return Some(Err(e)),
                    }
                }
                _ => {
                    let func_id = ctx.arg(2);
                    if func_id == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    match invoke_instance_method(ctx.vm, func_id, "apply", &[old_val, ctx.arg(1)]) {
                        Ok(value) => value as u32,
                        Err(e) => return Some(Err(e)),
                    }
                }
            };
            set_field(ctx.vm, this_id, crate::vm::FIELD_VALUE, new_val);
            Some(Ok(Some(if ctx.method.starts_with("getAnd") || ctx.method.contains("Exchange") { old_val } else { new_val } as u64)))
        }

        // LongAdder and LongAccumulator keep one wide value in the
        // AtomicLong field shape. Striping is a contention
        // optimisation with no observable difference under the
        // interpreter lock, so the sum is the value.
        ("java/util/concurrent/atomic/LongAdder", "<init>")
        | ("java/util/concurrent/atomic/LongAdder", "add")
        | ("java/util/concurrent/atomic/LongAdder", "increment")
        | ("java/util/concurrent/atomic/LongAdder", "decrement")
        | ("java/util/concurrent/atomic/LongAdder", "sum")
        | ("java/util/concurrent/atomic/LongAdder", "sumThenReset")
        | ("java/util/concurrent/atomic/LongAdder", "reset")
        | ("java/util/concurrent/atomic/LongAdder", "longValue")
        | ("java/util/concurrent/atomic/LongAdder", "intValue")
        | ("java/util/concurrent/atomic/LongAdder", "floatValue")
        | ("java/util/concurrent/atomic/LongAdder", "doubleValue")
        | ("java/util/concurrent/atomic/LongAdder", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let current = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE) as u64
                | ((field_u32(ctx.vm, this_id, "value_hi") as u64) << 32);
            let store = |ctx: &mut NativeCall, value: u64| {
                set_field(ctx.vm, this_id, crate::vm::FIELD_VALUE, value as u32);
                set_field(ctx.vm, this_id, "value_hi", (value >> 32) as u32);
            };
            match ctx.method {
                "<init>" => {
                    store(ctx, 0);
                    Some(Ok(None))
                }
                "add" => {
                    store(ctx, current.wrapping_add(ctx.arg_u64(1)));
                    Some(Ok(None))
                }
                "increment" => {
                    store(ctx, current.wrapping_add(1));
                    Some(Ok(None))
                }
                "decrement" => {
                    store(ctx, current.wrapping_sub(1));
                    Some(Ok(None))
                }
                "reset" => {
                    store(ctx, 0);
                    Some(Ok(None))
                }
                "sumThenReset" => {
                    store(ctx, 0);
                    Some(Ok(Some(current)))
                }
                "intValue" => Some(Ok(Some(current as u32 as i32 as i64 as u64))),
                "floatValue" => Some(ctx.ok_val((current as i64 as f32).to_bits() as u64)),
                "doubleValue" => Some(ctx.ok_val((current as i64 as f64).to_bits())),
                crate::vm::METHOD_TO_STRING => Some(ctx.ok_string(&(current as i64).to_string())),
                _ => Some(Ok(Some(current))),
            }
        }

        ("java/util/concurrent/atomic/LongAccumulator", "<init>")
        | ("java/util/concurrent/atomic/LongAccumulator", "accumulate")
        | ("java/util/concurrent/atomic/LongAccumulator", crate::vm::METHOD_GET)
        | ("java/util/concurrent/atomic/LongAccumulator", "reset")
        | ("java/util/concurrent/atomic/LongAccumulator", "getThenReset")
        | ("java/util/concurrent/atomic/LongAccumulator", "longValue")
        | ("java/util/concurrent/atomic/LongAccumulator", "intValue")
        | ("java/util/concurrent/atomic/LongAccumulator", "floatValue")
        | ("java/util/concurrent/atomic/LongAccumulator", "doubleValue")
        | ("java/util/concurrent/atomic/LongAccumulator", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let current = field_u32(ctx.vm, this_id, crate::vm::FIELD_VALUE) as u64
                | ((field_u32(ctx.vm, this_id, "value_hi") as u64) << 32);
            let identity = field_u32(ctx.vm, this_id, "_acc_identity") as u64
                | ((field_u32(ctx.vm, this_id, "_acc_identity_hi") as u64) << 32);
            let store = |ctx: &mut NativeCall, value: u64| {
                set_field(ctx.vm, this_id, crate::vm::FIELD_VALUE, value as u32);
                set_field(ctx.vm, this_id, "value_hi", (value >> 32) as u32);
            };
            match ctx.method {
                "<init>" => {
                    let func_id = ctx.arg(1);
                    if func_id == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    let initial = ctx.arg_u64(2);
                    set_field(ctx.vm, this_id, "_acc_func", func_id);
                    set_field(ctx.vm, this_id, "_acc_identity", initial as u32);
                    set_field(ctx.vm, this_id, "_acc_identity_hi", (initial >> 32) as u32);
                    store(ctx, initial);
                    Some(Ok(None))
                }
                "accumulate" => {
                    let func_id = field_u32(ctx.vm, this_id, "_acc_func");
                    let x = ctx.arg_u64(1);
                    let args = [current as u32, (current >> 32) as u32, x as u32, (x >> 32) as u32];
                    match invoke_instance_method(ctx.vm, func_id, "applyAsLong", &args) {
                        Ok(value) => {
                            store(ctx, value);
                            Some(Ok(None))
                        }
                        Err(e) => Some(Err(e)),
                    }
                }
                "reset" => {
                    store(ctx, identity);
                    Some(Ok(None))
                }
                "getThenReset" => {
                    store(ctx, identity);
                    Some(Ok(Some(current)))
                }
                "intValue" => Some(Ok(Some(current as u32 as i32 as i64 as u64))),
                "floatValue" => Some(ctx.ok_val((current as i64 as f32).to_bits() as u64)),
                "doubleValue" => Some(ctx.ok_val((current as i64 as f64).to_bits())),
                crate::vm::METHOD_TO_STRING => Some(ctx.ok_string(&(current as i64).to_string())),
                _ => Some(Ok(Some(current))),
            }
        }

        ("java/util/concurrent/Executors", "newWorkStealingPool")
        | ("java/util/concurrent/Executors", "newFixedThreadPool")
        | ("java/util/concurrent/Executors", "newCachedThreadPool")
        | ("java/util/concurrent/Executors", "newSingleThreadExecutor")
        | ("java/util/concurrent/Executors", "newScheduledThreadPool")
        | ("java/util/concurrent/Executors", "newSingleThreadScheduledExecutor") => {
            let explicit = ctx.sig.is_some_and(|sig| sig.starts_with("(I"));
            let count = if explicit { ctx.arg_i32(0) } else { 0 };
            let (core, max, queue_capacity, keep_alive, daemon, class_name) = match ctx.method {
                "newFixedThreadPool" => {
                    if count <= 0 {
                        return Some(Err("java.lang.IllegalArgumentException".to_string()));
                    }
                    (count as usize, count as usize, usize::MAX, std::time::Duration::ZERO, false, "Ljava/util/concurrent/ExecutorService;")
                }
                "newCachedThreadPool" => (0, MAX_CACHED_WORKERS, 0, std::time::Duration::from_secs(60), false, "Ljava/util/concurrent/ExecutorService;"),
                "newWorkStealingPool" => {
                    let parallelism = if explicit && count <= 0 { return Some(Err("java.lang.IllegalArgumentException".to_string())); } else if count == 0 { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1) } else { count as usize };
                    (parallelism, parallelism, usize::MAX, std::time::Duration::ZERO, true, "Ljava/util/concurrent/ForkJoinPool;")
                }
                "newScheduledThreadPool" => {
                    if count < 0 {
                        return Some(Err("java.lang.IllegalArgumentException".to_string()));
                    }
                    ((count as usize).max(1), (count as usize).max(1), usize::MAX, std::time::Duration::ZERO, false, "Ljava/util/concurrent/ScheduledThreadPoolExecutor;")
                }
                "newSingleThreadScheduledExecutor" => (1, 1, usize::MAX, std::time::Duration::ZERO, false, "Ljava/util/concurrent/ScheduledThreadPoolExecutor;"),
                _ => (1, 1, usize::MAX, std::time::Duration::ZERO, false, "Ljava/util/concurrent/ExecutorService;"),
            };
            let factory = if ctx.sig.is_some_and(|sig| sig.contains("ThreadFactory")) {
                let factory = ctx.arg(if explicit { 1 } else { 0 });
                if factory == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }
                factory
            } else {
                0
            };
            let mut fields = crate::hash::InternalMap::default();
            if class_name.contains("ForkJoinPool") {
                fields.insert("_parallelism".to_string(), core as u32);
            }
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(class_name),
                fields: fields.into(),
            });
            let queue_id = match ctx.method {
                "newCachedThreadPool" => make_queue_object(ctx.vm, "Ljava/util/concurrent/SynchronousQueue;"),
                "newScheduledThreadPool" | "newSingleThreadScheduledExecutor" => make_queue_object(ctx.vm, "Ljava/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue;"),
                _ => 0,
            };
            create_pool(ctx, id, core, max, queue_capacity, keep_alive, daemon, false, 0, factory, queue_id);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/ThreadPoolExecutor", "<init>") => {
            let core = ctx.arg_i32(1);
            let max = ctx.arg_i32(2);
            let keep_alive = ctx.arg_u64(3) as i64;
            if core < 0 || max <= 0 || max < core || keep_alive < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }
            let keep_alive = match time_unit_duration(ctx, keep_alive, ctx.arg(5)) {
                Ok(duration) => duration,
                Err(e) => return Some(Err(e)),
            };
            let queue_id = ctx.arg(6);
            if queue_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let (factory, handler) = match ctor_factory_handler(ctx, 7) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };
            let queue_class = match ctx.vm.heap.get(queue_id) {
                Some(DalvikObject::Instance { class_name, .. }) => super::super::common::clean_class_name(class_name).to_string(),
                _ => String::new(),
            };
            let queue_capacity = if queue_class == "java/util/concurrent/SynchronousQueue" {
                0
            } else if matches!(queue_class.as_str(), "java/util/concurrent/ArrayBlockingQueue" | "java/util/concurrent/LinkedBlockingQueue") {
                let capacity = field_u32(ctx.vm, queue_id, crate::vm::FIELD_CAPACITY) as usize;
                if capacity == 0 { usize::MAX } else { capacity }
            } else {
                usize::MAX
            };
            let this_id = ctx.this();
            create_pool(ctx, this_id, core as usize, max as usize, queue_capacity, keep_alive, false, false, handler, factory, queue_id);
            Some(Ok(None))
        }

        ("java/util/concurrent/ScheduledThreadPoolExecutor", "<init>") => {
            let core = ctx.arg_i32(1);
            if core < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }
            let (factory, handler) = match ctor_factory_handler(ctx, 2) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };
            let this_id = ctx.this();
            let queue_id = make_queue_object(ctx.vm, "Ljava/util/concurrent/ScheduledThreadPoolExecutor$DelayedWorkQueue;");
            create_pool(ctx, this_id, (core as usize).max(1), (core as usize).max(1), usize::MAX, std::time::Duration::ZERO, false, false, handler, factory, queue_id);
            Some(Ok(None))
        }

        ("java/util/concurrent/ScheduledThreadPoolExecutor", "setRemoveOnCancelPolicy")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "setExecuteExistingDelayedTasksAfterShutdownPolicy")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "setContinueExistingPeriodicTasksAfterShutdownPolicy") => {
            let field = match ctx.method {
                "setRemoveOnCancelPolicy" => "_remove_on_cancel",
                "setExecuteExistingDelayedTasksAfterShutdownPolicy" => "_execute_delayed_after_shutdown",
                _ => "_continue_periodic_after_shutdown",
            };
            set_field(ctx.vm, ctx.this(), field, if ctx.arg(1) != 0 { 1 } else { 2 });
            Some(Ok(None))
        }

        ("java/util/concurrent/ScheduledThreadPoolExecutor", "getRemoveOnCancelPolicy")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "getExecuteExistingDelayedTasksAfterShutdownPolicy")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "getContinueExistingPeriodicTasksAfterShutdownPolicy") => {
            let (field, default) = match ctx.method {
                "getRemoveOnCancelPolicy" => ("_remove_on_cancel", false),
                "getExecuteExistingDelayedTasksAfterShutdownPolicy" => ("_execute_delayed_after_shutdown", true),
                _ => ("_continue_periodic_after_shutdown", false),
            };
            let stored = field_u32(ctx.vm, ctx.this(), field);
            Some(ctx.ok_bool(if stored == 0 { default } else { stored == 1 }))
        }

        ("java/util/concurrent/ThreadPoolExecutor", "getQueue")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "getQueue") => {
            let pool = ensure_pool(ctx)?;
            let queue_id = pool.inner.lock().unwrap().queue_id;
            Some(Ok(Some(queue_id as u64)))
        }

        ("java/util/concurrent/Executor", "execute") => {
            let task_id = ctx.arg(1);
            if task_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let pool = ensure_pool(ctx)?;
            let this_id = ctx.this();
            match pool_execute(ctx.vm, this_id, &pool, task_id, std::time::Instant::now(), true, true) {
                Ok(()) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/concurrent/CompletableFuture", "supplyAsync")
        | ("java/util/concurrent/CompletableFuture", "runAsync")
        | ("java/util/concurrent/CompletableFuture", "completedFuture")
        | ("java/util/concurrent/CompletableFuture", "failedFuture") => {
            let (result, error) = match ctx.method {
                "supplyAsync" => {
                    let supplier = ctx.arg(0);
                    if supplier == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }

                    match invoke_instance_method(ctx.vm, supplier, crate::vm::METHOD_GET, &[]) {
                        Ok(val) => (val as u32, 0),
                        Err(e) => return Some(Err(e)),
                    }
                }
                "runAsync" => {
                    let runnable = ctx.arg(0);
                    if runnable == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }

                    if let Err(e) = invoke_instance_method(ctx.vm, runnable, "run", &[]) {
                        return Some(Err(e));
                    }

                    (0, 0)
                }
                "failedFuture" => (0, ctx.arg(0)),
                _ => (ctx.arg(0), 0),
            };

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("result".to_string(), result);
            fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
            if error != 0 {
                fields.insert("error".to_string(), error);
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/concurrent/CompletableFuture;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/CompletableFuture", "<init>") => Some(Ok(None)),

        ("java/util/concurrent/CompletableFuture", "complete") => {
            let this_id = ctx.this();
            let already_done = field_u32(ctx.vm, this_id, crate::vm::FIELD_DONE) != 0;

            if already_done {
                return Some(ctx.ok_bool(false));
            }

            let completed = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("result".to_string(), completed);
                fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
            }

            Some(ctx.ok_bool(true))
        }

        ("java/util/concurrent/CompletableFuture", "completeExceptionally") => {
            let this_id = ctx.this();
            let already_done = field_u32(ctx.vm, this_id, crate::vm::FIELD_DONE) != 0;

            if already_done {
                return Some(ctx.ok_bool(false));
            }

            let failure = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("error".to_string(), failure);
                fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
            }

            Some(ctx.ok_bool(true))
        }

        ("java/util/concurrent/CompletableFuture", crate::vm::METHOD_GET)
        | ("java/util/concurrent/CompletableFuture", "join")
        | ("java/util/concurrent/CompletableFuture", "getNow") => {
            let this_id = ctx.this();
            let (result, error, done) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("result").copied().unwrap_or(0),
                    fields.get("error").copied().unwrap_or(0),
                    fields.get(crate::vm::FIELD_DONE).copied().unwrap_or(0) != 0,
                ),
                _ => (0, 0, false),
            };

            if !done {
                if ctx.method == "getNow" {
                    return Some(Ok(Some(ctx.arg(1) as u64)));
                }

                return Some(Err("java.lang.IllegalStateException: future not completed".to_string()));
            }

            if error != 0 {
                let message = ctx.vm.heap.get_string(error).map(|text| text.to_string());
                return Some(Err(match (ctx.method, message) {
                    ("join", Some(message)) => format!("java.util.concurrent.CompletionException: {}", message),
                    ("join", None) => "java.util.concurrent.CompletionException".to_string(),
                    (_, Some(message)) => format!("java.util.concurrent.ExecutionException: {}", message),
                    _ => "java.util.concurrent.ExecutionException".to_string(),
                }));
            }

            Some(Ok(Some(result as u64)))
        }

        ("java/util/concurrent/CompletableFuture", "isDone") => {
            let this_id = ctx.this();
            let done = field_u32(ctx.vm, this_id, crate::vm::FIELD_DONE) != 0;

            Some(ctx.ok_bool(done))
        }

        ("java/util/concurrent/CompletableFuture", "isCompletedExceptionally") => {
            let this_id = ctx.this();
            let failed = field_u32(ctx.vm, this_id, "error") != 0;

            Some(ctx.ok_bool(failed))
        }

        ("java/util/concurrent/CompletableFuture", "thenApply")
        | ("java/util/concurrent/CompletableFuture", "thenApplyAsync")
        | ("java/util/concurrent/CompletableFuture", "thenAccept")
        | ("java/util/concurrent/CompletableFuture", "thenAcceptAsync")
        | ("java/util/concurrent/CompletableFuture", "thenRun")
        | ("java/util/concurrent/CompletableFuture", "thenRunAsync")
        | ("java/util/concurrent/CompletableFuture", "thenCompose")
        | ("java/util/concurrent/CompletableFuture", "thenComposeAsync")
        | ("java/util/concurrent/CompletableFuture", "exceptionally")
        | ("java/util/concurrent/CompletableFuture", "whenComplete")
        | ("java/util/concurrent/CompletableFuture", "whenCompleteAsync")
        | ("java/util/concurrent/CompletableFuture", "handle")
        | ("java/util/concurrent/CompletableFuture", "handleAsync") => {
            let this_id = ctx.this();
            let function = ctx.arg(1);
            if function == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let (result, error) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("result").copied().unwrap_or(0),
                    fields.get("error").copied().unwrap_or(0),
                ),
                _ => (0, 0),
            };

            let mut next_result = result;
            let mut next_error = error;
            match ctx.method {
                "thenApply" | "thenApplyAsync" => {
                    if error == 0 {
                        match invoke_instance_method(ctx.vm, function, "apply", &[result]) {
                            Ok(val) => next_result = val as u32,
                            Err(e) => return Some(Err(e)),
                        }
                    }
                }
                "thenAccept" | "thenAcceptAsync" => {
                    if error == 0
                        && let Err(e) = invoke_instance_method(ctx.vm, function, crate::vm::METHOD_ACCEPT, &[result]) {
                        return Some(Err(e));
                    }

                    next_result = 0;
                }
                "thenRun" | "thenRunAsync" => {
                    if error == 0
                        && let Err(e) = invoke_instance_method(ctx.vm, function, "run", &[]) {
                        return Some(Err(e));
                    }

                    next_result = 0;
                }
                "thenCompose" | "thenComposeAsync" => {
                    if error == 0 {
                        match invoke_instance_method(ctx.vm, function, "apply", &[result]) {
                            Ok(val) => {
                                let inner = val as u32;
                                match ctx.vm.heap.get(inner) {
                                    Some(DalvikObject::Instance { fields, .. }) => {
                                        next_result = fields.get("result").copied().unwrap_or(0);
                                        next_error = fields.get("error").copied().unwrap_or(0);
                                    }
                                    _ => next_result = inner,
                                }
                            }
                            Err(e) => return Some(Err(e)),
                        }
                    }
                }
                "exceptionally" => {
                    if error != 0 {
                        match invoke_instance_method(ctx.vm, function, "apply", &[error]) {
                            Ok(val) => {
                                next_result = val as u32;
                                next_error = 0;
                            }
                            Err(e) => return Some(Err(e)),
                        }
                    }
                }
                "whenComplete" | "whenCompleteAsync" => {
                    if let Err(e) = invoke_instance_method(ctx.vm, function, crate::vm::METHOD_ACCEPT, &[result, error]) {
                        return Some(Err(e));
                    }
                }
                _ => match invoke_instance_method(ctx.vm, function, "apply", &[result, error]) {
                    Ok(val) => {
                        next_result = val as u32;
                        next_error = 0;
                    }
                    Err(e) => return Some(Err(e)),
                },
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("result".to_string(), next_result);
            fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
            if next_error != 0 {
                fields.insert("error".to_string(), next_error);
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/concurrent/CompletableFuture;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/ExecutorService", "invokeAll") => {
            let collection_id = ctx.arg(1);
            if collection_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let timeout = if ctx.sig.is_some_and(|sig| sig.contains("TimeUnit")) {
                match time_unit_duration(ctx, ctx.arg_u64(2) as i64, ctx.arg(4)) {
                    Ok(duration) => Some(duration),
                    Err(e) => return Some(Err(e)),
                }
            } else {
                None
            };
            let tasks = super::get_collection_items(ctx.vm, collection_id);
            if tasks.contains(&0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let checkpoint = ctx.vm.pin_checkpoint();
            let mut future_ids = Vec::new();
            for task_id in tasks {
                match submit_task(ctx, task_id, true, None) {
                    Ok(future_id) => {
                        ctx.vm.pin_root(future_id);
                        future_ids.push(future_id);
                    }
                    Err(e) => {
                        ctx.vm.unpin_to(checkpoint);
                        return Some(Err(e));
                    }
                }
            }
            let deadline = timeout.map(|duration| std::time::Instant::now() + duration);
            for &future_id in &future_ids {
                let remaining = deadline.map(|deadline| deadline.saturating_duration_since(std::time::Instant::now()));
                let wait_args = [future_id];
                let mut wait_ctx = ctx.with_args(&wait_args);
                match future_get(&mut wait_ctx, remaining) {
                    Ok(_) => {}
                    Err(e) if e.starts_with("java.util.concurrent.TimeoutException") => {
                        for &pending in &future_ids {
                            cancel_future(ctx, pending, true);
                        }
                        break;
                    }
                    Err(e) if e.starts_with("java.util.concurrent.ExecutionException") => {}
                    Err(e) => {
                        for &pending in &future_ids {
                            cancel_future(ctx, pending, true);
                        }
                        ctx.vm.unpin_to(checkpoint);
                        return Some(Err(e));
                    }
                }
            }
            let mut fields = crate::vm::InstanceFields::default();
            for (index, future_id) in future_ids.iter().enumerate() {
                fields.set_elem(index, *future_id);
            }
            fields.set_coll_len(future_ids.len());
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields,
            });
            ctx.vm.unpin_to(checkpoint);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/ExecutorService", "invokeAny") => {
            let collection_id = ctx.arg(1);
            if collection_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let timeout = if ctx.sig.is_some_and(|sig| sig.contains("TimeUnit")) {
                match time_unit_duration(ctx, ctx.arg_u64(2) as i64, ctx.arg(4)) {
                    Ok(duration) => Some(duration),
                    Err(e) => return Some(Err(e)),
                }
            } else {
                None
            };
            let tasks = super::get_collection_items(ctx.vm, collection_id);
            if tasks.is_empty() {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }
            if tasks.contains(&0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let checkpoint = ctx.vm.pin_checkpoint();
            let mut future_ids = Vec::new();
            for task_id in tasks {
                match submit_task(ctx, task_id, true, None) {
                    Ok(future_id) => {
                        ctx.vm.pin_root(future_id);
                        future_ids.push(future_id);
                    }
                    Err(e) => {
                        for &pending in &future_ids {
                            cancel_future(ctx, pending, true);
                        }
                        ctx.vm.unpin_to(checkpoint);
                        return Some(Err(e));
                    }
                }
            }
            let deadline = timeout.map(|duration| std::time::Instant::now() + duration);
            let mut last_error = 0;
            let outcome = loop {
                let mut pending = false;
                let mut found = None;
                for &future_id in &future_ids {
                    let (done, cancelled, result, error) = future_state(ctx.vm, future_id);
                    if cancelled {
                        continue;
                    }
                    if !done {
                        pending = true;
                    } else if error != 0 {
                        last_error = error;
                    } else {
                        found = Some(result);
                        break;
                    }
                }
                if let Some(result) = found {
                    break Ok(result as u64);
                }
                if !pending {
                    break Err(throw_with_cause(ctx.vm, "Ljava/util/concurrent/ExecutionException;", last_error));
                }
                match poll_wait(ctx, deadline) {
                    Ok(true) => {}
                    Ok(false) => break Err("java.util.concurrent.TimeoutException".to_string()),
                    Err(e) => break Err(e),
                }
            };
            for &future_id in &future_ids {
                cancel_future(ctx, future_id, true);
            }
            ctx.vm.unpin_to(checkpoint);
            Some(outcome.map(Some))
        }

        ("java/util/concurrent/ExecutorService", "submit") => {
            let task_id = ctx.arg(1);
            let is_callable = ctx.sig.is_some_and(|sig| sig.contains("Callable"));
            let preset_result = if !is_callable && ctx.args.len() > 2 { Some(ctx.arg(2)) } else { None };
            match submit_task(ctx, task_id, is_callable, preset_result) {
                Ok(future_id) => Some(Ok(Some(future_id as u64))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/concurrent/ScheduledExecutorService", "schedule") => {
            let task_id = ctx.arg(1);
            if task_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let delay = match time_unit_duration(ctx, ctx.arg_u64(2) as i64, ctx.arg(4)) {
                Ok(duration) => duration,
                Err(e) => return Some(Err(e)),
            };
            let pool = ensure_pool(ctx)?;
            let is_callable = ctx.sig.is_some_and(|sig| sig.contains("Callable"));
            let future_id = make_future_task(ctx.vm, task_id, is_callable, None, Some(delay));
            let this_id = ctx.this();
            ctx.vm.pin_root(future_id);
            let result = pool_execute(ctx.vm, this_id, &pool, future_id, std::time::Instant::now() + delay, true, false);
            ctx.vm.unpin_root(future_id);
            match result {
                Ok(()) => Some(Ok(Some(future_id as u64))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/concurrent/ExecutorService", "shutdown") => {
            let pool = ensure_pool(ctx)?;
            if !pool.inner.lock().unwrap().common {
                pool.inner.lock().unwrap().shutdown = true;
                executor_mark_shutdown(ctx);
                pool.ready.notify_all();
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/ExecutorService", "shutdownNow") => {
            let pool = ensure_pool(ctx)?;
            let queued = {
                let mut inner = pool.inner.lock().unwrap();
                if inner.common {
                    Vec::new()
                } else {
                    inner.shutdown = true;
                    inner.queue.drain(..).map(|task| task.runnable).collect::<Vec<_>>()
                }
            };
            if !pool.inner.lock().unwrap().common {
                executor_mark_shutdown(ctx);
                for &task_id in &queued {
                    queue_mirror_remove(ctx.vm, &pool, task_id);
                }
                let workers = pool.inner.lock().unwrap().worker_threads.clone();
                for worker in workers {
                    ctx.vm.interrupt_thread(worker);
                }
                pool.ready.notify_all();
            }
            let mut fields = crate::vm::InstanceFields::default();
            for (index, task_id) in queued.iter().enumerate() {
                fields.set_elem(index, *task_id);
            }
            fields.set_coll_len(queued.len());
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/ExecutorService", "awaitTermination") => {
            let timeout = match time_unit_duration(ctx, ctx.arg_u64(1) as i64, ctx.arg(3)) {
                Ok(duration) => duration,
                Err(e) => return Some(Err(e)),
            };
            let pool = ensure_pool(ctx)?;
            let deadline = std::time::Instant::now() + timeout;
            loop {
                if pool.is_terminated() {
                    return Some(ctx.ok_bool(true));
                }
                match poll_wait(ctx, Some(deadline)) {
                    Ok(true) => {}
                    Ok(false) => return Some(ctx.ok_bool(false)),
                    Err(e) => return Some(Err(e)),
                }
            }
        }

        ("java/util/concurrent/ExecutorService", "isShutdown") => {
            let pool = ensure_pool(ctx)?;
            Some(ctx.ok_bool(pool.is_shutdown()))
        }

        ("java/util/concurrent/ExecutorService", "isTerminated") => {
            let pool = ensure_pool(ctx)?;
            Some(ctx.ok_bool(pool.is_terminated()))
        }

        ("java/util/concurrent/RejectedExecutionHandler", "rejectedExecution") => {
            let task_id = ctx.arg(1);
            let executor_id = ctx.arg(2);
            if task_id == 0 || executor_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let clean = receiver_clean_class(ctx);
            if clean.ends_with("$AbortPolicy") {
                return Some(Err("java.util.concurrent.RejectedExecutionException: task rejected".to_string()));
            }
            if clean.ends_with("$DiscardPolicy") {
                return Some(Ok(None));
            }
            let executor_shutdown = match ctx.vm.executor_pools.get(&executor_id) {
                Some(pool) => pool.is_shutdown(),
                None => field_u32(ctx.vm, executor_id, crate::vm::FIELD_SHUTDOWN) != 0,
            };
            if executor_shutdown {
                return Some(Ok(None));
            }
            if clean.ends_with("$DiscardOldestPolicy") {
                if let Some(pool) = ctx.vm.executor_pools.get(&executor_id).cloned() {
                    let dropped = pool.inner.lock().unwrap().queue.pop_front().map(|task| task.runnable);
                    if let Some(dropped) = dropped {
                        queue_mirror_remove(ctx.vm, &pool, dropped);
                    }
                    return match pool_execute(ctx.vm, executor_id, &pool, task_id, std::time::Instant::now(), true, true) {
                        Ok(()) => Some(Ok(None)),
                        Err(_) => Some(Ok(None)),
                    };
                }
                return Some(Ok(None));
            }
            match invoke_instance_method(ctx.vm, task_id, "run", &[]) {
                Ok(_) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/concurrent/Phaser", "<init>") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            let sig = ctx.sig.unwrap_or("");
            let (parent, parties) = if sig.starts_with("(Ljava/util/concurrent/Phaser;I") {
                (ctx.arg(1), ctx.arg_i32(2))
            } else if sig.starts_with("(Ljava/util/concurrent/Phaser;") {
                (ctx.arg(1), 0)
            } else if sig.starts_with("(I") {
                (0, ctx.arg_i32(1))
            } else {
                (0, 0)
            };
            if !(0..=PHASER_MAX_PARTIES).contains(&parties) {
                return Some(Err("java.lang.IllegalArgumentException: Illegal number of parties".to_string()));
            }
            set_field(ctx.vm, this_id, "_phaser_parent", parent);
            set_field(ctx.vm, this_id, "_phaser_parties", parties as u32);
            set_field(ctx.vm, this_id, "_phaser_arrived", 0);
            set_field(ctx.vm, this_id, "_phaser_phase", 0);
            set_field(ctx.vm, this_id, "_phaser_terminated", 0);
            set_field(ctx.vm, this_id, "_phaser_parent_registered", 0);
            if parties > 0 && let Err(e) = phaser_parent_register(ctx, this_id) {
                return Some(Err(e));
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/Phaser", "register") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            Some(phaser_register_parties(ctx, this_id, 1).map(|phase| Some(phase as i64 as u64)))
        }

        ("java/util/concurrent/Phaser", "bulkRegister") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            let count = ctx.arg_i32(1);
            if count < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Illegal number of parties".to_string()));
            }
            if count == 0 {
                return Some(Ok(Some(phaser_phase_value(ctx, this_id) as i64 as u64)));
            }
            Some(phaser_register_parties(ctx, this_id, count).map(|phase| Some(phase as i64 as u64)))
        }

        ("java/util/concurrent/Phaser", "arrive") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            Some(phaser_arrive(ctx, this_id, false).map(|phase| Some(phase as i64 as u64)))
        }

        ("java/util/concurrent/Phaser", "arriveAndDeregister") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            Some(phaser_arrive(ctx, this_id, true).map(|phase| Some(phase as i64 as u64)))
        }

        ("java/util/concurrent/Phaser", "arriveAndAwaitAdvance") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            let arrived_phase = match phaser_arrive(ctx, this_id, false) {
                Ok(phase) => phase,
                Err(e) => return Some(Err(e)),
            };
            if arrived_phase < 0 {
                return Some(Ok(Some(arrived_phase as i64 as u64)));
            }
            Some(phaser_await(ctx, this_id, arrived_phase, false, None).map(|phase| Some(phase as i64 as u64)))
        }

        ("java/util/concurrent/Phaser", "awaitAdvance") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            let phase = ctx.arg_i32(1);
            Some(phaser_await(ctx, this_id, phase, false, None).map(|phase| Some(phase as i64 as u64)))
        }

        ("java/util/concurrent/Phaser", "awaitAdvanceInterruptibly") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            let phase = ctx.arg_i32(1);
            let deadline = if ctx.sig.is_some_and(|sig| sig.contains("TimeUnit")) {
                let timeout = ctx.arg_u64(2) as i64;
                let unit_id = ctx.arg(4);
                match time_unit_duration(ctx, timeout, unit_id) {
                    Ok(duration) => Some(std::time::Instant::now() + duration),
                    Err(e) => return Some(Err(e)),
                }
            } else {
                None
            };
            Some(phaser_await(ctx, this_id, phase, true, deadline).map(|phase| Some(phase as i64 as u64)))
        }

        ("java/util/concurrent/Phaser", "getPhase") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            Some(Ok(Some(phaser_phase_value(ctx, this_id) as i64 as u64)))
        }

        ("java/util/concurrent/Phaser", "getRegisteredParties") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            Some(Ok(Some(phaser_field(ctx, this_id, "_phaser_parties") as i64 as u64)))
        }

        ("java/util/concurrent/Phaser", "getArrivedParties") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            Some(Ok(Some(phaser_field(ctx, this_id, "_phaser_arrived") as i64 as u64)))
        }

        ("java/util/concurrent/Phaser", "getUnarrivedParties") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            let unarrived = phaser_field(ctx, this_id, "_phaser_parties") - phaser_field(ctx, this_id, "_phaser_arrived");
            Some(Ok(Some(unarrived as i64 as u64)))
        }

        ("java/util/concurrent/Phaser", "isTerminated") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            Some(ctx.ok_bool(phaser_field(ctx, this_id, "_phaser_terminated") != 0))
        }

        ("java/util/concurrent/Phaser", "forceTermination") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            set_field(ctx.vm, this_id, "_phaser_terminated", 1);
            Some(Ok(None))
        }

        ("java/util/concurrent/Phaser", "getParent") => {
            let this_id = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            Some(Ok(Some(field_u32(ctx.vm, this_id, "_phaser_parent") as u64)))
        }

        ("java/util/concurrent/Phaser", "getRoot") => {
            let mut root = match phaser_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            loop {
                let parent = field_u32(ctx.vm, root, "_phaser_parent");
                if parent == 0 {
                    break;
                }
                root = parent;
            }
            Some(Ok(Some(root as u64)))
        }

        ("java/util/concurrent/Phaser", "onAdvance") => {
            let parties = ctx.arg_i32(2);
            Some(ctx.ok_bool(parties == 0))
        }

        ("java/util/concurrent/locks/ReentrantReadWriteLock", "<init>") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            let fair = ctx.args.len() > 1 && ctx.arg(1) != 0;
            set_field(ctx.vm, this_id, "_rw_fair", u32::from(fair));
            Some(Ok(None))
        }

        ("java/util/concurrent/locks/ReentrantReadWriteLock", "getReadLockCount")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock", "getWriteHoldCount")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock", "getReadHoldCount")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock", "isWriteLocked")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock", "isWriteLockedByCurrentThread")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock", "isFair")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock", "hasQueuedThreads")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock", "getQueueLength") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            let thread_id = ctx.vm.current_thread_object();
            let writes = field_u32(ctx.vm, this_id, "_rw_writes") as i32;
            let owner = field_u32(ctx.vm, this_id, "_rw_write_owner");
            match ctx.method {
                "getReadLockCount" => Some(Ok(Some(field_u32(ctx.vm, this_id, "_rw_reads") as u64))),
                "getWriteHoldCount" => Some(Ok(Some(if owner == thread_id { writes } else { 0 } as u64))),
                "getReadHoldCount" => Some(Ok(Some(field_u32(ctx.vm, this_id, &rw_read_hold_field(thread_id)) as u64))),
                "isWriteLocked" => Some(ctx.ok_bool(writes > 0)),
                "isWriteLockedByCurrentThread" => Some(ctx.ok_bool(writes > 0 && owner == thread_id)),
                "isFair" => Some(ctx.ok_bool(field_u32(ctx.vm, this_id, "_rw_fair") != 0)),
                "hasQueuedThreads" => Some(ctx.ok_bool(false)),
                _ => Some(Ok(Some(0))),
            }
        }

        ("java/util/concurrent/locks/ReadWriteLock", "readLock")
        | ("java/util/concurrent/locks/ReadWriteLock", "writeLock")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock", "readLock")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock", "writeLock") => {
            // The same view object every call, so lock/unlock pairs
            // on the view exclude and release through the real Lock
            // semantics below instead of a fresh object per call.
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let field = if ctx.method == "readLock" { crate::vm::FIELD_READ_LOCK } else { crate::vm::FIELD_WRITE_LOCK };
            let cached = field_u32(ctx.vm, this_id, field);

            if cached != 0 && ctx.vm.heap.get(cached).is_some() {
                return Some(Ok(Some(cached as u64)));
            }

            let write = ctx.method == "writeLock";
            let class_name = if write {
                "Ljava/util/concurrent/locks/ReentrantReadWriteLock$WriteLock;"
            } else {
                "Ljava/util/concurrent/locks/ReentrantReadWriteLock$ReadLock;"
            };
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(class_name),
                fields: crate::hash::InternalMap::default().into(),
            });
            set_field(ctx.vm, id, "_rw_parent", this_id);
            set_field(ctx.vm, id, "_rw_write", u32::from(write));
            set_field(ctx.vm, this_id, field, id);

            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/locks/ReentrantLock", "<init>") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let fair = ctx.args.len() > 1 && ctx.arg(1) != 0;
            ctx.vm.init_reentrant_lock(this_id, fair);
            Some(Ok(None))
        }

        ("java/util/concurrent/locks/Lock", "lock")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock$ReadLock", "lock")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock$WriteLock", "lock") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            if let Some((parent, write)) = rw_view(ctx) {
                return Some(rw_acquire(ctx, parent, write, false, None).map(|_| None));
            }

            match ctx.vm.acquire_reentrant_lock(this_id, false, None) {
                Ok(_) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/concurrent/locks/Lock", "lockInterruptibly")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock$ReadLock", "lockInterruptibly")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock$WriteLock", "lockInterruptibly") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            if let Some((parent, write)) = rw_view(ctx) {
                return Some(rw_acquire(ctx, parent, write, true, None).map(|_| None));
            }

            match ctx.vm.acquire_reentrant_lock(this_id, true, None) {
                Ok(_) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/concurrent/locks/Lock", "tryLock")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock$ReadLock", "tryLock")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock$WriteLock", "tryLock") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let timed = ctx.sig.map_or(ctx.args.len() > 1, |sig| sig.contains("TimeUnit"));
            if let Some((parent, write)) = rw_view(ctx) {
                if !timed {
                    let acquired = rw_try_acquire(ctx, parent, write);
                    return Some(ctx.ok_bool(acquired));
                }
                let timeout = match time_unit_duration(ctx, ctx.arg_u64(1) as i64, ctx.arg(3)) {
                    Ok(duration) => duration,
                    Err(e) => return Some(Err(e)),
                };
                let deadline = std::time::Instant::now() + timeout;
                return Some(match rw_acquire(ctx, parent, write, true, Some(deadline)) {
                    Ok(acquired) => ctx.ok_bool(acquired),
                    Err(e) => Err(e),
                });
            }
            if !timed {
                return Some(match ctx.vm.try_reentrant_lock(this_id) {
                    Ok(acquired) => ctx.ok_bool(acquired),
                    Err(e) => Err(e),
                });
            }

            let timeout = match time_unit_duration(ctx, ctx.arg_u64(1) as i64, ctx.arg(3)) {
                Ok(duration) => duration,
                Err(e) => return Some(Err(e)),
            };

            Some(match ctx.vm.acquire_reentrant_lock(this_id, true, Some(timeout)) {
                Ok(acquired) => ctx.ok_bool(acquired),
                Err(e) => Err(e),
            })
        }

        ("java/util/concurrent/locks/Lock", "unlock")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock$ReadLock", "unlock")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock$WriteLock", "unlock") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };
            if let Some((parent, write)) = rw_view(ctx) {
                return Some(rw_unlock(ctx, parent, write).map(|()| None));
            }

            Some(match ctx.vm.unlock_reentrant_lock(this_id) {
                Ok(()) => Ok(None),
                Err(e) => Err(e),
            })
        }

        ("java/util/concurrent/locks/Lock", "newCondition") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let condition_id = ctx.vm.new_lock_condition(this_id);
            Some(Ok(Some(condition_id as u64)))
        }

        ("java/util/concurrent/locks/ReentrantLock", "isHeldByCurrentThread") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(ctx.ok_bool(ctx.vm.lock_hold_count(this_id) > 0))
        }

        ("java/util/concurrent/locks/ReentrantLock", "getHoldCount") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(ctx.ok_val(ctx.vm.lock_hold_count(this_id) as u64))
        }

        ("java/util/concurrent/locks/ReentrantLock", "isLocked") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(ctx.ok_bool(ctx.vm.lock_is_locked(this_id)))
        }

        ("java/util/concurrent/locks/ReentrantLock", "isFair") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(ctx.ok_bool(ctx.vm.lock_is_fair(this_id)))
        }

        ("java/util/concurrent/locks/ReentrantLock", "getOwner") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(Ok(Some(ctx.vm.lock_owner_thread(this_id) as u64)))
        }

        ("java/util/concurrent/locks/ReentrantLock", "hasQueuedThreads") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(ctx.ok_bool(ctx.vm.lock_queue_length(this_id) > 0))
        }

        ("java/util/concurrent/locks/ReentrantLock", "getQueueLength") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(ctx.ok_val(ctx.vm.lock_queue_length(this_id) as u64))
        }

        ("java/util/concurrent/locks/ReentrantLock", "hasQueuedThread") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let thread_id = ctx.arg(1);
            if thread_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            Some(ctx.ok_bool(ctx.vm.lock_has_queued_thread(this_id, thread_id)))
        }

        ("java/util/concurrent/locks/ReentrantLock", "getQueuedThreads") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let thread_ids = ctx.vm.lock_queued_threads(this_id);
            Some(Ok(Some(thread_list(ctx, &thread_ids))))
        }

        ("java/util/concurrent/locks/ReentrantLock", "getWaitQueueLength")
        | ("java/util/concurrent/locks/ReentrantLock", "hasWaiters")
        | ("java/util/concurrent/locks/ReentrantLock", "getWaitingThreads") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let condition_id = ctx.arg(1);
            if condition_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            match ctx.method {
                "getWaitQueueLength" => Some(match ctx.vm.condition_wait_queue_length(this_id, condition_id) {
                    Ok(length) => ctx.ok_val(length as u64),
                    Err(e) => Err(e),
                }),

                "hasWaiters" => Some(match ctx.vm.condition_wait_queue_length(this_id, condition_id) {
                    Ok(length) => ctx.ok_bool(length > 0),
                    Err(e) => Err(e),
                }),

                _ => Some(match ctx.vm.condition_waiting_threads(this_id, condition_id) {
                    Ok(thread_ids) => Ok(Some(thread_list(ctx, &thread_ids))),
                    Err(e) => Err(e),
                }),
            }
        }

        ("java/util/concurrent/locks/ReentrantLock", crate::vm::METHOD_TO_STRING) => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let owner_id = ctx.vm.lock_owner_thread(this_id);
            let state = if owner_id == 0 {
                "[Unlocked]".to_string()
            } else {
                let name_id = field_u32(ctx.vm, owner_id, crate::vm::FIELD_NAME);

                let name = ctx.vm.heap.get_string(name_id).unwrap_or("");
                format!("[Locked by thread {}]", name)
            };

            let text = format!("{}@{:x}{}", receiver_class(ctx, this_id), this_id, state);
            Some(ctx.ok_string(&text))
        }

        ("java/util/concurrent/locks/Condition", "await") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let timed = ctx.sig.map_or(ctx.args.len() > 1, |sig| sig.contains("TimeUnit"));
            if !timed {
                return Some(match ctx.vm.condition_await(this_id, None, true) {
                    Ok(ConditionOutcome::Interrupted) => Err("java.lang.InterruptedException".to_string()),
                    Ok(_) => Ok(None),
                    Err(e) => Err(e),
                });
            }

            let timeout = match time_unit_duration(ctx, ctx.arg_u64(1) as i64, ctx.arg(3)) {
                Ok(duration) => duration,
                Err(e) => return Some(Err(e)),
            };

            Some(match ctx.vm.condition_await(this_id, Some(timeout), true) {
                Ok(ConditionOutcome::Signalled) => ctx.ok_bool(true),
                Ok(ConditionOutcome::Timeout) => ctx.ok_bool(false),
                Ok(ConditionOutcome::Interrupted) => Err("java.lang.InterruptedException".to_string()),
                Err(e) => Err(e),
            })
        }

        ("java/util/concurrent/locks/Condition", "awaitUninterruptibly") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(match ctx.vm.condition_await(this_id, None, false) {
                Ok(_) => Ok(None),
                Err(e) => Err(e),
            })
        }

        ("java/util/concurrent/locks/Condition", "awaitNanos") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let nanos = ctx.arg_u64(1) as i64;
            let started = std::time::Instant::now();
            let timeout = if nanos <= 0 { std::time::Duration::ZERO } else { std::time::Duration::from_nanos((nanos as u64).min(315_576_000_000_000_000)) };
            Some(match ctx.vm.condition_await(this_id, Some(timeout), true) {
                Ok(ConditionOutcome::Interrupted) => Err("java.lang.InterruptedException".to_string()),
                Ok(_) => ctx.ok_val((nanos as i128 - started.elapsed().as_nanos() as i128) as i64 as u64),
                Err(e) => Err(e),
            })
        }

        ("java/util/concurrent/locks/Condition", "awaitUntil") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let date_id = ctx.arg(1);
            if date_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let deadline_ms = match ctx.vm.heap.get(date_id) {
                Some(DalvikObject::Instance { class_name, fields }) if super::super::common::clean_class_name(class_name) == "java/util/Date" => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    (low | (high << 32)) as i64
                }

                _ => return Some(Err("java.lang.ClassCastException: argument is not a java.util.Date".to_string())),
            };

            let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|duration| duration.as_millis() as i64).unwrap_or(0);
            let remaining_ms = deadline_ms.saturating_sub(now_ms);
            let timeout = if remaining_ms <= 0 { std::time::Duration::ZERO } else { std::time::Duration::from_millis((remaining_ms as u64).min(315_576_000_000)) };
            Some(match ctx.vm.condition_await(this_id, Some(timeout), true) {
                Ok(ConditionOutcome::Signalled) => ctx.ok_bool(true),
                Ok(ConditionOutcome::Timeout) => ctx.ok_bool(false),
                Ok(ConditionOutcome::Interrupted) => Err("java.lang.InterruptedException".to_string()),
                Err(e) => Err(e),
            })
        }

        ("java/util/concurrent/locks/Condition", "signal") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(match ctx.vm.condition_signal(this_id, false) {
                Ok(()) => Ok(None),
                Err(e) => Err(e),
            })
        }

        ("java/util/concurrent/locks/Condition", "signalAll") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(match ctx.vm.condition_signal(this_id, true) {
                Ok(()) => Ok(None),
                Err(e) => Err(e),
            })
        }

        ("java/util/concurrent/ForkJoinPool", "commonPool") => {
            let existing = ctx.vm.get_static_field("Ljava/util/concurrent/ForkJoinPool;", "commonPool");
            if existing != 0 {
                return Some(Ok(Some(existing)));
            }
            let parallelism = std::thread::available_parallelism().map(|n| n.get().saturating_sub(1).max(1)).unwrap_or(1);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("_parallelism".to_string(), parallelism as u32);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/concurrent/ForkJoinPool;"),
                fields: fields.into(),
            });
            create_pool(ctx, id, parallelism, parallelism, usize::MAX, std::time::Duration::ZERO, true, true, 0, 0, 0);
            ctx.vm.set_static_field("Ljava/util/concurrent/ForkJoinPool;", "commonPool", id as u64);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/ForkJoinPool", "getParallelism") => {
            let parallelism = field_u32(ctx.vm, ctx.this(), "_parallelism");
            if parallelism != 0 {
                return Some(Ok(Some(parallelism as u64)));
            }
            match pool_for(ctx) {
                Some(pool) => Some(Ok(Some(pool.inner.lock().unwrap().core as u64))),
                None => Some(Ok(Some(1))),
            }
        }

        ("java/util/concurrent/ForkJoinPool", "<init>") => {
            let explicit = ctx.sig.is_some_and(|sig| sig.starts_with("(I"));
            let parallelism = if explicit { ctx.arg_i32(1) } else { 0 };
            if explicit && !(1..=32767).contains(&parallelism) {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }
            let parallelism = if parallelism == 0 {
                std::thread::available_parallelism().map(|n| n.get().saturating_sub(1).max(1)).unwrap_or(1)
            } else {
                parallelism as usize
            };
            let this_id = ctx.this();
            set_field(ctx.vm, this_id, "_parallelism", parallelism as u32);
            create_pool(ctx, this_id, parallelism, parallelism, usize::MAX, std::time::Duration::ZERO, true, false, 0, 0, 0);
            Some(Ok(None))
        }

        ("java/util/concurrent/FutureTask", "<init>") => {
            let this_id = ctx.this();
            let task_id = ctx.arg(1);
            if task_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let is_callable = ctx.sig.is_some_and(|sig| sig.contains("Callable"));
            let preset_result = if ctx.args.len() > 2 { Some(ctx.arg(2)) } else { None };
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("task".to_string(), task_id);
                fields.insert("taskIsCallable".to_string(), if is_callable { 1 } else { 0 });
                if let Some(result) = preset_result {
                    fields.insert("result".to_string(), result);
                }
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/FutureTask", "run") => {
            let this_id = ctx.this();
            let (task_id, is_callable, done, cancelled, running, preset_result) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("task").copied().unwrap_or(0),
                    fields.get("taskIsCallable").copied().unwrap_or(0) != 0,
                    fields.get(crate::vm::FIELD_DONE).copied().unwrap_or(0) != 0,
                    fields.get("cancelled").copied().unwrap_or(0) != 0,
                    fields.get("_running").copied().unwrap_or(0) != 0,
                    fields.get("result").copied().unwrap_or(0),
                ),
                _ => (0, false, true, false, false, 0),
            };
            if done || cancelled || running || task_id == 0 {
                return Some(Ok(None));
            }
            let runner = ctx.vm.current_thread_object();
            set_field(ctx.vm, this_id, "_running", 1);
            set_field(ctx.vm, this_id, "_runner", runner);
            let saved_exception = ctx.vm.caught_exception.take();
            let outcome = if is_callable {
                invoke_instance_method(ctx.vm, task_id, "call", &[])
            } else {
                invoke_instance_method(ctx.vm, task_id, "run", &[]).map(|_| preset_result as u64)
            };
            let captured = match &outcome {
                Ok(_) => {
                    ctx.vm.caught_exception = saved_exception;
                    0
                }
                Err(e) => {
                    let error_id = capture_exception(ctx.vm, e);
                    ctx.vm.caught_exception = saved_exception;
                    error_id
                }
            };
            set_field(ctx.vm, this_id, "_running", 0);
            set_field(ctx.vm, this_id, "_runner", 0);
            if field_u32(ctx.vm, this_id, "cancelled") == 0
                && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                match outcome {
                    Ok(value) => fields.insert("result".to_string(), value as u32),
                    Err(_) => fields.insert("error".to_string(), captured),
                };
                fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/Future", crate::vm::METHOD_GET)
        | ("java/util/concurrent/FutureTask", crate::vm::METHOD_GET) => {
            let timeout = if ctx.sig.is_some_and(|sig| sig.contains("TimeUnit")) {
                match time_unit_duration(ctx, ctx.arg_u64(1) as i64, ctx.arg(3)) {
                    Ok(duration) => Some(duration),
                    Err(e) => return Some(Err(e)),
                }
            } else {
                None
            };
            match future_get(ctx, timeout) {
                Ok(value) => Some(Ok(Some(value))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/concurrent/Future", "isDone")
        | ("java/util/concurrent/FutureTask", "isDone") => {
            let (done, cancelled, _, _) = future_state(ctx.vm, ctx.this());
            Some(ctx.ok_bool(done || cancelled))
        }

        ("java/util/concurrent/Future", "cancel")
        | ("java/util/concurrent/FutureTask", "cancel") => {
            let this_id = ctx.this();
            let may_interrupt = ctx.arg(1) != 0;
            let cancelled = cancel_future(ctx, this_id, may_interrupt);
            Some(ctx.ok_bool(cancelled))
        }

        ("java/util/concurrent/Future", "isCancelled")
        | ("java/util/concurrent/FutureTask", "isCancelled") => {
            let cancelled = field_u32(ctx.vm, ctx.this(), "cancelled") != 0;
            Some(ctx.ok_bool(cancelled))
        }

        ("java/util/concurrent/Delayed", "getDelay")
        | ("java/util/concurrent/ScheduledFuture", "getDelay")
        | ("java/util/concurrent/ScheduledFutureTask", "getDelay") => {
            let unit_id = ctx.arg(1);
            if unit_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let ordinal = match ctx.vm.heap.get(unit_id) {
                Some(DalvikObject::Instance { class_name, fields }) if super::super::common::clean_class_name(class_name) == "java/util/concurrent/TimeUnit" => fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(2),
                _ => return Some(Err("java.lang.ClassCastException: argument is not a java.util.concurrent.TimeUnit".to_string())),
            };
            let nanos_per_unit: i64 = match ordinal {
                0 => 1,
                1 => 1_000,
                2 => 1_000_000,
                3 => 1_000_000_000,
                4 => 60_000_000_000,
                5 => 3_600_000_000_000,
                _ => 86_400_000_000_000,
            };
            let remaining = scheduled_remaining_nanos(ctx.vm, ctx.this());
            Some(ctx.ok_val((remaining / nanos_per_unit) as u64))
        }

        ("java/util/concurrent/Delayed", "compareTo")
        | ("java/util/concurrent/ScheduledFutureTask", "compareTo") => {
            let other_id = ctx.arg(1);
            if other_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let mine = scheduled_remaining_nanos(ctx.vm, ctx.this());
            let other = scheduled_remaining_nanos(ctx.vm, other_id);
            Some(ctx.ok_val(mine.cmp(&other) as i32 as i64 as u64))
        }


        // CyclicBarrier: remaining count, generation, broken flag,
        // and the generation that broke, so waiters from a broken
        // or reset generation get BrokenBarrierException while a
        // later generation proceeds. The barrier action runs on
        // the last arriving thread; its exception breaks the
        // barrier and propagates to that thread.
        ("java/util/concurrent/CyclicBarrier", "<init>") => {
            let this_id = ctx.this();
            let parties = ctx.arg_i32(1);
            if parties <= 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }
            set_field(ctx.vm, this_id, "_cb_parties", parties as u32);
            set_field(ctx.vm, this_id, "_cb_remaining", parties as u32);
            set_field(ctx.vm, this_id, "_cb_generation", 0);
            set_field(ctx.vm, this_id, "_cb_broken", 0);
            set_field(ctx.vm, this_id, "_cb_broken_generation", u32::MAX);
            if ctx.args.len() > 2 {
                set_field(ctx.vm, this_id, "_cb_action", ctx.arg(2));
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/CyclicBarrier", "getParties")
        | ("java/util/concurrent/CyclicBarrier", "getNumberWaiting")
        | ("java/util/concurrent/CyclicBarrier", "isBroken")
        | ("java/util/concurrent/CyclicBarrier", "reset") => {
            let this_id = ctx.this();
            let parties = field_u32(ctx.vm, this_id, "_cb_parties") as i32;
            match ctx.method {
                "getParties" => Some(Ok(Some(parties as u64))),
                "getNumberWaiting" => {
                    let remaining = field_u32(ctx.vm, this_id, "_cb_remaining") as i32;
                    Some(Ok(Some((parties - remaining).max(0) as u64)))
                }
                "isBroken" => Some(ctx.ok_bool(field_u32(ctx.vm, this_id, "_cb_broken") != 0)),
                _ => {
                    let generation = field_u32(ctx.vm, this_id, "_cb_generation");
                    let remaining = field_u32(ctx.vm, this_id, "_cb_remaining") as i32;
                    if remaining < parties {
                        set_field(ctx.vm, this_id, "_cb_broken_generation", generation);
                    }
                    set_field(ctx.vm, this_id, "_cb_generation", generation.wrapping_add(1));
                    set_field(ctx.vm, this_id, "_cb_remaining", parties as u32);
                    set_field(ctx.vm, this_id, "_cb_broken", 0);
                    Some(Ok(None))
                }
            }
        }

        ("java/util/concurrent/CyclicBarrier", "await") => {
            let this_id = ctx.this();
            let timed = ctx.sig.is_some_and(|sig| sig.contains("TimeUnit"));
            let deadline = if timed {
                match timed_deadline(ctx, 1) {
                    Ok(deadline) => deadline,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                None
            };
            if field_u32(ctx.vm, this_id, "_cb_broken") != 0 {
                return Some(Err("java.util.concurrent.BrokenBarrierException".to_string()));
            }
            let parties = field_u32(ctx.vm, this_id, "_cb_parties") as i32;
            let generation = field_u32(ctx.vm, this_id, "_cb_generation");
            let remaining = field_u32(ctx.vm, this_id, "_cb_remaining") as i32 - 1;
            let index = remaining;
            if remaining == 0 {
                set_field(ctx.vm, this_id, "_cb_remaining", parties as u32);
                set_field(ctx.vm, this_id, "_cb_generation", generation.wrapping_add(1));
                let action = field_u32(ctx.vm, this_id, "_cb_action");
                if action != 0
                    && let Err(e) = invoke_instance_method(ctx.vm, action, "run", &[]) {
                    set_field(ctx.vm, this_id, "_cb_broken", 1);
                    set_field(ctx.vm, this_id, "_cb_broken_generation", generation);
                    return Some(Err(e));
                }
                return Some(Ok(Some(0)));
            }
            set_field(ctx.vm, this_id, "_cb_remaining", remaining as u32);
            loop {
                if field_u32(ctx.vm, this_id, "_cb_generation") != generation {
                    if field_u32(ctx.vm, this_id, "_cb_broken_generation") == generation {
                        return Some(Err("java.util.concurrent.BrokenBarrierException".to_string()));
                    }
                    return Some(Ok(Some(index as u64)));
                }
                match poll_wait(ctx, deadline) {
                    Ok(true) => {}
                    Ok(false) => {
                        set_field(ctx.vm, this_id, "_cb_broken", 1);
                        set_field(ctx.vm, this_id, "_cb_broken_generation", generation);
                        set_field(ctx.vm, this_id, "_cb_generation", generation.wrapping_add(1));
                        set_field(ctx.vm, this_id, "_cb_remaining", parties as u32);
                        return Some(Err("java.util.concurrent.TimeoutException".to_string()));
                    }
                    Err(e) => {
                        set_field(ctx.vm, this_id, "_cb_broken", 1);
                        set_field(ctx.vm, this_id, "_cb_broken_generation", generation);
                        set_field(ctx.vm, this_id, "_cb_generation", generation.wrapping_add(1));
                        set_field(ctx.vm, this_id, "_cb_remaining", parties as u32);
                        return Some(Err(e));
                    }
                }
            }
        }

        ("java/util/concurrent/CountDownLatch", "<init>") => {
            let this_id = ctx.this();
            let count = ctx.arg_i32(1);
            if count < 0 {
                return Some(Err("java.lang.IllegalArgumentException: count < 0".to_string()));
            }

            set_field(ctx.vm, this_id, crate::vm::FIELD_COUNT, count as u32);

            Some(Ok(None))
        }

        ("java/util/concurrent/CountDownLatch", "countDown") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as i32;
                if cur > 0 {
                    fields.insert(crate::vm::FIELD_COUNT.to_string(), (cur - 1) as u32);
                }
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/CountDownLatch", "getCount") => {
            let this_id = ctx.this();
            let val = field_u32(ctx.vm, this_id, crate::vm::FIELD_COUNT);

            Some(Ok(Some(val as i32 as i64 as u64)))
        }

        ("java/util/concurrent/locks/LockSupport", "park") => {
            ctx.vm.park_current_thread(None);
            Some(Ok(None))
        }

        ("java/util/concurrent/locks/LockSupport", "parkNanos") => {
            let nanos = if ctx.sig.is_some_and(|sig| sig.contains("Object")) { ctx.arg_u64(1) as i64 } else { ctx.arg_u64(0) as i64 };
            if nanos > 0 {
                ctx.vm.park_current_thread(Some(std::time::Duration::from_nanos(nanos as u64)));
            } else {
                ctx.vm.park_current_thread(Some(std::time::Duration::ZERO));
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/locks/LockSupport", "parkUntil") => {
            let deadline_ms = if ctx.sig.is_some_and(|sig| sig.contains("Object")) { ctx.arg_u64(1) as i64 } else { ctx.arg_u64(0) as i64 };
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            if deadline_ms > now_ms {
                ctx.vm.park_current_thread(Some(std::time::Duration::from_millis((deadline_ms - now_ms) as u64)));
            } else {
                ctx.vm.park_current_thread(Some(std::time::Duration::ZERO));
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/locks/LockSupport", "unpark") => {
            ctx.vm.unpark_thread(ctx.arg(0));
            Some(Ok(None))
        }

        ("java/util/concurrent/CountDownLatch", "await") => {
            let this_id = ctx.this();
            let deadline = match timed_deadline(ctx, 1) {
                Ok(deadline) => deadline,
                Err(e) => return Some(Err(e)),
            };

            loop {
                let val = field_u32(ctx.vm, this_id, crate::vm::FIELD_COUNT);

                if val == 0 {
                    return Some(Ok(Some(1)));
                }

                let thread_id = ctx.vm.current_thread_object();
                if ctx.vm.take_interrupted(thread_id) {
                    return Some(Err("java.lang.InterruptedException".to_string()));
                }

                if let Some(deadline) = deadline
                    && std::time::Instant::now() >= deadline {
                    return Some(Ok(Some(0)));
                }

                crate::threading::sleep_releasing(std::time::Duration::from_millis(1));
            }
        }

        _ => None,
    }
}

// Registered native bodies: registration resolves each declaring
// identity to exactly one of these through the one native route.

// Interface dispatch on a dex subclass of a native Runnable
// (FutureTask) resolves to the Runnable identity; run the
// receiver's own virtual run instead.
pub(crate) fn runnable_run<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let receiver = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => super::super::common::clean_class_name(class_name).to_string(),
        _ => String::new(),
    };
    if receiver.is_empty() || receiver == "java/lang/Runnable" {
        return Err("java.lang.UnsatisfiedLinkError: dalvikvm: unimplemented native java.lang.Runnable.run()V".to_string());
    }
    invoke_instance_method(vm, this_id, "run", &[]).map(|_| None)
}

pub(crate) fn atomic_reference_get<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let val = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field(),
        _ => 0,
    };

    Ok(Some(val as u64))

}

pub(crate) fn atomic_reference_set<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, ATOMIC_REFERENCE_RECEIVERS)?;
    let val = args.get(1).copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        match fields.get_mut(crate::vm::FIELD_VALUE) { Some(v) => *v = val, None => { fields.insert(crate::vm::FIELD_VALUE.to_string(), val); } }
    }

    Ok(None)

}

pub(crate) fn atomic_reference_get_and_set<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, ATOMIC_REFERENCE_RECEIVERS)?;
    let val = args.get(1).copied().unwrap_or(0);
    let mut old = 0;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        old = fields.value_field();
        match fields.get_mut(crate::vm::FIELD_VALUE) { Some(v) => *v = val, None => { fields.insert(crate::vm::FIELD_VALUE.to_string(), val); } }
    }

    Ok(Some(old as u64))

}

pub(crate) fn atomic_reference_compare_and_set<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, ATOMIC_REFERENCE_RECEIVERS)?;
    let expect = args.get(1).copied().unwrap_or(0);
    let update = args.get(2).copied().unwrap_or(0);
    let mut swapped = false;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id)
        && fields.value_field() == expect {
        match fields.get_mut(crate::vm::FIELD_VALUE) { Some(v) => *v = update, None => { fields.insert(crate::vm::FIELD_VALUE.to_string(), update); } }
        swapped = true;
    }

    Ok(Some(if swapped { 1 } else { 0 }))

}
