use super::*;
pub(super) fn callback_key(class_id: u32, method_name: &str, signature: Option<&str>) -> u64 {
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
pub(super) fn callback_cache_idx(class_id: u32, method_name: &str) -> usize {
    ((method_name.as_ptr() as usize >> 4) ^ (class_id as usize).wrapping_mul(0x9e3779b1)) & 1023
}

pub(super) fn callback_lookup(vm: &Vm, class_id: u32, method_name: &str, signature: Option<&str>) -> Option<&'static crate::vm::CallbackTarget> {
    if let Some(entry) = &vm.callback_slots[callback_cache_idx(class_id, method_name)] {
        if entry.class_id == class_id && std::ptr::eq(entry.method, method_name) && entry.signature == signature {
            return Some(entry.target);
        }
        if entry.class_id == class_id && entry.method == method_name && entry.signature == signature {
            return Some(entry.target);
        }
    }
    let key = callback_key(class_id, method_name, signature);
    vm.callback_cache.get(&key)?.iter().find(|entry| entry.class_id == class_id && entry.method == method_name && entry.signature == signature).map(|entry| entry.target)
}

pub(super) fn callback_insert(vm: &mut Vm, class_id: u32, method_name: &str, signature: Option<&str>, target: crate::vm::CallbackTarget) {
    if class_id == 0 {
        return;
    }

    let key = callback_key(class_id, method_name, signature);
    if vm.callback_cache.get(&key).is_some_and(|entries| entries.len() >= 8 || entries.iter().any(|entry| entry.class_id == class_id && entry.method == method_name && entry.signature == signature)) {
        return;
    }

    let entry = crate::vm::CallbackEntry {
        class_id,
        method: crate::vm::intern_string(method_name),
        signature: signature.map(crate::vm::intern_string),
        target: Box::leak(Box::new(target)),
    };

    let idx = callback_cache_idx(class_id, method_name);
    vm.callback_slots[idx] = Some(entry.clone());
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

pub(super) fn execute_callback_target(vm: &mut Vm, target: &'static crate::vm::CallbackTarget, method_name: &str, _signature: Option<&str>, args_len: usize, full_args: &[u32]) -> Option<Result<u64, VmError>> {
    match target {
        crate::vm::CallbackTarget::Native(native_target) => {
            if vm.profiling {
                vm.profiler.callback_native_calls += 1;
            }
            Some(match if vm.profiling { crate::native::invoke_native_target::<true>(vm, native_target, full_args) } else { crate::native::invoke_native_target::<false>(vm, native_target, full_args) } {
                Ok(Some(v)) => Ok(v),
                Ok(None) => Ok(0),
                Err(e) => Err(e.into()),
            })
        }

        crate::vm::CallbackTarget::Dex(crate::vm::CallbackDexTarget { dex, code, proto, param_slots, class_name: cached_class, pre, tiny, layout }) => {
            if *param_slots as usize == args_len {
                if vm.profiling {
                    vm.profiler.callback_dex_calls += 1;
                }

                // SAFETY: BakedPre points into the PredecodedCode inside an Arc<CodeItem> held by the same target, so it outlives this use. Its contents are immutable except atomic cache cells.
                let pre_ref = unsafe { &*pre.0 };
                if vm.profiling && !tiny.supported {
                    vm.profiler.tiny_reject[tiny.bucket as usize] += 1;
                }

                if tiny.supported
                    && let Some(res) = run_tiny_plan(vm, TinyCall { dex, code, pre: pre_ref, plan: tiny, class_name: cached_class, method_name, proto }, CallArgs::contiguous(full_args)) {
                    if vm.profiling {
                        vm.profiler.tiny_inline_hits += 1;
                    }
                    return Some(res.inspect(|v| vm.return_val = *v));
                }

                Some(execute_method_nested(vm, DexCall { dex, class_name: cached_class, method_name, proto, code, pre: pre_ref, layout: *layout }, CallArgs::contiguous(full_args)))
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
pub(super) fn invoke_and_then_chain(vm: &mut Vm, this_id: u32, class_desc: &str, method_name: &str, label: &str, args: &[u32], flow_result: bool) -> Result<u64, VmError> {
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

pub(super) fn invoke_and_then_chain_inner(vm: &mut Vm, this_id: u32, class_desc: &str, method_name: &str, label: &str, args: &[u32], flow_result: bool) -> Result<u64, VmError> {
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
    if early_class_id != 0 && receiver_word >> 32 & 1 == 0
        && let Some(target) = callback_lookup(vm, early_class_id, method_name, signature) {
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

        Some(crate::vm::DalvikObject::Class(_)) => {
            crate::vm::intern_class_name("Ljava/lang/Class;")
        }

        Some(crate::vm::DalvikObject::Array { .. }) => {
            crate::vm::intern_class_name("Ljava/lang/Object;")
        }

        _ => return Err(format!("invoke_instance_method: object {} not an instance", this_id).into()),
    };
    if class_name == "Ljava/util/function/Function$Identity;" && method_name == "apply" {
        return Ok(args.first().copied().unwrap_or(0) as u64);
    }
    if class_name == "Ljava/util/function/Function$AndThen;" && method_name == "apply" {
        let arg0 = args.first().copied().unwrap_or(0);
        return invoke_and_then_chain(vm, this_id, "Ljava/util/function/Function$AndThen;", "apply", "Function", &[arg0], true);
    }

    if class_name == "Ljava/util/function/Consumer$AndThen;" && method_name == crate::vm::METHOD_ACCEPT {
        let arg0 = args.first().copied().unwrap_or(0);
        return invoke_and_then_chain(vm, this_id, "Ljava/util/function/Consumer$AndThen;", crate::vm::METHOD_ACCEPT, "Consumer", &[arg0], false);
    }

    if class_name == "Ljava/util/function/BiConsumer$AndThen;" && method_name == crate::vm::METHOD_ACCEPT {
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
    if callback_class_id != 0
        && let Some(target) = callback_lookup(vm, callback_class_id, method_name, signature)
        && let Some(res) = execute_callback_target(vm, target, method_name, signature, args.len(), full_args) {
        return res;
    }

    match vm.resolve_method_target(class_name, class_name, method_name, signature, Some(false)) {
        crate::vm::ResolvedMethodTarget::Native(nat_class) => {
            if vm.profiling {
                vm.profiler.callback_native_calls += 1;
            }
            let native_target = Box::leak(Box::new(bake_native(vm, NativeBake { nat_class, method: method_name, shorty: "", sig: signature, is_static: false, pinned_receiver: Some((class_name, this_id)), expected_override: signature.is_none().then_some(full_args.len() as u32) })));
            callback_insert(vm, callback_class_id, method_name, signature, crate::vm::CallbackTarget::Native(native_target));

            match if vm.profiling { crate::native::invoke_native_target::<true>(vm, native_target, full_args) } else { crate::native::invoke_native_target::<false>(vm, native_target, full_args) } {
                Ok(Some(v)) => return Ok(v),
                Ok(None) => return Ok(0),
                Err(e) => return Err(e.into()),
            }
        }

        crate::vm::ResolvedMethodTarget::Dex { dex, code, proto } => {
            let param_slots = proto.parameters.iter().map(|&t| match dex.get_type_name(t as u32) { Some("J") | Some("D") => 2, _ => 1 }).sum::<usize>();
            let pre = code.predecoded(&dex).map_err(|err| -> VmError { err.into() })?;
            let tiny = match bake_tiny_plan(vm, &dex, &code, pre) {
                Ok(plan) => plan,
                Err(_) => crate::opcode::TinyPlan { generation: vm.cache_tag, supported: false, bucket: 16, start: 0, shape: 0, slots: [u32::MAX; 32] },
            };

            let layout = CalleeLayout::compute(&code, pre);
            let dex_target = Box::leak(Box::new(crate::vm::CallbackDexTarget {
                dex: dex.clone(),
                code: code.clone(),
                proto: proto.clone(),
                param_slots: param_slots as u16,
                class_name,
                pre: crate::vm::BakedPre(pre as *const crate::opcode::PredecodedCode),
                tiny,
                layout,
            }));
            callback_insert(vm, callback_class_id, method_name, signature, crate::vm::CallbackTarget::Dex(dex_target));

            if param_slots == args.len() {
                if vm.profiling {
                    vm.profiler.callback_dex_calls += 1;
                }

                return execute_method(vm, &dex, class_name, method_name, &proto, &code, full_args);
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
            if let Some(def) = dex.find_class(cname) {
                for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                    if let Some((_, name, proto)) = dex.get_method(m.method_idx)
                        && name == method_name {
                        name_matches += 1;

                        let matches = match signature {
                            Some(sig) => dex.get_proto_signature(proto) == Some(sig),
                            None => {
                                let param_slots = proto.parameters.iter().map(|&t| match dex.get_type_name(t as u32) { Some("J") | Some("D") => 2, _ => 1 }).sum::<usize>();
                                param_slots + 1 == expected_arity
                            }
                        };

                        if matches
                            && let Some(code) = m.code.clone() {
                            found = Some((di, cname, proto.clone(), code));
                            break;
                        }
                    }
                }

                if found.is_some() { break; }
                if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff
                    && let Some(sname) = dex.get_type_name(def.superclass_idx)
                    && sname != "Ljava/lang/Object;" {
                    next_super = Some(crate::vm::intern_class_name(sname));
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

            execute_method(vm, &dex, target_class, method_name, &proto, &code, full_args)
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
                if crate::native::is_native_class(cname) {
                    let clean = crate::native::common::clean_class_name(cname);

                    if vm.profiling {
                        vm.profiler.callback_native_calls += 1;
                    }

                    match crate::native::invoke_native(vm, clean, method_name, "", signature, false, full_args) {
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
                    if let Some(def) = dex.find_class(cname) {
                        if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                            next = dex.get_type_name(def.superclass_idx).map(crate::vm::intern_class_name);
                        }
                        break;
                    }
                }

                if next.is_none() && cname == "Ljava/lang/Enum;" {
                    next = Some(crate::vm::intern_class_name("Ljava/lang/Object;"));
                }
                cur = next;
            }

            Err(format!("invoke_instance_method: {}.{} not found", class_name, method_name).into())
        }
    }
}
