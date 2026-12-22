use super::*;
#[inline(always)]
pub(super) fn resolve_static_field<'a>(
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
pub(super) fn field_slot(vm: &mut Vm, dex: &DexFile, field_idx: u32) -> Result<u32, VmError> {
    let (cls, _, name) = dex.get_field(field_idx)
        .ok_or_else(|| format!("Invalid field index {}", field_idx))?;
    Ok(vm.get_or_compute_field_slot(cls, name).unwrap_or(u32::MAX))
}

// Cold bake-time store verification: the opcode category must match
// the declared slot kind, or a forged dex could hide a reference in
// a primitive slot that precise GC marking does not trace. Runs once
// per instruction at bake, never on the hot path.
pub(super) fn verify_field_opcode(vm: &mut Vm, dex: &DexFile, insn: &DecodedInsn, slot: u32) -> Result<(), VmError> {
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
pub(super) fn baked_field_slot(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) -> Result<u32, VmError> {
    // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
    let cell = unsafe { pre.field_slots.get_unchecked(insn_idx) };
    if let Some(slot) = cell.load(vm.field_epoch) {
        return Ok(slot);
    }
    baked_field_slot_cold(vm, dex, pre, insn_idx, insn)
}

#[cold]
#[inline(never)]
pub(super) fn baked_field_slot_cold(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) -> Result<u32, VmError> {
    let slot = field_slot(vm, dex, insn.index)?;
    verify_field_opcode(vm, dex, insn, slot)?;
    // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
    let cell = unsafe { pre.field_slots.get_unchecked(insn_idx) };
    cell.store(vm.field_epoch, slot);
    Ok(slot)
}

#[inline(always)]
pub(super) fn sget_value(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, field_idx: u32) -> Result<u64, VmError> {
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
pub(super) fn sget_value_cold(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, field_idx: u32) -> Result<u64, VmError> {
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
    if !found {
        return Err(format!(
            "java.lang.NoSuchFieldError: dalvikvm: unimplemented static field {}.{}",
            decl_cls.trim_start_matches('L').trim_end_matches(';').replace('/', "."),
            field_name
        ).into());
    }
    let val = vm.get_static_field_resolved(decl_cls, field_name);
    {
        let slot = vm.static_slot_id(decl_cls, field_name);

        if let Some(cell) = dex.static_field_slots.get(field_idx as usize) {
            cell.store(slot, std::sync::atomic::Ordering::Relaxed);
        }

        // SAFETY: Predecode builds every per-instruction cache array with exactly insns.len() entries, and insn_idx/cur_idx indexes a decoded instruction.
        unsafe { pre.field_slots.get_unchecked(insn_idx) }.store(vm.field_epoch, slot);
    }

    Ok(val)
}

#[inline(always)]
pub(super) fn sput_value(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, field_idx: u32, val: u64) -> Result<(), VmError> {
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
pub(super) fn sput_value_cold(vm: &mut Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, insn_idx: usize, field_idx: u32, val: u64) -> Result<(), VmError> {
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
    if !found {
        return Err(format!(
            "java.lang.NoSuchFieldError: dalvikvm: unimplemented static field {}.{}",
            decl_cls.trim_start_matches('L').trim_end_matches(';').replace('/', "."),
            field_name
        ).into());
    }
    vm.set_static_field_resolved(decl_cls, field_name, val);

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
