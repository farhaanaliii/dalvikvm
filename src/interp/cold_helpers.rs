use super::*;
#[cold]
#[inline(never)]
pub(super) fn const_string_cold(vm: &mut Vm, dex: &DexFile, idx: usize, index: u32) -> Result<u32, VmError> {
    let text = dex.get_string(index).ok_or_else(|| format!("Invalid string index {}", index))?;
    let obj_id = vm.get_or_create_interned_string(text);
    if let Some(cell) = dex.interned_string_ids.get(idx) {
        cell.store(obj_id, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(obj_id)
}
#[cold]
#[inline(never)]
pub(super) fn const_class_cold(vm: &mut Vm, dex: &DexFile, idx: usize, index: u32) -> Result<u32, VmError> {
    let class_str = dex.get_type_name(index).ok_or_else(|| format!("Invalid type index {}", index))?;
    let obj_id = vm.get_or_create_class_object(class_str);
    if let Some(cell) = dex.class_object_ids.get(idx) {
        cell.store(obj_id, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(obj_id)
}
#[cold]
#[inline(never)]
pub(super) fn iget_fallback_cold(vm: &Vm, dex: &DexFile, obj_id: u32, index: u32) -> u32 {
    if let Some((_, _, field_name)) = dex.get_field(index)
        && let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(obj_id) {
        return fields.get(field_name).copied().unwrap_or(0);
    }
    0
}
#[cold]
#[inline(never)]
pub(super) fn iget_wide_fallback_cold(vm: &Vm, dex: &DexFile, obj_id: u32, index: u32) -> u64 {
    if let Some((_, _, field_name)) = dex.get_field(index)
        && let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(obj_id) {
        let low = fields.get(field_name).copied().unwrap_or(0) as u64;
        let high = with_high_key(field_name, |k| fields.get(k).copied().unwrap_or(0)) as u64;
        return low | (high << 32);
    }
    0
}

#[cold]
#[inline(never)]
pub(super) fn iput_fallback_cold(vm: &mut Vm, dex: &DexFile, obj_id: u32, index: u32, val: u32) {
    if let Some((_, _, field_name)) = dex.get_field(index)
        && let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(obj_id) {
        if let Some(entry) = fields.get_mut(field_name) {
            *entry = val;
        } else {
            fields.insert(field_name.to_string(), val);
        }
    }
}

#[cold]
#[inline(never)]
pub(super) fn iput_wide_fallback_cold(vm: &mut Vm, dex: &DexFile, obj_id: u32, index: u32, val: u64) {
    if let Some((_, _, field_name)) = dex.get_field(index)
        && let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(obj_id) {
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

// Payloads arrive validated in the IR side table; targets are
// instruction indexes and fill data is plain bytes.
#[cold]
#[inline(never)]
pub(super) fn fill_array_data_cold(vm: &mut Vm, frame: &CallFrame, pre: &crate::opcode::PredecodedCode, _insn_idx: usize, insn: &DecodedInsn) {
    let arr_id = frame.get_reg(insn.va);
    let Some(crate::ir::Payload::FillArray { element_width, size, data: bytes }) = pre.payloads.get(insn.index as usize) else {
        return;
    };
    let Some(DalvikObject::Array { data, .. }) = vm.heap.get_mut(arr_id) else {
        return;
    };
    let expected_width = match &*data {
        ArrayData::Boolean(_) | ArrayData::Byte(_) => 1,
        ArrayData::Char(_) | ArrayData::Short(_) => 2,
        ArrayData::Int(_) | ArrayData::Float(_) => 4,
        ArrayData::Long(_) | ArrayData::Double(_) => 8,
        ArrayData::Object(_) => return,
    };
    if *element_width as usize != expected_width {
        return;
    }
    let array_len = match &*data {
        ArrayData::Boolean(v) => v.len(),
        ArrayData::Byte(v) => v.len(),
        ArrayData::Char(v) => v.len(),
        ArrayData::Short(v) => v.len(),
        ArrayData::Int(v) => v.len(),
        ArrayData::Float(v) => v.len(),
        ArrayData::Long(v) => v.len(),
        ArrayData::Double(v) => v.len(),
        ArrayData::Object(v) => v.len(),
    };
    let count = (*size as usize).min(array_len);
    if bytes.len() < count * expected_width {
        return;
    }
    let word = |i: usize| -> u64 {
        bytes[i * expected_width..(i + 1) * expected_width]
            .iter()
            .enumerate()
            .fold(0u64, |acc, (k, byte)| acc | ((*byte as u64) << (8 * k)))
    };
    match data {
        ArrayData::Boolean(v) => v.iter_mut().take(count).enumerate().for_each(|(i, item)| *item = word(i) as u8),
        ArrayData::Byte(v) => v.iter_mut().take(count).enumerate().for_each(|(i, item)| *item = word(i) as i8),
        ArrayData::Char(v) => v.iter_mut().take(count).enumerate().for_each(|(i, item)| *item = word(i) as u16),
        ArrayData::Short(v) => v.iter_mut().take(count).enumerate().for_each(|(i, item)| *item = word(i) as i16),
        ArrayData::Int(v) => v.iter_mut().take(count).enumerate().for_each(|(i, item)| *item = word(i) as i32),
        ArrayData::Float(v) => v.iter_mut().take(count).enumerate().for_each(|(i, item)| *item = f32::from_bits(word(i) as u32)),
        ArrayData::Long(v) => v.iter_mut().take(count).enumerate().for_each(|(i, item)| *item = word(i) as i64),
        ArrayData::Double(v) => v.iter_mut().take(count).enumerate().for_each(|(i, item)| *item = f64::from_bits(word(i))),
        ArrayData::Object(_) => {}
    }
}

#[cold]
#[inline(never)]
pub(super) fn throw_cold(vm: &mut Vm, dex: &DexFile, frame: &CallFrame, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) -> Result<usize, VmError> {
    let thrown = frame.get_reg(insn.va);
    let ex_id = if thrown == 0 || !matches!(vm.heap.get(thrown), Some(DalvikObject::Instance { .. })) { new_exception_id(vm, "Ljava/lang/NullPointerException;", "throw with null exception") } else { thrown };
    let pc_before = insn_idx;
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

    if let Some(idx) = find_catch_handler(vm, dex, pre, pc_before, ex_class) {
        return Ok(idx);
    }

    let formatted = vm.format_exception(ex_id);
    Err(if !formatted.is_empty() {
        formatted
    } else {
        format!("{}: {} at {}.{} (pc {})\n{}", clean_class_name(ex_class).replace('/', "."), msg, frame.class_name, frame.method_name, pc_before, vm.format_stack_trace())
    }.into())
}

#[cold]
#[inline(never)]
pub(super) fn switch_cold(frame: &CallFrame, pre: &crate::opcode::PredecodedCode, _insn_idx: usize, insn: &DecodedInsn) -> Option<usize> {
    let test_val = frame.get_reg(insn.va) as i32;
    match pre.payloads.get(insn.index as usize)? {
        crate::ir::Payload::PackedSwitch { first_key, targets } => {
            let idx = (test_val as i64 - *first_key as i64) as usize;
            targets.get(idx).map(|target| target.index())
        }
        crate::ir::Payload::SparseSwitch { keys, targets } => {
            keys.binary_search(&test_val).ok().map(|idx| targets[idx].index())
        }
        _ => None,
    }
}
