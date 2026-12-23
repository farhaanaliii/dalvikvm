use super::*;
pub(super) fn tiny_opcode_supported(opcode: Opcode) -> bool {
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
pub(super) fn tiny_reject_bucket(code: &CodeItem, pre: &crate::opcode::PredecodedCode, needed: usize) -> u8 {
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
        4 => 7,
        16 => 9,
        32 => 10,
        64 => 11,
        _ => 12,
    }
}

pub(super) fn bake_tiny_plan(vm: &mut Vm, dex: &DexFile, code: &CodeItem, pre: &crate::opcode::PredecodedCode) -> Result<crate::opcode::TinyPlan, VmError> {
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
    let branches_ok = pre.insns.iter().all(|insn| {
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

pub(super) fn bake_dex_target(vm: &mut Vm, dex: std::sync::Arc<DexFile>, code: std::sync::Arc<CodeItem>, proto: std::sync::Arc<ProtoId>) -> Result<InlineTarget, VmError> {
    let pre = code.predecoded.get_or_init(|| crate::opcode::predecode_code(&code.insns, code.registers_size));
    let tiny = bake_tiny_plan(vm, &dex, &code, pre)?;
    let pre_ptr = pre as *const crate::opcode::PredecodedCode;
    let layout = CalleeLayout::compute(&code, pre);
    Ok(InlineTarget::Dex(Box::leak(Box::new(crate::vm::DexTarget { dex, code, proto, pre: crate::vm::BakedPre(pre_ptr), tiny, layout }))))
}

pub(super) struct TinyFrame<'a> {
    pub(super) class_name: &'a str,
    pub(super) method_name: &'a str,
    pub(super) code: &'a CodeItem,
}

#[cold]
#[inline(never)]
pub(super) fn throw_tiny(vm: &mut Vm, pre: &crate::opcode::PredecodedCode, insn_idx: usize, thrown: u32, frame: TinyFrame<'_>, reg_ptr: usize, reg_len: usize) -> VmError {
    let TinyFrame { class_name, method_name, code } = frame;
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
        format!("{}: {} at {}.{} (pc {})\n{}", clean_class_name(ex_class).replace('/', "."), msg, class_name, method_name, pc_before, vm.format_stack_trace())
    };

    vm.pop_frame();
    err.into()
}
