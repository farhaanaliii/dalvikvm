//! Canonical Program IR, Stage 1 spec and types only.
//!
//! Pipeline: dex/apk/jar frontend and smali frontend both emit this
//! one IR, then linker, predecode, interpreter. There is no dex
//! writer and no smali printer; frontends are input-only and the IR
//! is the single central form every later stage reads.
//!
//! Invariants, enforced by [`Program::validate`]:
//! - No byte offsets and no dex pool indexes anywhere in the IR.
//!   Every reference is an interned id into this program's own
//!   tables, so a smali-built program and a dex-built program with
//!   the same meaning are the same value.
//! - Branch, switch, try, handler, and debug targets are
//!   instruction indexes ([`InsnId`]) inside their own method.
//! - A built program is immutable and shared as
//!   `Arc<Program>` ([`SharedProgram`]). Linking is lazy and
//!   semantic: ids stay unresolved here, the linker resolves a
//!   reference on first use and caches outside the IR, so the IR
//!   itself never mutates and never holds Vm-local state.
//! - Instructions are compact fixed-size records ([`Insn`],
//!   16 bytes). Payload data (switch tables, fill-array data,
//!   string/type/field/method references) lives in program tables
//!   or method side tables, never inline as variable-length bytes.
//! - Annotations, debug info, and tries are generic data on the
//!   class, field, method, and code records. No frontend-specific
//!   form survives into the IR.
//!
//! Stage 1 is spec plus types plus validation. No frontend emits
//! IR yet and the interpreter does not read it, so performance is
//! unchanged by construction; any later switch must prove no loss
//! on the frozen gate before it lands.

use std::sync::Arc;

macro_rules! id_type {
    ($name:ident) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub u32);
        impl $name {
            pub fn index(self) -> usize {
                self.0 as usize
            }
        }
    };
}

id_type!(StringId);
id_type!(TypeId);
id_type!(ProtoId);
id_type!(FieldId);
id_type!(MethodId);
id_type!(ClassId);
id_type!(InsnId);
id_type!(PayloadId);

/// Canonical operation. One variant per semantic operation family;
/// the exact sub-operation (for example which arithmetic operator
/// or which invoke kind) rides in [`Insn::aux`] using the same
/// numbering the predecode stage already defines, so the opcode
/// table stays the single source and is never duplicated here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum Op {
    Nop = 0,
    Move,
    MoveResult,
    MoveException,
    Return,
    Const,
    ConstString,
    ConstClass,
    Monitor,
    CheckCast,
    InstanceOf,
    ArrayLength,
    NewInstance,
    NewArray,
    FilledNewArray,
    FillArrayData,
    Throw,
    Goto,
    Switch,
    Compare,
    Branch,
    ArrayGet,
    ArrayPut,
    InstanceGet,
    InstancePut,
    StaticGet,
    StaticPut,
    Invoke,
    Unary,
    Binary,
    BinaryLit,
}

/// What [`Insn::src`] means for an instruction. The frontend sets
/// this once; validation and predecode read only this, never a
/// frontend-specific encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Operand {
    None = 0,
    Reg,
    Lit32,
    StringRef,
    TypeRef,
    FieldRef,
    MethodRef,
    BranchTarget,
    PayloadRef,
}

/// One compact instruction. `dst` is the destination or first
/// register, `src` is interpreted by `operand`, `aux` carries the
/// sub-operation and any second register or small literal the
/// operation defines. Register lists for invoke and filled-new-array
/// live in the method register-list side table, indexed by `aux`
/// when the operation needs one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Insn {
    pub op: Op,
    pub operand: Operand,
    pub dst: u16,
    pub src: u32,
    pub aux: u32,
}

const _: () = assert!(std::mem::size_of::<Insn>() <= 16);

impl Insn {
    pub fn branch_target(self) -> Option<InsnId> {
        if self.operand == Operand::BranchTarget {
            Some(InsnId(self.src))
        } else {
            None
        }
    }
}

/// Switch and fill-array payload, lifted out of the instruction
/// stream. Targets are instruction indexes, never byte offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Payload {
    PackedSwitch {
        first_key: i32,
        targets: Box<[InsnId]>,
    },
    SparseSwitch {
        keys: Box<[i32]>,
        targets: Box<[InsnId]>,
    },
    FillArray {
        element_width: u8,
        data: Box<[u8]>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proto {
    pub shorty: StringId,
    pub return_type: TypeId,
    pub parameters: Box<[TypeId]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FieldRef {
    pub class: TypeId,
    pub ty: TypeId,
    pub name: StringId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MethodRef {
    pub class: TypeId,
    pub proto: ProtoId,
    pub name: StringId,
}

/// Generic annotation value. Recursive forms are boxed; field and
/// enum values are interned references, not pool indexes.
#[derive(Debug, Clone, PartialEq)]
pub enum AnnotationValue {
    Byte(i8),
    Short(i16),
    Char(u16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    String(StringId),
    Type(TypeId),
    Field(FieldId),
    Enum(FieldId),
    Array(Box<[AnnotationValue]>),
    Annotation(Box<Annotation>),
    Null,
    Boolean(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub visibility: u8,
    pub ty: TypeId,
    pub elements: Box<[(StringId, AnnotationValue)]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub reference: FieldId,
    pub access_flags: u32,
    pub annotations: Box<[Annotation]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handler {
    /// `None` is the catch-all handler.
    pub catch: Option<TypeId>,
    pub target: InsnId,
}

/// Protected range is `[start, end)` in instruction indexes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Try {
    pub start: InsnId,
    pub end: InsnId,
    pub handlers: Box<[Handler]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Local {
    pub name: Option<StringId>,
    pub ty: Option<TypeId>,
    pub signature: Option<StringId>,
    pub start: InsnId,
    pub end: InsnId,
    pub register: u16,
}

/// Generic debug data: line table and locals, both keyed by
/// instruction index. Absent debug info is empty tables, not a
/// frontend-specific marker.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DebugInfo {
    pub lines: Box<[(InsnId, u32)]>,
    pub locals: Box<[Local]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    pub registers: u16,
    pub ins: u16,
    pub outs: u16,
    pub insns: Box<[Insn]>,
    pub payloads: Box<[Payload]>,
    /// Register lists for invoke and filled-new-array, indexed by
    /// `Insn::aux` for those operations.
    pub register_lists: Box<[Box<[u16]>]>,
    pub tries: Box<[Try]>,
    pub debug: DebugInfo,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Method {
    pub reference: MethodId,
    pub access_flags: u32,
    pub code: Option<Code>,
    pub annotations: Box<[Annotation]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Class {
    pub ty: TypeId,
    pub access_flags: u32,
    pub superclass: Option<TypeId>,
    pub interfaces: Box<[TypeId]>,
    pub source_file: Option<StringId>,
    pub static_fields: Box<[Field]>,
    pub instance_fields: Box<[Field]>,
    pub direct_methods: Box<[Method]>,
    pub virtual_methods: Box<[Method]>,
    pub annotations: Box<[Annotation]>,
}

/// One immutable program: interned tables plus class definitions.
/// Frontends build this once; linker, predecode, and interpreter
/// only read it through [`SharedProgram`].
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub strings: Box<[Arc<str>]>,
    /// Type descriptors, interned through `strings` indexes kept
    /// separate so a type id can never be used as a string id.
    pub types: Box<[StringId]>,
    pub protos: Box<[Proto]>,
    pub fields: Box<[FieldRef]>,
    pub methods: Box<[MethodRef]>,
    pub classes: Box<[Class]>,
}

pub type SharedProgram = Arc<Program>;

impl Program {
    pub fn share(self) -> SharedProgram {
        Arc::new(self)
    }

    /// Check every interned id, branch target, try range, handler
    /// target, payload target, and debug range. A frontend bug
    /// fails here with the exact broken reference instead of
    /// reaching the linker as a silent wrong target.
    pub fn validate(&self) -> Result<(), String> {
        for (i, ty) in self.types.iter().enumerate() {
            self.check_string(*ty, &format!("type {i}"))?;
        }
        for (i, proto) in self.protos.iter().enumerate() {
            self.check_string(proto.shorty, &format!("proto {i} shorty"))?;
            self.check_type(proto.return_type, &format!("proto {i} return"))?;
            for param in &proto.parameters {
                self.check_type(*param, &format!("proto {i} parameter"))?;
            }
        }
        for (i, field) in self.fields.iter().enumerate() {
            self.check_type(field.class, &format!("field {i} class"))?;
            self.check_type(field.ty, &format!("field {i} type"))?;
            self.check_string(field.name, &format!("field {i} name"))?;
        }
        for (i, method) in self.methods.iter().enumerate() {
            self.check_type(method.class, &format!("method {i} class"))?;
            self.check_string(method.name, &format!("method {i} name"))?;
            if method.proto.index() >= self.protos.len() {
                return Err(format!("method {i} proto {} out of range", method.proto.0));
            }
        }
        for class in &self.classes {
            self.validate_class(class)?;
        }
        Ok(())
    }

    fn check_string(&self, id: StringId, what: &str) -> Result<(), String> {
        if id.index() >= self.strings.len() {
            return Err(format!("{what} string {} out of range", id.0));
        }
        Ok(())
    }

    fn check_type(&self, id: TypeId, what: &str) -> Result<(), String> {
        if id.index() >= self.types.len() {
            return Err(format!("{what} type {} out of range", id.0));
        }
        Ok(())
    }

    fn validate_class(&self, class: &Class) -> Result<(), String> {
        self.check_type(class.ty, "class")?;
        if let Some(superclass) = class.superclass {
            self.check_type(superclass, "superclass")?;
        }
        for interface in &class.interfaces {
            self.check_type(*interface, "interface")?;
        }
        if let Some(source) = class.source_file {
            self.check_string(source, "source file")?;
        }
        for field in class.static_fields.iter().chain(&class.instance_fields) {
            if field.reference.index() >= self.fields.len() {
                return Err(format!("field {} out of range", field.reference.0));
            }
            self.validate_annotations(&field.annotations)?;
        }
        self.validate_annotations(&class.annotations)?;
        for method in class.direct_methods.iter().chain(&class.virtual_methods) {
            self.validate_method(method)?;
        }
        Ok(())
    }

    fn validate_annotations(&self, annotations: &[Annotation]) -> Result<(), String> {
        for annotation in annotations {
            self.check_type(annotation.ty, "annotation")?;
            for (name, value) in &annotation.elements {
                self.check_string(*name, "annotation element")?;
                self.validate_value(value)?;
            }
        }
        Ok(())
    }

    fn validate_value(&self, value: &AnnotationValue) -> Result<(), String> {
        match value {
            AnnotationValue::String(id) => self.check_string(*id, "annotation string"),
            AnnotationValue::Type(id) => self.check_type(*id, "annotation type"),
            AnnotationValue::Field(id) | AnnotationValue::Enum(id) => {
                if id.index() >= self.fields.len() {
                    return Err(format!("annotation field {} out of range", id.0));
                }
                Ok(())
            }
            AnnotationValue::Array(values) => {
                for value in values {
                    self.validate_value(value)?;
                }
                Ok(())
            }
            AnnotationValue::Annotation(annotation) => {
                self.validate_annotations(std::slice::from_ref(annotation))
            }
            _ => Ok(()),
        }
    }

    fn validate_method(&self, method: &Method) -> Result<(), String> {
        if method.reference.index() >= self.methods.len() {
            return Err(format!("method {} out of range", method.reference.0));
        }
        self.validate_annotations(&method.annotations)?;
        let Some(code) = &method.code else {
            return Ok(());
        };
        let count = code.insns.len();
        let target = |id: InsnId, what: &str| -> Result<(), String> {
            if id.index() >= count {
                return Err(format!(
                    "{what} target {} out of range ({count} insns)",
                    id.0
                ));
            }
            Ok(())
        };
        for (i, insn) in code.insns.iter().enumerate() {
            match insn.operand {
                Operand::BranchTarget => target(InsnId(insn.src), &format!("insn {i} branch"))?,
                Operand::StringRef => {
                    self.check_string(StringId(insn.src), &format!("insn {i}"))?
                }
                Operand::TypeRef => self.check_type(TypeId(insn.src), &format!("insn {i}"))?,
                Operand::FieldRef if (insn.src as usize) >= self.fields.len() => {
                    return Err(format!("insn {i} field {} out of range", insn.src));
                }
                Operand::MethodRef if (insn.src as usize) >= self.methods.len() => {
                    return Err(format!("insn {i} method {} out of range", insn.src));
                }
                Operand::PayloadRef if (insn.src as usize) >= code.payloads.len() => {
                    return Err(format!("insn {i} payload {} out of range", insn.src));
                }
                _ => {}
            }
            if matches!(insn.op, Op::Invoke | Op::FilledNewArray)
                && (insn.aux as usize) >= code.register_lists.len()
            {
                return Err(format!("insn {i} register list {} out of range", insn.aux));
            }
        }
        for payload in &code.payloads {
            let targets = match payload {
                Payload::PackedSwitch { targets, .. } => targets,
                Payload::SparseSwitch { keys, targets } => {
                    if keys.len() != targets.len() {
                        return Err("sparse switch keys/targets length mismatch".to_string());
                    }
                    targets
                }
                Payload::FillArray { .. } => continue,
            };
            for id in targets {
                target(*id, "switch")?;
            }
        }
        for item in &code.tries {
            if item.start.index() > item.end.index() || item.end.index() > count {
                return Err(format!(
                    "try range {}..{} out of range ({count} insns)",
                    item.start.0, item.end.0
                ));
            }
            for handler in &item.handlers {
                if let Some(catch) = handler.catch {
                    self.check_type(catch, "handler catch")?;
                }
                target(handler.target, "handler")?;
            }
        }
        for (id, _) in &code.debug.lines {
            target(*id, "debug line")?;
        }
        for local in &code.debug.locals {
            if local.start.index() > local.end.index() || local.end.index() > count {
                return Err(format!(
                    "local range {}..{} out of range",
                    local.start.0, local.end.0
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(branch_src: u32) -> Program {
        Program {
            strings: vec![Arc::from("Ljava/lang/Object;"), Arc::from("main")].into_boxed_slice(),
            types: vec![StringId(0)].into_boxed_slice(),
            protos: vec![Proto {
                shorty: StringId(1),
                return_type: TypeId(0),
                parameters: Box::new([]),
            }]
            .into_boxed_slice(),
            fields: Box::new([]),
            methods: vec![MethodRef {
                class: TypeId(0),
                proto: ProtoId(0),
                name: StringId(1),
            }]
            .into_boxed_slice(),
            classes: vec![Class {
                ty: TypeId(0),
                access_flags: 0,
                superclass: None,
                interfaces: Box::new([]),
                source_file: None,
                static_fields: Box::new([]),
                instance_fields: Box::new([]),
                direct_methods: vec![Method {
                    reference: MethodId(0),
                    access_flags: 0,
                    code: Some(Code {
                        registers: 1,
                        ins: 0,
                        outs: 0,
                        insns: vec![
                            Insn {
                                op: Op::Branch,
                                operand: Operand::BranchTarget,
                                dst: 0,
                                src: branch_src,
                                aux: 0,
                            },
                            Insn {
                                op: Op::Return,
                                operand: Operand::None,
                                dst: 0,
                                src: 0,
                                aux: 0,
                            },
                        ]
                        .into_boxed_slice(),
                        payloads: Box::new([]),
                        register_lists: Box::new([]),
                        tries: Box::new([]),
                        debug: DebugInfo::default(),
                    }),
                    annotations: Box::new([]),
                }]
                .into_boxed_slice(),
                virtual_methods: Box::new([]),
                annotations: Box::new([]),
            }]
            .into_boxed_slice(),
        }
    }

    #[test]
    fn valid_program_passes_and_shares() {
        let shared = program(1).share();
        shared.validate().unwrap();
        assert_eq!(
            shared.classes[0].direct_methods[0]
                .code
                .as_ref()
                .unwrap()
                .insns[0]
                .branch_target(),
            Some(InsnId(1))
        );
    }

    #[test]
    fn branch_target_is_insn_index_checked() {
        let err = program(2).validate().unwrap_err();
        assert!(err.contains("branch target 2 out of range"), "{err}");
    }
}
