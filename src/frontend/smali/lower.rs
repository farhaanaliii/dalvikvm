//! AST to canonical IR lowering. Minimal slice: the mnemonic
//! families below lower exactly; anything else fails visibly by
//! name instead of guessing. No writer, no printer.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::parser::{
    char_literal, parse_double, parse_float, unescape, Annotation as AstAnnotation, AnnotationValue as AstValue, Class as AstClass,
    Local as AstLocal, Method as AstMethod, Param as AstParam, Payload as AstPayload,
    PayloadKind as AstPayloadKind,
};
use crate::ir::*;

#[derive(Default)]
struct Builder {
    strings: Vec<Arc<str>>,
    string_ids: HashMap<String, StringId>,
    types: Vec<StringId>,
    type_ids: HashMap<String, TypeId>,
    protos: Vec<Proto>,
    proto_ids: HashMap<String, ProtoId>,
    fields: Vec<FieldRef>,
    field_ids: HashMap<String, FieldId>,
    methods: Vec<MethodRef>,
    method_ids: HashMap<String, MethodId>,
    method_handles: Vec<MethodHandle>,
    handle_ids: HashMap<String, MethodHandleId>,
    call_sites: Vec<CallSite>,
    site_ids: HashMap<String, CallSiteId>,
}

impl Builder {
    fn string(&mut self, value: &str) -> StringId {
        if let Some(id) = self.string_ids.get(value) {
            return *id;
        }
        let id = StringId(self.strings.len() as u32);
        self.strings.push(Arc::from(value));
        self.string_ids.insert(value.into(), id);
        id
    }

    fn ty(&mut self, descriptor: &str) -> TypeId {
        if let Some(id) = self.type_ids.get(descriptor) {
            return *id;
        }
        let name = self.string(descriptor);
        let id = TypeId(self.types.len() as u32);
        self.types.push(name);
        self.type_ids.insert(descriptor.into(), id);
        id
    }

    fn proto(&mut self, signature: &str) -> Result<ProtoId, String> {
        if let Some(id) = self.proto_ids.get(signature) {
            return Ok(*id);
        }
        let (params, ret) = split_signature(signature)?;
        let shorty_text: String = std::iter::once(shorty_of(ret))
            .chain(params.iter().map(|p| shorty_of(p)))
            .collect();
        let shorty = self.string(&shorty_text);
        let return_type = self.ty(ret);
        let parameters: Vec<TypeId> = params.iter().map(|p| self.ty(p)).collect();
        let id = ProtoId(self.protos.len() as u32);
        self.protos.push(Proto {
            shorty,
            return_type,
            parameters: parameters.into_boxed_slice(),
        });
        self.proto_ids.insert(signature.into(), id);
        Ok(id)
    }

    fn field(&mut self, reference: &str) -> Result<FieldId, String> {
        if let Some(id) = self.field_ids.get(reference) {
            return Ok(*id);
        }
        let (class, rest) = reference
            .split_once("->")
            .ok_or_else(|| format!("bad field reference '{reference}'"))?;
        let (name, ty) = rest
            .split_once(':')
            .ok_or_else(|| format!("bad field reference '{reference}'"))?;
        let field = FieldRef {
            class: self.ty(class),
            ty: self.ty(ty),
            name: self.string(name),
        };
        let id = FieldId(self.fields.len() as u32);
        self.fields.push(field);
        self.field_ids.insert(reference.into(), id);
        Ok(id)
    }

    fn method(&mut self, reference: &str) -> Result<MethodId, String> {
        if let Some(id) = self.method_ids.get(reference) {
            return Ok(*id);
        }
        let (class, rest) = reference
            .split_once("->")
            .ok_or_else(|| format!("bad method reference '{reference}'"))?;
        let open = rest
            .find('(')
            .ok_or_else(|| format!("bad method reference '{reference}'"))?;
        let method = MethodRef {
            class: self.ty(class),
            proto: self.proto(&rest[open..])?,
            name: self.string(&rest[..open]),
        };
        let id = MethodId(self.methods.len() as u32);
        self.methods.push(method);
        self.method_ids.insert(reference.into(), id);
        Ok(id)
    }

    fn handle(&mut self, reference: &str) -> Result<MethodHandleId, String> {
        if let Some(id) = self.handle_ids.get(reference) {
            return Ok(*id);
        }
        let (kind, target) = reference
            .split_once('@')
            .ok_or_else(|| format!("bad method handle '{reference}'"))?;
        let kind = HANDLE_KINDS
            .iter()
            .position(|name| *name == kind)
            .ok_or_else(|| format!("bad method handle kind '{kind}'"))? as u8;
        let target = if kind <= 0x03 {
            HandleTarget::Field(self.field(target)?)
        } else {
            HandleTarget::Method(self.method(target)?)
        };
        let id = MethodHandleId(self.method_handles.len() as u32);
        self.method_handles.push(MethodHandle { kind, target });
        self.handle_ids.insert(reference.into(), id);
        Ok(id)
    }

    fn annotation_value(&mut self, text: &str) -> Result<AnnotationValue, String> {
        Ok(match text {
            "true" => AnnotationValue::Boolean(true),
            "false" => AnnotationValue::Boolean(false),
            "null" => AnnotationValue::Null,
            _ if text.starts_with('"') => AnnotationValue::String(self.string(&unescape(text)?)),
            _ if text.starts_with('(') => {
                // No handle/proto annotation variant exists; the dex
                // frontend stores these ids as Long, match it exactly.
                AnnotationValue::Long(self.proto(text)?.0 as i64)
            }
            _ if text.contains('@') => AnnotationValue::Long(self.handle(text)?.0 as i64),
            _ if text.contains("->") => AnnotationValue::Field(self.field(text)?),
            _ if text.starts_with('L') || text.starts_with('[') => {
                AnnotationValue::Type(self.ty(text))
            }
            _ if text.starts_with('\'') => AnnotationValue::Char(char_literal(text)?),
            _ if text.ends_with(['L', 'l']) => AnnotationValue::Long(parse_int(text)?),
            _ if text.ends_with(['f', 'F']) => AnnotationValue::Float(
                parse_float(&text[..text.len() - 1])
                    .ok_or_else(|| format!("bad float literal '{text}'"))?,
            ),
            _ if text.contains('.') || text.contains(['e', 'E']) && !text.starts_with("0x")
                || matches!(text, "Infinity" | "+Infinity" | "-Infinity" | "NaN") =>
            {
                AnnotationValue::Double(
                    parse_double(text)
                        .ok_or_else(|| format!("bad double literal '{text}'"))?,
                )
            }
            _ => AnnotationValue::Int(parse_int(text)? as i32),
        })
    }

    fn ast_value(&mut self, value: &AstValue) -> Result<AnnotationValue, String> {
        Ok(match value {
            AstValue::Byte(value) => AnnotationValue::Byte(*value),
            AstValue::Short(value) => AnnotationValue::Short(*value),
            AstValue::Char(value) => AnnotationValue::Char(*value),
            AstValue::Int(value) => AnnotationValue::Int(*value),
            AstValue::Long(value) => AnnotationValue::Long(*value),
            AstValue::Float(bits) => AnnotationValue::Float(f32::from_bits(*bits)),
            AstValue::Double(bits) => AnnotationValue::Double(f64::from_bits(*bits)),
            AstValue::String(text) => AnnotationValue::String(self.string(&unescape(text)?)),
            AstValue::Type(ty) => AnnotationValue::Type(self.ty(ty)),
            AstValue::Field(reference) => AnnotationValue::Field(self.field(reference)?),
            AstValue::Enum(reference) => AnnotationValue::Enum(self.field(reference)?),
            // No handle/proto annotation variant exists; the dex
            // frontend stores these ids as Long, match it exactly.
            AstValue::MethodHandle(reference) => AnnotationValue::Long(self.handle(reference)?.0 as i64),
            AstValue::MethodType(signature) => AnnotationValue::Long(self.proto(signature)?.0 as i64),
            AstValue::Array(values) => AnnotationValue::Array(
                values
                    .iter()
                    .map(|value| self.ast_value(value))
                    .collect::<Result<Vec<_>, _>>()?
                    .into_boxed_slice(),
            ),
            AstValue::Annotation(annotation) => {
                AnnotationValue::Annotation(Box::new(self.annotation(annotation)?))
            }
            AstValue::Null => AnnotationValue::Null,
            AstValue::Boolean(value) => AnnotationValue::Boolean(*value),
        })
    }

    fn annotation(&mut self, annotation: &AstAnnotation) -> Result<Annotation, String> {
        let visibility = match annotation.visibility.as_deref() {
            None | Some("build") => 0,
            Some("runtime") => 1,
            Some("system") => 2,
            Some(other) => return Err(format!("unknown annotation visibility '{other}'")),
        };
        let mut elements = Vec::new();
        for (name, value) in &annotation.elements {
            elements.push((self.string(name), self.ast_value(value)?));
        }
        Ok(Annotation {
            visibility,
            ty: self.ty(&annotation.ty),
            elements: elements.into_boxed_slice(),
        })
    }

    fn annotations(
        &mut self,
        annotations: &[AstAnnotation],
    ) -> Result<Box<[Annotation]>, String> {
        annotations
            .iter()
            .map(|annotation| self.annotation(annotation))
            .collect::<Result<Vec<_>, _>>()
            .map(Vec::into_boxed_slice)
    }

    fn call_site(
        &mut self,
        reference: &str,
        bootstrap: &str,
        args: &[String],
    ) -> Result<CallSiteId, String> {
        let key = format!("{reference} {bootstrap} {}", args.join(" "));
        if let Some(id) = self.site_ids.get(&key) {
            return Ok(*id);
        }
        let open = reference
            .find('(')
            .ok_or_else(|| format!("bad call site '{reference}'"))?;
        let site = CallSite {
            bootstrap: self.handle(bootstrap)?,
            name: self.string(&reference[..open]),
            proto: self.proto(&reference[open..])?,
            args: args
                .iter()
                .map(|arg| self.annotation_value(arg))
                .collect::<Result<Vec<_>, _>>()?
                .into_boxed_slice(),
        };
        let id = CallSiteId(self.call_sites.len() as u32);
        self.call_sites.push(site);
        self.site_ids.insert(key, id);
        Ok(id)
    }
}

/// Dex method-handle kind numbering, index is the kind.
const HANDLE_KINDS: [&str; 9] = [
    "static-put",
    "static-get",
    "instance-put",
    "instance-get",
    "invoke-static",
    "invoke-instance",
    "invoke-constructor",
    "invoke-direct",
    "invoke-interface",
];


fn split_signature(signature: &str) -> Result<(Vec<&str>, &str), String> {
    let close = signature
        .find(')')
        .ok_or_else(|| format!("bad signature '{signature}'"))?;
    let mut params = Vec::new();
    let mut rest = &signature[1..close];
    while !rest.is_empty() {
        let (ty, tail) = take_type(rest)?;
        params.push(ty);
        rest = tail;
    }
    let ret = &signature[close + 1..];
    let (ret, tail) = take_type(ret)?;
    if !tail.is_empty() || params.contains(&"V") {
        return Err(format!("bad signature '{signature}'"));
    }
    Ok((params, ret))
}

fn take_type(text: &str) -> Result<(&str, &str), String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while bytes.get(i) == Some(&b'[') {
        i += 1;
    }
    match bytes.get(i) {
        Some(b'L') => {
            let end = text[i..]
                .find(';')
                .ok_or_else(|| format!("bad type '{text}'"))?
                + i
                + 1;
            Ok((&text[..end], &text[end..]))
        }
        Some(_) => Ok((&text[..i + 1], &text[i + 1..])),
        None => Err(format!("bad type '{text}'")),
    }
}

fn shorty_of(descriptor: &str) -> char {
    match descriptor.chars().next().unwrap() {
        'L' | '[' => 'L',
        other => other,
    }
}

fn access_flags(words: &[String]) -> Result<u32, String> {
    let mut flags = 0u32;
    let mut restriction = false;
    for word in words {
        // Hidden-API restriction values live above the access bits,
        // shifted 19, matching the dex encoded field/method flags.
        let hidden = match word.as_str() {
            "whitelist" => Some((0, false)),
            "greylist" => Some((1, false)),
            "blacklist" => Some((2, false)),
            "greylist-max-o" => Some((3, false)),
            "greylist-max-p" => Some((4, false)),
            "greylist-max-q" => Some((5, false)),
            "greylist-max-r" => Some((6, false)),
            "core-platform-api" => Some((8, true)),
            "test-api" => Some((16, true)),
            _ => None,
        };
        if let Some((value, domain)) = hidden {
            if !domain {
                if restriction { return Err(format!("multiple hidden-api restriction flags, '{word}' conflicts with an earlier restriction")); }
                restriction = true;
            }
            flags |= value << 19;
            continue;
        }
        flags |= match word.as_str() {
            "public" => 0x1,
            "private" => 0x2,
            "protected" => 0x4,
            "static" => 0x8,
            "final" => 0x10,
            "synchronized" => 0x20,
            "volatile" | "bridge" => 0x40,
            "transient" | "varargs" => 0x80,
            "native" => 0x100,
            "interface" => 0x200,
            "abstract" => 0x400,
            "strictfp" => 0x800,
            "synthetic" => 0x1000,
            "annotation" => 0x2000,
            "enum" => 0x4000,
            "constructor" => 0x10000,
            "declared-synchronized" => 0x20000,
            other => return Err(format!("unknown access flag '{other}'")),
        };
    }
    Ok(flags)
}

/// Sub-operation order is the frozen IR order in `crate::ir`:
/// dex opcode order within each family, index is the sub-op.
const UNARY: [&str; 21] = [
    "neg-int", "not-int", "neg-long", "not-long", "neg-float", "neg-double", "int-to-long",
    "int-to-float", "int-to-double", "long-to-int", "long-to-float", "long-to-double",
    "float-to-int", "float-to-long", "float-to-double", "double-to-int", "double-to-long",
    "double-to-float", "int-to-byte", "int-to-char", "int-to-short",
];

const BINARY: [&str; 32] = [
    "add-int", "sub-int", "mul-int", "div-int", "rem-int", "and-int", "or-int", "xor-int",
    "shl-int", "shr-int", "ushr-int", "add-long", "sub-long", "mul-long", "div-long",
    "rem-long", "and-long", "or-long", "xor-long", "shl-long", "shr-long", "ushr-long",
    "add-float", "sub-float", "mul-float", "div-float", "rem-float", "add-double",
    "sub-double", "mul-double", "div-double", "rem-double",
];

const COMPARE: [&str; 5] = [
    "cmp-long", "cmpl-float", "cmpg-float", "cmpl-double", "cmpg-double",
];

const BINARY_LIT: [&str; 19] = [
    "add-int/lit16", "rsub-int", "mul-int/lit16", "div-int/lit16", "rem-int/lit16",
    "and-int/lit16", "or-int/lit16", "xor-int/lit16", "add-int/lit8", "rsub-int/lit8",
    "mul-int/lit8", "div-int/lit8", "rem-int/lit8", "and-int/lit8", "or-int/lit8",
    "xor-int/lit8", "shl-int/lit8", "shr-int/lit8", "ushr-int/lit8",
];

struct Lower<'a> {
    builder: &'a mut Builder,
    registers: u16,
    ins: u16,
    labels: HashMap<String, u32>,
    ast_payloads: &'a [AstPayload],
    payloads: Vec<Payload>,
    register_lists: RegisterLists,
    outs: u16,
}

impl Lower<'_> {
    fn reg(&self, text: &str) -> Result<u16, String> {
        let (kind, number) = text
            .split_at_checked(1)
            .ok_or_else(|| format!("bad register '{text}'"))?;
        let number: u16 = number
            .parse()
            .map_err(|_| format!("bad register '{text}'"))?;
        match kind {
            "v" if number < self.registers => Ok(number),
            "p" if number < self.ins => Ok(self.registers - self.ins + number),
            "v" | "p" => Err(format!(
                "register {text} is outside .registers {} (.locals/ins {})",
                self.registers, self.ins
            )),
            _ => Err(format!("bad register '{text}'")),
        }
    }

    fn reg_max(&self, text: &str, max: u16, mnemonic: &str) -> Result<u16, String> {
        let reg = self.reg(text)?;
        if reg > max {
            return Err(format!(
                "{mnemonic} register {text} ({reg}) exceeds encoding limit {max}, use the wide form"
            ));
        }
        Ok(reg)
    }

    fn reg_list(&mut self, operands: &[String]) -> Result<(u32, bool), String> {
        let joined = operands.join(" ");
        let inner = joined
            .strip_prefix('{')
            .and_then(|t| t.strip_suffix('}'))
            .ok_or_else(|| format!("bad register list '{joined}'"))?
            .trim();
        let mut regs: Vec<u16> = Vec::new();
        let mut range = false;
        let mut range_from: Option<u16> = None;
        let mut span = None;
        let flush_span = |regs: &mut Vec<u16>, span: &mut Option<(u16, u16)>| if let Some((start, end)) = span.take() { regs.extend(start..=end); };
        if !inner.is_empty() {
            for part in inner
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|p| !p.is_empty())
            {
                if part == ".." {
                    range = true;
                    flush_span(&mut regs, &mut span);
                    range_from = regs.pop();
                    if range_from.is_none() {
                        return Err(format!("bad register list '{joined}'"));
                    }
                    continue;
                }
                if let Some((first, last)) = part.split_once("..") {
                    range = true;
                    let (first, last) = (self.reg(first.trim())?, self.reg(last.trim())?);
                    if last < first {
                        return Err(format!("register range in '{joined}' runs backwards"));
                    }
                    if regs.is_empty() && span.is_none() && range_from.is_none() {
                        span = Some((first, last));
                    } else {
                        flush_span(&mut regs, &mut span);
                        regs.extend(first..=last);
                    }
                } else if let Some(first) = range_from.take() {
                    let last = self.reg(part)?;
                    if last < first {
                        return Err(format!("register range in '{joined}' runs backwards"));
                    }
                    if regs.is_empty() && span.is_none() {
                        span = Some((first, last));
                    } else {
                        flush_span(&mut regs, &mut span);
                        regs.extend(first..=last);
                    }
                } else {
                    flush_span(&mut regs, &mut span);
                    regs.push(self.reg(part)?);
                }
            }
        }
        if range_from.is_some() {
            return Err(format!("bad register list '{joined}'"));
        }
        if regs.len() > u16::MAX as usize {
            return Err(format!("register list '{joined}' is too long"));
        }
        let count = match span {
            Some((first, last)) if last >= first => (last - first + 1) as usize,
            Some(_) => 0,
            None => regs.len(),
        };
        self.outs = self.outs.max(count as u16);
        let index = match span {
            Some((first, last)) => self
                .register_lists
                .push_range(first, if last >= first { last - first + 1 } else { 0 }),
            None => self.register_lists.push(&regs)?,
        };
        Ok((index.0, range))
    }

    fn label(&self, text: &str) -> Result<u32, String> {
        let name = text.strip_prefix(':').unwrap_or(text);
        self.labels
            .get(name)
            .copied()
            .ok_or_else(|| format!("undefined label ':{name}'"))
    }

    fn payload_index(&mut self, mnemonic: &str, text: &str) -> Result<u32, String> {
        let name = text.strip_prefix(':').unwrap_or(text);
        let ast = self
            .ast_payloads
            .iter()
            .find(|payload| payload.label == name)
            .ok_or_else(|| format!("{mnemonic} payload ':{name}' is not defined"))?;
        let targets = |targets: &[usize]| {
            targets
                .iter()
                .map(|target| InsnId(*target as u32))
                .collect::<Vec<_>>()
                .into_boxed_slice()
        };
        let payload = match (&ast.kind, mnemonic) {
            (
                AstPayloadKind::PackedSwitch { first_key, targets: ast_targets },
                "packed-switch",
            ) => Payload::PackedSwitch {
                first_key: *first_key,
                targets: targets(ast_targets),
            },
            (
                AstPayloadKind::SparseSwitch { keys, targets: ast_targets },
                "sparse-switch",
            ) => Payload::SparseSwitch {
                keys: keys.clone().into_boxed_slice(),
                targets: targets(ast_targets),
            },
            (
                AstPayloadKind::FillArray { element_width, data },
                "fill-array-data",
            ) => Payload::FillArray {
                element_width: *element_width,
                size: (data.len() / (*element_width).max(1) as usize) as u32,
                data: data.clone().into_boxed_slice(),
            },
            _ => {
                return Err(format!(
                    "{mnemonic} payload ':{name}' has the wrong payload kind"
                ));
            }
        };
        let index = self.payloads.len() as u32;
        self.payloads.push(payload);
        Ok(index)
    }

    fn insn(&mut self, mnemonic: &str, ops: &[String]) -> Result<Insn, String> {
        let bad = |want: &str| format!("{mnemonic} expects {want}, got {ops:?}");
        // One central operand-count table for the fixed-shape
        // families below, so a short operand list fails by name
        // instead of panicking on an index. Families above the
        // final match check their own counts beside their tables.
        let want = match mnemonic {
            "nop" | "return-void" => Some(0),
            "move-result" | "move-result-wide" | "move-result-object" | "move-exception"
            | "return" | "return-wide" | "return-object" | "throw" | "monitor-enter"
            | "monitor-exit" | "goto" | "goto/16" | "goto/32" => Some(1),
            "move" | "move/from16" | "move/16" | "move-wide" | "move-wide/from16"
            | "move-wide/16" | "move-object" | "move-object/from16" | "move-object/16"
            | "const/4" | "const/16" | "const" | "const/high16" | "const-wide/16"
            | "const-wide/32" | "const-wide" | "const-wide/high16" | "const-string"
            | "const-string/jumbo" | "const-class" | "new-instance" | "check-cast"
            | "array-length" => Some(2),
            "instance-of" | "new-array" => Some(3),
            _ => None,
        };
        if let Some(want) = want
            && ops.len() != want
        {
            return Err(bad(&format!("{want} operands")));
        }
        let make = |op: Op, dst: u16, src: u32, aux: u32| Insn {
            op,
            operand: operand_spec(op).0,
            dst,
            src,
            aux,
        };
        let field_subop = |suffix: &str| match suffix {
            "" => Some(0),
            "-wide" => Some(1),
            "-object" => Some(2),
            "-boolean" => Some(3),
            "-byte" => Some(4),
            "-char" => Some(5),
            "-short" => Some(6),
            _ => None,
        };
        for (prefix, op, instance) in [
            ("iget", Op::InstanceGet, true),
            ("iput", Op::InstancePut, true),
            ("sget", Op::StaticGet, false),
            ("sput", Op::StaticPut, false),
        ] {
            if let Some(suffix) = mnemonic.strip_prefix(prefix)
                && let Some(subop) = field_subop(suffix)
            {
                if ops.len() != if instance { 3 } else { 2 } {
                    return Err(bad("register, [object,] field"));
                }
                let field = self.builder.field(ops.last().unwrap())?;
                let aux = if instance {
                    subop | (self.reg_max(&ops[1], 15, mnemonic)? as u32) << 16
                } else {
                    subop
                };
                let dst = self.reg_max(&ops[0], if instance { 15 } else { 255 }, mnemonic)?;
                return Ok(make(op, dst, field.0, aux));
            }
        }
        for (name, kind) in [
            ("invoke-virtual", InvokeKind::Virtual),
            ("invoke-super", InvokeKind::Super),
            ("invoke-direct", InvokeKind::Direct),
            ("invoke-static", InvokeKind::Static),
            ("invoke-interface", InvokeKind::Interface),
        ] {
            if mnemonic == name || mnemonic == format!("{name}/range") {
                let (reference, list) = ops
                    .split_last()
                    .ok_or_else(|| bad("{registers}, method"))?;
                let (list_index, range) = self.reg_list(list)?;
                let dst = kind as u16
                    | if range || mnemonic.ends_with("/range") {
                        INVOKE_RANGE_BIT
                    } else {
                        0
                    };
                let method = self.builder.method(reference)?;
                return Ok(make(Op::Invoke, dst, method.0, list_index));
            }
        }
        if mnemonic == "invoke-polymorphic" || mnemonic == "invoke-polymorphic/range" {
            let (signature, rest) = ops
                .split_last()
                .ok_or_else(|| bad("{registers}, method, signature"))?;
            let (reference, list) = rest
                .split_last()
                .ok_or_else(|| bad("{registers}, method, signature"))?;
            let (registers, range) = self.reg_list(list)?;
            let proto = self.builder.proto(signature)?;
            let method = self.builder.method(reference)?;
            let aux = self.payloads.len() as u32;
            self.payloads
                .push(Payload::InvokePolymorphic { proto, registers: RegisterListId(registers) });
            let dst = u16::from(range || mnemonic.ends_with("/range")) * RANGE_BIT;
            return Ok(make(Op::InvokePolymorphic, dst, method.0, aux));
        }
        if mnemonic == "invoke-custom" || mnemonic == "invoke-custom/range" {
            let close = ops
                .iter()
                .position(|op| op.contains('}'))
                .ok_or_else(|| bad("{registers}, call-site, bootstrap, [args]"))?;
            let rest = &ops[close + 1..];
            if rest.len() < 2 {
                return Err(bad("{registers}, call-site, bootstrap, [args]"));
            }
            let (list_index, range) = self.reg_list(&ops[..=close])?;
            let site = self.builder.call_site(&rest[0], &rest[1], &rest[2..])?;
            let dst = u16::from(range || mnemonic.ends_with("/range")) * RANGE_BIT;
            return Ok(make(Op::InvokeCustom, dst, site.0, list_index));
        }
        if let Some(subop) = UNARY.iter().position(|name| *name == mnemonic) {
            if ops.len() != 2 {
                return Err(bad("destination, source"));
            }
            return Ok(make(
                Op::Unary,
                self.reg(&ops[0])?,
                self.reg(&ops[1])? as u32,
                subop as u32,
            ));
        }
        let (binary, two_addr) = match mnemonic.strip_suffix("/2addr") {
            Some(base) => (base, true),
            None => (mnemonic, false),
        };
        if let Some(subop) = BINARY.iter().position(|name| *name == binary) {
            if ops.len() != if two_addr { 2 } else { 3 } {
                return Err(bad("destination, [source,] source"));
            }
            let dst = self.reg(&ops[0])?;
            let (first, second) = if two_addr {
                (dst, self.reg(&ops[1])?)
            } else {
                (self.reg(&ops[1])?, self.reg(&ops[2])?)
            };
            return Ok(make(
                Op::Binary,
                dst,
                first as u32,
                subop as u32 | (second as u32) << 16,
            ));
        }
        if let Some(subop) = COMPARE.iter().position(|name| *name == mnemonic) {
            if ops.len() != 3 {
                return Err(bad("destination, source, source"));
            }
            return Ok(make(
                Op::Compare,
                self.reg(&ops[0])?,
                self.reg(&ops[1])? as u32,
                subop as u32 | (self.reg(&ops[2])? as u32) << 16,
            ));
        }
        let lit = if mnemonic == "rsub-int/lit16" {
            "rsub-int"
        } else {
            mnemonic
        };
        if let Some(subop) = BINARY_LIT.iter().position(|name| *name == lit) {
            if ops.len() != 3 {
                return Err(bad("destination, source, literal"));
            }
            let literal = if ops[2].starts_with('\'') { i64::from(char_literal(&ops[2])?) } else { parse_int(&ops[2])? };
            let fits = if subop < 8 {
                i16::try_from(literal).is_ok()
            } else {
                i8::try_from(literal).is_ok()
            };
            if !fits {
                return Err(format!("{mnemonic} literal {literal} does not fit its encoding"));
            }
            return Ok(make(
                Op::BinaryLit,
                self.reg(&ops[0])?,
                literal as i32 as u32,
                subop as u32 | (self.reg(&ops[1])? as u32) << 16,
            ));
        }
        for (prefix, op) in [("aget", Op::ArrayGet), ("aput", Op::ArrayPut)] {
            if let Some(suffix) = mnemonic.strip_prefix(prefix)
                && let Some(subop) = field_subop(suffix)
            {
                if ops.len() != 3 {
                    return Err(bad("register, array, index"));
                }
                return Ok(make(
                    op,
                    self.reg(&ops[0])?,
                    self.reg(&ops[1])? as u32,
                    subop | (self.reg(&ops[2])? as u32) << 16,
                ));
            }
        }
        if mnemonic == "filled-new-array" || mnemonic == "filled-new-array/range" {
            let (ty, list) = ops
                .split_last()
                .ok_or_else(|| bad("{registers}, type"))?;
            let (list_index, range) = self.reg_list(list)?;
            let dst = u16::from(range || mnemonic.ends_with("/range"));
            let ty = self.builder.ty(ty);
            return Ok(make(Op::FilledNewArray, dst, ty.0, list_index));
        }
        if matches!(
            mnemonic,
            "packed-switch" | "sparse-switch" | "fill-array-data"
        ) {
            if ops.len() != 2 {
                return Err(bad("register, :payload"));
            }
            let op = if mnemonic == "fill-array-data" {
                Op::FillArrayData
            } else {
                Op::Switch
            };
            let index = self.payload_index(mnemonic, &ops[1])?;
            return Ok(make(op, self.reg(&ops[0])?, index, 0));
        }
        let branch = [
            "if-eq", "if-ne", "if-lt", "if-ge", "if-gt", "if-le", "if-eqz", "if-nez", "if-ltz",
            "if-gez", "if-gtz", "if-lez",
        ]
        .iter()
        .position(|name| *name == mnemonic);
        if let Some(subop) = branch {
            let zero = subop >= 6;
            if ops.len() != if zero { 2 } else { 3 } {
                return Err(bad("registers, :label"));
            }
            let aux = subop as u32
                | if zero {
                    0
                } else {
                    (self.reg_max(&ops[1], 15, mnemonic)? as u32) << 16
                };
            return Ok(make(
                Op::Branch,
                self.reg_max(&ops[0], 15, mnemonic)?,
                self.label(ops.last().unwrap())?,
                aux,
            ));
        }
        match mnemonic {
            "nop" => Ok(make(Op::Nop, 0, 0, 0)),
            "move" | "move/from16" | "move/16" => {
                let (dst_max, src_max) = if mnemonic.ends_with("/16") {
                    (u16::MAX, u16::MAX)
                } else if mnemonic.ends_with("/from16") {
                    (255, u16::MAX)
                } else {
                    (15, 15)
                };
                Ok(make(
                    Op::Move,
                    self.reg_max(&ops[0], dst_max, mnemonic)?,
                    self.reg_max(&ops[1], src_max, mnemonic)? as u32,
                    Width::Single as u32,
                ))
            }
            "move-wide" | "move-wide/from16" | "move-wide/16" => {
                let (dst_max, src_max) = if mnemonic.ends_with("/16") {
                    (u16::MAX, u16::MAX)
                } else if mnemonic.ends_with("/from16") {
                    (255, u16::MAX)
                } else {
                    (15, 15)
                };
                Ok(make(
                    Op::Move,
                    self.reg_max(&ops[0], dst_max, mnemonic)?,
                    self.reg_max(&ops[1], src_max, mnemonic)? as u32,
                    Width::Wide as u32,
                ))
            }
            "move-object" | "move-object/from16" | "move-object/16" => {
                let (dst_max, src_max) = if mnemonic.ends_with("/16") {
                    (u16::MAX, u16::MAX)
                } else if mnemonic.ends_with("/from16") {
                    (255, u16::MAX)
                } else {
                    (15, 15)
                };
                Ok(make(
                    Op::Move,
                    self.reg_max(&ops[0], dst_max, mnemonic)?,
                    self.reg_max(&ops[1], src_max, mnemonic)? as u32,
                    Width::Object as u32,
                ))
            }
            "move-result" | "move-result-wide" | "move-result-object" | "move-exception" => {
                let width = match mnemonic {
                    "move-result-wide" => Width::Wide,
                    "move-result-object" | "move-exception" => Width::Object,
                    _ => Width::Single,
                };
                let op = if mnemonic == "move-exception" {
                    Op::MoveException
                } else {
                    Op::MoveResult
                };
                Ok(make(op, self.reg_max(&ops[0], 255, mnemonic)?, 0, width as u32))
            }
            "return-void" => Ok(make(Op::Return, 0, 0, ReturnKind::Void as u32)),
            "return" | "return-wide" | "return-object" => {
                let kind = match mnemonic {
                    "return-wide" => ReturnKind::Wide,
                    "return-object" => ReturnKind::Object,
                    _ => ReturnKind::Single,
                };
                Ok(make(Op::Return, self.reg_max(&ops[0], 255, mnemonic)?, 0, kind as u32))
            }
            "const/4" | "const/16" | "const" | "const/high16" => {
                let value: i64 = const_literal(&ops[1], false, mnemonic)?;
                let fits = match mnemonic {
                    "const/4" => (-8..8).contains(&value),
                    "const/16" => i16::try_from(value).is_ok(),
                    _ => i32::try_from(value).is_ok(),
                };
                if !fits {
                    return Err(format!(
                        "{mnemonic} value {value} does not fit its encoding"
                    ));
                }
                let value = if mnemonic == "const/high16" {
                    value & 0xffff_0000
                } else {
                    value
                };
                Ok(make(
                    Op::Const,
                    self.reg_max(&ops[0], 255, mnemonic)?,
                    value as i32 as u32,
                    ConstKind::I32 as u32,
                ))
            }
            "const-wide/16" | "const-wide/32" | "const-wide" | "const-wide/high16" => {
                let value: i64 = const_literal(&ops[1], true, mnemonic)?;
                let fits = match mnemonic {
                    "const-wide/16" => i16::try_from(value).is_ok(),
                    "const-wide/32" => i32::try_from(value).is_ok(),
                    _ => true,
                };
                if !fits {
                    return Err(format!(
                        "{mnemonic} value {value} does not fit its encoding"
                    ));
                }
                let value = if mnemonic == "const-wide/high16" {
                    value & !0xffff_ffff_ffff
                } else {
                    value
                };
                let index = self.payloads.len() as u32;
                self.payloads.push(Payload::WideConst(value));
                Ok(Insn {
                    op: Op::Const,
                    operand: Operand::Lit64,
                    dst: self.reg_max(&ops[0], 255, mnemonic)?,
                    src: 0,
                    aux: index,
                })
            }
            "const-string" | "const-string/jumbo" => {
                let id = self.builder.string(&unescape(&ops[1])?);
                Ok(make(Op::ConstString, self.reg_max(&ops[0], 255, mnemonic)?, id.0, 0))
            }
            "const-class" | "new-instance" => {
                let op = if mnemonic == "const-class" {
                    Op::ConstClass
                } else {
                    Op::NewInstance
                };
                let ty = self.builder.ty(&ops[1]);
                Ok(make(op, self.reg_max(&ops[0], 255, mnemonic)?, ty.0, 0))
            }
            "const-method-handle" => {
                if ops.len() != 2 {
                    return Err(bad("destination, method-handle"));
                }
                let handle = self.builder.handle(&ops[1])?;
                Ok(make(Op::ConstMethodHandle, self.reg_max(&ops[0], 255, mnemonic)?, handle.0, 0))
            }
            "const-method-type" => {
                if ops.len() != 2 {
                    return Err(bad("destination, signature"));
                }
                let proto = self.builder.proto(&ops[1])?;
                Ok(make(Op::ConstMethodType, self.reg_max(&ops[0], 255, mnemonic)?, proto.0, 0))
            }
            "check-cast" => {
                let ty = self.builder.ty(&ops[1]);
                Ok(make(
                    Op::CheckCast,
                    self.reg_max(&ops[0], 255, mnemonic)?,
                    ty.0,
                    Width::Object as u32,
                ))
            }
            "instance-of" => {
                let ty = self.builder.ty(&ops[2]);
                Ok(make(
                    Op::InstanceOf,
                    self.reg_max(&ops[0], 15, mnemonic)?,
                    ty.0,
                    self.reg_max(&ops[1], 15, mnemonic)? as u32,
                ))
            }
            "array-length" => Ok(make(
                Op::ArrayLength,
                self.reg_max(&ops[0], 15, mnemonic)?,
                self.reg_max(&ops[1], 15, mnemonic)? as u32,
                0,
            )),
            "new-array" => {
                let ty = self.builder.ty(&ops[2]);
                Ok(make(
                    Op::NewArray,
                    self.reg_max(&ops[0], 15, mnemonic)?,
                    ty.0,
                    self.reg_max(&ops[1], 15, mnemonic)? as u32,
                ))
            }
            "throw" | "monitor-enter" | "monitor-exit" => {
                let (op, aux) = match mnemonic {
                    "throw" => (Op::Throw, 0),
                    "monitor-enter" => (Op::Monitor, 0),
                    _ => (Op::Monitor, 1),
                };
                Ok(make(op, 0, self.reg_max(&ops[0], 255, mnemonic)? as u32, aux))
            }
            "goto" | "goto/16" | "goto/32" => {
                Ok(make(Op::Goto, 0, self.label(&ops[0])?, 0))
            }
            other => Err(format!("unsupported smali mnemonic '{other}'")),
        }
    }
}

fn const_literal(text: &str, wide: bool, mnemonic: &str) -> Result<i64, String> {
    if text.starts_with('\'') { return char_literal(text).map(i64::from); }
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    if unsigned.starts_with("0x") { return parse_int(text); }
    if let Some(core) = text.strip_suffix(['f', 'F']) {
        if wide { return Err(format!("{mnemonic} float literal '{text}' does not fit a wide const, use a double literal")); }
        if mnemonic.contains("high16") { return Err(format!("{mnemonic} float literal '{text}' would be truncated by the high16 mask")); }
        return parse_float(core).map(|value| i64::from(value.to_bits() as i32)).ok_or_else(|| format!("bad float literal '{text}'"));
    }
    if text.contains('.') || text.contains(['e', 'E']) || matches!(text, "Infinity" | "+Infinity" | "-Infinity" | "NaN") {
        if !wide { return Err(format!("{mnemonic} double literal '{text}' does not fit a 32-bit const, use an f suffix")); }
        if mnemonic.contains("high16") { return Err(format!("{mnemonic} double literal '{text}' would be truncated by the high16 mask")); }
        return parse_double(text).map(|value| value.to_bits() as i64).ok_or_else(|| format!("bad double literal '{text}'"));
    }
    parse_int(text)
}

fn parse_int(text: &str) -> Result<i64, String> {
    let text = text.trim_end_matches(['L', 'l']);
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1i64, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let value = if let Some(hex) = digits.strip_prefix("0x") {
        i64::from_str_radix(hex, 16)
    } else {
        digits.parse()
    }
    .map_err(|_| format!("bad integer '{text}'"))?;
    Ok(sign * value)
}

fn debug_string(builder: &mut Builder, text: Option<&str>, line: u32) -> Result<Option<StringId>, String> {
    text.map(|text| unescape(text).map(|value| builder.string(&value)).map_err(|e| format!("line {line}: {e}"))).transpose()
}

fn debug_register(text: &str, line: u32, registers: u16, ins: u16, slots: &[(u16, &str, Option<usize>)]) -> Result<u16, String> {
    let number: u16 = text[1..].parse().map_err(|_| format!("line {line}: bad .local register '{text}'"))?;
    match &text[..1] {
        "v" if number < registers => Ok(number),
        "v" => Err(format!("line {line}: .local {text} is out of range ({registers} registers)")),
        "p" if slots.iter().any(|(slot, _, _)| *slot == number) => Ok(registers - ins + number),
        "p" => Err(format!("line {line}: .local {text} does not name a parameter register")),
        _ => Err(format!("line {line}: bad .local register '{text}'")),
    }
}

fn param_slot<'a>(param: &AstParam, ins: u16, slots: &[(u16, &'a str, Option<usize>)]) -> Result<(u16, &'a str, Option<usize>), String> {
    let number: u16 = param.register[1..].parse().map_err(|_| format!("line {}: bad .param register '{}'", param.line, param.register))?;
    if let Some((_, ty, index)) = slots.iter().find(|(slot, _, _)| *slot == number) { return Ok((number, ty, *index)); }
    if number < ins { return Err(format!("line {}: .param {} is the second half of a wide parameter", param.line, param.register)); }
    Err(format!("line {}: .param {} is out of range ({ins} parameter words)", param.line, param.register))
}

fn lower_debug(builder: &mut Builder, method: &AstMethod, registers: u16, ins: u16, slots: &[(u16, &str, Option<usize>)], has_code: bool) -> Result<DebugInfo, String> {
    let mut locals = Vec::new();
    for param in &method.params {
        let (number, ty, _) = param_slot(param, ins, slots)?;
        if let Some(name) = &param.name {
            locals.push(Local {
                name: debug_string(builder, Some(name), param.line)?,
                ty: Some(builder.ty(ty)),
                signature: None,
                start: InsnId(0),
                end: InsnId(method.insns.len() as u32),
                register: registers - ins + number,
            });
        }
    }
    for local in &method.debug_locals {
        locals.push(lower_local(builder, local, registers, ins, slots)?);
    }
    let has_debug = !method.debug_lines.is_empty() || !locals.is_empty() || method.debug_prologue.is_some() || method.debug_epilogue.is_some();
    if !has_code && has_debug {
        return Err(format!("method {} has debug info but no code to attach it to", method.signature));
    }
    let mut parameter_names: Vec<Option<StringId>> = vec![None; slots.iter().filter(|(_, _, index)| index.is_some()).count()];
    for param in &method.params {
        let (_, _, index) = param_slot(param, ins, slots)?;
        if let (Some(index), Some(name)) = (index, &param.name) {
            parameter_names[index] = debug_string(builder, Some(name), param.line)?;
        }
    }
    Ok(DebugInfo {
        lines: method.debug_lines.iter().map(|(index, line)| (InsnId(*index as u32), *line)).collect(),
        locals: locals.into_boxed_slice(),
        prologue: method.debug_prologue.map(|index| InsnId(index as u32)),
        epilogue: method.debug_epilogue.map(|index| InsnId(index as u32)),
        parameter_names: Box::new([]),
        prologue_end: method.debug_prologue.map(|index| InsnId(index as u32)),
        epilogue_begin: method.debug_epilogue.map(|index| InsnId(index as u32)),
    })
}

fn lower_local(builder: &mut Builder, local: &AstLocal, registers: u16, ins: u16, slots: &[(u16, &str, Option<usize>)]) -> Result<Local, String> {
    let register = debug_register(&local.register, local.line, registers, ins, slots)?;
    if local.ty.as_deref().is_some_and(|ty| matches!(ty, "J" | "D")) && register + 1 >= registers {
        return Err(format!("line {}: .local {} wide type {} exceeds {registers} registers", local.line, local.register, local.ty.as_deref().unwrap()));
    }
    Ok(Local {
        name: debug_string(builder, local.name.as_deref(), local.line)?,
        ty: local.ty.as_deref().map(|ty| builder.ty(ty)),
        signature: debug_string(builder, local.signature.as_deref(), local.line)?,
        start: InsnId(local.start as u32),
        end: InsnId(local.end as u32),
        register,
    })
}

fn lower_method(
    builder: &mut Builder,
    class_name: &str,
    method: &AstMethod,
    annotation_default: Option<&AstValue>,
) -> Result<Method, String> {
    let open = method
        .signature
        .find('(')
        .ok_or_else(|| format!("bad method signature '{}'", method.signature))?;
    let reference = format!("{class_name}->{}", method.signature);
    let reference = builder.method(&reference)?;
    let (params, _) = split_signature(&method.signature[open..])?;
    let flags = access_flags(&method.access)?;
    let param_words: u32 = params
        .iter()
        .map(|p| if matches!(*p, "J" | "D") { 2 } else { 1 })
        .sum();
    let ins = u16::try_from(param_words + u32::from(flags & 0x8 == 0))
        .map_err(|_| format!("method {} has too many parameter words", method.signature))?;
    let registers = match (method.registers, method.locals) {
        (Some(registers), _) => registers,
        (None, Some(locals)) => locals.checked_add(ins).ok_or_else(|| {
            format!("method {} .locals {locals} plus ins {ins} overflows", method.signature)
        })?,
        (None, None) => ins,
    };
    let mut seen_labels = HashSet::new();
    for (name, _) in &method.labels {
        if !seen_labels.insert(name) {
            return Err(format!(
                "duplicate label ':{name}' in method {}",
                method.signature
            ));
        }
    }
    if flags & 0x500 != 0 && !method.insns.is_empty() {
        return Err(format!(
            "{} method {} has a body of {} instructions",
            if flags & 0x400 != 0 { "abstract" } else { "native" },
            method.signature,
            method.insns.len()
        ));
    }
    if registers < ins {
        return Err(format!(
            "method {} registers {registers} is below ins {ins}",
            method.signature
        ));
    }
    let annotations = builder.annotations(&method.annotations)?;
    let annotation_default = annotation_default.map(|value| builder.ast_value(value)).transpose()?;
    let mut tries = Vec::new();
    for item in &method.tries {
        let mut handlers = Vec::new();
        for handler in &item.handlers {
            handlers.push(Handler {
                catch: handler.catch.as_deref().map(|ty| builder.ty(ty)),
                target: InsnId(handler.target as u32),
            });
        }
        tries.push(Try {
            start: InsnId(item.start as u32),
            end: InsnId(item.end as u32),
            handlers: handlers.into_boxed_slice(),
        });
    }
    let mut slots: Vec<(u16, &str, Option<usize>)> = Vec::new();
    let mut word = 0u16;
    if flags & 0x8 == 0 {
        slots.push((word, class_name, None));
        word += 1;
    }
    for (index, param) in params.iter().enumerate() {
        slots.push((word, param, Some(index)));
        word += if matches!(*param, "J" | "D") { 2 } else { 1 };
    }
    let debug = lower_debug(builder, method, registers, ins, &slots, flags & 0x500 == 0)?;
    let mut parameter_annotations: Vec<Vec<Annotation>> = vec![Vec::new(); params.len()];
    let mut parameter_names: Vec<Option<StringId>> = vec![None; params.len()];
    for param in &method.params {
        let number: u16 = param.register[1..]
            .parse()
            .map_err(|_| format!("bad .param register '{}'", param.register))?;
        let Some(slot) = slots.iter().position(|(slot, _, _)| *slot == number) else {
            return Err(format!(
                "line {}: .param {} does not name a parameter register",
                param.line, param.register
            ));
        };
        let index = if flags & 0x8 == 0 {
            slot.checked_sub(1)
        } else {
            Some(slot)
        };
        if !param.annotations.is_empty() {
            let Some(index) = index else {
                return Err(format!(
                    "line {}: parameter annotations on {} name the receiver, which has no parameter slot",
                    param.line, param.register
                ));
            };
            parameter_annotations[index].extend(builder.annotations(&param.annotations)?);
        }
        let Some(name) = &param.name else {
            continue;
        };
        let name = builder.string(&unescape(name)?);
        if let Some(index) = index {
            parameter_names[index] = Some(name);
        }
    }
    let debug = DebugInfo {
        lines: debug.lines,
        locals: debug.locals,
        prologue: debug.prologue,
        epilogue: debug.epilogue,
        parameter_names: parameter_names.into_boxed_slice(),
        prologue_end: debug.prologue_end,
        epilogue_begin: debug.epilogue_begin,
    };
    let code = if flags & 0x500 != 0 {
        None
    } else {
        let mut lower = Lower {
            builder,
            registers,
            ins,
            labels: method
                .labels
                .iter()
                .map(|(name, index)| (name.clone(), *index as u32))
                .collect(),
            ast_payloads: &method.payloads,
            payloads: Vec::new(),
            register_lists: RegisterLists::default(),
            outs: 0,
        };
        let mut insns = Vec::new();
        for insn in &method.insns {
            insns.push(
                lower
                    .insn(&insn.mnemonic, &insn.operands)
                    .map_err(|e| format!("line {}: {e}", insn.line))?,
            );
        }
        Some(std::sync::Arc::new(Code {
            registers,
            ins,
            outs: lower.outs,
            insns: insns.into_boxed_slice(),
            payloads: lower.payloads.into(),
            register_lists: lower.register_lists.into_boxed_slice(),
            tries: tries.into(),
            debug,
        }))
    };
    Ok(Method {
        reference,
        access_flags: flags,
        code,
        annotations,
        parameter_annotations: parameter_annotations.into_iter().map(Vec::into_boxed_slice).collect(),
        annotation_default,
    })
}

fn lower_class(builder: &mut Builder, class: &AstClass) -> Result<Class, String> {
    if class.superclass.is_none() && class.name != "Ljava/lang/Object;" {
        return Err(format!("class {} is missing .super", class.name));
    }
    let mut seen_interfaces = HashSet::new();
    for interface in &class.interfaces {
        if !seen_interfaces.insert(interface) {
            return Err(format!("duplicate interface {interface} in class {}", class.name));
        }
    }
    let ty = builder.ty(&class.name);
    let superclass = class.superclass.as_deref().map(|s| builder.ty(s));
    let interfaces: Vec<TypeId> = class.interfaces.iter().map(|i| builder.ty(i)).collect();
    let source_file = class
        .source_file
        .as_deref()
        .map(unescape)
        .transpose()?
        .map(|s| builder.string(&s));
    let annotations = builder.annotations(&class.annotations)?;
    if class.field_annotations.len() != class.fields.len()
        || class.field_initial_values.len() != class.fields.len()
    {
        return Err("field annotations do not align with fields".into());
    }
    let mut static_fields = Vec::new();
    let mut instance_fields = Vec::new();
    let mut seen_fields = HashSet::new();
    for (index, field) in class.fields.iter().enumerate() {
        let (signature, access): (&str, &[String]) =
            match field.iter().position(|word| word == "=") {
                Some(at) if at > 0 => (&field[at - 1], &field[..at - 1]),
                _ => {
                    let (signature, access) = field
                        .split_last()
                        .ok_or_else(|| "empty .field".to_string())?;
                    (signature, access)
                }
            };
        if !seen_fields.insert(signature.to_string()) {
            return Err(format!("duplicate field {signature} in class {}", class.name));
        }
        let flags = access_flags(access)?;
        let reference = builder.field(&format!("{}->{signature}", class.name))?;
        let initial_value = class.field_initial_values[index].as_ref().map(|value| builder.ast_value(value)).transpose()?;
        let field = Field {
            reference,
            access_flags: flags,
            annotations: builder.annotations(&class.field_annotations[index])?,
            initial_value,
        };
        if flags & 0x8 != 0 {
            static_fields.push(field);
        } else {
            instance_fields.push(field);
        }
    }
    let mut direct_methods = Vec::new();
    let mut virtual_methods = Vec::new();
    let defaults: HashMap<&str, &AstValue> = class.annotations.iter()
        .find(|annotation| annotation.ty == "Ldalvik/annotation/AnnotationDefault;")
        .and_then(|annotation| annotation.elements.iter().find(|(name, _)| name == "value"))
        .and_then(|(_, value)| match value {
            AstValue::Annotation(defaults) => Some(defaults.elements.iter().map(|(name, value)| (name.as_str(), value)).collect()),
            _ => None,
        })
        .unwrap_or_default();
    let mut seen_methods = HashSet::new();
    for method in &class.methods {
        let name = &method.signature[..method.signature.find('(').unwrap()];
        let lowered = lower_method(
            builder,
            &class.name,
            method,
            defaults.get(name).copied(),
        )?;
        if lowered.access_flags & 0xa != 0 || name.starts_with('<') {
            direct_methods.push(lowered);
        } else {
            virtual_methods.push(lowered);
        }
    }
    Ok(Class {
        ty,
        access_flags: access_flags(&class.access)?,
        superclass,
        interfaces: interfaces.into_boxed_slice(),
        source_file,
        static_fields: static_fields.into_boxed_slice(),
        instance_fields: instance_fields.into_boxed_slice(),
        direct_methods: direct_methods.into_boxed_slice(),
        virtual_methods: virtual_methods.into_boxed_slice(),
        annotations,
    })
}

pub fn lower(classes: &[AstClass]) -> Result<Program, String> {
    if classes.is_empty() { return Err("no classes to lower".into()); }
    let mut builder = Builder::default();
    let mut lowered = Vec::with_capacity(classes.len());
    for class in classes { lowered.push(lower_class(&mut builder, class).map_err(|e| format!("{}: {e}", class.name))?); }
    let program = Program {
        strings: builder.strings.into_boxed_slice(),
        types: builder.types.into_boxed_slice(),
        protos: builder.protos.into_boxed_slice(),
        fields: builder.fields.into_boxed_slice(),
        methods: builder.methods.into_boxed_slice(),
        method_handles: builder.method_handles.into_boxed_slice(),
        call_sites: builder.call_sites.into_boxed_slice(),
        classes: lowered.into_boxed_slice(),
    };
    program.validate()?;
    Ok(program)
}

#[cfg(test)]
mod tests {
    use super::super::parser::parse_all;
    use super::*;

    #[test]
    fn hello_lowers_to_canonical_ir() {
        let program = lower(&parse_all(include_str!("../../../tests/fixtures/ir/Hello.smali")).unwrap()).unwrap();
        let class = &program.classes[0];
        assert_eq!(class.direct_methods.len(), 2);
        let main = &class.direct_methods[1];
        let code = main.code.as_ref().unwrap();
        assert_eq!((code.registers, code.ins, code.outs), (3, 1, 2));
        assert_eq!(
            code.insns.iter().map(|i| i.op).collect::<Vec<_>>(),
            [Op::StaticGet, Op::ConstString, Op::Invoke, Op::Return]
        );
        assert_eq!(code.register_lists[0].iter().collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn range_invoke_over_five_registers_lowers() {
        let source = ".class Lx;\n.super Ljava/lang/Object;\n.method public static main()V\n.registers 12\ninvoke-static/range {v2..v10}, Lx;->target(IIIIIIIII)V\nreturn-void\n.end method\n";
        let program = lower(&parse_all(source).unwrap()).unwrap();
        let code = program.classes[0].direct_methods[0].code.as_ref().unwrap();
        assert!(code.insns[0].is_range());
        let list = code.register_lists[code.insns[0].aux as usize];
        assert_eq!(list.len(), 9);
        assert_eq!(list.iter().collect::<Vec<_>>(), (2..11).collect::<Vec<_>>());
    }

    #[test]
    fn arithmetic_families_lower() {
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f(II)I\n.registers 4\nadd-int v0, p0, p1\nmul-long/2addr v0, v1\nadd-double v2, v2, v0\nneg-int v1, v0\nint-to-short v1, v1\nadd-int/lit16 v1, v0, 0x1234\nrsub-int v1, v0, 0x1\nushr-int/lit8 v1, v0, 0x2\nreturn v1\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let code = program.classes[0].direct_methods[0].code.as_ref().unwrap();
        let got: Vec<_> = code
            .insns
            .iter()
            .map(|i| (i.op, i.dst, i.src, i.subop(), i.aux_reg()))
            .collect();
        assert_eq!(
            got,
            [
                (Op::Binary, 0, 2, 0, 3),
                (Op::Binary, 0, 0, 13, 1),
                (Op::Binary, 2, 2, 27, 0),
                (Op::Unary, 1, 0, 0, 0),
                (Op::Unary, 1, 1, 20, 0),
                (Op::BinaryLit, 1, 0x1234, 0, 0),
                (Op::BinaryLit, 1, 1, 1, 0),
                (Op::BinaryLit, 1, 2, 18, 0),
                (Op::Return, 1, 0, 0, 0),
            ]
        );
    }

    #[test]
    fn array_family_lowers() {
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f([I[I)[I\n.registers 4\naget v0, p0, v1\naget-wide v0, p0, v1\naput-object v0, p1, v1\naput-short v0, p1, v1\nfilled-new-array {v0, v1}, [I\nfilled-new-array/range {v0 .. v1}, [Ljava/lang/String;\nreturn-object v0\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let code = program.classes[0].direct_methods[0].code.as_ref().unwrap();
        let got: Vec<_> = code
            .insns
            .iter()
            .map(|i| (i.op, i.dst, i.src, i.subop(), i.aux_reg()))
            .collect();
        assert_eq!(
            got[..4],
            [
                (Op::ArrayGet, 0, 2, 0, 1),
                (Op::ArrayGet, 0, 2, 1, 1),
                (Op::ArrayPut, 0, 3, 2, 1),
                (Op::ArrayPut, 0, 3, 6, 1),
            ]
        );
        assert_eq!(got[4].0, Op::FilledNewArray);
        assert_eq!(got[4].1, 0);
        assert_eq!(got[5].0, Op::FilledNewArray);
        assert_eq!(got[5].1, RANGE_BIT);
        assert_eq!(code.register_lists[0].iter().collect::<Vec<_>>(), [0, 1]);
        assert_eq!(code.register_lists[1].iter().collect::<Vec<_>>(), [0, 1]);
    }

    #[test]
    fn compare_family_lowers() {
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f(JFFDD)I\n.registers 9\ncmp-long v0, p0, p2\ncmpl-float v0, p2, p3\ncmpg-float v0, p3, p2\ncmpl-double v0, p4, p6\ncmpg-double v0, p6, p4\nreturn v0\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let code = program.classes[0].direct_methods[0].code.as_ref().unwrap();
        let got: Vec<_> = code
            .insns
            .iter()
            .map(|i| (i.op, i.dst, i.src, i.subop(), i.aux_reg()))
            .collect();
        assert_eq!(
            got,
            [
                (Op::Compare, 0, 1, 0, 3),
                (Op::Compare, 0, 3, 1, 4),
                (Op::Compare, 0, 4, 2, 3),
                (Op::Compare, 0, 5, 3, 7),
                (Op::Compare, 0, 7, 4, 5),
                (Op::Return, 0, 0, 0, 0),
            ]
        );
    }

    #[test]
    fn invoke_and_const_method_family_lowers() {
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 4\ninvoke-polymorphic {v0, v1}, Ljava/lang/invoke/MethodHandle;->invoke([Ljava/lang/Object;)Ljava/lang/Object;, (I)Ljava/lang/Object;\ninvoke-polymorphic/range {v0 .. v1}, Ljava/lang/invoke/MethodHandle;->invokeExact([Ljava/lang/Object;)Ljava/lang/Object;, (I)Ljava/lang/Object;\ninvoke-custom {v0}, site(I)V, invoke-static@Lx;->boot(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;, \"arg\", 0x7\ninvoke-custom/range {v0 .. v0}, site2(I)V, invoke-static@Lx;->boot(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;\nconst-method-handle v2, invoke-static@Lx;->boot(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;\nconst-method-handle v2, static-get@Lx;->field:I\nconst-method-type v3, (II)I\nreturn-void\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let code = program.classes[0].direct_methods[0].code.as_ref().unwrap();
        let ops: Vec<_> = code.insns.iter().map(|i| (i.op, i.dst)).collect();
        assert_eq!(
            ops,
            [
                (Op::InvokePolymorphic, 0),
                (Op::InvokePolymorphic, RANGE_BIT),
                (Op::InvokeCustom, 0),
                (Op::InvokeCustom, RANGE_BIT),
                (Op::ConstMethodHandle, 2),
                (Op::ConstMethodHandle, 2),
                (Op::ConstMethodType, 3),
                (Op::Return, 0),
            ]
        );
        assert_eq!(code.register_lists.len(), 4);
        assert_eq!(code.register_lists[0].iter().collect::<Vec<_>>(), [0, 1]);
        assert!(matches!(
            code.payloads[0],
            Payload::InvokePolymorphic { registers: RegisterListId(0), .. }
        ));
        assert_eq!(program.method_handles.len(), 2);
        assert_eq!(program.method_handles[0].kind, 4);
        assert_eq!(program.method_handles[1].kind, 1);
        assert_eq!(program.call_sites.len(), 2);
        assert_eq!(program.call_sites[0].args.len(), 2);
        assert!(matches!(
            program.call_sites[0].args[1],
            AnnotationValue::Int(7)
        ));
        assert_eq!(code.insns[4].src, 0);
        assert_eq!(code.insns[5].src, 1);
    }

    #[test]
    fn high16_masks_instead_of_shifting() {
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 2\nconst/high16 v0, -2147483648\nconst/high16 v0, 0x12345678\nconst-wide/high16 v0, 0x123456789abcdef0L\nreturn-void\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let code = program.classes[0].direct_methods[0].code.as_ref().unwrap();
        assert_eq!(code.insns[0].src, 0x8000_0000);
        assert_eq!(code.insns[0].src as i32, -2147483648);
        assert_eq!(code.insns[1].src, 0x1234_0000);
        assert_eq!(code.payloads[0], Payload::WideConst(0x1234_0000_0000_0000));
    }

    #[test]
    fn switch_and_fill_payloads_lower() {
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f(I)I\n.registers 2\npacked-switch p0, :pswitch\nconst/4 v0, 0x0\nreturn v0\n:one\nconst/4 v0, 0x1\nreturn v0\n:two\nconst/4 v0, 0x2\nreturn v0\n:pswitch\n.packed-switch 0x1\n:one\n:two\n.end packed-switch\n.end method\n.method public static g(I)I\n.registers 2\nsparse-switch p0, :sswitch\nconst/4 v0, 0x0\nreturn v0\n:big\nconst/4 v0, 0x1\nreturn v0\n:sswitch\n.sparse-switch\n-0x5 -> :big\n0x64 -> :big\n.end sparse-switch\n.end method\n.method public static h()[I\n.registers 2\nfill-array-data v0, :data\nreturn-object v0\n:data\n.array-data 4\n0x7\n0x8\n.end array-data\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let methods = &program.classes[0].direct_methods;
        let packed = methods[0].code.as_ref().unwrap();
        assert_eq!(
            (packed.insns[0].op, packed.insns[0].dst, packed.insns[0].src),
            (Op::Switch, 1, 0)
        );
        assert_eq!(
            packed.payloads[0],
            Payload::PackedSwitch {
                first_key: 1,
                targets: vec![InsnId(3), InsnId(5)].into_boxed_slice(),
            }
        );
        let sparse = methods[1].code.as_ref().unwrap();
        assert_eq!(sparse.insns[0].op, Op::Switch);
        assert_eq!(
            sparse.payloads[0],
            Payload::SparseSwitch {
                keys: vec![-5, 100].into_boxed_slice(),
                targets: vec![InsnId(3), InsnId(3)].into_boxed_slice(),
            }
        );
        let fill = methods[2].code.as_ref().unwrap();
        assert_eq!(
            (fill.insns[0].op, fill.insns[0].dst, fill.insns[0].src),
            (Op::FillArrayData, 0, 0)
        );
        assert_eq!(
            fill.payloads[0],
            Payload::FillArray {
                element_width: 4,
                size: 2,
                data: vec![7, 0, 0, 0, 8, 0, 0, 0].into_boxed_slice(),
            }
        );
        for mnemonic in ["packed-switch", "sparse-switch", "fill-array-data"] {
            let class = parse_all(&format!(".class Lx;\n.super Ljava/lang/Object;\n.method public static main()V\n.registers 1\n{mnemonic} v0, :x\nreturn-void\n.end method\n")).unwrap();
            assert!(lower(&class).unwrap_err().contains(mnemonic));
        }
    }

    #[test]
    fn tries_annotations_and_param_names_lower() {
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.annotation runtime LMeta;\n    b = 0x1t\n    kind = .enum LKind;->FAST:LKind;\n    nested = .subannotation LInner;\n        flag = true\n    .end subannotation\n.end annotation\n.field public count:I\n.annotation build LMeta;\n.end annotation\n.end field\n.method public static f(ILjava/lang/String;)V\n.registers 3\n.annotation system LMeta;\n.end annotation\n.param p0, \"count\"\n.param p1, \"name\"\n.try_start :try\nnop\n.try_end :end\nreturn-void\n:handler\nmove-exception v0\nreturn-void\n:all\nmove-exception v0\nreturn-void\n.catch Ljava/lang/Exception; {:try .. :end} :handler\n.catchall {:try .. :end} :all\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let class = &program.classes[0];
        assert_eq!(class.annotations[0].visibility, 1);
        let elements = &class.annotations[0].elements;
        assert_eq!(
            elements
                .iter()
                .map(|(name, _)| program.strings[name.index()].as_ref())
                .collect::<Vec<_>>(),
            ["b", "kind", "nested"]
        );
        assert!(matches!(elements[0].1, AnnotationValue::Byte(1)));
        assert!(matches!(elements[1].1, AnnotationValue::Enum(_)));
        let AnnotationValue::Annotation(nested) = &elements[2].1 else {
            panic!("nested annotation missing")
        };
        assert_eq!(nested.visibility, 0);
        assert_eq!(class.instance_fields[0].annotations[0].visibility, 0);
        let method = &class.direct_methods[0];
        assert_eq!(method.annotations[0].visibility, 2);
        let code = method.code.as_ref().unwrap();
        assert_eq!(code.tries.len(), 1);
        assert_eq!(
            (code.tries[0].start, code.tries[0].end),
            (InsnId(0), InsnId(1))
        );
        assert_eq!(code.tries[0].handlers.len(), 2);
        assert!(code.tries[0].handlers[0].catch.is_some());
        assert_eq!(code.tries[0].handlers[0].target, InsnId(2));
        assert_eq!(code.tries[0].handlers[1].catch, None);
        assert_eq!(code.tries[0].handlers[1].target, InsnId(4));
        let locals = &code.debug.locals;
        assert_eq!(locals.len(), 2);
        assert_eq!(
            (
                program.strings[locals[0].name.unwrap().index()].as_ref(),
                locals[0].register,
                locals[0].start,
                locals[0].end
            ),
            ("count", 1, InsnId(0), InsnId(6))
        );
        assert_eq!(
            (
                program.strings[locals[1].name.unwrap().index()].as_ref(),
                locals[1].register
            ),
            ("name", 2)
        );
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f(I)V\n.registers 2\n.param p0\n.annotation runtime LMeta;\n.end annotation\n.end param\nreturn-void\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        assert_eq!(program.classes[0].direct_methods[0].parameter_annotations[0][0].visibility, 1);
    }

    #[test]
    fn parameter_annotations_fill_aligned_slots() {
        let class = parse_all(".class public abstract Lx;\n.super Ljava/lang/Object;\n.method public f(JI)V\n.registers 5\n.param p3, \"count\"\n.annotation runtime LMeta;\n    value = 0x7\n.end annotation\n.end param\n.param p0, \"this\"\n.param p1, \"wide\"\nreturn-void\n.end method\n.method public static g(ILjava/lang/String;J)V\n.registers 5\n.param p2\n.annotation build LMeta;\n    value = \"wide\"\n.end annotation\n.end param\n.param p0\n.annotation system LMeta;\n    flag = true\n.end annotation\n.end param\nreturn-void\n.end method\n.method public abstract a(I)V\n.param p1\n.annotation runtime LMeta;\n.end annotation\n.end param\n.end method\n.method public static native n(I)V\n.param p0\n.annotation build LMeta;\n.end annotation\n.end param\n.end method\n.method public constructor <init>(I)V\n.registers 3\n.param p1, \"count\"\n.annotation runtime LMeta;\n.end annotation\n.end param\nreturn-void\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let class = &program.classes[0];
        let f = &class.virtual_methods[0];
        assert_eq!(f.parameter_annotations.len(), 2);
        assert!(f.parameter_annotations[0].is_empty());
        assert_eq!(f.parameter_annotations[1][0].visibility, 1);
        assert!(matches!(f.parameter_annotations[1][0].elements[0].1, AnnotationValue::Int(7)));
        let g = &class.direct_methods[0];
        assert_eq!(g.parameter_annotations.iter().map(|a| a.len()).collect::<Vec<_>>(), [1, 0, 1]);
        assert_eq!((g.parameter_annotations[0][0].visibility, g.parameter_annotations[2][0].visibility), (2, 0));
        assert!(matches!(g.parameter_annotations[0][0].elements[0].1, AnnotationValue::Boolean(true)));
        assert!(matches!(g.parameter_annotations[2][0].elements[0].1, AnnotationValue::String(_)));
        let a = &class.virtual_methods[1];
        assert_eq!((a.code.is_none(), a.parameter_annotations[0][0].visibility), (true, 1));
        let n = &class.direct_methods[1];
        assert_eq!((n.code.is_none(), n.parameter_annotations[0][0].visibility), (true, 0));
        let init = &class.direct_methods[2];
        assert_eq!(init.parameter_annotations[0][0].visibility, 1);
        for (source, error) in [
            (".class Lx;\n.method public f(I)V\n.registers 3\n.param p0\n.annotation runtime LMeta;\n.end annotation\n.end param\nreturn-void\n.end method\n", "Lx;: line 4: parameter annotations on p0 name the receiver, which has no parameter slot"),
            (".class Lx;\n.method public static f(J)V\n.registers 3\n.param p1\n.annotation runtime LMeta;\n.end annotation\n.end param\nreturn-void\n.end method\n", "Lx;: line 4: .param p1 is the second half of a wide parameter"),
            (".class Lx;\n.method public f(J)V\n.registers 4\n.param p2\nreturn-void\n.end method\n", "Lx;: line 4: .param p2 is the second half of a wide parameter"),
            (".class Lx;\n.method public static f(I)V\n.registers 2\n.param p1\n.annotation runtime LMeta;\n.end annotation\n.end param\nreturn-void\n.end method\n", "Lx;: line 4: .param p1 is out of range (1 parameter words)"),
            (".class public abstract Lx;\n.method public abstract f(I)V\n.param p2\n.end method\n", "Lx;: line 3: .param p2 is out of range (2 parameter words)"),
            (".class Lx;\n.method public static native f(J)V\n.param p1\n.end method\n", "Lx;: line 3: .param p1 is the second half of a wide parameter"),
        ] {
            let class = parse_all(source).unwrap();
            assert_eq!(lower(&class).unwrap_err(), error, "{source}");
        }
    }

    #[test]
    fn integer_literal_grammar_is_pinned() {
        for (text, want) in [("0", 0), ("010", 10), ("+5", 5), ("+-5", -5), ("-+5", -5), ("--5", 5), ("++5", 5), ("-0x10", -16), ("0x7fffffffffffffff", i64::MAX), ("9223372036854775807", i64::MAX), ("5LL", 5), ("5l", 5), ("-5L", -5)] {
            assert_eq!(parse_int(text).unwrap(), want, "{text}");
        }

        // Named gap: i64::MIN is rejected today in both forms. It
        // flips only on a direct decision to accept it.
        for text in ["0X10", "0b10", "0o10", "1_000", "-", "+", "0x", "9223372036854775808", "-9223372036854775808", "-0x8000000000000000", "170141183460469231731687303715884105728"] {
            assert_eq!(parse_int(text).unwrap_err(), format!("bad integer '{text}'"), "{text}");
        }

        assert_eq!(parse_int("5xLL").unwrap_err(), "bad integer '5x'");
        assert_eq!(parse_int("L").unwrap_err(), "bad integer ''");
    }

    #[test]
    fn integer_truncation_is_pinned() {
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 2\nconst v0, 4294967296\nconst/4 v0, 0x1234\nadd-int/lit8 v0, v0, 4294967296\nconst-wide v0, 9223372036854775807L\nreturn-void\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let code = program.classes[0].direct_methods[0].code.as_ref().unwrap();
        assert_eq!(code.insns[0].src, 0);
        assert_eq!(code.insns[1].src, 0x1234);
        assert_eq!(code.insns[2].src, 0);
        assert_eq!(code.payloads[0], Payload::WideConst(i64::MAX));

        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 2\nconst-wide v0, -9223372036854775808L\nreturn-void\n.end method\n").unwrap();
        assert_eq!(lower(&class).unwrap_err(), "Lx;: line 5: bad integer '-9223372036854775808'");
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 2\nconst-wide v0, -9223372036854775808L\nreturn-void\n.end method\n").unwrap();
        assert_eq!(lower(&class).unwrap_err(), "Lx;: line 5: bad integer '-9223372036854775808'");
    }

    #[test]
    fn call_site_arg_kinds_are_pinned() {
        let mut builder = Builder::default();
        assert_eq!(builder.annotation_value("null").unwrap(), AnnotationValue::Null);
        assert_eq!(builder.annotation_value("true").unwrap(), AnnotationValue::Boolean(true));
        assert_eq!(builder.annotation_value("false").unwrap(), AnnotationValue::Boolean(false));
        let AnnotationValue::String(id) = builder.annotation_value("\"a\\n\"").unwrap() else { panic!("string arg") };
        assert_eq!(&*builder.strings[id.index()], "a\n");
        assert_eq!(builder.annotation_value("'a'").unwrap(), AnnotationValue::Char(97));
        assert_eq!(builder.annotation_value("0x7").unwrap(), AnnotationValue::Int(7));
        assert_eq!(builder.annotation_value("-3L").unwrap(), AnnotationValue::Long(-3));
        assert_eq!(builder.annotation_value("1.5f").unwrap(), AnnotationValue::Float(1.5));
        assert_eq!(builder.annotation_value("2.5").unwrap(), AnnotationValue::Double(2.5));
        let AnnotationValue::Type(id) = builder.annotation_value("Lx;").unwrap() else { panic!("type arg") };
        assert_eq!(&*builder.strings[builder.types[id.index()].index()], "Lx;");
        let AnnotationValue::Field(id) = builder.annotation_value("Lx;->f:I").unwrap() else { panic!("field arg") };
        assert_eq!(&*builder.strings[builder.fields[id.index()].name.index()], "f");
        // Proto and handle args are stored as Long ids, matching the
        // dex frontend. This is load-bearing for the central step.
        assert_eq!(builder.annotation_value("(I)V").unwrap(), AnnotationValue::Long(0));
        assert_eq!(builder.protos.len(), 1);
        assert_eq!(builder.annotation_value("invoke-static@Lx;->boot()V").unwrap(), AnnotationValue::Long(0));
        assert_eq!(builder.method_handles.len(), 1);
        // Named gaps at current rejection: char escape and the
        // byte, short, and char suffixes have no arm in this copy.
        for (text, error) in [("'\\n'", "bad char literal ''\\n''"), ("1t", "bad integer '1t'"), ("1s", "bad integer '1s'"), ("97c", "bad integer '97c'")] {
            assert_eq!(builder.annotation_value(text).unwrap_err(), error, "{text}");
        }
    }

    #[test]
    fn annotation_value_drift_is_pinned() {
        let mut builder = Builder::default();
        // Named gaps, current behavior: each row flips only under a
        // direct decision, preserve-exact is the alternative.
        assert_eq!(builder.annotation_value("4294967296").unwrap(), AnnotationValue::Int(0));
        assert_eq!(builder.annotation_value("1.5F").unwrap(), AnnotationValue::Float(1.5));
        assert_eq!(builder.annotation_value("1e40f").unwrap(), AnnotationValue::Float(f32::INFINITY));
        assert_eq!(builder.annotation_value("Infinity").unwrap_err(), "bad integer 'Infinity'");
        assert_eq!(builder.annotation_value("NaN").unwrap_err(), "bad integer 'NaN'");
        let AnnotationValue::Type(id) = builder.annotation_value("Lx").unwrap() else { panic!("type arg") };
        assert_eq!(&*builder.strings[builder.types[id.index()].index()], "Lx");
        let AnnotationValue::Field(id) = builder.annotation_value("Lx;->f:").unwrap() else { panic!("field arg") };
        assert_eq!(&*builder.strings[builder.types[builder.fields[id.index()].ty.index()].index()], "");
    }

    #[test]
    fn annotation_round_trip_shape_is_pinned() {
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.annotation build LMeta;\n    z = 0x1\n    a = \"two\"\n    nested = .subannotation LInner;\n        flag = true\n    .end subannotation\n.end annotation\n.annotation runtime LMeta;\n.end annotation\n.annotation system LMeta;\n.end annotation\n.annotation runtime LAnnotationDefault;\n    value = 0x2\n.end annotation\n").unwrap();
        let program = lower(&class).unwrap();
        let annotations = &program.classes[0].annotations;
        assert_eq!(annotations.iter().map(|a| a.visibility).collect::<Vec<_>>(), [0, 1, 2, 1]);
        assert_eq!(annotations[0].elements.iter().map(|(name, _)| program.strings[name.index()].as_ref()).collect::<Vec<_>>(), ["z", "a", "nested"]);
        let AnnotationValue::Annotation(nested) = &annotations[0].elements[2].1 else { panic!("nested annotation") };
        assert_eq!(nested.visibility, 0);
        // AnnotationDefault stays a plain annotation at parse time,
        // not merged into anything.
        assert_eq!(&*program.strings[program.types[annotations[3].ty.index()].index()], "LAnnotationDefault;");
        assert_eq!(annotations[3].elements.len(), 1);
        let duplicate = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.annotation runtime LMeta;\n    a = 0x1\n    a = 0x2\n.end annotation\n").unwrap_err();
        assert_eq!(duplicate.message, "duplicate annotation element 'a'");
        assert_eq!(duplicate.line, 5);
    }

    #[test]
    fn annotation_nesting_has_no_cap_today() {
        // Current behavior pinned as is: no depth cap in the smali
        // parser or ast_value. A cap is a separate decision.
        let depth = 80;
        let mut text = String::from(".class Lx;\n.super Ljava/lang/Object;\n.annotation runtime LMeta;\n");
        for level in 0..depth {
            text.push_str(&format!("{}n{level} = .subannotation LInner;\n", " ".repeat(level + 1)));
        }
        text.push_str("flag = true\n");
        for _ in 0..depth {
            text.push_str(".end subannotation\n");
        }
        text.push_str(".end annotation\n");
        let program = lower(&parse_all(&text).unwrap()).unwrap();
        let mut annotation = &program.classes[0].annotations[0];
        for _ in 0..depth {
            let AnnotationValue::Annotation(next) = &annotation.elements[0].1 else { panic!("nested annotation") };
            annotation = next;
        }
        assert_eq!(annotation.elements[0].1, AnnotationValue::Boolean(true));
    }


    fn lower_one(mnemonic: &str, ops: &[&str]) -> Result<Insn, String> {
        let mut builder = Builder::default();
        let mut lower = Lower {
            builder: &mut builder,
            registers: 8,
            ins: 0,
            labels: HashMap::from([("target".to_string(), 7)]),
            ast_payloads: &[],
            payloads: Vec::new(),
            register_lists: RegisterLists::default(),
            outs: 0,
        };
        lower.insn(mnemonic, &ops.iter().map(|op| op.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn tail_mnemonics_are_pinned() {
        // All 42 tail names, minimal operands, exact
        // (Op, dst, src, aux). Aliases collapse to identical IR.
        type Case<'a> = (&'a str, &'a [&'a str], (Op, u16, u32, u32));
        let cases: &[Case] = &[
            ("nop", &[], (Op::Nop, 0, 0, 0)),
            ("move", &["v1", "v2"], (Op::Move, 1, 2, 0)),
            ("move/from16", &["v1", "v2"], (Op::Move, 1, 2, 0)),
            ("move/16", &["v1", "v2"], (Op::Move, 1, 2, 0)),
            ("move-wide", &["v1", "v2"], (Op::Move, 1, 2, 1)),
            ("move-wide/from16", &["v1", "v2"], (Op::Move, 1, 2, 1)),
            ("move-wide/16", &["v1", "v2"], (Op::Move, 1, 2, 1)),
            ("move-object", &["v1", "v2"], (Op::Move, 1, 2, 2)),
            ("move-object/from16", &["v1", "v2"], (Op::Move, 1, 2, 2)),
            ("move-object/16", &["v1", "v2"], (Op::Move, 1, 2, 2)),
            ("move-result", &["v1"], (Op::MoveResult, 1, 0, 0)),
            ("move-result-wide", &["v1"], (Op::MoveResult, 1, 0, 1)),
            ("move-result-object", &["v1"], (Op::MoveResult, 1, 0, 2)),
            ("move-exception", &["v1"], (Op::MoveException, 1, 0, 2)),
            ("return-void", &[], (Op::Return, 0, 0, 3)),
            ("return", &["v1"], (Op::Return, 1, 0, 0)),
            ("return-wide", &["v1"], (Op::Return, 1, 0, 1)),
            ("return-object", &["v1"], (Op::Return, 1, 0, 2)),
            ("const/4", &["v1", "0x1234"], (Op::Const, 1, 0x1234, 0)),
            ("const/16", &["v1", "0x12345678"], (Op::Const, 1, 0x12345678, 0)),
            ("const", &["v1", "-1"], (Op::Const, 1, u32::MAX, 0)),
            ("const/high16", &["v1", "0x12345678"], (Op::Const, 1, 0x12340000, 0)),
            ("const-wide/16", &["v1", "0x1234"], (Op::Const, 1, 0, 0)),
            ("const-wide/32", &["v1", "0x12345678"], (Op::Const, 1, 0, 0)),
            ("const-wide", &["v1", "0x123456789abcdef0L"], (Op::Const, 1, 0, 0)),
            ("const-wide/high16", &["v1", "0x123456789abcdef0L"], (Op::Const, 1, 0, 0)),
            ("const-string", &["v1", "\"hi\""], (Op::ConstString, 1, 0, 0)),
            ("const-string/jumbo", &["v1", "\"hi\""], (Op::ConstString, 1, 0, 0)),
            ("const-class", &["v1", "Lx;"], (Op::ConstClass, 1, 0, 0)),
            ("new-instance", &["v1", "Lx;"], (Op::NewInstance, 1, 0, 0)),
            ("const-method-handle", &["v1", "static-get@Lx;->f:I"], (Op::ConstMethodHandle, 1, 0, 0)),
            ("const-method-type", &["v1", "(I)V"], (Op::ConstMethodType, 1, 0, 0)),
            ("check-cast", &["v1", "Lx;"], (Op::CheckCast, 1, 0, 2)),
            ("instance-of", &["v1", "v2", "Lx;"], (Op::InstanceOf, 1, 0, 2)),
            ("array-length", &["v1", "v2"], (Op::ArrayLength, 1, 2, 0)),
            ("new-array", &["v1", "v2", "[I"], (Op::NewArray, 1, 0, 2)),
            ("throw", &["v1"], (Op::Throw, 0, 1, 0)),
            ("monitor-enter", &["v1"], (Op::Monitor, 0, 1, 0)),
            ("monitor-exit", &["v1"], (Op::Monitor, 0, 1, 1)),
            ("goto", &[":target"], (Op::Goto, 0, 7, 0)),
            ("goto/16", &[":target"], (Op::Goto, 0, 7, 0)),
            ("goto/32", &[":target"], (Op::Goto, 0, 7, 0)),
        ];
        assert_eq!(cases.len(), 42);
        for (mnemonic, ops, want) in cases {
            let insn = lower_one(mnemonic, ops).unwrap();
            assert_eq!((insn.op, insn.dst, insn.src, insn.aux), *want, "{mnemonic}");
        }
    }

    #[test]
    fn tail_arity_gaps_are_pinned() {
        // Named gaps at current behavior, not asserted correct:
        // extra operands are silently ignored today, short operand
        // lists panic. Clean errors both directions exist only
        // under a direct arity decision.
        let insn = lower_one("move", &["v1", "v2", "v3"]).unwrap();
        assert_eq!((insn.op, insn.dst, insn.src), (Op::Move, 1, 2));
        let insn = lower_one("nop", &["v1"]).unwrap();
        assert_eq!(insn.op, Op::Nop);
        let panicked = std::panic::catch_unwind(|| lower_one("move", &["v1"]));
        assert!(panicked.is_err(), "short operands panic today");
        // The two arity-checked tail arms already fail cleanly.
        assert_eq!(lower_one("const-method-handle", &["v1"]).unwrap_err(), "const-method-handle expects destination, method-handle, got [\"v1\"]");
        assert_eq!(lower_one("const-method-type", &["v1", "(I)V", "v2"]).unwrap_err(), "const-method-type expects destination, signature, got [\"v1\", \"(I)V\", \"v2\"]");
    }

    #[test]
    fn mnemonic_error_precedence_is_pinned() {
        assert_eq!(lower_one("iget-foo", &["v1", "v2", "Lx;->f:I"]).unwrap_err(), "unsupported smali mnemonic 'iget-foo'");
        assert_eq!(lower_one("move-wdie", &["v1", "v2"]).unwrap_err(), "unsupported smali mnemonic 'move-wdie'");
        // The type is interned before the register is read, and a
        // permissive type text is accepted, so the register error
        // is the one reported.
        assert_eq!(lower_one("instance-of", &["vx", "v2", "Lx"]).unwrap_err(), "bad register 'vx'");
        assert_eq!(lower_one("check-cast", &["vx", "Lx;"]).unwrap_err(), "bad register 'vx'");
        assert_eq!(lower_one("const-string", &["vx", "\"a\\q\""]).unwrap_err(), "bad escape in string \"a\\q\"");
        assert_eq!(lower_one("goto", &[":missing"]).unwrap_err(), "undefined label ':missing'");
    }

    #[test]
    fn earlier_family_spot_pins() {
        for (mnemonic, ops, want) in [
            ("add-int/2addr", &["v1", "v2"][..], (Op::Binary, 1, 1, 2 << 16)),
            ("rsub-int/lit16", &["v1", "v2", "0x10"][..], (Op::BinaryLit, 1, 0x10, 1 | 2 << 16)),
            ("iget-wide", &["v1", "v2", "Lx;->f:J"][..], (Op::InstanceGet, 1, 0, 1 | 2 << 16)),
        ] {
            let insn = lower_one(mnemonic, ops).unwrap();
            assert_eq!((insn.op, insn.dst, insn.src, insn.aux), want, "{mnemonic}");
        }
        let insn = lower_one("invoke-virtual/range", &["{v0", "..", "v1}", "Lx;->f()V"]).unwrap();
        assert_eq!(insn.op, Op::Invoke);
        assert_eq!(insn.dst, INVOKE_RANGE_BIT);
        let insn = lower_one("filled-new-array/range", &["{v0", "..", "v1}", "[I"]).unwrap();
        assert_eq!((insn.op, insn.dst), (Op::FilledNewArray, RANGE_BIT));
    }


    #[test]
    fn smali_id_order_snapshot_is_pinned() {
        // The single interning-order snapshot for cuts 7, 8, and 1.
        // A pure renumbering must fail here even when every
        // semantic test still passes.
        let program = lower(&parse_all(include_str!("../../../tests/fixtures/ir/Hello.smali")).unwrap()).unwrap();
        assert_eq!(
            program.strings.iter().map(|s| s.as_ref()).collect::<Vec<_>>(),
            ["LHello;", "Ljava/lang/Object;", "Hello.java", "V", "<init>", "VL", "[Ljava/lang/String;", "main", "Ljava/lang/System;", "Ljava/io/PrintStream;", "out", "hello", "Ljava/lang/String;", "println"]
        );
        assert_eq!(
            program.types.iter().map(|ty| program.strings[ty.index()].as_ref()).collect::<Vec<_>>(),
            ["LHello;", "Ljava/lang/Object;", "V", "[Ljava/lang/String;", "Ljava/lang/System;", "Ljava/io/PrintStream;", "Ljava/lang/String;"]
        );
        assert_eq!(program.protos.len(), 3);
        assert_eq!(program.fields.len(), 1);
        assert_eq!(program.methods.len(), 4);
    }

    #[test]
    fn debug_lines_locals_and_markers_lower_and_merge_params() {
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public f(JI)V\n.registers 5\n.param p0, \"this\"\n.param p1, \"wide\"\n.param p3, \"count\"\n.prologue\n.line 10\n.local v0, \"tmp\\n\":I, \"sig\\t\"\nnop\n.line 11\n.end local v0\nnop\n.restart local v0\n.local p3, \"again\":I\nnop\n.end local v0\n.end local p3\n.epilogue\nreturn-void\n.line 12\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let code = program.classes[0].virtual_methods[0].code.as_ref().unwrap();
        assert_eq!(&*code.debug.lines, [(InsnId(0), 10), (InsnId(1), 11), (InsnId(4), 12)]);
        assert_eq!((code.debug.prologue, code.debug.epilogue), (Some(InsnId(0)), Some(InsnId(3))));
        let locals = &code.debug.locals;
        assert_eq!(locals.len(), 6);
        let names: Vec<_> = locals.iter().map(|local| program.strings[local.name.unwrap().index()].as_ref()).collect();
        assert_eq!(names, ["this", "wide", "count", "tmp\n", "tmp\n", "again"]);
        assert_eq!(locals.iter().map(|local| local.register).collect::<Vec<_>>(), [1, 2, 4, 0, 0, 4]);
        assert_eq!((locals[3].start, locals[3].end, locals[4].start, locals[4].end, locals[5].start, locals[5].end), (InsnId(0), InsnId(1), InsnId(2), InsnId(3), InsnId(2), InsnId(3)));
        assert_eq!(program.strings[locals[3].signature.unwrap().index()].as_ref(), "sig\t");
        assert_eq!(program.strings[program.types[locals[1].ty.unwrap().index()].index()].as_ref(), "J");
        for (source, error) in [
            (".class Lx;\n.method public static f()V\n.registers 1\n.local v9, \"x\":I\nnop\n.end local v9\nreturn-void\n.end method\n", "Lx;: line 4: .local v9 is out of range (1 registers)"),
            (".class Lx;\n.method public f(J)V\n.registers 3\n.local p2, \"x\":I\nnop\n.end local p2\nreturn-void\n.end method\n", "Lx;: line 4: .local p2 does not name a parameter register"),
            (".class Lx;\n.method public static f(I)V\n.registers 2\n.param p9\nreturn-void\n.end method\n", "Lx;: line 4: .param p9 is out of range (1 parameter words)"),
            (".class Lx;\n.method public abstract f()V\n.line 10\n.end method\n", "Lx;: method f()V has debug info but no code to attach it to"),
            (".class Lx;\n.method public static f()V\n.registers 1\n.local v0, \"x\":J\nnop\n.end local v0\nreturn-void\n.end method\n", "Lx;: line 4: .local v0 wide type J exceeds 1 registers"),
        ] {
            let class = parse_all(source).unwrap();
            assert_eq!(lower(&class).unwrap_err(), error, "{source}");
        }
    }

    #[test]
    fn multiple_classes_share_one_builder_and_tables() {
        let classes = parse_all(".class public La;\n.super Ljava/lang/Object;\n.method public static main()V\n.registers 2\nsget v0, Lb;->count:I\ninvoke-static {}, Lb;->make()I\nmove-result v0\nconst-string v1, \"shared\"\nreturn-void\n.end method\n.class public Lb;\n.super Ljava/lang/Object;\n.field public static count:I\n.method public static make()I\n.registers 1\nconst/4 v0, 0x7\nreturn v0\n.end method\n.method public static text()Ljava/lang/String;\n.registers 1\nconst-string v0, \"shared\"\nreturn-object v0\n.end method\n").unwrap();
        let program = lower(&classes).unwrap();
        let names: Vec<&str> = program.classes.iter().map(|class| program.strings[program.types[class.ty.0 as usize].0 as usize].as_ref()).collect();
        assert_eq!(names, ["La;", "Lb;"]);
        assert_eq!(program.fields.len(), 1);
        assert_eq!(program.classes[1].static_fields[0].reference, FieldId(0));
        assert_eq!(program.methods.len(), 3);
        assert_eq!(program.classes[1].direct_methods[0].reference, MethodId(1));
        assert_eq!(program.strings.iter().filter(|value| value.as_ref() == "shared").count(), 1);
        assert_eq!(program.strings.iter().filter(|value| value.as_ref() == "Lb;").count(), 1);
        assert_eq!(program.types.iter().filter(|ty| program.strings[ty.0 as usize].as_ref() == "Lb;").count(), 1);
    }

    #[test]
    fn lowering_errors_name_the_class() {
        let classes = parse_all(".class La;\n.super Ljava/lang/Object;\n.class Lb;\n.super Ljava/lang/Object;\n.field public static count:I = 0x7\n").unwrap();
        let program = lower(&classes).unwrap();
        assert_eq!(program.classes[1].static_fields[0].initial_value, Some(AnnotationValue::Int(7)));
        assert_eq!(lower(&[]).unwrap_err(), "no classes to lower");
    }

    #[test]
    fn unknown_mnemonic_fails_by_name() {
        let classes = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static main()V\n.registers 1\npacked-switch v0, :x\nreturn-void\n.end method\n").unwrap();
        assert!(lower(&classes).unwrap_err().contains("packed-switch"));
    }

    #[test]
    fn access_flag_bits_are_pinned_exactly() {
        // All 19 words, exact bit each. No smali or dex writer
        // exists, so round-trip stops at smali to IR bits, named.
        for (word, bit) in [
            ("public", 0x1), ("private", 0x2), ("protected", 0x4), ("static", 0x8),
            ("final", 0x10), ("synchronized", 0x20), ("volatile", 0x40), ("bridge", 0x40),
            ("transient", 0x80), ("varargs", 0x80), ("native", 0x100), ("interface", 0x200),
            ("abstract", 0x400), ("strictfp", 0x800), ("synthetic", 0x1000), ("annotation", 0x2000),
            ("enum", 0x4000), ("constructor", 0x10000), ("declared-synchronized", 0x20000),
        ] {
            assert_eq!(access_flags(&[word.to_string()]).unwrap(), bit, "{word}");
        }
        assert_eq!(access_flags(&["bogus".to_string()]).unwrap_err(), "unknown access flag 'bogus'");
        let program = lower(&parse_all(".class public interface abstract annotation LMeta;\n.super Ljava/lang/Object;\n.field public static final enum FAST:LKind;\n.method public varargs bridge g([I)V\n.registers 2\nreturn-void\n.end method\n.method public constructor <init>()V\n.registers 1\nreturn-void\n.end method\n.method public synchronized declared-synchronized h()V\n.registers 1\nreturn-void\n.end method\n").unwrap()).unwrap();
        let class = &program.classes[0];
        assert_eq!(class.access_flags, 0x1 | 0x200 | 0x400 | 0x2000);
        assert_eq!(class.static_fields[0].access_flags, 0x1 | 0x8 | 0x10 | 0x4000);
        let bits: Vec<u32> = class.direct_methods.iter().chain(&class.virtual_methods).map(|m| m.access_flags).collect();
        assert!(bits.contains(&(0x1 | 0x80 | 0x40)), "{bits:x?}");
        assert!(bits.contains(&(0x1 | 0x10000)), "{bits:x?}");
        assert!(bits.contains(&(0x1 | 0x20 | 0x20000)), "{bits:x?}");
    }

    #[test]
    fn descriptor_lowering_gaps_are_pinned() {
        // Current lower copy is permissive where the parser copy
        // is strict. Named gaps for cut 6: strict central
        // behavior flips these only under Farhan's decision.
        let (params, ret) = split_signature("(ZBCSIJFD[ILjava/lang/String;)[Ljava/lang/String;").unwrap();
        assert_eq!(params, ["Z", "B", "C", "S", "I", "J", "F", "D", "[I", "Ljava/lang/String;"]);
        assert_eq!(ret, "[Ljava/lang/String;");
        let shorty: String = std::iter::once(shorty_of(ret)).chain(params.iter().map(|p| shorty_of(p))).collect();
        assert_eq!(shorty, "LZBCSIJFDLL");
        assert_eq!(split_signature("(X)V").unwrap(), (vec!["X"], "V"));
        assert_eq!(split_signature("(V)V").unwrap(), (vec!["V"], "V"));
        let deep = format!("({}I)V", "[".repeat(256));
        assert_eq!(split_signature(&deep).unwrap().0.len(), 1);
        assert_eq!(split_signature("(I").unwrap_err(), "bad signature '(I'");
        assert_eq!(take_type("Lbad").unwrap_err(), "bad type 'Lbad'");
        assert_eq!(take_type("").unwrap_err(), "bad type ''");
        // Empty return reaches shorty_of and panics today.
        let empty = split_signature("()").unwrap();
        assert_eq!(empty, (Vec::<&str>::new(), ""));
        assert!(std::panic::catch_unwind(|| shorty_of("")).is_err());
    }

    #[test]
    fn escape_decoding_edges_are_pinned() {
        assert_eq!(unescape(r#""\t\n\r\"\'\\A""#).unwrap(), "\t\n\r\"'\\A");
        // Named gaps: backslash-b and backslash-f fail lowering
        // today while the parser accepts them.
        assert_eq!(unescape(r#""\b""#).unwrap_err(), r#"bad escape in string "\b""#);
        assert_eq!(unescape(r#""\f""#).unwrap_err(), r#"bad escape in string "\f""#);
        // Named gaps: short and signed unicode accepted today.
        assert_eq!(unescape(r#""\u41""#).unwrap(), "A");
        assert_eq!(unescape(r#""\u+041""#).unwrap(), "A");
        assert_eq!(unescape(r#""\ud800""#).unwrap_err(), "bad unicode escape");
        assert_eq!(unescape(r#""\ud83d\ude00""#).unwrap_err(), "bad unicode escape");
        for text in [r#""\q""#, r#""\x41""#, r#""\101""#] {
            assert_eq!(unescape(text).unwrap_err(), format!("bad escape in string {text}"), "{text}");
        }
        assert_eq!(unescape("\"abc\\\"").unwrap_err(), "bad escape in string \"abc\\\"");
        assert_eq!(unescape("abc").unwrap_err(), "bad string literal abc");
        let long = format!("\"{}\"", r"\n".repeat(10_000));
        assert_eq!(unescape(&long).unwrap().len(), 10_000);
        // Decoded value end to end through const-string lowering.
        let program = lower(&parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\nconst-string v0, \"a\\tb\\u0041\"\nreturn-void\n.end method\n").unwrap()).unwrap();
        assert!(program.strings.iter().any(|s| s.as_ref() == "a\tbA"));
        let class = parse_all(".class Lx;\n.super Ljava/lang/Object;\n.method public static f(I)V\n.registers 2\n.param p0\n.annotation runtime LMeta;\n.end annotation\n.end param\nreturn-void\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let method = &program.classes[0].direct_methods[0];
        assert_eq!(method.parameter_annotations.len(), 1);
        assert_eq!(method.parameter_annotations[0][0].visibility, 1);
    }

    #[test]
    fn smali_metadata_lowers_into_ir_homes() {
        let class = parse_all(".class public abstract interface annotation Lx;\n.super Ljava/lang/Object;\n.annotation system Ldalvik/annotation/AnnotationDefault;\n    value = .subannotation Lx;\n        work = 0x7\n    .end subannotation\n.end annotation\n.field public static final X:I = 0x2a\n.method public abstract work()I\n.end method\n.method public static f(I)V\n.registers 2\n.param p0, \"count\"\n.annotation runtime LMark;\n.end annotation\n.end param\n.prologue\nnop\n.epilogue\nreturn-void\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let class = &program.classes[0];
        assert!(matches!(
            class.static_fields[0].initial_value,
            Some(AnnotationValue::Int(42))
        ));
        let work = class
            .virtual_methods
            .iter()
            .find(|method| program.strings[program.methods[method.reference.index()].name.index()].as_ref() == "work")
            .unwrap();
        assert!(matches!(
            work.annotation_default,
            Some(AnnotationValue::Int(7))
        ));
        let f = &class.direct_methods[0];
        let mark = f.parameter_annotations[0][0].ty;
        assert_eq!(
            program.strings[program.types[mark.index()].index()].as_ref(),
            "LMark;"
        );
        let debug = &f.code.as_ref().unwrap().debug;
        let name = debug.parameter_names[0].unwrap();
        assert_eq!(program.strings[name.index()].as_ref(), "count");
        assert_eq!(debug.prologue_end, Some(InsnId(0)));
        assert_eq!(debug.epilogue_begin, Some(InsnId(1)));
    }

    #[test]
    fn validation_rejects_bad_inputs_by_name() {
        let wrap = |body: &str| {
            format!(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 4\n{body}\n.end method\n")
        };
        let cases: Vec<(String, &str)> = vec![
            (wrap(":x\nnop\n:x\nreturn-void"), "duplicate label ':x'"),
            (".class Lx;\n.method public static f()V\n.registers 1\nreturn-void\n.end method\n".into(), "missing .super"),
            (".class Lx;\n.super Ljava/lang/Object;\n.field public a:I\n.field private a:I\n".into(), "duplicate field a:I"),
            (".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 1\nreturn-void\n.end method\n.method public f()V\n.registers 1\nreturn-void\n.end method\n".into(), "duplicate method f()V"),
            (".class Lx;\n.super Ljava/lang/Object;\n.method public abstract f()V\n.registers 1\nreturn-void\n.end method\n".into(), "abstract method f()V has a body"),
            (wrap("const/4 v0, 0x1234\nreturn-void"), "const/4 value 4660 does not fit"),
            (wrap("const v0, 0x123456789\nreturn-void"), "const value 4886718345 does not fit"),
            (wrap("add-int/lit8 v0, v0, 0x1234\nreturn-void"), "add-int/lit8 literal 4660 does not fit"),
            (wrap("move v0\nreturn-void"), "move expects 2 operands"),
            (wrap("return"), "return expects 1 operands"),
            (wrap("const v0\nreturn-void"), "const expects 2 operands"),
            (wrap("goto"), "goto expects 1 operands"),
            (wrap("check-cast v0\nreturn-void"), "check-cast expects 2 operands"),
            (wrap("const/4 v7, 0x1\nreturn-void"), "register v7 is outside"),
            (".class Lx;\n.super Ljava/lang/Object;\n.method public static f(I)V\n.registers 4\nmove v0, p9\nreturn-void\n.end method\n".into(), "register p9 is outside"),
            (".class Lx;\n.super Ljava/lang/Object;\n.method public static f(J)J\n.registers 2\nmove-wide v1, p0\nreturn-wide v1\n.end method\n".into(), "register v1 wide pair"),
            (wrap("invoke-static {v0}, Lx;->g(II)V\nreturn-void"), "invoke register list 1 words for proto 2 words"),
            (wrap("invoke-static/range {v0 .. v2}, Lx;->g(I)V\nreturn-void"), "invoke register list 3 words for proto 1 words"),
            (wrap("invoke-static {v0}, Lx;->g(J)V\nreturn-void"), "invoke register list 1 words for proto 2 words"),
            (wrap("filled-new-array {v0}, [J\nreturn-void"), "filled-new-array register list 1 words for wide element"),
            (wrap("invoke-static/range {v0 .. v1, v3}, Lx;->g(III)V\nreturn-void"), "range register list is not consecutive"),
        ];
        for (source, want) in cases {
            let class = parse(&source).unwrap();
            let err = lower(&class).unwrap_err();
            assert!(err.contains(want), "want {want:?} in {err:?} for {source:?}");
        }
        // Hostile fixtures wired to the real frontend: every pair
        // fails cleanly except WidePairOverflow as written, whose
        // v1 pair (v1, v2) and p0 (= v1) are inside .registers 3.
        for name in [
            "BadDescriptor", "DuplicateMethod", "RegisterOverflow", "TryWithoutHandler",
            "UndefinedLabel", "UnknownOpcode", "UnterminatedString",
        ] {
            let source = match name {
                "BadDescriptor" => include_str!("../../../tests/fixtures/ir/hostile/BadDescriptor.smali"),
                "DuplicateMethod" => include_str!("../../../tests/fixtures/ir/hostile/DuplicateMethod.smali"),
                "RegisterOverflow" => include_str!("../../../tests/fixtures/ir/hostile/RegisterOverflow.smali"),
                "TryWithoutHandler" => include_str!("../../../tests/fixtures/ir/hostile/TryWithoutHandler.smali"),
                "UndefinedLabel" => include_str!("../../../tests/fixtures/ir/hostile/UndefinedLabel.smali"),
                "UnknownOpcode" => include_str!("../../../tests/fixtures/ir/hostile/UnknownOpcode.smali"),
                _ => include_str!("../../../tests/fixtures/ir/hostile/UnterminatedString.smali"),
            };
            let result = parse(source).map_err(|e| e.message).and_then(|class| lower(&class));
            assert!(result.is_err(), "{name} must fail, got {result:?}");
        }
        let wide = parse(include_str!("../../../tests/fixtures/ir/hostile/WidePairOverflow.smali")).unwrap();
        lower(&wide).unwrap();
    }

    #[test]
    fn annotation_handle_type_and_subannotation_array_lower() {
        let class = parse(".class Lx;\n.super Ljava/lang/Object;\n.annotation runtime LMeta;\n    handle = invoke-static@Lx;->boot()V\n    ty = (II)I\n    items = {\n        .subannotation LInner;\n            flag = true\n        .end subannotation\n        .subannotation LInner;\n            flag = false\n        .end subannotation\n    }\n.end annotation\n").unwrap();
        let program = lower(&class).unwrap();
        let elements = &program.classes[0].annotations[0].elements;
        assert_eq!(elements[0].1, AnnotationValue::Long(0));
        assert_eq!(elements[1].1, AnnotationValue::Long(1));
        assert_eq!(program.method_handles.len(), 1);
        assert_eq!(program.protos.len(), 2);
        let AnnotationValue::Array(items) = &elements[2].1 else { panic!("subannotation array missing") };
        assert_eq!(items.len(), 2);
        assert!(matches!(&items[0], AnnotationValue::Annotation(inner) if inner.elements[0].1 == AnnotationValue::Boolean(true)));
        assert!(matches!(&items[1], AnnotationValue::Annotation(inner) if inner.elements[0].1 == AnnotationValue::Boolean(false)));
    }

    #[test]
    fn const_literals_and_hidden_api_flags_lower() {
        let class = parse(".class Lx;\n.super Ljava/lang/Object;\n.field public blacklist count:I\n.method public greylist-max-q core-platform-api f()V\n.registers 4\nconst v0, 'a'\nconst v1, 1.5f\nconst-wide v2, 2.5\nreturn-void\n.end method\n").unwrap();
        let program = lower(&class).unwrap();
        let class = &program.classes[0];
        assert_eq!(class.instance_fields[0].access_flags, 0x1 | (2 << 19));
        let method = &class.virtual_methods[0];
        assert_eq!(method.access_flags, 0x1 | (5 << 19) | (8 << 19));
        let insns = &method.code.as_ref().unwrap().insns;
        assert_eq!(insns[0].src, 97);
        assert_eq!(insns[1].src, 1.5f32.to_bits());
        assert_eq!(method.code.as_ref().unwrap().payloads[0], Payload::WideConst(2.5f64.to_bits() as i64));
        for (body, needle) in [
            ("const v0, 1.5\nreturn-void", "double literal"),
            ("const-wide v0, 1.5f\nreturn-void", "float literal"),
            ("const/high16 v0, 1.5f\nreturn-void", "high16 mask"),
        ] {
            let class = parse(&format!(".class Lx;\n.super Ljava/lang/Object;\n.method public static f()V\n.registers 2\n{body}\n.end method\n")).unwrap();
            assert!(lower(&class).unwrap_err().contains(needle), "{body}");
        }
        let class = parse(".class Lx;\n.super Ljava/lang/Object;\n.field public blacklist whitelist count:I\n").unwrap();
        assert!(lower(&class).unwrap_err().contains("multiple hidden-api restriction"));
    }
}
