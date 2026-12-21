use crate::interp::invoke_instance_method;
use crate::native::bodies::{check_receiver, ATOMIC_REFERENCE_RECEIVERS};
use crate::vm::{CollKind, ConditionOutcome, DalvikObject};

use super::super::call::NativeCall;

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

fn executor_is_shutdown(ctx: &NativeCall) -> bool {
    match ctx.vm.heap.get(ctx.this()) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_SHUTDOWN).copied().unwrap_or(0) != 0,
        _ => false,
    }
}

fn executor_mark_shutdown(ctx: &mut NativeCall) {
    let this_id = ctx.this();
    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
        fields.insert(crate::vm::FIELD_SHUTDOWN.to_string(), 1);
    }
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
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_PERMITS.to_string(), permits as u32);
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/Semaphore", "acquire")
        | ("java/util/concurrent/Semaphore", "acquireUninterruptibly")
        | ("java/util/concurrent/Semaphore", "tryAcquire") => {
            let this_id = ctx.this();
            let requested = if ctx.args.len() > 1 && ctx.sig.map_or(false, |sig| sig.starts_with("(I")) {
                ctx.arg_i32(1)
            } else {
                1
            };

            if requested < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            let permits = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_PERMITS).copied().unwrap_or(0) as i32,
                _ => 0,
            };

            if permits < requested {
                if ctx.method == "tryAcquire" {
                    return Some(ctx.ok_bool(false));
                }

                return Some(Err("java.lang.InterruptedException".to_string()));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_PERMITS.to_string(), (permits - requested) as u32);
            }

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
            let permits = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_PERMITS).copied().unwrap_or(0),
                _ => 0,
            };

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

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_CAPACITY.to_string(), capacity as u32);
            }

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

        ("java/util/concurrent/ArrayBlockingQueue", "offer")
        | ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_ADD)
        | ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_PUT) => {
            let this_id = ctx.this();
            let elem = ctx.arg(1);
            if elem == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let capacity = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_CAPACITY).copied().unwrap_or(0) as usize,
                _ => 0,
            };

            let size = ctx.vm.heap.coll(this_id).map(|coll| coll.elems.len()).unwrap_or(0);
            if size >= capacity {
                return match ctx.method {
                    "offer" => Some(ctx.ok_bool(false)),
                    crate::vm::METHOD_ADD => Some(Err("java.lang.IllegalStateException: Queue full".to_string())),
                    _ => Some(Err("java.lang.InterruptedException".to_string())),
                };
            }

            if let Some(coll) = ctx.vm.heap.ensure_coll(this_id, CollKind::List) { coll.bump_version_append(); coll.elems.push(elem); }
            if ctx.method == "offer" || ctx.method == crate::vm::METHOD_ADD {
                Some(ctx.ok_bool(true))
            } else {
                Some(Ok(None))
            }
        }

        ("java/util/concurrent/ArrayBlockingQueue", "poll")
        | ("java/util/concurrent/ArrayBlockingQueue", "take")
        | ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_REMOVE)
        | ("java/util/concurrent/ArrayBlockingQueue", "peek")
        | ("java/util/concurrent/ArrayBlockingQueue", "element") => {
            let this_id = ctx.this();
            let head = ctx.vm.heap.coll(this_id).and_then(|coll| coll.elems.first().copied()).unwrap_or(0);
            if head == 0 {
                return match ctx.method {
                    "poll" | "peek" => Some(Ok(Some(0))),
                    "take" => Some(Err("java.lang.InterruptedException".to_string())),
                    _ => Some(Err("java.util.NoSuchElementException".to_string())),
                };
            }

            if matches!(ctx.method, "poll" | "take" | crate::vm::METHOD_REMOVE) {
                if let Some(coll) = ctx.vm.heap.coll_mut(this_id) {
                    coll.bump_version();
                    coll.elems.remove(0);
                }
            }

            Some(Ok(Some(head as u64)))
        }

        ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_SIZE) => {
            let this_id = ctx.this();
            let size = ctx.vm.heap.coll(this_id).map(|coll| coll.elems.len()).unwrap_or(0);
            Some(Ok(Some(size as u64)))
        }

        ("java/util/concurrent/ArrayBlockingQueue", "remainingCapacity") => {
            let this_id = ctx.this();
            let capacity = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_CAPACITY).copied().unwrap_or(0) as usize,
                _ => 0,
            };

            let size = ctx.vm.heap.coll(this_id).map(|coll| coll.elems.len()).unwrap_or(0);
            Some(Ok(Some(capacity.saturating_sub(size) as u64)))
        }

        ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_IS_EMPTY) => {
            let this_id = ctx.this();
            let size = ctx.vm.heap.coll(this_id).map(|coll| coll.elems.len()).unwrap_or(0);
            Some(ctx.ok_bool(size == 0))
        }

        ("java/util/concurrent/ArrayBlockingQueue", crate::vm::METHOD_CLEAR) => {
            let this_id = ctx.this();
            if let Some(coll) = ctx.vm.heap.coll_mut(this_id) {
                coll.bump_version();
                coll.elems.clear();
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/atomic/AtomicInteger", "<init>") => {
            let this_id = ctx.this();
            let initial = if ctx.args.len() > 1 { ctx.arg_i32(1) as u32 } else { 0 };
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_VALUE.to_string(), initial);
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/atomic/AtomicInteger", crate::vm::METHOD_GET)
        | ("java/util/concurrent/atomic/AtomicInteger", "intValue")
        | ("java/util/concurrent/atomic/AtomicInteger", "longValue") => {
            let this_id = ctx.this();
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(val as i32 as i64 as u64)))
        }

        ("java/util/concurrent/atomic/AtomicInteger", "set")
        | ("java/util/concurrent/atomic/AtomicInteger", "lazySet") => {
            let this_id = ctx.this();
            let val = ctx.arg_i32(1) as u32;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_VALUE.to_string(), val);
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/atomic/AtomicInteger", "getAndSet") => {
            let this_id = ctx.this();
            let new_val = ctx.arg_i32(1) as u32;
            let mut old_val = 0;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                old_val = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), new_val);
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
                let cur = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
                if cur == expect {
                    fields.insert(crate::vm::FIELD_VALUE.to_string(), update);
                    swapped = true;
                }
            }

            Some(Ok(Some(if swapped { 1 } else { 0 })))
        }

        ("java/util/concurrent/atomic/AtomicInteger", "getAndIncrement") => {
            let this_id = ctx.this();
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as i32;
                old_val = cur;
                fields.insert(crate::vm::FIELD_VALUE.to_string(), cur.wrapping_add(1) as u32);
            }

            Some(Ok(Some(old_val as i32 as i64 as u64)))
        }

        ("java/util/concurrent/atomic/AtomicInteger", "getAndDecrement") => {
            let this_id = ctx.this();
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as i32;
                old_val = cur;
                fields.insert(crate::vm::FIELD_VALUE.to_string(), cur.wrapping_sub(1) as u32);
            }

            Some(Ok(Some(old_val as i32 as i64 as u64)))
        }

        ("java/util/concurrent/atomic/AtomicInteger", "getAndAdd") => {
            let this_id = ctx.this();
            let delta = ctx.arg_i32(1);
            let mut old_val = 0;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as i32;
                old_val = cur;
                fields.insert(crate::vm::FIELD_VALUE.to_string(), cur.wrapping_add(delta) as u32);
            }

            Some(Ok(Some(old_val as i32 as i64 as u64)))
        }

        ("java/util/concurrent/atomic/AtomicInteger", "incrementAndGet") => {
            let this_id = ctx.this();
            let mut new_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as i32;
                new_val = cur.wrapping_add(1);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), new_val as u32);
            }

            Some(Ok(Some(new_val as i32 as i64 as u64)))
        }

        ("java/util/concurrent/atomic/AtomicInteger", "decrementAndGet") => {
            let this_id = ctx.this();
            let mut new_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as i32;
                new_val = cur.wrapping_sub(1);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), new_val as u32);
            }

            Some(Ok(Some(new_val as i32 as i64 as u64)))
        }

        ("java/util/concurrent/atomic/AtomicInteger", "addAndGet") => {
            let this_id = ctx.this();
            let delta = ctx.arg_i32(1);
            let mut new_val = 0;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let cur = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as i32;
                new_val = cur.wrapping_add(delta);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), new_val as u32);
            }

            Some(Ok(Some(new_val as i32 as i64 as u64)))
        }

        ("java/util/concurrent/atomic/AtomicInteger", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as i32,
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
                fields.insert(crate::vm::FIELD_VALUE.to_string(), initial);
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/atomic/AtomicBoolean", crate::vm::METHOD_GET) => {
            let this_id = ctx.this();
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(if val != 0 { 1 } else { 0 })))
        }

        ("java/util/concurrent/atomic/AtomicBoolean", "set")
        | ("java/util/concurrent/atomic/AtomicBoolean", "lazySet") => {
            let this_id = ctx.this();
            let val = if ctx.arg(1) != 0 { 1 } else { 0 };
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_VALUE.to_string(), val);
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/atomic/AtomicBoolean", "getAndSet") => {
            let this_id = ctx.this();
            let new_val = if ctx.arg(1) != 0 { 1 } else { 0 };
            let mut old_val = 0;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                old_val = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), new_val);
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
                let cur = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
                if cur == expect {
                    fields.insert(crate::vm::FIELD_VALUE.to_string(), update);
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
                fields.insert(crate::vm::FIELD_VALUE.to_string(), (initial & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (initial >> 32) as u32);
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/atomic/AtomicLong", crate::vm::METHOD_GET) | ("java/util/concurrent/atomic/AtomicLong", "longValue") => {
            let this_id = ctx.this();
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let lo = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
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
                fields.insert(crate::vm::FIELD_VALUE.to_string(), (val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (val >> 32) as u32);
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/atomic/AtomicLong", "getAndSet") => {
            let this_id = ctx.this();
            let new_val = ctx.arg_u64(1);
            let mut old_val = 0;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                old_val = lo | (hi << 32);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), (new_val & 0xffffffff) as u32);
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
                let lo = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                let cur = lo | (hi << 32);

                if cur == expect {
                    fields.insert(crate::vm::FIELD_VALUE.to_string(), (update & 0xffffffff) as u32);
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
                let lo = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                old_val = lo | (hi << 32);

                let new_val = old_val.wrapping_add(1);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }

            Some(Ok(Some(old_val)))
        }

        ("java/util/concurrent/atomic/AtomicLong", "getAndDecrement") => {
            let this_id = ctx.this();
            let mut old_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                old_val = lo | (hi << 32);

                let new_val = old_val.wrapping_sub(1);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }

            Some(Ok(Some(old_val)))
        }

        ("java/util/concurrent/atomic/AtomicLong", "getAndAdd") => {
            let this_id = ctx.this();
            let delta = ctx.arg_u64(1) as i64;
            let mut old_val = 0;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                old_val = lo | (hi << 32);

                let new_val = (old_val as i64).wrapping_add(delta) as u64;
                fields.insert(crate::vm::FIELD_VALUE.to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }

            Some(Ok(Some(old_val)))
        }

        ("java/util/concurrent/atomic/AtomicLong", "incrementAndGet") => {
            let this_id = ctx.this();
            let mut new_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                let cur = lo | (hi << 32);
                new_val = cur.wrapping_add(1);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }

            Some(Ok(Some(new_val)))
        }

        ("java/util/concurrent/atomic/AtomicLong", "decrementAndGet") => {
            let this_id = ctx.this();
            let mut new_val = 0;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                let cur = lo | (hi << 32);
                new_val = cur.wrapping_sub(1);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }

            Some(Ok(Some(new_val)))
        }

        ("java/util/concurrent/atomic/AtomicLong", "addAndGet") => {
            let this_id = ctx.this();
            let delta = ctx.arg_u64(1) as i64;
            let mut new_val = 0;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let lo = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                let hi = fields.get("value_hi").copied().unwrap_or(0) as u64;
                let cur = lo | (hi << 32);
                new_val = (cur as i64).wrapping_add(delta) as u64;
                fields.insert(crate::vm::FIELD_VALUE.to_string(), (new_val & 0xffffffff) as u32);
                fields.insert("value_hi".to_string(), (new_val >> 32) as u32);
            }

            Some(Ok(Some(new_val)))
        }

        // AtomicReference
        ("java/util/concurrent/atomic/AtomicReference", "<init>") => {
            let this_id = ctx.this();
            let initial = if ctx.args.len() > 1 { ctx.arg(1) } else { 0 };
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_VALUE.to_string(), initial);
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/atomic/AtomicReference", crate::vm::METHOD_GET) => Some(atomic_reference_get(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/util/concurrent/atomic/AtomicReference", "set")
        | ("java/util/concurrent/atomic/AtomicReference", "lazySet") => {
            let this_id = ctx.this();
            let val_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_VALUE.to_string(), val_id);
            }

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

        ("java/util/concurrent/Executors", "newWorkStealingPool")
        | ("java/util/concurrent/Executors", "newFixedThreadPool")
        | ("java/util/concurrent/Executors", "newCachedThreadPool")
        | ("java/util/concurrent/Executors", "newSingleThreadExecutor")
        | ("java/util/concurrent/Executors", "newScheduledThreadPool")
        | ("java/util/concurrent/Executors", "newSingleThreadScheduledExecutor") => {
            let class_name = if ctx.method.contains("Scheduled") {
                "Ljava/util/concurrent/ScheduledThreadPoolExecutor;"
            } else {
                "Ljava/util/concurrent/ExecutorService;"
            };

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(class_name),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/Executor", "execute")
        | ("java/util/concurrent/ExecutorService", "execute")
        | ("java/util/concurrent/AbstractExecutorService", "execute")
        | ("java/util/concurrent/ThreadPoolExecutor", "execute")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "execute")
        | ("java/util/concurrent/ForkJoinPool", "execute") => {
            if executor_is_shutdown(ctx) {
                return Some(Err("java.util.concurrent.RejectedExecutionException: executor is shut down".to_string()));
            }

            let task_id = ctx.arg(1);
            if task_id != 0 {
                if let Err(e) = invoke_instance_method(ctx.vm, task_id, "run", &[]) {
                    return Some(Err(e));
                }
            }

            Some(Ok(None))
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
            let already_done = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_DONE).copied().unwrap_or(0) != 0,
                _ => false,
            };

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
            let already_done = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_DONE).copied().unwrap_or(0) != 0,
                _ => false,
            };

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
            let done = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_DONE).copied().unwrap_or(0) != 0,
                _ => false,
            };

            Some(ctx.ok_bool(done))
        }

        ("java/util/concurrent/CompletableFuture", "isCompletedExceptionally") => {
            let this_id = ctx.this();
            let failed = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("error").copied().unwrap_or(0) != 0,
                _ => false,
            };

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
                    if error == 0 {
                        if let Err(e) = invoke_instance_method(ctx.vm, function, crate::vm::METHOD_ACCEPT, &[result]) {
                            return Some(Err(e));
                        }
                    }

                    next_result = 0;
                }
                "thenRun" | "thenRunAsync" => {
                    if error == 0 {
                        if let Err(e) = invoke_instance_method(ctx.vm, function, "run", &[]) {
                            return Some(Err(e));
                        }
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

        ("java/util/concurrent/ExecutorService", "invokeAll")
        | ("java/util/concurrent/AbstractExecutorService", "invokeAll")
        | ("java/util/concurrent/ThreadPoolExecutor", "invokeAll")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "invokeAll") => {
            if executor_is_shutdown(ctx) {
                return Some(Err("java.util.concurrent.RejectedExecutionException: executor is shut down".to_string()));
            }

            let tasks = super::get_collection_items(ctx.vm, ctx.arg(1));
            let mut future_ids = Vec::new();
            for task_id in tasks {
                let result = match invoke_instance_method(ctx.vm, task_id, "call", &[]) {
                    Ok(val) => val as u32,
                    Err(e) => return Some(Err(e)),
                };

                let mut fields = crate::hash::InternalMap::default();
                fields.insert("result".to_string(), result);
                fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
                future_ids.push(ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/concurrent/FutureTask;"),
                    fields: fields.into(),
                }));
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

            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/ExecutorService", "invokeAny")
        | ("java/util/concurrent/AbstractExecutorService", "invokeAny")
        | ("java/util/concurrent/ThreadPoolExecutor", "invokeAny")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "invokeAny") => {
            if executor_is_shutdown(ctx) {
                return Some(Err("java.util.concurrent.RejectedExecutionException: executor is shut down".to_string()));
            }

            let tasks = super::get_collection_items(ctx.vm, ctx.arg(1));
            if tasks.is_empty() {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            match invoke_instance_method(ctx.vm, tasks[0], "call", &[]) {
                Ok(val) => Some(Ok(Some(val as u32 as u64))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/concurrent/ExecutorService", "submit")
        | ("java/util/concurrent/AbstractExecutorService", "submit")
        | ("java/util/concurrent/ThreadPoolExecutor", "submit")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "submit")
        | ("java/util/concurrent/ForkJoinPool", "submit")
        | ("java/util/concurrent/ScheduledExecutorService", "schedule")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "schedule") => {
            if executor_is_shutdown(ctx) {
                return Some(Err("java.util.concurrent.RejectedExecutionException: executor is shut down".to_string()));
            }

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

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("result".to_string(), result);
            fields.insert(crate::vm::FIELD_DONE.to_string(), 1);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/concurrent/FutureTask;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/ExecutorService", "shutdown")
        | ("java/util/concurrent/AbstractExecutorService", "shutdown")
        | ("java/util/concurrent/ThreadPoolExecutor", "shutdown")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "shutdown")
        | ("java/util/concurrent/ForkJoinPool", "shutdown")
        | ("java/util/concurrent/ScheduledExecutorService", "shutdown") => {
            executor_mark_shutdown(ctx);
            Some(Ok(None))
        }

        ("java/util/concurrent/ExecutorService", "shutdownNow")
        | ("java/util/concurrent/AbstractExecutorService", "shutdownNow")
        | ("java/util/concurrent/ThreadPoolExecutor", "shutdownNow")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "shutdownNow") => {
            executor_mark_shutdown(ctx);
            // Tasks run synchronously on submit, so nothing is ever
            // queued and the not-commenced list is always empty.
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/ExecutorService", "awaitTermination")
        | ("java/util/concurrent/AbstractExecutorService", "awaitTermination")
        | ("java/util/concurrent/ThreadPoolExecutor", "awaitTermination")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "awaitTermination")
        | ("java/util/concurrent/ForkJoinPool", "awaitTermination")
        | ("java/util/concurrent/ScheduledExecutorService", "awaitTermination") => {
            // Synchronous execution leaves no pending tasks, so a shut
            // down executor is already terminated; one that was never
            // shut down reports false instead of blocking.
            Some(Ok(Some(if executor_is_shutdown(ctx) { 1 } else { 0 })))
        }

        ("java/util/concurrent/ExecutorService", "isShutdown")
        | ("java/util/concurrent/AbstractExecutorService", "isShutdown")
        | ("java/util/concurrent/ThreadPoolExecutor", "isShutdown")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "isShutdown")
        | ("java/util/concurrent/ExecutorService", "isTerminated")
        | ("java/util/concurrent/AbstractExecutorService", "isTerminated")
        | ("java/util/concurrent/ThreadPoolExecutor", "isTerminated")
        | ("java/util/concurrent/ScheduledThreadPoolExecutor", "isTerminated")
        | ("java/util/concurrent/ForkJoinPool", "isShutdown")
        | ("java/util/concurrent/ForkJoinPool", "isTerminated") => {
            Some(Ok(Some(if executor_is_shutdown(ctx) { 1 } else { 0 })))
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
            // The same view object every call, so lock/unlock pairs
            // on the view exclude and release through the real Lock
            // semantics below instead of a fresh object per call.
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let field = if ctx.method == "readLock" { crate::vm::FIELD_READ_LOCK } else { crate::vm::FIELD_WRITE_LOCK };
            let cached = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(field).copied().unwrap_or(0),
                _ => 0,
            };

            if cached != 0 && ctx.vm.heap.get(cached).is_some() {
                return Some(Ok(Some(cached as u64)));
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/concurrent/locks/Lock;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(field.to_string(), id);
            }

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

        ("java/util/concurrent/locks/ReentrantLock", "lock")
        | ("java/util/concurrent/locks/Lock", "lock") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            match ctx.vm.acquire_reentrant_lock(this_id, false, None) {
                Ok(_) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/concurrent/locks/ReentrantLock", "lockInterruptibly")
        | ("java/util/concurrent/locks/Lock", "lockInterruptibly") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            match ctx.vm.acquire_reentrant_lock(this_id, true, None) {
                Ok(_) => Some(Ok(None)),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/concurrent/locks/ReentrantLock", "tryLock")
        | ("java/util/concurrent/locks/Lock", "tryLock") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            let timed = ctx.sig.map_or(ctx.args.len() > 1, |sig| sig.contains("TimeUnit"));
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

        ("java/util/concurrent/locks/ReentrantLock", "unlock")
        | ("java/util/concurrent/locks/Lock", "unlock") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(match ctx.vm.unlock_reentrant_lock(this_id) {
                Ok(()) => Ok(None),
                Err(e) => Err(e),
            })
        }

        ("java/util/concurrent/locks/ReentrantLock", "newCondition")
        | ("java/util/concurrent/locks/Lock", "newCondition") => {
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
                let name_id = match ctx.vm.heap.get(owner_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_NAME).copied().unwrap_or(0),
                    _ => 0,
                };

                let name = ctx.vm.heap.get_string(name_id).unwrap_or("");
                format!("[Locked by thread {}]", name)
            };

            let text = format!("{}@{:x}{}", receiver_class(ctx, this_id), this_id, state);
            Some(ctx.ok_string(&text))
        }

        ("java/util/concurrent/locks/Condition", "await")
        | ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "await") => {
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

        ("java/util/concurrent/locks/Condition", "awaitUninterruptibly")
        | ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "awaitUninterruptibly") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(match ctx.vm.condition_await(this_id, None, false) {
                Ok(_) => Ok(None),
                Err(e) => Err(e),
            })
        }

        ("java/util/concurrent/locks/Condition", "awaitNanos")
        | ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "awaitNanos") => {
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

        ("java/util/concurrent/locks/Condition", "awaitUntil")
        | ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "awaitUntil") => {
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

        ("java/util/concurrent/locks/Condition", "signal")
        | ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "signal") => {
            let this_id = match lock_receiver(ctx) {
                Ok(id) => id,
                Err(e) => return Some(Err(e)),
            };

            Some(match ctx.vm.condition_signal(this_id, false) {
                Ok(()) => Ok(None),
                Err(e) => Err(e),
            })
        }

        ("java/util/concurrent/locks/Condition", "signalAll")
        | ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "signalAll") => {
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
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/concurrent/ForkJoinPool;"),
                fields: crate::hash::InternalMap::default().into(),
            });
            ctx.vm.set_static_field("Ljava/util/concurrent/ForkJoinPool;", "commonPool", id as u64);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/concurrent/ForkJoinPool", "getParallelism") => {
            Some(Ok(Some(1)))
        }

        ("java/util/concurrent/ForkJoinPool", "<init>") => Some(Ok(None)),

        ("java/util/concurrent/FutureTask", "<init>") => {
            let this_id = ctx.this();
            let task_id = ctx.arg(1);
            if task_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let is_callable = ctx.sig.map_or(false, |sig| sig.contains("Callable"));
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
            let (task_id, is_callable, done) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("task").copied().unwrap_or(0),
                    fields.get("taskIsCallable").copied().unwrap_or(0) != 0,
                    fields.get(crate::vm::FIELD_DONE).copied().unwrap_or(0) != 0,
                ),
                _ => (0, false, true),
            };
            if done || task_id == 0 {
                return Some(Ok(None));
            }
            let outcome = if is_callable {
                invoke_instance_method(ctx.vm, task_id, "call", &[])
            } else {
                invoke_instance_method(ctx.vm, task_id, "run", &[]).map(|_| {
                    match ctx.vm.heap.get(this_id) {
                        Some(DalvikObject::Instance { fields, .. }) => fields.get("result").copied().unwrap_or(0) as u64,
                        _ => 0,
                    }
                })
            };
            match outcome {
                Ok(value) => {
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert("result".to_string(), value as u32);
                        fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
                    }
                    Some(Ok(None))
                }
                Err(e) => {
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
                    }
                    Some(Err(e))
                }
            }
        }

        ("java/util/concurrent/Future", crate::vm::METHOD_GET)
        | ("java/util/concurrent/FutureTask", crate::vm::METHOD_GET) => {
            let this_id = ctx.this();
            let (done, cancelled, result, task_id, is_callable) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get(crate::vm::FIELD_DONE).copied().unwrap_or(0) != 0,
                    fields.get("cancelled").copied().unwrap_or(0) != 0,
                    fields.get("result").copied().unwrap_or(0),
                    fields.get("task").copied().unwrap_or(0),
                    fields.get("taskIsCallable").copied().unwrap_or(0) != 0,
                ),
                _ => (true, false, 0, 0, false),
            };
            if cancelled {
                return Some(Err("java.util.concurrent.CancellationException".to_string()));
            }
            if done {
                return Some(Ok(Some(result as u64)));
            }
            if task_id != 0 {
                // Synchronous execution model: a get on an unrun task
                // runs it here instead of blocking forever.
                let outcome = if is_callable {
                    invoke_instance_method(ctx.vm, task_id, "call", &[])
                } else {
                    invoke_instance_method(ctx.vm, task_id, "run", &[]).map(|_| result as u64)
                };
                return match outcome {
                    Ok(value) => {
                        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                            fields.insert("result".to_string(), value as u32);
                            fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
                        }
                        Some(Ok(Some(value)))
                    }
                    Err(e) => Some(Err(e)),
                };
            }
            Some(Ok(Some(result as u64)))
        }

        ("java/util/concurrent/Future", "isDone")
        | ("java/util/concurrent/FutureTask", "isDone") => {
            let done = match ctx.vm.heap.get(ctx.this()) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get(crate::vm::FIELD_DONE).copied().unwrap_or(0) != 0
                        || fields.get("cancelled").copied().unwrap_or(0) != 0
                }
                _ => true,
            };
            Some(Ok(Some(if done { 1 } else { 0 })))
        }

        ("java/util/concurrent/Future", "cancel")
        | ("java/util/concurrent/FutureTask", "cancel") => {
            let this_id = ctx.this();
            let done = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_DONE).copied().unwrap_or(0) != 0,
                _ => true,
            };
            if done {
                return Some(Ok(Some(0)));
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("cancelled".to_string(), 1);
            }
            Some(Ok(Some(1)))
        }

        ("java/util/concurrent/Future", "isCancelled")
        | ("java/util/concurrent/FutureTask", "isCancelled") => {
            let cancelled = match ctx.vm.heap.get(ctx.this()) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("cancelled").copied().unwrap_or(0) != 0,
                _ => false,
            };
            Some(Ok(Some(if cancelled { 1 } else { 0 })))
        }

        ("java/util/concurrent/CountDownLatch", "<init>") => {
            let this_id = ctx.this();
            let count = ctx.arg_i32(1);
            if count < 0 {
                return Some(Err("java.lang.IllegalArgumentException: count < 0".to_string()));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_COUNT.to_string(), count as u32);
            }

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
            let val = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0),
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
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(2),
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
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0),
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

// Registered native bodies: registration resolves each declaring
// identity to exactly one of these through the one native route.

pub(crate) fn atomic_reference_get<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let val = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field(),
        _ => 0,
    };

    Ok(Some(val as u64))

}

pub(crate) fn atomic_reference_set<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, ATOMIC_REFERENCE_RECEIVERS)?;
    let val = args.get(1).copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        match fields.get_mut(crate::vm::FIELD_VALUE) { Some(v) => *v = val, None => { fields.insert(crate::vm::FIELD_VALUE.to_string(), val); } }
    }

    Ok(None)

}

pub(crate) fn atomic_reference_get_and_set<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn atomic_reference_compare_and_set<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, ATOMIC_REFERENCE_RECEIVERS)?;
    let expect = args.get(1).copied().unwrap_or(0);
    let update = args.get(2).copied().unwrap_or(0);
    let mut swapped = false;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        if fields.value_field() == expect {
            match fields.get_mut(crate::vm::FIELD_VALUE) { Some(v) => *v = update, None => { fields.insert(crate::vm::FIELD_VALUE.to_string(), update); } }
            swapped = true;
        }
    }

    Ok(Some(if swapped { 1 } else { 0 }))

}
