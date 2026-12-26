//! Dex frontend: emits canonical IR beside the current path.
//! The interpreter does not read this yet. Dex pool indexes become
//! interned ids in program order, byte-address targets become
//! instruction indexes, payloads lift into side tables, and the
//! modern opcodes the current decoder rejects (invoke-polymorphic,
//! invoke-custom, const-method-handle, const-method-type) decode
//! here from the raw stream and the map list.

use super::*;
use crate::dex::{AnnotationValue as DexValue, BinaryReader, CodeItem, DexFile, EncodedAnnotation};
use crate::opcode::{DecodedInsn, decode_insn};
use std::collections::HashMap;

struct Builder {
    strings: Vec<Arc<str>>,
    string_ids: HashMap<String, StringId>,
    types: Vec<StringId>,
    type_ids: HashMap<String, TypeId>,
}

impl Builder {
    fn string(&mut self, value: &str) -> StringId {
        if let Some(id) = self.string_ids.get(value) {
            return *id;
        }
        let id = StringId(self.strings.len() as u32);
        self.strings.push(Arc::from(value));
        self.string_ids.insert(value.to_string(), id);
        id
    }

    fn ty(&mut self, descriptor: &str) -> TypeId {
        if let Some(id) = self.type_ids.get(descriptor) {
            return *id;
        }
        let string = self.string(descriptor);
        let id = TypeId(self.types.len() as u32);
        self.types.push(string);
        self.type_ids.insert(descriptor.to_string(), id);
        id
    }
}

pub fn emit(dex: &DexFile) -> Result<Program, String> {
    let mut builder = Builder {
        strings: Vec::new(),
        string_ids: HashMap::new(),
        types: Vec::new(),
        type_ids: HashMap::new(),
    };
    for string in &dex.strings {
        builder.string(string);
    }
    for name in &dex.type_names {
        builder.ty(name);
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
    let (method_handles, call_sites) = parse_handles_and_sites(dex, &mut builder)?;
    let mut classes = Vec::with_capacity(dex.class_defs.len());
    for def in &dex.class_defs {
        classes.push(emit_class(dex, def, &mut builder)?);
    }
    let program = Program {
        strings: builder.strings.into_boxed_slice(),
        types: builder.types.into_boxed_slice(),
        protos,
        fields,
        methods,
        method_handles: method_handles.into_boxed_slice(),
        call_sites: call_sites.into_boxed_slice(),
        classes: classes.into_boxed_slice(),
    };
    program.validate()?;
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

fn parse_handles_and_sites(
    dex: &DexFile,
    builder: &mut Builder,
) -> Result<(Vec<MethodHandle>, Vec<CallSite>), String> {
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
            let bootstrap = match encoded_value(&mut reader, dex, builder, 0)? {
                Encoded::Handle(id) => id,
                _ => return Err("DEX call site bootstrap is not a method handle".to_string()),
            };
            let name = match encoded_value(&mut reader, dex, builder, 0)? {
                Encoded::Value(AnnotationValue::String(id)) => id,
                _ => return Err("DEX call site name is not a string".to_string()),
            };
            let proto = match encoded_value(&mut reader, dex, builder, 0)? {
                Encoded::Proto(id) => id,
                _ => return Err("DEX call site type is not a method type".to_string()),
            };
            let mut args = Vec::new();
            for _ in 3..size {
                args.push(match encoded_value(&mut reader, dex, builder, 0)? {
                    Encoded::Value(value) => value,
                    Encoded::Handle(id) => AnnotationValue::Long(id.0 as i64),
                    Encoded::Proto(id) => AnnotationValue::Long(id.0 as i64),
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

fn encoded_value(
    reader: &mut BinaryReader,
    dex: &DexFile,
    builder: &mut Builder,
    depth: usize,
) -> Result<Encoded, String> {
    if depth > 64 {
        return Err("DEX encoded value nesting too deep".to_string());
    }
    let head = reader.read_u8()?;
    let kind = head & 0x1f;
    let size = (head >> 5) as usize + 1;
    let mut raw = 0u64;
    if !matches!(kind, 0x1c..=0x1f) {
        for i in 0..size {
            raw |= (reader.read_u8()? as u64) << (i * 8);
        }
    }
    let signed = |bits: u32| -> i64 {
        let shift = 64 - bits;
        ((raw << shift) as i64) >> shift
    };
    let value = match kind {
        0x00 => AnnotationValue::Byte(raw as i8),
        0x02 => AnnotationValue::Short(signed(size as u32 * 8) as i16),
        0x03 => AnnotationValue::Char(raw as u16),
        0x04 => AnnotationValue::Int(signed(size as u32 * 8) as i32),
        0x06 => AnnotationValue::Long(signed(size as u32 * 8)),
        0x10 => AnnotationValue::Float(f32::from_bits((raw << ((4 - size) * 8)) as u32)),
        0x11 => AnnotationValue::Double(f64::from_bits(raw << ((8 - size) * 8))),
        0x15 => return Ok(Encoded::Proto(ProtoId(raw as u32))),
        0x16 => return Ok(Encoded::Handle(MethodHandleId(raw as u32))),
        0x17 => AnnotationValue::String(StringId(raw as u32)),
        0x18 => AnnotationValue::Type(TypeId(raw as u32)),
        0x19 => AnnotationValue::Field(FieldId(raw as u32)),
        0x1a => AnnotationValue::Enum(FieldId(raw as u32)),
        0x1b => AnnotationValue::Type(
            builder.ty(dex
                .type_names
                .get(raw as usize)
                .ok_or_else(|| format!("DEX encoded type {raw} out of bounds"))?),
        ),
        0x1c => {
            let count = reader.read_uleb128()? as usize;
            let mut values = Vec::with_capacity(count);
            for _ in 0..count {
                values.push(match encoded_value(reader, dex, builder, depth + 1)? {
                    Encoded::Value(value) => value,
                    Encoded::Handle(id) => AnnotationValue::Long(id.0 as i64),
                    Encoded::Proto(id) => AnnotationValue::Long(id.0 as i64),
                });
            }
            AnnotationValue::Array(values.into_boxed_slice())
        }
        0x1d => {
            let ty = TypeId(reader.read_uleb128()?);
            let count = reader.read_uleb128()? as usize;
            let mut elements = Vec::with_capacity(count);
            for _ in 0..count {
                let name = StringId(reader.read_uleb128()?);
                let value = match encoded_value(reader, dex, builder, depth + 1)? {
                    Encoded::Value(value) => value,
                    Encoded::Handle(id) => AnnotationValue::Long(id.0 as i64),
                    Encoded::Proto(id) => AnnotationValue::Long(id.0 as i64),
                };
                elements.push((name, value));
            }
            AnnotationValue::Annotation(Box::new(Annotation {
                visibility: 0,
                ty,
                elements: elements.into_boxed_slice(),
            }))
        }
        0x1e => AnnotationValue::Null,
        0x1f => AnnotationValue::Boolean(head >> 5 != 0),
        _ => return Err(format!("DEX encoded value type {kind:#04x} unknown")),
    };
    Ok(Encoded::Value(value))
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
        DexValue::Null => AnnotationValue::Null,
        DexValue::Boolean(v) => AnnotationValue::Boolean(*v),
    }
}

fn parameter_annotations(
    dex: &DexFile,
    def: &crate::dex::ClassDef,
    method: &crate::dex::EncodedMethod,
    builder: &mut Builder,
) -> Box<[Box<[Annotation]>]> {
    let parameters = dex.protos[dex.methods[method.method_idx as usize].proto_idx as usize]
        .parameters
        .len();
    let mut slots: Vec<Box<[Annotation]>> = def
        .parameter_annotations
        .get(&method.method_idx)
        .map(|slots| {
            slots
                .iter()
                .map(|list| annotations(list, dex, builder).into_boxed_slice())
                .collect()
        })
        .unwrap_or_default();
    while slots.len() < parameters {
        slots.push(Box::default());
    }
    slots.into_boxed_slice()
}

fn annotation_default(
    dex: &DexFile,
    def: &crate::dex::ClassDef,
    method: &crate::dex::EncodedMethod,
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

fn emit_class(
    dex: &DexFile,
    def: &crate::dex::ClassDef,
    builder: &mut Builder,
) -> Result<Class, String> {
    let fields = |list: &[crate::dex::EncodedField],
                  initial: &[DexValue],
                  builder: &mut Builder|
     -> Vec<Field> {
        list.iter()
            .enumerate()
            .map(|(index, field)| {
                let name = &dex.strings[dex.fields[field.field_idx as usize].name_idx as usize];
                Field {
                    reference: FieldId(field.field_idx),
                    access_flags: field.access_flags,
                    initial_value: initial
                        .get(index)
                        .map(|value| value_of(value, dex, builder)),
                    annotations: def
                        .field_annotations
                        .get(name)
                        .map(|list| annotations(list, dex, builder))
                        .unwrap_or_default()
                        .into_boxed_slice(),
                }
            })
            .collect()
    };
    let methods = |list: &[crate::dex::EncodedMethod],
                   builder: &mut Builder|
     -> Result<Vec<Method>, String> {
        list.iter()
            .map(|method| {
                Ok(Method {
                    reference: MethodId(method.method_idx),
                    access_flags: method.access_flags,
                    code: match &method.code {
                        Some(code) => Some(emit_code(dex, code, builder)?),
                        None => None,
                    },
                    annotations: def
                        .method_annotations
                        .get(&method.method_idx)
                        .map(|list| annotations(list, dex, builder))
                        .unwrap_or_default()
                        .into_boxed_slice(),
                    parameter_annotations: match def.parameter_annotations.get(&method.method_idx) {
                        Some(list) => list.iter().map(|inner| annotations(inner, dex, builder).into_boxed_slice()).collect(),
                        None => empty_parameter_annotations(dex.protos[dex.methods[method.method_idx as usize].proto_idx as usize].parameters.len()),
                    },
                    parameter_annotations: vec![
                        Box::<[Annotation]>::default();
                        dex.protos[dex.methods[method.method_idx as usize].proto_idx as usize]
                            .parameters
                            .len()
                    ]
                    .into_boxed_slice(),
                    annotation_default: None,
                    parameter_annotations: parameter_annotations(dex, def, method, builder),
                    annotation_default: annotation_default(dex, def, method, builder),
                })
            })
            .collect()
    };
    Ok(Class {
        ty: TypeId(def.class_idx),
        access_flags: def.access_flags,
        superclass: (def.superclass_idx != u32::MAX).then_some(TypeId(def.superclass_idx)),
        interfaces: def.interfaces.iter().map(|i| TypeId(*i as u32)).collect(),
        source_file: (def.source_file_idx != u32::MAX).then_some(StringId(def.source_file_idx)),
        static_fields: fields(&def.static_fields, &def.static_values, builder).into_boxed_slice(),
        instance_fields: fields(&def.instance_fields, &[], builder).into_boxed_slice(),
        direct_methods: methods(&def.direct_methods, builder)?.into_boxed_slice(),
        virtual_methods: methods(&def.virtual_methods, builder)?.into_boxed_slice(),
        annotations: annotations(&def.annotations, dex, builder).into_boxed_slice(),
    })
}

struct CodeBuilder<'a> {
    dex: &'a DexFile,
    code: &'a CodeItem,
    index_of: HashMap<usize, u32>,
    payloads: Vec<Payload>,
    register_lists: RegisterLists,
}

impl CodeBuilder<'_> {
    fn target(&self, pc: i64) -> Result<u32, String> {
        if pc == self.code.insns.len() as i64 {
            return Ok(self.index_of.len() as u32);
        }
        self.index_of
            .get(&(pc as usize))
            .copied()
            .ok_or_else(|| format!("DEX branch target pc {pc} is not an instruction"))
    }

    fn registers(&mut self, range: Option<(u16, u16)>, regs: &[u16]) -> Result<RegisterListId, String> {
        match range {
            Some((first, count)) => Ok(self.register_lists.push_range(first, count)),
            None => self.register_lists.push(regs),
        }
    }

    fn decoded_registers(&mut self, decoded: &DecodedInsn, range: bool) -> Result<RegisterListId, String> {
        let mut regs = [0; 5];
        for (index, reg) in regs.iter_mut().enumerate().take(decoded.arg_count as usize) {
            *reg = decoded.get_arg(index) as u16;
        }
        let range = range.then_some((decoded.literal as u16, decoded.arg_count as u16));
        self.registers(range, &regs[..(decoded.arg_count as usize).min(5)])
    }

    fn modern_registers(&mut self, stream: &[u16], pc: usize, aa: u16, range: bool) -> Result<RegisterListId, String> {
        let word = stream[pc + 2];
        let regs = [word & 0xf, (word >> 4) & 0xf, (word >> 8) & 0xf, word >> 12, aa & 0xf];
        self.registers(range.then_some((word, aa)), &regs[..if range { 0 } else { (aa >> 4) as usize }])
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

fn emit_code(dex: &DexFile, code: &CodeItem, builder: &mut Builder) -> Result<Code, String> {
    let stream = &code.insns;
    let mut index_of = HashMap::new();
    let mut pc = 0usize;
    while pc < stream.len() {
        let unit = stream[pc];
        if unit == 0x0100 || unit == 0x0200 || unit == 0x0300 {
            pc += payload_len(stream, pc)?;
            continue;
        }
        index_of.insert(pc, index_of.len() as u32);
        pc += insn_len(stream, pc)?;
    }
    if pc != stream.len() {
        return Err(format!(
            "DEX code stream ends at {pc}, length {}",
            stream.len()
        ));
    }
    let mut builder_code = CodeBuilder {
        dex,
        code,
        index_of,
        payloads: Vec::new(),
        register_lists: RegisterLists::default(),
    };
    let mut insns = Vec::with_capacity(builder_code.index_of.len());
    let mut pc = 0usize;
    while pc < stream.len() {
        let unit = stream[pc];
        if unit == 0x0100 || unit == 0x0200 || unit == 0x0300 {
            pc += payload_len(stream, pc)?;
            continue;
        }
        insns.push(emit_insn(&mut builder_code, pc)?);
        pc += insn_len(stream, pc)?;
    }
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
                        target: InsnId(builder_code.target(*addr as i64)?),
                    })
                })
                .collect::<Result<_, String>>()?;
            if let Some(addr) = handler.catch_all_addr {
                handlers.push(Handler {
                    catch: None,
                    target: InsnId(builder_code.target(addr as i64)?),
                });
            }
            Ok(Try {
                start: InsnId(builder_code.target(item.start_addr as i64)?),
                end: InsnId(builder_code.target(item.start_addr as i64 + item.insn_count as i64)?),
                handlers: handlers.into_boxed_slice(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let debug = emit_debug(builder, &builder_code);
    Ok(Code {
        registers: code.registers_size,
        ins: code.ins_size,
        outs: code.outs_size,
        insns: insns.into_boxed_slice(),
        payloads: builder_code.payloads.into_boxed_slice(),
        register_lists: builder_code.register_lists.into_boxed_slice(),
        tries: tries.into_boxed_slice(),
        debug,
    })
}

fn payload_len(stream: &[u16], pc: usize) -> Result<usize, String> {
    let get = |i: usize| stream.get(pc + i).copied().ok_or("DEX payload truncated");
    let len = match stream[pc] {
        0x0100 => 4 + get(1)? as usize * 2,
        0x0200 => 2 + get(1)? as usize * 4,
        0x0300 => {
            let width = get(1)? as usize;
            let size = get(2)? as usize | ((get(3)? as usize) << 16);
            4 + (width * size).div_ceil(2)
        }
        _ => return Err("not a payload".to_string()),
    };
    if pc + len > stream.len() {
        return Err("DEX payload exceeds code stream".to_string());
    }
    Ok(len)
}

fn insn_len(stream: &[u16], pc: usize) -> Result<usize, String> {
    match stream[pc] & 0xff {
        0xfa | 0xfb => Ok(4),
        0xfc | 0xfd => Ok(3),
        0xfe | 0xff => Ok(2),
        _ => Ok(decode_insn(stream, pc)?.length as usize),
    }
}

fn emit_insn(builder: &mut CodeBuilder, pc: usize) -> Result<Insn, String> {
    let stream = &builder.code.insns;
    let unit = stream[pc];
    let op_byte = (unit & 0xff) as u8;
    let aa = unit >> 8;
    match op_byte {
        0xfa | 0xfb => {
            let range = op_byte == 0xfb;
            let method = stream[pc + 1] as u32;
            let registers = builder.modern_registers(stream, pc, aa, range)?;
            let proto = ProtoId(stream[pc + 3] as u32);
            let aux = builder.payload(Payload::InvokePolymorphic { proto, registers });
            return Ok(insn(Op::InvokePolymorphic, range as u16, method, aux.0));
        }
        0xfc | 0xfd => {
            let range = op_byte == 0xfd;
            let site = stream[pc + 1] as u32;
            let aux = builder.modern_registers(stream, pc, aa, range)?;
            return Ok(insn(Op::InvokeCustom, range as u16, site, aux.0));
        }
        0xfe => return Ok(insn(Op::ConstMethodHandle, aa, stream[pc + 1] as u32, 0)),
        0xff => return Ok(insn(Op::ConstMethodType, aa, stream[pc + 1] as u32, 0)),
        _ => {}
    }
    let decoded = decode_insn(stream, pc)?;
    let (va, vb, vc) = (decoded.va, decoded.vb, decoded.vc);
    let lit = decoded.literal;
    let index = decoded.index;
    let sub_reg = |sub: u32, reg: u16| sub | ((reg as u32) << 16);
    let branch =
        |builder: &CodeBuilder, sub: u32, first: u16, second: u16| -> Result<Insn, String> {
            Ok(insn(
                Op::Branch,
                first,
                builder.target(pc as i64 + lit)?,
                sub_reg(sub, second),
            ))
        };
    let invoke =
        |builder: &mut CodeBuilder, kind: InvokeKind, range: bool| -> Result<Insn, String> {
            let aux = builder.decoded_registers(&decoded, range)?;
            Ok(insn(
                Op::Invoke,
                kind as u16 | if range { INVOKE_RANGE_BIT } else { 0 },
                index,
                aux.0,
            ))
        };
    Ok(match op_byte {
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
            let aux = builder.decoded_registers(&decoded, op_byte == 0x25)?;
            insn(Op::FilledNewArray, (op_byte == 0x25) as u16, index, aux.0)
        }
        0x26 | 0x2b | 0x2c => {
            let payload = emit_payload(builder, pc, lit)?;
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
        0x28..=0x2a => insn(Op::Goto, 0, builder.target(pc as i64 + lit)?, 0),
        0x2d..=0x31 => {
            let sub = [1, 2, 3, 4, 0][(op_byte - 0x2d) as usize];
            insn(Op::Compare, va, vb as u32, sub_reg(sub, vc))
        }
        0x32..=0x37 => branch(builder, (op_byte - 0x32) as u32, va, vb)?,
        0x38..=0x3d => branch(builder, (op_byte - 0x38 + 6) as u32, va, 0)?,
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
    })
}

fn emit_payload(builder: &CodeBuilder, pc: usize, offset: i64) -> Result<Payload, String> {
    let stream = &builder.code.insns;
    let at = pc as i64 + offset;
    if at < 0 || at as usize >= stream.len() {
        return Err(format!("DEX payload pc {at} out of range"));
    }
    let at = at as usize;
    let word = |i: usize| -> Result<u32, String> {
        stream
            .get(at + i)
            .map(|w| *w as u32)
            .ok_or_else(|| "DEX payload truncated".to_string())
    };
    let i32_at = |i: usize| -> Result<i32, String> { Ok((word(i)? | (word(i + 1)? << 16)) as i32) };
    match stream[at] {
        0x0100 => {
            let size = word(1)? as usize;
            let mut targets = Vec::with_capacity(size);
            for i in 0..size {
                targets.push(InsnId(
                    builder.target(pc as i64 + i32_at(4 + i * 2)? as i64)?,
                ));
            }
            Ok(Payload::PackedSwitch {
                first_key: i32_at(2)?,
                targets: targets.into_boxed_slice(),
            })
        }
        0x0200 => {
            let size = word(1)? as usize;
            let mut keys = Vec::with_capacity(size);
            let mut targets = Vec::with_capacity(size);
            for i in 0..size {
                keys.push(i32_at(2 + i * 2)?);
                targets.push(InsnId(
                    builder.target(pc as i64 + i32_at(2 + size * 2 + i * 2)? as i64)?,
                ));
            }
            Ok(Payload::SparseSwitch {
                keys: keys.into_boxed_slice(),
                targets: targets.into_boxed_slice(),
            })
        }
        0x0300 => {
            let width = word(1)? as u8;
            let size = (word(2)? | (word(3)? << 16)) as usize;
            let byte_len = width as usize * size;
            let mut data = Vec::with_capacity(byte_len);
            for i in 0..byte_len {
                let unit = word(4 + i / 2)?;
                data.push((unit >> ((i % 2) * 8)) as u8);
            }
            Ok(Payload::FillArray {
                element_width: width,
                data: data.into_boxed_slice(),
            })
        }
        ident => Err(format!("DEX payload ident {ident:#06x} unknown")),
    }
}

fn emit_debug(builder: &mut Builder, code_builder: &CodeBuilder) -> DebugInfo {
    let dex = code_builder.dex;
    let offset = code_builder.code.debug_info_off as usize;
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
                reader
                    .read_uleb128()?
                    .checked_sub(1)
                    .and_then(|index| dex.strings.get(index as usize))
                    .map(|name| builder.string(name)),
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
            if let Ok(id) = code_builder.target(pc)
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
                    let string = |builder: &mut Builder, value: u32| -> Option<StringId> {
                        value
                            .checked_sub(1)
                            .and_then(|index| dex.strings.get(index as usize))
                            .map(|value| builder.string(value))
                    };
                    let name = string(builder, name);
                    let ty = ty
                        .checked_sub(1)
                        .and_then(|index| dex.type_names.get(index as usize))
                        .map(|descriptor| builder.ty(descriptor));
                    let signature = signature.and_then(|value| string(builder, value));
                    open.insert(register, locals.len());
                    locals.push(Local {
                        name,
                        ty,
                        signature,
                        start: InsnId(code_builder.target(pc).unwrap_or(0)),
                        end: InsnId(code_builder.index_of.len() as u32),
                        register,
                    });
                }
                0x05 | 0x06 => {
                    let register = reader.read_uleb128()? as u16;
                    if op == 0x05 {
                        if let Some(index) = open.remove(&register) {
                            locals[index].end = InsnId(
                                code_builder
                                    .target(pc)
                                    .unwrap_or(code_builder.index_of.len() as u32),
                            );
                        }
                    } else if let Some(index) = open.get(&register).copied() {
                        let mut local = locals[index].clone();
                        local.start = InsnId(code_builder.target(pc).unwrap_or(0));
                        local.end = InsnId(code_builder.index_of.len() as u32);
                        open.insert(register, locals.len());
                        locals.push(local);
                    }
                }
                0x07 => prologue = code_builder.target(pc).ok().map(InsnId),
                0x08 => epilogue = code_builder.target(pc).ok().map(InsnId),
                0x07 => {
                    prologue_end = Some(InsnId(
                        code_builder.target(pc).unwrap_or(code_builder.index_of.len() as u32),
                    ));
                }
                0x08 => {
                    epilogue_begin = Some(InsnId(
                        code_builder.target(pc).unwrap_or(code_builder.index_of.len() as u32),
                    ));
                0x07 | 0x08 => {
                    let marker = Some(InsnId(code_builder.target(pc).unwrap_or(code_builder.index_of.len() as u32)));
                    if op == 0x07 { prologue_end = marker; } else { epilogue_begin = marker; }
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
            parameter_names: Box::new([]),
            prologue_end: None,
            epilogue_begin: None,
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
        let checksum = crate::dex::adler32(&bytes[12..]);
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
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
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
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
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
        dex.strings.insert(0, dex.strings[0].clone());
        dex.type_names.insert(0, dex.type_names[0].clone());
        let program = emit(&dex).unwrap();
        let local = local_of(&program);
        assert_eq!(
            &*program.strings[local.name.unwrap().index()],
            dex.strings[name_pool].as_str()
        );
        assert_eq!(
            &*program.strings[program.types[local.ty.unwrap().index()].index()],
            dex.type_names[ty_pool].as_str()
        );
        assert_ne!(local.name.unwrap().0, name_pool as u32);
        assert_ne!(local.ty.unwrap().0, ty_pool as u32);
    }

    #[test]
    fn dex_id_order_snapshot_is_pinned() {
        // Seed order is load-bearing today: strings then types are
        // pre-interned in pool order, and the hand-built proto,
        // field, and method tables use raw pool indexes as ids.
        // The central builder seed step must not reorder silently.
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/IntegerMinMaxBehavior.dex")).unwrap();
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

    #[test]
    fn dex_parameter_annotations_emit_aligned() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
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
}
