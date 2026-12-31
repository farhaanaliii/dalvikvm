use super::*;
pub(super) fn array_kind(type_name: &str) -> u8 {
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
pub(super) fn bake_alloc<'a>(vm: &mut Vm, dex: &DexFile, pre: &'a crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) -> Result<&'a crate::opcode::AllocEntry, VmError> {
    if let Some(entry) = pre.caches.alloc_get(insn_idx).and_then(|cell| cell.get()).filter(|entry| entry.generation == vm.cache_tag) {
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
    match pre.caches.alloc_get(insn_idx) {
        Some(cell) => Ok(cell.store(entry)),
        None => Err(format!("Invalid type index {}", insn.index).into()),
    }
}
#[inline(always)]
pub(super) fn alloc_baked_instance(vm: &mut Vm, entry: &crate::opcode::AllocEntry) -> u32 {
    let fields = crate::vm::InstanceFields::with_layout(entry.layout, entry.num_slots);
    vm.heap.alloc_with_class_id(DalvikObject::Instance { class_name: entry.type_name, fields }, entry.class_id)
}

pub(super) struct TypeCheckMiss<'a> {
    pub(super) insn: &'a DecodedInsn,
    pub(super) obj_id: u32,
    pub(super) cid: u32,
    pub(super) cast: bool,
}

#[cold]
#[inline(never)]
pub(super) fn type_check_miss_cold(vm: &Vm, dex: &DexFile, pre: &crate::opcode::PredecodedCode, miss: TypeCheckMiss<'_>) -> Result<bool, VmError> {
    let TypeCheckMiss { insn, obj_id, cid, cast } = miss;
    let target_type = dex.get_type_name(insn.index)
        .ok_or_else(|| format!("Invalid type index {}", insn.index))?;
    let result = if cast { checkcast_ok(vm, obj_id, target_type) } else { is_instance_of(vm, obj_id, target_type) };
    if cid != 0 {
        // SAFETY: Predecode packs this site ordinal into the literal high half and sizes the site arrays from the same count.
        unsafe { pre.caches.type_cache_unchecked((insn.literal >> 32) as usize) }.store(cid as u64, vm.cache_tag, result);
    }

    Ok(result)
}

pub(super) fn alloc_new_array(vm: &mut Vm, entry: &crate::opcode::AllocEntry, len_signed: i32) -> Result<u32, (&'static str, String)> {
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
    if len.checked_mul(elem_bytes).is_none_or(|bytes| bytes > vm.effective_max_heap_bytes()) {
        if vm.sandbox_policy().is_some_and(|policy| policy.heap_bytes.is_some()) {
            vm.sandbox_trap(crate::vm::SandboxTrapKind::Heap, format!("heap quota exceeded: array of {} elements over a limit of {} bytes", len, vm.effective_max_heap_bytes()));
        }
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
