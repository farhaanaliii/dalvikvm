use crate::interp::invoke_instance_method;
use crate::vm::DalvikObject;
use super::super::context::NativeContext;

pub fn invoke(ctx: &mut NativeContext) -> Option<Result<Option<u64>, String>> {
    match (ctx.class, ctx.method) {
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
                class_name: "Ljava/util/concurrent/ExecutorService;".to_string(),
                fields: std::collections::HashMap::new(),
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/concurrent/ExecutorService", "submit") => {
            let task_id = ctx.arg(1);
            let is_callable = ctx.sig.map_or(false, |s| s.contains("Callable"));
            let result = if is_callable {
                match invoke_instance_method(ctx.vm, task_id, "call", &[]) {
                    Ok(val) => val as u32,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                if let Err(e) = invoke_instance_method(ctx.vm, task_id, "run", &[]) {
                    return Some(Err(e));
                }
                0
            };
            let mut fields = std::collections::HashMap::new();
            fields.insert("result".to_string(), result);
            fields.insert("done".to_string(), 1);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: "Ljava/util/concurrent/FutureTask;".to_string(),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }
        ("java/util/concurrent/ExecutorService", "execute") => {
            let task_id = ctx.arg(1);
            if let Err(e) = invoke_instance_method(ctx.vm, task_id, "run", &[]) {
                return Some(Err(e));
            }
            Some(Ok(None))
        }
        ("java/util/concurrent/ExecutorService", "shutdown")
        | ("java/util/concurrent/ExecutorService", "shutdownNow") => Some(Ok(None)),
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
        _ => None,
    }
}
