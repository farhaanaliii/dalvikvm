//! Dex frontend: emits the canonical IR the interpreter reads.
//! Dex pool indexes become
//! interned ids in program order, byte-address targets become
//! instruction indexes, payloads lift into side tables, and the
//! modern opcodes the current decoder rejects (invoke-polymorphic,
//! invoke-custom, const-method-handle, const-method-type) decode
//! here from the raw stream and the map list.

use std::collections::HashMap;
use std::sync::Arc;

use dalvikvm_ir::*;

use crate::{AnnotationValue as DexValue, BinaryReader, CodeItem, DexFile, EncodedAnnotation, RawEncoded, parse_raw_encoded};

builder_pools!(strings: Arc<str>, types: StringId);

builder_intern!();

pub fn emit(dex: &DexFile) -> Result<Program, String> {
    emit_inner(dex, true)
}

/// Tables, classes, annotations, and static initials only; method
/// code emits lazily per CodeItem on first execution, matching the
/// old lazy predecode so startup does not pay for unexecuted code.
pub fn emit_lazy(dex: &DexFile) -> Result<Program, String> {
    emit_inner(dex, false)
}

#[inline(never)]
pub(crate) fn emit_and_predecode(
    dex: &DexFile,
    code: &CodeItem,
) -> Result<(Arc<Code>, dalvikvm_ir::opcode::PredecodedCode), String> {
    let (code, decoded) = emit_code_inner(Some(dex), code, false, true, None)?;
    let code = Arc::new(code);
    let pre = dalvikvm_ir::opcode::finish_predecode_for(decoded.expect("predecode requested"), &code);
    Ok((code, pre))
}

fn emit_inner(dex: &DexFile, with_code: bool) -> Result<Program, String> {
    if dex.types.len() != dex.type_names.len() {
        return Err(format!(
            "DEX type pool {} does not match {} type names",
            dex.types.len(),
            dex.type_names.len()
        ));
    }
    let mut builder = Builder {
        strings: Pool::with_capacity(dex.strings.len()),
        types: Pool::with_capacity(dex.type_names.len()),
    };
    // Ids are positional over the dex pools: StringId(i) and
    // TypeId(i) name pool entry i even when a forged pool repeats
    // a value, so no reference can shift. Interning maps keep the
    // first id per value for names added after the pools.
    for string in &dex.strings {
        if with_code {
            builder.strings.push_first(string, Arc::from(string.as_str()));
        } else {
            builder.strings.items.push(Arc::from(string.as_str()));
        }
    }
    for (i, name) in dex.type_names.iter().enumerate() {
        if with_code {
            builder.types.push_first(name, StringId(dex.types[i]));
        } else {
            builder.types.items.push(StringId(dex.types[i]));
        }
    }
    let protos = dex
        .protos
        .iter()
        .map(|proto| Proto {
            shorty: StringId(proto.shorty_idx),
            return_type: TypeId(proto.return_type_idx),
            parameters: proto.parameters.iter().map(|p| TypeId(*p as u32)).collect(),
        })
        .collect();
    let fields = dex
        .fields
        .iter()
        .map(|field| FieldRef {
            class: TypeId(field.class_idx as u32),
            ty: TypeId(field.type_idx as u32),
            name: StringId(field.name_idx),
        })
        .collect();
    let methods = dex
        .methods
        .iter()
        .map(|method| MethodRef {
            class: TypeId(method.class_idx as u32),
            proto: ProtoId(method.proto_idx as u32),
            name: StringId(method.name_idx),
        })
        .collect();
    let (method_handles, call_sites) = if with_code { parse_handles_and_sites(dex)? } else { (Vec::new(), Vec::new()) };
    let mut classes = Vec::with_capacity(dex.class_defs.len());
    for def in &dex.class_defs {
        classes.push(emit_class(dex, def, &mut builder, with_code)?);
    }
    let program = Program {
        strings: builder.strings.items.into_boxed_slice(),
        types: builder.types.items.into_boxed_slice(),
        protos,
        fields,
        methods,
        method_handles: method_handles.into_boxed_slice(),
        call_sites: call_sites.into_boxed_slice(),
        classes: classes.into_boxed_slice(),
    };
    if with_code {
        program.validate()?;
    }
    Ok(program)
}

fn map_section(dex: &DexFile, kind: u16) -> Option<(usize, usize)> {
    let bytes = &dex.raw_bytes;
    let mut reader = BinaryReader::at(bytes, dex.header.map_off as usize);
    let count = reader.read_u32().ok()? as usize;
    for _ in 0..count {
        let entry_kind = reader.read_u16().ok()?;
        let _unused = reader.read_u16().ok()?;
        let size = reader.read_u32().ok()? as usize;
        let offset = reader.read_u32().ok()? as usize;
        if entry_kind == kind {
            return Some((size, offset));
        }
    }
    None
}

fn parse_handles_and_sites(dex: &DexFile) -> Result<(Vec<MethodHandle>, Vec<CallSite>), String> {
    let bytes = &dex.raw_bytes;
    let mut handles = Vec::new();
    if let Some((count, offset)) = map_section(dex, 0x0008) {
        let mut reader = BinaryReader::at(bytes, offset);
        for _ in 0..count {
            let kind = reader.read_u16()? as u8;
            let _unused = reader.read_u16()?;
            let target = reader.read_u16()? as u32;
            let _unused = reader.read_u16()?;
            let target = if kind <= 0x03 {
                HandleTarget::Field(FieldId(target))
            } else {
                HandleTarget::Method(MethodId(target))
            };
            handles.push(MethodHandle { kind, target });
        }
    }
    let mut sites = Vec::new();
    if let Some((count, offset)) = map_section(dex, 0x0007) {
        let mut offsets = BinaryReader::at(bytes, offset);
        for _ in 0..count {
            let site_off = offsets.read_u32()? as usize;
            let mut reader = BinaryReader::at(bytes, site_off);
            let size = reader.read_uleb128()? as usize;
            if size < 3 {
                return Err(format!("DEX call site has {size} values, need at least 3"));
            }
            let bootstrap = match encoded_value(&mut reader)? {
                Encoded::Handle(id) => id,
                _ => return Err("DEX call site bootstrap is not a method handle".to_string()),
            };
            let name = match encoded_value(&mut reader)? {
                Encoded::Value(AnnotationValue::String(id)) => id,
                _ => return Err("DEX call site name is not a string".to_string()),
            };
            let proto = match encoded_value(&mut reader)? {
                Encoded::Proto(id) => id,
                _ => return Err("DEX call site type is not a method type".to_string()),
            };
            let mut args = Vec::new();
            for _ in 3..size {
                args.push(match encoded_value(&mut reader)? {
                    Encoded::Value(value) => value,
                    Encoded::Handle(id) => AnnotationValue::MethodHandle(id),
                    Encoded::Proto(id) => AnnotationValue::MethodType(id),
                });
            }
            sites.push(CallSite {
                bootstrap,
                name,
                proto,
                args: args.into_boxed_slice(),
            });
        }
    }
    Ok((handles, sites))
}

enum Encoded {
    Value(AnnotationValue),
    Handle(MethodHandleId),
    Proto(ProtoId),
}

fn encoded_value(reader: &mut BinaryReader) -> Result<Encoded, String> {
    fn value(raw: RawEncoded) -> AnnotationValue {
        match raw {
            RawEncoded::Byte(v) => AnnotationValue::Byte(v),
            RawEncoded::Short(v) => AnnotationValue::Short(v),
            RawEncoded::Char(v) => AnnotationValue::Char(v),
            RawEncoded::Int(v) => AnnotationValue::Int(v),
            RawEncoded::Long(v) => AnnotationValue::Long(v),
            RawEncoded::Float(v) => AnnotationValue::Float(v),
            RawEncoded::Double(v) => AnnotationValue::Double(v),
            RawEncoded::Proto(id) => AnnotationValue::MethodType(ProtoId(id)),
            RawEncoded::Handle(id) => AnnotationValue::MethodHandle(MethodHandleId(id)),
            RawEncoded::String(id) => AnnotationValue::String(StringId(id)),
            RawEncoded::Type(id) => AnnotationValue::Type(TypeId(id)),
            RawEncoded::Field(id) => AnnotationValue::Field(FieldId(id)),
            RawEncoded::Enum(id) => AnnotationValue::Enum(FieldId(id)),
            RawEncoded::Array(values) => AnnotationValue::Array(values.into_iter().map(value).collect()),
            RawEncoded::Annotation(ty, elements) => AnnotationValue::Annotation(Box::new(Annotation {
                visibility: 0,
                ty: TypeId(ty),
                elements: elements.into_iter().map(|(name, v)| (StringId(name), value(v))).collect(),
            })),
            RawEncoded::Null => AnnotationValue::Null,
            RawEncoded::Boolean(v) => AnnotationValue::Boolean(v),
        }
    }
    Ok(match parse_raw_encoded(reader, 0, None)? {
        RawEncoded::Proto(id) => Encoded::Proto(ProtoId(id)),
        RawEncoded::Handle(id) => Encoded::Handle(MethodHandleId(id)),
        raw => Encoded::Value(value(raw)),
    })
}

fn annotations(
    list: &[EncodedAnnotation],
    dex: &DexFile,
    builder: &mut Builder,
) -> Vec<Annotation> {
    list.iter()
        .filter(|ann| !ann.type_name.is_empty())
        .map(|ann| {
            let mut elements: Vec<(StringId, AnnotationValue)> = ann
                .elements
                .iter()
                .map(|(name, value)| (builder.string(name), value_of(value, dex, builder)))
                .collect();
            elements.sort_by_key(|(name, _)| name.0);
            Annotation {
                visibility: ann.visibility,
                ty: builder.ty(&ann.type_name),
                elements: elements.into_boxed_slice(),
            }
        })
        .collect()
}

fn value_of(value: &DexValue, dex: &DexFile, builder: &mut Builder) -> AnnotationValue {
    match value {
        DexValue::Byte(v) => AnnotationValue::Byte(*v),
        DexValue::Short(v) => AnnotationValue::Short(*v),
        DexValue::Char(v) => AnnotationValue::Char(*v),
        DexValue::Int(v) => AnnotationValue::Int(*v),
        DexValue::Long(v) => AnnotationValue::Long(*v),
        DexValue::Float(v) => AnnotationValue::Float(*v),
        DexValue::Double(v) => AnnotationValue::Double(*v),
        DexValue::String(v) => AnnotationValue::String(builder.string(v)),
        DexValue::Type(v) => AnnotationValue::Type(builder.ty(v)),
        DexValue::Field(class, name) | DexValue::Enum(class, name) => {
            let found = dex.fields.iter().position(|field| {
                dex.type_names[field.class_idx as usize] == *class
                    && dex.strings[field.name_idx as usize] == *name
            });
            match found {
                Some(index) if matches!(value, DexValue::Enum(..)) => {
                    AnnotationValue::Enum(FieldId(index as u32))
                }
                Some(index) => AnnotationValue::Field(FieldId(index as u32)),
                None => AnnotationValue::Null,
            }
        }
        DexValue::Array(values) => AnnotationValue::Array(
            values
                .iter()
                .map(|value| value_of(value, dex, builder))
                .collect(),
        ),
        DexValue::Annotation(ann) => AnnotationValue::Annotation(Box::new(
            annotations(std::slice::from_ref(ann), dex, builder)
                .into_iter()
                .next()
                .unwrap_or(Annotation {
                    visibility: ann.visibility,
                    ty: builder.ty(&ann.type_name),
                    elements: Box::new([]),
                }),
        )),
        DexValue::MethodHandle(id) => AnnotationValue::MethodHandle(MethodHandleId(*id)),
        DexValue::MethodType(id) => AnnotationValue::MethodType(ProtoId(*id)),
        DexValue::Null => AnnotationValue::Null,
        DexValue::Boolean(v) => AnnotationValue::Boolean(*v),
    }
}

fn annotation_default(
    dex: &DexFile,
    def: &crate::ClassDef,
    method: &crate::EncodedMethod,
    builder: &mut Builder,
) -> Option<AnnotationValue> {
    let name = &dex.strings[dex.methods[method.method_idx as usize].name_idx as usize];
    def.annotations
        .iter()
        .find(|ann| ann.type_name == "Ldalvik/annotation/AnnotationDefault;")
        .and_then(|ann| ann.elements.get("value"))
        .and_then(|value| match value {
            DexValue::Annotation(defaults) => defaults.elements.get(name),
            _ => None,
        })
        .map(|value| value_of(value, dex, builder))
}

#[inline(never)]
#[doc(hidden)]
pub fn static_initials_for(
    dex: &DexFile,
    def: &crate::ClassDef,
) -> Result<Vec<(u32, AnnotationValue)>, String> {
    if let Some(program) = dex.seeded_program() {
        let class = program
            .classes
            .iter()
            .find(|class| class.ty.0 == def.class_idx)
            .ok_or("seeded IR class missing for static initials")?;
        return Ok(class
            .static_fields
            .iter()
            .filter_map(|field| Some((field.reference.0, field.initial_value.clone()?)))
            .collect());
    }
    Ok(static_initial_values(dex, def)?
        .into_iter()
        .zip(&def.static_fields)
        .filter_map(|(value, field)| Some((field.field_idx, value?)))
        .collect())
}

/// The one static-values reader: encoded array in static field
/// order, shared by class emit and class initialization.
fn static_initial_values(
    dex: &DexFile,
    def: &crate::ClassDef,
) -> Result<Vec<Option<AnnotationValue>>, String> {
    if def.static_values_off == 0 {
        return Ok(Vec::new());
    }
    let mut reader = BinaryReader::at(&dex.raw_bytes, def.static_values_off as usize);
    let count = reader.read_uleb128()? as usize;
    if count > def.static_fields.len() {
        return Err(format!(
            "DEX static values {count} exceed {} static fields",
            def.static_fields.len()
        ));
    }
    let mut values = Vec::with_capacity(count);
    for _ in 0..count {
        values.push(Some(match encoded_value(&mut reader)? {
            Encoded::Value(value) => value,
            Encoded::Handle(id) => AnnotationValue::MethodHandle(id),
            Encoded::Proto(id) => AnnotationValue::MethodType(id),
        }));
    }
    Ok(values)
}

fn emit_class(
    dex: &DexFile,
    def: &crate::ClassDef,
    builder: &mut Builder,
    with_code: bool,
) -> Result<ClassDef, String> {
    let initials = if with_code { static_initial_values(dex, def)? } else { Vec::new() };
    let fields = |list: &[crate::EncodedField],
                  initials: &[Option<AnnotationValue>],
                  builder: &mut Builder|
     -> Vec<Field> {
        list.iter()
            .enumerate()
            .map(|(i, field)| {
                let name = &dex.strings[dex.fields[field.field_idx as usize].name_idx as usize];
                Field {
                    reference: FieldId(field.field_idx),
                    access: Access(field.access_flags),
                    annotations: if with_code {
                        def.field_annotations
                            .get(name)
                            .map(|list| annotations(list, dex, builder))
                            .unwrap_or_default()
                            .into_boxed_slice()
                    } else {
                        Box::new([])
                    },
                    initial_value: initials.get(i).cloned().flatten(),
                }
            })
            .collect()
    };
    let methods = |list: &[crate::EncodedMethod],
                   builder: &mut Builder|
     -> Result<Vec<MethodDef>, String> {
        list.iter()
            .map(|method| {
                Ok(MethodDef {
                    reference: MethodId(method.method_idx),
                    access: Access(method.access_flags),
                    code: match (&method.code, with_code) {
                        (Some(code), true) => Some(Arc::new(emit_code(Some(dex), code, true, Some(builder))?)),
                        _ => None,
                    },
                    annotations: if with_code {
                        def.method_annotations
                            .get(&method.method_idx)
                            .map(|list| annotations(list, dex, builder))
                            .unwrap_or_default()
                            .into_boxed_slice()
                    } else {
                        Box::new([])
                    },
                    parameter_annotations: match (with_code, def.parameter_annotations.get(&method.method_idx)) {
                        (true, Some(lists)) => lists
                            .iter()
                            .map(|list| annotations(list, dex, builder).into_boxed_slice())
                            .collect::<Vec<_>>()
                            .into_boxed_slice(),
                        _ => empty_parameter_annotations(
                            dex.protos[dex.methods[method.method_idx as usize].proto_idx as usize]
                                .parameters
                                .len(),
                        ),
                    },
                    annotation_default: if with_code { annotation_default(dex, def, method, builder) } else { None },
                })
            })
            .collect()
    };
    Ok(ClassDef {
        ty: TypeId(def.class_idx),
        access: Access(def.access_flags),
        superclass: (def.superclass_idx != u32::MAX).then_some(TypeId(def.superclass_idx)),
        interfaces: def.interfaces.iter().map(|i| TypeId(*i as u32)).collect(),
        source_file: (def.source_file_idx != u32::MAX).then_some(StringId(def.source_file_idx)),
        static_fields: fields(&def.static_fields, &initials, builder).into_boxed_slice(),
        instance_fields: fields(&def.instance_fields, &[], builder).into_boxed_slice(),
        direct_methods: methods(&def.direct_methods, builder)?.into_boxed_slice(),
        virtual_methods: methods(&def.virtual_methods, builder)?.into_boxed_slice(),
        annotations: if with_code { annotations(&def.annotations, dex, builder).into_boxed_slice() } else { Box::new([]) },
    })
}

struct CodeBuilder<'a> {
    dex: Option<&'a DexFile>,
    code: &'a CodeItem,
    pcs: Vec<u32>,
    insn_count: u32,
    payloads: Vec<Payload>,
    register_lists: Vec<RegisterList>,
    fixups: Vec<Fixup>,
}

/// Branch targets are dex pcs until the single emit pass finishes
/// and every instruction pc is known; then they resolve to insn
/// indexes in one fixup sweep. No index pass over the stream.
#[derive(Clone, Copy)]
enum Fixup {
    Insn { insn: usize, pc: i64 },
    Switch { payload: usize, target: usize, pc: i64 },
}

impl CodeBuilder<'_> {
    fn target(&self, pc: i64) -> Result<u32, String> {
        if pc == self.code.insns.len() as i64 {
            return Ok(self.insn_count);
        }
        let stream = &self.code.insns;
        if pc < 0 || pc as usize >= stream.len() {
            return Err(format!("DEX branch target pc {pc} is not an instruction"));
        }
        match self.pcs.binary_search(&(pc as u32)) {
            Ok(id) => Ok(id as u32),
            Err(next) => {
                // Nops emit no IR instruction; a target on a nop
                // resolves to the next instruction. Prove pc is a
                // nop boundary by walking the gap after the previous
                // instruction, so a forged target into an operand
                // word still errors.
                let mut at = match next.checked_sub(1).and_then(|prev| self.pcs.get(prev)) {
                    Some(&prev) => prev as usize + insn_len(stream, prev as usize).unwrap_or(1),
                    None => 0,
                };
                while (at as i64) < pc {
                    let unit = stream[at];
                    at += if unit == 0x0100 || unit == 0x0200 || unit == 0x0300 {
                        payload_len(stream, at).unwrap_or(1)
                    } else if unit == 0 {
                        1
                    } else {
                        break;
                    };
                }
                if at as i64 == pc && stream[pc as usize] == 0 {
                    Ok(next as u32)
                } else {
                    Err(format!("DEX branch target pc {pc} is not an instruction"))
                }
            }
        }
    }

    // Register lists repeat heavily inside one method ({v0},
    // {v0, v1}, the same range); intern them per method instead
    // of one allocation per invoke. Lists per method are few,
    // so the linear scan beats a hash map.
    fn registers_slice(&mut self, regs: &[u16]) -> Result<u32, String> {
        let list = RegisterList::new(regs)?;
        if let Some(index) = self.register_lists.iter().position(|held| *held == list) {
            return Ok(index as u32);
        }
        self.register_lists.push(list);
        Ok(self.register_lists.len() as u32 - 1)
    }

    fn registers_range(&mut self, start: u16, count: u16) -> u32 {
        let list = RegisterList::range(start, count);
        if let Some(index) = self.register_lists.iter().position(|held| *held == list) {
            return index as u32;
        }
        self.register_lists.push(list);
        self.register_lists.len() as u32 - 1
    }

    fn payload(&mut self, payload: Payload) -> PayloadId {
        self.payloads.push(payload);
        PayloadId(self.payloads.len() as u32 - 1)
    }
}

fn insn(op: Op, dst: u16, src: u32, aux: u32) -> Insn {
    Insn {
        op,
        operand: operand_spec(op).0,
        dst,
        src,
        aux,
    }
}

pub fn emit_synthetic(code: &CodeItem) -> Result<Code, String> {
    emit_code(None, code, false, None)
}

pub(crate) fn debug_lines(dex: &DexFile, code: &CodeItem) -> Vec<(InsnId, u32)> {
    let stream = &code.insns;
    let mut pcs = Vec::new();
    let mut pc = 0usize;
    while pc < stream.len() {
        let unit = stream[pc];
        let len = if unit == 0x0100 || unit == 0x0200 || unit == 0x0300 {
            match payload_len(stream, pc) { Ok(len) => len, Err(_) => return Vec::new() }
        } else if unit == 0 {
            1
        } else {
            pcs.push(pc as u32);
            match insn_len(stream, pc) { Ok(len) => len, Err(_) => return Vec::new() }
        };
        pc += len;
    }
    let count = pcs.len() as u32;
    let builder = CodeBuilder {
        dex: Some(dex),
        code,
        pcs,
        insn_count: count,
        payloads: Vec::new(),
        register_lists: Vec::new(),
        fixups: Vec::new(),
    };
    emit_debug(&builder, None).lines.into_vec()
}

fn emit_code(
    dex: Option<&DexFile>,
    code: &CodeItem,
    with_debug: bool,
    builder: Option<&mut Builder>,
) -> Result<Code, String> {
    Ok(emit_code_inner(dex, code, with_debug, false, builder)?.0)
}

fn emit_code_inner(
    dex: Option<&DexFile>,
    code: &CodeItem,
    with_debug: bool,
    with_predecode: bool,
    program_builder: Option<&mut Builder>,
) -> Result<(Code, Option<Vec<dalvikvm_ir::opcode::DecodedInsn>>), String> {
    let stream = &code.insns;
    thread_local! {
        static PCS_SCRATCH: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let mut pcs = PCS_SCRATCH.with(|scratch| std::mem::take(&mut *scratch.borrow_mut()));
    pcs.reserve(stream.len() / 2);
    thread_local! {
        static FIXUP_SCRATCH: std::cell::RefCell<Vec<Fixup>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let fixups = FIXUP_SCRATCH.with(|scratch| std::mem::take(&mut *scratch.borrow_mut()));
    let mut builder = CodeBuilder {
        dex,
        code,
        pcs,
        insn_count: 0,
        payloads: Vec::new(),
        register_lists: Vec::new(),
        fixups,
    };
    // Measured insn density is 0.511 units on the sign path and
    // 0.527 on ECJ; 17/32 sits just above both, so into_boxed_slice
    // shrink and retained decoded capacity stay near exact fit
    // without a counting pre-scan. Denser methods grow once.
    let capacity = stream.len() * 17 / 32;
    let mut insns = Vec::with_capacity(capacity);
    let mut decoded = with_predecode.then(|| Vec::with_capacity(capacity));
    let mut pc = 0usize;
    while pc < stream.len() {
        let unit = stream[pc];
        if unit == 0x0100 || unit == 0x0200 || unit == 0x0300 {
            pc += payload_len(stream, pc)?;
            continue;
        }
        if unit == 0 {
            pc += 1;
            continue;
        }
        builder.pcs.push(pc as u32);
        let (insn, direct, length) = emit_insn(&mut builder, pc, insns.len(), decoded.is_some())?;
        if let Some(decoded) = &mut decoded {
            decoded.push(direct);
        }
        insns.push(insn);
        pc += length;
    }
    if pc != stream.len() {
        return Err(format!(
            "DEX code stream ends at {pc}, length {}",
            stream.len()
        ));
    }
    builder.insn_count = insns.len() as u32;
    // Iterate by copy, not take: taking would drop the scratch
    // allocation and regrow it from empty on every method.
    for fixup_index in 0..builder.fixups.len() {
        let fixup = builder.fixups[fixup_index];
        match fixup {
            Fixup::Insn { insn, pc } => {
                insns[insn].src = builder.target(pc)?;
                if let Some(decoded) = &mut decoded {
                    decoded[insn].index = insns[insn].src;
                }
            }
            Fixup::Switch { payload, target, pc } => {
                let resolved = builder.target(pc);
                match (&mut builder.payloads[payload], resolved) {
                    (Payload::PackedSwitch { targets, .. }, Ok(id))
                        if target < targets.len() =>
                    {
                        targets[target] = InsnId(id);
                    }
                    (Payload::SparseSwitch { targets, .. }, Ok(id))
                        if target < targets.len() =>
                    {
                        targets[target] = InsnId(id);
                    }
                    (slot, _) => {
                        *slot = Payload::PackedSwitch {
                            first_key: 0,
                            targets: Box::new([]),
                        };
                    }
                }
            }
        }
    }
    let mut fixups = std::mem::take(&mut builder.fixups);
    fixups.clear();
    FIXUP_SCRATCH.with(|scratch| *scratch.borrow_mut() = fixups);
    let tries = code
        .tries
        .iter()
        .map(|item| {
            let handler = code
                .handlers
                .iter()
                .find(|handler| handler.offset == item.handler_off)
                .ok_or_else(|| format!("DEX try handler offset {} missing", item.handler_off))?;
            let mut handlers: Vec<Handler> = handler
                .pairs
                .iter()
                .map(|(ty, addr)| {
                    Ok(Handler {
                        catch: Some(TypeId(*ty)),
                        target: InsnId(builder.target(*addr as i64)?),
                    })
                })
                .collect::<Result<_, String>>()?;
            if let Some(addr) = handler.catch_all_addr {
                handlers.push(Handler {
                    catch: None,
                    target: InsnId(builder.target(addr as i64)?),
                });
            }
            Ok(Try {
                start: InsnId(builder.target(item.start_addr as i64)?),
                end: InsnId(builder.target(item.start_addr as i64 + item.insn_count as i64)?),
                handlers: handlers.into_boxed_slice(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let debug = if with_debug { emit_debug(&builder, program_builder) } else { DebugInfo::default() };
    let mut pcs = std::mem::take(&mut builder.pcs);
    pcs.clear();
    PCS_SCRATCH.with(|scratch| *scratch.borrow_mut() = pcs);
    Ok((Code {
        registers: code.registers_size,
        ins: code.ins_size,
        outs: code.outs_size,
        insns: insns.into_boxed_slice(),
        payloads: builder.payloads.into(),
        register_lists: builder.register_lists.into_boxed_slice(),
        tries: tries.into(),
        debug,
    }, decoded))
}

fn payload_len(stream: &[u16], pc: usize) -> Result<usize, String> {
    let remaining = stream.len() - pc;
    let get = |i: usize| stream.get(pc + i).copied().unwrap_or(0) as usize;
    let len = match stream[pc] {
        0x0100 => 4 + get(1) * 2,
        0x0200 => 2 + get(1) * 4,
        0x0300 => {
            let width = get(1);
            let size = get(2) | (get(3) << 16);
            4 + (width.saturating_mul(size)).div_ceil(2)
        }
        _ => return Err("not a payload".to_string()),
    };
    // A malformed payload declaring more than the stream holds
    // extends to the end of the stream; emit clamps its data and
    // the interpreter falls through instead of panicking.
    Ok(len.min(remaining))
}

/// Dex instruction length in u16 units by opcode byte, the one
/// central table the index pass reads. Decoding every instruction
/// just to learn its length tripled emit work; emit decodes once.
fn insn_len(stream: &[u16], pc: usize) -> Result<usize, String> {
    Ok(match stream[pc] & 0xff {
        0x00 | 0x01 | 0x04 | 0x07 | 0x0a..=0x12 | 0x1d | 0x1e | 0x21 | 0x27 | 0x28
        | 0x7b..=0x8f | 0xb0..=0xcf => 1,
        0x02 | 0x05 | 0x08 | 0x13 | 0x15 | 0x16 | 0x19 | 0x1a | 0x1c | 0x1f | 0x20
        | 0x22 | 0x23 | 0x29 | 0x2d..=0x3d | 0x44..=0x6d | 0x90..=0xaf | 0xd0..=0xe2
        | 0xfe | 0xff => 2,
        0x03 | 0x06 | 0x09 | 0x14 | 0x17 | 0x1b | 0x24..=0x26 | 0x2a..=0x2c
        | 0x6e..=0x72 | 0x74..=0x78 | 0xfc | 0xfd => 3,
        0xfa | 0xfb => 4,
        0x18 => 5,
        op => return Err(format!("Unknown opcode: 0x{op:02x} at pc {pc}")),
    })
}

fn emit_insn(builder: &mut CodeBuilder, pc: usize, insn_idx: usize, want_decoded: bool) -> Result<(Insn, dalvikvm_ir::opcode::DecodedInsn, usize), String> {
    let dummy = dalvikvm_ir::opcode::DecodedInsn::new(dalvikvm_ir::opcode::Opcode::Nop, 0, 0, 0);
    let stream = &builder.code.insns;
    let unit = stream[pc];
    let op_byte = (unit & 0xff) as u8;
    let aa = unit >> 8;
    match op_byte {
        0xfa | 0xfb => {
            let range = op_byte == 0xfb;
            let method = stream[pc + 1] as u32;
            let regs = if range {
                (stream[pc + 2]..stream[pc + 2] + aa).collect()
            } else {
                let word = stream[pc + 2];
                [
                    word & 0xf,
                    (word >> 4) & 0xf,
                    (word >> 8) & 0xf,
                    word >> 12,
                    aa & 0xf,
                ][..(aa >> 4) as usize]
                    .to_vec()
            };
            let registers = RegisterListId(builder.registers_slice(&regs)?);
            let proto = ProtoId(stream[pc + 3] as u32);
            let aux = builder.payload(Payload::InvokePolymorphic { proto, registers });
            let decoded = if want_decoded { dalvikvm_ir::opcode::decode_dex_insn(op_byte, aa, 0, 0, 0, method, builder.register_lists[registers.0 as usize]) } else { dummy };
            return Ok((insn(Op::InvokePolymorphic, range as u16, method, aux.0), decoded, 4));
        }
        0xfc | 0xfd => {
            let range = op_byte == 0xfd;
            let site = stream[pc + 1] as u32;
            let regs = if range {
                (stream[pc + 2]..stream[pc + 2] + aa).collect()
            } else {
                let word = stream[pc + 2];
                [
                    word & 0xf,
                    (word >> 4) & 0xf,
                    (word >> 8) & 0xf,
                    word >> 12,
                    aa & 0xf,
                ][..(aa >> 4) as usize]
                    .to_vec()
            };
            let aux = builder.registers_slice(&regs)?;
            let decoded = if want_decoded { dalvikvm_ir::opcode::decode_dex_insn(op_byte, aa, 0, 0, 0, site, builder.register_lists[aux as usize]) } else { dummy };
            return Ok((insn(Op::InvokeCustom, range as u16, site, aux), decoded, 3));
        }
        0xfe | 0xff => {
            let op = if op_byte == 0xfe { Op::ConstMethodHandle } else { Op::ConstMethodType };
            let decoded = if want_decoded { dalvikvm_ir::opcode::decode_dex_insn(op_byte, aa, 0, 0, 0, stream[pc + 1] as u32, RegisterList::range(0, 0)) } else { dummy };
            return Ok((insn(op, aa, stream[pc + 1] as u32, 0), decoded, 2));
        }
        _ => {}
    }
    // Operand extraction by dex format, the one central decode:
    // va/vb/vc registers, lit literal or branch/payload offset,
    // index pool reference, and length in u16 units.
    let a = aa & 0xf;
    let b = aa >> 4;
    let unit1 = stream.get(pc + 1).copied().unwrap_or(0);
    let unit2 = stream.get(pc + 2).copied().unwrap_or(0);
    let (va, vb, vc, lit, index, length) = match op_byte {
        0x00 | 0x0e => (0, 0, 0, 0, 0, 1),
        0x01 | 0x04 | 0x07 | 0x21 | 0x7b..=0x8f | 0xb0..=0xcf => (a, b, 0, 0, 0, 1),
        0x02 | 0x05 | 0x08 => (aa, unit1, 0, 0, 0, 2),
        0x03 | 0x06 | 0x09 => (unit1, unit2, 0, 0, 0, 3),
        0x0a..=0x11 | 0x1d | 0x1e | 0x27 => (aa, 0, 0, 0, 0, 1),
        0x12 => (a, 0, 0, ((b as i32) << 28 >> 28) as i64, 0, 1),
        0x13 | 0x16 => (aa, 0, 0, unit1 as i16 as i64, 0, 2),
        0x14 | 0x17 => (aa, 0, 0, (unit1 as u32 | (unit2 as u32) << 16) as i32 as i64, 0, 3),
        0x15 => (aa, 0, 0, ((unit1 as u32) << 16) as i32 as i64, 0, 2),
        0x18 => {
            let unit3 = stream.get(pc + 3).copied().unwrap_or(0) as u64;
            let unit4 = stream.get(pc + 4).copied().unwrap_or(0) as u64;
            let lit = (unit1 as u64 | (unit2 as u64) << 16 | unit3 << 32 | unit4 << 48) as i64;
            (aa, 0, 0, lit, 0, 5)
        }
        0x19 => (aa, 0, 0, ((unit1 as u64) << 48) as i64, 0, 2),
        0x1a | 0x1c | 0x1f | 0x22 | 0x60..=0x6d => (aa, 0, 0, 0, unit1 as u32, 2),
        0x1b => (aa, 0, 0, 0, unit1 as u32 | (unit2 as u32) << 16, 3),
        0x20 | 0x23 | 0x52..=0x5f => (a, b, 0, 0, unit1 as u32, 2),
        0x24 | 0x25 | 0x6e..=0x72 | 0x74..=0x78 => (aa, unit2, 0, 0, unit1 as u32, 3),
        0x26 | 0x2b | 0x2c => (aa, 0, 0, (unit1 as u32 | (unit2 as u32) << 16) as i32 as i64, 0, 3),
        0x28 => (0, 0, 0, aa as u8 as i8 as i64, 0, 1),
        0x29 => (0, 0, 0, unit1 as i16 as i64, 0, 2),
        0x2a => (0, 0, 0, (unit1 as u32 | (unit2 as u32) << 16) as i32 as i64, 0, 3),
        0x2d..=0x31 | 0x44..=0x51 | 0x90..=0xaf => (aa, unit1 & 0xff, unit1 >> 8, 0, 0, 2),
        0x32..=0x37 => (a, b, 0, unit1 as i16 as i64, 0, 2),
        0x38..=0x3d => (aa, 0, 0, unit1 as i16 as i64, 0, 2),
        0xd0..=0xd7 => (a, b, 0, unit1 as i16 as i64, 0, 2),
        0xd8..=0xe2 => (aa, unit1 & 0xff, 0, (unit1 >> 8) as u8 as i8 as i64, 0, 2),
        _ => return Err(format!("Unknown opcode: 0x{op_byte:02x} at pc {pc}")),
    };
    let sub_reg = |sub: u32, reg: u16| sub | ((reg as u32) << 16);
    let branch = |builder: &mut CodeBuilder, sub: u32, first: u16, second: u16| -> Insn {
        builder.fixups.push(Fixup::Insn {
            insn: insn_idx,
            pc: pc as i64 + lit,
        });
        insn(Op::Branch, first, 0, sub_reg(sub, second))
    };
    let invoke = |builder: &mut CodeBuilder, kind: InvokeKind, range: bool| -> Result<Insn, String> {
        let aux = if range {
            builder.registers_range(vb, va)
        } else {
            let regs = [vb & 0xf, (vb >> 4) & 0xf, (vb >> 8) & 0xf, vb >> 12, a];
            builder.registers_slice(&regs[..b as usize])?
        };
        Ok(insn(
            Op::Invoke,
            kind as u16 | if range { INVOKE_RANGE_BIT } else { 0 },
            index,
            aux,
        ))
    };
    let insn = match op_byte {
        0x00 => insn(Op::Nop, 0, 0, 0),
        0x01..=0x09 => insn(Op::Move, va, vb as u32, ((op_byte - 1) / 3) as u32),
        0x0a..=0x0c => insn(Op::MoveResult, va, 0, (op_byte - 0x0a) as u32),
        0x0d => insn(Op::MoveException, va, 0, Width::Object as u32),
        0x0e => insn(Op::Return, 0, 0, ReturnKind::Void as u32),
        0x0f..=0x11 => insn(Op::Return, va, 0, (op_byte - 0x0f) as u32),
        0x12..=0x15 => insn(Op::Const, va, lit as i32 as u32, ConstKind::I32 as u32),
        0x16..=0x19 => {
            let aux = builder.payload(Payload::WideConst(lit));
            Insn {
                op: Op::Const,
                operand: Operand::Lit64,
                dst: va,
                src: 0,
                aux: aux.0,
            }
        }
        0x1a | 0x1b => insn(Op::ConstString, va, index, 0),
        0x1c => insn(Op::ConstClass, va, index, 0),
        0x1d | 0x1e => insn(Op::Monitor, 0, va as u32, (op_byte - 0x1d) as u32),
        0x1f => insn(Op::CheckCast, va, index, Width::Object as u32),
        0x20 => insn(Op::InstanceOf, va, index, vb as u32),
        0x21 => insn(Op::ArrayLength, va, vb as u32, 0),
        0x22 => insn(Op::NewInstance, va, index, 0),
        0x23 => insn(Op::NewArray, va, index, vb as u32),
        0x24 | 0x25 => {
            let aux = if op_byte == 0x25 {
                builder.registers_range(vb, va)
            } else {
                let regs = [vb & 0xf, (vb >> 4) & 0xf, (vb >> 8) & 0xf, vb >> 12, a];
                builder.registers_slice(&regs[..b as usize])?
            };
            insn(Op::FilledNewArray, (op_byte == 0x25) as u16, index, aux)
        }
        0x26 | 0x2b | 0x2c => {
            let payload = emit_payload(builder, pc, lit, op_byte == 0x26);
            let aux = builder.payload(payload);
            insn(
                if op_byte == 0x26 {
                    Op::FillArrayData
                } else {
                    Op::Switch
                },
                va,
                aux.0,
                0,
            )
        }
        0x27 => insn(Op::Throw, 0, va as u32, 0),
        0x28..=0x2a => {
            builder.fixups.push(Fixup::Insn {
                insn: insn_idx,
                pc: pc as i64 + lit,
            });
            insn(Op::Goto, 0, 0, 0)
        }
        0x2d..=0x31 => {
            let sub = [1, 2, 3, 4, 0][(op_byte - 0x2d) as usize];
            insn(Op::Compare, va, vb as u32, sub_reg(sub, vc))
        }
        0x32..=0x37 => branch(builder, (op_byte - 0x32) as u32, va, vb),
        0x38..=0x3d => branch(builder, (op_byte - 0x38 + 6) as u32, va, 0),
        0x44..=0x4a => insn(
            Op::ArrayGet,
            va,
            vb as u32,
            sub_reg((op_byte - 0x44) as u32, vc),
        ),
        0x4b..=0x51 => insn(
            Op::ArrayPut,
            va,
            vb as u32,
            sub_reg((op_byte - 0x4b) as u32, vc),
        ),
        0x52..=0x58 => insn(
            Op::InstanceGet,
            va,
            index,
            sub_reg((op_byte - 0x52) as u32, vb),
        ),
        0x59..=0x5f => insn(
            Op::InstancePut,
            va,
            index,
            sub_reg((op_byte - 0x59) as u32, vb),
        ),
        0x60..=0x66 => insn(Op::StaticGet, va, index, (op_byte - 0x60) as u32),
        0x67..=0x6d => insn(Op::StaticPut, va, index, (op_byte - 0x67) as u32),
        0x6e..=0x72 => invoke(
            builder,
            [
                InvokeKind::Virtual,
                InvokeKind::Super,
                InvokeKind::Direct,
                InvokeKind::Static,
                InvokeKind::Interface,
            ][(op_byte - 0x6e) as usize],
            false,
        )?,
        0x74..=0x78 => invoke(
            builder,
            [
                InvokeKind::Virtual,
                InvokeKind::Super,
                InvokeKind::Direct,
                InvokeKind::Static,
                InvokeKind::Interface,
            ][(op_byte - 0x74) as usize],
            true,
        )?,
        0x7b..=0x8f => insn(Op::Unary, va, vb as u32, (op_byte - 0x7b) as u32),
        0x90..=0xaf => insn(
            Op::Binary,
            va,
            vb as u32,
            sub_reg((op_byte - 0x90) as u32, vc),
        ),
        0xb0..=0xcf => insn(
            Op::Binary,
            va,
            va as u32,
            sub_reg((op_byte - 0xb0) as u32, vb),
        ),
        0xd0..=0xd7 => insn(
            Op::BinaryLit,
            va,
            lit as i32 as u32,
            sub_reg((op_byte - 0xd0) as u32, vb),
        ),
        0xd8..=0xe2 => insn(
            Op::BinaryLit,
            va,
            lit as i32 as u32,
            sub_reg((op_byte - 0xd8 + 8) as u32, vb),
        ),
        _ => {
            return Err(format!(
                "DEX opcode {op_byte:#04x} at pc {pc} has no IR form"
            ));
        }
    };
    let decoded = if want_decoded {
        let regs = match op_byte {
            0x24 | 0x25 | 0x6e..=0x72 | 0x74..=0x78 => builder.register_lists[insn.aux as usize],
            _ => RegisterList::range(0, 0),
        };
        dalvikvm_ir::opcode::decode_dex_insn(op_byte, va, vb, vc, lit, insn.src, regs)
    } else {
        dummy
    };
    Ok((insn, decoded, length))
}

fn emit_payload(builder: &mut CodeBuilder, pc: usize, offset: i64, fill: bool) -> Payload {
    let empty = || {
        if fill {
            Payload::FillArray {
                element_width: 0,
                size: 0,
                data: Box::new([]),
            }
        } else {
            Payload::PackedSwitch {
                first_key: 0,
                targets: Box::new([]),
            }
        }
    };
    let stream = &builder.code.insns;
    let at = pc as i64 + offset;
    if at < 0 || at as usize >= stream.len() {
        return empty();
    }
    let at = at as usize;
    let word = |i: usize| stream.get(at + i).copied().map(|w| w as u32);
    let i32_at = |i: usize| -> Option<i32> {
        Some((word(i)? | (word(i + 1)? << 16)) as i32)
    };
    match stream[at] {
        0x0100 if !fill => {
            let Some(size) = word(1).map(|w| w as usize) else { return empty() };
            let mut targets = Vec::with_capacity(size.min(stream.len()));
            for i in 0..size {
                let Some(offset) = i32_at(4 + i * 2) else { return empty() };
                builder.fixups.push(Fixup::Switch {
                    payload: builder.payloads.len(),
                    target: i,
                    pc: pc as i64 + offset as i64,
                });
                targets.push(InsnId(0));
            }
            let Some(first_key) = i32_at(2) else { return empty() };
            Payload::PackedSwitch {
                first_key,
                targets: targets.into_boxed_slice(),
            }
        }
        0x0200 if !fill => {
            let Some(size) = word(1).map(|w| w as usize) else { return empty() };
            let mut keys = Vec::with_capacity(size.min(stream.len()));
            let mut targets = Vec::with_capacity(size.min(stream.len()));
            for i in 0..size {
                let (Some(key), Some(offset)) =
                    (i32_at(2 + i * 2), i32_at(2 + size * 2 + i * 2))
                else {
                    return empty();
                };
                builder.fixups.push(Fixup::Switch {
                    payload: builder.payloads.len(),
                    target: i,
                    pc: pc as i64 + offset as i64,
                });
                keys.push(key);
                targets.push(InsnId(0));
            }
            Payload::SparseSwitch {
                keys: keys.into_boxed_slice(),
                targets: targets.into_boxed_slice(),
            }
        }
        0x0300 if fill => {
            let (Some(width), Some(size)) = (word(1), word(2).zip(word(3)).map(|(lo, hi)| lo | hi << 16))
            else {
                return empty();
            };
            let available = stream.len().saturating_sub(at + 4) * 2;
            let byte_len = (width as usize).saturating_mul(size as usize).min(available);
            let mut data = Vec::with_capacity(byte_len);
            data.extend(stream[at + 4..].iter().flat_map(|unit| unit.to_le_bytes()).take(byte_len));
            Payload::FillArray {
                element_width: width as u8,
                size,
                data: data.into_boxed_slice(),
            }
        }
        _ => empty(),
    }
}

fn emit_debug(builder: &CodeBuilder, mut program_builder: Option<&mut Builder>) -> DebugInfo {
    let Some(dex) = builder.dex else {
        return DebugInfo::default();
    };
    let offset = builder.code.debug_info_off as usize;
    if offset == 0 || offset >= dex.raw_bytes.len() {
        return DebugInfo::default();
    }
    let mut reader = BinaryReader::at(&dex.raw_bytes, offset);
    let parsed = (|| -> Result<DebugInfo, String> {
        let mut line = reader.read_uleb128()?;
        let params = reader.read_uleb128()?;
        let mut parameter_names = Vec::with_capacity(params as usize);
        for _ in 0..params {
            parameter_names.push(
                reader.read_uleb128()?.checked_sub(1).and_then(|index| {
                    let name = dex.strings.get(index as usize)?;
                    Some(match &mut program_builder {
                        Some(builder) => builder.string(name),
                        None => StringId(index),
                    })
                }),
            );
        }
        let mut prologue_end = None;
        let mut epilogue_begin = None;
        let mut pc: i64 = 0;
        let mut lines = Vec::new();
        let mut locals: Vec<Local> = Vec::new();
        let mut prologue = None;
        let mut epilogue = None;
        let mut open: HashMap<u16, usize> = HashMap::new();
        let record = |lines: &mut Vec<(InsnId, u32)>, pc: i64, line: u32| {
            if let Ok(id) = builder.target(pc)
                && lines.last() != Some(&(InsnId(id), line))
            {
                lines.push((InsnId(id), line));
            }
        };
        loop {
            let op = reader.read_u8()?;
            match op {
                0x00 => break,
                0x01 => pc += reader.read_uleb128()? as i64,
                0x02 => {
                    line = (line as i32 + reader.read_sleb128()?) as u32;
                    record(&mut lines, pc, line);
                }
                0x03 | 0x04 => {
                    let register = reader.read_uleb128()? as u16;
                    let name = reader.read_uleb128()?;
                    let ty = reader.read_uleb128()?;
                    let signature = if op == 0x04 {
                        Some(reader.read_uleb128()?)
                    } else {
                        None
                    };
                    // Debug name/type are uleb128p1 pool indexes.
                    // Full emit interns through the program builder
                    // so duplicate pool values collapse to one id;
                    // lazy emit has no builder and ids stay
                    // positional over the seeded program tables.
                    let string = |builder: &mut Option<&mut Builder>, value: u32| -> Option<StringId> {
                        let index = value.checked_sub(1)?;
                        let text = dex.strings.get(index as usize)?;
                        Some(match builder {
                            Some(builder) => builder.string(text),
                            None => StringId(index),
                        })
                    };
                    let name = string(&mut program_builder, name);
                    let ty = ty.checked_sub(1).and_then(|index| {
                        let descriptor = dex.type_names.get(index as usize)?;
                        Some(match &mut program_builder {
                            Some(builder) => builder.ty(descriptor),
                            None => TypeId(index),
                        })
                    });
                    let signature = signature.and_then(|value| string(&mut program_builder, value));
                    open.insert(register, locals.len());
                    locals.push(Local {
                        name,
                        ty,
                        signature,
                        start: InsnId(builder.target(pc).unwrap_or(0)),
                        end: InsnId(builder.insn_count),
                        register,
                    });
                }
                0x05 | 0x06 => {
                    let register = reader.read_uleb128()? as u16;
                    if op == 0x05 {
                        if let Some(index) = open.remove(&register) {
                            locals[index].end =
                                InsnId(builder.target(pc).unwrap_or(builder.insn_count));
                        }
                    } else if let Some(index) = open.get(&register).copied() {
                        let mut local = locals[index].clone();
                        local.start = InsnId(builder.target(pc).unwrap_or(0));
                        local.end = InsnId(builder.insn_count);
                        open.insert(register, locals.len());
                        locals.push(local);
                    }
                }
                0x07 => {
                    prologue = builder.target(pc).ok().map(InsnId);
                    prologue_end = Some(InsnId(
                        builder.target(pc).unwrap_or(builder.insn_count),
                    ));
                }
                0x08 => {
                    epilogue = builder.target(pc).ok().map(InsnId);
                    epilogue_begin = Some(InsnId(
                        builder.target(pc).unwrap_or(builder.insn_count),
                    ));
                }
                0x09 => {
                    let _ = reader.read_uleb128()?;
                }
                special => {
                    let adjusted = (special - 0x0a) as i64;
                    pc += adjusted / 15;
                    line = (line as i32 + (adjusted % 15) as i32 - 4) as u32;
                    record(&mut lines, pc, line);
                }
            }
        }
        Ok(DebugInfo {
            lines: lines.into_boxed_slice(),
            locals: locals.into_boxed_slice(),
            prologue,
            epilogue,
            parameter_names: parameter_names.into_boxed_slice(),
            prologue_end,
            epilogue_begin,
        })
    })();
    parsed.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_dex_decode_matches_ir_decode() {
        let mut stream: Vec<u16> = vec![
            0x0500, 0x2101, 0x0002, 3, 2, 0x0003, 1, 2, 0x2104, 0x2107,
            0x010a, 0x010b, 0x010c, 0x010d, 0x000e, 0x010f, 0x0110, 0x0111,
            0xf112, 0x0113, 0xffff, 0x0114, 0xffff, 0xffff, 0x0115, 0x8000,
            0x0116, 0xffff, 0x0117, 0xffff, 0xffff, 0x0118, 1, 2, 3, 4,
            0x0119, 0x8000, 0x011a, 5, 0x011b, 5, 0, 0x011c, 6,
            0x011d, 0x011e, 0x011f, 6, 0x2120, 6, 0x2121, 0x0122, 6, 0x2123, 6,
            0x2024, 6, 0x0021, 0x0225, 6, 3, 0x0127,
            0x0128, 0x0029, 2, 0x002a, 3, 0,
            0x012d, 0x0302, 0x0131, 0x0302, 0x2132, 2, 0x0138, 2,
            0x0144, 0x0302, 0x014b, 0x0302, 0x2152, 7, 0x2159, 7,
            0x0160, 7, 0x0167, 7,
            0x206e, 8, 0x0021, 0x2072, 8, 0x0021, 0x0277, 8, 3,
            0x217b, 0x0190, 0x0302, 0x21b0, 0x21d0, 0xfffb, 0x01d8, 0xfb02,
            0x20fa, 9, 0x0021, 0, 0x02fb, 9, 3, 0,
            0x20fc, 10, 0x0021, 0x02fd, 10, 3, 0x01fe, 11, 0x01ff, 12,
        ];
        // Fill-array and both switches point at payloads after a
        // goto over them; switch targets point at the final return.
        let fill_pc = stream.len();
        stream.extend([0x0126, 0]);
        let packed_pc = stream.len();
        stream.extend([0x012b, 0, 0, 0]);
        let sparse_pc = stream.len();
        stream.extend([0x012c, 0, 0, 0]);
        let goto_pc = stream.len();
        stream.extend([0x0029, 0]);
        let fill_at = stream.len();
        stream.extend([0x0300, 1, 2, 0, 0x0201]);
        let packed_at = stream.len();
        stream.extend([0x0100, 1, 7, 0, 0, 0]);
        let sparse_at = stream.len();
        stream.extend([0x0200, 1, 9, 0, 0, 0]);
        let return_pc = stream.len();
        stream.push(0x000e);
        stream[fill_pc + 1] = (fill_at - fill_pc) as u16;
        let packed_off = (packed_at - packed_pc) as u32;
        stream[packed_pc + 1] = packed_off as u16;
        stream[packed_pc + 2] = (packed_off >> 16) as u16;
        let sparse_off = (sparse_at - sparse_pc) as u32;
        stream[sparse_pc + 1] = sparse_off as u16;
        stream[sparse_pc + 2] = (sparse_off >> 16) as u16;
        stream[goto_pc + 1] = (return_pc - goto_pc) as u16;
        let packed_target = (return_pc - packed_pc) as u32;
        stream[packed_at + 4] = packed_target as u16;
        stream[packed_at + 5] = (packed_target >> 16) as u16;
        let sparse_target = (return_pc - sparse_pc) as u32;
        stream[sparse_at + 4] = sparse_target as u16;
        stream[sparse_at + 5] = (sparse_target >> 16) as u16;

        let item = CodeItem::new(8, 0, 2, stream);
        let (code, decoded) = emit_code_inner(None, &item, false, true, None).unwrap();
        let decoded = decoded.unwrap();
        assert_eq!(decoded.len(), code.insns.len());
        assert!(decoded.len() > 60);
        for (direct, insn) in decoded.iter().zip(code.insns.iter()) {
            let via_ir = dalvikvm_ir::opcode::decode_ir_insn(insn, &code.payloads, &code.register_lists);
            let fields = |d: &dalvikvm_ir::opcode::DecodedInsn| (d.opcode, d.arg_count, d.result_kind, d.va, d.vb, d.vc, d.result_reg, d.index, d.literal);
            assert_eq!(fields(direct), fields(&via_ir), "insn {insn:?}");
        }
    }

    fn metadata_dex() -> Vec<u8> {
        fn u32_at(bytes: &mut [u8], offset: usize, value: u32) {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        fn u16_at(bytes: &mut [u8], offset: usize, value: u16) {
            bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }
        let strings = [
            "LMeta;", "Ljava/lang/Object;", "LMark;",
            "Ldalvik/annotation/AnnotationDefault;", "I",
            "Ljava/lang/String;", "count", "label", "value", "work",
            "hi", "II",
        ];
        let mut bytes = vec![0u8; 4096];
        bytes[0..8].copy_from_slice(b"dex\n035\0");
        // Layout: header, string ids, type ids, proto ids, field ids,
        // method ids, class def, then data sections appended by cursor.
        let string_ids = 112;
        let type_ids = string_ids + strings.len() * 4;
        let proto_ids = type_ids + 6 * 4;
        let field_ids = proto_ids + 2 * 12;
        let method_ids = field_ids + 2 * 8;
        let class_def = method_ids + 2 * 8;
        let mut cursor = class_def + 32;
        let mut string_offsets = Vec::new();
        for string in strings {
            string_offsets.push(cursor);
            bytes[cursor] = string.len() as u8;
            bytes[cursor + 1..cursor + 1 + string.len()].copy_from_slice(string.as_bytes());
            cursor += string.len() + 2;
        }
        for (i, offset) in string_offsets.iter().enumerate() {
            u32_at(&mut bytes, string_ids + i * 4, *offset as u32);
        }
        for (i, string) in [0, 1, 2, 3, 4, 5].iter().enumerate() {
            u32_at(&mut bytes, type_ids + i * 4, *string);
        }
        let params = cursor;
        u32_at(&mut bytes, cursor, 1);
        u16_at(&mut bytes, cursor + 4, 4);
        cursor += 8;
        // Proto 0: ()I, proto 1: (I)I.
        u32_at(&mut bytes, proto_ids, 4);
        u32_at(&mut bytes, proto_ids + 4, 4);
        u32_at(&mut bytes, proto_ids + 12, 11);
        u32_at(&mut bytes, proto_ids + 16, 4);
        u32_at(&mut bytes, proto_ids + 20, params as u32);
        // Fields count:I and label:String on LMeta;.
        u16_at(&mut bytes, field_ids, 0);
        u16_at(&mut bytes, field_ids + 2, 4);
        u32_at(&mut bytes, field_ids + 4, 6);
        u16_at(&mut bytes, field_ids + 8, 0);
        u16_at(&mut bytes, field_ids + 10, 5);
        u32_at(&mut bytes, field_ids + 12, 7);
        // Methods value()I and work(I)I on LMeta;.
        u16_at(&mut bytes, method_ids, 0);
        u16_at(&mut bytes, method_ids + 2, 0);
        u32_at(&mut bytes, method_ids + 4, 8);
        u16_at(&mut bytes, method_ids + 8, 0);
        u16_at(&mut bytes, method_ids + 10, 1);
        u32_at(&mut bytes, method_ids + 12, 9);
        // Debug info: one parameter named count, prologue, epilogue.
        let debug = cursor;
        bytes[cursor..cursor + 8].copy_from_slice(&[1, 1, 7, 0x07, 0x01, 0x01, 0x08, 0x00]);
        cursor += 8;
        // Code: const/4 v0, 0; return v0.
        let code = cursor;
        u16_at(&mut bytes, cursor, 2);
        u16_at(&mut bytes, cursor + 2, 1);
        u32_at(&mut bytes, cursor + 8, debug as u32);
        u32_at(&mut bytes, cursor + 12, 2);
        u16_at(&mut bytes, cursor + 16, 0x0012);
        u16_at(&mut bytes, cursor + 18, 0x000f);
        cursor += 20;
        // Class data: 2 static fields, 2 direct methods.
        let class_data = cursor;
        bytes[cursor..cursor + 4].copy_from_slice(&[2, 0, 2, 0]);
        bytes[cursor + 4..cursor + 8].copy_from_slice(&[0, 0x19, 1, 0x19]);
        // Direct methods: value (diff 0, abstract, no code), then
        // work (diff 1, public static, code offset uleb128).
        let methods_at = class_data + 8;
        bytes[methods_at..methods_at + 4].copy_from_slice(&[0, 0x81, 0x08, 0]);
        bytes[methods_at + 4] = 1;
        bytes[methods_at + 5] = 0x09;
        let mut tail = methods_at + 6;
        let mut offset = code;
        loop {
            bytes[tail] = (offset & 0x7f) as u8;
            offset >>= 7;
            tail += 1;
            if offset == 0 {
                break;
            }
            bytes[tail - 1] |= 0x80;
        }
        cursor = tail;
        // Static values: int 42, string hi.
        let static_values = cursor;
        bytes[cursor..cursor + 5].copy_from_slice(&[2, 0x04, 42, 0x17, 10]);
        cursor += 5;
        // Parameter annotation item @LMark; and its set and ref list.
        let param_item = cursor;
        bytes[cursor..cursor + 3].copy_from_slice(&[1, 2, 0]);
        cursor += 3;
        let param_set = cursor;
        u32_at(&mut bytes, cursor, 1);
        u32_at(&mut bytes, cursor + 4, param_item as u32);
        cursor += 8;
        let param_refs = cursor;
        u32_at(&mut bytes, cursor, 1);
        u32_at(&mut bytes, cursor + 4, param_set as u32);
        cursor += 8;
        // Class annotation @AnnotationDefault(value=@LMeta;(value=7)).
        let class_item = cursor;
        bytes[cursor..cursor + 9]
            .copy_from_slice(&[2, 3, 1, 8, 0x1d, 0, 1, 8, 0x04]);
        bytes[cursor + 9] = 7;
        cursor += 10;
        let class_set = cursor;
        u32_at(&mut bytes, cursor, 1);
        u32_at(&mut bytes, cursor + 4, class_item as u32);
        cursor += 8;
        // Annotations directory: class set, no field or method sets,
        // one parameter entry for method 1.
        let directory = cursor;
        u32_at(&mut bytes, cursor, class_set as u32);
        u32_at(&mut bytes, cursor + 12, 1);
        u32_at(&mut bytes, cursor + 16, 1);
        u32_at(&mut bytes, cursor + 20, param_refs as u32);
        cursor += 24;
        // Class def.
        u32_at(&mut bytes, class_def, 0);
        u32_at(&mut bytes, class_def + 4, 0x601);
        u32_at(&mut bytes, class_def + 8, 1);
        u32_at(&mut bytes, class_def + 16, u32::MAX);
        u32_at(&mut bytes, class_def + 20, directory as u32);
        u32_at(&mut bytes, class_def + 24, class_data as u32);
        u32_at(&mut bytes, class_def + 28, static_values as u32);
        // Header.
        u32_at(&mut bytes, 32, cursor as u32);
        u32_at(&mut bytes, 36, 112);
        u32_at(&mut bytes, 40, 0x1234_5678);
        u32_at(&mut bytes, 56, strings.len() as u32);
        u32_at(&mut bytes, 60, string_ids as u32);
        u32_at(&mut bytes, 64, 6);
        u32_at(&mut bytes, 68, type_ids as u32);
        u32_at(&mut bytes, 72, 2);
        u32_at(&mut bytes, 76, proto_ids as u32);
        u32_at(&mut bytes, 80, 2);
        u32_at(&mut bytes, 84, field_ids as u32);
        u32_at(&mut bytes, 88, 2);
        u32_at(&mut bytes, 92, method_ids as u32);
        u32_at(&mut bytes, 96, 1);
        u32_at(&mut bytes, 100, class_def as u32);
        bytes.truncate(cursor);
        let checksum = crate::adler32(&bytes[12..]);
        u32_at(&mut bytes, 8, checksum);
        bytes
    }

    #[test]
    fn metadata_survives_dex_to_ir() {
        let dex = DexFile::parse(&metadata_dex()).unwrap();
        let program = emit(&dex).unwrap();
        let class = &program.classes[0];
        assert_eq!(
            class.static_fields[0].initial_value,
            Some(AnnotationValue::Int(42))
        );
        assert!(matches!(
            class.static_fields[1].initial_value,
            Some(AnnotationValue::String(id)) if &*program.strings[id.index()] == "hi"
        ));
        let value = &class.direct_methods[0];
        assert_eq!(value.annotation_default, Some(AnnotationValue::Int(7)));
        assert!(value.parameter_annotations.is_empty());
        let work = &class.direct_methods[1];
        assert_eq!(work.parameter_annotations.len(), 1);
        assert_eq!(work.parameter_annotations[0].len(), 1);
        let mark = work.parameter_annotations[0][0].ty;
        assert_eq!(
            &*program.strings[program.types[mark.index()].index()],
            "LMark;"
        );
        let debug = &work.code.as_ref().unwrap().debug;
        assert_eq!(debug.parameter_names.len(), 1);
        let name = debug.parameter_names[0].unwrap();
        assert_eq!(&*program.strings[name.index()], "count");
        assert_eq!(debug.prologue_end, Some(InsnId(0)));
        assert_eq!(debug.epilogue_begin, Some(InsnId(1)));
    }

    #[test]
    fn every_fixture_dex_emits_valid_ir() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|ext| ext == "dex"))
            .collect();
        files.sort();
        assert!(files.len() > 100, "fixture count {}", files.len());
        let (mut classes, mut insns) = (0usize, 0usize);
        for path in &files {
            let bytes = std::fs::read(path).unwrap();
            let dex = DexFile::parse(&bytes).unwrap();
            let program = emit(&dex).unwrap_or_else(|err| panic!("{}: {err}", path.display()));
            assert_eq!(
                program.classes.len(),
                dex.class_defs.len(),
                "{}",
                path.display()
            );
            classes += program.classes.len();
            for class in &program.classes {
                for method in class.direct_methods.iter().chain(&class.virtual_methods) {
                    if let Some(code) = &method.code {
                        insns += code.insns.len();
                    }
                }
            }
        }
        assert!(
            classes > 100 && insns > 1000,
            "{classes} classes {insns} insns"
        );
    }

    #[test]
    fn debug_local_ids_are_interned_not_pool_indexes() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|ext| ext == "dex"))
            .collect();
        files.sort();
        let bytes = std::fs::read(&files[0]).unwrap();
        let mut dex = DexFile::parse(&bytes).unwrap();
        let name_pool = dex
            .strings
            .iter()
            .position(|value| value == "main")
            .unwrap();
        let ty_pool = dex
            .type_names
            .iter()
            .position(|value| value.starts_with('L'))
            .unwrap();
        assert!(name_pool > 0 && ty_pool > 0);
        let uleb = |mut value: u32| {
            let mut out = Vec::new();
            loop {
                let byte = (value & 0x7f) as u8;
                value >>= 7;
                out.push(if value == 0 { byte } else { byte | 0x80 });
                if value == 0 {
                    break;
                }
            }
            out
        };
        let mut debug = vec![1, 0, 0x04, 0];
        debug.extend(uleb(name_pool as u32 + 1));
        debug.extend(uleb(ty_pool as u32 + 1));
        debug.extend(uleb(name_pool as u32 + 1));
        debug.push(0);
        let offset = dex.raw_bytes.len() as u32;
        std::sync::Arc::make_mut(&mut dex.raw_bytes).extend(debug);
        let code = dex
            .class_defs
            .iter_mut()
            .flat_map(|class| {
                class
                    .direct_methods
                    .iter_mut()
                    .chain(&mut class.virtual_methods)
            })
            .find_map(|method| method.code.as_mut())
            .unwrap();
        std::sync::Arc::make_mut(code).debug_info_off = offset;
        let local_of = |program: &Program| {
            program
                .classes
                .iter()
                .flat_map(|class| class.direct_methods.iter().chain(&class.virtual_methods))
                .filter_map(|method| method.code.as_ref())
                .flat_map(|code| code.debug.locals.iter())
                .find(|local| local.name.is_some() && local.ty.is_some())
                .unwrap()
                .clone()
        };
        let program = emit(&dex).unwrap();
        let local = local_of(&program);
        assert_eq!(&*program.strings[local.name.unwrap().index()], "main");
        assert_eq!(
            &*program.strings[program.types[local.ty.unwrap().index()].index()],
            dex.type_names[ty_pool].as_str()
        );
        assert_eq!(&*program.strings[local.signature.unwrap().index()], "main");
        // Positional ids keep every pool reference exact, so a
        // forged duplicate pool entry stays in the program tables
        // and validate rejects it visibly instead of collapsing
        // tables and shifting references.
        dex.strings.insert(0, dex.strings[0].clone());
        dex.type_names.insert(0, dex.type_names[0].clone());
        dex.types.insert(0, dex.types[0]);
        let err = emit(&dex).unwrap_err();
        assert!(err.contains("duplicate"), "{err}");
    }

    #[test]
    fn nop_emits_no_ir_and_branch_to_nop_resolves_next() {
        // nop; goto +2 (to the nop); nop; return-void
        let code = CodeItem::new(1, 0, 0, vec![0x0000, 0x0228, 0x0000, 0x000e]);
        let ir = emit_synthetic(&code).unwrap();
        assert_eq!(ir.insns.len(), 2);
        assert!(ir.insns.iter().all(|insn| insn.op != Op::Nop));
        assert_eq!(ir.insns[0].op, Op::Goto);
        assert_eq!(ir.insns[0].src, 1);
        assert_eq!(ir.insns[1].op, Op::Return);
        // goto +2 into a const/16 operand word is forged, not a nop.
        let forged = CodeItem::new(1, 0, 0, vec![0x0228, 0x0013, 0x0000, 0x000e]);
        assert!(emit_synthetic(&forged).is_err());
    }
    #[test]
    fn dex_parameter_annotations_emit_aligned() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures");
        let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().filter_map(|entry| entry.ok().map(|entry| entry.path())).filter(|path| path.extension().is_some_and(|ext| ext == "dex")).collect();
        files.sort();
        let mut found = None;
        for path in &files {
            let mut dex = DexFile::parse(&std::fs::read(path).unwrap()).unwrap();
            let target = dex.class_defs.iter().enumerate().find_map(|(class, def)| {
                def.direct_methods.iter().chain(&def.virtual_methods).enumerate().find_map(|(pos, method)| {
                    let parameters = dex.protos[dex.methods[method.method_idx as usize].proto_idx as usize].parameters.len();
                    (parameters >= 2).then_some((class, pos, method.method_idx, parameters, pos < def.direct_methods.len()))
                })
            });
            if let Some((class, pos, method_idx, parameters, direct)) = target {
                let ann = |visibility| EncodedAnnotation { visibility, type_name: "Ljava/lang/Deprecated;".to_string(), elements: HashMap::new() };
                let mut list = vec![vec![ann(1)], vec![ann(2)]];
                list.resize_with(parameters, Vec::new);
                dex.class_defs[class].parameter_annotations.insert(method_idx, list);
                found = Some((dex, class, pos, parameters, direct));
                break;
            }
        }
        let (dex, class, pos, parameters, direct) = found.expect("fixture method with two parameters");
        let program = emit(&dex).unwrap();
        let method = if direct { &program.classes[class].direct_methods[pos] } else { &program.classes[class].virtual_methods[pos - dex.class_defs[class].direct_methods.len()] };
        assert_eq!(method.parameter_annotations.len(), parameters);
        assert_eq!((method.parameter_annotations[0][0].visibility, method.parameter_annotations[1][0].visibility), (1, 2));
        assert!(method.parameter_annotations[2..].iter().all(|inner| inner.is_empty()));
    }

    #[test]
    fn dex_id_order_snapshot_is_pinned() {
        // Seed order is load-bearing today: strings then types are
        // pre-interned in pool order, and the hand-built proto,
        // field, and method tables use raw pool indexes as ids.
        // The central builder seed step must not reorder silently.
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/IntegerMinMaxBehavior.dex")).unwrap();
        let dex = DexFile::parse(&bytes).unwrap();
        let program = emit(&dex).unwrap();
        assert_eq!(program.strings.len(), 19);
        assert_eq!(
            program.strings[..18].iter().map(|s| s.as_ref()).collect::<Vec<_>>(),
            ["<init>", "I", "III", "IntegerMinMaxBehavior.java", "LIntegerMinMaxBehavior;", "Ljava/io/PrintStream;", "Ljava/lang/Math;", "Ljava/lang/Object;", "Ljava/lang/System;", "V", "VI", "VL", "[Ljava/lang/String;", "main", "max", "min", "out", "println"]
        );
        assert_eq!(
            program.types.iter().map(|ty| program.strings[ty.index()].as_ref()).collect::<Vec<_>>(),
            ["I", "LIntegerMinMaxBehavior;", "Ljava/io/PrintStream;", "Ljava/lang/Math;", "Ljava/lang/Object;", "Ljava/lang/System;", "V", "[Ljava/lang/String;"]
        );
        for (program_proto, dex_proto) in program.protos.iter().zip(&dex.protos) {
            assert_eq!(program_proto.shorty.0, dex_proto.shorty_idx);
            assert_eq!(program_proto.return_type.0, dex_proto.return_type_idx);
            assert_eq!(
                program_proto.parameters.iter().map(|ty| ty.0).collect::<Vec<_>>(),
                dex_proto.parameters.iter().map(|ty| *ty as u32).collect::<Vec<_>>()
            );
        }
        for (program_field, dex_field) in program.fields.iter().zip(&dex.fields) {
            assert_eq!(program_field.class.0, dex_field.class_idx as u32);
            assert_eq!(program_field.ty.0, dex_field.type_idx as u32);
            assert_eq!(program_field.name.0, dex_field.name_idx);
        }
        for (program_method, dex_method) in program.methods.iter().zip(&dex.methods) {
            assert_eq!(program_method.class.0, dex_method.class_idx as u32);
            assert_eq!(program_method.proto.0, dex_method.proto_idx as u32);
            assert_eq!(program_method.name.0, dex_method.name_idx);
        }
    }

}
