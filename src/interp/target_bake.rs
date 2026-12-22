use super::*;
pub(super) struct TargetCall<'a> {
    pub(super) dex: &'a DexFile,
    pub(super) caller_pre: &'a crate::opcode::PredecodedCode,
    pub(super) frame: &'a CallFrame<'a>,
}
#[cold]
pub(super) fn redirect_idx(pre: &crate::opcode::PredecodedCode, code: &CodeItem, target_pc: usize) -> Result<usize, VmError> {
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
pub(super) fn native_error_target(vm: &mut Vm, call: &TargetCall, err: String, record_before_catch: bool) -> Result<Option<usize>, VmError> {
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
            // No message after the class name means a null detail
            // message, not an empty string.
            let mut fields = crate::hash::InternalMap::default();
            if !msg.is_empty() {
                let msg_id = vm.heap.alloc_string(msg);
                fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), msg_id);
            }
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
pub(super) struct CallArgs<'a> {
    pub(super) ptr: *const u32,
    pub(super) len: u32,
    pub(super) arg_regs: u32,
    _marker: std::marker::PhantomData<&'a [u32]>,
}

const _: () = assert!(std::mem::size_of::<CallArgs>() == 16);

impl<'a> CallArgs<'a> {
    #[inline(always)]
    pub(super) fn contiguous(args: &'a [u32]) -> Self {
        Self { ptr: args.as_ptr(), len: args.len() as u32, arg_regs: 0, _marker: std::marker::PhantomData }
    }

    #[inline(always)]
    pub(super) fn scattered(regs: &'a [u32], arg_regs: u32, count: usize) -> Self {
        Self { ptr: regs.as_ptr(), len: count as u32, arg_regs: arg_regs | 0x8000_0000, _marker: std::marker::PhantomData }
    }

    #[inline(always)]
    pub(super) fn is_scattered(&self) -> bool {
        self.arg_regs & 0x8000_0000 != 0
    }

    #[inline(always)]
    pub(super) fn len(&self) -> usize {
        self.len as usize
    }

    #[inline(always)]
    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline(always)]
    pub(super) fn get(&self, idx: usize) -> Option<u32> {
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
    pub(super) unsafe fn get_unchecked(&self, idx: usize) -> u32 {
        if self.is_scattered() {
            // SAFETY: Caller contract above; the scattered register for idx is inside the caller allocation.
            unsafe { *self.ptr.add(((self.arg_regs >> (4 * idx)) & 0xf) as usize) }
        } else {
            // SAFETY: Caller contract above; idx is below len for the contiguous argument slice.
            unsafe { *self.ptr.add(idx) }
        }
    }

    #[inline(always)]
    pub(super) fn as_slice(&self, buf: &'a mut [u32; 5]) -> &'a [u32] {
        if self.is_scattered() {
            for (i, slot) in buf.iter_mut().enumerate().take(self.len as usize) {
                // SAFETY: CallArgs is only built from a live register slice or argument slice; scattered registers were clamped at predecode into the padded caller allocation and idx is checked against len.
                *slot = unsafe { *self.ptr.add(((self.arg_regs >> (4 * i)) & 0xf) as usize) };
            }
            &buf[..self.len as usize]
        } else {
            // SAFETY: ptr/len come from the arena reservation or from_raw's caller contract; the storage outlives this slice and no other reference aliases it while borrowed.
            unsafe { std::slice::from_raw_parts(self.ptr, self.len as usize) }
        }
    }
}

pub(super) fn bake_native(vm: &Vm, nat_class: &str, method: &str, shorty: &str, sig: Option<&str>, is_static: bool, pinned_receiver: Option<(&str, u32)>) -> crate::vm::NativeTarget {
    bake_native_expected(vm, nat_class, method, shorty, sig, is_static, pinned_receiver, None)
}

pub(super) fn bake_native_expected(vm: &Vm, nat_class: &str, method: &str, shorty: &str, sig: Option<&str>, is_static: bool, pinned_receiver: Option<(&str, u32)>, expected_override: Option<u32>) -> crate::vm::NativeTarget {
    let clean = crate::native::common::clean_class_name(nat_class);
    let (body, mut expected_args, allow_short_args, exact_body) = crate::native::registered_native_dispatch(clean, method, sig, is_static);
    let mut receiver_class_id = 0;
    if let Some((_actual_class, receiver_id)) = pinned_receiver {
        if !is_static {
            // The polymorphic callsite guard pins this receiver class
            // id, so proving this receiver once proves every hit. A
            // receiver that fails, or carries no class id, bakes no
            // proof and keeps full validation.
            if crate::native::receiver_proven_at_bake(vm, clean, receiver_id) {
                receiver_class_id = vm.heap.class_id(receiver_id);
            }
            if receiver_class_id == 0 {
                expected_args = u32::MAX;
            } else if let Some(expected) = expected_override {
                expected_args = expected;
            }
        }
    }

    let declaring_class_id = crate::vm::intern_class_id(&format!("L{};", clean));

    crate::vm::NativeTarget {
        identity: Box::leak(Box::new(crate::native::NativeIdentity {
            class: crate::vm::intern_class_name(clean),
            method: crate::vm::intern_string(method),
            shorty: crate::vm::intern_string(shorty),
            sig: sig.map(crate::vm::intern_string),
            is_static,
            declaring_class_id,
            generation: vm.cache_tag,
        })),
        body,
        proof: (if expected_args == u32::MAX { crate::vm::PROOF_UNPROVEN } else { expected_args })
            | if exact_body { crate::vm::PROOF_EXACT_BODY } else { 0 }
            | if receiver_class_id != 0 && receiver_class_id == declaring_class_id { crate::vm::PROOF_RECEIVER_EXACT } else { 0 }
            | if allow_short_args { crate::vm::PROOF_ALLOW_SHORT_ARGS } else { 0 },
        receiver_class_id,
        receiver_ok: std::sync::atomic::AtomicU64::new(0),
    }
}

#[cold]
pub(super) fn dex_error_redirect(vm: &mut Vm, call: &TargetCall, err: VmError) -> Result<Option<usize>, VmError> {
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
    if let Some(target_pc) = find_catch_handler(vm, call.dex, call.frame.code, invoke_pc, ex_class) {
        return Ok(Some(redirect_idx(call.caller_pre, call.frame.code, target_pc)?));
    }
    Err(err)
}
