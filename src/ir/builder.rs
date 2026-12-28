//! Fluent builder for canonical IR programs.
//!
//! A frontend that already knows what it wants to emit (a code
//! generator, a test, an embedder) builds a [`Program`] here
//! instead of hand-interning tables: descriptors and signatures
//! are text, references intern centrally at [`ProgramBuilder::build`],
//! branch targets are labels, and locals are allocated by the
//! method builder. The result is the same immutable IR the dex
//! and smali frontends emit, checked by [`Program::validate`]
//! before it is returned, so `DexFile::from_program` and the
//! interpreter read it with no builder-specific path.
//!
//! Strict by construction: a bad descriptor, duplicate member,
//! unknown label, conflicting access flags, code on an
//! abstract/native method, or a return that disagrees with the
//! signature records the first error by name and `build` returns
//! it. Nothing is defaulted silently except the superclass
//! (`Ljava/lang/Object;`, the dex rule) and empty annotations,
//! which this builder does not emit yet. The raw escape
//! ([`MethodBuilder::raw`]) emits by frozen IR opcode number
//! through the same central operand table and validation as the
//! typed helpers; it is not a second, unchecked path.

use std::collections::HashMap;
use std::sync::Arc;

use super::*;

builder_pools!(strings: Arc<str>, types: StringId, protos: Proto, fields: FieldRef,
    methods: MethodRef, method_handles: MethodHandle, call_sites: CallSite);
builder_intern!();

impl Builder {
    fn proto(&mut self, signature: &str) -> Result<ProtoId, String> {
        if let Some(id) = self.protos.get(signature) {
            return Ok(ProtoId(id));
        }
        let (params, ret) = split_signature(signature)?;
        let shorty_text: String = std::iter::once(shorty_of(ret))
            .chain(params.iter().map(|p| shorty_of(p)))
            .collect();
        let shorty = self.string(&shorty_text);
        let return_type = self.ty(ret);
        let parameters: Vec<TypeId> = params.iter().map(|p| self.ty(p)).collect();
        Ok(ProtoId(self.protos.push(signature, Proto {
            shorty,
            return_type,
            parameters: parameters.into_boxed_slice(),
        })))
    }

    fn field(&mut self, class: &str, name: &str, ty: &str) -> FieldId {
        let key = format!("{class}->{name}:{ty}");
        if let Some(id) = self.fields.get(&key) {
            return FieldId(id);
        }
        let field = FieldRef { class: self.ty(class), ty: self.ty(ty), name: self.string(name) };
        FieldId(self.fields.push(&key, field))
    }

    fn method(&mut self, class: &str, name: &str, signature: &str) -> Result<MethodId, String> {
        let key = format!("{class}->{name}{signature}");
        if let Some(id) = self.methods.get(&key) {
            return Ok(MethodId(id));
        }
        let method = MethodRef {
            class: self.ty(class),
            proto: self.proto(signature)?,
            name: self.string(name),
        };
        Ok(MethodId(self.methods.push(&key, method)))
    }

    fn method_handle(&mut self, kind: u8, target: HandleTarget, key: &str) -> MethodHandleId {
        if let Some(id) = self.method_handles.get(key) {
            return MethodHandleId(id);
        }
        MethodHandleId(self.method_handles.push(key, MethodHandle { kind, target }))
    }
}

impl Access {
    fn check(self, context: &str, allowed: u32, what: &str) -> Result<(), String> {
        if self.0 & !allowed != 0 {
            return Err(format!("{what}: access bits {:#x} not valid on {context}", self.0 & !allowed));
        }
        let visibility = [Access::PUBLIC, Access::PRIVATE, Access::PROTECTED]
            .iter()
            .filter(|flag| self.contains(**flag))
            .count();
        if visibility > 1 {
            return Err(format!("{what}: conflicting visibility access flags"));
        }
        let conflicts: &[(Access, Access, &str, &str)] = match context {
            "class" => &[(Access::FINAL, Access::ABSTRACT, "final", "abstract"),
                        (Access::FINAL, Access::INTERFACE, "final", "interface")],
            "field" => &[(Access::FINAL, Access::VOLATILE, "final", "volatile")],
            _ => &[(Access::ABSTRACT, Access::PRIVATE, "abstract", "private"),
                   (Access::ABSTRACT, Access::STATIC, "abstract", "static"),
                   (Access::ABSTRACT, Access::FINAL, "abstract", "final"),
                   (Access::ABSTRACT, Access::NATIVE, "abstract", "native"),
                   (Access::ABSTRACT, Access::SYNCHRONIZED, "abstract", "synchronized"),
                   (Access::ABSTRACT, Access::STRICT, "abstract", "strictfp"),
                   (Access::NATIVE, Access::STRICT, "native", "strictfp")],
        };
        for (left, right, left_name, right_name) in conflicts {
            if self.contains(*left) && self.contains(*right) {
                return Err(format!("{what}: conflicting access flags '{left_name}' and '{right_name}'"));
            }
        }
        if context == "class" && self.contains(Access::ANNOTATION) && !self.contains(Access::INTERFACE) {
            return Err(format!("{what}: access flag 'annotation' requires 'interface'"));
        }
        if context == "field" && self.contains(Access::ENUM)
            && !(self.contains(Access::STATIC) && self.contains(Access::FINAL)) {
            return Err(format!("{what}: access flag 'enum' requires 'static' and 'final'"));
        }
        Ok(())
    }
}

const CLASS_ACCESS: u32 = 0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x200 | 0x400 | 0x1000 | 0x2000 | 0x4000;
const FIELD_ACCESS: u32 = 0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x40 | 0x80 | 0x1000 | 0x4000;
const METHOD_ACCESS: u32 = 0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80 | 0x100 | 0x400
    | 0x800 | 0x1000 | 0x10000 | 0x20000;

fn check_name(name: &str, what: &str) -> Result<(), String> {
    let valid = !name.is_empty()
        && !name.chars().any(|ch| matches!(ch, '.' | ';' | '[' | '(' | ')' | ':' | '/') || ch.is_control());
    if valid { Ok(()) } else { Err(format!("bad {what} name '{name}'")) }
}

fn check_class_descriptor(descriptor: &str, what: &str) -> Result<(), String> {
    let valid = descriptor.starts_with('L')
        && descriptor_end(descriptor, false) == Some(descriptor.len());
    if valid {
        Ok(())
    } else {
        Err(format!("bad {what} descriptor '{descriptor}', expected a class descriptor like Lpackage/Name;"))
    }
}

fn check_type_descriptor(descriptor: &str, what: &str) -> Result<(), String> {
    if descriptor_end(descriptor, false) == Some(descriptor.len()) {
        Ok(())
    } else {
        Err(format!("bad {what} descriptor '{descriptor}', expected a type descriptor"))
    }
}

fn type_width(descriptor: &str) -> u16 {
    if matches!(descriptor, "J" | "D") { 2 } else { 1 }
}

fn record(slot: &mut Option<String>, result: Result<(), String>) {
    if slot.is_none()
        && let Err(err) = result {
        *slot = Some(err);
    }
}

/// Static field initial value, the encoded-value forms a builder
/// can name without interned references.
#[derive(Debug, Clone, PartialEq)]
pub enum Initial {
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Boolean(bool),
    String(String),
}

struct FieldDef {
    name: String,
    ty: String,
    access: Access,
    initial: Option<Initial>,
}

/// One class under construction. Methods route to direct or
/// virtual by the dex rule: static, private, and constructors
/// are direct, everything else virtual.
pub struct ClassBuilder {
    descriptor: String,
    access: Access,
    superclass: Option<String>,
    interfaces: Vec<String>,
    source_file: Option<String>,
    fields: Vec<FieldDef>,
    methods: Vec<MethodBuilder>,
    error: Option<String>,
}

impl ClassBuilder {
    fn fail(&mut self, err: String) {
        if self.error.is_none() {
            self.error = Some(err);
        }
    }

    fn new(descriptor: &str, access: Access) -> Self {
        let mut class = Self {
            descriptor: descriptor.to_string(),
            access,
            superclass: None,
            interfaces: Vec::new(),
            source_file: None,
            fields: Vec::new(),
            methods: Vec::new(),
            error: None,
        };
        record(&mut class.error, check_class_descriptor(descriptor, "class"));
        record(&mut class.error, access.check("class", CLASS_ACCESS, descriptor));
        class
    }

    pub fn superclass(&mut self, descriptor: &str) -> &mut Self {
        record(&mut self.error, check_class_descriptor(descriptor, "superclass"));
        if self.superclass.is_some() {
            self.fail(format!("{}: duplicate superclass", self.descriptor));
        }
        self.superclass = Some(descriptor.to_string());
        self
    }

    pub fn interface(&mut self, descriptor: &str) -> &mut Self {
        record(&mut self.error, check_class_descriptor(descriptor, "interface"));
        if self.interfaces.iter().any(|seen| seen == descriptor) {
            self.fail(format!("{}: duplicate interface {descriptor}", self.descriptor));
        }
        self.interfaces.push(descriptor.to_string());
        self
    }

    pub fn source_file(&mut self, name: &str) -> &mut Self {
        self.source_file = Some(name.to_string());
        self
    }

    pub fn field(&mut self, name: &str, ty: &str, access: Access) -> &mut Self {
        self.add_field(name, ty, access, None)
    }

    pub fn field_initial(&mut self, name: &str, ty: &str, access: Access, initial: Initial) -> &mut Self {
        self.add_field(name, ty, access, Some(initial))
    }

    fn add_field(&mut self, name: &str, ty: &str, access: Access, initial: Option<Initial>) -> &mut Self {
        let what = format!("{}->{name}:{ty}", self.descriptor);
        record(&mut self.error, check_name(name, "field"));
        record(&mut self.error, check_type_descriptor(ty, "field type"));
        record(&mut self.error, access.check("field", FIELD_ACCESS, &what));
        if initial.is_some() && !access.contains(Access::STATIC) {
            self.fail(format!("{what}: only a static field can have an initial value"));
        }
        if self.fields.iter().any(|field| field.name == name && field.ty == ty) {
            self.fail(format!("{what}: duplicate field"));
        }
        self.fields.push(FieldDef { name: name.to_string(), ty: ty.to_string(), access, initial });
        self
    }

    pub fn method(&mut self, name: &str, signature: &str, access: Access,
                  build: impl FnOnce(&mut MethodBuilder)) -> &mut Self {
        let mut method = MethodBuilder::new(&self.descriptor, name, signature, access);
        build(&mut method);
        if self.methods.iter().any(|seen| seen.name == name && seen.signature == signature) {
            self.fail(format!("{}->{name}{signature}: duplicate method", self.descriptor));
        }
        self.methods.push(method);
        self
    }

    pub fn constructor(&mut self, signature: &str, access: Access,
                       build: impl FnOnce(&mut MethodBuilder)) -> &mut Self {
        self.method("<init>", signature, access | Access::CONSTRUCTOR, build)
    }

    pub fn clinit(&mut self, build: impl FnOnce(&mut MethodBuilder)) -> &mut Self {
        self.method("<clinit>", "()V", Access::STATIC | Access::CONSTRUCTOR, build)
    }
}

/// Source operand for [`MethodBuilder::raw`], in builder terms:
/// references are text the builder interns centrally at build,
/// never pool indexes. The variant must match the operand shape
/// the central opcode table assigns the opcode; a mismatch fails
/// by name at build. Payload and call-site operands have no raw
/// form: switch and fill-array-data go through their typed
/// helpers, and call sites are not builder-constructible yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawRef {
    None,
    Reg(u16),
    Lit(i32),
    /// Wide const value; only valid for the const opcode, where
    /// the builder stores it in the payload side table.
    WideLit(i64),
    Text(String),
    Type(String),
    Field(String, String, String),
    Method(String, String, String),
    /// Invoke-polymorphic method plus its call-site signature;
    /// only valid for that opcode.
    MethodPolymorphic(String, String, String, String),
    Label(String),
    Proto(String),
    HandleField(u8, String, String, String),
    HandleMethod(u8, String, String, String),
}

impl RawRef {
    fn kind(&self) -> &'static str {
        match self {
            RawRef::None => "None",
            RawRef::Reg(_) => "Reg",
            RawRef::Lit(_) => "Lit",
            RawRef::WideLit(_) => "WideLit",
            RawRef::Text(_) => "Text",
            RawRef::Type(_) => "Type",
            RawRef::Field(..) => "Field",
            RawRef::Method(..) => "Method",
            RawRef::MethodPolymorphic(..) => "MethodPolymorphic",
            RawRef::Label(_) => "Label",
            RawRef::Proto(_) => "Proto",
            RawRef::HandleField(..) => "HandleField",
            RawRef::HandleMethod(..) => "HandleMethod",
        }
    }
}

enum Ref {
    None,
    Reg(u16),
    Lit(i32),
    Text(String),
    Type(String),
    Field(String, String, String),
    Method(String, String, String),
    Label(String),
    Payload(usize),
    Proto(String),
    HandleField(u8, String, String, String),
    HandleMethod(u8, String, String, String),
}

struct Pending {
    op: Op,
    dst: u16,
    aux: u32,
    reference: Ref,
}

enum PendingPayload {
    Packed { first_key: i32, labels: Vec<String> },
    Sparse { keys: Vec<i32>, labels: Vec<String> },
    WideConst(i64),
    FillArray { element_width: u8, data: Vec<u8> },
    InvokePolymorphic { signature: String, registers: u32 },
}

struct PendingTry {
    start: String,
    end: String,
    handlers: Vec<(Option<String>, String)>,
}

/// One method under construction: locals allocation, parameter
/// registers, instruction helpers, labels, and tries.
///
/// Register layout is the dex layout: locals first, then the
/// receiver and parameters in the last `ins` registers. Declare
/// `.locals(n)` (or `.registers(n)`) before asking for
/// [`MethodBuilder::param`] registers; allocating a local after a
/// parameter register was handed out would shift it, so that
/// order fails by name instead of silently renumbering.
pub struct MethodBuilder {
    class: String,
    name: String,
    signature: String,
    access: Access,
    params: Vec<String>,
    return_type: String,
    ins: u16,
    locals: u16,
    explicit_registers: Option<u16>,
    param_used: bool,
    insns: Vec<Pending>,
    payloads: Vec<PendingPayload>,
    register_lists: RegisterLists,
    labels: HashMap<String, usize>,
    tries: Vec<PendingTry>,
    lines: Vec<(usize, u32)>,
    outs: u16,
    max_reg: Option<u16>,
    error: Option<String>,
}

macro_rules! subop_helpers {
    ($($name:ident: $op:expr, $subop:expr, reg;)*) => {$(
        pub fn $name(&mut self, dst: u16, src: u16) -> &mut Self {
            self.push($op, dst, $subop, Ref::Reg(src))
        }
    )*};
    ($($name:ident: $op:expr, $subop:expr, regreg;)*) => {$(
        pub fn $name(&mut self, dst: u16, lhs: u16, rhs: u16) -> &mut Self {
            self.push($op, dst, $subop | (rhs as u32) << 16, Ref::Reg(lhs))
        }
    )*};
    ($($name:ident: $op:expr, $subop:expr, lit;)*) => {$(
        pub fn $name(&mut self, dst: u16, src: u16, lit: i32) -> &mut Self {
            self.push($op, dst, $subop | (src as u32) << 16, Ref::Lit(lit))
        }
    )*};
    ($($name:ident: $subop:expr, branch;)*) => {$(
        pub fn $name(&mut self, lhs: u16, rhs: u16, label: &str) -> &mut Self {
            self.push(Op::Branch, lhs, $subop | (rhs as u32) << 16, Ref::Label(label.to_string()))
        }
    )*};
    ($($name:ident: $subop:expr, branchz;)*) => {$(
        pub fn $name(&mut self, reg: u16, label: &str) -> &mut Self {
            self.push(Op::Branch, reg, $subop, Ref::Label(label.to_string()))
        }
    )*};
}

impl MethodBuilder {
    fn new(class: &str, name: &str, signature: &str, access: Access) -> Self {
        let mut error = None;
        record(&mut error, check_name(name.trim_matches(|ch| ch == '<' || ch == '>'), "method"));
        record(&mut error, access.check("method", METHOD_ACCESS, &format!("{class}->{name}{signature}")));
        let (params, return_type) = match split_signature(signature) {
            Ok((params, ret)) => (params.iter().map(|p| p.to_string()).collect::<Vec<_>>(), ret.to_string()),
            Err(err) => {
                record(&mut error, Err(format!("{class}->{name}: {err}")));
                (Vec::new(), "V".to_string())
            }
        };
        if name == "<init>" && return_type != "V" {
            record(&mut error, Err(format!("{class}-><init>{signature}: constructor must return V")));
        }
        if name == "<clinit>" && (signature != "()V" || !access.contains(Access::STATIC)) {
            record(&mut error, Err(format!("{class}-><clinit>{signature}: class initializer must be static ()V")));
        }
        let receiver = u16::from(!access.contains(Access::STATIC));
        let ins = receiver + params.iter().map(|param| type_width(param)).sum::<u16>();
        Self {
            class: class.to_string(),
            name: name.to_string(),
            signature: signature.to_string(),
            access,
            params,
            return_type,
            ins,
            locals: 0,
            explicit_registers: None,
            param_used: false,
            insns: Vec::new(),
            payloads: Vec::new(),
            register_lists: RegisterLists::default(),
            labels: HashMap::new(),
            tries: Vec::new(),
            lines: Vec::new(),
            outs: 0,
            max_reg: None,
            error,
        }
    }

    fn fail(&mut self, err: String) {
        if self.error.is_none() {
            self.error = Some(err);
        }
    }

    fn what(&self) -> String { format!("{}->{}{}", self.class, self.name, self.signature) }

    fn registers_total(&self) -> u16 {
        self.explicit_registers.unwrap_or(self.locals + self.ins)
    }

    /// Declare the local register count (parameters sit after
    /// them). Call before `param`/`this_reg`.
    pub fn locals(&mut self, count: u16) -> &mut Self {
        if self.param_used && self.explicit_registers.is_none() {
            self.fail(format!("{}: declare locals before param registers", self.what()));
        }
        self.locals = self.locals.max(count);
        self
    }

    /// Declare the total register count, locals plus `ins`.
    pub fn registers(&mut self, count: u16) -> &mut Self {
        if count < self.ins {
            self.fail(format!("{}: registers {count} below ins {}", self.what(), self.ins));
        }
        self.explicit_registers = Some(count);
        self.locals = count.saturating_sub(self.ins);
        self
    }

    /// Allocate the next local register.
    pub fn local(&mut self) -> u16 { self.alloc_local(1) }

    /// Allocate the next wide local register pair, low register.
    pub fn local_wide(&mut self) -> u16 { self.alloc_local(2) }

    fn alloc_local(&mut self, width: u16) -> u16 {
        if self.param_used && self.explicit_registers.is_none() {
            self.fail(format!("{}: allocate locals before param registers", self.what()));
        }
        let reg = self.locals;
        self.locals = self.locals.saturating_add(width);
        if let Some(total) = self.explicit_registers
            && self.locals > total.saturating_sub(self.ins) {
            self.fail(format!("{}: locals exceed registers {total}", self.what()));
        }
        reg
    }

    /// Receiver register. Static methods have none and fail.
    pub fn this_reg(&mut self) -> u16 {
        if self.access.contains(Access::STATIC) {
            self.fail(format!("{}: static method has no receiver", self.what()));
            return 0;
        }
        self.param_used = true;
        self.registers_total() - self.ins
    }

    /// Register of declared parameter `index`, wide-aware.
    pub fn param(&mut self, index: usize) -> u16 {
        let Some(param) = self.params.get(index) else {
            self.fail(format!("{}: parameter {index} out of range ({} parameters)", self.what(), self.params.len()));
            return 0;
        };
        let _ = param;
        self.param_used = true;
        let receiver = u16::from(!self.access.contains(Access::STATIC));
        let offset: u16 = self.params[..index].iter().map(|param| type_width(param)).sum();
        self.registers_total() - self.ins + receiver + offset
    }

    fn push(&mut self, op: Op, dst: u16, aux: u32, reference: Ref) -> &mut Self {
        if self.access.contains(Access::ABSTRACT) || self.access.contains(Access::NATIVE) {
            self.fail(format!("{}: abstract/native method has code", self.what()));
        }
        if let Some(limit) = subop_limit(op)
            && matches!(operand_spec(op).1, AuxKind::SubOp | AuxKind::SubOpReg)
            && (aux & 0xffff) >= limit {
            self.fail(format!("{}: sub-op {} out of range for {op:?}", self.what(), aux & 0xffff));
        }
        let dst_is_reg = !matches!(op, Op::Nop | Op::Monitor | Op::Throw | Op::Goto | Op::Invoke
            | Op::InvokeCustom | Op::InvokePolymorphic | Op::FilledNewArray)
            && !(op == Op::Return && aux == ReturnKind::Void as u32);
        if dst_is_reg {
            self.max_reg = Some(self.max_reg.map_or(dst, |seen| seen.max(dst)));
        }
        if let Ref::Reg(reg) = reference {
            self.max_reg = Some(self.max_reg.map_or(reg, |seen| seen.max(reg)));
        }
        self.insns.push(Pending { op, dst, aux, reference });
        self
    }

    pub fn nop(&mut self) -> &mut Self { self.push(Op::Nop, 0, 0, Ref::None) }

    /// Raw escape by frozen IR opcode number ([`Op::opcode`]),
    /// for shapes the typed helpers do not name. This is not a
    /// second path: the operand shape comes from the same central
    /// opcode table the typed helpers and validation read, the
    /// instruction lands through the same push, and `build` runs
    /// the same central validation, so an unknown opcode, a
    /// source variant that disagrees with the table, a register
    /// list on an opcode that takes none, a bad sub-operation, or
    /// an out-of-range register all fail by name and nothing is
    /// defaulted or bypassed.
    ///
    /// `dst` and `aux` carry the field homes documented on
    /// [`Insn`]: sub-operation and second register packed in
    /// `aux`, width and invoke-kind tags where the table says so.
    /// `regs` is the argument register list and is only valid
    /// for invoke, filled-new-array, and invoke-polymorphic,
    /// where `aux` must be 0 because the builder assigns the
    /// register-list side table entry itself.
    pub fn raw(&mut self, opcode: u16, dst: u16, src: RawRef, aux: u32, regs: &[u16]) -> &mut Self {
        let Some(op) = Op::from_opcode(opcode) else {
            self.fail(format!("{}: raw opcode {opcode} unknown", self.what()));
            return self;
        };
        let (operand, aux_kind) = operand_spec(op);
        let list_op = matches!(aux_kind, AuxKind::Invoke | AuxKind::RegisterList | AuxKind::InvokePolymorphic);
        if list_op && aux != 0 {
            self.fail(format!("{}: raw opcode {opcode} ({op:?}) aux must be 0, the builder assigns the register list", self.what()));
            return self;
        }
        if !list_op && !regs.is_empty() {
            self.fail(format!("{}: raw opcode {opcode} ({op:?}) takes no register list", self.what()));
            return self;
        }
        if matches!(operand, Operand::PayloadRef | Operand::CallSiteRef) {
            self.fail(format!("{}: raw opcode {opcode} ({op:?}) operand {operand:?} has no raw builder form", self.what()));
            return self;
        }
        let mut aux = aux;
        let reference = match (op, operand, src) {
            (_, Operand::None, RawRef::None) => Ref::None,
            (_, Operand::Reg, RawRef::Reg(reg)) => Ref::Reg(reg),
            (Op::Const, Operand::Lit32, RawRef::WideLit(value)) => {
                self.payloads.push(PendingPayload::WideConst(value));
                aux = (self.payloads.len() - 1) as u32;
                Ref::Payload(aux as usize)
            }
            (_, Operand::Lit32, RawRef::Lit(value)) => Ref::Lit(value),
            (_, Operand::StringRef, RawRef::Text(text)) => Ref::Text(text),
            (_, Operand::TypeRef, RawRef::Type(ty)) => {
                record(&mut self.error, check_type_descriptor(&ty, "raw type"));
                Ref::Type(ty)
            }
            (_, Operand::FieldRef, RawRef::Field(class, name, ty)) => {
                record(&mut self.error, check_class_descriptor(&class, "raw field class"));
                record(&mut self.error, check_name(&name, "field"));
                record(&mut self.error, check_type_descriptor(&ty, "raw field type"));
                Ref::Field(class, name, ty)
            }
            (Op::InvokePolymorphic, Operand::MethodRef, RawRef::MethodPolymorphic(class, name, signature, call_signature)) => {
                record(&mut self.error, check_class_descriptor(&class, "raw invoke class"));
                record(&mut self.error, check_name(name.trim_matches(|ch| ch == '<' || ch == '>'), "invoke method"));
                if let Err(err) = split_signature(&signature) {
                    self.fail(format!("{}: raw invoke {class}->{name}: {err}", self.what()));
                }
                if let Err(err) = split_signature(&call_signature) {
                    self.fail(format!("{}: raw invoke-polymorphic signature: {err}", self.what()));
                }
                let registers = self.register_list(regs);
                self.payloads.push(PendingPayload::InvokePolymorphic { signature: call_signature, registers });
                aux = (self.payloads.len() - 1) as u32;
                Ref::Method(class, name, signature)
            }
            (_, Operand::MethodRef, RawRef::Method(class, name, signature)) if op != Op::InvokePolymorphic => {
                record(&mut self.error, check_class_descriptor(&class, "raw invoke class"));
                record(&mut self.error, check_name(name.trim_matches(|ch| ch == '<' || ch == '>'), "invoke method"));
                if let Err(err) = split_signature(&signature) {
                    self.fail(format!("{}: raw invoke {class}->{name}: {err}", self.what()));
                }
                Ref::Method(class, name, signature)
            }
            (_, Operand::BranchTarget, RawRef::Label(label)) => Ref::Label(label),
            (_, Operand::ProtoRef, RawRef::Proto(signature)) => {
                if let Err(err) = split_signature(&signature) {
                    self.fail(format!("{}: raw proto: {err}", self.what()));
                }
                Ref::Proto(signature)
            }
            (_, Operand::MethodHandleRef, RawRef::HandleField(kind, class, name, ty)) => {
                record(&mut self.error, check_class_descriptor(&class, "raw handle class"));
                record(&mut self.error, check_name(&name, "field"));
                record(&mut self.error, check_type_descriptor(&ty, "raw handle field type"));
                Ref::HandleField(kind, class, name, ty)
            }
            (_, Operand::MethodHandleRef, RawRef::HandleMethod(kind, class, name, signature)) => {
                record(&mut self.error, check_class_descriptor(&class, "raw handle class"));
                record(&mut self.error, check_name(name.trim_matches(|ch| ch == '<' || ch == '>'), "handle method"));
                if let Err(err) = split_signature(&signature) {
                    self.fail(format!("{}: raw handle {class}->{name}: {err}", self.what()));
                }
                Ref::HandleMethod(kind, class, name, signature)
            }
            (_, _, src) => {
                self.fail(format!("{}: raw opcode {opcode} ({op:?}) expects {operand:?} operand, got {}", self.what(), src.kind()));
                return self;
            }
        };
        if list_op && op != Op::InvokePolymorphic {
            aux = self.register_list(regs);
        }
        let aux_reg = match aux_kind {
            AuxKind::SecondReg => Some(aux as u16),
            AuxKind::SubOpReg if !(op == Op::Branch && (aux & 0xffff) >= 6) => Some((aux >> 16) as u16),
            _ => None,
        };
        if let Some(reg) = aux_reg {
            self.max_reg = Some(self.max_reg.map_or(reg, |seen| seen.max(reg)));
        }
        self.push(op, dst, aux, reference)
    }

    pub fn label(&mut self, name: &str) -> &mut Self {
        if self.labels.insert(name.to_string(), self.insns.len()).is_some() {
            self.fail(format!("{}: duplicate label '{name}'", self.what()));
        }
        self
    }

    /// Debug line marker at the next instruction.
    pub fn line(&mut self, line: u32) -> &mut Self {
        self.lines.push((self.insns.len(), line));
        self
    }

    pub fn const_i32(&mut self, dst: u16, value: i32) -> &mut Self {
        self.push(Op::Const, dst, ConstKind::I32 as u32, Ref::Lit(value))
    }

    pub fn const_i64(&mut self, dst: u16, value: i64) -> &mut Self {
        self.payloads.push(PendingPayload::WideConst(value));
        let payload = self.payloads.len() - 1;
        // Wide const aux indexes the payload, the sole authority
        // for the value; operand Lit64 marks the form.
        self.push(Op::Const, dst, payload as u32, Ref::Payload(payload))
    }

    pub fn const_string(&mut self, dst: u16, value: &str) -> &mut Self {
        self.push(Op::ConstString, dst, 0, Ref::Text(value.to_string()))
    }

    pub fn const_class(&mut self, dst: u16, ty: &str) -> &mut Self {
        record(&mut self.error, check_type_descriptor(ty, "const-class type"));
        self.push(Op::ConstClass, dst, 0, Ref::Type(ty.to_string()))
    }

    pub fn move_reg(&mut self, dst: u16, src: u16) -> &mut Self {
        self.push(Op::Move, dst, Width::Single as u32, Ref::Reg(src))
    }

    pub fn move_wide(&mut self, dst: u16, src: u16) -> &mut Self {
        self.push(Op::Move, dst, Width::Wide as u32, Ref::Reg(src))
    }

    pub fn move_object(&mut self, dst: u16, src: u16) -> &mut Self {
        self.push(Op::Move, dst, Width::Object as u32, Ref::Reg(src))
    }

    pub fn move_result(&mut self, dst: u16) -> &mut Self {
        self.push(Op::MoveResult, dst, Width::Single as u32, Ref::None)
    }

    pub fn move_result_wide(&mut self, dst: u16) -> &mut Self {
        self.push(Op::MoveResult, dst, Width::Wide as u32, Ref::None)
    }

    pub fn move_result_object(&mut self, dst: u16) -> &mut Self {
        self.push(Op::MoveResult, dst, Width::Object as u32, Ref::None)
    }

    pub fn move_exception(&mut self, dst: u16) -> &mut Self {
        self.push(Op::MoveException, dst, Width::Object as u32, Ref::None)
    }

    fn check_return(&mut self, kind: &str, matches: bool) {
        if !matches {
            self.fail(format!("{}: return-{kind} does not match return type {}", self.what(), self.return_type));
        }
    }

    pub fn return_void(&mut self) -> &mut Self {
        self.check_return("void", self.return_type == "V");
        self.push(Op::Return, 0, ReturnKind::Void as u32, Ref::None)
    }

    pub fn return_reg(&mut self, reg: u16) -> &mut Self {
        self.check_return("reg", matches!(self.return_type.as_str(), "Z" | "B" | "C" | "S" | "I" | "F"));
        self.push(Op::Return, reg, ReturnKind::Single as u32, Ref::None)
    }

    pub fn return_wide(&mut self, reg: u16) -> &mut Self {
        self.check_return("wide", matches!(self.return_type.as_str(), "J" | "D"));
        self.push(Op::Return, reg, ReturnKind::Wide as u32, Ref::None)
    }

    pub fn return_object(&mut self, reg: u16) -> &mut Self {
        self.check_return("object", self.return_type.starts_with('L') || self.return_type.starts_with('['));
        self.push(Op::Return, reg, ReturnKind::Object as u32, Ref::None)
    }

    pub fn throw(&mut self, reg: u16) -> &mut Self {
        self.push(Op::Throw, 0, 0, Ref::Reg(reg))
    }

    pub fn monitor_enter(&mut self, reg: u16) -> &mut Self {
        self.push(Op::Monitor, 0, 0, Ref::Reg(reg))
    }

    pub fn monitor_exit(&mut self, reg: u16) -> &mut Self {
        self.push(Op::Monitor, 0, 1, Ref::Reg(reg))
    }

    pub fn goto(&mut self, label: &str) -> &mut Self {
        self.push(Op::Goto, 0, 0, Ref::Label(label.to_string()))
    }

    pub fn new_instance(&mut self, dst: u16, ty: &str) -> &mut Self {
        record(&mut self.error, check_class_descriptor(ty, "new-instance type"));
        self.push(Op::NewInstance, dst, 0, Ref::Type(ty.to_string()))
    }

    pub fn new_array(&mut self, dst: u16, ty: &str, size_reg: u16) -> &mut Self {
        record(&mut self.error, check_type_descriptor(ty, "new-array type"));
        if !ty.starts_with('[') {
            self.fail(format!("{}: new-array type '{ty}' is not an array descriptor", self.what()));
        }
        self.push(Op::NewArray, dst, size_reg as u32, Ref::Type(ty.to_string()))
    }

    pub fn array_length(&mut self, dst: u16, array_reg: u16) -> &mut Self {
        self.push(Op::ArrayLength, dst, 0, Ref::Reg(array_reg))
    }

    pub fn check_cast(&mut self, reg: u16, ty: &str) -> &mut Self {
        record(&mut self.error, check_type_descriptor(ty, "check-cast type"));
        self.push(Op::CheckCast, reg, Width::Object as u32, Ref::Type(ty.to_string()))
    }

    pub fn instance_of(&mut self, dst: u16, reg: u16, ty: &str) -> &mut Self {
        record(&mut self.error, check_type_descriptor(ty, "instance-of type"));
        self.push(Op::InstanceOf, dst, reg as u32, Ref::Type(ty.to_string()))
    }

    fn register_list(&mut self, regs: &[u16]) -> u32 {
        self.outs = self.outs.max(regs.len() as u16);
        for reg in regs {
            self.max_reg = Some(self.max_reg.map_or(*reg, |seen| seen.max(*reg)));
        }
        match self.register_lists.push(regs) {
            Ok(id) => id.0,
            Err(err) => {
                self.fail(format!("{}: {err}", self.what()));
                0
            }
        }
    }

    fn invoke(&mut self, kind: InvokeKind, class: &str, name: &str, signature: &str, regs: &[u16]) -> &mut Self {
        record(&mut self.error, check_class_descriptor(class, "invoke class"));
        record(&mut self.error, check_name(name.trim_matches(|ch| ch == '<' || ch == '>'), "invoke method"));
        if let Err(err) = split_signature(signature) {
            self.fail(format!("{}: invoke {class}->{name}: {err}", self.what()));
        }
        let list = self.register_list(regs);
        let range = if regs.len() > 5 { INVOKE_RANGE_BIT } else { 0 };
        self.push(Op::Invoke, kind as u16 | range, list,
                  Ref::Method(class.to_string(), name.to_string(), signature.to_string()))
    }

    pub fn invoke_virtual(&mut self, class: &str, name: &str, signature: &str, regs: &[u16]) -> &mut Self {
        self.invoke(InvokeKind::Virtual, class, name, signature, regs)
    }

    pub fn invoke_super(&mut self, class: &str, name: &str, signature: &str, regs: &[u16]) -> &mut Self {
        self.invoke(InvokeKind::Super, class, name, signature, regs)
    }

    pub fn invoke_direct(&mut self, class: &str, name: &str, signature: &str, regs: &[u16]) -> &mut Self {
        self.invoke(InvokeKind::Direct, class, name, signature, regs)
    }

    pub fn invoke_static(&mut self, class: &str, name: &str, signature: &str, regs: &[u16]) -> &mut Self {
        self.invoke(InvokeKind::Static, class, name, signature, regs)
    }

    pub fn invoke_interface(&mut self, class: &str, name: &str, signature: &str, regs: &[u16]) -> &mut Self {
        self.invoke(InvokeKind::Interface, class, name, signature, regs)
    }

    pub fn filled_new_array(&mut self, ty: &str, regs: &[u16]) -> &mut Self {
        record(&mut self.error, check_type_descriptor(ty, "filled-new-array type"));
        let list = self.register_list(regs);
        let range = if regs.len() > 5 { RANGE_BIT } else { 0 };
        self.push(Op::FilledNewArray, range, list, Ref::Type(ty.to_string()))
    }

    pub fn packed_switch(&mut self, reg: u16, first_key: i32, labels: &[&str]) -> &mut Self {
        self.payloads.push(PendingPayload::Packed {
            first_key,
            labels: labels.iter().map(|label| label.to_string()).collect(),
        });
        let payload = self.payloads.len() - 1;
        self.push(Op::Switch, reg, 0, Ref::Payload(payload))
    }

    pub fn sparse_switch(&mut self, reg: u16, cases: &[(i32, &str)]) -> &mut Self {
        if cases.windows(2).any(|pair| pair[0].0 >= pair[1].0) {
            self.fail(format!("{}: sparse-switch keys must be strictly increasing", self.what()));
        }
        self.payloads.push(PendingPayload::Sparse {
            keys: cases.iter().map(|case| case.0).collect(),
            labels: cases.iter().map(|case| case.1.to_string()).collect(),
        });
        let payload = self.payloads.len() - 1;
        self.push(Op::Switch, reg, 0, Ref::Payload(payload))
    }

    pub fn fill_array_data(&mut self, array_reg: u16, element_width: u8, data: &[u8]) -> &mut Self {
        if !matches!(element_width, 1 | 2 | 4 | 8) || !data.len().is_multiple_of(element_width as usize) {
            self.fail(format!("{}: fill-array-data width {element_width} does not divide {} data bytes", self.what(), data.len()));
        }
        self.payloads.push(PendingPayload::FillArray { element_width, data: data.to_vec() });
        let payload = self.payloads.len() - 1;
        self.push(Op::FillArrayData, array_reg, 0, Ref::Payload(payload))
    }

    /// Protected range `[start, end)` by label; handler catch
    /// type `None` is catch-all.
    pub fn try_catch(&mut self, start: &str, end: &str, handlers: &[(Option<&str>, &str)]) -> &mut Self {
        if handlers.is_empty() {
            self.fail(format!("{}: try range '{start}'..'{end}' has no handlers", self.what()));
        }
        for (catch, _) in handlers {
            if let Some(catch) = catch {
                record(&mut self.error, check_class_descriptor(catch, "catch type"));
            }
        }
        self.tries.push(PendingTry {
            start: start.to_string(),
            end: end.to_string(),
            handlers: handlers.iter().map(|(catch, target)| (catch.map(str::to_string), target.to_string())).collect(),
        });
        self
    }

    subop_helpers! {
        neg_int: Op::Unary, 0, reg; not_int: Op::Unary, 1, reg; neg_long: Op::Unary, 2, reg;
        not_long: Op::Unary, 3, reg; neg_float: Op::Unary, 4, reg; neg_double: Op::Unary, 5, reg;
        int_to_long: Op::Unary, 6, reg; int_to_float: Op::Unary, 7, reg; int_to_double: Op::Unary, 8, reg;
        long_to_int: Op::Unary, 9, reg; long_to_float: Op::Unary, 10, reg; long_to_double: Op::Unary, 11, reg;
        float_to_int: Op::Unary, 12, reg; float_to_long: Op::Unary, 13, reg; float_to_double: Op::Unary, 14, reg;
        double_to_int: Op::Unary, 15, reg; double_to_long: Op::Unary, 16, reg; double_to_float: Op::Unary, 17, reg;
        int_to_byte: Op::Unary, 18, reg; int_to_char: Op::Unary, 19, reg; int_to_short: Op::Unary, 20, reg;
    }

    subop_helpers! {
        add_int: Op::Binary, 0, regreg; sub_int: Op::Binary, 1, regreg; mul_int: Op::Binary, 2, regreg;
        div_int: Op::Binary, 3, regreg; rem_int: Op::Binary, 4, regreg; and_int: Op::Binary, 5, regreg;
        or_int: Op::Binary, 6, regreg; xor_int: Op::Binary, 7, regreg; shl_int: Op::Binary, 8, regreg;
        shr_int: Op::Binary, 9, regreg; ushr_int: Op::Binary, 10, regreg;
        add_long: Op::Binary, 11, regreg; sub_long: Op::Binary, 12, regreg; mul_long: Op::Binary, 13, regreg;
        div_long: Op::Binary, 14, regreg; rem_long: Op::Binary, 15, regreg; and_long: Op::Binary, 16, regreg;
        or_long: Op::Binary, 17, regreg; xor_long: Op::Binary, 18, regreg; shl_long: Op::Binary, 19, regreg;
        shr_long: Op::Binary, 20, regreg; ushr_long: Op::Binary, 21, regreg;
        add_float: Op::Binary, 22, regreg; sub_float: Op::Binary, 23, regreg; mul_float: Op::Binary, 24, regreg;
        div_float: Op::Binary, 25, regreg; rem_float: Op::Binary, 26, regreg;
        add_double: Op::Binary, 27, regreg; sub_double: Op::Binary, 28, regreg; mul_double: Op::Binary, 29, regreg;
        div_double: Op::Binary, 30, regreg; rem_double: Op::Binary, 31, regreg;
        cmp_long: Op::Compare, 0, regreg; cmpl_float: Op::Compare, 1, regreg; cmpg_float: Op::Compare, 2, regreg;
        cmpl_double: Op::Compare, 3, regreg; cmpg_double: Op::Compare, 4, regreg;
        aget: Op::ArrayGet, 0, regreg; aget_wide: Op::ArrayGet, 1, regreg; aget_object: Op::ArrayGet, 2, regreg;
        aget_boolean: Op::ArrayGet, 3, regreg; aget_byte: Op::ArrayGet, 4, regreg; aget_char: Op::ArrayGet, 5, regreg;
        aget_short: Op::ArrayGet, 6, regreg;
        aput: Op::ArrayPut, 0, regreg; aput_wide: Op::ArrayPut, 1, regreg; aput_object: Op::ArrayPut, 2, regreg;
        aput_boolean: Op::ArrayPut, 3, regreg; aput_byte: Op::ArrayPut, 4, regreg; aput_char: Op::ArrayPut, 5, regreg;
        aput_short: Op::ArrayPut, 6, regreg;
    }

    subop_helpers! {
        add_int_lit16: Op::BinaryLit, 0, lit; rsub_int_lit16: Op::BinaryLit, 1, lit;
        mul_int_lit16: Op::BinaryLit, 2, lit; div_int_lit16: Op::BinaryLit, 3, lit;
        rem_int_lit16: Op::BinaryLit, 4, lit; and_int_lit16: Op::BinaryLit, 5, lit;
        or_int_lit16: Op::BinaryLit, 6, lit; xor_int_lit16: Op::BinaryLit, 7, lit;
        add_int_lit8: Op::BinaryLit, 8, lit; rsub_int_lit8: Op::BinaryLit, 9, lit;
        mul_int_lit8: Op::BinaryLit, 10, lit; div_int_lit8: Op::BinaryLit, 11, lit;
        rem_int_lit8: Op::BinaryLit, 12, lit; and_int_lit8: Op::BinaryLit, 13, lit;
        or_int_lit8: Op::BinaryLit, 14, lit; xor_int_lit8: Op::BinaryLit, 15, lit;
        shl_int_lit8: Op::BinaryLit, 16, lit; shr_int_lit8: Op::BinaryLit, 17, lit;
        ushr_int_lit8: Op::BinaryLit, 18, lit;
    }

    subop_helpers! {
        if_eq: 0, branch; if_ne: 1, branch; if_lt: 2, branch; if_ge: 3, branch;
        if_gt: 4, branch; if_le: 5, branch;
    }

    subop_helpers! {
        if_eqz: 6, branchz; if_nez: 7, branchz; if_ltz: 8, branchz; if_gez: 9, branchz;
        if_gtz: 10, branchz; if_lez: 11, branchz;
    }

    fn field_op(&mut self, op: Op, subop: u32, dst: u16, object: Option<u16>,
                (class, name, ty): (&str, &str, &str)) -> &mut Self {
        record(&mut self.error, check_class_descriptor(class, "field class"));
        record(&mut self.error, check_name(name, "field"));
        record(&mut self.error, check_type_descriptor(ty, "field type"));
        let aux = match object {
            Some(reg) => subop | (reg as u32) << 16,
            None => subop,
        };
        self.push(op, dst, aux, Ref::Field(class.to_string(), name.to_string(), ty.to_string()))
    }
}

macro_rules! field_helpers {
    ($($name:ident: $op:expr, $subop:expr, static;)*) => {$(
        impl MethodBuilder {
            pub fn $name(&mut self, reg: u16, class: &str, name: &str, ty: &str) -> &mut Self {
                self.field_op($op, $subop, reg, None, (class, name, ty))
            }
        }
    )*};
    ($($name:ident: $op:expr, $subop:expr, instance;)*) => {$(
        impl MethodBuilder {
            pub fn $name(&mut self, reg: u16, object_reg: u16, class: &str, name: &str, ty: &str) -> &mut Self {
                self.field_op($op, $subop, reg, Some(object_reg), (class, name, ty))
            }
        }
    )*};
}

field_helpers! {
    sget: Op::StaticGet, 0, static; sget_wide: Op::StaticGet, 1, static;
    sget_object: Op::StaticGet, 2, static; sget_boolean: Op::StaticGet, 3, static;
    sget_byte: Op::StaticGet, 4, static; sget_char: Op::StaticGet, 5, static;
    sget_short: Op::StaticGet, 6, static;
    sput: Op::StaticPut, 0, static; sput_wide: Op::StaticPut, 1, static;
    sput_object: Op::StaticPut, 2, static; sput_boolean: Op::StaticPut, 3, static;
    sput_byte: Op::StaticPut, 4, static; sput_char: Op::StaticPut, 5, static;
    sput_short: Op::StaticPut, 6, static;
}

field_helpers! {
    iget: Op::InstanceGet, 0, instance; iget_wide: Op::InstanceGet, 1, instance;
    iget_object: Op::InstanceGet, 2, instance; iget_boolean: Op::InstanceGet, 3, instance;
    iget_byte: Op::InstanceGet, 4, instance; iget_char: Op::InstanceGet, 5, instance;
    iget_short: Op::InstanceGet, 6, instance;
    iput: Op::InstancePut, 0, instance; iput_wide: Op::InstancePut, 1, instance;
    iput_object: Op::InstancePut, 2, instance; iput_boolean: Op::InstancePut, 3, instance;
    iput_byte: Op::InstancePut, 4, instance; iput_char: Op::InstancePut, 5, instance;
    iput_short: Op::InstancePut, 6, instance;
}

/// Fluent program builder: add classes, then [`Self::build`].
#[derive(Default)]
pub struct ProgramBuilder {
    classes: Vec<ClassBuilder>,
    error: Option<String>,
}

impl ProgramBuilder {
    fn fail(&mut self, err: String) {
        if self.error.is_none() {
            self.error = Some(err);
        }
    }

    pub fn new() -> Self { Self::default() }

    pub fn class(&mut self, descriptor: &str, access: Access,
                 build: impl FnOnce(&mut ClassBuilder)) -> &mut Self {
        let mut class = ClassBuilder::new(descriptor, access);
        build(&mut class);
        if self.classes.iter().any(|seen| seen.descriptor == descriptor) {
            self.fail(format!("duplicate class definition for {descriptor}"));
        }
        self.classes.push(class);
        self
    }

    pub fn build(self) -> Result<Program, String> {
        if let Some(err) = self.error {
            return Err(err);
        }
        let mut pools = Builder::default();
        let mut classes = Vec::with_capacity(self.classes.len());
        for class in self.classes {
            classes.push(build_class(&mut pools, class)?);
        }
        let program = Program {
            strings: pools.strings.items.into_boxed_slice(),
            types: pools.types.items.into_boxed_slice(),
            protos: pools.protos.items.into_boxed_slice(),
            fields: pools.fields.items.into_boxed_slice(),
            methods: pools.methods.items.into_boxed_slice(),
            method_handles: pools.method_handles.items.into_boxed_slice(),
            call_sites: pools.call_sites.items.into_boxed_slice(),
            classes: classes.into_boxed_slice(),
        };
        program.validate()?;
        Ok(program)
    }

    pub fn build_shared(self) -> Result<SharedProgram, String> {
        Ok(self.build()?.share())
    }
}

fn build_class(pools: &mut Builder, class: ClassBuilder) -> Result<ClassDef, String> {
    if let Some(err) = class.error {
        return Err(err);
    }
    let superclass = match (&class.superclass, class.descriptor.as_str()) {
        (Some(superclass), _) => {
            if class.access.contains(Access::INTERFACE) && superclass != "Ljava/lang/Object;" {
                return Err(format!("{}: interface superclass must be Ljava/lang/Object;", class.descriptor));
            }
            Some(pools.ty(superclass))
        }
        (None, "Ljava/lang/Object;") => None,
        (None, _) => Some(pools.ty("Ljava/lang/Object;")),
    };
    let mut static_fields = Vec::new();
    let mut instance_fields = Vec::new();
    for field in &class.fields {
        let initial_value = field.initial.as_ref().map(|initial| match initial {
            Initial::Byte(value) => AnnotationValue::Byte(*value),
            Initial::Short(value) => AnnotationValue::Short(*value),
            Initial::Char(value) => AnnotationValue::Char(*value),
            Initial::Int(value) => AnnotationValue::Int(*value),
            Initial::Long(value) => AnnotationValue::Long(*value),
            Initial::Float(value) => AnnotationValue::Float(*value),
            Initial::Double(value) => AnnotationValue::Double(*value),
            Initial::Boolean(value) => AnnotationValue::Boolean(*value),
            Initial::String(value) => AnnotationValue::String(pools.string(value)),
        });
        let built = Field {
            reference: pools.field(&class.descriptor, &field.name, &field.ty),
            access: field.access,
            annotations: Box::new([]),
            initial_value,
        };
        if field.access.contains(Access::STATIC) {
            static_fields.push(built);
        } else {
            instance_fields.push(built);
        }
    }
    let mut direct_methods = Vec::new();
    let mut virtual_methods = Vec::new();
    for method in class.methods {
        let direct = method.access.contains(Access::STATIC)
            || method.access.contains(Access::PRIVATE)
            || method.name.starts_with('<');
        let built = build_method(pools, method)?;
        if direct {
            direct_methods.push(built);
        } else {
            virtual_methods.push(built);
        }
    }
    Ok(ClassDef {
        ty: pools.ty(&class.descriptor),
        access: class.access,
        superclass,
        interfaces: class.interfaces.iter().map(|interface| pools.ty(interface)).collect(),
        source_file: class.source_file.as_deref().map(|name| pools.string(name)),
        static_fields: static_fields.into_boxed_slice(),
        instance_fields: instance_fields.into_boxed_slice(),
        direct_methods: direct_methods.into_boxed_slice(),
        virtual_methods: virtual_methods.into_boxed_slice(),
        annotations: Box::new([]),
    })
}

fn build_method(pools: &mut Builder, method: MethodBuilder) -> Result<MethodDef, String> {
    if let Some(err) = method.error {
        return Err(err);
    }
    let what = method.what();
    let code = if method.access.contains(Access::ABSTRACT) || method.access.contains(Access::NATIVE) {
        None
    } else {
        if method.insns.is_empty() {
            return Err(format!("{what}: method has no instructions"));
        }
        let registers = method.registers_total();
        if let Some(max_reg) = method.max_reg
            && max_reg >= registers {
            return Err(format!("{what}: register {max_reg} out of range ({registers} registers)"));
        }
        let label = |name: &str| -> Result<InsnId, String> {
            method.labels.get(name)
                .map(|index| InsnId(*index as u32))
                .ok_or_else(|| format!("{what}: unknown label '{name}'"))
        };
        let mut payloads = Vec::with_capacity(method.payloads.len());
        for payload in &method.payloads {
            payloads.push(match payload {
                PendingPayload::Packed { first_key, labels } => Payload::PackedSwitch {
                    first_key: *first_key,
                    targets: labels.iter().map(|name| label(name)).collect::<Result<Vec<_>, _>>()?.into_boxed_slice(),
                },
                PendingPayload::Sparse { keys, labels } => Payload::SparseSwitch {
                    keys: keys.clone().into_boxed_slice(),
                    targets: labels.iter().map(|name| label(name)).collect::<Result<Vec<_>, _>>()?.into_boxed_slice(),
                },
                PendingPayload::WideConst(value) => Payload::WideConst(*value),
                PendingPayload::FillArray { element_width, data } => Payload::FillArray {
                    element_width: *element_width,
                    size: (data.len() / *element_width as usize) as u32,
                    data: data.clone().into_boxed_slice(),
                },
                PendingPayload::InvokePolymorphic { signature, registers } => Payload::InvokePolymorphic {
                    proto: pools.proto(signature)?,
                    registers: RegisterListId(*registers),
                },
            });
        }
        let mut insns = Vec::with_capacity(method.insns.len());
        for pending in &method.insns {
            let (operand, _) = operand_spec(pending.op);
            let operand = if pending.op == Op::Const && matches!(pending.reference, Ref::Payload(_)) {
                Operand::Lit64
            } else {
                operand
            };
            let src = match &pending.reference {
                Ref::None => 0,
                Ref::Reg(reg) => *reg as u32,
                Ref::Lit(value) => *value as u32,
                Ref::Text(text) => pools.string(text).0,
                Ref::Type(ty) => pools.ty(ty).0,
                Ref::Field(class, name, ty) => pools.field(class, name, ty).0,
                Ref::Method(class, name, signature) => pools.method(class, name, signature)?.0,
                Ref::Label(name) => label(name)?.0,
                Ref::Payload(index) => *index as u32,
                Ref::Proto(signature) => pools.proto(signature)?.0,
                Ref::HandleField(kind, class, name, ty) => {
                    let field = pools.field(class, name, ty);
                    pools.method_handle(*kind, HandleTarget::Field(field), &format!("{kind}:{class}->{name}:{ty}")).0
                }
                Ref::HandleMethod(kind, class, name, signature) => {
                    let method = pools.method(class, name, signature)?;
                    pools.method_handle(*kind, HandleTarget::Method(method), &format!("{kind}:{class}->{name}{signature}")).0
                }
            };
            insns.push(Insn { op: pending.op, operand, dst: pending.dst, src, aux: pending.aux });
        }
        let mut tries = Vec::with_capacity(method.tries.len());
        for item in &method.tries {
            let start = label(&item.start)?;
            let end = label(&item.end)?;
            if start.0 >= end.0 {
                return Err(format!("{what}: try range '{}'..'{}' is empty or reversed", item.start, item.end));
            }
            let mut handlers = Vec::with_capacity(item.handlers.len());
            for (catch, target) in &item.handlers {
                handlers.push(Handler {
                    catch: catch.as_deref().map(|catch| pools.ty(catch)),
                    target: label(target)?,
                });
            }
            tries.push(Try { start, end, handlers: handlers.into_boxed_slice() });
        }
        Some(Arc::new(Code {
            registers,
            ins: method.ins,
            outs: method.outs,
            insns: insns.into_boxed_slice(),
            payloads: Arc::from(payloads.into_boxed_slice()),
            register_lists: method.register_lists.into_boxed_slice(),
            tries: Arc::from(tries.into_boxed_slice()),
            debug: DebugInfo {
                lines: method.lines.iter().map(|(index, line)| (InsnId(*index as u32), *line)).collect(),
                ..DebugInfo::default()
            },
        }))
    };
    Ok(MethodDef {
        reference: pools.method(&method.class, &method.name, &method.signature)?,
        access: method.access,
        code,
        annotations: Box::new([]),
        parameter_annotations: empty_parameter_annotations(method.params.len()),
        annotation_default: None,
    })
}
