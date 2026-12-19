use std::borrow::Cow;
use std::sync::Arc;
use crate::dex::{CodeItem, DexFile, ProtoId};
use crate::opcode::{DecodedInsn, Opcode};
use crate::vm::{ArrayData, CallFrame, CalleeLayout, DalvikObject, InlineTarget, Vm, VmError};
use crate::native::common::clean_class_name;

fn print_exception_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

    *ENABLED.get_or_init(|| crate::vm::env_flag("DALVIKVM_PRINT_EX"))
}

fn debug_npe_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

    *ENABLED.get_or_init(|| crate::vm::env_flag("DALVIKVM_DEBUG_NPE"))
}

#[inline]
fn with_high_key<R>(field_name: &str, f: impl FnOnce(&str) -> R) -> R {
    if field_name.len() + 5 <= 64 {
        let mut buf = [0u8; 64];
        buf[..field_name.len()].copy_from_slice(field_name.as_bytes());
        buf[field_name.len()..field_name.len() + 5].copy_from_slice(b"_high");
        f(std::str::from_utf8(&buf[..field_name.len() + 5]).unwrap())
    } else {
        f(&format!("{}_high", field_name))
    }
}

#[inline]
pub fn ensure_class_initialized(vm: &mut Vm, class_name: &str) -> Result<(), String> {
    ensure_class_initialized_vm_error(vm, class_name).map_err(|e| e.into_message())
}

pub(crate) fn ensure_class_initialized_vm_error(vm: &mut Vm, class_name: &str) -> Result<(), VmError> {
    if vm.profiling {
        vm.profiler.class_init_checks += 1;
    }
    let cache_idx = ((class_name.as_ptr() as usize >> 4) ^ class_name.len()) & 511;
    if let Some(cached) = &vm.initialized_cache[cache_idx] {
        if *cached == class_name {
            return Ok(());
        }
    }
    if vm.initialized_classes.contains(class_name) {
        vm.initialized_cache[cache_idx] = Some(crate::vm::intern_class_name(class_name));
        return Ok(());
    }

    // Collect the superclass chain without publishing anything: a
    // class becomes visible as initialized only after its <clinit>
    // has completed. Publishing first (the old behavior) let another
    // thread use the class mid-initialization whenever the owner
    // blocked, slept, or was preempted inside <clinit>, and a failed
    // <clinit> left the class permanently "initialized". The visited
    // set keeps a hierarchy cycle terminating.
    let mut chain: Vec<(String, Option<(Arc<DexFile>, ProtoId, Arc<CodeItem>)>)> = Vec::new();
    let mut visited: Vec<String> = Vec::new();
    let mut current = class_name.to_string();
    loop {
        let desc: Cow<str> = if current.starts_with('L') && current.ends_with(';') {
            Cow::Borrowed(current.as_str())
        } else {
            Cow::Owned(format!("L{};", current.replace('.', "/")))
        };

        if visited.iter().any(|seen| seen == desc.as_ref()) {
            break;
        }
        visited.push(desc.to_string());

        let mut super_to_init = None;
        let mut found_clinit = None;
        for dex in &vm.dex_files {
            if let Some(def) = dex.find_class(desc.as_ref()) {
                if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                    if let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                        super_to_init = Some(super_name.to_string());
                    }
                }

                for m in &def.direct_methods {
                    if let Some((_, name, proto)) = dex.get_method(m.method_idx) {
                        if name == "<clinit>" {
                            if let Some(code) = &m.code {
                                found_clinit = Some((Arc::clone(dex), proto.clone(), code.clone()));
                                break;
                            }
                        }
                    }
                }

                break;
            }
        }

        chain.push((desc.into_owned(), found_clinit));
        match super_to_init {
            Some(super_name) => current = super_name,
            None => break,
        }
    }

    // Initialize superclass-first. Each class is claimed by one
    // thread; a concurrent initializer waits (releasing the GIL) and
    // then observes the published outcome, and a recursive request
    // from the owning thread returns immediately, per JVMS 5.5.
    let me = crate::threading::thread_key();
    let total = chain.len();
    for (position, (desc, found_clinit)) in chain.into_iter().rev().enumerate() {
        loop {
            if vm.initialized_classes.contains(desc.as_str()) {
                break;
            }

            if vm.class_init_failed.contains(desc.as_str()) {
                return Err(class_init_failed_error(vm, &desc).into());
            }

            match vm.class_initializing.get(desc.as_str()).copied() {
                Some(owner) if owner == me => break,
                Some(_) => crate::threading::sleep_releasing(std::time::Duration::from_millis(1)),
                None => {
                    vm.class_initializing.insert(desc.clone(), me);
                    let result = match &found_clinit {
                        Some((clinit_dex, proto, code)) => execute_method(vm, clinit_dex, &desc, "<clinit>", proto, code, &[]),
                        None => Ok(0),
                    };
                    vm.class_initializing.remove(desc.as_str());

                    match result {
                        Ok(_) => {
                            vm.initialized_classes.insert(desc.clone());
                            if position + 1 == total {
                                vm.initialized_classes.insert(class_name.to_string());
                                vm.initialized_cache[cache_idx] = Some(crate::vm::intern_class_name(class_name));
                            }
                        }
                        Err(inner) => {
                            vm.class_init_failed.insert(desc.clone());
                            let cause_id = vm.caught_exception.unwrap_or(0);
                            let mut fields = crate::hash::InternalMap::default();
                            if cause_id != 0 {
                                fields.insert("cause".to_string(), cause_id);
                                fields.insert("exception".to_string(), cause_id);
                            }

                            let msg_id = vm.heap.alloc_string(&inner);
                            fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), msg_id);
                            let ex_id = vm.heap.alloc(DalvikObject::Instance {
                                class_name: crate::vm::intern_class_name("Ljava/lang/ExceptionInInitializerError;"),
                                fields: fields.into(),
                            });

                            vm.record_exception_trace(ex_id);
                            vm.caught_exception = Some(ex_id);
                            return Err(vm.format_exception(ex_id).into());
                        }
                    }

                    break;
                }
            }
        }
    }

    Ok(())
}

// A class whose <clinit> already failed (or whose superclass failed)
// is erroneous: later active use throws NoClassDefFoundError instead
// of running against half-initialized statics.
fn class_init_failed_error(vm: &mut Vm, desc: &str) -> String {
    let clean = clean_class_name(desc).replace('/', ".");
    let message = format!("Could not initialize class {}", clean);
    let mut fields = crate::hash::InternalMap::default();
    let msg_id = vm.heap.alloc_string(&message);
    fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), msg_id);
    let ex_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/lang/NoClassDefFoundError;"),
        fields: fields.into(),
    });

    vm.record_exception_trace(ex_id);
    vm.caught_exception = Some(ex_id);
    vm.format_exception(ex_id)
}

fn callback_key(class_id: u32, method_name: &str, signature: Option<&str>) -> u64 {
    use std::hash::Hasher;

    let mut hasher = crate::hash::InternalHasher::default();
    hasher.write_u32(class_id);
    hasher.write_usize(method_name.as_ptr() as usize);
    hasher.write_usize(method_name.len());

    match signature {
        Some(sig) => {
            hasher.write_usize(sig.as_ptr() as usize);
            hasher.write_usize(sig.len());
        }
        None => hasher.write_usize(0),
    }

    hasher.finish()
}

#[inline(always)]
fn callback_direct_idx(class_id: u32, method_name: &str) -> usize {
    ((method_name.as_ptr() as usize >> 4) ^ (class_id as usize).wrapping_mul(0x9e3779b1)) & 1023
}

fn callback_lookup(vm: &Vm, class_id: u32, method_name: &str, signature: Option<&str>) -> Option<&'static crate::vm::CallbackTarget> {
    if let Some(entry) = &vm.callback_direct[callback_direct_idx(class_id, method_name)] {
        if entry.class_id == class_id && std::ptr::eq(&*entry.method, method_name) && entry.signature.as_deref() == signature {
            return Some(entry.target);
        }
        if entry.class_id == class_id && &*entry.method == method_name && entry.signature.as_deref() == signature {
            return Some(entry.target);
        }
    }
    let key = callback_key(class_id, method_name, signature);
    vm.callback_cache.get(&key)?.iter().find(|entry| entry.class_id == class_id && &*entry.method == method_name && entry.signature.as_deref() == signature).map(|entry| entry.target)
}

fn callback_insert(vm: &mut Vm, class_id: u32, method_name: &str, signature: Option<&str>, target: crate::vm::CallbackTarget) {
    if class_id == 0 {
        return;
    }

    let key = callback_key(class_id, method_name, signature);
    if vm.callback_cache.get(&key).map_or(false, |entries| entries.len() >= 8 || entries.iter().any(|entry| entry.class_id == class_id && &*entry.method == method_name && entry.signature.as_deref() == signature)) {
        return;
    }

    let entry = crate::vm::CallbackEntry {
        class_id,
        method: crate::vm::intern_string(method_name),
        signature: signature.map(crate::vm::intern_string),
        target: Box::leak(Box::new(target)),
    };

    let idx = callback_direct_idx(class_id, method_name);
    vm.callback_direct[idx] = Some(entry.clone());
    vm.callback_cache.entry(key).or_default().push(entry);
}

pub fn invoke_instance_method(
    vm: &mut Vm,
    this_id: u32,
    method_name: &str,
    args: &[u32],
) -> Result<u64, String> {
    invoke_instance_method_sig(vm, this_id, method_name, args, None)
}

fn execute_callback_target(vm: &mut Vm, target: &'static crate::vm::CallbackTarget, method_name: &str, signature: Option<&str>, args_len: usize, full_args: &[u32]) -> Option<Result<u64, VmError>> {
    match target {
        crate::vm::CallbackTarget::Direct(f) => {
            let f = *f;
            if vm.profiling {
                vm.profiler.callback_direct_hits += 1;
            }
            Some(match f(vm, full_args) {
                Ok(Some(v)) => Ok(v),
                Ok(None) => Ok(0),
                Err(e) => Err(e.into()),
            })
        }

        crate::vm::CallbackTarget::Native(nat_class, handler, sub) => {
            if vm.profiling {
                vm.profiler.callback_native_calls += 1;
            }
            Some(match crate::native::invoke_native_handled(vm, nat_class, method_name, "", signature, false, full_args, *handler, *sub) {
                Ok(Some(v)) => Ok(v),
                Ok(None) => Ok(0),
                Err(e) => Err(e.into()),
            })
        }

        crate::vm::CallbackTarget::Dex { dex, code, proto, param_slots, class_name: cached_class, pre, tiny, layout } => {
            if *param_slots as usize == args_len {
                if vm.profiling {
                    vm.profiler.callback_dex_calls += 1;
                }

                // SAFETY: BakedPre points into the PredecodedCode inside an Arc<CodeItem> held by the same target, so it outlives this use. Its contents are immutable except atomic cache cells.
                let pre_ref = unsafe { &*pre.0 };
                if vm.profiling && !tiny.supported {
                    vm.profiler.tiny_reject[tiny.bucket as usize] += 1;
                }

                if tiny.supported {
                    if let Some(res) = run_tiny_plan(vm, dex, code, pre_ref, tiny, cached_class, method_name, proto, CallArgs::contiguous(full_args)) {
                        if vm.profiling {
                            vm.profiler.tiny_inline_hits += 1;
                        }
                        return Some(res.inspect(|v| vm.return_val = *v));
                    }
                }

                Some(execute_method_nested(vm, dex, cached_class, method_name, proto, code, CallArgs::contiguous(full_args), pre_ref, *layout))
            } else {
                None
            }
        }
    }
}

// Composite andThen nodes (Function, Consumer, BiConsumer) are evaluated
// iteratively with an explicit pending stack: a guest-built chain or cycle
// must not consume host stack per node, because debug interpreter frames
// are large enough that a few hundred nested invokes overflow a small
// thread stack before any depth cap fires. The expansion cap turns a
// cycle into a catchable StackOverflowError; the re-entry cap covers a
// leaf callback that applies a composite again from inside itself.
fn invoke_and_then_chain(vm: &mut Vm, this_id: u32, class_desc: &str, method_name: &str, label: &str, args: &[u32], flow_result: bool) -> Result<u64, VmError> {
    thread_local! {
        static AND_THEN_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    let depth = AND_THEN_DEPTH.with(|cell| cell.get());
    if depth >= 256 {
        let ex_id = new_exception_id(vm, "Ljava/lang/StackOverflowError;", &format!("{}.andThen chain too deep", label));
        vm.caught_exception = Some(ex_id);
        return Err(format!("java.lang.StackOverflowError: {}.andThen chain too deep", label).into());
    }

    AND_THEN_DEPTH.with(|cell| cell.set(depth + 1));
    let result = invoke_and_then_chain_inner(vm, this_id, class_desc, method_name, label, args, flow_result);
    AND_THEN_DEPTH.with(|cell| cell.set(depth));
    result
}

fn invoke_and_then_chain_inner(vm: &mut Vm, this_id: u32, class_desc: &str, method_name: &str, label: &str, args: &[u32], flow_result: bool) -> Result<u64, VmError> {
    let mut pending_after: Vec<u32> = Vec::new();
    let mut current_id = this_id;
    let mut current_args = [0u32; 2];
    current_args[..args.len()].copy_from_slice(args);
    let mut expansions = 0usize;

    loop {
        let node = match vm.heap.get(current_id) {
            Some(crate::vm::DalvikObject::Instance { class_name, fields, .. }) if &**class_name == class_desc && !vm.heap.has_object_flag(current_id, 1) => {
                Some((fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0), fields.get(crate::vm::FIELD_AFTER).copied().unwrap_or(0)))
            }
            _ => None,
        };

        if let Some((first_id, after_id)) = node {
            expansions += 1;
            if expansions > 10_000 {
                let ex_id = new_exception_id(vm, "Ljava/lang/StackOverflowError;", &format!("{}.andThen chain too deep", label));
                vm.caught_exception = Some(ex_id);
                return Err(format!("java.lang.StackOverflowError: {}.andThen chain too deep", label).into());
            }

            pending_after.push(after_id);
            current_id = first_id;
            continue;
        }

        let value = invoke_instance_method_sig_vm_error(vm, current_id, method_name, &current_args[..args.len()], None)?;

        match pending_after.pop() {
            Some(after_id) => {
                if flow_result {
                    current_args[0] = value as u32;
                }

                current_id = after_id;
            }
            None => return Ok(if flow_result { value } else { 0 }),
        }
    }
}

pub fn invoke_instance_method_sig(
    vm: &mut Vm,
    this_id: u32,
    method_name: &str,
    args: &[u32],
    signature: Option<&str>,
) -> Result<u64, String> {
    invoke_instance_method_sig_vm_error(vm, this_id, method_name, args, signature).map_err(|e| e.into_message())
}

pub(crate) fn invoke_instance_method_sig_vm_error(
    vm: &mut Vm,
    this_id: u32,
    method_name: &str,
    args: &[u32],
    signature: Option<&str>,
) -> Result<u64, VmError> {
    vm.callback_gc_counter -= 1;
    if vm.callback_gc_counter == 0 {
        vm.callback_gc_counter = 1024;
        vm.maybe_collect();
    }
    if vm.profiling {
        vm.profiler.callback_invocations += 1;
    }

    let receiver_word = vm.heap.receiver_word(this_id);
    let early_class_id = receiver_word as u32;
    if early_class_id != 0 && receiver_word >> 32 & 1 == 0 {
        if let Some(target) = callback_lookup(vm, early_class_id, method_name, signature) {
            let mut buf = [0u32; 16];
            let mut vec;
            let full_args: &[u32] = if args.len() < 16 {
                buf[0] = this_id;
                buf[1..=args.len()].copy_from_slice(args);
                &buf[..=args.len()]
            } else {
                vec = Vec::with_capacity(args.len() + 1);
                vec.push(this_id);
                vec.extend_from_slice(args);
                &vec
            };

            if let Some(res) = execute_callback_target(vm, target, method_name, signature, args.len(), full_args) {
                return res;
            }
        }
    }

    let class_name = match vm.heap.get(this_id) {
        Some(crate::vm::DalvikObject::Instance { class_name, fields, .. }) => {
            if vm.heap.has_object_flag(this_id, 1) {
                if method_name == "annotationType" {
                    let ann_cls = fields.get(crate::vm::FIELD_ANN_CLASS).copied().unwrap_or(0);
                    return Ok(ann_cls as u64);
                } else if method_name == crate::vm::METHOD_TO_STRING {
                    let s = format!("@{}", class_name);
                    let str_id = vm.heap.alloc_string(&s);
                    return Ok(str_id as u64);
                } else if method_name == crate::vm::METHOD_HASH_CODE {
                    return Ok(this_id as u64);
                } else if method_name == crate::vm::METHOD_EQUALS {
                    let other_id = args.first().copied().unwrap_or(0);
                    return Ok(if this_id == other_id { 1 } else { 0 });
                } else if let Some(&val) = fields.get(method_name) {
                    let high = fields.get(&format!("{}_high", method_name)).copied().unwrap_or(0);
                    return Ok((val as u64) | ((high as u64) << 32));
                }
            }

            *class_name
        }

        Some(crate::vm::DalvikObject::String(s)) => {
            if method_name == crate::vm::METHOD_TO_STRING {
                return Ok(this_id as u64);
            } else if method_name == crate::vm::METHOD_COMPARE_TO {
                let other_id = args.first().copied().unwrap_or(0);
                let other_s = vm.heap.get_string(other_id).unwrap_or("");
                let cmp = match s.as_str().cmp(other_s) {
                    std::cmp::Ordering::Less => -1i32,
                    std::cmp::Ordering::Equal => 0i32,
                    std::cmp::Ordering::Greater => 1i32,
                };
                return Ok(cmp as u32 as u64);
            } else if method_name == crate::vm::METHOD_EQUALS {
                let other_id = args.first().copied().unwrap_or(0);
                let other_s = vm.heap.get_string(other_id).unwrap_or("");
                return Ok(if s == other_s { 1 } else { 0 });
            }

            crate::vm::intern_class_name("Ljava/lang/String;")
        }

        _ => return Err(format!("invoke_instance_method: object {} not an instance", this_id).into()),
    };
    if &*class_name == "Ljava/util/function/Function$Identity;" && method_name == "apply" {
        return Ok(args.first().copied().unwrap_or(0) as u64);
    }
    if &*class_name == "Ljava/util/function/Function$AndThen;" && method_name == "apply" {
        let arg0 = args.first().copied().unwrap_or(0);
        return invoke_and_then_chain(vm, this_id, "Ljava/util/function/Function$AndThen;", "apply", "Function", &[arg0], true);
    }

    if &*class_name == "Ljava/util/function/Consumer$AndThen;" && method_name == crate::vm::METHOD_ACCEPT {
        let arg0 = args.first().copied().unwrap_or(0);
        return invoke_and_then_chain(vm, this_id, "Ljava/util/function/Consumer$AndThen;", crate::vm::METHOD_ACCEPT, "Consumer", &[arg0], false);
    }

    if &*class_name == "Ljava/util/function/BiConsumer$AndThen;" && method_name == crate::vm::METHOD_ACCEPT {
        let arg0 = args.first().copied().unwrap_or(0);
        let arg1 = args.get(1).copied().unwrap_or(0);
        return invoke_and_then_chain(vm, this_id, "Ljava/util/function/BiConsumer$AndThen;", crate::vm::METHOD_ACCEPT, "BiConsumer", &[arg0, arg1], false);
    }

    let mut full_args_buf = [0u32; 16];
    let mut full_args_vec;
    let full_args: &[u32] = if args.len() < 16 {
        full_args_buf[0] = this_id;
        full_args_buf[1..=args.len()].copy_from_slice(args);
        &full_args_buf[..=args.len()]
    } else {
        full_args_vec = Vec::with_capacity(args.len() + 1);
        full_args_vec.push(this_id);
        full_args_vec.extend_from_slice(args);
        &full_args_vec
    };

    let callback_class_id = vm.heap.class_id(this_id);
    if callback_class_id != 0 {
        if let Some(target) = callback_lookup(vm, callback_class_id, method_name, signature) {
            if let Some(res) = execute_callback_target(vm, target, method_name, signature, args.len(), full_args) {
                return res;
            }
        }
    }

    let clean = crate::native::common::clean_class_name(&class_name);
    if let Some(f) = crate::native::direct::find_direct_native(clean, method_name, signature, Some(false)) {
        callback_insert(vm, callback_class_id, method_name, signature, crate::vm::CallbackTarget::Direct(f));
        if vm.profiling {
            vm.profiler.callback_direct_hits += 1;
        }

        match f(vm, full_args) {
            Ok(Some(v)) => return Ok(v),
            Ok(None) => return Ok(0),
            Err(e) => return Err(e.into()),
        }
    }

    match vm.resolve_method_target(&class_name, &class_name, method_name, signature, Some(false)) {
        crate::vm::ResolvedMethodTarget::Native(nat_class) => {
            if vm.profiling {
                vm.profiler.callback_native_calls += 1;
            }
            let nat_clean = crate::native::common::clean_class_name(&nat_class);
            if direct_subclass_safe(nat_clean, method_name) {
                if let Some(f) = crate::native::direct::find_direct_native(nat_clean, method_name, signature, Some(false)) {
                    callback_insert(vm, callback_class_id, method_name, signature, crate::vm::CallbackTarget::Direct(f));
                    return match f(vm, full_args) {
                        Ok(Some(v)) => Ok(v),
                        Ok(None) => Ok(0),
                        Err(e) => Err(e.into()),
                    };
                }
            }

            let route = crate::native::native_route(nat_clean);
            callback_insert(vm, callback_class_id, method_name, signature, crate::vm::CallbackTarget::Native(nat_class, crate::native::native_handler(route), route >> 4));

            match crate::native::invoke_native_routed(vm, &nat_class, method_name, "", signature, false, full_args, route) {
                Ok(Some(v)) => return Ok(v),
                Ok(None) => return Ok(0),
                Err(e) => return Err(e.into()),
            }
        }

        crate::vm::ResolvedMethodTarget::Dex { dex, code, proto } => {
            let param_slots = proto.parameters.iter().map(|&t| match dex.get_type_name(t as u32) { Some("J") | Some("D") => 2, _ => 1 }).sum::<usize>();
            let pre = code.predecoded.get_or_init(|| crate::opcode::predecode_code(&code.insns, code.registers_size));
            let tiny = match bake_tiny_plan(vm, &dex, &code, pre) {
                Ok(plan) => plan,
                Err(_) => crate::opcode::TinyPlan { generation: vm.cache_tag, supported: false, bucket: 16, start: 0, shape: 0, slots: [u32::MAX; 32] },
            };

            let layout = CalleeLayout::compute(&code, pre);
            callback_insert(vm, callback_class_id, method_name, signature, crate::vm::CallbackTarget::Dex {
                dex: dex.clone(),
                code: code.clone(),
                proto: proto.clone(),
                param_slots: param_slots as u16,
                class_name: class_name,
                pre: crate::vm::BakedPre(pre as *const crate::opcode::PredecodedCode),
                tiny,
                layout,
            });

            if param_slots == args.len() {
                if vm.profiling {
                    vm.profiler.callback_dex_calls += 1;
                }

                return execute_method(vm, &dex, &class_name, method_name, &proto, &code, full_args);
            }
        }

        _ => {}
    }
    let expected_arity = args.len() + 1;
    let mut found: Option<(usize, &'static str, crate::dex::ProtoId, Arc<crate::dex::CodeItem>)> = None;
    let mut name_matches = 0;
    let mut curr_class = Some(class_name);
    let mut visited_classes: Vec<&str> = Vec::new();
    while let Some(cname) = curr_class {
        if visited_classes.contains(&cname) {
            break;
        }
        visited_classes.push(cname);
        let mut next_super = None;
        for (di, dex) in vm.dex_files.iter().enumerate() {
            if let Some(def) = dex.find_class(&cname) {
                for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                    if let Some((_, name, proto)) = dex.get_method(m.method_idx) {
                        if name == method_name {
                            name_matches += 1;

                            let matches = match signature {
                                Some(sig) => dex.get_proto_signature(proto).as_deref() == Some(sig),
                                None => {
                                    let param_slots = proto.parameters.iter().map(|&t| match dex.get_type_name(t as u32) { Some("J") | Some("D") => 2, _ => 1 }).sum::<usize>();
                                    param_slots + 1 == expected_arity
                                }
                            };

                            if matches {
                                if let Some(code) = m.code.clone() {
                                    found = Some((di, cname, proto.clone(), code));
                                    break;
                                }
                            }
                        }
                    }
                }

                if found.is_some() { break; }
                if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                    if let Some(sname) = dex.get_type_name(def.superclass_idx) {
                        if sname != "Ljava/lang/Object;" {
                            next_super = Some(crate::vm::intern_class_name(sname));
                        }
                    }
                }

                break;
            }
        }
        if found.is_some() { break; }
        curr_class = next_super;
    }

    if found.is_none() && name_matches > 0 {
        return Err(match signature {
            Some(sig) => format!(
                "invoke_instance_method: {}.{} found {} overload(s) but none with signature {}",
                class_name, method_name, name_matches, sig
            ),
            None => format!(
                "invoke_instance_method: {}.{} found {} overload(s) but none with arity {}",
                class_name, method_name, name_matches, expected_arity
            ),
        }.into());
    }

    match found {
        Some((di, target_class, proto, code)) => {
            let dex = vm.dex_files[di].clone();

            if vm.profiling {
                vm.profiler.callback_dex_calls += 1;
            }

            execute_method(vm, &dex, &target_class, method_name, &proto, &code, full_args)
        }
        None => {
            let mut cur = Some(class_name);
            let mut first = true;
            let mut visited_native: Vec<&str> = Vec::new();
            while let Some(cname) = cur {
                if visited_native.contains(&cname) {
                    break;
                }
                visited_native.push(cname);
                if crate::native::is_native_class(&cname) {
                    let clean = crate::native::common::clean_class_name(&cname);

                    if vm.profiling {
                        vm.profiler.callback_native_calls += 1;
                    }

                    match crate::native::invoke_native(vm, &clean, method_name, "", signature, false, full_args) {
                        Ok(Some(v)) => return Ok(v),
                        Ok(None) => {
                            if first {
                                return Ok(0);
                            }
                        }
                        Err(e) => return Err(e.into()),
                    }
                }

                first = false;
                let mut next = None;
                for dex in &vm.dex_files {
                    if let Some(def) = dex.find_class(&cname) {
                        if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                            next = dex.get_type_name(def.superclass_idx).map(crate::vm::intern_class_name);
                        }
                        break;
                    }
                }

                if next.is_none() && &*cname == "Ljava/lang/Enum;" {
                    next = Some(crate::vm::intern_class_name("Ljava/lang/Object;"));
                }
                cur = next;
            }

            Err(format!("invoke_instance_method: {}.{} not found", class_name, method_name).into())
        }
    }
}

pub fn execute_method(
    vm: &mut Vm,
    dex: &DexFile,
    class_name: &str,
    method_name: &str,
    proto: &ProtoId,
    code: &CodeItem,
    args: &[u32],
) -> Result<u64, VmError> {
    crate::threading::acquire();
    crate::vm::exec_enter(vm);

    let pre = code.predecoded.get_or_init(|| crate::opcode::predecode_code(&code.insns, code.registers_size));
    let layout = CalleeLayout::compute(code, pre);
    let res = execute_method_nested(vm, dex, class_name, method_name, proto, code, CallArgs::contiguous(args), pre, layout);
    crate::vm::exec_exit();
    crate::threading::release();
    res
}

#[inline(always)]
fn execute_method_nested(
    vm: &mut Vm,
    dex: &DexFile,
    class_name: &str,
    method_name: &str,
    proto: &ProtoId,
    code: &CodeItem,
    args: CallArgs,
    pre: &crate::opcode::PredecodedCode,
    layout: CalleeLayout,
) -> Result<u64, VmError> {
    if vm.call_stack.len() > vm.max_stack_depth {
        return Err(format!("java.lang.StackOverflowError: max stack depth exceeded ({}) at {}.{}", vm.max_stack_depth, class_name, method_name).into());
    }
    if vm.profiling {
        execute_method_internal::<true>(vm, dex, class_name, method_name, proto, code, args, pre, layout)
    } else {
        execute_method_internal::<false>(vm, dex, class_name, method_name, proto, code, args, pre, layout)
    }
}

fn execute_method_internal<const PROFILING: bool>(
    vm: &mut Vm,
    dex: &DexFile,
    class_name: &str,
    method_name: &str,
    proto: &ProtoId,
    code: &CodeItem,
    args: CallArgs,
    pre: &crate::opcode::PredecodedCode,
    layout: CalleeLayout,
) -> Result<u64, VmError> {
    let reg_count = layout.reg_count as usize;
    let start_reg = layout.start_reg as usize;
    let alloc_count = layout.alloc_count as usize;
    let copy_count = args.len().min(reg_count - start_reg);
    let zero_count = if copy_count >= layout.ins_count as usize { start_reg } else { reg_count };
    let registers = vm.acquire_registers_zero_locals(alloc_count, zero_count);
    let mut frame = CallFrame::new(
        class_name,
        method_name,
        proto,
        code,
        registers,
    );

    let dst = frame.registers.as_ptr() as *mut u32;
    // SAFETY: dst is a fresh arena allocation of alloc_count words; copy_count is clamped to the callee register window and scattered arg registers were clamped at predecode into the caller allocation, which the fresh arena region cannot overlap.
    unsafe {
        if alloc_count > reg_count {
            std::ptr::write_bytes(dst.add(reg_count), 0, alloc_count - reg_count);
        }

        if !args.is_scattered() {
            std::ptr::copy_nonoverlapping(args.ptr, dst.add(start_reg), copy_count);
        } else {
            {
                let src = args.ptr;
                let arg_regs = args.arg_regs;
                match copy_count {
                    0 => {}
                    1 => *dst.add(start_reg) = *src.add((arg_regs & 0xf) as usize),

                    2 => {
                        *dst.add(start_reg) = *src.add((arg_regs & 0xf) as usize);
                        *dst.add(start_reg + 1) = *src.add(((arg_regs >> 4) & 0xf) as usize);
                    }

                    3 => {
                        *dst.add(start_reg) = *src.add((arg_regs & 0xf) as usize);
                        *dst.add(start_reg + 1) = *src.add(((arg_regs >> 4) & 0xf) as usize);
                        *dst.add(start_reg + 2) = *src.add(((arg_regs >> 8) & 0xf) as usize);
                    }

                    4 => {
                        *dst.add(start_reg) = *src.add((arg_regs & 0xf) as usize);
                        *dst.add(start_reg + 1) = *src.add(((arg_regs >> 4) & 0xf) as usize);
                        *dst.add(start_reg + 2) = *src.add(((arg_regs >> 8) & 0xf) as usize);
                        *dst.add(start_reg + 3) = *src.add(((arg_regs >> 12) & 0xf) as usize);
                    }
                    _ => {
                        for i in 0..copy_count {
                            *dst.add(start_reg + i) = *src.add(((arg_regs >> (4 * i)) & 0xf) as usize);
                        }
                    }
                }
            }
        }
    }

    let frame_info = crate::vm::FrameInfo::new(class_name, method_name, code.debug_info_off);
    vm.push_frame_info(&frame_info, frame.registers.as_ptr() as usize, frame.registers.len());
    if vm.verbose.class {
        eprintln!("[Invoke {} {}.{}]", vm.call_stack.len(), class_name, method_name);
    }
    let mut insn_idx = 0usize;
    // Poll counting stays in a frame-local counter on the hot path;
    // the remainder is folded into the VM-wide counter at frame
    // exit below, so short frames and native callbacks still
    // accumulate toward the same collection checkpoint.
    let mut gc_counter = 1024u32;
    let result = (|| -> Result<u64, VmError> {
        let profiling = PROFILING;

        macro_rules! throw_catchable {
            ($desc:expr, $msg:expr) => {{
                match throw_new_exception(vm, dex, &mut frame, pre, pre.insn_pcs[insn_idx] as usize, $desc, $msg) {
                    Ok(next_idx) => {
                        insn_idx = next_idx;
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }};
        }

        // Heap accounting raises pending_oom from maybe_collect and
        // from allocations inside natives; surface it as a
        // guest-catchable OutOfMemoryError at the next GC poll
        // (backedge or invoke) instead of checking on every
        // instruction. Straight-line code between polls is bounded
        // by method size, and loops always pass a poll.
        macro_rules! surface_pending_oom {
            () => {{
                if vm.pending_oom {
                    if let Some(res) = throw_pending_oom(vm, dex, &mut frame, pre, pre.insn_pcs[insn_idx] as usize) {
                        match res {
                            Ok(next_idx) => {
                                insn_idx = next_idx;
                                continue;
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
            }};
        }

        macro_rules! gc_poll {
            (always) => {{
                gc_counter -= 1;
                if gc_counter == 0 {
                    gc_counter = 1024;
                    vm.maybe_collect();
                    surface_pending_oom!();
                }
            }};
            ($insn:expr) => {{
                if $insn.result_kind & 32 != 0 {
                    gc_counter -= 1;
                    if gc_counter == 0 {
                        gc_counter = 1024;
                        vm.maybe_collect();
                        surface_pending_oom!();
                    }
                }
            }};
        }

        while insn_idx < pre.insns.len() {
            // SAFETY: insn_idx is checked against insns.len() by the loop condition.
            let insn = unsafe { pre.insns.get_unchecked(insn_idx) };

            if profiling {
                vm.profiler.instruction_count += 1;
                vm.profiler.opcode_counts[insn.opcode as usize] += 1;
            }

            match insn.opcode {
                Opcode::Nop => {}

                Opcode::Move | Opcode::MoveObject => {
                    let val = frame.get_reg(insn.vb);
                    frame.set_reg(insn.va, val);
                }
                Opcode::MoveFrom16 | Opcode::MoveObjectFrom16 | Opcode::Move16 | Opcode::MoveObject16 => {
                    let val = frame.get_reg(insn.vb);
                    frame.set_reg(insn.va, val);
                }
                Opcode::MoveWide | Opcode::MoveWideFrom16 | Opcode::MoveWide16 => {
                    let val = frame.get_wide(insn.vb);
                    frame.set_wide(insn.va, val);
                }

                Opcode::MoveResult | Opcode::MoveResultObject => {
                    frame.set_reg(insn.va, vm.return_val as u32);
                }
                Opcode::MoveResultWide => {
                    frame.set_wide(insn.va, vm.return_val);
                }
                Opcode::MoveException => {
                    let ex = vm.caught_exception.take().unwrap_or(0);
                    if print_exception_enabled() && ex != 0 {
                        let formatted = vm.format_exception(ex);
                        eprintln!("[ex] {}", formatted.trim_end());
                    }
                    frame.set_reg(insn.va, ex);
                }

                Opcode::ReturnVoid => {
                    vm.return_val = 0;
                    return Ok(0);
                }
                Opcode::Return | Opcode::ReturnObject => {
                    let val = frame.get_reg(insn.va) as u64;
                    vm.return_val = val;
                    return Ok(val);
                }
                Opcode::ReturnWide => {
                    let val = frame.get_wide(insn.va);
                    vm.return_val = val;
                    return Ok(val);
                }

                Opcode::Const4
                | Opcode::Const16
                | Opcode::Const
                | Opcode::ConstHigh16 => {
                    frame.set_reg(insn.va, insn.literal as u32);
                }
                Opcode::ConstReturn => {
                    frame.set_reg(insn.va, insn.literal as u32);
                    vm.return_val = insn.literal as u32 as u64;
                    return Ok(vm.return_val);
                }
                Opcode::ConstWide16
                | Opcode::ConstWide32
                | Opcode::ConstWide
                | Opcode::ConstWideHigh16 => {
                    frame.set_wide(insn.va, insn.literal as u64);
                }

                Opcode::ConstString | Opcode::ConstStringJumbo => {
                    let idx = insn.index as usize;
                    let obj_id = dex.interned_string_ids.get(idx).map(|cell| cell.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(0);
                    frame.set_reg(insn.va, if obj_id != 0 { obj_id } else { const_string_cold(vm, dex, idx, insn.index)? });
                }

                Opcode::ConstClass => {
                    let idx = insn.index as usize;
                    let obj_id = dex.class_object_ids.get(idx).map(|cell| cell.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(0);
                    frame.set_reg(insn.va, if obj_id != 0 { obj_id } else { const_class_cold(vm, dex, idx, insn.index)? });
                }

                Opcode::MonitorEnter => {
                    if let Err((desc, msg)) = vm.monitor_enter_checked(frame.get_reg(insn.va)) {
                        throw_catchable!(desc, msg);
                    }
                }
                Opcode::MonitorExit => {
                    if let Err((desc, msg)) = vm.monitor_exit_checked(frame.get_reg(insn.va)) {
                        throw_catchable!(desc, msg);
                    }
                }

                Opcode::CheckCast => {
                    let obj_id = frame.get_reg(insn.va);
                    if obj_id != 0 {
                        let cid = vm.heap.class_id(obj_id);
                        // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
                        let cached = if cid != 0 { unsafe { pre.type_caches.get_unchecked(insn_idx) }.lookup(cid as u64, vm.cache_tag) } else { None };
                        let ok = match cached {
                            Some(v) => v,
                            None => type_check_miss_cold(vm, dex, pre, insn_idx, insn, obj_id, cid, true)?,
                        };

                        if !ok {
                            let target_type = dex.get_type_name(insn.index).unwrap_or("");
                            let message = format!("cannot be cast to {}", clean_class_name(target_type).replace('/', "."));
                            match throw_new_exception(vm, dex, &mut frame, pre, pre.insn_pcs[insn_idx] as usize, "Ljava/lang/ClassCastException;", &message) {
                                Ok(next_idx) => {
                                    insn_idx = next_idx;
                                    continue;
                                }
                                Err(e) => return Err(e),
                            }
                        }
                    }
                }
                Opcode::InstanceOf => {
                    let obj_id = frame.get_reg(insn.vb);
                    let mut is_inst = None;
                    let cid = if obj_id != 0 { vm.heap.class_id(obj_id) } else { 0 };
                    if cid != 0 {
                        // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
                        let cache = unsafe { pre.type_caches.get_unchecked(insn_idx) };
                        is_inst = cache.lookup(cid as u64, vm.cache_tag);
                    }

                    let is_inst = match is_inst {
                        Some(v) => v,
                        None => type_check_miss_cold(vm, dex, pre, insn_idx, insn, obj_id, cid, false)?,
                    };

                    frame.set_reg(insn.va, if is_inst { 1 } else { 0 });
                }

                Opcode::ArrayLength => {
                    let arr_id = frame.get_reg(insn.vb);
                    if arr_id == 0 {
                        throw_catchable!("Ljava/lang/NullPointerException;", "array length on null array");
                    }

                    let len = match vm.heap.get(arr_id) {
                        Some(DalvikObject::Array { data, .. }) => data.len(),
                        _ => throw_catchable!("Ljava/lang/ClassCastException;", "array length on non-array"),
                    };
                    frame.set_reg(insn.va, len as u32);
                }

                Opcode::NewInstance => {
                    let entry = bake_alloc(vm, dex, pre, insn_idx, insn)?;
                    let id = alloc_baked_instance(vm, entry);
                    if id == 0 {
                        throw_catchable!("Ljava/lang/OutOfMemoryError;", "Java heap space");
                    }
                    frame.set_reg(insn.va, id);
                }

                Opcode::NewArray => {
                    let entry = bake_alloc(vm, dex, pre, insn_idx, insn)?;
                    match alloc_new_array(vm, entry, frame.get_reg(insn.vb) as i32) {
                        Ok(id) => frame.set_reg(insn.va, id),
                        Err((desc, message)) => throw_catchable!(desc, &message),
                    }
                }

                Opcode::FilledNewArray | Opcode::FilledNewArrayRange => {
                    let entry = bake_alloc(vm, dex, pre, insn_idx, insn)?;
                    let count = insn.arg_count as usize;
                    let arg = |i: usize| frame.get_reg(insn.get_arg(i));
                    let data = match entry.array_kind {
                        1 => ArrayData::Boolean((0..count).map(|i| arg(i) as u8).collect()),
                        2 => ArrayData::Byte((0..count).map(|i| arg(i) as i8).collect()),
                        3 => ArrayData::Char((0..count).map(|i| arg(i) as u16).collect()),
                        4 => ArrayData::Short((0..count).map(|i| arg(i) as i16).collect()),
                        5 => ArrayData::Int((0..count).map(|i| arg(i) as i32).collect()),
                        7 => ArrayData::Float((0..count).map(|i| f32::from_bits(arg(i))).collect()),
                        6 => ArrayData::Long((0..count / 2).map(|i| (arg(2 * i) as u64 | ((arg(2 * i + 1) as u64) << 32)) as i64).collect()),
                        8 => ArrayData::Double((0..count / 2).map(|i| f64::from_bits(arg(2 * i) as u64 | ((arg(2 * i + 1) as u64) << 32))).collect()),
                        _ => ArrayData::Object((0..count).map(|i| arg(i)).collect()),
                    };

                    let id = vm.heap.alloc_with_class_id(DalvikObject::Array {
                        element_type: entry.type_name,
                        data,
                    }, entry.class_id);
                    if id == 0 {
                        throw_catchable!("Ljava/lang/OutOfMemoryError;", "Java heap space");
                    }

                    vm.return_val = id as u64;
                    let result_kind = insn.result_kind & 3;
                    if result_kind != 0 {
                        match result_kind {
                            3 => frame.set_wide(insn.result_reg as u32, vm.return_val),
                            _ => frame.set_reg(insn.result_reg as u32, vm.return_val as u32),
                        }

                        if profiling {
                            vm.profiler.instruction_count += 1;
                            let result_opcode = match result_kind {
                                2 => Opcode::MoveResultObject,
                                3 => Opcode::MoveResultWide,
                                _ => Opcode::MoveResult,
                            };
                            vm.profiler.opcode_counts[result_opcode as usize] += 1;
                        }

                        let consumer = insn.result_kind & 0xe0;
                        if consumer != 0 {
                            if profiling {
                                vm.profiler.instruction_count += 1;
                                let consumer_opcode = match consumer {
                                    32 => Opcode::IfEqz,
                                    64 => Opcode::IfNez,
                                    96 => Opcode::IfLtz,
                                    160 => Opcode::IfGez,
                                    192 => Opcode::IfGtz,
                                    224 => Opcode::IfLez,
                                    _ => Opcode::Return,
                                };

                                vm.profiler.opcode_counts[consumer_opcode as usize] += 1;
                            }
                            if consumer == 128 {
                                vm.return_val = vm.return_val as u32 as u64;
                                return Ok(vm.return_val);
                            }

                            let taken = match consumer { 32 => vm.return_val as u32 == 0, 64 => vm.return_val as u32 != 0, 96 => (vm.return_val as i32) < 0, 160 => (vm.return_val as i32) >= 0, 192 => (vm.return_val as i32) > 0, _ => (vm.return_val as i32) <= 0 };
                            if taken {
                                // SAFETY: The fused consumer bits are only set at predecode when i + 2 < insns.len(), and this branch only runs when those bits are set.
                                insn_idx = unsafe { pre.insns.get_unchecked(insn_idx + 2) }.index as usize;
                            } else {
                                insn_idx += 3;
                            }

                            continue;
                        }
                        insn_idx += 2;
                        continue;
                    }
                }

                Opcode::FillArrayData => fill_array_data_cold(vm, &frame, pre, insn_idx, insn),

                Opcode::Throw => match throw_cold(vm, dex, &frame, pre, insn_idx, insn) {
                    Ok(idx) => {
                        insn_idx = idx;
                        continue;
                    }
                    Err(e) => return Err(e),
                },

                Opcode::Goto | Opcode::Goto16 | Opcode::Goto32 => {
                    gc_poll!(insn);
                    insn_idx = insn.index as usize;
                    continue;
                }

                Opcode::PackedSwitch | Opcode::SparseSwitch => {
                    if let Some(idx) = switch_cold(&frame, pre, insn_idx, insn) {
                        insn_idx = idx;
                        continue;
                    }
                }

                Opcode::CmplFloat | Opcode::CmpgFloat => {
                    let fa = f32::from_bits(frame.get_reg(insn.vb));
                    let fb = f32::from_bits(frame.get_reg(insn.vc));
                    let res: i32 = if fa.is_nan() || fb.is_nan() {
                        if insn.opcode == Opcode::CmplFloat { -1 } else { 1 }
                    } else if fa > fb {
                        1
                    } else if fa < fb {
                        -1
                    } else {
                        0
                    };

                    frame.set_reg(insn.va, res as u32);
                }

                Opcode::CmplDouble | Opcode::CmpgDouble => {
                    let fa = f64::from_bits(frame.get_wide(insn.vb));
                    let fb = f64::from_bits(frame.get_wide(insn.vc));
                    let res: i32 = if fa.is_nan() || fb.is_nan() {
                        if insn.opcode == Opcode::CmplDouble { -1 } else { 1 }
                    } else if fa > fb {
                        1
                    } else if fa < fb {
                        -1
                    } else {
                        0
                    };

                    frame.set_reg(insn.va, res as u32);
                }

                Opcode::CmpLong => {
                    let la = frame.get_wide(insn.vb) as i64;
                    let lb = frame.get_wide(insn.vc) as i64;
                    let res: i32 = match la.cmp(&lb) {
                        std::cmp::Ordering::Greater => 1,
                        std::cmp::Ordering::Less => -1,
                        std::cmp::Ordering::Equal => 0,
                    };
                    frame.set_reg(insn.va, res as u32);
                }

                Opcode::IfEq => {
                    if frame.get_reg(insn.va) == frame.get_reg(insn.vb) {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::IfNe => {
                    if frame.get_reg(insn.va) != frame.get_reg(insn.vb) {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::IfLt => {
                    if (frame.get_reg(insn.va) as i32) < (frame.get_reg(insn.vb) as i32) {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::IfGe => {
                    if (frame.get_reg(insn.va) as i32) >= (frame.get_reg(insn.vb) as i32) {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::IfGt => {
                    if (frame.get_reg(insn.va) as i32) > (frame.get_reg(insn.vb) as i32) {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::IfLe => {
                    if (frame.get_reg(insn.va) as i32) <= (frame.get_reg(insn.vb) as i32) {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::IfEqz => {
                    if frame.get_reg(insn.va) == 0 {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::IfNez => {
                    if frame.get_reg(insn.va) != 0 {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::IfLtz => {
                    if (frame.get_reg(insn.va) as i32) < 0 {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::IfGez => {
                    if (frame.get_reg(insn.va) as i32) >= 0 {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::IfGtz => {
                    if (frame.get_reg(insn.va) as i32) > 0 {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::IfLez => {
                    if (frame.get_reg(insn.va) as i32) <= 0 {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                        continue;
                    }
                }

                Opcode::Aget
                | Opcode::AgetObject
                | Opcode::AgetBoolean
                | Opcode::AgetByte
                | Opcode::AgetChar
                | Opcode::AgetShort => {
                    let arr_id = frame.get_reg(insn.vb);
                    let idx_signed = frame.get_reg(insn.vc) as i32;
                    if arr_id == 0 {
                        throw_catchable!("Ljava/lang/NullPointerException;", "array access on null array");
                    }

                    let fetched: Result<u32, (&'static str, String)> = match vm.heap.get_array_data(arr_id) {
                        Some(data) => {
                            if idx_signed < 0 || idx_signed as usize >= data.len() {
                                Err(("Ljava/lang/ArrayIndexOutOfBoundsException;", format!("Index {} out of bounds for length {}", idx_signed, data.len())))
                            } else {
                                let idx = idx_signed as usize;
                                let typed = match (insn.opcode, data) {
                                    (Opcode::Aget, ArrayData::Int(v)) => v.get(idx).map(|&x| x as u32),
                                    (Opcode::Aget, ArrayData::Float(v)) => v.get(idx).map(|&x| x.to_bits()),
                                    (Opcode::AgetObject, ArrayData::Object(v)) => v.get(idx).copied(),
                                    (Opcode::AgetBoolean, ArrayData::Boolean(v)) => v.get(idx).map(|&x| x as u32),
                                    (Opcode::AgetByte, ArrayData::Byte(v)) => v.get(idx).map(|&x| x as i32 as u32),
                                    (Opcode::AgetChar, ArrayData::Char(v)) => v.get(idx).map(|&x| x as u32),
                                    (Opcode::AgetShort, ArrayData::Short(v)) => v.get(idx).map(|&x| x as i32 as u32),
                                    _ => None,
                                };
                                typed.ok_or_else(|| ("Ljava/lang/ClassCastException;", "array element type mismatch".to_string()))
                            }
                        }

                        None => Err(("Ljava/lang/ClassCastException;", "array access on non-array".to_string())),
                    };
                    match fetched {
                        Ok(val) => frame.set_reg(insn.va, val),
                        Err((desc, message)) => throw_catchable!(desc, &message),
                    }
                }

                Opcode::AgetWide => {
                    let arr_id = frame.get_reg(insn.vb);
                    let idx_signed = frame.get_reg(insn.vc) as i32;
                    if arr_id == 0 {
                        throw_catchable!("Ljava/lang/NullPointerException;", "array access on null array");
                    }

                    let fetched: Result<u64, (&'static str, String)> = match vm.heap.get_array_data(arr_id) {
                        Some(data) => {
                            if idx_signed < 0 || idx_signed as usize >= data.len() {
                                Err(("Ljava/lang/ArrayIndexOutOfBoundsException;", format!("Index {} out of bounds for length {}", idx_signed, data.len())))
                            } else {
                                let idx = idx_signed as usize;
                                let typed = match data {
                                    ArrayData::Long(v) => v.get(idx).map(|&x| x as u64),
                                    ArrayData::Double(v) => v.get(idx).map(|&x| x.to_bits()),
                                    _ => None,
                                };
                                typed.ok_or_else(|| ("Ljava/lang/ClassCastException;", "array element type mismatch".to_string()))
                            }
                        }

                        None => Err(("Ljava/lang/ClassCastException;", "array access on non-array".to_string())),
                    };
                    match fetched {
                        Ok(val) => frame.set_wide(insn.va, val),
                        Err((desc, message)) => throw_catchable!(desc, &message),
                    }
                }

                Opcode::Aput
                | Opcode::AputObject
                | Opcode::AputBoolean
                | Opcode::AputByte
                | Opcode::AputChar
                | Opcode::AputShort => {
                    let val = frame.get_reg(insn.va);
                    let arr_id = frame.get_reg(insn.vb);
                    let idx_signed = frame.get_reg(insn.vc) as i32;
                    if arr_id == 0 {
                        throw_catchable!("Ljava/lang/NullPointerException;", "array access on null array");
                    }

                    if let Some(DalvikObject::Array { data, .. }) = vm.heap.get(arr_id) {
                        if idx_signed < 0 || idx_signed as usize >= data.len() {
                            throw_catchable!("Ljava/lang/ArrayIndexOutOfBoundsException;", &format!("Index {} out of bounds for length {}", idx_signed, data.len()));
                        }
                    }

                    if insn.opcode == Opcode::AputObject && val != 0 {
                        let element_type = match vm.heap.get(arr_id) {
                            Some(DalvikObject::Array { element_type, data: ArrayData::Object(_) }) => *element_type,
                            Some(DalvikObject::Array { .. }) => throw_catchable!("Ljava/lang/ArrayStoreException;", "array element type mismatch"),
                            _ => throw_catchable!("Ljava/lang/ClassCastException;", "array access on non-array"),
                        };
                        if !checkcast_ok(vm, val, element_type) {
                            throw_catchable!("Ljava/lang/ArrayStoreException;", &format!("cannot store into array of {}", clean_class_name(element_type).replace('/', ".")));
                        }
                    }

                    let outcome: Result<(), (&'static str, String)> = match vm.heap.get_array_data_mut(arr_id) {
                        Some(data) => {
                            if idx_signed < 0 || idx_signed as usize >= data.len() {
                                Err(("Ljava/lang/ArrayIndexOutOfBoundsException;", format!("Index {} out of bounds for length {}", idx_signed, data.len())))
                            } else {
                                let idx = idx_signed as usize;
                                let stored = match (insn.opcode, data) {
                                    (Opcode::Aput, ArrayData::Int(v)) => v.get_mut(idx).map(|slot| *slot = val as i32),
                                    (Opcode::Aput, ArrayData::Float(v)) => v.get_mut(idx).map(|slot| *slot = f32::from_bits(val)),
                                    (Opcode::AputObject, ArrayData::Object(v)) => v.get_mut(idx).map(|slot| *slot = val),
                                    (Opcode::AputBoolean, ArrayData::Boolean(v)) => v.get_mut(idx).map(|slot| *slot = val as u8),
                                    (Opcode::AputByte, ArrayData::Byte(v)) => v.get_mut(idx).map(|slot| *slot = val as i8),
                                    (Opcode::AputChar, ArrayData::Char(v)) => v.get_mut(idx).map(|slot| *slot = val as u16),
                                    (Opcode::AputShort, ArrayData::Short(v)) => v.get_mut(idx).map(|slot| *slot = val as i16),
                                    _ => None,
                                };
                                stored.ok_or_else(|| ("Ljava/lang/ArrayStoreException;", "array element type mismatch".to_string()))
                            }
                        }

                        None => Err(("Ljava/lang/ClassCastException;", "array access on non-array".to_string())),
                    };
                    if let Err((desc, message)) = outcome {
                        throw_catchable!(desc, &message);
                    }
                }

                Opcode::AputWide => {
                    let val = frame.get_wide(insn.va);
                    let arr_id = frame.get_reg(insn.vb);
                    let idx_signed = frame.get_reg(insn.vc) as i32;
                    if arr_id == 0 {
                        throw_catchable!("Ljava/lang/NullPointerException;", "array access on null array");
                    }

                    let outcome: Result<(), (&'static str, String)> = match vm.heap.get_array_data_mut(arr_id) {
                        Some(data) => {
                            if idx_signed < 0 || idx_signed as usize >= data.len() {
                                Err(("Ljava/lang/ArrayIndexOutOfBoundsException;", format!("Index {} out of bounds for length {}", idx_signed, data.len())))
                            } else {
                                let idx = idx_signed as usize;
                                let stored = match data {
                                    ArrayData::Long(v) => v.get_mut(idx).map(|slot| *slot = val as i64),
                                    ArrayData::Double(v) => v.get_mut(idx).map(|slot| *slot = f64::from_bits(val)),
                                    _ => None,
                                };
                                stored.ok_or_else(|| ("Ljava/lang/ArrayStoreException;", "array element type mismatch".to_string()))
                            }
                        }

                        None => Err(("Ljava/lang/ClassCastException;", "array access on non-array".to_string())),
                    };
                    if let Err((desc, message)) = outcome {
                        throw_catchable!(desc, &message);
                    }
                }

                Opcode::Iget
                | Opcode::IgetObject
                | Opcode::IgetBoolean
                | Opcode::IgetByte
                | Opcode::IgetChar
                | Opcode::IgetShort => {
                    let obj_id = frame.get_reg(insn.vb);
                    let slot = baked_field_slot(vm, dex, pre, insn_idx, insn)?;

                    let val = if slot != u32::MAX {
                        vm.heap.get_slot(obj_id, slot as usize).unwrap_or(0)
                    } else {
                        iget_fallback_cold(vm, dex, obj_id, insn.index)
                    };
                    frame.set_reg(insn.va, val);
                }

                Opcode::IgetIfEqz | Opcode::IgetIfNez => {
                    let obj_id = frame.get_reg(insn.vb);
                    let slot = baked_field_slot(vm, dex, pre, insn_idx, insn)?;
                    let val = if slot != u32::MAX {
                        vm.heap.get_slot(obj_id, slot as usize).unwrap_or(0)
                    } else {
                        iget_fallback_cold(vm, dex, obj_id, insn.index)
                    };

                    frame.set_reg(insn.va, val);
                    let taken = if insn.opcode == Opcode::IgetIfEqz { val == 0 } else { val != 0 };
                    if taken {
                        gc_poll!(insn);
                        insn_idx = insn.literal as usize;
                    } else {
                        insn_idx += 2;
                    }

                    continue;
                }

                Opcode::IgetReturn => {
                    let obj_id = frame.get_reg(insn.vb);
                    let slot = baked_field_slot(vm, dex, pre, insn_idx, insn)?;
                    let val = if slot != u32::MAX {
                        vm.heap.get_slot(obj_id, slot as usize).unwrap_or(0)
                    } else {
                        iget_fallback_cold(vm, dex, obj_id, insn.index)
                    };
                    frame.set_reg(insn.va, val);
                    vm.return_val = val as u64;
                    return Ok(val as u64);
                }

                Opcode::IgetWide => {
                    let obj_id = frame.get_reg(insn.vb);
                    let slot = baked_field_slot(vm, dex, pre, insn_idx, insn)?;
                    let slot_val = if slot != u32::MAX { vm.heap.get_wide_slot(obj_id, slot as usize) } else { None };
                    let val = match slot_val {
                        Some(v) => v,
                        None => iget_wide_fallback_cold(vm, dex, obj_id, insn.index),
                    };
                    frame.set_wide(insn.va, val);
                }

                Opcode::Iput
                | Opcode::IputObject
                | Opcode::IputBoolean
                | Opcode::IputByte
                | Opcode::IputChar
                | Opcode::IputShort => {
                    let val = frame.get_reg(insn.va);
                    let obj_id = frame.get_reg(insn.vb);
                    let slot = baked_field_slot(vm, dex, pre, insn_idx, insn)?;

                    if slot != u32::MAX {
                        vm.heap.set_slot(obj_id, slot as usize, val);
                    } else {
                        iput_fallback_cold(vm, dex, obj_id, insn.index, val);
                    }
                }

                Opcode::IputWide => {
                    let val = frame.get_wide(insn.va);
                    let obj_id = frame.get_reg(insn.vb);
                    let slot = baked_field_slot(vm, dex, pre, insn_idx, insn)?;
                    if slot != u32::MAX {
                        vm.heap.set_wide_slot(obj_id, slot as usize, val);
                    } else {
                        iput_wide_fallback_cold(vm, dex, obj_id, insn.index, val);
                    }
                }

                Opcode::Sget
                | Opcode::SgetObject
                | Opcode::SgetBoolean
                | Opcode::SgetByte
                | Opcode::SgetChar
                | Opcode::SgetShort => {
                    let val = sget_value(vm, dex, pre, insn_idx, insn.index)?;
                    frame.set_reg(insn.va, val as u32);
                }

                Opcode::SgetIfEqz | Opcode::SgetIfNez => {
                    let val = sget_value(vm, dex, pre, insn_idx, insn.index)? as u32;
                    frame.set_reg(insn.va, val);
                    let taken = if insn.opcode == Opcode::SgetIfEqz { val == 0 } else { val != 0 };
                    if taken {
                        gc_poll!(insn);
                        insn_idx = insn.literal as usize;
                    } else {
                        insn_idx += 2;
                    }

                    continue;
                }

                Opcode::SgetReturn => {
                    let val = sget_value(vm, dex, pre, insn_idx, insn.index)? as u32;
                    frame.set_reg(insn.va, val);
                    vm.return_val = val as u64;
                    return Ok(val as u64);
                }

                Opcode::SgetWide => {
                    let val = sget_value(vm, dex, pre, insn_idx, insn.index)?;
                    frame.set_wide(insn.va, val);
                }

                Opcode::Sput
                | Opcode::SputObject
                | Opcode::SputBoolean
                | Opcode::SputByte
                | Opcode::SputChar
                | Opcode::SputShort => {
                    let val = frame.get_reg(insn.va) as u64;
                    sput_value(vm, dex, pre, insn_idx, insn.index, val)?;
                }

                Opcode::SputWide => {
                    let val = frame.get_wide(insn.va);
                    sput_value(vm, dex, pre, insn_idx, insn.index, val)?;
                }

                Opcode::InvokeVirtual
                | Opcode::InvokeSuper
                | Opcode::InvokeDirect
                | Opcode::InvokeStatic
                | Opcode::InvokeInterface
                | Opcode::InvokeVirtualRange
                | Opcode::InvokeSuperRange
                | Opcode::InvokeDirectRange
                | Opcode::InvokeStaticRange
                | Opcode::InvokeInterfaceRange => {
                    gc_poll!(always);

                    // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
                    frame.pc = if insn.vc != u16::MAX { insn.vc as usize } else { (unsafe { *pre.insn_pcs.get_unchecked(insn_idx) }) as usize };
                    if let Some(redirect_idx) = dispatch_invoke::<PROFILING>(vm, dex, &mut frame, pre, insn_idx, &insn)? {
                        if redirect_idx >= pre.insns.len() {
                            break;
                        }
                        insn_idx = redirect_idx;
                        continue;
                    }

                    let result_kind = insn.result_kind & 3;
                    if result_kind != 0 {
                        match result_kind {
                            3 => frame.set_wide(insn.result_reg as u32, vm.return_val),
                            _ => frame.set_reg(insn.result_reg as u32, vm.return_val as u32),
                        }

                        if profiling {
                            vm.profiler.instruction_count += 1;
                            let result_opcode = match result_kind {
                                2 => Opcode::MoveResultObject,
                                3 => Opcode::MoveResultWide,
                                _ => Opcode::MoveResult,
                            };
                            vm.profiler.opcode_counts[result_opcode as usize] += 1;
                        }

                        let consumer = insn.result_kind & 0xe0;
                        if consumer != 0 {
                            if profiling {
                                vm.profiler.instruction_count += 1;
                                let consumer_opcode = match consumer {
                                    32 => Opcode::IfEqz,
                                    64 => Opcode::IfNez,
                                    96 => Opcode::IfLtz,
                                    160 => Opcode::IfGez,
                                    192 => Opcode::IfGtz,
                                    224 => Opcode::IfLez,
                                    _ => Opcode::Return,
                                };

                                vm.profiler.opcode_counts[consumer_opcode as usize] += 1;
                            }
                            if consumer == 128 {
                                vm.return_val = vm.return_val as u32 as u64;
                                return Ok(vm.return_val);
                            }

                            let taken = match consumer { 32 => vm.return_val as u32 == 0, 64 => vm.return_val as u32 != 0, 96 => (vm.return_val as i32) < 0, 160 => (vm.return_val as i32) >= 0, 192 => (vm.return_val as i32) > 0, _ => (vm.return_val as i32) <= 0 };
                            if taken {
                                // SAFETY: The fused consumer bits are only set at predecode when i + 2 < insns.len(), and this branch only runs when those bits are set.
                                insn_idx = unsafe { pre.insns.get_unchecked(insn_idx + 2) }.index as usize;
                            } else {
                                insn_idx += 3;
                            }

                            continue;
                        }
                        insn_idx += 2;
                        continue;
                    }
                }

                Opcode::NegInt => {
                    let a = (frame.get_reg(insn.vb) as i32).wrapping_neg();
                    frame.set_reg(insn.va, a as u32);
                }
                Opcode::NotInt => {
                    let a = !frame.get_reg(insn.vb);
                    frame.set_reg(insn.va, a);
                }

                Opcode::NegLong => {
                    let a = (frame.get_wide(insn.vb) as i64).wrapping_neg();
                    frame.set_wide(insn.va, a as u64);
                }
                Opcode::NotLong => {
                    let a = !frame.get_wide(insn.vb);
                    frame.set_wide(insn.va, a);
                }

                Opcode::NegFloat => {
                    let f = -f32::from_bits(frame.get_reg(insn.vb));
                    frame.set_reg(insn.va, f.to_bits());
                }

                Opcode::NegDouble => {
                    let d = -f64::from_bits(frame.get_wide(insn.vb));
                    frame.set_wide(insn.va, d.to_bits());
                }

                Opcode::IntToLong => {
                    let val = (frame.get_reg(insn.vb) as i32) as i64;
                    frame.set_wide(insn.va, val as u64);
                }
                Opcode::IntToFloat => {
                    let val = (frame.get_reg(insn.vb) as i32) as f32;
                    frame.set_reg(insn.va, val.to_bits());
                }
                Opcode::IntToDouble => {
                    let val = (frame.get_reg(insn.vb) as i32) as f64;
                    frame.set_wide(insn.va, val.to_bits());
                }

                Opcode::LongToInt => {
                    let val = (frame.get_wide(insn.vb) as i64) as i32;
                    frame.set_reg(insn.va, val as u32);
                }
                Opcode::LongToFloat => {
                    let val = (frame.get_wide(insn.vb) as i64) as f32;
                    frame.set_reg(insn.va, val.to_bits());
                }
                Opcode::LongToDouble => {
                    let val = (frame.get_wide(insn.vb) as i64) as f64;
                    frame.set_wide(insn.va, val.to_bits());
                }

                Opcode::FloatToInt => {
                    let val = f32::from_bits(frame.get_reg(insn.vb)) as i32;
                    frame.set_reg(insn.va, val as u32);
                }
                Opcode::FloatToLong => {
                    let val = f32::from_bits(frame.get_reg(insn.vb)) as i64;
                    frame.set_wide(insn.va, val as u64);
                }
                Opcode::FloatToDouble => {
                    let val = f32::from_bits(frame.get_reg(insn.vb)) as f64;
                    frame.set_wide(insn.va, val.to_bits());
                }

                Opcode::DoubleToInt => {
                    let val = f64::from_bits(frame.get_wide(insn.vb)) as i32;
                    frame.set_reg(insn.va, val as u32);
                }
                Opcode::DoubleToLong => {
                    let val = f64::from_bits(frame.get_wide(insn.vb)) as i64;
                    frame.set_wide(insn.va, val as u64);
                }
                Opcode::DoubleToFloat => {
                    let val = f64::from_bits(frame.get_wide(insn.vb)) as f32;
                    frame.set_reg(insn.va, val.to_bits());
                }

                Opcode::IntToByte => {
                    let val = (frame.get_reg(insn.vb) as i32) as i8 as i32;
                    frame.set_reg(insn.va, val as u32);
                }
                Opcode::IntToChar => {
                    let val = frame.get_reg(insn.vb) as u16 as u32;
                    frame.set_reg(insn.va, val);
                }
                Opcode::IntToShort => {
                    let val = (frame.get_reg(insn.vb) as i32) as i16 as i32;
                    frame.set_reg(insn.va, val as u32);
                }

                Opcode::AddInt => {
                    let a = frame.get_reg(insn.vb) as i32;
                    let b = frame.get_reg(insn.vc) as i32;
                    frame.set_reg(insn.va, a.wrapping_add(b) as u32);
                }
                Opcode::SubInt => {
                    let a = frame.get_reg(insn.vb) as i32;
                    let b = frame.get_reg(insn.vc) as i32;
                    frame.set_reg(insn.va, a.wrapping_sub(b) as u32);
                }
                Opcode::MulInt => {
                    let a = frame.get_reg(insn.vb) as i32;
                    let b = frame.get_reg(insn.vc) as i32;
                    frame.set_reg(insn.va, a.wrapping_mul(b) as u32);
                }

                Opcode::DivInt => {
                    let a = frame.get_reg(insn.vb) as i32;
                    let b = frame.get_reg(insn.vc) as i32;
                    if b == 0 {
                        throw_catchable!("Ljava/lang/ArithmeticException;", "/ by zero");
                    }

                    frame.set_reg(insn.va, a.wrapping_div(b) as u32);
                }

                Opcode::RemInt => {
                    let a = frame.get_reg(insn.vb) as i32;
                    let b = frame.get_reg(insn.vc) as i32;
                    if b == 0 {
                        throw_catchable!("Ljava/lang/ArithmeticException;", "/ by zero");
                    }

                    frame.set_reg(insn.va, a.wrapping_rem(b) as u32);
                }

                Opcode::AndInt => {
                    frame.set_reg(insn.va, frame.get_reg(insn.vb) & frame.get_reg(insn.vc));
                }
                Opcode::OrInt => {
                    frame.set_reg(insn.va, frame.get_reg(insn.vb) | frame.get_reg(insn.vc));
                }
                Opcode::XorInt => {
                    frame.set_reg(insn.va, frame.get_reg(insn.vb) ^ frame.get_reg(insn.vc));
                }

                Opcode::ShlInt => {
                    let a = frame.get_reg(insn.vb);
                    let shift = frame.get_reg(insn.vc) & 0x1f;
                    frame.set_reg(insn.va, a << shift);
                }
                Opcode::ShrInt => {
                    let a = frame.get_reg(insn.vb) as i32;
                    let shift = frame.get_reg(insn.vc) & 0x1f;
                    frame.set_reg(insn.va, (a >> shift) as u32);
                }
                Opcode::UshrInt => {
                    let a = frame.get_reg(insn.vb);
                    let shift = frame.get_reg(insn.vc) & 0x1f;
                    frame.set_reg(insn.va, a >> shift);
                }

                Opcode::AddLong => {
                    let a = frame.get_wide(insn.vb) as i64;
                    let b = frame.get_wide(insn.vc) as i64;
                    frame.set_wide(insn.va, a.wrapping_add(b) as u64);
                }
                Opcode::SubLong => {
                    let a = frame.get_wide(insn.vb) as i64;
                    let b = frame.get_wide(insn.vc) as i64;
                    frame.set_wide(insn.va, a.wrapping_sub(b) as u64);
                }
                Opcode::MulLong => {
                    let a = frame.get_wide(insn.vb) as i64;
                    let b = frame.get_wide(insn.vc) as i64;
                    frame.set_wide(insn.va, a.wrapping_mul(b) as u64);
                }

                Opcode::DivLong => {
                    let a = frame.get_wide(insn.vb) as i64;
                    let b = frame.get_wide(insn.vc) as i64;
                    if b == 0 {
                        throw_catchable!("Ljava/lang/ArithmeticException;", "/ by zero");
                    }

                    frame.set_wide(insn.va, a.wrapping_div(b) as u64);
                }

                Opcode::RemLong => {
                    let a = frame.get_wide(insn.vb) as i64;
                    let b = frame.get_wide(insn.vc) as i64;
                    if b == 0 {
                        throw_catchable!("Ljava/lang/ArithmeticException;", "/ by zero");
                    }

                    frame.set_wide(insn.va, a.wrapping_rem(b) as u64);
                }

                Opcode::AndLong => {
                    frame.set_wide(insn.va, frame.get_wide(insn.vb) & frame.get_wide(insn.vc));
                }
                Opcode::OrLong => {
                    frame.set_wide(insn.va, frame.get_wide(insn.vb) | frame.get_wide(insn.vc));
                }
                Opcode::XorLong => {
                    frame.set_wide(insn.va, frame.get_wide(insn.vb) ^ frame.get_wide(insn.vc));
                }

                Opcode::ShlLong => {
                    let a = frame.get_wide(insn.vb);
                    let shift = frame.get_reg(insn.vc) & 0x3f;
                    frame.set_wide(insn.va, a << shift);
                }
                Opcode::ShrLong => {
                    let a = frame.get_wide(insn.vb) as i64;
                    let shift = frame.get_reg(insn.vc) & 0x3f;
                    frame.set_wide(insn.va, (a >> shift) as u64);
                }
                Opcode::UshrLong => {
                    let a = frame.get_wide(insn.vb);
                    let shift = frame.get_reg(insn.vc) & 0x3f;
                    frame.set_wide(insn.va, a >> shift);
                }

                Opcode::AddFloat => {
                    let a = f32::from_bits(frame.get_reg(insn.vb));
                    let b = f32::from_bits(frame.get_reg(insn.vc));
                    frame.set_reg(insn.va, (a + b).to_bits());
                }
                Opcode::SubFloat => {
                    let a = f32::from_bits(frame.get_reg(insn.vb));
                    let b = f32::from_bits(frame.get_reg(insn.vc));
                    frame.set_reg(insn.va, (a - b).to_bits());
                }
                Opcode::MulFloat => {
                    let a = f32::from_bits(frame.get_reg(insn.vb));
                    let b = f32::from_bits(frame.get_reg(insn.vc));
                    frame.set_reg(insn.va, (a * b).to_bits());
                }

                Opcode::DivFloat => {
                    let a = f32::from_bits(frame.get_reg(insn.vb));
                    let b = f32::from_bits(frame.get_reg(insn.vc));
                    frame.set_reg(insn.va, (a / b).to_bits());
                }
                Opcode::RemFloat => {
                    let a = f32::from_bits(frame.get_reg(insn.vb));
                    let b = f32::from_bits(frame.get_reg(insn.vc));
                    frame.set_reg(insn.va, (a % b).to_bits());
                }

                Opcode::AddDouble => {
                    let a = f64::from_bits(frame.get_wide(insn.vb));
                    let b = f64::from_bits(frame.get_wide(insn.vc));
                    frame.set_wide(insn.va, (a + b).to_bits());
                }
                Opcode::SubDouble => {
                    let a = f64::from_bits(frame.get_wide(insn.vb));
                    let b = f64::from_bits(frame.get_wide(insn.vc));
                    frame.set_wide(insn.va, (a - b).to_bits());
                }
                Opcode::MulDouble => {
                    let a = f64::from_bits(frame.get_wide(insn.vb));
                    let b = f64::from_bits(frame.get_wide(insn.vc));
                    frame.set_wide(insn.va, (a * b).to_bits());
                }

                Opcode::DivDouble => {
                    let a = f64::from_bits(frame.get_wide(insn.vb));
                    let b = f64::from_bits(frame.get_wide(insn.vc));
                    frame.set_wide(insn.va, (a / b).to_bits());
                }
                Opcode::RemDouble => {
                    let a = f64::from_bits(frame.get_wide(insn.vb));
                    let b = f64::from_bits(frame.get_wide(insn.vc));
                    frame.set_wide(insn.va, (a % b).to_bits());
                }

                Opcode::AddInt2Addr => {
                    let a = frame.get_reg(insn.va) as i32;
                    let b = frame.get_reg(insn.vb) as i32;
                    frame.set_reg(insn.va, a.wrapping_add(b) as u32);
                }
                Opcode::SubInt2Addr => {
                    let a = frame.get_reg(insn.va) as i32;
                    let b = frame.get_reg(insn.vb) as i32;
                    frame.set_reg(insn.va, a.wrapping_sub(b) as u32);
                }
                Opcode::MulInt2Addr => {
                    let a = frame.get_reg(insn.va) as i32;
                    let b = frame.get_reg(insn.vb) as i32;
                    frame.set_reg(insn.va, a.wrapping_mul(b) as u32);
                }

                Opcode::DivInt2Addr => {
                    let a = frame.get_reg(insn.va) as i32;
                    let b = frame.get_reg(insn.vb) as i32;
                    if b == 0 {
                        throw_catchable!("Ljava/lang/ArithmeticException;", "/ by zero");
                    }

                    frame.set_reg(insn.va, a.wrapping_div(b) as u32);
                }

                Opcode::RemInt2Addr => {
                    let a = frame.get_reg(insn.va) as i32;
                    let b = frame.get_reg(insn.vb) as i32;
                    if b == 0 {
                        throw_catchable!("Ljava/lang/ArithmeticException;", "/ by zero");
                    }

                    frame.set_reg(insn.va, a.wrapping_rem(b) as u32);
                }

                Opcode::AndInt2Addr => {
                    frame.set_reg(insn.va, frame.get_reg(insn.va) & frame.get_reg(insn.vb));
                }
                Opcode::OrInt2Addr => {
                    frame.set_reg(insn.va, frame.get_reg(insn.va) | frame.get_reg(insn.vb));
                }
                Opcode::XorInt2Addr => {
                    frame.set_reg(insn.va, frame.get_reg(insn.va) ^ frame.get_reg(insn.vb));
                }

                Opcode::ShlInt2Addr => {
                    let a = frame.get_reg(insn.va);
                    let shift = frame.get_reg(insn.vb) & 0x1f;
                    frame.set_reg(insn.va, a << shift);
                }
                Opcode::ShrInt2Addr => {
                    let a = frame.get_reg(insn.va) as i32;
                    let shift = frame.get_reg(insn.vb) & 0x1f;
                    frame.set_reg(insn.va, (a >> shift) as u32);
                }
                Opcode::UshrInt2Addr => {
                    let a = frame.get_reg(insn.va);
                    let shift = frame.get_reg(insn.vb) & 0x1f;
                    frame.set_reg(insn.va, a >> shift);
                }

                Opcode::AddLong2Addr => {
                    let a = frame.get_wide(insn.va) as i64;
                    let b = frame.get_wide(insn.vb) as i64;
                    frame.set_wide(insn.va, a.wrapping_add(b) as u64);
                }
                Opcode::SubLong2Addr => {
                    let a = frame.get_wide(insn.va) as i64;
                    let b = frame.get_wide(insn.vb) as i64;
                    frame.set_wide(insn.va, a.wrapping_sub(b) as u64);
                }
                Opcode::MulLong2Addr => {
                    let a = frame.get_wide(insn.va) as i64;
                    let b = frame.get_wide(insn.vb) as i64;
                    frame.set_wide(insn.va, a.wrapping_mul(b) as u64);
                }

                Opcode::DivLong2Addr => {
                    let a = frame.get_wide(insn.va) as i64;
                    let b = frame.get_wide(insn.vb) as i64;
                    if b == 0 {
                        throw_catchable!("Ljava/lang/ArithmeticException;", "/ by zero");
                    }

                    frame.set_wide(insn.va, a.wrapping_div(b) as u64);
                }

                Opcode::RemLong2Addr => {
                    let a = frame.get_wide(insn.va) as i64;
                    let b = frame.get_wide(insn.vb) as i64;
                    if b == 0 {
                        throw_catchable!("Ljava/lang/ArithmeticException;", "/ by zero");
                    }

                    frame.set_wide(insn.va, a.wrapping_rem(b) as u64);
                }

                Opcode::AndLong2Addr => {
                    frame.set_wide(insn.va, frame.get_wide(insn.va) & frame.get_wide(insn.vb));
                }
                Opcode::OrLong2Addr => {
                    frame.set_wide(insn.va, frame.get_wide(insn.va) | frame.get_wide(insn.vb));
                }
                Opcode::XorLong2Addr => {
                    frame.set_wide(insn.va, frame.get_wide(insn.va) ^ frame.get_wide(insn.vb));
                }

                Opcode::ShlLong2Addr => {
                    let a = frame.get_wide(insn.va);
                    let shift = frame.get_reg(insn.vb) & 0x3f;
                    frame.set_wide(insn.va, a << shift);
                }
                Opcode::ShrLong2Addr => {
                    let a = frame.get_wide(insn.va) as i64;
                    let shift = frame.get_reg(insn.vb) & 0x3f;
                    frame.set_wide(insn.va, (a >> shift) as u64);
                }
                Opcode::UshrLong2Addr => {
                    let a = frame.get_wide(insn.va);
                    let shift = frame.get_reg(insn.vb) & 0x3f;
                    frame.set_wide(insn.va, a >> shift);
                }

                Opcode::AddFloat2Addr => {
                    let a = f32::from_bits(frame.get_reg(insn.va));
                    let b = f32::from_bits(frame.get_reg(insn.vb));
                    frame.set_reg(insn.va, (a + b).to_bits());
                }
                Opcode::SubFloat2Addr => {
                    let a = f32::from_bits(frame.get_reg(insn.va));
                    let b = f32::from_bits(frame.get_reg(insn.vb));
                    frame.set_reg(insn.va, (a - b).to_bits());
                }
                Opcode::MulFloat2Addr => {
                    let a = f32::from_bits(frame.get_reg(insn.va));
                    let b = f32::from_bits(frame.get_reg(insn.vb));
                    frame.set_reg(insn.va, (a * b).to_bits());
                }

                Opcode::DivFloat2Addr => {
                    let a = f32::from_bits(frame.get_reg(insn.va));
                    let b = f32::from_bits(frame.get_reg(insn.vb));
                    frame.set_reg(insn.va, (a / b).to_bits());
                }
                Opcode::RemFloat2Addr => {
                    let a = f32::from_bits(frame.get_reg(insn.va));
                    let b = f32::from_bits(frame.get_reg(insn.vb));
                    frame.set_reg(insn.va, (a % b).to_bits());
                }

                Opcode::AddDouble2Addr => {
                    let a = f64::from_bits(frame.get_wide(insn.va));
                    let b = f64::from_bits(frame.get_wide(insn.vb));
                    frame.set_wide(insn.va, (a + b).to_bits());
                }
                Opcode::SubDouble2Addr => {
                    let a = f64::from_bits(frame.get_wide(insn.va));
                    let b = f64::from_bits(frame.get_wide(insn.vb));
                    frame.set_wide(insn.va, (a - b).to_bits());
                }
                Opcode::MulDouble2Addr => {
                    let a = f64::from_bits(frame.get_wide(insn.va));
                    let b = f64::from_bits(frame.get_wide(insn.vb));
                    frame.set_wide(insn.va, (a * b).to_bits());
                }

                Opcode::DivDouble2Addr => {
                    let a = f64::from_bits(frame.get_wide(insn.va));
                    let b = f64::from_bits(frame.get_wide(insn.vb));
                    frame.set_wide(insn.va, (a / b).to_bits());
                }
                Opcode::RemDouble2Addr => {
                    let a = f64::from_bits(frame.get_wide(insn.va));
                    let b = f64::from_bits(frame.get_wide(insn.vb));
                    frame.set_wide(insn.va, (a % b).to_bits());
                }

                Opcode::AddLitIfEq
                | Opcode::AddLitIfNe
                | Opcode::AddLitIfLt
                | Opcode::AddLitIfGe
                | Opcode::AddLitIfGt
                | Opcode::AddLitIfLe
                | Opcode::AddLitIfEqz
                | Opcode::AddLitIfNez
                | Opcode::AddLitIfLtz
                | Opcode::AddLitIfGez
                | Opcode::AddLitIfGtz
                | Opcode::AddLitIfLez => {
                    let a = (frame.get_reg(insn.vb) as i32).wrapping_add(insn.literal as i32);
                    frame.set_reg(insn.va, a as u32);
                    let taken = match insn.opcode {
                        Opcode::AddLitIfEq => a == frame.get_reg(insn.vc) as i32,
                        Opcode::AddLitIfNe => a != frame.get_reg(insn.vc) as i32,
                        Opcode::AddLitIfLt => a < frame.get_reg(insn.vc) as i32,
                        Opcode::AddLitIfGe => a >= frame.get_reg(insn.vc) as i32,
                        Opcode::AddLitIfGt => a > frame.get_reg(insn.vc) as i32,
                        Opcode::AddLitIfLe => a <= frame.get_reg(insn.vc) as i32,
                        Opcode::AddLitIfEqz => a == 0,
                        Opcode::AddLitIfNez => a != 0,
                        Opcode::AddLitIfLtz => a < 0,
                        Opcode::AddLitIfGez => a >= 0,
                        Opcode::AddLitIfGtz => a > 0,

                        _ => a <= 0,
                    };
                    if taken {
                        gc_poll!(insn);
                        insn_idx = insn.index as usize;
                    } else {
                        insn_idx += 2;
                    }

                    continue;
                }

                Opcode::AddIntLit16 | Opcode::AddIntLit8 => {
                    let a = frame.get_reg(insn.vb) as i32;
                    frame.set_reg(insn.va, a.wrapping_add(insn.literal as i32) as u32);
                }
                Opcode::RsubInt | Opcode::RsubIntLit8 => {
                    let a = frame.get_reg(insn.vb) as i32;
                    frame.set_reg(insn.va, (insn.literal as i32).wrapping_sub(a) as u32);
                }
                Opcode::MulIntLit16 | Opcode::MulIntLit8 => {
                    let a = frame.get_reg(insn.vb) as i32;
                    frame.set_reg(insn.va, a.wrapping_mul(insn.literal as i32) as u32);
                }

                Opcode::DivIntLit16 | Opcode::DivIntLit8 => {
                    let a = frame.get_reg(insn.vb) as i32;
                    let b = insn.literal as i32;
                    if b == 0 {
                        throw_catchable!("Ljava/lang/ArithmeticException;", "/ by zero");
                    }

                    frame.set_reg(insn.va, a.wrapping_div(b) as u32);
                }

                Opcode::RemIntLit16 | Opcode::RemIntLit8 => {
                    let a = frame.get_reg(insn.vb) as i32;
                    let b = insn.literal as i32;
                    if b == 0 {
                        throw_catchable!("Ljava/lang/ArithmeticException;", "/ by zero");
                    }

                    frame.set_reg(insn.va, a.wrapping_rem(b) as u32);
                }

                Opcode::AndIntLit16 | Opcode::AndIntLit8 => {
                    frame.set_reg(insn.va, frame.get_reg(insn.vb) & (insn.literal as u32));
                }
                Opcode::OrIntLit16 | Opcode::OrIntLit8 => {
                    frame.set_reg(insn.va, frame.get_reg(insn.vb) | (insn.literal as u32));
                }
                Opcode::XorIntLit16 | Opcode::XorIntLit8 => {
                    frame.set_reg(insn.va, frame.get_reg(insn.vb) ^ (insn.literal as u32));
                }

                Opcode::ShlIntLit8 => {
                    let a = frame.get_reg(insn.vb);
                    let shift = (insn.literal as u32) & 0x1f;
                    frame.set_reg(insn.va, a << shift);
                }
                Opcode::ShrIntLit8 => {
                    let a = frame.get_reg(insn.vb) as i32;
                    let shift = (insn.literal as u32) & 0x1f;
                    frame.set_reg(insn.va, (a >> shift) as u32);
                }
                Opcode::UshrIntLit8 => {
                    let a = frame.get_reg(insn.vb);
                    let shift = (insn.literal as u32) & 0x1f;
                    frame.set_reg(insn.va, a >> shift);
                }
            }

            insn_idx += 1;
        }

        Ok(vm.return_val)
    })();

    let gc_remainder = 1024 - gc_counter;
    if gc_remainder > 0 {
        if vm.callback_gc_counter <= gc_remainder {
            vm.callback_gc_counter = 1024;
            vm.maybe_collect();
        } else {
            vm.callback_gc_counter -= gc_remainder;
        }
    }

    let res = match result {
        Err(mut err) if !err.fault_attached() => {
            let fault_pc = pre.insn_pcs.get(insn_idx).copied().unwrap_or(0) as usize;
            vm.update_top_pc(fault_pc);
            let report = vm.fault_report(dex, &frame, fault_pc);
            err.attach_fault(report);
            Err(err)
        }
        res => res,
    };

    let regs = std::mem::take(&mut frame.registers);
    vm.release_registers(regs);
    vm.pop_frame();
    res
}

#[cold]
#[inline(never)]
fn const_string_cold(vm: &mut Vm, dex: &DexFile, idx: usize, index: u32) -> Result<u32, VmError> {
    let text = dex.get_string(index).ok_or_else(|| format!("Invalid string index {}", index))?;
    let obj_id = vm.get_or_create_interned_string(text);
    if let Some(cell) = dex.interned_string_ids.get(idx) {
        cell.store(obj_id, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(obj_id)
}

#[cold]
#[inline(never)]
fn const_class_cold(vm: &mut Vm, dex: &DexFile, idx: usize, index: u32) -> Result<u32, VmError> {
    let class_str = dex.get_type_name(index).ok_or_else(|| format!("Invalid type index {}", index))?;
    let obj_id = vm.get_or_create_class_object(class_str);
    if let Some(cell) = dex.class_object_ids.get(idx) {
        cell.store(obj_id, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(obj_id)
}

#[cold]
#[inline(never)]
fn iget_fallback_cold(vm: &Vm, dex: &DexFile, obj_id: u32, index: u32) -> u32 {
    if let Some((_, _, field_name)) = dex.get_field(index) {
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(obj_id) {
            return fields.get(field_name).copied().unwrap_or(0);
        }
    }
    0
}

#[cold]
#[inline(never)]
fn iget_wide_fallback_cold(vm: &Vm, dex: &DexFile, obj_id: u32, index: u32) -> u64 {
    if let Some((_, _, field_name)) = dex.get_field(index) {
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(obj_id) {
            let low = fields.get(field_name).copied().unwrap_or(0) as u64;
            let high = with_high_key(field_name, |k| fields.get(k).copied().unwrap_or(0)) as u64;
            return low | (high << 32);
        }
    }
    0
}

#[cold]
#[inline(never)]
fn iput_fallback_cold(vm: &mut Vm, dex: &DexFile, obj_id: u32, index: u32, val: u32) {
    if let Some((_, _, field_name)) = dex.get_field(index) {
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(obj_id) {
            if let Some(entry) = fields.get_mut(field_name) {
                *entry = val;
            } else {
                fields.insert(field_name.to_string(), val);
            }
        }
    }
}

#[cold]
#[inline(never)]
fn iput_wide_fallback_cold(vm: &mut Vm, dex: &DexFile, obj_id: u32, index: u32, val: u64) {
    if let Some((_, _, field_name)) = dex.get_field(index) {
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(obj_id) {
            let low = (val & 0xffffffff) as u32;
            let high = ((val >> 32) & 0xffffffff) as u32;
            if let Some(entry) = fields.get_mut(field_name) {
                *entry = low;
            } else {
                fields.insert(field_name.to_string(), low);
            }

            let updated = with_high_key(field_name, |k| {
                if let Some(entry) = fields.get_mut(k) {
                    *entry = high;
                    true
                } else {
                    false
                }
            });

            if !updated {
                fields.insert(format!("{}_high", field_name), high);
            }
        }
    }
}

// Payload pseudo-instructions are guest-controlled: the offset, ident,
// declared size, and every word read from the payload are bounds-checked
// against the code item before use. Malformed payloads fall through /
// no-op instead of panicking the host.
fn payload_pc(frame: &CallFrame, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn, ident: u16) -> Option<usize> {
    let pc = pre.insn_pcs.get(insn_idx).copied()? as i64 + insn.literal;
    let pc = usize::try_from(pc).ok()?;
    if frame.code.insns.get(pc) == Some(&ident) {
        Some(pc)
    } else {
        None
    }
}

fn payload_i32(insns: &[u16], pc: usize) -> Option<i32> {
    let low = *insns.get(pc)? as u32;
    let high = *insns.get(pc + 1)? as u32;
    Some((low | (high << 16)) as i32)
}

fn switch_target_idx(frame: &CallFrame, pre: &crate::opcode::PredecodedCode, insn_idx: usize, target_offset: i32) -> Option<usize> {
    if target_offset == 0 {
        return None;
    }

    let target_pc = usize::try_from(pre.insn_pcs.get(insn_idx).copied()? as i64 + target_offset as i64).ok()?;
    let idx = pre.pc_to_idx.get(target_pc).copied()? as usize;
    if idx < pre.insns.len() && target_pc < frame.code.insns.len() {
        Some(idx)
    } else {
        None
    }
}

#[cold]
#[inline(never)]
fn fill_array_data_cold(vm: &mut Vm, frame: &CallFrame, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) {
    let arr_id = frame.get_reg(insn.va);
    let Some(table_pc) = payload_pc(frame, pre, insn_idx, insn, 0x0300) else {
        return;
    };
    if table_pc + 4 <= frame.code.insns.len() {
        let elem_width = frame.code.insns[table_pc + 1] as usize;
        let size = (frame.code.insns[table_pc + 2] as u32
            | ((frame.code.insns[table_pc + 3] as u32) << 16)) as usize;

        let data_start = table_pc + 4;
        if let Some(DalvikObject::Array { data, .. }) = vm.heap.get_mut(arr_id) {
            let (expected_width, array_len) = match &*data {
                ArrayData::Boolean(v) => (1, v.len()),
                ArrayData::Byte(v) => (1, v.len()),
                ArrayData::Char(v) => (2, v.len()),
                ArrayData::Short(v) => (2, v.len()),
                ArrayData::Int(v) => (4, v.len()),
                ArrayData::Float(v) => (4, v.len()),
                ArrayData::Long(v) => (8, v.len()),
                ArrayData::Double(v) => (8, v.len()),
                ArrayData::Object(_) => return,
            };

            if elem_width != expected_width {
                return;
            }

            let effective = size.min(array_len);
            let units_needed = if expected_width == 1 { effective.div_ceil(2) } else { effective * (expected_width / 2) };
            if data_start + units_needed > frame.code.insns.len() {
                return;
            }
            match data {
                ArrayData::Int(v) => {
                    for (i, item) in v.iter_mut().enumerate().take(size) {
                        let low = frame.code.insns[data_start + i * 2] as u32;
                        let high = frame.code.insns[data_start + i * 2 + 1] as u32;
                        *item = (low | (high << 16)) as i32;
                    }
                }

                ArrayData::Byte(v) => {
                    for i in 0..size.min(v.len()) {
                        let unit = frame.code.insns[data_start + i / 2];
                        let byte = if i % 2 == 0 { unit & 0xff } else { unit >> 8 };
                        if i < v.len() {
                            v[i] = byte as u8 as i8;
                        }
                    }
                }

                ArrayData::Boolean(v) => {
                    for i in 0..size.min(v.len()) {
                        let unit = frame.code.insns[data_start + i / 2];
                        let byte = if i % 2 == 0 { unit & 0xff } else { unit >> 8 };
                        if i < v.len() {
                            v[i] = byte as u8;
                        }
                    }
                }

                ArrayData::Char(v) => {
                    for (i, item) in v.iter_mut().enumerate().take(size) {
                        *item = frame.code.insns[data_start + i];
                    }
                }

                ArrayData::Short(v) => {
                    for (i, item) in v.iter_mut().enumerate().take(size) {
                        *item = frame.code.insns[data_start + i] as i16;
                    }
                }

                ArrayData::Float(v) => {
                    for (i, item) in v.iter_mut().enumerate().take(size) {
                        let low = frame.code.insns[data_start + i * 2] as u32;
                        let high = frame.code.insns[data_start + i * 2 + 1] as u32;
                        *item = f32::from_bits(low | (high << 16));
                    }
                }

                ArrayData::Long(v) => {
                    for (i, item) in v.iter_mut().enumerate().take(size) {
                        let mut bits = 0u64;
                        for k in 0..4 {
                            bits |= (frame.code.insns[data_start + i * 4 + k] as u64) << (16 * k);
                        }
                        *item = bits as i64;
                    }
                }

                ArrayData::Double(v) => {
                    for (i, item) in v.iter_mut().enumerate().take(size) {
                        let mut bits = 0u64;
                        for k in 0..4 {
                            bits |= (frame.code.insns[data_start + i * 4 + k] as u64) << (16 * k);
                        }
                        *item = f64::from_bits(bits);
                    }
                }

                _ => {}
            }
        }
    }
}

#[cold]
#[inline(never)]
fn throw_cold(vm: &mut Vm, dex: &DexFile, frame: &CallFrame, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) -> Result<usize, VmError> {
    let thrown = frame.get_reg(insn.va);
    let ex_id = if thrown == 0 || !matches!(vm.heap.get(thrown), Some(DalvikObject::Instance { .. })) { new_exception_id(vm, "Ljava/lang/NullPointerException;", "throw with null exception") } else { thrown };
    let pc_before = pre.insn_pcs[insn_idx] as usize;
    vm.update_top_pc(pc_before);
    vm.caught_exception = Some(ex_id);
    vm.record_exception_trace(ex_id);
    let (ex_class, msg) = match vm.heap.get(ex_id) {
        Some(DalvikObject::Instance { class_name, fields }) => {
            let m = fields.get(crate::vm::FIELD_DETAIL_MESSAGE)
                .or_else(|| fields.get("message"))
                .and_then(|&mid| vm.heap.get_string(mid))
                .unwrap_or("")
                .to_string();
            (*class_name, m)
        }
        _ => (crate::vm::intern_class_name("Ljava/lang/Throwable;"), String::new()),
    };

    if let Some(target_pc) = find_catch_handler(vm, dex, frame.code, pc_before, &ex_class) {
        return Ok(pre.pc_to_idx.get(target_pc).copied().unwrap_or(u32::MAX) as usize);
    }

    let formatted = vm.format_exception(ex_id);
    return Err(if !formatted.is_empty() {
        formatted
    } else {
        format!("{}: {} at {}.{} (pc {})\n{}", clean_class_name(&ex_class).replace('/', "."), msg, frame.class_name, frame.method_name, pc_before, vm.format_stack_trace())
    }.into());
}

#[cold]
#[inline(never)]
fn switch_cold(frame: &CallFrame, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) -> Option<usize> {
    let test_val = frame.get_reg(insn.va) as i32;
    let insns = &frame.code.insns;

    if insn.opcode == Opcode::PackedSwitch {
        let table_pc = payload_pc(frame, pre, insn_idx, insn, 0x0100)?;
        let size = *insns.get(table_pc + 1)? as usize;
        if table_pc.checked_add(4 + size * 2)? > insns.len() {
            return None;
        }

        let low = payload_i32(insns, table_pc + 2)? as i64;
        let value = test_val as i64;
        if value < low || value >= low + size as i64 {
            return None;
        }

        let idx = (value - low) as usize;
        let target_offset = payload_i32(insns, table_pc + 4 + idx * 2)?;
        return switch_target_idx(frame, pre, insn_idx, target_offset);
    }

    let table_pc = payload_pc(frame, pre, insn_idx, insn, 0x0200)?;
    let size = *insns.get(table_pc + 1)? as usize;
    if table_pc.checked_add(2 + size * 4)? > insns.len() {
        return None;
    }

    let keys_start = table_pc + 2;
    let targets_start = keys_start + size * 2;
    let mut lo = 0usize;
    let mut hi = size;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let key = payload_i32(insns, keys_start + mid * 2)?;

        if key == test_val {
            let target_offset = payload_i32(insns, targets_start + mid * 2)?;
            return switch_target_idx(frame, pre, insn_idx, target_offset);
        } else if key < test_val {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }

    None
}

#[inline(always)]
fn resolve_static_field<'a>(
    vm: &mut Vm,
    dex: &'a DexFile,
    field_idx: u32,
) -> Result<(&'a str, &'a str, bool), VmError> {
    let idx = field_idx as usize;
    let (cls, _, field_name) = dex.get_field(field_idx)
        .ok_or_else(|| format!("Invalid field index {}", field_idx))?;
    if let Some(cell) = dex.static_field_declaring_classes.get(idx) {
        if let Some((generation, decl, found)) = cell.get() {
            if *generation == vm.cache_tag {
                return Ok((decl.as_str(), field_name, *found));
            }
        }

        let (decl, found) = match vm.find_static_field_declaring_class(cls, field_name) {
            Some(decl) => (decl, true),
            None => (cls.to_string(), false),
        };

        let stored = cell.store((vm.cache_tag, decl, found));
        Ok((stored.1.as_str(), field_name, stored.2))
    } else {
        Ok((cls, field_name, false))
    }
}

#[inline(always)]
fn field_slot(vm: &mut Vm, dex: &DexFile, field_idx: u32) -> Result<u32, VmError> {
    let (cls, _, name) = dex.get_field(field_idx)
        .ok_or_else(|| format!("Invalid field index {}", field_idx))?;
    Ok(vm.get_or_compute_field_slot(cls, name).unwrap_or(u32::MAX))
}

// Cold bake-time store verification: the opcode category must match
// the declared slot kind, or a forged dex could hide a reference in
// a primitive slot that precise GC marking does not trace. Runs once
// per instruction at bake, never on the hot path.
fn verify_field_opcode(vm: &mut Vm, dex: &DexFile, insn: &DecodedInsn, slot: u32) -> Result<(), VmError> {
    if slot == u32::MAX {
        return Ok(());
    }
    let (cls, ftype, name) = dex.get_field(insn.index)
        .ok_or_else(|| format!("Invalid field index {}", insn.index))?;
    let slot_ref = vm.field_slot_is_ref(cls, slot);
    // Only stores can hide a reference from precise marking; fused
    // iget-if-eqz/nez/return legitimately read reference fields.
    let ok = match insn.opcode {
        Opcode::IputObject => slot_ref,
        Opcode::IputWide => !slot_ref && matches!(ftype, "J" | "D"),
        Opcode::Iput | Opcode::IputBoolean | Opcode::IputByte | Opcode::IputChar | Opcode::IputShort => !slot_ref,
        _ => true,
    };
    if ok {
        Ok(())
    } else {
        Err(format!("java.lang.IncompatibleClassChangeError: field {}.{}:{} accessed with mismatched opcode", cls, name, ftype).into())
    }
}

#[inline(always)]
fn baked_field_slot(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) -> Result<u32, VmError> {
    // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
    let cell = unsafe { pre.field_slots.get_unchecked(insn_idx) };
    if let Some(slot) = cell.load(vm.field_epoch) {
        return Ok(slot);
    }
    baked_field_slot_cold(vm, dex, pre, insn_idx, insn)
}

#[cold]
#[inline(never)]
fn baked_field_slot_cold(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) -> Result<u32, VmError> {
    let slot = field_slot(vm, dex, insn.index)?;
    verify_field_opcode(vm, dex, insn, slot)?;
    // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
    let cell = unsafe { pre.field_slots.get_unchecked(insn_idx) };
    cell.store(vm.field_epoch, slot);
    Ok(slot)
}

#[inline(always)]
fn sget_value(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, field_idx: u32) -> Result<u64, VmError> {
    // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
    let cell = unsafe { pre.field_slots.get_unchecked(insn_idx) };
    if let Some(slot) = cell.load(vm.field_epoch) {
        if slot != u32::MAX {
            // SAFETY: The slot was stored under this Vm's field_epoch only after the slot was allocated in static_slots, which never shrinks.
            return Ok(unsafe { *vm.static_slots.get_unchecked(slot as usize) });
        }
    }
    sget_value_cold(vm, dex, pre, insn_idx, field_idx)
}

#[cold]
#[inline(never)]
fn sget_value_cold(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, field_idx: u32) -> Result<u64, VmError> {
    if let Some(cell) = dex.static_field_slots.get(field_idx as usize) {
        let slot = cell.load(std::sync::atomic::Ordering::Relaxed);
        if slot != u32::MAX {
            // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
            unsafe { pre.field_slots.get_unchecked(insn_idx) }.store(vm.field_epoch, slot);
            return Ok(vm.static_slots.get(slot as usize).copied().unwrap_or(0));
        }
    }

    let (decl_cls, field_name, found) = resolve_static_field(vm, dex, field_idx)?;
    ensure_class_initialized_vm_error(vm, decl_cls)?;
    let val = if found { vm.get_static_field_resolved(decl_cls, field_name) } else { vm.get_static_field(decl_cls, field_name) };
    {
        let slot = vm.static_slot_id(decl_cls, field_name);
        if !found {
            if let Some(entry) = vm.static_slots.get_mut(slot as usize) {
                *entry = val;
            }
        }

        if let Some(cell) = dex.static_field_slots.get(field_idx as usize) {
            cell.store(slot, std::sync::atomic::Ordering::Relaxed);
        }

        // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
        unsafe { pre.field_slots.get_unchecked(insn_idx) }.store(vm.field_epoch, slot);
    }

    Ok(val)
}

#[inline(always)]
fn sput_value(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, field_idx: u32, val: u64) -> Result<(), VmError> {
    // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
    let cell = unsafe { pre.field_slots.get_unchecked(insn_idx) };
    if let Some(slot) = cell.load(vm.field_epoch) {
        if slot != u32::MAX {
            // SAFETY: The slot was stored under this Vm's field_epoch only after the slot was allocated in static_slots, which never shrinks.
            unsafe { *vm.static_slots.get_unchecked_mut(slot as usize) = val; }
            return Ok(());
        }
    }
    sput_value_cold(vm, dex, pre, insn_idx, field_idx, val)
}

#[cold]
#[inline(never)]
fn sput_value_cold(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, field_idx: u32, val: u64) -> Result<(), VmError> {
    if let Some(cell) = dex.static_field_slots.get(field_idx as usize) {
        let slot = cell.load(std::sync::atomic::Ordering::Relaxed);
        if slot != u32::MAX {
            // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
            unsafe { pre.field_slots.get_unchecked(insn_idx) }.store(vm.field_epoch, slot);
            if let Some(entry) = vm.static_slots.get_mut(slot as usize) {
                *entry = val;
            }
            return Ok(());
        }
    }

    let (decl_cls, field_name, found) = resolve_static_field(vm, dex, field_idx)?;
    ensure_class_initialized_vm_error(vm, decl_cls)?;
    if found {
        vm.set_static_field_resolved(decl_cls, field_name, val);
    } else {
        vm.set_static_field(decl_cls, field_name, val);
    }

    let slot = vm.static_slot_id(decl_cls, field_name);
    if let Some(entry) = vm.static_slots.get_mut(slot as usize) {
        *entry = val;
    }

    if let Some(cell) = dex.static_field_slots.get(field_idx as usize) {
        cell.store(slot, std::sync::atomic::Ordering::Relaxed);
    }

    // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
    unsafe { pre.field_slots.get_unchecked(insn_idx) }.store(vm.field_epoch, slot);
    Ok(())
}

fn array_kind(type_name: &str) -> u8 {
    match type_name {
        "[Z" => 1,
        "[B" => 2,
        "[C" => 3,
        "[S" => 4,
        "[I" => 5,
        "[J" => 6,
        "[F" => 7,
        "[D" => 8,
        _ => 0,
    }
}

fn bake_alloc<'a>(vm: &mut Vm, dex: &DexFile, pre: &'a crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) -> Result<&'a crate::opcode::AllocEntry, VmError> {
    if let Some(entry) = pre.alloc_caches.get(insn_idx).and_then(|cell| cell.get()).filter(|entry| entry.generation == vm.cache_tag) {
        return Ok(entry);
    }
    let type_name = dex.get_type_name(insn.index)
        .ok_or_else(|| format!("Invalid type index {}", insn.index))?;
    let entry = if insn.opcode == Opcode::NewInstance {
        ensure_class_initialized_vm_error(vm, type_name)?;
        let (layout, num_slots) = vm.alloc_layout(type_name);
        let class_id = layout.map(|l| l.class_id).unwrap_or_else(|| crate::vm::intern_class_id(type_name));
        crate::opcode::AllocEntry {
            generation: vm.cache_tag,
            class_id,
            layout,
            num_slots,
            type_name: crate::vm::intern_class_name(type_name),
            array_kind: 0,
        }
    } else {
        crate::opcode::AllocEntry {
            generation: vm.cache_tag,
            class_id: crate::vm::intern_class_id(type_name),
            layout: None,
            num_slots: 0,
            type_name: crate::vm::intern_class_name(type_name.strip_prefix('[').unwrap_or(type_name)),
            array_kind: array_kind(type_name),
        }
    };

    match pre.alloc_caches.get(insn_idx) {
        Some(cell) => Ok(cell.store(entry)),
        None => Err(format!("Invalid type index {}", insn.index).into()),
    }
}

#[inline(always)]
fn alloc_baked_instance(vm: &mut Vm, entry: &crate::opcode::AllocEntry) -> u32 {
    let fields = crate::vm::InstanceFields::with_layout(entry.layout, entry.num_slots);
    vm.heap.alloc_with_class_id(DalvikObject::Instance { class_name: entry.type_name, fields }, entry.class_id)
}

#[cold]
#[inline(never)]
fn type_check_miss_cold(vm: &Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn, obj_id: u32, cid: u32, cast: bool) -> Result<bool, VmError> {
    let target_type = dex.get_type_name(insn.index)
        .ok_or_else(|| format!("Invalid type index {}", insn.index))?;
    let result = if cast { checkcast_ok(vm, obj_id, target_type) } else { is_instance_of(vm, obj_id, target_type) };
    if cid != 0 {
        // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
        unsafe { pre.type_caches.get_unchecked(insn_idx) }.store(cid as u64, vm.cache_tag, result);
    }

    Ok(result)
}

fn alloc_new_array(vm: &mut Vm, entry: &crate::opcode::AllocEntry, len_signed: i32) -> Result<u32, (&'static str, String)> {
    if len_signed < 0 {
        return Err(("Ljava/lang/NegativeArraySizeException;", len_signed.to_string()));
    }

    let len = len_signed as usize;
    let elem_bytes = match entry.array_kind {
        1 | 2 => 1usize,
        3 | 4 => 2,
        6 | 8 => 8,
        _ => 4,
    };
    if len.checked_mul(elem_bytes).map_or(true, |bytes| bytes > vm.effective_max_heap_bytes()) {
        return Err(("Ljava/lang/OutOfMemoryError;", "Java heap space".to_string()));
    }

    let data = match entry.array_kind {
        1 => zeroed_vec(len, 0u8).map(ArrayData::Boolean),
        2 => zeroed_vec(len, 0i8).map(ArrayData::Byte),
        3 => zeroed_vec(len, 0u16).map(ArrayData::Char),
        4 => zeroed_vec(len, 0i16).map(ArrayData::Short),
        5 => zeroed_vec(len, 0i32).map(ArrayData::Int),
        6 => zeroed_vec(len, 0i64).map(ArrayData::Long),
        7 => zeroed_vec(len, 0.0f32).map(ArrayData::Float),
        8 => zeroed_vec(len, 0.0f64).map(ArrayData::Double),
        _ => zeroed_vec(len, 0u32).map(ArrayData::Object),
    };
    let Some(data) = data else {
        return Err(("Ljava/lang/OutOfMemoryError;", "Java heap space".to_string()));
    };

    let id = vm.heap.alloc_with_class_id(DalvikObject::Array {
        element_type: entry.type_name,
        data,
    }, entry.class_id);
    if id == 0 {
        return Err(("Ljava/lang/OutOfMemoryError;", "Java heap space".to_string()));
    }

    Ok(id)
}

fn tiny_opcode_supported(opcode: Opcode) -> bool {
    matches!(opcode,
        Opcode::Nop | Opcode::Move | Opcode::MoveObject | Opcode::MoveFrom16 | Opcode::MoveObjectFrom16
        | Opcode::Move16 | Opcode::MoveObject16 | Opcode::MoveWide | Opcode::MoveWideFrom16 | Opcode::MoveWide16
        | Opcode::Const4 | Opcode::Const16 | Opcode::Const | Opcode::ConstHigh16
        | Opcode::ConstWide16 | Opcode::ConstWide32 | Opcode::ConstWide | Opcode::ConstWideHigh16
        | Opcode::Iget | Opcode::IgetObject | Opcode::IgetBoolean | Opcode::IgetByte | Opcode::IgetChar | Opcode::IgetShort
        | Opcode::IgetIfEqz | Opcode::IgetIfNez | Opcode::IgetReturn
        | Opcode::IgetWide | Opcode::Iput | Opcode::IputObject | Opcode::IputBoolean | Opcode::IputByte
        | Opcode::IputChar | Opcode::IputShort | Opcode::IputWide
        | Opcode::Sget | Opcode::SgetObject | Opcode::SgetBoolean | Opcode::SgetByte | Opcode::SgetChar | Opcode::SgetShort
        | Opcode::SgetIfEqz | Opcode::SgetIfNez | Opcode::SgetReturn | Opcode::ConstReturn
        | Opcode::SgetWide
        | Opcode::Sput | Opcode::SputObject | Opcode::SputBoolean | Opcode::SputByte | Opcode::SputChar | Opcode::SputShort | Opcode::SputWide
        | Opcode::NegInt | Opcode::NotInt | Opcode::IntToByte | Opcode::IntToChar | Opcode::IntToShort | Opcode::IntToLong | Opcode::LongToInt
        | Opcode::AddInt | Opcode::SubInt | Opcode::MulInt | Opcode::DivInt | Opcode::RemInt | Opcode::AndInt | Opcode::OrInt | Opcode::XorInt
        | Opcode::ShlInt | Opcode::ShrInt | Opcode::UshrInt
        | Opcode::AddInt2Addr | Opcode::SubInt2Addr | Opcode::MulInt2Addr | Opcode::DivInt2Addr | Opcode::RemInt2Addr | Opcode::AndInt2Addr | Opcode::OrInt2Addr | Opcode::XorInt2Addr
        | Opcode::ShlInt2Addr | Opcode::ShrInt2Addr | Opcode::UshrInt2Addr
        | Opcode::AddIntLit16 | Opcode::RsubInt | Opcode::MulIntLit16 | Opcode::DivIntLit16 | Opcode::RemIntLit16 | Opcode::AndIntLit16 | Opcode::OrIntLit16 | Opcode::XorIntLit16
        | Opcode::AddIntLit8 | Opcode::RsubIntLit8 | Opcode::MulIntLit8 | Opcode::DivIntLit8 | Opcode::RemIntLit8 | Opcode::AndIntLit8 | Opcode::OrIntLit8 | Opcode::XorIntLit8
        | Opcode::ShlIntLit8 | Opcode::ShrIntLit8 | Opcode::UshrIntLit8
        | Opcode::NegLong | Opcode::NotLong | Opcode::NegFloat | Opcode::NegDouble
        | Opcode::IntToFloat | Opcode::IntToDouble | Opcode::LongToFloat | Opcode::LongToDouble
        | Opcode::FloatToInt | Opcode::FloatToLong | Opcode::FloatToDouble
        | Opcode::DoubleToInt | Opcode::DoubleToLong | Opcode::DoubleToFloat
        | Opcode::AddLong | Opcode::SubLong | Opcode::MulLong | Opcode::DivLong | Opcode::RemLong | Opcode::AndLong | Opcode::OrLong | Opcode::XorLong
        | Opcode::ShlLong | Opcode::ShrLong | Opcode::UshrLong
        | Opcode::AddFloat | Opcode::SubFloat | Opcode::MulFloat | Opcode::DivFloat | Opcode::RemFloat
        | Opcode::AddDouble | Opcode::SubDouble | Opcode::MulDouble | Opcode::DivDouble | Opcode::RemDouble
        | Opcode::AddLong2Addr | Opcode::SubLong2Addr | Opcode::MulLong2Addr | Opcode::DivLong2Addr | Opcode::RemLong2Addr | Opcode::AndLong2Addr | Opcode::OrLong2Addr | Opcode::XorLong2Addr
        | Opcode::ShlLong2Addr | Opcode::ShrLong2Addr | Opcode::UshrLong2Addr
        | Opcode::AddFloat2Addr | Opcode::SubFloat2Addr | Opcode::MulFloat2Addr | Opcode::DivFloat2Addr | Opcode::RemFloat2Addr
        | Opcode::AddDouble2Addr | Opcode::SubDouble2Addr | Opcode::MulDouble2Addr | Opcode::DivDouble2Addr | Opcode::RemDouble2Addr
        | Opcode::CmpLong | Opcode::CmplFloat | Opcode::CmpgFloat | Opcode::CmplDouble | Opcode::CmpgDouble
        | Opcode::ArrayLength | Opcode::ConstString | Opcode::ConstStringJumbo | Opcode::ConstClass | Opcode::CheckCast | Opcode::InstanceOf
        | Opcode::Aget | Opcode::AgetWide | Opcode::AgetObject | Opcode::AgetBoolean | Opcode::AgetByte | Opcode::AgetChar | Opcode::AgetShort
        | Opcode::Aput | Opcode::AputWide | Opcode::AputObject | Opcode::AputBoolean | Opcode::AputByte | Opcode::AputChar | Opcode::AputShort
        | Opcode::Goto | Opcode::Goto16 | Opcode::Goto32
        | Opcode::IfEq | Opcode::IfNe | Opcode::IfLt | Opcode::IfGe | Opcode::IfGt | Opcode::IfLe
        | Opcode::IfEqz | Opcode::IfNez | Opcode::IfLtz | Opcode::IfGez | Opcode::IfGtz | Opcode::IfLez
        | Opcode::AddLitIfEq | Opcode::AddLitIfNe | Opcode::AddLitIfLt | Opcode::AddLitIfGe | Opcode::AddLitIfGt | Opcode::AddLitIfLe
    | Opcode::AddLitIfEqz | Opcode::AddLitIfNez | Opcode::AddLitIfLtz | Opcode::AddLitIfGez | Opcode::AddLitIfGtz | Opcode::AddLitIfLez
    | Opcode::InvokeVirtual | Opcode::InvokeSuper | Opcode::InvokeDirect | Opcode::InvokeStatic | Opcode::InvokeInterface
    | Opcode::InvokeVirtualRange | Opcode::InvokeSuperRange | Opcode::InvokeDirectRange | Opcode::InvokeStaticRange | Opcode::InvokeInterfaceRange
    | Opcode::MoveResult | Opcode::MoveResultWide | Opcode::MoveResultObject
    | Opcode::NewInstance | Opcode::Throw
    | Opcode::ReturnVoid | Opcode::Return | Opcode::ReturnObject | Opcode::ReturnWide)
}

fn tiny_reject_bucket(code: &CodeItem, pre: &crate::opcode::PredecodedCode, needed: usize) -> u8 {
    if !code.tries.is_empty() {
        return 0;
    }
    if code.registers_size > 64 || needed > 64 {
        return 1;
    }

    let len = pre.insns.len();
    if len == 0 {
        return 16;
    }

    let mut groups = 0u32;
    for insn in &pre.insns {
        if tiny_opcode_supported(insn.opcode) {
            continue;
        }

        groups |= match insn.opcode {
            Opcode::DivInt | Opcode::RemInt | Opcode::DivLong | Opcode::RemLong | Opcode::DivInt2Addr | Opcode::RemInt2Addr | Opcode::DivLong2Addr | Opcode::RemLong2Addr | Opcode::DivIntLit16 | Opcode::RemIntLit16 | Opcode::DivIntLit8 | Opcode::RemIntLit8 => 2,
            Opcode::NewInstance | Opcode::NewArray | Opcode::FilledNewArray | Opcode::FilledNewArrayRange => 4,
            Opcode::MonitorEnter | Opcode::MonitorExit | Opcode::Throw | Opcode::MoveException => 16,
            Opcode::PackedSwitch | Opcode::SparseSwitch | Opcode::FillArrayData => 32,
            _ => 64,
        };
    }

    if groups == 0 {
        if len <= 32 {
            return 14;
        }
        return if len <= 48 { 2 } else if len <= 64 { 3 } else { 4 };
    }
    if len > 32 {
        return if len <= 64 { 13 } else { 17 };
    }

    match groups {
        2 => 6,
        4 => 7,
        16 => 9,
        32 => 10,
        64 => 11,
        _ => 12,
    }
}

fn bake_tiny_plan(vm: &mut Vm, dex: &DexFile, code: &CodeItem, pre: &crate::opcode::PredecodedCode) -> Result<crate::opcode::TinyPlan, VmError> {
    if let Some(plan) = pre.tiny_plan.get().filter(|plan| plan.generation == vm.cache_tag) {
        return Ok(*plan);
    }
    let needed = (code.registers_size as usize).max(pre.max_reg as usize + 2);
    let bucket = match needed {
        0..=8 => 8,
        9..=16 => 16,
        17..=32 => 32,
        33..=64 => 64,
        _ => 0,
    };

    let reject = |vm: &Vm| crate::opcode::TinyPlan { generation: vm.cache_tag, supported: false, bucket: tiny_reject_bucket(code, pre, needed), start: 0, shape: 0, slots: [u32::MAX; 32] };
    if !code.tries.is_empty() || code.registers_size > 64 || code.insns.len() > 160 || bucket == 0 || pre.insns.is_empty() || pre.insns.len() > 32 {
        let plan = reject(vm);
        pre.tiny_plan.store(plan);
        return Ok(plan);
    }

    let supported = pre.insns.iter().all(|insn| tiny_opcode_supported(insn.opcode));
    let branches_ok = pre.insns.iter().enumerate().all(|(_i, insn)| {
        if matches!(insn.opcode, Opcode::IgetIfEqz | Opcode::IgetIfNez | Opcode::SgetIfEqz | Opcode::SgetIfNez) {
            return (insn.literal as usize) < pre.insns.len();
        }
        !matches!(insn.opcode, Opcode::Goto | Opcode::Goto16 | Opcode::Goto32 | Opcode::IfEq | Opcode::IfNe | Opcode::IfLt | Opcode::IfGe | Opcode::IfGt | Opcode::IfLe | Opcode::IfEqz | Opcode::IfNez | Opcode::IfLtz | Opcode::IfGez | Opcode::IfGtz | Opcode::IfLez | Opcode::AddLitIfEq | Opcode::AddLitIfNe | Opcode::AddLitIfLt | Opcode::AddLitIfGe | Opcode::AddLitIfGt | Opcode::AddLitIfLe | Opcode::AddLitIfEqz | Opcode::AddLitIfNez | Opcode::AddLitIfLtz | Opcode::AddLitIfGez | Opcode::AddLitIfGtz | Opcode::AddLitIfLez)
            || ((insn.index as usize) < pre.insns.len())
    });

    if !supported || !branches_ok || !matches!(pre.insns.last().map(|i| i.opcode), Some(Opcode::ReturnVoid | Opcode::Return | Opcode::ReturnObject | Opcode::ReturnWide | Opcode::IgetReturn | Opcode::SgetReturn | Opcode::ConstReturn | Opcode::Throw)) {
        let plan = reject(vm);
        pre.tiny_plan.store(plan);
        return Ok(plan);
    }

    let mut slots = [u32::MAX; 32];
    for (i, insn) in pre.insns.iter().enumerate() {
        if matches!(insn.opcode, Opcode::Iget | Opcode::IgetObject | Opcode::IgetBoolean | Opcode::IgetByte | Opcode::IgetChar | Opcode::IgetShort | Opcode::IgetIfEqz | Opcode::IgetIfNez | Opcode::IgetReturn | Opcode::IgetWide | Opcode::Iput | Opcode::IputObject | Opcode::IputBoolean | Opcode::IputByte | Opcode::IputChar | Opcode::IputShort | Opcode::IputWide) {
            slots[i] = field_slot(vm, dex, insn.index)?;
            if verify_field_opcode(vm, dex, insn, slots[i]).is_err() {
                let plan = crate::opcode::TinyPlan { generation: vm.cache_tag, supported: false, bucket: 15, start: 0, shape: 0, slots };
                pre.tiny_plan.store(plan);
                return Ok(plan);
            }
            if slots[i] == u32::MAX && matches!(insn.opcode, Opcode::Iput | Opcode::IputObject | Opcode::IputBoolean | Opcode::IputByte | Opcode::IputChar | Opcode::IputShort | Opcode::IputWide) {
                let plan = crate::opcode::TinyPlan { generation: vm.cache_tag, supported: false, bucket: 15, start: 0, shape: 0, slots };
                pre.tiny_plan.store(plan);
                return Ok(plan);
            }
        }
    }

    let start = code.registers_size.saturating_sub(code.ins_size) as u8;
    let first = pre.insns[0];
    let arg_reg = |reg: u16| reg >= start as u16;
    let shape = match first.opcode {
        Opcode::IgetReturn if arg_reg(first.vb) => 1,

        Opcode::SgetReturn => 2,

        Opcode::ConstReturn => 3,

        Opcode::ReturnVoid if pre.insns.len() == 1 => 4,
        Opcode::Return | Opcode::ReturnObject if pre.insns.len() == 1 && arg_reg(first.va) => 5,

        Opcode::Iget | Opcode::IgetObject | Opcode::IgetBoolean | Opcode::IgetByte | Opcode::IgetChar | Opcode::IgetShort
            if pre.insns.len() == 2 && matches!(pre.insns[1].opcode, Opcode::Return | Opcode::ReturnObject) && arg_reg(first.vb) && (pre.insns[1].va == first.va || arg_reg(pre.insns[1].va)) => 6,

        Opcode::Sget | Opcode::SgetObject | Opcode::SgetBoolean | Opcode::SgetByte | Opcode::SgetChar | Opcode::SgetShort
            if pre.insns.len() == 2 && matches!(pre.insns[1].opcode, Opcode::Return | Opcode::ReturnObject) && (pre.insns[1].va == first.va || arg_reg(pre.insns[1].va)) => 7,

        Opcode::Const4 | Opcode::Const16 | Opcode::Const | Opcode::ConstHigh16
            if pre.insns.len() == 2 && matches!(pre.insns[1].opcode, Opcode::Return | Opcode::ReturnObject) && (pre.insns[1].va == first.va || arg_reg(pre.insns[1].va)) => 8,

        Opcode::Iput | Opcode::IputObject | Opcode::IputBoolean | Opcode::IputByte | Opcode::IputChar | Opcode::IputShort
            if pre.insns.len() == 2 && pre.insns[1].opcode == Opcode::ReturnVoid && arg_reg(first.va) && arg_reg(first.vb) && slots[0] != u32::MAX => 9,

        Opcode::Sput | Opcode::SputObject | Opcode::SputBoolean | Opcode::SputByte | Opcode::SputChar | Opcode::SputShort
            if pre.insns.len() == 2 && pre.insns[1].opcode == Opcode::ReturnVoid && arg_reg(first.va) => 10,

        Opcode::IputWide
            if pre.insns.len() == 2 && pre.insns[1].opcode == Opcode::ReturnVoid && arg_reg(first.va) && arg_reg(first.va + 1) && arg_reg(first.vb) && slots[0] != u32::MAX => 11,

        Opcode::SputWide
            if pre.insns.len() == 2 && pre.insns[1].opcode == Opcode::ReturnVoid && arg_reg(first.va) && arg_reg(first.va + 1) => 12,

        Opcode::Move | Opcode::MoveObject | Opcode::MoveFrom16 | Opcode::MoveObjectFrom16 | Opcode::Move16 | Opcode::MoveObject16
            if pre.insns.len() == 2 && matches!(pre.insns[1].opcode, Opcode::Return | Opcode::ReturnObject) && arg_reg(first.vb) && (pre.insns[1].va == first.va || arg_reg(pre.insns[1].va)) => 13,

        Opcode::ArrayLength
            if pre.insns.len() == 2 && matches!(pre.insns[1].opcode, Opcode::Return | Opcode::ReturnObject) && arg_reg(first.vb) && (pre.insns[1].va == first.va || arg_reg(pre.insns[1].va)) => 14,

        Opcode::ConstString | Opcode::ConstStringJumbo
            if pre.insns.len() == 2 && matches!(pre.insns[1].opcode, Opcode::Return | Opcode::ReturnObject) && (pre.insns[1].va == first.va || arg_reg(pre.insns[1].va)) => 15,

        _ => 0,
    };
    let plan = crate::opcode::TinyPlan { generation: vm.cache_tag, supported: true, bucket: bucket as u8, start, shape, slots };
    pre.tiny_plan.store(plan);
    Ok(plan)
}

fn bake_dex_target(vm: &mut Vm, dex: std::sync::Arc<DexFile>, code: std::sync::Arc<CodeItem>, proto: std::sync::Arc<ProtoId>) -> Result<InlineTarget, VmError> {
    let pre = code.predecoded.get_or_init(|| crate::opcode::predecode_code(&code.insns, code.registers_size));
    let tiny = bake_tiny_plan(vm, &dex, &code, pre)?;
    let pre_ptr = pre as *const crate::opcode::PredecodedCode;
    let layout = CalleeLayout::compute(&code, pre);
    Ok(InlineTarget::Dex(Box::leak(Box::new(crate::vm::DexTarget { dex, code, proto, pre: crate::vm::BakedPre(pre_ptr), tiny, layout }))))
}

#[cold]
#[inline(never)]
fn throw_tiny(vm: &mut Vm, pre: &crate::opcode::PredecodedCode, insn_idx: usize, thrown: u32, class_name: &str, method_name: &str, code: &CodeItem, reg_ptr: usize, reg_len: usize) -> VmError {
    let ex_id = if thrown == 0 || !matches!(vm.heap.get(thrown), Some(DalvikObject::Instance { .. })) { new_exception_id(vm, "Ljava/lang/NullPointerException;", "throw with null exception") } else { thrown };
    let pc_before = pre.insn_pcs[insn_idx] as usize;
    let frame_info = crate::vm::FrameInfo::new(class_name, method_name, code.debug_info_off);
    vm.push_frame_info(&frame_info, reg_ptr, reg_len);
    vm.update_top_pc(pc_before);
    vm.caught_exception = Some(ex_id);
    vm.record_exception_trace(ex_id);

    let (ex_class, msg) = match vm.heap.get(ex_id) {
        Some(DalvikObject::Instance { class_name, fields }) => {
            let m = fields.get(crate::vm::FIELD_DETAIL_MESSAGE)
                .or_else(|| fields.get("message"))
                .and_then(|&mid| vm.heap.get_string(mid))
                .unwrap_or("")
                .to_string();
            (*class_name, m)
        }
        _ => (crate::vm::intern_class_name("Ljava/lang/Throwable;"), String::new()),
    };

    let formatted = vm.format_exception(ex_id);
    let err = if !formatted.is_empty() {
        formatted
    } else {
        format!("{}: {} at {}.{} (pc {})\n{}", clean_class_name(&ex_class).replace('/', "."), msg, class_name, method_name, pc_before, vm.format_stack_trace())
    };

    vm.pop_frame();
    err.into()
}

#[inline(always)]
fn run_tiny_plan(vm: &mut Vm, dex: &DexFile, code: &CodeItem, pre: &crate::opcode::PredecodedCode, plan: &crate::opcode::TinyPlan, class_name: &str, method_name: &str, proto: &ProtoId, call_args: CallArgs) -> Option<Result<u64, VmError>> {
    if plan.shape != 0 {
        // SAFETY: A supported tiny plan is only baked for a method with at least one instruction.
        let first = unsafe { pre.insns.get_unchecked(0) };
        let start = plan.start as usize;
        let arg = |reg: u16| call_args.get(reg as usize - start).unwrap_or(0);
        return Some(match plan.shape {
            1 | 6 => {
                let obj_id = arg(first.vb);
                let slot = plan.slots[0];
                let mut val = if slot != u32::MAX { vm.heap.get_slot(obj_id, slot as usize).unwrap_or(0) } else { 0 };
                if val == 0 && slot == u32::MAX {
                    if let Some((_, _, field_name)) = dex.get_field(first.index) {
                        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(obj_id) {
                            val = fields.get(field_name).copied().unwrap_or(0);
                        }
                    }
                }

                Ok(if plan.shape == 1 || pre.insns[1].va == first.va { val } else { arg(pre.insns[1].va) } as u64)
            }

            2 | 7 => match sget_value(vm, dex, pre, 0, first.index) {
                Ok(v) => Ok(if plan.shape == 2 || pre.insns[1].va == first.va { v as u32 } else { arg(pre.insns[1].va) } as u64),
                Err(e) => Err(e),
            },

            3 | 8 => Ok(if plan.shape == 3 || pre.insns[1].va == first.va { first.literal as u32 } else { arg(pre.insns[1].va) } as u64),
            4 => Ok(0),

            9 => {
                vm.heap.set_slot(arg(first.vb), plan.slots[0] as usize, arg(first.va));
                Ok(0)
            }

            10 => match sput_value(vm, dex, pre, 0, first.index, arg(first.va) as u64) {
                Ok(()) => Ok(0),
                Err(e) => Err(e),
            },

            11 => {
                vm.heap.set_wide_slot(arg(first.vb), plan.slots[0] as usize, arg(first.va) as u64 | ((arg(first.va + 1) as u64) << 32));
                Ok(0)
            }

            12 => match sput_value(vm, dex, pre, 0, first.index, arg(first.va) as u64 | ((arg(first.va + 1) as u64) << 32)) {
                Ok(()) => Ok(0),
                Err(e) => Err(e),
            },

            13 => Ok(if pre.insns[1].va == first.va { arg(first.vb) } else { arg(pre.insns[1].va) } as u64),

            14 => {
                let len = match vm.heap.get(arg(first.vb)) {
                    Some(DalvikObject::Array { data, .. }) => data.len() as u32,
                    _ => 0,
                };
                Ok(if pre.insns[1].va == first.va { len } else { arg(pre.insns[1].va) } as u64)
            }

            15 => {
                let idx = first.index as usize;
                let obj_id = dex.interned_string_ids.get(idx).map(|cell| cell.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(0);
                let id = if obj_id != 0 { obj_id } else { match const_string_cold(vm, dex, idx, first.index) { Ok(id) => id, Err(e) => return Some(Err(e)) } };
                Ok(if pre.insns[1].va == first.va { id } else { arg(pre.insns[1].va) } as u64)
            }
            _ => Ok(arg(first.va) as u64),
        });
    }

    match plan.bucket {
        8 => run_tiny_plan_regs::<8>(vm, dex, code, pre, plan, class_name, method_name, proto, call_args),
        16 => run_tiny_plan_regs::<16>(vm, dex, code, pre, plan, class_name, method_name, proto, call_args),
        32 => run_tiny_plan_regs::<32>(vm, dex, code, pre, plan, class_name, method_name, proto, call_args),
        _ => run_tiny_plan_regs::<64>(vm, dex, code, pre, plan, class_name, method_name, proto, call_args),
    }
}

#[inline(never)]
fn run_tiny_plan_regs<const N: usize>(vm: &mut Vm, dex: &DexFile, code: &CodeItem, pre: &crate::opcode::PredecodedCode, plan: &crate::opcode::TinyPlan, class_name: &str, method_name: &str, proto: &ProtoId, call_args: CallArgs) -> Option<Result<u64, VmError>> {
    let mut regs = [0u32; N];
    let frame_info = crate::vm::FrameInfo::new(class_name, method_name, code.debug_info_off);
    let start = plan.start as usize;
    let copy = call_args.len().min(N.saturating_sub(start));
    for i in 0..copy {
        // SAFETY: copy is clamped to both the argument count and the register window past start, so i is a valid argument index and start + i is inside regs.
        regs[start + i] = unsafe { call_args.get_unchecked(i) };
    }

    let mut insn_idx = 0usize;
    let mut invoked = false;
    while insn_idx < pre.insns.len() {
        // SAFETY: insn_idx is checked against insns.len() by the loop condition.
        let insn = unsafe { pre.insns.get_unchecked(insn_idx) };
        let cur_idx = insn_idx;
        insn_idx += 1;

        match insn.opcode {
            Opcode::Nop => {}

            Opcode::Move | Opcode::MoveObject | Opcode::MoveFrom16 | Opcode::MoveObjectFrom16 | Opcode::Move16 | Opcode::MoveObject16 => {
                regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)];
            }
            Opcode::MoveWide | Opcode::MoveWideFrom16 | Opcode::MoveWide16 => {
                regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)];
                regs[(insn.va as usize + 1) & (N - 1)] = regs[(insn.vb as usize + 1) & (N - 1)];
            }

            Opcode::Const4 | Opcode::Const16 | Opcode::Const | Opcode::ConstHigh16 => {
                regs[(insn.va as usize) & (N - 1)] = insn.literal as u32;
            }
            Opcode::ConstReturn => {
                return Some(Ok(insn.literal as u32 as u64));
            }
            Opcode::ConstWide16 | Opcode::ConstWide32 | Opcode::ConstWide | Opcode::ConstWideHigh16 => {
                regs[(insn.va as usize) & (N - 1)] = insn.literal as u32;
                regs[(insn.va as usize + 1) & (N - 1)] = (insn.literal >> 32) as u32;
            }

            Opcode::Iget | Opcode::IgetObject | Opcode::IgetBoolean | Opcode::IgetByte | Opcode::IgetChar | Opcode::IgetShort | Opcode::IgetIfEqz | Opcode::IgetIfNez | Opcode::IgetReturn => {
                let obj_id = regs[(insn.vb as usize) & (N - 1)];
                // SAFETY: A supported tiny plan has at most 32 instructions and slots is a fixed [u32; 32] baked per instruction index.
                let slot = unsafe { *plan.slots.get_unchecked(cur_idx) };
                let mut val = if slot != u32::MAX { vm.heap.get_slot(obj_id, slot as usize).unwrap_or(0) } else { 0 };
                if val == 0 && slot == u32::MAX {
                    if let Some((_, _, field_name)) = dex.get_field(insn.index) {
                        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(obj_id) {
                            val = fields.get(field_name).copied().unwrap_or(0);
                        }
                    }
                }

                regs[(insn.va as usize) & (N - 1)] = val;
                match insn.opcode {
                    Opcode::IgetReturn => return Some(Ok(val as u64)),
                    Opcode::IgetIfEqz => insn_idx = if val == 0 { insn.literal as usize } else { cur_idx + 2 },
                    Opcode::IgetIfNez => insn_idx = if val != 0 { insn.literal as usize } else { cur_idx + 2 },
                    _ => {}
                }
            }

            Opcode::IgetWide => {
                let obj_id = regs[(insn.vb as usize) & (N - 1)];
                // SAFETY: A supported tiny plan has at most 32 instructions and slots is a fixed [u32; 32] baked per instruction index.
                let slot = unsafe { *plan.slots.get_unchecked(cur_idx) };
                let slot_val = if slot != u32::MAX { vm.heap.get_wide_slot(obj_id, slot as usize) } else { None };
                let (mut low, mut high) = match slot_val {
                    Some(v) => (v as u32, (v >> 32) as u32),
                    None => (0, 0),
                };

                if slot_val.is_none() {
                    if let Some((_, _, field_name)) = dex.get_field(insn.index) {
                        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(obj_id) {
                            low = fields.get(field_name).copied().unwrap_or(0);
                            high = with_high_key(field_name, |k| fields.get(k).copied().unwrap_or(0));
                        }
                    }
                }

                regs[(insn.va as usize) & (N - 1)] = low;
                regs[(insn.va as usize + 1) & (N - 1)] = high;
            }

            Opcode::Iput | Opcode::IputObject | Opcode::IputBoolean | Opcode::IputByte | Opcode::IputChar | Opcode::IputShort => {
                let obj_id = regs[(insn.vb as usize) & (N - 1)];
                // SAFETY: A supported tiny plan has at most 32 instructions and slots is a fixed [u32; 32] baked per instruction index.
                let slot = unsafe { *plan.slots.get_unchecked(cur_idx) };
                if slot == u32::MAX {
                    return None;
                }
                vm.heap.set_slot(obj_id, slot as usize, regs[(insn.va as usize) & (N - 1)]);
            }

            Opcode::IputWide => {
                let obj_id = regs[(insn.vb as usize) & (N - 1)];
                // SAFETY: A supported tiny plan has at most 32 instructions and slots is a fixed [u32; 32] baked per instruction index.
                let slot = unsafe { *plan.slots.get_unchecked(cur_idx) };
                if slot == u32::MAX {
                    return None;
                }
                vm.heap.set_wide_slot(obj_id, slot as usize, regs[(insn.va as usize) & (N - 1)] as u64 | ((regs[(insn.va as usize + 1) & (N - 1)] as u64) << 32));
            }

            Opcode::Sget | Opcode::SgetObject | Opcode::SgetBoolean | Opcode::SgetByte | Opcode::SgetChar | Opcode::SgetShort | Opcode::SgetIfEqz | Opcode::SgetIfNez | Opcode::SgetReturn => {
                match sget_value(vm, dex, pre, cur_idx, insn.index) {
                    Ok(v) => {
                        regs[(insn.va as usize) & (N - 1)] = v as u32;
                        match insn.opcode {
                            Opcode::SgetReturn => return Some(Ok(v as u32 as u64)),
                            Opcode::SgetIfEqz => insn_idx = if v as u32 == 0 { insn.literal as usize } else { cur_idx + 2 },
                            Opcode::SgetIfNez => insn_idx = if v as u32 != 0 { insn.literal as usize } else { cur_idx + 2 },
                            _ => {}
                        }
                    }

                    Err(e) => return Some(Err(e)),
                }
            }

            Opcode::SgetWide => {
                match sget_value(vm, dex, pre, cur_idx, insn.index) {
                    Ok(v) => {
                        regs[(insn.va as usize) & (N - 1)] = v as u32;
                        regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32;
                    }
                    Err(e) => return Some(Err(e)),
                }
            }

            Opcode::Sput | Opcode::SputObject | Opcode::SputBoolean | Opcode::SputByte | Opcode::SputChar | Opcode::SputShort => {
                match sput_value(vm, dex, pre, cur_idx, insn.index, regs[(insn.va as usize) & (N - 1)] as u64) {
                    Ok(()) => {}
                    Err(e) => return Some(Err(e)),
                }
            }
            Opcode::SputWide => {
                let val = regs[(insn.va as usize) & (N - 1)] as u64 | ((regs[(insn.va as usize + 1) & (N - 1)] as u64) << 32);
                match sput_value(vm, dex, pre, cur_idx, insn.index, val) {
                    Ok(()) => {}
                    Err(e) => return Some(Err(e)),
                }
            }

            Opcode::NegInt => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.vb as usize) & (N - 1)] as i32).wrapping_neg() as u32,
            Opcode::NotInt => regs[(insn.va as usize) & (N - 1)] = !regs[(insn.vb as usize) & (N - 1)],

            Opcode::IntToByte => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.vb as usize) & (N - 1)] as i32) as i8 as i32 as u32,
            Opcode::IntToChar => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.vb as usize) & (N - 1)] as i32) as u16 as u32,
            Opcode::IntToShort => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.vb as usize) & (N - 1)] as i32) as i16 as i32 as u32,

            Opcode::IntToLong => {
                let val = regs[(insn.vb as usize) & (N - 1)] as i32 as i64 as u64;
                regs[(insn.va as usize) & (N - 1)] = val as u32;
                regs[(insn.va as usize + 1) & (N - 1)] = (val >> 32) as u32;
            }

            Opcode::LongToInt => regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)],

            Opcode::AddInt => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.vb as usize) & (N - 1)] as i32).wrapping_add(regs[(insn.vc as usize) & (N - 1)] as i32) as u32,
            Opcode::SubInt => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.vb as usize) & (N - 1)] as i32).wrapping_sub(regs[(insn.vc as usize) & (N - 1)] as i32) as u32,
            Opcode::MulInt => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.vb as usize) & (N - 1)] as i32).wrapping_mul(regs[(insn.vc as usize) & (N - 1)] as i32) as u32,
            Opcode::DivInt | Opcode::RemInt => {
                let b = regs[(insn.vc as usize) & (N - 1)] as i32;
                if b == 0 {
                    let ex_id = new_exception_id(vm, "Ljava/lang/ArithmeticException;", "/ by zero");
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }
                let a = regs[(insn.vb as usize) & (N - 1)] as i32;
                regs[(insn.va as usize) & (N - 1)] = (if insn.opcode == Opcode::DivInt { a.wrapping_div(b) } else { a.wrapping_rem(b) }) as u32;
            }
            Opcode::AndInt => regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)] & regs[(insn.vc as usize) & (N - 1)],
            Opcode::OrInt => regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)] | regs[(insn.vc as usize) & (N - 1)],
            Opcode::XorInt => regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)] ^ regs[(insn.vc as usize) & (N - 1)],
            Opcode::ShlInt => regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)] << (regs[(insn.vc as usize) & (N - 1)] & 0x1f),
            Opcode::ShrInt => regs[(insn.va as usize) & (N - 1)] = ((regs[(insn.vb as usize) & (N - 1)] as i32) >> (regs[(insn.vc as usize) & (N - 1)] & 0x1f)) as u32,
            Opcode::UshrInt => regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)] >> (regs[(insn.vc as usize) & (N - 1)] & 0x1f),

            Opcode::AddInt2Addr => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.va as usize) & (N - 1)] as i32).wrapping_add(regs[(insn.vb as usize) & (N - 1)] as i32) as u32,
            Opcode::SubInt2Addr => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.va as usize) & (N - 1)] as i32).wrapping_sub(regs[(insn.vb as usize) & (N - 1)] as i32) as u32,
            Opcode::MulInt2Addr => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.va as usize) & (N - 1)] as i32).wrapping_mul(regs[(insn.vb as usize) & (N - 1)] as i32) as u32,
            Opcode::DivInt2Addr | Opcode::RemInt2Addr => {
                let b = regs[(insn.vb as usize) & (N - 1)] as i32;
                if b == 0 {
                    let ex_id = new_exception_id(vm, "Ljava/lang/ArithmeticException;", "/ by zero");
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }
                let a = regs[(insn.va as usize) & (N - 1)] as i32;
                regs[(insn.va as usize) & (N - 1)] = (if insn.opcode == Opcode::DivInt2Addr { a.wrapping_div(b) } else { a.wrapping_rem(b) }) as u32;
            }
            Opcode::AndInt2Addr => regs[(insn.va as usize) & (N - 1)] &= regs[(insn.vb as usize) & (N - 1)],
            Opcode::OrInt2Addr => regs[(insn.va as usize) & (N - 1)] |= regs[(insn.vb as usize) & (N - 1)],
            Opcode::XorInt2Addr => regs[(insn.va as usize) & (N - 1)] ^= regs[(insn.vb as usize) & (N - 1)],
            Opcode::ShlInt2Addr => regs[(insn.va as usize) & (N - 1)] <<= regs[(insn.vb as usize) & (N - 1)] & 0x1f,
            Opcode::ShrInt2Addr => regs[(insn.va as usize) & (N - 1)] = ((regs[(insn.va as usize) & (N - 1)] as i32) >> (regs[(insn.vb as usize) & (N - 1)] & 0x1f)) as u32,
            Opcode::UshrInt2Addr => regs[(insn.va as usize) & (N - 1)] >>= regs[(insn.vb as usize) & (N - 1)] & 0x1f,

            Opcode::AddIntLit16 | Opcode::AddIntLit8 => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.vb as usize) & (N - 1)] as i32).wrapping_add(insn.literal as i32) as u32,
            Opcode::RsubInt | Opcode::RsubIntLit8 => regs[(insn.va as usize) & (N - 1)] = (insn.literal as i32).wrapping_sub(regs[(insn.vb as usize) & (N - 1)] as i32) as u32,
            Opcode::MulIntLit16 | Opcode::MulIntLit8 => regs[(insn.va as usize) & (N - 1)] = (regs[(insn.vb as usize) & (N - 1)] as i32).wrapping_mul(insn.literal as i32) as u32,
            Opcode::DivIntLit16 | Opcode::RemIntLit16 | Opcode::DivIntLit8 | Opcode::RemIntLit8 => {
                let b = insn.literal as i32;
                if b == 0 {
                    let ex_id = new_exception_id(vm, "Ljava/lang/ArithmeticException;", "/ by zero");
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }
                let a = regs[(insn.vb as usize) & (N - 1)] as i32;
                regs[(insn.va as usize) & (N - 1)] = (if matches!(insn.opcode, Opcode::DivIntLit16 | Opcode::DivIntLit8) { a.wrapping_div(b) } else { a.wrapping_rem(b) }) as u32;
            }
            Opcode::AndIntLit16 | Opcode::AndIntLit8 => regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)] & insn.literal as u32,
            Opcode::OrIntLit16 | Opcode::OrIntLit8 => regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)] | insn.literal as u32,
            Opcode::XorIntLit16 | Opcode::XorIntLit8 => regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)] ^ insn.literal as u32,

            Opcode::ShlIntLit8 => regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)] << ((insn.literal as u32) & 0x1f),
            Opcode::ShrIntLit8 => regs[(insn.va as usize) & (N - 1)] = ((regs[(insn.vb as usize) & (N - 1)] as i32) >> ((insn.literal as u32) & 0x1f)) as u32,
            Opcode::UshrIntLit8 => regs[(insn.va as usize) & (N - 1)] = regs[(insn.vb as usize) & (N - 1)] >> ((insn.literal as u32) & 0x1f),

            Opcode::NegLong => { let v = ((regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32)) as i64).wrapping_neg() as u64; regs[(insn.va as usize) & (N - 1)] = v as u32; regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32; }
            Opcode::NotLong => { regs[(insn.va as usize) & (N - 1)] = !regs[(insn.vb as usize) & (N - 1)]; regs[(insn.va as usize + 1) & (N - 1)] = !regs[(insn.vb as usize + 1) & (N - 1)]; }
            Opcode::NegFloat => regs[(insn.va as usize) & (N - 1)] = (-f32::from_bits(regs[(insn.vb as usize) & (N - 1)])).to_bits(),
            Opcode::NegDouble => { let v = (-f64::from_bits(regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32))).to_bits(); regs[(insn.va as usize) & (N - 1)] = v as u32; regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32; }

            Opcode::IntToFloat => regs[(insn.va as usize) & (N - 1)] = ((regs[(insn.vb as usize) & (N - 1)] as i32) as f32).to_bits(),
            Opcode::IntToDouble => { let v = ((regs[(insn.vb as usize) & (N - 1)] as i32) as f64).to_bits(); regs[(insn.va as usize) & (N - 1)] = v as u32; regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32; }
            Opcode::LongToFloat => regs[(insn.va as usize) & (N - 1)] = (((regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32)) as i64) as f32).to_bits(),
            Opcode::LongToDouble => { let v = (((regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32)) as i64) as f64).to_bits(); regs[(insn.va as usize) & (N - 1)] = v as u32; regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32; }
            Opcode::FloatToInt => regs[(insn.va as usize) & (N - 1)] = (f32::from_bits(regs[(insn.vb as usize) & (N - 1)]) as i32) as u32,
            Opcode::FloatToLong => { let v = (f32::from_bits(regs[(insn.vb as usize) & (N - 1)]) as i64) as u64; regs[(insn.va as usize) & (N - 1)] = v as u32; regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32; }
            Opcode::FloatToDouble => { let v = (f32::from_bits(regs[(insn.vb as usize) & (N - 1)]) as f64).to_bits(); regs[(insn.va as usize) & (N - 1)] = v as u32; regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32; }
            Opcode::DoubleToInt => regs[(insn.va as usize) & (N - 1)] = (f64::from_bits(regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32)) as i32) as u32,
            Opcode::DoubleToLong => { let v = (f64::from_bits(regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32)) as i64) as u64; regs[(insn.va as usize) & (N - 1)] = v as u32; regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32; }
            Opcode::DoubleToFloat => regs[(insn.va as usize) & (N - 1)] = (f64::from_bits(regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32)) as f32).to_bits(),

            Opcode::AddLong | Opcode::SubLong | Opcode::MulLong | Opcode::DivLong | Opcode::RemLong | Opcode::AndLong | Opcode::OrLong | Opcode::XorLong | Opcode::ShlLong | Opcode::ShrLong | Opcode::UshrLong => {
                let a = regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32);
                let b = regs[(insn.vc as usize) & (N - 1)] as u64 | ((regs[(insn.vc as usize + 1) & (N - 1)] as u64) << 32);
                if matches!(insn.opcode, Opcode::DivLong | Opcode::RemLong) && b == 0 {
                    let ex_id = new_exception_id(vm, "Ljava/lang/ArithmeticException;", "/ by zero");
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }
                let v = match insn.opcode { Opcode::AddLong => (a as i64).wrapping_add(b as i64) as u64, Opcode::SubLong => (a as i64).wrapping_sub(b as i64) as u64, Opcode::MulLong => (a as i64).wrapping_mul(b as i64) as u64, Opcode::DivLong => (a as i64).wrapping_div(b as i64) as u64, Opcode::RemLong => (a as i64).wrapping_rem(b as i64) as u64, Opcode::AndLong => a & b, Opcode::OrLong => a | b, Opcode::XorLong => a ^ b, Opcode::ShlLong => a << (regs[(insn.vc as usize) & (N - 1)] & 0x3f), Opcode::ShrLong => ((a as i64) >> (regs[(insn.vc as usize) & (N - 1)] & 0x3f)) as u64, _ => a >> (regs[(insn.vc as usize) & (N - 1)] & 0x3f) };
                regs[(insn.va as usize) & (N - 1)] = v as u32; regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32;
            }

            Opcode::AddLong2Addr | Opcode::SubLong2Addr | Opcode::MulLong2Addr | Opcode::DivLong2Addr | Opcode::RemLong2Addr | Opcode::AndLong2Addr | Opcode::OrLong2Addr | Opcode::XorLong2Addr | Opcode::ShlLong2Addr | Opcode::ShrLong2Addr | Opcode::UshrLong2Addr => {
                let a = regs[(insn.va as usize) & (N - 1)] as u64 | ((regs[(insn.va as usize + 1) & (N - 1)] as u64) << 32);
                let b = regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32);
                if matches!(insn.opcode, Opcode::DivLong2Addr | Opcode::RemLong2Addr) && b == 0 {
                    let ex_id = new_exception_id(vm, "Ljava/lang/ArithmeticException;", "/ by zero");
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }
                let v = match insn.opcode { Opcode::AddLong2Addr => (a as i64).wrapping_add(b as i64) as u64, Opcode::SubLong2Addr => (a as i64).wrapping_sub(b as i64) as u64, Opcode::MulLong2Addr => (a as i64).wrapping_mul(b as i64) as u64, Opcode::DivLong2Addr => (a as i64).wrapping_div(b as i64) as u64, Opcode::RemLong2Addr => (a as i64).wrapping_rem(b as i64) as u64, Opcode::AndLong2Addr => a & b, Opcode::OrLong2Addr => a | b, Opcode::XorLong2Addr => a ^ b, Opcode::ShlLong2Addr => a << (regs[(insn.vb as usize) & (N - 1)] & 0x3f), Opcode::ShrLong2Addr => ((a as i64) >> (regs[(insn.vb as usize) & (N - 1)] & 0x3f)) as u64, _ => a >> (regs[(insn.vb as usize) & (N - 1)] & 0x3f) };
                regs[(insn.va as usize) & (N - 1)] = v as u32; regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32;
            }

            Opcode::AddFloat | Opcode::SubFloat | Opcode::MulFloat | Opcode::DivFloat | Opcode::RemFloat => {
                let a = f32::from_bits(regs[(insn.vb as usize) & (N - 1)]); let b = f32::from_bits(regs[(insn.vc as usize) & (N - 1)]);
                regs[(insn.va as usize) & (N - 1)] = (match insn.opcode { Opcode::AddFloat => a + b, Opcode::SubFloat => a - b, Opcode::MulFloat => a * b, Opcode::DivFloat => a / b, _ => a % b }).to_bits();
            }

            Opcode::AddFloat2Addr | Opcode::SubFloat2Addr | Opcode::MulFloat2Addr | Opcode::DivFloat2Addr | Opcode::RemFloat2Addr => {
                let a = f32::from_bits(regs[(insn.va as usize) & (N - 1)]); let b = f32::from_bits(regs[(insn.vb as usize) & (N - 1)]);
                regs[(insn.va as usize) & (N - 1)] = (match insn.opcode { Opcode::AddFloat2Addr => a + b, Opcode::SubFloat2Addr => a - b, Opcode::MulFloat2Addr => a * b, Opcode::DivFloat2Addr => a / b, _ => a % b }).to_bits();
            }

            Opcode::AddDouble | Opcode::SubDouble | Opcode::MulDouble | Opcode::DivDouble | Opcode::RemDouble => {
                let a = f64::from_bits(regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32));
                let b = f64::from_bits(regs[(insn.vc as usize) & (N - 1)] as u64 | ((regs[(insn.vc as usize + 1) & (N - 1)] as u64) << 32));
                let v = (match insn.opcode { Opcode::AddDouble => a + b, Opcode::SubDouble => a - b, Opcode::MulDouble => a * b, Opcode::DivDouble => a / b, _ => a % b }).to_bits();
                regs[(insn.va as usize) & (N - 1)] = v as u32; regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32;
            }

            Opcode::AddDouble2Addr | Opcode::SubDouble2Addr | Opcode::MulDouble2Addr | Opcode::DivDouble2Addr | Opcode::RemDouble2Addr => {
                let a = f64::from_bits(regs[(insn.va as usize) & (N - 1)] as u64 | ((regs[(insn.va as usize + 1) & (N - 1)] as u64) << 32));
                let b = f64::from_bits(regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32));
                let v = (match insn.opcode { Opcode::AddDouble2Addr => a + b, Opcode::SubDouble2Addr => a - b, Opcode::MulDouble2Addr => a * b, Opcode::DivDouble2Addr => a / b, _ => a % b }).to_bits();
                regs[(insn.va as usize) & (N - 1)] = v as u32; regs[(insn.va as usize + 1) & (N - 1)] = (v >> 32) as u32;
            }

            Opcode::CmpLong => {
                let a = (regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32)) as i64;
                let b = (regs[(insn.vc as usize) & (N - 1)] as u64 | ((regs[(insn.vc as usize + 1) & (N - 1)] as u64) << 32)) as i64;
                regs[(insn.va as usize) & (N - 1)] = (match a.cmp(&b) { std::cmp::Ordering::Greater => 1i32, std::cmp::Ordering::Less => -1, std::cmp::Ordering::Equal => 0 }) as u32;
            }

            Opcode::CmplFloat | Opcode::CmpgFloat => {
                let a = f32::from_bits(regs[(insn.vb as usize) & (N - 1)]); let b = f32::from_bits(regs[(insn.vc as usize) & (N - 1)]);
                regs[(insn.va as usize) & (N - 1)] = (if a.is_nan() || b.is_nan() { if insn.opcode == Opcode::CmplFloat { -1i32 } else { 1 } } else if a > b { 1 } else if a < b { -1 } else { 0 }) as u32;
            }

            Opcode::CmplDouble | Opcode::CmpgDouble => {
                let a = f64::from_bits(regs[(insn.vb as usize) & (N - 1)] as u64 | ((regs[(insn.vb as usize + 1) & (N - 1)] as u64) << 32));
                let b = f64::from_bits(regs[(insn.vc as usize) & (N - 1)] as u64 | ((regs[(insn.vc as usize + 1) & (N - 1)] as u64) << 32));
                regs[(insn.va as usize) & (N - 1)] = (if a.is_nan() || b.is_nan() { if insn.opcode == Opcode::CmplDouble { -1i32 } else { 1 } } else if a > b { 1 } else if a < b { -1 } else { 0 }) as u32;
            }

            Opcode::ArrayLength => {
                let arr_id = regs[(insn.vb as usize) & (N - 1)];
                regs[(insn.va as usize) & (N - 1)] = match vm.heap.get(arr_id) {
                    Some(DalvikObject::Array { data, .. }) => data.len() as u32,
                    _ => {
                        let (desc, message) = if arr_id == 0 {
                            ("Ljava/lang/NullPointerException;", "array length on null array")
                        } else {
                            ("Ljava/lang/ClassCastException;", "array length on non-array")
                        };
                        let ex_id = new_exception_id(vm, desc, message);
                        return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                    }
                };
            }

            Opcode::Aget | Opcode::AgetObject | Opcode::AgetBoolean | Opcode::AgetByte | Opcode::AgetChar | Opcode::AgetShort => {
                let arr_id = regs[(insn.vb as usize) & (N - 1)];
                let idx_signed = regs[(insn.vc as usize) & (N - 1)] as i32;
                if arr_id == 0 {
                    let ex_id = new_exception_id(vm, "Ljava/lang/NullPointerException;", "array access on null array");
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }

                let fetched: Result<u32, (&'static str, String)> = match vm.heap.get_array_data(arr_id) {
                    Some(data) => {
                        if idx_signed < 0 || idx_signed as usize >= data.len() {
                            Err(("Ljava/lang/ArrayIndexOutOfBoundsException;", format!("Index {} out of bounds for length {}", idx_signed, data.len())))
                        } else {
                            let idx = idx_signed as usize;
                            let typed = match (insn.opcode, data) {
                                (Opcode::Aget, ArrayData::Int(v)) => v.get(idx).map(|&x| x as u32),
                                (Opcode::Aget, ArrayData::Float(v)) => v.get(idx).map(|&x| x.to_bits()),
                                (Opcode::AgetObject, ArrayData::Object(v)) => v.get(idx).copied(),
                                (Opcode::AgetBoolean, ArrayData::Boolean(v)) => v.get(idx).map(|&x| x as u32),
                                (Opcode::AgetByte, ArrayData::Byte(v)) => v.get(idx).map(|&x| x as i32 as u32),
                                (Opcode::AgetChar, ArrayData::Char(v)) => v.get(idx).map(|&x| x as u32),
                                (Opcode::AgetShort, ArrayData::Short(v)) => v.get(idx).map(|&x| x as i32 as u32),
                                _ => None,
                            };
                            typed.ok_or_else(|| ("Ljava/lang/ClassCastException;", "array element type mismatch".to_string()))
                        }
                    }

                    None => Err(("Ljava/lang/ClassCastException;", "array access on non-array".to_string())),
                };
                match fetched {
                    Ok(val) => regs[(insn.va as usize) & (N - 1)] = val,
                    Err((desc, message)) => {
                        let ex_id = new_exception_id(vm, desc, &message);
                        return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                    }
                }
            }

            Opcode::AgetWide => {
                let arr_id = regs[(insn.vb as usize) & (N - 1)];
                let idx_signed = regs[(insn.vc as usize) & (N - 1)] as i32;
                if arr_id == 0 {
                    let ex_id = new_exception_id(vm, "Ljava/lang/NullPointerException;", "array access on null array");
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }

                let fetched: Result<u64, (&'static str, String)> = match vm.heap.get_array_data(arr_id) {
                    Some(data) => {
                        if idx_signed < 0 || idx_signed as usize >= data.len() {
                            Err(("Ljava/lang/ArrayIndexOutOfBoundsException;", format!("Index {} out of bounds for length {}", idx_signed, data.len())))
                        } else {
                            let idx = idx_signed as usize;
                            let typed = match data {
                                ArrayData::Long(v) => v.get(idx).map(|&x| x as u64),
                                ArrayData::Double(v) => v.get(idx).map(|&x| x.to_bits()),
                                _ => None,
                            };
                            typed.ok_or_else(|| ("Ljava/lang/ClassCastException;", "array element type mismatch".to_string()))
                        }
                    }

                    None => Err(("Ljava/lang/ClassCastException;", "array access on non-array".to_string())),
                };
                match fetched {
                    Ok(val) => {
                        regs[(insn.va as usize) & (N - 1)] = val as u32;
                        regs[(insn.va as usize + 1) & (N - 1)] = (val >> 32) as u32;
                    }
                    Err((desc, message)) => {
                        let ex_id = new_exception_id(vm, desc, &message);
                        return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                    }
                }
            }

            Opcode::Aput | Opcode::AputObject | Opcode::AputBoolean | Opcode::AputByte | Opcode::AputChar | Opcode::AputShort => {
                let val = regs[(insn.va as usize) & (N - 1)];
                let arr_id = regs[(insn.vb as usize) & (N - 1)];
                let idx_signed = regs[(insn.vc as usize) & (N - 1)] as i32;
                if arr_id == 0 {
                    let ex_id = new_exception_id(vm, "Ljava/lang/NullPointerException;", "array access on null array");
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }

                if let Some(DalvikObject::Array { data, .. }) = vm.heap.get(arr_id) {
                    if idx_signed < 0 || idx_signed as usize >= data.len() {
                        let ex_id = new_exception_id(vm, "Ljava/lang/ArrayIndexOutOfBoundsException;", &format!("Index {} out of bounds for length {}", idx_signed, data.len()));
                        return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                    }
                }

                if insn.opcode == Opcode::AputObject && val != 0 {
                    let element_type = match vm.heap.get(arr_id) {
                        Some(DalvikObject::Array { element_type, data: ArrayData::Object(_) }) => *element_type,
                        Some(DalvikObject::Array { .. }) => {
                            let ex_id = new_exception_id(vm, "Ljava/lang/ArrayStoreException;", "array element type mismatch");
                            return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                        }
                        _ => {
                            let ex_id = new_exception_id(vm, "Ljava/lang/ClassCastException;", "array access on non-array");
                            return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                        }
                    };
                    if !checkcast_ok(vm, val, element_type) {
                        let ex_id = new_exception_id(vm, "Ljava/lang/ArrayStoreException;", &format!("cannot store into array of {}", clean_class_name(element_type).replace('/', ".")));
                        return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                    }
                }

                let outcome: Result<(), (&'static str, String)> = match vm.heap.get_array_data_mut(arr_id) {
                    Some(data) => {
                        if idx_signed < 0 || idx_signed as usize >= data.len() {
                            Err(("Ljava/lang/ArrayIndexOutOfBoundsException;", format!("Index {} out of bounds for length {}", idx_signed, data.len())))
                        } else {
                            let idx = idx_signed as usize;
                            let stored = match (insn.opcode, data) {
                                (Opcode::Aput, ArrayData::Int(v)) => v.get_mut(idx).map(|slot| *slot = val as i32),
                                (Opcode::Aput, ArrayData::Float(v)) => v.get_mut(idx).map(|slot| *slot = f32::from_bits(val)),
                                (Opcode::AputObject, ArrayData::Object(v)) => v.get_mut(idx).map(|slot| *slot = val),
                                (Opcode::AputBoolean, ArrayData::Boolean(v)) => v.get_mut(idx).map(|slot| *slot = val as u8),
                                (Opcode::AputByte, ArrayData::Byte(v)) => v.get_mut(idx).map(|slot| *slot = val as i8),
                                (Opcode::AputChar, ArrayData::Char(v)) => v.get_mut(idx).map(|slot| *slot = val as u16),
                                (Opcode::AputShort, ArrayData::Short(v)) => v.get_mut(idx).map(|slot| *slot = val as i16),
                                _ => None,
                            };
                            stored.ok_or_else(|| ("Ljava/lang/ArrayStoreException;", "array element type mismatch".to_string()))
                        }
                    }

                    None => Err(("Ljava/lang/ClassCastException;", "array access on non-array".to_string())),
                };
                if let Err((desc, message)) = outcome {
                    let ex_id = new_exception_id(vm, desc, &message);
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }
            }

            Opcode::AputWide => {
                let val = regs[(insn.va as usize) & (N - 1)] as u64 | ((regs[(insn.va as usize + 1) & (N - 1)] as u64) << 32);
                let arr_id = regs[(insn.vb as usize) & (N - 1)];
                let idx_signed = regs[(insn.vc as usize) & (N - 1)] as i32;
                if arr_id == 0 {
                    let ex_id = new_exception_id(vm, "Ljava/lang/NullPointerException;", "array access on null array");
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }

                let outcome: Result<(), (&'static str, String)> = match vm.heap.get_array_data_mut(arr_id) {
                    Some(data) => {
                        if idx_signed < 0 || idx_signed as usize >= data.len() {
                            Err(("Ljava/lang/ArrayIndexOutOfBoundsException;", format!("Index {} out of bounds for length {}", idx_signed, data.len())))
                        } else {
                            let idx = idx_signed as usize;
                            let stored = match data {
                                ArrayData::Long(v) => v.get_mut(idx).map(|slot| *slot = val as i64),
                                ArrayData::Double(v) => v.get_mut(idx).map(|slot| *slot = f64::from_bits(val)),
                                _ => None,
                            };
                            stored.ok_or_else(|| ("Ljava/lang/ArrayStoreException;", "array element type mismatch".to_string()))
                        }
                    }

                    None => Err(("Ljava/lang/ClassCastException;", "array access on non-array".to_string())),
                };
                if let Err((desc, message)) = outcome {
                    let ex_id = new_exception_id(vm, desc, &message);
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }
            }

            Opcode::ConstString | Opcode::ConstStringJumbo => {
                let idx = insn.index as usize;
                let obj_id = dex.interned_string_ids.get(idx).map(|cell| cell.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(0);
                regs[(insn.va as usize) & (N - 1)] = if obj_id != 0 { obj_id } else { match const_string_cold(vm, dex, idx, insn.index) { Ok(id) => id, Err(e) => return Some(Err(e)) } };
            }
            Opcode::ConstClass => {
                let idx = insn.index as usize;
                let obj_id = dex.class_object_ids.get(idx).map(|cell| cell.load(std::sync::atomic::Ordering::Relaxed)).unwrap_or(0);
                regs[(insn.va as usize) & (N - 1)] = if obj_id != 0 { obj_id } else { match const_class_cold(vm, dex, idx, insn.index) { Ok(id) => id, Err(e) => return Some(Err(e)) } };
            }

            Opcode::CheckCast => {
                let obj_id = regs[(insn.va as usize) & (N - 1)];
                if obj_id != 0 {
                    let cid = vm.heap.class_id(obj_id);

                    // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
                    let cached = if cid != 0 { unsafe { pre.type_caches.get_unchecked(cur_idx) }.lookup(cid as u64, vm.cache_tag) } else { None };
                    let ok = match cached {
                        Some(v) => v,
                        None => {
                            let target_type = match dex.get_type_name(insn.index) {
                                Some(target_type) => target_type,
                                None => return Some(Err(format!("Invalid type index {}", insn.index).into())),
                            };

                            let result = checkcast_ok(vm, obj_id, target_type);
                            if cid != 0 {
                                // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
                                unsafe { pre.type_caches.get_unchecked(cur_idx) }.store(cid as u64, vm.cache_tag, result);
                            }
                            result
                        }
                    };

                    if !ok {
                        let target_type = dex.get_type_name(insn.index).unwrap_or("");
                        let message = format!("cannot be cast to {}", clean_class_name(target_type).replace('/', "."));
                        let ex_id = new_exception_id(vm, "Ljava/lang/ClassCastException;", &message);
                        return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                    }
                }
            }

            Opcode::InstanceOf => {
                let obj_id = regs[(insn.vb as usize) & (N - 1)];
                let cid = if obj_id != 0 { vm.heap.class_id(obj_id) } else { 0 };

                // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
                let cached = if cid != 0 { unsafe { pre.type_caches.get_unchecked(cur_idx) }.lookup(cid as u64, vm.cache_tag) } else { None };
                let is_inst = match cached {
                    Some(v) => v,
                    None => {
                        let target_type = match dex.get_type_name(insn.index) {
                            Some(target_type) => target_type,
                            None => return Some(Err(format!("Invalid type index {}", insn.index).into())),
                        };

                        let result = is_instance_of(vm, obj_id, target_type);
                        if cid != 0 {
                            // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
                            unsafe { pre.type_caches.get_unchecked(cur_idx) }.store(cid as u64, vm.cache_tag, result);
                        }
                        result
                    }
                };

                regs[(insn.va as usize) & (N - 1)] = if is_inst { 1 } else { 0 };
            }

            Opcode::Goto | Opcode::Goto16 | Opcode::Goto32 => insn_idx = insn.index as usize,

            Opcode::IfEq | Opcode::IfNe | Opcode::IfLt | Opcode::IfGe | Opcode::IfGt | Opcode::IfLe => {
                let a = regs[(insn.va as usize) & (N - 1)] as i32; let b = regs[(insn.vb as usize) & (N - 1)] as i32;
                if match insn.opcode { Opcode::IfEq => a == b, Opcode::IfNe => a != b, Opcode::IfLt => a < b, Opcode::IfGe => a >= b, Opcode::IfGt => a > b, _ => a <= b } { insn_idx = insn.index as usize; }
            }

            Opcode::IfEqz | Opcode::IfNez | Opcode::IfLtz | Opcode::IfGez | Opcode::IfGtz | Opcode::IfLez => {
                let a = regs[(insn.va as usize) & (N - 1)] as i32;
                if match insn.opcode { Opcode::IfEqz => a == 0, Opcode::IfNez => a != 0, Opcode::IfLtz => a < 0, Opcode::IfGez => a >= 0, Opcode::IfGtz => a > 0, _ => a <= 0 } { insn_idx = insn.index as usize; }
            }

            Opcode::AddLitIfEq | Opcode::AddLitIfNe | Opcode::AddLitIfLt | Opcode::AddLitIfGe | Opcode::AddLitIfGt | Opcode::AddLitIfLe | Opcode::AddLitIfEqz | Opcode::AddLitIfNez | Opcode::AddLitIfLtz | Opcode::AddLitIfGez | Opcode::AddLitIfGtz | Opcode::AddLitIfLez => {
                let a = (regs[(insn.vb as usize) & (N - 1)] as i32).wrapping_add(insn.literal as i32);
                regs[(insn.va as usize) & (N - 1)] = a as u32;
                let taken = match insn.opcode {
                    Opcode::AddLitIfEq => a == regs[(insn.vc as usize) & (N - 1)] as i32,
                    Opcode::AddLitIfNe => a != regs[(insn.vc as usize) & (N - 1)] as i32,
                    Opcode::AddLitIfLt => a < regs[(insn.vc as usize) & (N - 1)] as i32,
                    Opcode::AddLitIfGe => a >= regs[(insn.vc as usize) & (N - 1)] as i32,
                    Opcode::AddLitIfGt => a > regs[(insn.vc as usize) & (N - 1)] as i32,
                    Opcode::AddLitIfLe => a <= regs[(insn.vc as usize) & (N - 1)] as i32,
                    Opcode::AddLitIfEqz => a == 0,
                    Opcode::AddLitIfNez => a != 0,
                    Opcode::AddLitIfLtz => a < 0,
                    Opcode::AddLitIfGez => a >= 0,
                    Opcode::AddLitIfGtz => a > 0,

                    _ => a <= 0,
                };
                insn_idx = if taken { insn.index as usize } else { cur_idx + 2 };
            }

            Opcode::InvokeVirtual | Opcode::InvokeSuper | Opcode::InvokeDirect | Opcode::InvokeStatic | Opcode::InvokeInterface | Opcode::InvokeVirtualRange | Opcode::InvokeSuperRange | Opcode::InvokeDirectRange | Opcode::InvokeStaticRange | Opcode::InvokeInterfaceRange => {
                if vm.call_stack.len() > vm.max_stack_depth {
                    return Some(Err(format!("java.lang.StackOverflowError: max stack depth exceeded ({}) at {}.{}", vm.max_stack_depth, class_name, method_name).into()));
                }
                if vm.profiling {
                    vm.profiler.tiny_invokes += 1;
                    if !invoked {
                        vm.profiler.tiny_invoke_executions += 1;
                    }
                }

                invoked = true;
                // SAFETY: regs is a live [u32; N] stack array for the whole dispatch, and the frame wrapping it does not outlive this scope.
                let regs_slice = unsafe { crate::threading::RegSlice::from_raw(regs.as_mut_ptr(), N) };
                let mut frame = CallFrame::new(class_name, method_name, proto, code, regs_slice);

                // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
                frame.pc = if insn.vc != u16::MAX { insn.vc as usize } else { (unsafe { *pre.insn_pcs.get_unchecked(cur_idx) }) as usize };
                vm.push_frame_info(&frame_info, regs.as_ptr() as usize, N);
                let res = if vm.profiling { dispatch_invoke::<true>(vm, dex, &mut frame, pre, cur_idx, insn) } else { dispatch_invoke::<false>(vm, dex, &mut frame, pre, cur_idx, insn) };
                vm.pop_frame();

                match res {
                    Ok(Some(redirect_idx)) => {
                        insn_idx = redirect_idx;
                        continue;
                    }
                    Ok(None) => {}
                    Err(e) => return Some(Err(e)),
                }

                let result_kind = insn.result_kind & 3;
                if result_kind != 0 {
                    if result_kind == 3 {
                        regs[(insn.result_reg as usize) & (N - 1)] = vm.return_val as u32;
                        regs[(insn.result_reg as usize + 1) & (N - 1)] = (vm.return_val >> 32) as u32;
                    } else {
                        regs[(insn.result_reg as usize) & (N - 1)] = vm.return_val as u32;
                    }

                    let consumer = insn.result_kind & 0xe0;
                    if consumer == 128 {
                        return Some(Ok(vm.return_val as u32 as u64));
                    }
                    if consumer != 0 {
                        let taken = match consumer { 32 => vm.return_val as u32 == 0, 64 => vm.return_val as u32 != 0, 96 => (vm.return_val as i32) < 0, 160 => (vm.return_val as i32) >= 0, 192 => (vm.return_val as i32) > 0, _ => (vm.return_val as i32) <= 0 };

                        // SAFETY: The fused consumer bits are only set at predecode when i + 2 < insns.len(), and this branch only runs when those bits are set.
                        insn_idx = if taken { unsafe { pre.insns.get_unchecked(cur_idx + 2) }.index as usize } else { cur_idx + 3 };
                        continue;
                    }

                    insn_idx = cur_idx + 2;
                    continue;
                }
            }

            Opcode::NewInstance => {
                let cached = pre.alloc_caches.get(cur_idx).and_then(|cell| cell.get()).filter(|entry| entry.generation == vm.cache_tag);
                // Root the tiny register file during allocation: a GC
                // triggered by the alloc must see ids held only in regs.
                vm.push_frame_info(&frame_info, regs.as_ptr() as usize, N);
                let id = match cached {
                    Some(entry) => alloc_baked_instance(vm, entry),
                    None => {
                        vm.push_frame_info(&frame_info, regs.as_ptr() as usize, N);
                        let baked = bake_alloc(vm, dex, pre, cur_idx, insn);
                        vm.pop_frame();
                        match baked {
                            Ok(entry) => alloc_baked_instance(vm, entry),
                            Err(e) => {
                                vm.pop_frame();
                                return Some(Err(e));
                            }
                        }
                    }
                };
                vm.pop_frame();

                if id == 0 {
                    let ex_id = new_exception_id(vm, "Ljava/lang/OutOfMemoryError;", "Java heap space");
                    return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
                }
                regs[(insn.va as usize) & (N - 1)] = id;
            }

            Opcode::Throw => {
                let ex_id = regs[(insn.va as usize) & (N - 1)];
                return Some(Err(throw_tiny(vm, pre, cur_idx, ex_id, class_name, method_name, code, regs.as_ptr() as usize, N)));
            }

            Opcode::MoveResult | Opcode::MoveResultObject => {
                regs[(insn.va as usize) & (N - 1)] = vm.return_val as u32;
            }
            Opcode::MoveResultWide => {
                regs[(insn.va as usize) & (N - 1)] = vm.return_val as u32;
                regs[(insn.va as usize + 1) & (N - 1)] = (vm.return_val >> 32) as u32;
            }

            Opcode::ReturnVoid => return Some(Ok(0)),
            Opcode::Return | Opcode::ReturnObject => return Some(Ok(regs[(insn.va as usize) & (N - 1)] as u64)),
            Opcode::ReturnWide => {
                let low = regs[(insn.va as usize) & (N - 1)] as u64;
                let high = regs[(insn.va as usize + 1) & (N - 1)] as u64;
                return Some(Ok(low | (high << 32)));
            }

            _ => return None,
        }
    }
    if invoked {
        return Some(Ok(vm.return_val));
    }

    None
}

struct TargetCall<'a> {
    dex: &'a DexFile,
    caller_pre: &'a crate::opcode::PredecodedCode,
    frame: &'a CallFrame<'a>,
    target: &'a InlineTarget,
    actual_class: &'a str,
    target_method: &'a str,
    args: CallArgs<'a>,
}

#[cold]
fn redirect_idx(pre: &crate::opcode::PredecodedCode, code: &CodeItem, target_pc: usize) -> Result<usize, VmError> {
    if target_pc >= code.insns.len() {
        return Ok(pre.insns.len());
    }
    let idx = pre.pc_to_idx.get(target_pc).copied().unwrap_or(u32::MAX) as usize;
    if idx >= pre.insns.len() {
        return Err(format!("PC out of bounds or invalid: {}", target_pc).into());
    }
    Ok(idx)
}

#[cold]
#[inline(never)]
fn native_error_target(vm: &mut Vm, call: &TargetCall, err: String, record_before_catch: bool) -> Result<Option<usize>, VmError> {
    vm.update_top_pc(call.frame.pc);
    let first = err.lines().next().unwrap_or("").trim();
    let (class_name, msg) = match first.split_once(':') {
        Some((c, m)) if !c.is_empty() && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '$') && c.contains('.') => (c.trim(), m.trim()),
        _ if !first.is_empty() && first.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '$') && first.contains('.') => (first, ""),
        _ => ("java.lang.RuntimeException", first),
    };

    let dex_name = format!("L{};", class_name.replace('.', "/"));
    let live = vm.caught_exception.filter(|id| match vm.heap.get(*id) {
        Some(DalvikObject::Instance { class_name, .. }) => {
            *class_name == dex_name.as_str()
                || first.starts_with(&clean_class_name(class_name).replace('/', "."))
        }
        _ => false,
    });
    let dex_name = match live {
        Some(id) => match vm.heap.get(id) {
            Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
            _ => dex_name,
        },
        None => dex_name,
    };
    let ex_id = match live {
        Some(id) => id,
        None => {
            let msg_id = vm.heap.alloc_string(msg);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), msg_id);
            vm.alloc_instance(&dex_name, fields.into())
        }
    };
    if record_before_catch {
        vm.record_exception_trace(ex_id);
    }

    vm.caught_exception = Some(ex_id);
    let invoke_pc = call.frame.pc;
    if let Some(target_pc) = find_catch_handler(vm, call.dex, call.frame.code, invoke_pc, &dex_name) {
        return Ok(Some(redirect_idx(call.caller_pre, call.frame.code, target_pc)?));
    }
    if !record_before_catch {
        vm.record_exception_trace(ex_id);
    }

    let formatted = vm.format_exception(ex_id);
    Err(if !formatted.is_empty() {
        formatted
    } else if record_before_catch {
        format!("{}: {} at {}.{} (pc {})\n{}", class_name, msg, call.frame.class_name, call.frame.method_name, invoke_pc, vm.format_stack_trace())
    } else {
        format!("{}: {}\n{}", class_name, msg, vm.format_stack_trace())
    }.into())
}

#[derive(Clone, Copy)]
struct CallArgs<'a> {
    ptr: *const u32,
    len: u32,
    arg_regs: u32,
    _marker: std::marker::PhantomData<&'a [u32]>,
}

const _: () = assert!(std::mem::size_of::<CallArgs>() == 16);

impl<'a> CallArgs<'a> {
    #[inline(always)]
    fn contiguous(args: &'a [u32]) -> Self {
        Self { ptr: args.as_ptr(), len: args.len() as u32, arg_regs: 0, _marker: std::marker::PhantomData }
    }

    #[inline(always)]
    fn scattered(regs: &'a [u32], arg_regs: u32, count: usize) -> Self {
        Self { ptr: regs.as_ptr(), len: count as u32, arg_regs: arg_regs | 0x8000_0000, _marker: std::marker::PhantomData }
    }

    #[inline(always)]
    fn is_scattered(&self) -> bool {
        self.arg_regs & 0x8000_0000 != 0
    }

    #[inline(always)]
    fn len(&self) -> usize {
        self.len as usize
    }

    #[inline(always)]
    fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline(always)]
    fn get(&self, idx: usize) -> Option<u32> {
        if idx >= self.len as usize {
            None
        } else if self.is_scattered() {
            // SAFETY: CallArgs is only built from a live register slice or argument slice; scattered registers were clamped at predecode into the padded caller allocation and idx is checked against len.
            Some(unsafe { *self.ptr.add(((self.arg_regs >> (4 * idx)) & 0xf) as usize) })
        } else {
            // SAFETY: CallArgs is only built from a live register slice or argument slice; scattered registers were clamped at predecode into the padded caller allocation and idx is checked against len.
            Some(unsafe { *self.ptr.add(idx) })
        }
    }

    // SAFETY: Caller contract: idx is below len, and scattered registers were clamped at predecode into the padded caller allocation.
    #[inline(always)]
    unsafe fn get_unchecked(&self, idx: usize) -> u32 {
        if self.is_scattered() {
            // SAFETY: Caller contract above; the scattered register for idx is inside the caller allocation.
            unsafe { *self.ptr.add(((self.arg_regs >> (4 * idx)) & 0xf) as usize) }
        } else {
            // SAFETY: Caller contract above; idx is below len for the contiguous argument slice.
            unsafe { *self.ptr.add(idx) }
        }
    }

    #[inline(always)]
    fn as_slice(&self, buf: &'a mut [u32; 5]) -> &'a [u32] {
        if self.is_scattered() {
            for i in 0..self.len as usize {
                // SAFETY: CallArgs is only built from a live register slice or argument slice; scattered registers were clamped at predecode into the padded caller allocation and idx is checked against len.
                buf[i] = unsafe { *self.ptr.add(((self.arg_regs >> (4 * i)) & 0xf) as usize) };
            }
            &buf[..self.len as usize]
        } else {
            // SAFETY: ptr/len come from the arena reservation or from_raw's caller contract; the storage outlives this slice and no other reference aliases it while borrowed.
            unsafe { std::slice::from_raw_parts(self.ptr, self.len as usize) }
        }
    }
}

fn direct_subclass_safe(clean: &str, method: &str) -> bool {
    // Pinned polymorphic resolution already chose this native declaring
    // class for the receiver, so no dex or native override exists for
    // that receiver class. These bodies are the grouped generic arm
    // implementation for subclass receivers too.
    matches!(
        (clean, method),
        ("java/lang/Object", crate::vm::METHOD_EQUALS)
            | ("java/lang/Object", crate::vm::METHOD_HASH_CODE)
    )
}

fn bake_native(vm: &Vm, nat_class: &str, method: &str, shorty: &str, sig: Option<&str>, is_static: bool, pinned_receiver: Option<(&str, u32)>) -> crate::vm::NativeBaked {
    let clean = crate::native::common::clean_class_name(nat_class);
    let route = crate::native::native_route(clean);
    let (direct, mut expected_args, allow_short_args) = crate::native::baked_native_dispatch(clean, method, sig, is_static);
    let mut receiver_class_id = 0;
    let mut direct_exact = is_static;
    if let Some((actual_class, receiver_id)) = pinned_receiver {
        if !is_static {
            // The polymorphic callsite guard pins this receiver class
            // id, so proving this receiver once proves every hit. A
            // receiver that fails, or carries no class id, bakes no
            // proof and keeps the full validation path.
            if crate::native::receiver_proven_at_bake(vm, clean, receiver_id) {
                receiver_class_id = vm.heap.class_id(receiver_id);
                direct_exact = crate::native::common::clean_class_name(actual_class) == clean || direct_subclass_safe(clean, method);
            }
            if receiver_class_id == 0 {
                expected_args = u32::MAX;
            }
        }
    }

    crate::vm::NativeBaked {
        class: crate::vm::intern_class_name(clean),
        method: crate::vm::intern_string(method),
        shorty: crate::vm::intern_string(shorty),
        sig: sig.map(crate::vm::intern_string),
        handler: crate::native::native_handler(route),
        sub: route >> 4,
        is_static,
        direct,
        expected_args,
        allow_short_args,
        generation: vm.cache_tag,
        receiver_class_id,
        direct_exact,
        receiver_ok: std::sync::atomic::AtomicU64::new(0),
    }
}

#[cold]
fn dex_error_redirect(vm: &mut Vm, call: &TargetCall, err: VmError) -> Result<Option<usize>, VmError> {
    let live = vm.caught_exception.filter(|id| matches!(vm.heap.get(*id), Some(DalvikObject::Instance { .. })));
    let ex_id = match live {
        Some(id) => id,
        None => {
            let first = err.lines().next().unwrap_or("").trim();
            let (class_name, message) = match first.split_once(':') {
                Some((c, m)) if !c.is_empty() && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '$') && c.contains('.') => (c.to_string(), m.trim().to_string()),
                _ if !first.is_empty() && first.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '$') && first.contains('.') => (first.to_string(), String::new()),
                _ => ("java.lang.RuntimeException".to_string(), first.to_string()),
            };
            let desc = format!("L{};", class_name.replace('.', "/"));
            let id = new_exception_id(vm, &desc, &message);
            vm.caught_exception = Some(id);
            id
        }
    };
    let ex_class = match vm.heap.get(ex_id) {
        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
        _ => crate::vm::intern_class_name("Ljava/lang/Throwable;"),
    };
    let invoke_pc = call.frame.pc;
    if let Some(target_pc) = find_catch_handler(vm, call.dex, call.frame.code, invoke_pc, &ex_class) {
        return Ok(Some(redirect_idx(call.caller_pre, call.frame.code, target_pc)?));
    }
    Err(err)
}

#[inline]
fn execute_target(vm: &mut Vm, call: &TargetCall) -> Result<Option<usize>, VmError> {
    match call.target {
        InlineTarget::Dex(crate::vm::DexTarget { dex: target_dex, code: target_code, proto: target_proto, pre: baked_pre, tiny, layout }) => {
            if vm.profiling {
                vm.profiler.dex_invocations += 1;
                if !tiny.supported {
                    vm.profiler.tiny_reject[tiny.bucket as usize] += 1;
                }
            }

            // SAFETY: BakedPre points into the PredecodedCode inside an Arc<CodeItem> held by the same target, so it outlives this use. Its contents are immutable except atomic cache cells.
            let target_pre = unsafe { &*baked_pre.0 };
            if tiny.supported {
                if let Some(res) = run_tiny_plan(vm, target_dex, target_code, target_pre, tiny, call.actual_class, call.target_method, target_proto, call.args) {
                    if vm.profiling {
                        vm.profiler.tiny_inline_hits += 1;
                    }
                    match res {
                        Ok(val) => {
                            vm.return_val = val;
                            return Ok(None);
                        }
                        Err(err) => return dex_error_redirect(vm, call, err),
                    }
                }
            }

            vm.update_top_pc(call.frame.pc);
            match execute_method_nested(
                vm,
                target_dex,
                call.actual_class,
                call.target_method,
                target_proto,
                target_code,
                call.args,
                target_pre,
                *layout,
            ) {
                Ok(_) => Ok(None),
                Err(err) => dex_error_redirect(vm, call, err),
            }
        }

        InlineTarget::DirectNative(func) => {
            if vm.profiling {
                vm.profiler.native_invocations += 1;
                vm.profiler.direct_native_invocations += 1;
            }

            let mut args_buf = [0u32; 5];
            match (func)(vm, call.args.as_slice(&mut args_buf)) {
                Ok(res) => {
                    if let Some(val) = res {
                        vm.return_val = val;
                    }
                    Ok(None)
                }
                Err(err) => native_error_target(vm, call, err, true)
            }
        }

        InlineTarget::Native(baked) => {
            if vm.profiling {
                vm.profiler.generic_native_invocations += 1;
            }
            vm.update_top_pc(call.frame.pc);
            let mut args_buf = [0u32; 5];
            match crate::native::invoke_native_baked(vm, baked, call.args.as_slice(&mut args_buf)) {
                Ok(res) => {
                    if let Some(val) = res {
                        vm.return_val = val;
                    }
                    Ok(None)
                }
                Err(err) => native_error_target(vm, call, err, false)
            }
        }
    }
}

#[inline(always)]
fn invoke_args<'a>(frame: &'a CallFrame, insn: &DecodedInsn, vec: &'a mut Vec<u32>) -> CallArgs<'a> {
    let count = insn.arg_count as usize;
    if insn.result_kind & 16 != 0 {
        let range_start = (insn.literal as u32 & 0xffff) as usize;

        // SAFETY: Predecode clamps the range start and arg_count to registers_size, and the frame allocation is padded past registers_size.
        return CallArgs::contiguous(unsafe { frame.registers.get_unchecked(range_start..range_start + count) });
    } else if count <= 5 {
        return CallArgs::scattered(&frame.registers, insn.literal as u32, count);
    }

    vec.reserve(count);
    for i in 0..count {
        vec.push(frame.get_reg(insn.get_arg(i)));
    }
    CallArgs::contiguous(vec)
}

#[inline(always)]
fn mega_site_key(pre: &crate::opcode::PredecodedCode, insn_idx: usize) -> u64 {
    (pre as *const crate::opcode::PredecodedCode as u64) ^ (insn_idx as u64).wrapping_mul(0x9e3779b97f4a7c15)
}

#[inline(always)]
fn mega_hash(site_key: u64, class_id: u32) -> u64 {
    (site_key ^ (class_id as u64).wrapping_mul(0xbf58476d1ce4e5b9)).wrapping_mul(0x94d049bb133111eb)
}

#[cold]
fn mega_store(vm: &mut Vm, pre: &crate::opcode::PredecodedCode, insn_idx: usize, entry: crate::opcode::CallsiteEntry) -> &'static crate::opcode::CallsiteEntry {
    let leaked: &'static crate::opcode::CallsiteEntry = Box::leak(Box::new(entry));
    if vm.mega_cache.len() < 65536 {
        let site_key = mega_site_key(pre, insn_idx);
        vm.mega_cache.insert(mega_hash(site_key, leaked.class_id), (site_key, leaked));
    }
    leaked
}

/// Frameless hit path for cached invokes, stage 2: the flattened
/// kind/payload descriptor dispatches every target kind directly from the
/// dispatch site with no InlineTarget enum load, no TargetCall construction
/// and no execute_target call layer. TargetCall is built only on cold
/// error paths.
#[inline(always)]
fn dispatch_hit<const PROFILING: bool>(vm: &mut Vm, dex: &DexFile, caller_pre: &crate::opcode::PredecodedCode, frame: &CallFrame, kind: u8, payload: usize, actual_class: &str, target_method: &str, args: CallArgs) -> Result<Option<usize>, VmError> {
    match kind {
        crate::vm::TARGET_DEX => {
            // SAFETY: payload came from kind_payload of a Dex target leaked for the process lifetime.
            let target = unsafe { &*(payload as *const crate::vm::DexTarget) };
            let crate::vm::DexTarget { dex: target_dex, code: target_code, proto: target_proto, pre: baked_pre, tiny, layout } = target;
            if PROFILING {
                vm.profiler.dex_invocations += 1;
                if !tiny.supported {
                    vm.profiler.tiny_reject[tiny.bucket as usize] += 1;
                }
            }

            // SAFETY: BakedPre points into the PredecodedCode inside an Arc<CodeItem> held by the same target, so it outlives this use. Its contents are immutable except atomic cache cells.
            let target_pre = unsafe { &*baked_pre.0 };
            if tiny.supported {
                if let Some(res) = run_tiny_plan(vm, target_dex, target_code, target_pre, tiny, actual_class, target_method, target_proto, args) {
                    if PROFILING {
                        vm.profiler.tiny_inline_hits += 1;
                    }
                    return match res {
                        Ok(val) => {
                            vm.return_val = val;
                            Ok(None)
                        }
                        Err(err) => {
                            let target = InlineTarget::Dex(target);
                            dex_error_redirect(vm, &TargetCall { dex, caller_pre, frame, target: &target, actual_class, target_method, args }, err)
                        }
                    };
                }
            }

            vm.update_top_pc(frame.pc);
            match execute_method_nested(vm, target_dex, actual_class, target_method, target_proto, target_code, args, target_pre, *layout) {
                Ok(_) => Ok(None),
                Err(err) => {
                    let target = InlineTarget::Dex(target);
                    dex_error_redirect(vm, &TargetCall { dex, caller_pre, frame, target: &target, actual_class, target_method, args }, err)
                }
            }
        }

        crate::vm::TARGET_DIRECT => {
            // SAFETY: payload came from kind_payload of a DirectNativeFn function pointer.
            let func: crate::native::DirectNativeFn = unsafe { std::mem::transmute(payload) };
            if PROFILING {
                vm.profiler.native_invocations += 1;
                vm.profiler.direct_native_invocations += 1;
            }

            let mut args_buf = [0u32; 5];
            match (func)(vm, args.as_slice(&mut args_buf)) {
                Ok(res) => {
                    if let Some(val) = res {
                        vm.return_val = val;
                    }
                    Ok(None)
                }
                Err(err) => {
                    let target = InlineTarget::DirectNative(func);
                    native_error_target(vm, &TargetCall { dex, caller_pre, frame, target: &target, actual_class, target_method, args }, err, true)
                }
            }
        }

        _ => {
            // SAFETY: payload came from kind_payload of a Native target leaked for the process lifetime.
            let baked = unsafe { &*(payload as *const crate::vm::NativeBaked) };
            if PROFILING {
                vm.profiler.generic_native_invocations += 1;
            }
            vm.update_top_pc(frame.pc);

            let mut args_buf = [0u32; 5];
            match crate::native::invoke_native_baked(vm, baked, args.as_slice(&mut args_buf)) {
                Ok(res) => {
                    if let Some(val) = res {
                        vm.return_val = val;
                    }
                    Ok(None)
                }
                Err(err) => {
                    let target = InlineTarget::Native(baked);
                    native_error_target(vm, &TargetCall { dex, caller_pre, frame, target: &target, actual_class, target_method, args }, err, false)
                }
            }
        }
    }
}

#[inline(always)]
fn dispatch_invoke<const PROFILING: bool>(
    vm: &mut Vm,
    dex: &DexFile,
    frame: &mut CallFrame,
    pre: &crate::opcode::PredecodedCode,
    insn_idx: usize,
    insn: &DecodedInsn,
) -> Result<Option<usize>, VmError> {
    let is_static = insn.result_kind & 4 != 0;
    let is_polymorphic = insn.result_kind & 8 != 0;
    let mut call_args_vec = Vec::new();
    let call_args = invoke_args(frame, insn, &mut call_args_vec);

    let mut callsite_checked = false;
    if !is_polymorphic {
        // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
        if let Some(entry) = unsafe { pre.static_targets.get_unchecked(insn_idx) }.get().filter(|entry| entry.generation == vm.cache_tag) {
            if PROFILING {
                vm.profiler.method_invocations += 1;
                vm.profiler.inline_cache_hits += 1;
            }

            return dispatch_hit::<PROFILING>(vm, dex, pre, frame, entry.kind, entry.payload, &entry.target_class, &entry.target_method, call_args);
        }
    } else if let Some(this_id) = call_args.get(0).filter(|id| *id != 0) {
        let receiver_word = vm.heap.receiver_word(this_id);
        let class_id = receiver_word as u32;
        let is_annotation = receiver_word >> 32 & 1 != 0;

        if class_id != 0 && !is_annotation {
            callsite_checked = true;
            // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
            if let Some(entry) = unsafe { pre.mono_targets.get_unchecked(insn_idx) }.get().filter(|entry| entry.class_id == class_id && entry.generation == vm.cache_tag) {
                if PROFILING {
                    vm.profiler.method_invocations += 1;
                    vm.profiler.inline_cache_hits += 1;
                }

                return dispatch_hit::<PROFILING>(vm, dex, pre, frame, entry.kind, entry.payload, &entry.actual_class, &entry.target_method, call_args);
            }
            // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
            if let Some(entry) = unsafe { pre.callsite_caches.get_unchecked(insn_idx) }.lookup(class_id, vm.cache_tag) {
                // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
                unsafe { pre.mono_targets.get_unchecked(insn_idx) }.store_ptr(entry);
                if PROFILING {
                    vm.profiler.method_invocations += 1;
                    vm.profiler.inline_cache_hits += 1;
                }

                return dispatch_hit::<PROFILING>(vm, dex, pre, frame, entry.kind, entry.payload, &entry.actual_class, &entry.target_method, call_args);
            }
            if !vm.mega_cache.is_empty() {
                let site_key = mega_site_key(pre, insn_idx);
                if let Some(&(stored_site, entry)) = vm.mega_cache.get(&mega_hash(site_key, class_id)) {
                    if stored_site == site_key && entry.class_id == class_id && entry.generation == vm.cache_tag {
                        // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
                        unsafe { pre.mono_targets.get_unchecked(insn_idx) }.store_ptr(entry);
                        if PROFILING {
                            vm.profiler.method_invocations += 1;
                            vm.profiler.inline_cache_hits += 1;
                        }
                        return dispatch_hit::<PROFILING>(vm, dex, pre, frame, entry.kind, entry.payload, &entry.actual_class, &entry.target_method, call_args);
                    }
                }
            }
        }
    }

    dispatch_invoke_miss::<PROFILING>(vm, dex, frame, pre, insn_idx, insn, is_static, is_polymorphic, callsite_checked)
}

#[cold]
#[inline(never)]
fn dispatch_invoke_miss<const PROFILING: bool>(
    vm: &mut Vm,
    dex: &DexFile,
    frame: &mut CallFrame,
    pre: &crate::opcode::PredecodedCode,
    insn_idx: usize,
    insn: &DecodedInsn,
    is_static: bool,
    is_polymorphic: bool,
    callsite_checked: bool,
) -> Result<Option<usize>, VmError> {
    let mut call_args_vec = Vec::new();
    let call_args = invoke_args(frame, insn, &mut call_args_vec);

    let (target_class, target_method, proto) = dex.get_method(insn.index)
        .ok_or_else(|| format!("Invalid method index {}", insn.index))?;

    let shorty = dex.get_string(proto.shorty_idx)
        .ok_or_else(|| "Missing shorty in proto".to_string())?;

    if is_static {
        ensure_class_initialized_vm_error(vm, target_class)?;
    }

    if is_polymorphic && !call_args.is_empty() && call_args.get(0).unwrap_or(0) == 0 {
        let invoke_pc = frame.pc;
        vm.update_top_pc(invoke_pc);
        let clean_target_class = clean_class_name(target_class).replace('/', ".");
        let clean_caller_class = clean_class_name(frame.class_name).replace('/', ".");
        let invoke_type = match insn.opcode {
            Opcode::InvokeInterface | Opcode::InvokeInterfaceRange => "interface",
            _ => "virtual",
        };

        let msg = format!(
            "Attempt to invoke {} method '{}.{}{}' on a null object reference in '{}.{}' (pc {})",
            invoke_type,
            clean_target_class,
            target_method,
            proto.signature,
            clean_caller_class,
            frame.method_name,
            invoke_pc,
        );

        if debug_npe_enabled() {
            eprintln!("[NPE] {}", msg);
            eprintln!("{}", vm.format_stack_trace());
        }

        let msg_id = vm.heap.alloc_string(&msg);
        let mut fields = crate::hash::InternalMap::default();
        fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), msg_id);
        let ex_id = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/lang/NullPointerException;"),
            fields: fields.into(),
        });

        vm.caught_exception = Some(ex_id);
        if let Some(target_pc) = find_catch_handler(vm, dex, frame.code, invoke_pc, "Ljava/lang/NullPointerException;") {
            return Ok(Some(redirect_idx(pre, frame.code, target_pc)?));
        }

        vm.record_exception_trace(ex_id);
        let formatted = vm.format_exception(ex_id);
        return Err(if !formatted.is_empty() {
            formatted
        } else {
            format!("java.lang.NullPointerException: {}\n{}", msg, vm.format_stack_trace())
        }.into());
    }

    #[allow(unused_assignments)]
    let mut actual_owned: Option<String> = None;
    let mut actual_ptr: *const str = target_class as *const str;
    let actual_class_id: u32 = if is_polymorphic && !call_args.is_empty() { vm.heap.class_id(call_args.get(0).unwrap_or(0)) } else { 0 };

    if is_polymorphic && !call_args.is_empty() {
        let this_id = call_args.get(0).unwrap_or(0);
        match vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, class_name, .. }) => {
                actual_ptr = &**class_name as *const str;
                if (target_class == &**class_name || matches!(target_method, "annotationType" | crate::vm::METHOD_TO_STRING | crate::vm::METHOD_HASH_CODE | crate::vm::METHOD_EQUALS)) && vm.heap.has_object_flag(this_id, 1) {
                    if target_method == "annotationType" {
                        let ann_cls = fields.get(crate::vm::FIELD_ANN_CLASS).copied().unwrap_or(0);
                        vm.return_val = ann_cls as u64;
                        return Ok(None);
                    } else if target_method == crate::vm::METHOD_TO_STRING {
                        let s = format!("@{}", class_name);
                        let str_id = vm.heap.alloc_string(&s);
                        vm.return_val = str_id as u64;
                        return Ok(None);
                    } else if target_method == crate::vm::METHOD_HASH_CODE {
                        vm.return_val = this_id as u64;
                        return Ok(None);
                    } else if target_method == crate::vm::METHOD_EQUALS {
                        let other_id = call_args.get(1).unwrap_or(0);
                        vm.return_val = if this_id == other_id { 1 } else { 0 };
                        return Ok(None);
                    } else if let Some(&val) = fields.get(target_method) {
                        let high = fields.get(&format!("{}_high", target_method)).copied().unwrap_or(0);
                        vm.return_val = (val as u64) | ((high as u64) << 32);
                        return Ok(None);
                    }
                }
            }

            Some(DalvikObject::String(_)) => {
                if target_method == crate::vm::METHOD_TO_STRING {
                    vm.return_val = this_id as u64;
                    return Ok(None);
                }

                actual_ptr = "Ljava/lang/String;" as *const str;
            }

            Some(DalvikObject::Class(_)) => {
                actual_ptr = "Ljava/lang/Class;" as *const str;
            }

            Some(DalvikObject::Array { element_type, .. }) => {
                actual_owned = Some(format!("[{}", element_type));
                actual_ptr = actual_owned.as_deref().unwrap() as *const str;
            }
            _ => {}
        }
    }

    let target_sig = dex.get_proto_signature(proto);
    if PROFILING {
        vm.profiler.method_invocations += 1;
    }

    // Direct path: non-polymorphic calls (Static & Direct)
    if !is_polymorphic {
        if PROFILING {
            vm.profiler.inline_cache_misses += 1;
        }
        let resolved = vm.resolve_method_target(target_class, target_class, target_method, target_sig, Some(is_static));
        let inline_target = match resolved {
            crate::vm::ResolvedMethodTarget::Dex { dex: d, code: c, proto: p } => {
                Some(bake_dex_target(vm, d, c, p)?)
            }
            crate::vm::ResolvedMethodTarget::DirectNative(func) => {
                Some(InlineTarget::DirectNative(func))
            }
            crate::vm::ResolvedMethodTarget::Native(nat_class) => {
                Some(InlineTarget::Native(Box::leak(Box::new(bake_native(vm, &nat_class, target_method, shorty, target_sig, is_static, None)))))
            }
            crate::vm::ResolvedMethodTarget::NotFound => None,
        };

        if let Some(ref t) = inline_target {
            {
                // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
                let cell = unsafe { pre.static_targets.get_unchecked(insn_idx) };
                let (kind, payload) = t.kind_payload();
                let _ = cell.store(crate::opcode::StaticEntry {
                    kind,
                    payload,
                    generation: vm.cache_tag,
                    target_class: crate::vm::intern_class_name(target_class),
                    target_method: crate::vm::intern_string(target_method),
                });
            }

            return execute_target(vm, &TargetCall { dex, caller_pre: pre, frame, target: t, actual_class: target_class, target_method: target_method, args: call_args });
        }
        let trace = vm.format_stack_trace();
        return Err(format!("java.lang.NoSuchMethodError: Method not found: {}.{}\n{}", target_class, target_method, trace).into());
    }

    // Hit path: polymorphic calls (Virtual & Interface)
    // SAFETY: actual_ptr points to target_class, a literal, the receiver heap class name, or actual_owned, all alive and unmutated since it was set; no dex code ran in between.
    let actual_class: &str = unsafe { &*actual_ptr };
    let actual_id = if actual_class_id != 0 { actual_class_id } else { crate::vm::intern_class_id(actual_class) };

    if !callsite_checked {
        {
            // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
            let cache = unsafe { pre.callsite_caches.get_unchecked(insn_idx) };
            if let Some(entry) = cache.lookup(actual_id, vm.cache_tag) {
                if PROFILING {
                    vm.profiler.inline_cache_hits += 1;
                }
                return dispatch_hit::<PROFILING>(vm, dex, pre, frame, entry.kind, entry.payload, actual_class, target_method, call_args);
            }
        }
    }

    if PROFILING {
        vm.profiler.inline_cache_misses += 1;
    }
    let resolved = vm.resolve_method_target(actual_class, target_class, target_method, target_sig, Some(is_static));
    let inline_target = match resolved {
        crate::vm::ResolvedMethodTarget::Dex { dex: d, code: c, proto: p } => {
            Some(bake_dex_target(vm, d, c, p)?)
        }
        crate::vm::ResolvedMethodTarget::DirectNative(func) => {
            Some(InlineTarget::DirectNative(func))
        }
        crate::vm::ResolvedMethodTarget::Native(nat_class) => {
            Some(InlineTarget::Native(Box::leak(Box::new(bake_native(vm, &nat_class, target_method, shorty, target_sig, is_static, Some((actual_class, call_args.get(0).unwrap_or(0))))))))
        }
        crate::vm::ResolvedMethodTarget::NotFound => None,
    };

    if let Some(t) = inline_target {
        let overflow = {
            // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
            let cache = unsafe { pre.callsite_caches.get_unchecked(insn_idx) };
            !cache.has_slot(actual_id, vm.cache_tag)
        };

        let (kind, payload) = t.kind_payload();
        let entry = crate::opcode::CallsiteEntry {
            kind,
            payload,
            generation: vm.cache_tag,
            class_id: actual_id,
            actual_class: crate::vm::intern_class_name(actual_class),
            target_method: crate::vm::intern_string(target_method),
        };

        if overflow {
            let stored = mega_store(vm, pre, insn_idx, entry);
            return dispatch_hit::<PROFILING>(vm, dex, pre, frame, stored.kind, stored.payload, actual_class, target_method, call_args);
        }

        // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
        let cache = unsafe { pre.callsite_caches.get_unchecked(insn_idx) };
        return match cache.store(entry) {
            Ok(stored) => dispatch_hit::<PROFILING>(vm, dex, pre, frame, stored.kind, stored.payload, actual_class, target_method, call_args),
            Err(entry) => {
                let stored = mega_store(vm, pre, insn_idx, entry);
                dispatch_hit::<PROFILING>(vm, dex, pre, frame, stored.kind, stored.payload, actual_class, target_method, call_args)
            }
        };
    }

    let trace = vm.format_stack_trace();
    Err(format!("java.lang.NoSuchMethodError: Method not found: {}.{}\n{}", actual_class, target_method, trace).into())
}

fn zeroed_vec<T: Copy>(len: usize, zero: T) -> Option<Vec<T>> {
    let mut values = Vec::new();
    values.try_reserve_exact(len).ok()?;
    values.resize(len, zero);
    Some(values)
}

fn throw_pending_oom(
    vm: &mut Vm,
    dex: &DexFile,
    frame: &mut CallFrame,
    pre: &crate::opcode::PredecodedCode,
    pc_before: usize,
) -> Option<Result<usize, VmError>> {
    if !vm.pending_oom {
        return None;
    }

    vm.pending_oom = false;
    vm.heap.oom_pending = false;
    let ex_id = match vm.caught_exception {
        Some(id) if matches!(vm.heap.get(id), Some(DalvikObject::Instance { class_name, .. }) if *class_name == "Ljava/lang/OutOfMemoryError;") => id,
        _ => new_exception_id(vm, "Ljava/lang/OutOfMemoryError;", "Java heap space"),
    };

    vm.update_top_pc(pc_before);
    vm.caught_exception = Some(ex_id);
    vm.record_exception_trace(ex_id);

    if let Some(target_pc) = find_catch_handler(vm, dex, frame.code, pc_before, "Ljava/lang/OutOfMemoryError;") {
        let idx = pre.pc_to_idx.get(target_pc).copied().unwrap_or(u32::MAX) as usize;
        frame.pc = pre.insn_pcs.get(idx).copied().unwrap_or(target_pc as u32) as usize;
        return Some(Ok(idx));
    }

    let formatted = vm.format_exception(ex_id);
    Some(Err(if !formatted.is_empty() {
        formatted
    } else {
        "java.lang.OutOfMemoryError: Java heap space".to_string()
    }.into()))
}

fn new_exception_id(vm: &mut Vm, ex_desc: &str, message: &str) -> u32 {
    let msg_id = vm.heap.alloc_string(message);
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), msg_id);
    vm.alloc_instance(ex_desc, fields.into())
}

fn throw_new_exception(
    vm: &mut Vm,
    dex: &DexFile,
    frame: &mut CallFrame,
    pre: &crate::opcode::PredecodedCode,
    pc_before: usize,
    ex_desc: &str,
    message: &str,
) -> Result<usize, VmError> {
    let ex_id = new_exception_id(vm, ex_desc, message);
    vm.update_top_pc(pc_before);
    vm.caught_exception = Some(ex_id);
    vm.record_exception_trace(ex_id);

    if let Some(target_pc) = find_catch_handler(vm, dex, frame.code, pc_before, ex_desc) {
        let idx = pre.pc_to_idx.get(target_pc).copied().unwrap_or(u32::MAX) as usize;
        frame.pc = pre.insn_pcs.get(idx).copied().unwrap_or(target_pc as u32) as usize;
        return Ok(idx);
    }

    let formatted = vm.format_exception(ex_id);
    Err(if !formatted.is_empty() {
        formatted
    } else {
        format!("{}: {}", ex_desc, message)
    }.into())
}

fn find_catch_handler(
    vm: &Vm,
    dex: &DexFile,
    code: &CodeItem,
    pc: usize,
    ex_class: &str,
) -> Option<usize> {
    let pc_u32 = pc as u32;
    for try_item in &code.tries {
        if pc_u32 >= try_item.start_addr && pc_u32 < try_item.start_addr + (try_item.insn_count as u32) {
            if let Some(handler) = code.handlers.iter().find(|h| h.offset == try_item.handler_off) {
                for &(type_idx, addr) in &handler.pairs {
                    if let Some(type_name) = dex.get_type_name(type_idx) {
                        if is_type_compatible(vm, ex_class, type_name) || is_exception_subclass(ex_class, type_name) {
                            return Some(addr as usize);
                        }
                    }
                }
                if let Some(addr) = handler.catch_all_addr {
                    return Some(addr as usize);
                }
            }
        }
    }

    None
}

fn is_exception_subclass(ex: &str, target: &str) -> bool {
    if ex == target || target == "Ljava/lang/Throwable;" || target == "Ljava/lang/Object;" {
        return true;
    }

    let ex_clean = clean_class_name(ex).replace('/', ".");
    let target_clean = clean_class_name(target).replace('/', ".");

    if ex_clean == target_clean || target_clean == "java.lang.Throwable" || target_clean == "java.lang.Object" {
        return true;
    }

    let is_runtime = matches!(
        ex_clean.as_str(),
        "java.lang.RuntimeException"
            | "java.lang.NullPointerException"
            | "java.lang.IllegalArgumentException"
            | "java.lang.IllegalStateException"
            | "java.lang.IndexOutOfBoundsException"
            | "java.lang.ArrayIndexOutOfBoundsException"
            | "java.lang.StringIndexOutOfBoundsException"
            | "java.lang.ClassCastException"
            | "java.lang.ArithmeticException"
            | "java.lang.ArrayStoreException"
            | "java.lang.NegativeArraySizeException"
            | "java.lang.NumberFormatException"
            | "java.lang.UnsupportedOperationException"
            | "java.lang.IllegalMonitorStateException"
            | "java.util.NoSuchElementException"
            | "java.util.ConcurrentModificationException"
            | "java.security.InvalidParameterException"
            | "java.nio.charset.UnsupportedCharsetException"
            | "java.nio.charset.IllegalCharsetNameException"
    );

    if is_runtime && (target_clean == "java.lang.RuntimeException" || target_clean == "java.lang.Exception") {
        return true;
    }

    let is_illegal_argument = matches!(
        ex_clean.as_str(),
        "java.lang.NumberFormatException"
            | "java.nio.charset.UnsupportedCharsetException"
            | "java.nio.charset.IllegalCharsetNameException"
            | "java.security.InvalidParameterException"
    );

    if is_illegal_argument && target_clean == "java.lang.IllegalArgumentException" {
        return true;
    }

    let is_index_oob = matches!(
        ex_clean.as_str(),
        "java.lang.StringIndexOutOfBoundsException" | "java.lang.ArrayIndexOutOfBoundsException"
    );

    if is_index_oob && target_clean == "java.lang.IndexOutOfBoundsException" {
        return true;
    }

    let is_io = matches!(
        ex_clean.as_str(),
        "java.io.IOException"
            | "java.io.FileNotFoundException"
            | "java.io.EOFException"
            | "java.util.zip.ZipException"
    );

    if is_io && (target_clean == "java.io.IOException" || target_clean == "java.lang.Exception") {
        return true;
    }

    if target_clean == "java.lang.Exception" {
        return !ex_clean.ends_with("Error");
    }

    if target_clean == "java.lang.Error" {
        return ex_clean.ends_with("Error");
    }

    false
}

fn array_element_compatible(vm: &Vm, actual: &str, target: &str) -> bool {
    let mut actual = actual;
    let mut target = target;
    while actual.starts_with('[') && target.starts_with('[') {
        actual = &actual[1..];
        target = &target[1..];
    }
    if actual.starts_with('[') {
        return target == "Ljava/lang/Object;" || target == "Ljava/lang/Cloneable;" || target == "Ljava/io/Serializable;";
    }
    if target.starts_with('[') {
        return false;
    }
    if actual.len() == 1 && "ZBCDFIJS".contains(actual) {
        return actual == target;
    }

    is_type_compatible(vm, actual, target)
}

pub(crate) fn is_instance_of(vm: &Vm, obj_id: u32, target_type: &str) -> bool {
    if obj_id == 0 {
        return false;
    }
    if target_type == "Ljava/lang/Object;" || target_type == "java.lang.Object" {
        return true;
    }

    match vm.heap.get(obj_id) {
        Some(DalvikObject::Instance { class_name, .. }) => {
            is_type_compatible(vm, class_name, target_type)
        }

        Some(DalvikObject::Array { element_type, .. }) => {
            target_type == "Ljava/lang/Object;"
                || target_type == "Ljava/lang/Cloneable;"
                || target_type == "Ljava/io/Serializable;"
                || (target_type.starts_with('[') && array_element_compatible(vm, element_type, &target_type[1..]))
        }

        Some(DalvikObject::String(_)) => {
            let t = clean_class_name(target_type).replace('/', ".");
            matches!(
                t.as_str(),
                "java.lang.String"
                    | "java.lang.CharSequence"
                    | "java.lang.Comparable"
                    | "java.io.Serializable"
                    | "java.lang.Object"
            )
        }

        Some(DalvikObject::Class(_)) => {
            let t = clean_class_name(target_type).replace('/', ".");
            t == "java.lang.Class"
                || t == "java.lang.Object"
                || t == "java.io.Serializable"
                || t == "java.lang.reflect.Type"
                || t == "java.lang.reflect.GenericDeclaration"
                || t == "java.lang.reflect.AnnotatedElement"
        }

        _ => target_type == "Ljava/lang/Object;",
    }
}

// Checkcast throws only on provable incompatibility. The native hierarchy
// table is incomplete, so an instance of a native class with no modeled
// parents cast to an unmodeled interface cannot be proven wrong and stays
// lenient; forged ids, array/primitive mismatches, dex-defined targets,
// final targets, and complete hierarchies that never reach the target all
// throw ClassCastException.
pub(crate) fn checkcast_ok(vm: &Vm, obj_id: u32, target_type: &str) -> bool {
    if obj_id == 0 || is_instance_of(vm, obj_id, target_type) {
        return true;
    }

    let class_name = match vm.heap.get(obj_id) {
        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
        Some(DalvikObject::Native(_)) => {
            // Native-resource objects (MessageDigest, Stream, buffers)
            // carry no class_name; only natives create them, so a cast
            // to a non-final, non-dex class cannot be disproven.
            if target_type.starts_with('[') || target_type.len() == 1 {
                return false;
            }

            let target_clean = clean_class_name(target_type);
            if matches!(
                target_clean,
                "java/lang/String" | "java/lang/Integer" | "java/lang/Long" | "java/lang/Double" | "java/lang/Float"
                    | "java/lang/Short" | "java/lang/Byte" | "java/lang/Character" | "java/lang/Boolean"
                    | "java/lang/StringBuilder" | "java/lang/StringBuffer" | "java/lang/Class"
                    | "java/util/regex/Pattern" | "java/util/UUID"
            ) {
                return false;
            }

            return !vm.dex_files.iter().any(|dex| dex.find_class(target_type).is_some());
        }
        _ => return false,
    };

    if target_type.starts_with('[') || target_type.len() == 1 {
        return false;
    }

    let target_clean = clean_class_name(target_type);
    if matches!(
        target_clean,
        "java/lang/String" | "java/lang/Integer" | "java/lang/Long" | "java/lang/Double" | "java/lang/Float"
            | "java/lang/Short" | "java/lang/Byte" | "java/lang/Character" | "java/lang/Boolean"
            | "java/lang/StringBuilder" | "java/lang/StringBuffer" | "java/lang/Class"
            | "java/util/regex/Pattern" | "java/util/UUID"
    ) {
        return false;
    }

    if vm.dex_files.iter().any(|dex| dex.find_class(target_type).is_some()) {
        return false;
    }

    !hierarchy_reaches_object(vm, class_name)
}

fn hierarchy_reaches_object(vm: &Vm, actual: &str) -> bool {
    let start = if actual.starts_with('L') && actual.ends_with(';') {
        actual.to_string()
    } else {
        format!("L{};", clean_class_name(actual).replace('.', "/"))
    };

    let mut queue = std::collections::VecDeque::new();
    queue.push_back(start);
    let mut visited = std::collections::HashSet::new();

    while let Some(curr) = queue.pop_front() {
        if curr == "Ljava/lang/Object;" {
            return true;
        }
        if !visited.insert(curr.clone()) {
            continue;
        }

        for dex in &vm.dex_files {
            if let Some(def) = dex.find_class(&curr) {
                if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                    if let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                        queue.push_back(super_name.to_string());
                    }
                }

                for &iface_idx in &def.interfaces {
                    if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                        queue.push_back(iface_name.to_string());
                    }
                }

                break;
            }
        }

        for parent in crate::native::common::native_parents(clean_class_name(&curr)) {
            queue.push_back(format!("L{};", parent));
        }
    }

    false
}

pub(crate) fn is_type_compatible(vm: &Vm, actual: &str, target: &str) -> bool {
    if actual == target {
        return true;
    }

    let key_hash = {
        fn sample(s: &str) -> u64 {
            let bytes = s.as_bytes();
            let mut buf = [0u8; 8];
            let head = bytes.len().min(8);
            buf[..head].copy_from_slice(&bytes[..head]);
            let mut word = u64::from_le_bytes(buf);
            if bytes.len() > 8 {
                buf.copy_from_slice(&bytes[bytes.len() - 8..]);
                word ^= u64::from_le_bytes(buf).rotate_left(23);
            }
            word ^ (bytes.len() as u64).wrapping_mul(0x9e3779b97f4a7c15)
        }

        (sample(actual) ^ sample(target).rotate_left(31)).wrapping_mul(0xbf58476d1ce4e5b9)
    };
    if let Ok(cache) = vm.type_compat_cache.try_borrow() {
        if let Some(entries) = cache.get(&key_hash) {
            for entry in entries {
                if entry.0 == actual && entry.1 == target {
                    return entry.2;
                }
            }
        }
    }

    let result = is_type_compatible_uncached(vm, actual, target);

    if let Ok(mut cache) = vm.type_compat_cache.try_borrow_mut() {
        cache.entry(key_hash).or_default().push((actual.to_string(), target.to_string(), result));
    }
    result
}

fn is_type_compatible_uncached(vm: &Vm, actual: &str, target: &str) -> bool {
    let a_clean = clean_class_name(actual).replace('/', ".");
    let t_clean = clean_class_name(target).replace('/', ".");
    if a_clean == t_clean || t_clean == "java.lang.Object" {
        return true;
    }

    if a_clean == "java.lang.String" {
        if matches!(t_clean.as_str(), "java.lang.CharSequence" | "java.lang.Comparable" | "java.io.Serializable") {
            return true;
        }
    }
    if a_clean.ends_with("List") || a_clean.contains("ArrayList") {
        if matches!(t_clean.as_str(), "java.util.List" | "java.util.Collection" | "java.lang.Iterable") {
            return true;
        }
    }
    if a_clean.ends_with("Set") || a_clean.contains("HashSet") {
        if matches!(t_clean.as_str(), "java.util.Set" | "java.util.Collection" | "java.lang.Iterable") {
            return true;
        }
    }
    if a_clean.ends_with("Map") || a_clean.contains("HashMap") {
        if t_clean == "java.util.Map" {
            return true;
        }
    }

    // Crypto interface hierarchy
    if a_clean.contains("RSAPrivateKey") || a_clean.contains("PrivateKey") {
        if matches!(t_clean.as_str(),
            "java.security.PrivateKey" | "java.security.Key" | "java.security.interfaces.RSAPrivateKey") {
            return true;
        }
    }
    if a_clean.contains("X509Certificate") || a_clean.contains("Certificate") {
        if matches!(t_clean.as_str(),
            "java.security.cert.Certificate" | "java.security.cert.X509Certificate") {
            return true;
        }
    }
    if a_clean == "java.lang.reflect.ParameterizedType" {
        if matches!(t_clean.as_str(), "java.lang.reflect.Type" | "java.lang.reflect.ParameterizedType") {
            return true;
        }
    }

    if is_exception_subclass(actual, target) {
        return true;
    }

    let mut queue = std::collections::VecDeque::new();
    queue.push_back(format!("L{};", clean_class_name(actual)));
    let mut visited = std::collections::HashSet::new();
    let target_desc = format!("L{};", clean_class_name(target));

    while let Some(curr) = queue.pop_front() {
        if !visited.insert(curr.clone()) {
            continue;
        }
        if curr == target_desc {
            return true;
        }

        for dex in &vm.dex_files {
            if let Some(def) = dex.find_class(&curr) {
                if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                    if let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                        if super_name == target_desc {
                            return true;
                        }
                        if super_name != "Ljava/lang/Object;" {
                            queue.push_back(super_name.to_string());
                        }
                    }
                }

                for &iface_idx in &def.interfaces {
                    if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                        if iface_name == target_desc {
                            return true;
                        }
                        queue.push_back(iface_name.to_string());
                    }
                }

                break;
            }
        }
        for parent in crate::native::common::native_parents(clean_class_name(&curr)) {
            queue.push_back(format!("L{};", parent));
        }
    }

    false
}
