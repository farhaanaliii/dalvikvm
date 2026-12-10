use crate::interp::invoke_instance_method;
use crate::vm::DalvikObject;
use super::super::context::NativeContext;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
        ("java/util/concurrent/atomic/AtomicInteger", "<init>") => {
            let this_id = ctx.this();
            let initial = if ctx.args.len() > 1 { ctx.arg_i32(1) as u32 } else { 0 };
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), initial);
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "get") => {
            let this_id = ctx.this();
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0),
                _ => 0,
            };
            Some(Ok(Some(val as i32 as i64 as u64)))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "set")
        | ("java/util/concurrent/atomic/AtomicInteger", "lazySet") => {
            let this_id = ctx.this();
            let val = ctx.arg_i32(1) as u32;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), val);
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "getAndSet") => {
            let this_id = ctx.this();
            let new_val = ctx.arg_i32(1) as u32;
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                old_val = fields.get("value").copied().unwrap_or(0);
                fields.insert("value".to_string(), new_val);
            }
            Some(Ok(Some(old_val as i32 as i64 as u64)))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicInteger", "weakCompareAndSet") => {
            let this_id = ctx.this();
            let expect = ctx.arg_i32(1) as u32;
            let update = ctx.arg_i32(2) as u32;
            let mut swapped = false;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get("value").copied().unwrap_or(0);
                if cur == expect {
                    fields.insert("value".to_string(), update);
                    swapped = true;
                }
            }
            Some(Ok(Some(if swapped { 1 } else { 0 })))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "getAndIncrement") => {
            let this_id = ctx.this();
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get("value").copied().unwrap_or(0) as i32;
                old_val = cur;
                fields.insert("value".to_string(), cur.wrapping_add(1) as u32);
            }
            Some(Ok(Some(old_val as i32 as i64 as u64)))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "getAndDecrement") => {
            let this_id = ctx.this();
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get("value").copied().unwrap_or(0) as i32;
                old_val = cur;
                fields.insert("value".to_string(), cur.wrapping_sub(1) as u32);
            }
            Some(Ok(Some(old_val as i32 as i64 as u64)))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "getAndAdd") => {
            let this_id = ctx.this();
            let delta = ctx.arg_i32(1);
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get("value").copied().unwrap_or(0) as i32;
                old_val = cur;
                fields.insert("value".to_string(), cur.wrapping_add(delta) as u32);
            }
            Some(Ok(Some(old_val as i32 as i64 as u64)))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "incrementAndGet") => {
            let this_id = ctx.this();
            let mut new_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get("value").copied().unwrap_or(0) as i32;
                new_val = cur.wrapping_add(1);
                fields.insert("value".to_string(), new_val as u32);
            }
            Some(Ok(Some(new_val as i32 as i64 as u64)))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "decrementAndGet") => {
            let this_id = ctx.this();
            let mut new_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get("value").copied().unwrap_or(0) as i32;
                new_val = cur.wrapping_sub(1);
                fields.insert("value".to_string(), new_val as u32);
            }
            Some(Ok(Some(new_val as i32 as i64 as u64)))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "addAndGet") => {
            let this_id = ctx.this();
            let delta = ctx.arg_i32(1);
            let mut new_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get("value").copied().unwrap_or(0) as i32;
                new_val = cur.wrapping_add(delta);
                fields.insert("value".to_string(), new_val as u32);
            }
            Some(Ok(Some(new_val as i32 as i64 as u64)))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "intValue")
        | ("java/util/concurrent/atomic/AtomicInteger", "longValue") => {
            let this_id = ctx.this();
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0),
                _ => 0,
            };
            Some(Ok(Some(val as i32 as i64 as u64)))
        }
        ("java/util/concurrent/atomic/AtomicInteger", "toString") => {
            let this_id = ctx.this();
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) as i32,
                _ => 0,
            };
            let s = val.to_string();
            let sid = ctx.vm.heap.alloc_string(&s);
            Some(Ok(Some(sid as u64)))
        }

        // AtomicBoolean
        ("java/util/concurrent/atomic/AtomicBoolean", "<init>") => {
            let this_id = ctx.this();
            let initial = if ctx.args.len() > 1 && ctx.arg(1) != 0 { 1 } else { 0 };
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), initial);
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/atomic/AtomicBoolean", "get") => {
            let this_id = ctx.this();
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0),
                _ => 0,
            };
            Some(Ok(Some(if val != 0 { 1 } else { 0 })))
        }
        ("java/util/concurrent/atomic/AtomicBoolean", "set")
        | ("java/util/concurrent/atomic/AtomicBoolean", "lazySet") => {
            let this_id = ctx.this();
            let val = if ctx.arg(1) != 0 { 1 } else { 0 };
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), val);
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/atomic/AtomicBoolean", "getAndSet") => {
            let this_id = ctx.this();
            let new_val = if ctx.arg(1) != 0 { 1 } else { 0 };
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                old_val = fields.get("value").copied().unwrap_or(0);
                fields.insert("value".to_string(), new_val);
            }
            Some(Ok(Some(if old_val != 0 { 1 } else { 0 })))
        }
        ("java/util/concurrent/atomic/AtomicBoolean", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicBoolean", "weakCompareAndSet") => {
            let this_id = ctx.this();
            let expect = if ctx.arg(1) != 0 { 1 } else { 0 };
            let update = if ctx.arg(2) != 0 { 1 } else { 0 };
            let mut swapped = false;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get("value").copied().unwrap_or(0);
                if cur == expect {
                    fields.insert("value".to_string(), update);
                    swapped = true;
                }
            }
            Some(Ok(Some(if swapped { 1 } else { 0 })))
        }

        // AtomicLong
        ("java/util/concurrent/atomic/AtomicLong", "<init>") => {
            let this_id = ctx.this();
            let initial = if ctx.args.len() > 1 { ctx.arg_u64(1) } else { 0 };
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), (initial & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (initial >> 32) as u32);
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/atomic/AtomicLong", "get") => {
            let this_id = ctx.this();
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let lo = fields.get("value").copied().unwrap_or(0) as u64;
                    let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                    lo | (hi << 32)
                }
                _ => 0,
            };
            Some(Ok(Some(val)))
        }
        ("java/util/concurrent/atomic/AtomicLong", "set")
        | ("java/util/concurrent/atomic/AtomicLong", "lazySet") => {
            let this_id = ctx.this();
            let val = ctx.arg_u64(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), (val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (val >> 32) as u32);
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/atomic/AtomicLong", "getAndSet") => {
            let this_id = ctx.this();
            let new_val = ctx.arg_u64(1);
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get("value").copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                old_val = lo | (hi << 32);
                fields.insert("value".to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }
            Some(Ok(Some(old_val)))
        }
        ("java/util/concurrent/atomic/AtomicLong", "compareAndSet")
        | ("java/util/concurrent/atomic/AtomicLong", "weakCompareAndSet") => {
            let this_id = ctx.this();
            let expect = ctx.arg_u64(1);
            let update = ctx.arg_u64(3);
            let mut swapped = false;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get("value").copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                let cur = lo | (hi << 32);
                if cur == expect {
                    fields.insert("value".to_string(), (update & 0xffffffff) as u32);
                    fields.insert("value_hi".to_string(), (update >> 32) as u32);
                    swapped = true;
                }
            }
            Some(Ok(Some(if swapped { 1 } else { 0 })))
        }
        ("java/util/concurrent/atomic/AtomicLong", "getAndIncrement") => {
            let this_id = ctx.this();
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get("value").copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                old_val = lo | (hi << 32);
                let new_val = old_val.wrapping_add(1);
                fields.insert("value".to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }
            Some(Ok(Some(old_val)))
        }
        ("java/util/concurrent/atomic/AtomicLong", "getAndDecrement") => {
            let this_id = ctx.this();
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get("value").copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                old_val = lo | (hi << 32);
                let new_val = old_val.wrapping_sub(1);
                fields.insert("value".to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }
            Some(Ok(Some(old_val)))
        }
        ("java/util/concurrent/atomic/AtomicLong", "getAndAdd") => {
            let this_id = ctx.this();
            let delta = ctx.arg_u64(1) as i64;
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get("value").copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                old_val = lo | (hi << 32);
                let new_val = (old_val as i64).wrapping_add(delta) as u64;
                fields.insert("value".to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }
            Some(Ok(Some(old_val)))
        }
        ("java/util/concurrent/atomic/AtomicLong", "incrementAndGet") => {
            let this_id = ctx.this();
            let mut new_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get("value").copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                let cur = lo | (hi << 32);
                new_val = cur.wrapping_add(1);
                fields.insert("value".to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }
            Some(Ok(Some(new_val)))
        }
        ("java/util/concurrent/atomic/AtomicLong", "decrementAndGet") => {
            let this_id = ctx.this();
            let mut new_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get("value").copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                let cur = lo | (hi << 32);
                new_val = cur.wrapping_sub(1);
                fields.insert("value".to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }
            Some(Ok(Some(new_val)))
        }
        ("java/util/concurrent/atomic/AtomicLong", "addAndGet") => {
            let this_id = ctx.this();
            let delta = ctx.arg_u64(1) as i64;
            let mut new_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get("value").copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                let cur = lo | (hi << 32);
                new_val = (cur as i64).wrapping_add(delta) as u64;
                fields.insert("value".to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }
            Some(Ok(Some(new_val)))
        }
        ("java/util/concurrent/atomic/AtomicLong", "longValue") => {
            let this_id = ctx.this();
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let lo = fields.get("value").copied().unwrap_or(0) as u64;
                    let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                    lo | (hi << 32)
                }
                _ => 0,
            };
            Some(Ok(Some(val)))
        }

        // AtomicReference
        ("java/util/concurrent/atomic/AtomicReference", "<init>") => {
            let this_id = ctx.this();
            let initial = if ctx.args.len() > 1 { ctx.arg(1) } else { 0 };
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), initial);
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/atomic/AtomicReference", "get") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get("value").copied().unwrap_or(0) as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/concurrent/atomic/AtomicReference", "set")
        | ("java/util/concurrent/atomic/AtomicReference", "lazySet") => {
            let this_id = ctx.this();
            let val_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), val_id);
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/atomic/AtomicReference", "getAndSet") => {
            let this_id = ctx.this();
            let new_val = ctx.arg(1);
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                old_val = fields.get("value").copied().unwrap_or(0);
                fields.insert("value".to_string(), new_val);
            }
            Some(Ok(Some(old_val as u64)))
        }
        ("java/util/concurrent/atomic/AtomicReference", "compareAndSet") => {
            let this_id = ctx.this();
            let expect_id = ctx.arg(1);
            let update_id = ctx.arg(2);
            let mut swapped = false;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get("value").copied().unwrap_or(0);
                if cur == expect_id {
                    fields.insert("value".to_string(), update_id);
                    swapped = true;
                }
            }
            Some(Ok(Some(if swapped { 1 } else { 0 })))
        }
        ("java/util/concurrent/ConcurrentLinkedQueue", "poll") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.get("_size").copied().unwrap_or(0);
                if size > 0 {
                    let val = fields.get("elem_0").copied().unwrap_or(0);
                    for i in 1..size {
                        if let Some(&v) = fields.get(&format!("elem_{}", i)) {
                            fields.insert(format!("elem_{}", i - 1), v);
                        }
                    }
                    fields.remove(&format!("elem_{}", size - 1));
                    fields.insert("_size".to_string(), size - 1);
                    return Some(Ok(Some(val as u64)));
                }
            }
            Some(Ok(Some(0)))
        }
        ("java/util/concurrent/Executors", "newWorkStealingPool")
        | ("java/util/concurrent/Executors", "newFixedThreadPool")
        | ("java/util/concurrent/Executors", "newCachedThreadPool")
        | ("java/util/concurrent/Executors", "newSingleThreadExecutor") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/concurrent/ExecutorService;"),
                fields: crate::fast_hash::FastHashMap::default().into(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/concurrent/Executor", "execute")
        | ("java/util/concurrent/ExecutorService", "execute")
        | ("java/util/concurrent/AbstractExecutorService", "execute")
        | ("java/util/concurrent/ThreadPoolExecutor", "execute")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "execute") => {
            let task_id = ctx.arg(1);
            if task_id != 0 {
                if let Err(e) = invoke_instance_method(ctx.vm, task_id, "run", &[]) {
                    return Some(Err(e));
                }
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/ExecutorService", "submit")
        | ("java/util/concurrent/AbstractExecutorService", "submit")
        | ("java/util/concurrent/ThreadPoolExecutor", "submit")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "submit") => {
            let task_id = ctx.arg(1);
            let is_callable = ctx.sig.map_or(false, |s| s.contains("Callable"));
            let result = if is_callable {
                match invoke_instance_method(ctx.vm, task_id, "call", &[]) {
                    Ok(val) => val as u32,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                if task_id != 0 {
                    if let Err(e) = invoke_instance_method(ctx.vm, task_id, "run", &[]) {
                        return Some(Err(e));
                    }
                }
                0
            };
            let mut fields = crate::fast_hash::FastHashMap::default();
            fields.insert("result".to_string(), result);
            fields.insert("done".to_string(), 1);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/concurrent/FutureTask;"),
                fields: fields.into(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/concurrent/ExecutorService", "shutdown")
        | ("java/util/concurrent/ExecutorService", "shutdownNow")
        | ("java/util/concurrent/AbstractExecutorService", "shutdown")
        | ("java/util/concurrent/AbstractExecutorService", "shutdownNow")
        | ("java/util/concurrent/ThreadPoolExecutor", "shutdown")
        | ("java/util/concurrent/ThreadPoolExecutor", "shutdownNow")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "shutdown")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "shutdownNow") => Some(Ok(None)),
        ("java/util/concurrent/ExecutorService", "awaitTermination")
        | ("java/util/concurrent/AbstractExecutorService", "awaitTermination")
        | ("java/util/concurrent/ThreadPoolExecutor", "awaitTermination")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "awaitTermination") => {
            Some(Ok(Some(1)))
        }
        ("java/util/concurrent/ExecutorService", "isShutdown")
        | ("java/util/concurrent/AbstractExecutorService", "isShutdown")
        | ("java/util/concurrent/ThreadPoolExecutor", "isShutdown")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "isShutdown")
        | ("java/util/concurrent/ExecutorService", "isTerminated")
        | ("java/util/concurrent/AbstractExecutorService", "isTerminated")
        | ("java/util/concurrent/ThreadPoolExecutor", "isTerminated")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "isTerminated") => {
            Some(Ok(Some(1)))
        }
        ("java/util/concurrent/ThreadPoolExecutor$CallerRunsPolicy", "rejectedExecution")
        | ("java/util/concurrent/RejectedExecutionHandler", "rejectedExecution") => {
            let task_id = ctx.arg(1);
            if task_id != 0 {
                if let Err(e) = invoke_instance_method(ctx.vm, task_id, "run", &[]) {
                    return Some(Err(e));
                }
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/Phaser", "register")
        | ("java/util/concurrent/Phaser", "arriveAndAwaitAdvance")
        | ("java/util/concurrent/Phaser", "arriveAndDeregister")
        | ("java/util/concurrent/Phaser", "arrive") => Some(Ok(Some(0))),
        ("java/util/concurrent/locks/ReadWriteLock", "readLock")
        | ("java/util/concurrent/locks/ReadWriteLock", "writeLock")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock", "readLock")
        | ("java/util/concurrent/locks/ReentrantReadWriteLock", "writeLock") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/concurrent/locks/Lock;"),
                fields: crate::fast_hash::FastHashMap::default().into(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/concurrent/locks/Lock", "lock")
        | ("java/util/concurrent/locks/Lock", "unlock") => Some(Ok(None)),
        ("java/util/concurrent/locks/Lock", "tryLock") => Some(Ok(Some(1))),
        ("java/util/concurrent/Future", "get")
        | ("java/util/concurrent/FutureTask", "get") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get("result").copied().unwrap_or(0) as u64)));
            }
            Some(Ok(Some(0)))
        }
        ("java/util/concurrent/Future", "isDone")
        | ("java/util/concurrent/FutureTask", "isDone") => Some(Ok(Some(1))),
        ("java/util/concurrent/CountDownLatch", "<init>") => {
            let this_id = ctx.this();
            let count = ctx.arg_i32(1);
            if count < 0 {
                return Some(Err("java.lang.IllegalArgumentException: count < 0".to_string()));
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("count".to_string(), count as u32);
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/CountDownLatch", "countDown") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get("count").copied().unwrap_or(0) as i32;
                if cur > 0 {
                    fields.insert("count".to_string(), (cur - 1) as u32);
                }
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/CountDownLatch", "getCount") => {
            let this_id = ctx.this();
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("count").copied().unwrap_or(0),
                _ => 0,
            };
            Some(Ok(Some(val as i32 as i64 as u64)))
        }
        ("java/util/concurrent/locks/LockSupport", "park") => {
            crate::threading::yield_releasing();
            Some(Ok(None))
        }
        ("java/util/concurrent/locks/LockSupport", "parkNanos") => {
            let nanos = if ctx.sig.map_or(false, |sig| sig.contains("Object")) { ctx.arg_u64(1) as i64 } else if ctx.args.len() >= 2 { ctx.arg_u64(0) as i64 } else { 0 };
            if nanos > 0 {
                crate::threading::sleep_releasing(std::time::Duration::from_nanos(nanos as u64));
            } else {
                crate::threading::yield_releasing();
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/locks/LockSupport", "parkUntil") => {
            let deadline_ms = if ctx.sig.map_or(false, |sig| sig.contains("Object")) { ctx.arg_u64(1) as i64 } else if ctx.args.len() >= 2 { ctx.arg_u64(0) as i64 } else { 0 };
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            if deadline_ms > now_ms {
                crate::threading::sleep_releasing(std::time::Duration::from_millis((deadline_ms - now_ms) as u64));
            } else {
                crate::threading::yield_releasing();
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/locks/LockSupport", "unpark") => Some(Ok(None)),
        ("java/util/concurrent/CountDownLatch", "await") => {
            let this_id = ctx.this();
            let deadline = if ctx.sig.map_or(false, |s| s.contains("TimeUnit")) {
                let timeout = ctx.arg_u64(1) as i64;
                let unit_id = ctx.arg(3);
                let ordinal = match ctx.vm.heap.get(unit_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get("ordinal").copied().unwrap_or(2),
                    _ => 2,
                };
                let nanos_per_unit: u64 = match ordinal {
                    0 => 1,
                    1 => 1_000,
                    2 => 1_000_000,
                    3 => 1_000_000_000,
                    4 => 60_000_000_000,
                    5 => 3_600_000_000_000,
                    _ => 86_400_000_000_000,
                };
                if timeout <= 0 {
                    Some(std::time::Instant::now())
                } else {
                    Some(std::time::Instant::now() + std::time::Duration::from_nanos((timeout as u64).saturating_mul(nanos_per_unit)))
                }
            } else {
                None
            };
            loop {
                let val = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get("count").copied().unwrap_or(0),
                    _ => 0,
                };
                if val == 0 {
                    return Some(Ok(Some(1)));
                }
                if let Some(deadline) = deadline {
                    if std::time::Instant::now() >= deadline {
                        return Some(Ok(Some(0)));
                    }
                }
                crate::threading::sleep_releasing(std::time::Duration::from_millis(1));
            }
        }
        _ => None,
    }
}
