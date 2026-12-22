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
    if let Some((_, _, field_name)) = dex.get_field(index) {
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(obj_id) {
            return fields.get(field_name).copied().unwrap_or(0);
        }
    }
    0
}
#[cold]
#[inline(never)]
pub(super) fn iget_wide_fallback_cold(vm: &Vm, dex: &DexFile, obj_id: u32, index: u32) -> u64 {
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
pub(super) fn iput_fallback_cold(vm: &mut Vm, dex: &DexFile, obj_id: u32, index: u32, val: u32) {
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
pub(super) fn iput_wide_fallback_cold(vm: &mut Vm, dex: &DexFile, obj_id: u32, index: u32, val: u64) {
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
pub(super) fn payload_pc(frame: &CallFrame, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn, ident: u16) -> Option<usize> {
    let pc = pre.insn_pcs.get(insn_idx).copied()? as i64 + insn.literal;
    let pc = usize::try_from(pc).ok()?;
    if frame.code.insns.get(pc) == Some(&ident) {
        Some(pc)
    } else {
        None
    }
}

pub(super) fn payload_i32(insns: &[u16], pc: usize) -> Option<i32> {
    let low = *insns.get(pc)? as u32;
    let high = *insns.get(pc + 1)? as u32;
    Some((low | (high << 16)) as i32)
}

pub(super) fn switch_target_idx(frame: &CallFrame, pre: &crate::opcode::PredecodedCode, insn_idx: usize, target_offset: i32) -> Option<usize> {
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
pub(super) fn fill_array_data_cold(vm: &mut Vm, frame: &CallFrame, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) {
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
pub(super) fn throw_cold(vm: &mut Vm, dex: &DexFile, frame: &CallFrame, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) -> Result<usize, VmError> {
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
pub(super) fn switch_cold(frame: &CallFrame, pre: &crate::opcode::PredecodedCode, insn_idx: usize, insn: &DecodedInsn) -> Option<usize> {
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
