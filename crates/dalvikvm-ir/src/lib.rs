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
//! Dex frontend emits this IR and predecode reads only it; the
//! interpreter switch must prove no loss on the frozen gate.

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;

pub mod builder;
#[doc(hidden)]
pub mod hash;
#[doc(hidden)]
pub mod layout;
#[doc(hidden)]
pub mod opcode;

pub use builder::{ClassBuilder, Initial, MethodBuilder, ProgramBuilder, RawRef};

/// Descriptor to internal class name: strip the `L` prefix and
/// `;` suffix when present. The one definition every crate uses.
#[doc(hidden)]
pub fn clean_class_name(s: &str) -> &str {
    let s = s.strip_prefix('L').unwrap_or(s);
    s.strip_suffix(';').unwrap_or(s)
}

/// Central descriptor grammar: the one definition every
/// frontend and the builder parse type and signature text with.
#[doc(hidden)]
pub fn descriptor_end(text: &str, allow_void: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut at = 0;
    while bytes.get(at) == Some(&b'[') { at += 1; }
    if at > 255 { return None; }
    match bytes.get(at) {
        Some(b'Z' | b'B' | b'C' | b'S' | b'I' | b'J' | b'F' | b'D') => Some(at + 1),
        Some(b'V') if allow_void && at == 0 => Some(1),
        Some(b'L') => {
            let end = text[at..].find(';')? + at;
            let name = &text[at + 1..end];
            let valid = !name.is_empty() && name.split('/').all(|part| !part.is_empty() && !part.chars().any(|ch| matches!(ch, '.' | ';' | '[' | '(' | ')' | ':') || ch.is_control()));
            valid.then_some(end + 1)
        }
        _ => None,
    }
}

#[doc(hidden)]
pub fn split_signature(signature: &str) -> Result<(Vec<&str>, &str), String> {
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

#[doc(hidden)]
pub fn take_type(text: &str) -> Result<(&str, &str), String> {
    let end = descriptor_end(text, true).ok_or_else(|| format!("bad type '{text}'"))?;
    Ok((&text[..end], &text[end..]))
}

#[doc(hidden)]
pub fn shorty_of(descriptor: &str) -> char {
    match descriptor.chars().next().unwrap() {
        'L' | '[' => 'L',
        other => other,
    }
}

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
id_type!(RegisterListId);
id_type!(CallSiteId);
id_type!(MethodHandleId);

/// One intern pool: items in first-seen order, key lookup returns
/// the existing id. Both frontends build program tables through
/// this, so pool order and duplicate handling match by construction.
#[doc(hidden)]
pub struct Pool<T> {
    pub items: Vec<T>,
    ids: HashMap<String, u32>,
}

impl<T> Default for Pool<T> {
    fn default() -> Self { Self { items: Vec::new(), ids: HashMap::new() } }
}

impl<T> Pool<T> {
    pub fn get(&self, key: &str) -> Option<u32> { self.ids.get(key).copied() }

    pub fn push(&mut self, key: &str, item: T) -> u32 {
        let id = self.items.len() as u32;
        self.items.push(item);
        self.ids.insert(key.into(), id);
        id
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self { items: Vec::with_capacity(capacity), ids: HashMap::with_capacity(capacity) }
    }

    /// Positional pool entry: item keeps its pool index even when
    /// a forged pool repeats a key; lookup keeps the first id.
    pub fn push_first(&mut self, key: &str, item: T) -> u32 {
        let id = self.items.len() as u32;
        self.items.push(item);
        self.ids.entry(key.into()).or_insert(id);
        id
    }

    pub fn intern(&mut self, key: &str, make: impl FnOnce() -> T) -> u32 {
        self.get(key).unwrap_or_else(|| self.push(key, make()))
    }
}

#[macro_export]
#[doc(hidden)]
macro_rules! builder_pools {
    ($($field:ident: $item:ty),* $(,)?) => {
        #[derive(Default)]
        struct Builder { $($field: Pool<$item>,)* }
    };
}

#[macro_export]
#[doc(hidden)]
macro_rules! builder_intern {
    () => {
        impl Builder {
            fn string(&mut self, value: &str) -> StringId {
                StringId(self.strings.intern(value, || Arc::from(value)))
            }

            fn ty(&mut self, descriptor: &str) -> TypeId {
                if let Some(id) = self.types.get(descriptor) {
                    return TypeId(id);
                }
                let name = self.string(descriptor);
                TypeId(self.types.push(descriptor, name))
            }
        }
    };
}

/// Canonical operation. One variant per semantic operation family;
/// the exact sub-operation rides in [`Insn::aux`] under the frozen
/// IR numbering defined in this module ([`subop_limit`] and the
/// per-family kind enums). IR numbering is its own authority:
/// frontends translate dex/smali encodings into it and predecode
/// translates out of it, neither side's numbering leaks in.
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
    InvokePolymorphic,
    InvokeCustom,
    ConstMethodHandle,
    ConstMethodType,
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
    ProtoRef,
    CallSiteRef,
    MethodHandleRef,
    Lit64,
}

/// Width/result tag carried in `aux` for Move, Return, and
/// CheckCast. Final numbering, frozen: frontends normalize every
/// move/return encoding width (4/16/range forms) to this tag and
/// never encode width in the opcode again. CheckCast is always
/// `Object`; Return adds `Void` as value 3 via [`ReturnKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Width {
    Single = 0,
    Wide = 1,
    Object = 2,
}

pub type MoveKind = Width;
pub type CheckCastKind = Width;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum ReturnKind {
    Single = 0,
    Wide = 1,
    Object = 2,
    Void = 3,
}

/// Const sub-kind, final. `I32`: Operand::Lit32, value in `src`,
/// aux = 0. `WideI64`: Operand::Lit64, aux indexes the method
/// payload side table entry Payload::WideConst, and that payload
/// is the sole authority for the value: `src` must be 0 and is
/// never read, so no second copy can disagree. No other
/// wide-const encoding exists; frontends must not split a wide
/// const into two instructions or truncate it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum ConstKind {
    I32 = 0,
    WideI64 = 1,
}

/// Invoke kind, frozen IR numbering. Home is `Insn::dst` bits
/// 0..3 for Op::Invoke (dst is otherwise unused there), with the
/// range form in dst bit 3; every other dst bit must be 0. The
/// register list stays in `aux` as a side-table index, so kind,
/// range, method (`src`), and registers each have exactly one
/// home. InvokeCustom, InvokePolymorphic, and FilledNewArray use
/// dst bit 0 as their range flag, other dst bits 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum InvokeKind {
    Virtual = 0,
    Super = 1,
    Direct = 2,
    Static = 3,
    Interface = 4,
}

pub const INVOKE_RANGE_BIT: u16 = 1 << 3;
pub const RANGE_BIT: u16 = 1;

/// Frozen sub-operation numbering, IR-owned, sequential in dex
/// opcode order within each family. `aux` low 16 bits hold the
/// sub-operation; [`subop_limit`] is the central bound validation
/// enforces per Op. Families: Compare cmp-long/cmpl-float/
/// cmpg-float/cmpl-double/cmpg-double (0..5); Branch if-eq/ne/
/// lt/ge/gt/le then if-eqz/nez/ltz/gez/gtz/lez (0..12, second
/// register only below 6); Array and Field normal/wide/object/
/// boolean/byte/char/short (0..7); Monitor enter/exit (0..2);
/// Unary neg/not/convert in dex order (0..21); Binary int ops
/// add/sub/mul/div/rem/and/or/xor/shl/shr/ushr, then long, then
/// float and double add/sub/mul/div/rem (0..32); BinaryLit
/// lit16 add/rsub/mul/div/rem/and/or/xor then lit8 add/rsub/mul/
/// div/rem/and/or/xor/shl/shr/ushr (0..19).
/// What `aux` means for an operation, one central table.
/// Aux bit split, frozen: SubOp keeps the sub-operation in aux
/// bits 0..16 and requires bits 16..32 zero. SubOpReg keeps the
/// sub-operation in bits 0..16 and the second register (branch
/// compare register, binary/array second operand, instance-field
/// object register, binary-lit source register) in bits 16..32.
/// No other packing of aux exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AuxKind {
    /// aux must be 0.
    None,
    Move,
    Return,
    CheckCast,
    Const,
    /// aux is a register-list index; dst bit 0 is the range flag.
    RegisterList,
    /// aux is a register-list index; dst holds InvokeKind plus
    /// INVOKE_RANGE_BIT.
    Invoke,
    /// aux indexes a Payload::InvokePolymorphic carrying proto
    /// and register-list index; dst bit 0 is the range flag.
    InvokePolymorphic,
    /// aux low 16 bits are a register, high bits zero.
    SecondReg,
    /// aux low 16 bits sub-operation, high bits zero.
    SubOp,
    /// aux low 16 bits sub-operation, high 16 bits register.
    SubOpReg,
}

/// Central per-kind operand table: the only definition of which
/// Operand and AuxKind each Op carries, and with the field homes
/// documented on Insn, the only operand-shape definition.
/// Frontends emit from this table, validation enforces it,
/// predecode reads it. No other place may restate operand shapes.
const OP_SPEC: [(Op, Operand, AuxKind, u32); 35] = {
    use AuxKind as A;
    use Operand as O;
    [
        (Op::Nop, O::None, A::None, 0), (Op::Move, O::Reg, A::Move, 0),
        (Op::MoveResult, O::None, A::Move, 0), (Op::MoveException, O::None, A::Move, 0),
        (Op::Return, O::None, A::Return, 0), (Op::Const, O::Lit32, A::Const, 0),
        (Op::ConstString, O::StringRef, A::None, 0), (Op::ConstClass, O::TypeRef, A::None, 0),
        (Op::Monitor, O::Reg, A::SubOp, 2), (Op::CheckCast, O::TypeRef, A::CheckCast, 0),
        (Op::InstanceOf, O::TypeRef, A::SecondReg, 0), (Op::ArrayLength, O::Reg, A::None, 0),
        (Op::NewInstance, O::TypeRef, A::None, 0), (Op::NewArray, O::TypeRef, A::SecondReg, 0),
        (Op::FilledNewArray, O::TypeRef, A::RegisterList, 0), (Op::FillArrayData, O::PayloadRef, A::None, 0),
        (Op::Throw, O::Reg, A::None, 0), (Op::Goto, O::BranchTarget, A::None, 0),
        (Op::Switch, O::PayloadRef, A::None, 0), (Op::Compare, O::Reg, A::SubOpReg, 5),
        (Op::Branch, O::BranchTarget, A::SubOpReg, 12), (Op::ArrayGet, O::Reg, A::SubOpReg, 7),
        (Op::ArrayPut, O::Reg, A::SubOpReg, 7), (Op::InstanceGet, O::FieldRef, A::SubOpReg, 7),
        (Op::InstancePut, O::FieldRef, A::SubOpReg, 7), (Op::StaticGet, O::FieldRef, A::SubOp, 7),
        (Op::StaticPut, O::FieldRef, A::SubOp, 7), (Op::Invoke, O::MethodRef, A::Invoke, 0),
        (Op::Unary, O::Reg, A::SubOp, 21), (Op::Binary, O::Reg, A::SubOpReg, 32),
        (Op::BinaryLit, O::Lit32, A::SubOpReg, 19),
        (Op::InvokePolymorphic, O::MethodRef, A::InvokePolymorphic, 0),
        (Op::InvokeCustom, O::CallSiteRef, A::RegisterList, 0),
        (Op::ConstMethodHandle, O::MethodHandleRef, A::None, 0),
        (Op::ConstMethodType, O::ProtoRef, A::None, 0),
    ]
};

impl Op {
    /// Frozen IR opcode number of this operation, its index in
    /// the central operand table.
    pub fn opcode(self) -> u16 {
        self as u16
    }

    /// Operation for a frozen IR opcode number, read from the
    /// same central table typed helpers and validation use.
    /// Numbers past the table are unknown, never a fallback op.
    pub fn from_opcode(opcode: u16) -> Option<Self> {
        OP_SPEC.get(opcode as usize).map(|(op, _, _, _)| *op)
    }
}

#[inline]
pub fn operand_spec(op: Op) -> (Operand, AuxKind) {
    let (_, operand, aux, _) = OP_SPEC[op as usize];
    (operand, aux)
}

pub fn subop_limit(op: Op) -> Option<u32> {
    match OP_SPEC[op as usize].3 { 0 => None, limit => Some(limit) }
}

/// One compact instruction. Field homes, frozen: `dst` is the
/// destination register, except Return (returned register, 0 for
/// Void), Branch (first compare register), Switch/FillArrayData
/// (tested/array register), CheckCast (register checked in place,
/// never moved), and Invoke/InvokeCustom/InvokePolymorphic/
/// FilledNewArray (kind/range flags, see InvokeKind). `src` is
/// interpreted by `operand`: first source register for Reg ops,
/// target for BranchTarget, interned id for reference operands.
/// `aux` follows AuxKind. Unused fields must be 0.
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
    /// Final wide-const read: only Op::Const with Operand::Lit64,
    /// value from the Payload::WideConst at index `aux`.
    pub fn const_i64(self, payloads: &[Payload]) -> Option<i64> {
        if self.op != Op::Const || self.operand != Operand::Lit64 {
            return None;
        }
        match payloads.get(self.aux as usize) {
            Some(Payload::WideConst(value)) => Some(*value),
            _ => None,
        }
    }

    pub fn subop(self) -> u32 {
        self.aux & 0xffff
    }

    pub fn aux_reg(self) -> u16 {
        (self.aux >> 16) as u16
    }

    pub fn invoke_kind(self) -> Option<InvokeKind> {
        match self.dst & 0x7 {
            0 => Some(InvokeKind::Virtual),
            1 => Some(InvokeKind::Super),
            2 => Some(InvokeKind::Direct),
            3 => Some(InvokeKind::Static),
            4 => Some(InvokeKind::Interface),
            _ => None,
        }
    }

    pub fn is_range(self) -> bool {
        match self.op {
            Op::Invoke => self.dst & INVOKE_RANGE_BIT != 0,
            Op::InvokeCustom | Op::InvokePolymorphic | Op::FilledNewArray => {
                self.dst & RANGE_BIT != 0
            }
            _ => false,
        }
    }

    pub fn branch_target(self) -> Option<InsnId> {
        if self.operand == Operand::BranchTarget {
            Some(InsnId(self.src))
        } else {
            None
        }
    }
}

/// Argument registers for invoke and filled-new-array, inline.
/// Up to five registers are stored expanded; a longer list is a
/// contiguous range stored as first register plus count, which is
/// the only form longer than five the encodings allow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegisterList {
    regs: [u16; 5],
    count: u16,
}

impl RegisterList {
    pub fn new(regs: &[u16]) -> Result<Self, String> {
        if regs.len() > 5 && !regs.windows(2).all(|pair| pair[1] == pair[0] + 1) {
            return Err("register list over 5 without range".to_string());
        }
        let mut stored = [0; 5];
        stored[..regs.len().min(5)].copy_from_slice(&regs[..regs.len().min(5)]);
        Ok(Self {
            regs: stored,
            count: regs.len() as u16,
        })
    }

    pub fn range(first: u16, count: u16) -> Self {
        let regs = std::array::from_fn(|index| if (index as u16) < count { first + index as u16 } else { 0 });
        Self { regs, count }
    }

    pub fn len(self) -> usize {
        self.count as usize
    }

    pub fn is_empty(self) -> bool {
        self.count == 0
    }

    pub fn first(self) -> Option<u16> {
        self.get(0)
    }

    pub fn get(self, index: usize) -> Option<u16> {
        if index >= self.len() {
            return None;
        }
        Some(if self.count > 5 {
            self.regs[0] + index as u16
        } else {
            self.regs[index]
        })
    }

    pub fn iter(self) -> impl Iterator<Item = u16> {
        (0..self.len()).map(move |index| self.get(index).unwrap())
    }
}

const _: () = assert!(std::mem::size_of::<RegisterList>() == 12);

/// Central register-list table builder shared by both frontends.
#[derive(Debug, Default)]
pub struct RegisterLists {
    lists: Vec<RegisterList>,
}

impl RegisterLists {
    fn add(&mut self, list: RegisterList) -> RegisterListId {
        self.lists.push(list);
        RegisterListId(self.lists.len() as u32 - 1)
    }

    pub fn push(&mut self, regs: &[u16]) -> Result<RegisterListId, String> {
        Ok(self.add(RegisterList::new(regs)?))
    }

    pub fn push_range(&mut self, first: u16, count: u16) -> RegisterListId {
        self.add(RegisterList::range(first, count))
    }

    pub fn into_boxed_slice(self) -> Box<[RegisterList]> {
        self.lists.into_boxed_slice()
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
    WideConst(i64),
    /// Invoke-polymorphic signature proto plus register-list
    /// index into Code::register_lists. The method stays in
    /// Insn::src; this payload is the only home for the proto
    /// and the argument registers.
    InvokePolymorphic {
        proto: ProtoId,
        registers: RegisterListId,
    },
    FillArray {
        element_width: u8,
        /// Declared element count. Data may be shorter when a
        /// malformed dex payload is truncated in the stream; the
        /// interpreter fills only when the bytes for the capped
        /// count are present, matching the old stream reader.
        size: u32,
        data: Box<[u8]>,
    },
}

/// Method handle reference: kind is the dex method-handle kind
/// numbering (0x00..=0x08), target is a field or method id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HandleTarget {
    Field(FieldId),
    Method(MethodId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MethodHandle {
    pub kind: u8,
    pub target: HandleTarget,
}

/// Call site for invoke-custom: bootstrap handle, name, proto,
/// and static arguments as generic annotation values.
#[derive(Debug, Clone, PartialEq)]
pub struct CallSite {
    pub bootstrap: MethodHandleId,
    pub name: StringId,
    pub proto: ProtoId,
    pub args: Box<[AnnotationValue]>,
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
    MethodHandle(MethodHandleId),
    MethodType(ProtoId),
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

/// Access flags for a class, field, or method definition.
/// One typed home for the dex bit numbering: direct construction
/// combines named constants (`Access::PUBLIC | Access::STATIC`),
/// frontends wrap their raw word once, and validation rejects
/// unknown bits and conflicting combinations by name. The high
/// hidden-api restriction and platform bits ride through as raw
/// bits inside the known mask; they have no named constants here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Access(pub u32);

impl Access {
    pub const NONE: Self = Self(0);
    pub const PUBLIC: Self = Self(0x1);
    pub const PRIVATE: Self = Self(0x2);
    pub const PROTECTED: Self = Self(0x4);
    pub const STATIC: Self = Self(0x8);
    pub const FINAL: Self = Self(0x10);
    pub const SYNCHRONIZED: Self = Self(0x20);
    pub const VOLATILE: Self = Self(0x40);
    pub const BRIDGE: Self = Self(0x40);
    pub const TRANSIENT: Self = Self(0x80);
    pub const VARARGS: Self = Self(0x80);
    pub const NATIVE: Self = Self(0x100);
    pub const INTERFACE: Self = Self(0x200);
    pub const ABSTRACT: Self = Self(0x400);
    pub const STRICT: Self = Self(0x800);
    pub const SYNTHETIC: Self = Self(0x1000);
    pub const ANNOTATION: Self = Self(0x2000);
    pub const ENUM: Self = Self(0x4000);
    pub const CONSTRUCTOR: Self = Self(0x10000);
    pub const DECLARED_SYNCHRONIZED: Self = Self(0x20000);

    /// Every bit validation accepts: the named flags plus the
    /// hidden-api restriction field and platform bits above them.
    pub const KNOWN: u32 = 0x3_ffff | (0x1f << 19);

    pub fn bits(self) -> u32 {
        self.0
    }

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }
}

impl std::ops::BitOr for Access {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub reference: FieldId,
    pub access: Access,
    pub annotations: Box<[Annotation]>,
    /// Static initial value, same encoded-value tree as
    /// annotation values. `None` on instance fields and on
    /// static fields with no encoded initial value.
    pub initial_value: Option<AnnotationValue>,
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

/// Generic debug data keyed by instruction index. Line,
/// prologue, and epilogue positions may equal the instruction
/// count, naming the end position after the last instruction.
/// Absent debug info is empty tables and no markers, not a
/// frontend-specific marker.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DebugInfo {
    pub lines: Box<[(InsnId, u32)]>,
    pub locals: Box<[Local]>,
    pub prologue: Option<InsnId>,
    pub epilogue: Option<InsnId>,
    /// Aligned with the proto parameter list when present,
    /// empty when the frontend kept no parameter names.
    pub parameter_names: Box<[Option<StringId>]>,
    pub prologue_end: Option<InsnId>,
    pub epilogue_begin: Option<InsnId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    pub registers: u16,
    pub ins: u16,
    pub outs: u16,
    pub insns: Box<[Insn]>,
    pub payloads: Arc<[Payload]>,
    /// Register lists for invoke and filled-new-array, indexed by
    /// `Insn::aux` for those operations.
    pub register_lists: Box<[RegisterList]>,
    pub tries: Arc<[Try]>,
    pub debug: DebugInfo,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MethodDef {
    pub reference: MethodId,
    pub access: Access,
    pub code: Option<Arc<Code>>,
    pub annotations: Box<[Annotation]>,
    /// One entry per declared parameter in proto order. The
    /// receiver has no entry; an unannotated parameter is an
    /// empty inner box, never a shorter outer box.
    pub parameter_annotations: Box<[Box<[Annotation]>]>,
    /// Annotation element default, annotation-type methods only.
    pub annotation_default: Option<AnnotationValue>,
}

/// The aligned empty form every frontend starts from: one empty
/// inner box per declared parameter.
pub fn empty_parameter_annotations(parameters: usize) -> Box<[Box<[Annotation]>]> {
    (0..parameters).map(|_| Box::default()).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassDef {
    pub ty: TypeId,
    pub access: Access,
    pub superclass: Option<TypeId>,
    pub interfaces: Box<[TypeId]>,
    pub source_file: Option<StringId>,
    pub static_fields: Box<[Field]>,
    pub instance_fields: Box<[Field]>,
    pub direct_methods: Box<[MethodDef]>,
    pub virtual_methods: Box<[MethodDef]>,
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
    pub method_handles: Box<[MethodHandle]>,
    pub call_sites: Box<[CallSite]>,
    pub classes: Box<[ClassDef]>,
}

pub type SharedProgram = Arc<Program>;


/// Central register-width table: (dst, src, aux register) widths,
/// `None` where the field is not a register. Wide values occupy
/// a register pair, so validation checks register + width.
fn reg_widths(insn: &Insn) -> (Option<u16>, Option<u16>, Option<u16>) {
    let wide = |is_wide: bool| if is_wide { 2 } else { 1 };
    let sub = insn.subop();
    match insn.op {
        Op::Nop | Op::Goto => (None, None, None),
        Op::Move => {
            let width = wide(insn.aux == Width::Wide as u32);
            (Some(width), Some(width), None)
        }
        Op::MoveResult | Op::MoveException => {
            (Some(wide(insn.aux == Width::Wide as u32)), None, None)
        }
        Op::Return => (
            (insn.aux != ReturnKind::Void as u32)
                .then(|| wide(insn.aux == ReturnKind::Wide as u32)),
            None,
            None,
        ),
        Op::Const => (Some(wide(insn.operand == Operand::Lit64)), None, None),
        Op::ConstString
        | Op::ConstClass
        | Op::NewInstance
        | Op::ConstMethodHandle
        | Op::ConstMethodType
        | Op::CheckCast
        | Op::Switch
        | Op::FillArrayData => (Some(1), None, None),
        Op::Monitor | Op::Throw => (None, Some(1), None),
        Op::InstanceOf | Op::NewArray => (Some(1), None, Some(1)),
        Op::ArrayLength => (Some(1), Some(1), None),
        Op::Compare => {
            let width = wide(matches!(sub, 0 | 3 | 4));
            (Some(1), Some(width), Some(width))
        }
        Op::Branch => (Some(1), None, (sub < 6).then_some(1)),
        Op::ArrayGet => (Some(wide(sub == 1)), Some(1), Some(1)),
        Op::ArrayPut => (Some(wide(sub == 1)), Some(1), Some(1)),
        Op::InstanceGet | Op::InstancePut => (Some(wide(sub == 1)), None, Some(1)),
        Op::StaticGet | Op::StaticPut => (Some(wide(sub == 1)), None, None),
        Op::Invoke
        | Op::InvokePolymorphic
        | Op::InvokeCustom
        | Op::FilledNewArray => (None, None, None),
        Op::Unary => {
            let dst = wide(matches!(sub, 2 | 3 | 5 | 6 | 8 | 11 | 13 | 14 | 16));
            let src = wide(matches!(sub, 2 | 3 | 5 | 9 | 10 | 11 | 15 | 16 | 17));
            (Some(dst), Some(src), None)
        }
        Op::Binary => {
            let width = wide((11..22).contains(&sub) || sub >= 27);
            (Some(width), Some(width), Some(width))
        }
        Op::BinaryLit => (Some(1), None, Some(1)),
    }
}

fn check_unique<T: Eq + Hash>(keys: impl IntoIterator<Item = T>, what: &str) -> Result<(), String> {
    let mut seen = HashSet::new();
    for key in keys {
        if !seen.insert(key) {
            return Err(format!("duplicate {what}"));
        }
    }
    Ok(())
}


fn valid_descriptor(descriptor: &str, allow_void: bool) -> bool {
    match descriptor.as_bytes().first() {
        Some(b'Z' | b'B' | b'C' | b'S' | b'I' | b'J' | b'F' | b'D') => descriptor.len() == 1,
        Some(b'V') => allow_void && descriptor.len() == 1,
        Some(b'L') => {
            descriptor.len() > 2
                && descriptor.ends_with(';')
                && !descriptor[1..descriptor.len() - 1].chars().any(|c| matches!(c, '.' | ';' | '['))
        }
        Some(b'[') => valid_descriptor(&descriptor[1..], false),
        _ => false,
    }
}

fn shorty_char(descriptor: &str) -> char {
    match descriptor.chars().next().unwrap() {
        'L' | '[' => 'L',
        other => other,
    }
}

/// One central access check: unknown bits, bits that do not belong
/// on this kind of definition, more than one visibility, and the
/// conflicting pairs the language forbids, each rejected by name.
/// Direct construction and both frontends pass through here via
/// [`Program::validate`]; no other place restates these rules.
fn check_access(access: Access, allowed: Access, conflicts: &[(Access, Access, &str, &str)], what: &str) -> Result<(), String> {
    let unknown = access.bits() & !Access::KNOWN;
    if unknown != 0 {
        return Err(format!("{what} access flags {:#x} have unknown bits {unknown:#x}", access.bits()));
    }
    let misplaced = access.bits() & !allowed.bits() & !((0x1f) << 19);
    if misplaced != 0 {
        return Err(format!("{what} access flags {:#x} have bits {misplaced:#x} that are not valid here", access.bits()));
    }
    let visibility = [Access::PUBLIC, Access::PRIVATE, Access::PROTECTED].iter().filter(|flag| access.contains(**flag)).count();
    if visibility > 1 {
        return Err(format!("{what} access flags {:#x} have conflicting visibility", access.bits()));
    }
    for (left, right, left_name, right_name) in conflicts {
        if access.contains(*left) && access.contains(*right) {
            return Err(format!("{what} access flags {:#x} conflict: {left_name} with {right_name}", access.bits()));
        }
    }
    Ok(())
}

const CLASS_ACCESS: Access = Access(0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x200 | 0x400 | 0x1000 | 0x2000 | 0x4000);
const FIELD_ACCESS: Access = Access(0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x40 | 0x80 | 0x1000 | 0x4000);
const METHOD_ACCESS: Access = Access(0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80 | 0x100 | 0x400 | 0x800 | 0x1000 | 0x10000 | 0x20000);

impl Program {
    pub fn share(self) -> SharedProgram {
        Arc::new(self)
    }

    /// Check every interned id, branch target, try range, handler
    /// target, payload target, and debug range. A frontend bug
    /// fails here with the exact broken reference instead of
    /// reaching the linker as a silent wrong target.
    pub fn validate(&self) -> Result<(), String> {
        self.validate_inner(false)
    }

    /// Full validation plus definition strictness: descriptor and
    /// shorty shapes, member names, access bits and conflicts,
    /// static/direct placement, and code presence, each rejected
    /// by name. `DexFile::from_program` runs this, so a directly
    /// constructed program cannot smuggle an invalid definition
    /// past the bridge. The dex frontend keeps plain
    /// [`Program::validate`]: a forged dex pool entry stays a
    /// resolve-time failure there, as before.
    pub fn validate_definitions(&self) -> Result<(), String> {
        self.validate_inner(true)
    }

    fn validate_inner(&self, strict: bool) -> Result<(), String> {
        check_unique(self.strings.iter().map(|string| &**string), "string")?;
        check_unique(self.types.iter().copied(), "type")?;
        check_unique(
            self.protos
                .iter()
                .map(|proto| (proto.shorty, proto.return_type, &*proto.parameters)),
            "proto",
        )?;
        check_unique(self.fields.iter().copied(), "field")?;
        check_unique(self.methods.iter().copied(), "method")?;
        check_unique(self.method_handles.iter().copied(), "method handle")?;
        let mut call_sites: HashMap<_, Vec<&[AnnotationValue]>> = HashMap::new();
        for site in &self.call_sites {
            let seen = call_sites
                .entry((site.bootstrap, site.name, site.proto))
                .or_default();
            if seen.contains(&&*site.args) {
                return Err("duplicate call site".to_string());
            }
            seen.push(&site.args);
        }
        for (i, ty) in self.types.iter().enumerate() {
            self.check_string(*ty, &format!("type {i}"))?;
        }
        for (i, proto) in self.protos.iter().enumerate() {
            self.check_string(proto.shorty, &format!("proto {i} shorty"))?;
            self.check_type(proto.return_type, &format!("proto {i} return"))?;
            for param in &proto.parameters {
                self.check_type(*param, &format!("proto {i} parameter"))?;
                if strict {
                    self.check_descriptor(*param, &format!("proto {i} parameter"), false)?;
                }
            }
            if strict {
                self.check_descriptor(proto.return_type, &format!("proto {i} return"), true)?;
                let shorty: String = std::iter::once(shorty_char(self.descriptor(proto.return_type)))
                    .chain(proto.parameters.iter().map(|param| shorty_char(self.descriptor(*param))))
                    .collect();
                if self.strings[proto.shorty.index()].as_ref() != shorty {
                    return Err(format!("proto {i} shorty '{}' does not match '{shorty}'", self.strings[proto.shorty.index()]));
                }
            }
        }
        for (i, field) in self.fields.iter().enumerate() {
            self.check_type(field.class, &format!("field {i} class"))?;
            self.check_type(field.ty, &format!("field {i} type"))?;
            self.check_string(field.name, &format!("field {i} name"))?;
            if strict {
                self.check_descriptor(field.class, &format!("field {i} class"), false)?;
                self.check_descriptor(field.ty, &format!("field {i} type"), false)?;
                self.check_member_name(field.name, &format!("field {i}"))?;
            }
        }
        for (i, method) in self.methods.iter().enumerate() {
            self.check_type(method.class, &format!("method {i} class"))?;
            self.check_string(method.name, &format!("method {i} name"))?;
            if method.proto.index() >= self.protos.len() {
                return Err(format!("method {i} proto {} out of range", method.proto.0));
            }
            if strict {
                self.check_descriptor(method.class, &format!("method {i} class"), false)?;
                self.check_member_name(method.name, &format!("method {i}"))?;
                let name = &self.strings[method.name.index()];
                if name.starts_with('<') && !matches!(&**name, "<init>" | "<clinit>") {
                    return Err(format!("method {i} name '{name}' is invalid"));
                }
            }
        }
        for (i, handle) in self.method_handles.iter().enumerate() {
            if handle.kind > 0x08 {
                return Err(format!(
                    "method handle {i} kind {} out of range",
                    handle.kind
                ));
            }
            match handle.target {
                HandleTarget::Field(id) if id.index() >= self.fields.len() => {
                    return Err(format!("method handle {i} field {} out of range", id.0));
                }
                HandleTarget::Method(id) if id.index() >= self.methods.len() => {
                    return Err(format!("method handle {i} method {} out of range", id.0));
                }
                _ => {}
            }
        }
        for (i, site) in self.call_sites.iter().enumerate() {
            if site.bootstrap.index() >= self.method_handles.len() {
                return Err(format!(
                    "call site {i} bootstrap {} out of range",
                    site.bootstrap.0
                ));
            }
            self.check_string(site.name, &format!("call site {i} name"))?;
            if site.proto.index() >= self.protos.len() {
                return Err(format!("call site {i} proto {} out of range", site.proto.0));
            }
            for arg in &site.args {
                self.validate_value(arg)?;
            }
        }
        let mut class_types: Vec<TypeId> = Vec::with_capacity(self.classes.len());
        for class in &self.classes {
            self.check_type(class.ty, "class")?;
            class_types.push(class.ty);
        }
        class_types.sort_unstable();
        for pair in class_types.windows(2) {
            if pair[0] == pair[1] {
                let name = &self.strings[self.types[pair[0].index()].index()];
                return Err(format!("duplicate class definition for {name}"));
            }
        }
        let mut seen_classes = std::collections::HashSet::new();
        for class in &self.classes {
            if !seen_classes.insert(class.ty) {
                return Err(format!("duplicate class {} in program", class.ty.0));
            }
            self.validate_class(class, strict)?;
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


    fn descriptor(&self, ty: TypeId) -> &str {
        &self.strings[self.types[ty.index()].index()]
    }

    fn check_descriptor(&self, ty: TypeId, what: &str, allow_void: bool) -> Result<(), String> {
        let descriptor = self.descriptor(ty);
        if valid_descriptor(descriptor, allow_void) {
            Ok(())
        } else {
            Err(format!("{what} descriptor '{descriptor}' is invalid"))
        }
    }

    fn check_class_descriptor(&self, ty: TypeId, what: &str) -> Result<(), String> {
        let descriptor = self.descriptor(ty);
        if descriptor.starts_with('L') && valid_descriptor(descriptor, false) {
            Ok(())
        } else {
            Err(format!("{what} descriptor '{descriptor}' is not a class descriptor"))
        }
    }

    fn check_member_name(&self, name: StringId, what: &str) -> Result<(), String> {
        let name = &self.strings[name.index()];
        if name.is_empty() || name.chars().any(|c| matches!(c, '.' | ';' | '[' | '/' | '(' | ')')) {
            return Err(format!("{what} name '{name}' is invalid"));
        }
        Ok(())
    }

    fn validate_class(&self, class: &ClassDef, strict: bool) -> Result<(), String> {
        check_unique(class.interfaces.iter().copied(), "interface")?;
        check_unique(
            class
                .static_fields
                .iter()
                .chain(&class.instance_fields)
                .map(|field| field.reference),
            "field member",
        )?;
        check_unique(
            class
                .direct_methods
                .iter()
                .chain(&class.virtual_methods)
                .map(|method| method.reference),
            "method member",
        )?;
        self.check_type(class.ty, "class")?;
        let class_name = self.descriptor(class.ty).to_string();
        if strict {
            self.check_class_descriptor(class.ty, "class")?;
            check_access(class.access, CLASS_ACCESS, &[
                (Access::FINAL, Access::ABSTRACT, "final", "abstract"),
                (Access::FINAL, Access::INTERFACE, "final", "interface"),
            ], &format!("class {class_name}"))?;
            if class.access.contains(Access::ANNOTATION) && !class.access.contains(Access::INTERFACE) {
                return Err(format!("class {class_name} is an annotation but not an interface"));
            }
        }
        match class.superclass {
            Some(superclass) => {
                self.check_type(superclass, "superclass")?;
                if strict {
                    self.check_class_descriptor(superclass, &format!("class {class_name} superclass"))?;
                }
            }
            None => {
                let descriptor = &self.strings[self.types[class.ty.index()].index()];
                if descriptor.as_ref() != "Ljava/lang/Object;" {
                    return Err(format!("class {descriptor} is missing superclass"));
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        for field in class.static_fields.iter().chain(&class.instance_fields) {
            if !seen.insert(field.reference) {
                return Err(format!("duplicate field {} in class", field.reference.0));
            }
        }
        let mut seen_methods = std::collections::HashSet::new();
        for method in class.direct_methods.iter().chain(&class.virtual_methods) {
            if !seen_methods.insert(method.reference) {
                return Err(format!("duplicate method {} in class", method.reference.0));
            }
        }
        for interface in &class.interfaces {
            self.check_type(*interface, "interface")?;
            if strict {
                self.check_class_descriptor(*interface, &format!("class {class_name} interface"))?;
            }
        }
        if let Some(source) = class.source_file {
            self.check_string(source, "source file")?;
        }
        for field in &class.static_fields {
            self.validate_field(field, class.ty, true, strict)?;
        }
        for field in &class.instance_fields {
            self.validate_field(field, class.ty, false, strict)?;
        }
        self.validate_annotations(&class.annotations)?;
        for method in &class.direct_methods {
            self.validate_method(method, class.ty, true, strict)?;
        }
        for method in &class.virtual_methods {
            self.validate_method(method, class.ty, false, strict)?;
        }
        Ok(())
    }

    fn validate_field(&self, field: &Field, class_ty: TypeId, is_static: bool, strict: bool) -> Result<(), String> {
        if field.reference.index() >= self.fields.len() {
            return Err(format!("field {} out of range", field.reference.0));
        }
        if is_static && self.fields[field.reference.index()].class != class_ty {
            return Err(format!("field {} class does not match declaring class", field.reference.0));
        }
        if strict {
            let what = format!("field {}.{}", self.descriptor(class_ty), self.strings[self.fields[field.reference.index()].name.index()]);
            check_access(field.access, FIELD_ACCESS, &[(Access::FINAL, Access::VOLATILE, "final", "volatile")], &what)?;
            if is_static != field.access.contains(Access::STATIC) {
                return Err(format!("{what} is {} but access flags {:#x} say otherwise", if is_static { "a static field" } else { "an instance field" }, field.access.bits()));
            }
        }
        self.validate_annotations(&field.annotations)?;
        match (&field.initial_value, is_static) {
            (Some(value), true) => self.validate_value(value),
            (Some(_), false) => Err("instance field has an initial value".to_string()),
            (None, _) => Ok(()),
        }
    }

    fn validate_annotations(&self, annotations: &[Annotation]) -> Result<(), String> {
        for annotation in annotations {
            if annotation.visibility > 2 {
                return Err(format!(
                    "annotation visibility {} invalid, expected 0 build, 1 runtime, or 2 system",
                    annotation.visibility
                ));
            }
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
            AnnotationValue::MethodHandle(id) => {
                if id.index() >= self.method_handles.len() {
                    return Err(format!("annotation method handle {} out of range", id.0));
                }
                Ok(())
            }
            AnnotationValue::MethodType(id) => {
                if id.index() >= self.protos.len() {
                    return Err(format!("annotation method type {} out of range", id.0));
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


    fn check_reg(
        code: &Code,
        index: usize,
        register: u16,
        width: u16,
        what: &str,
    ) -> Result<(), String> {
        if register as u32 + width as u32 > code.registers as u32 {
            return Err(format!(
                "insn {index} {what} register {register} width {width} out of range ({} registers)",
                code.registers
            ));
        }
        Ok(())
    }

    fn descriptor_width(&self, ty: TypeId) -> u16 {
        match self.strings[self.types[ty.index()].index()].chars().next() {
            Some('J' | 'D') => 2,
            _ => 1,
        }
    }

    fn proto_widths(&self, proto: ProtoId, receiver: bool) -> Vec<u16> {
        let mut widths = Vec::new();
        if receiver {
            widths.push(1);
        }
        widths.extend(
            self.protos[proto.index()]
                .parameters
                .iter()
                .map(|param| self.descriptor_width(*param)),
        );
        widths
    }

    fn check_register_list(
        &self,
        code: &Code,
        index: usize,
        list: RegisterList,
        widths: Option<&[u16]>,
    ) -> Result<(), String> {
        if let Some(widths) = widths {
            let want = widths.iter().map(|width| *width as usize).sum();
            if list.len() != want {
                return Err(format!(
                    "insn {index} register list length {} does not match {want} arguments",
                    list.len()
                ));
            }
        }
        for register in list.iter() {
            Self::check_reg(code, index, register, 1, "register list")?;
        }
        Ok(())
    }

    fn validate_method(&self, method: &MethodDef, class: TypeId, direct: bool, strict: bool) -> Result<(), String> {
        if method.reference.index() >= self.methods.len() {
            return Err(format!("method {} out of range", method.reference.0));
        }
        if self.methods[method.reference.index()].class != class {
            return Err(format!(
                "method {} class does not match declaring class",
                method.reference.0
            ));
        }
        self.validate_annotations(&method.annotations)?;
        let name = self.strings[self.methods[method.reference.index()].name.index()].to_string();
        let what = format!("method {}.{name}", self.descriptor(class));
        if strict {
            check_access(method.access, METHOD_ACCESS, &[
            (Access::ABSTRACT, Access::PRIVATE, "abstract", "private"),
            (Access::ABSTRACT, Access::STATIC, "abstract", "static"),
            (Access::ABSTRACT, Access::FINAL, "abstract", "final"),
            (Access::ABSTRACT, Access::NATIVE, "abstract", "native"),
            (Access::ABSTRACT, Access::SYNCHRONIZED, "abstract", "synchronized"),
            (Access::ABSTRACT, Access::STRICT, "abstract", "strictfp"),
            (Access::ABSTRACT, Access::DECLARED_SYNCHRONIZED, "abstract", "declared-synchronized"),
            (Access::NATIVE, Access::STRICT, "native", "strictfp"),
            ], &what)?;
            let direct_access = method.access.intersects(Access::PRIVATE | Access::STATIC) || name.starts_with('<');
            if direct != direct_access {
                return Err(format!("{what} is {} but access flags {:#x} say otherwise", if direct { "a direct method" } else { "a virtual method" }, method.access.bits()));
            }
        }
        let proto = self.methods[method.reference.index()].proto;
        let parameters = self.protos[proto.index()].parameters.len();
        if method.parameter_annotations.len() != parameters {
            return Err(format!(
                "method {} parameter annotations length {} does not match {parameters} parameters",
                method.reference.0,
                method.parameter_annotations.len()
            ));
        }
        for annotations in &method.parameter_annotations {
            self.validate_annotations(annotations)?;
        }
        if let Some(value) = &method.annotation_default {
            self.validate_value(value)?;
        }
        if strict && name == "<init>" && self.descriptor(self.protos[proto.index()].return_type) != "V" {
            return Err(format!("{what} constructor must return void"));
        }
        if strict && name == "<clinit>" && (!method.access.contains(Access::STATIC) || parameters != 0 || self.descriptor(self.protos[proto.index()].return_type) != "V") {
            return Err(format!("{what} class initializer must be static ()V"));
        }
        let Some(code) = &method.code else {
            if !strict || method.access.intersects(Access::ABSTRACT | Access::NATIVE) {
                return Ok(());
            }
            return Err(format!("{what} has no code and is neither abstract nor native"));
        };
        if method.access.intersects(Access::ABSTRACT | Access::NATIVE) {
            return Err(format!("{what} is abstract/native but has code"));
        }
        self.validate_code(code, parameters)
    }

    pub(crate) fn validate_code(&self, code: &Code, parameters: usize) -> Result<(), String> {
        if code.ins > code.registers {
            return Err(format!(
                "code ins {} exceeds registers {}",
                code.ins, code.registers
            ));
        }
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
        let mut handler_targets = vec![false; count];
        for item in code.tries.iter() {
            for handler in &item.handlers {
                if handler.target.index() < count {
                    handler_targets[handler.target.index()] = true;
                }
            }
        }
        for (i, insn) in code.insns.iter().enumerate() {
            if insn.op == Op::MoveResult
                && !matches!(
                    i.checked_sub(1).map(|prev| code.insns[prev].op),
                    Some(
                        Op::Invoke
                            | Op::InvokePolymorphic
                            | Op::InvokeCustom
                            | Op::FilledNewArray
                    )
                )
            {
                return Err(format!(
                    "insn {i} move-result must follow invoke or filled-new-array"
                ));
            }
            if insn.op == Op::MoveException && !handler_targets[i] {
                return Err(format!("insn {i} move-exception must start a handler"));
            }
            if insn.operand == Operand::None && insn.src != 0 {
                return Err(format!("insn {i} unused src must be 0"));
            }
            if matches!(insn.op, Op::Nop | Op::Monitor | Op::Throw | Op::Goto) && insn.dst != 0 {
                return Err(format!("insn {i} unused dst must be 0"));
            }
            if insn.operand == Operand::PayloadRef
                && let Some(payload) = code.payloads.get(insn.src as usize)
            {
                let matches_variant = match insn.op {
                    Op::FillArrayData => matches!(payload, Payload::FillArray { .. }),
                    Op::Switch => matches!(
                        payload,
                        Payload::PackedSwitch { .. } | Payload::SparseSwitch { .. }
                    ),
                    _ => true,
                };
                if !matches_variant {
                    return Err(format!("insn {i} payload variant does not match operation"));
                }
            }
            let (want_operand, aux_kind) = operand_spec(insn.op);
            let wide_const = insn.op == Op::Const && insn.operand == Operand::Lit64;
            if insn.operand != want_operand && !wide_const {
                return Err(format!("insn {i} operand does not match operand_spec"));
            }
            match aux_kind {
                AuxKind::None if insn.aux != 0 => {
                    return Err(format!("insn {i} aux must be 0"));
                }
                AuxKind::Move if insn.aux > Width::Object as u32 => {
                    return Err(format!("insn {i} move tag {} out of range", insn.aux));
                }
                AuxKind::Return if insn.aux > ReturnKind::Void as u32 => {
                    return Err(format!("insn {i} return tag {} out of range", insn.aux));
                }
                AuxKind::CheckCast if insn.aux != Width::Object as u32 => {
                    return Err(format!("insn {i} check-cast tag must be Object"));
                }
                AuxKind::Const => {
                    if wide_const {
                        if insn.src != 0 {
                            return Err(format!(
                                "insn {i} wide const src must be 0, payload is authority"
                            ));
                        }
                        if insn.const_i64(&code.payloads).is_none() {
                            return Err(format!("insn {i} wide const payload missing"));
                        }
                    } else if insn.aux != ConstKind::I32 as u32 {
                        return Err(format!("insn {i} const tag must be I32"));
                    }
                }
                AuxKind::SecondReg if insn.aux >> 16 != 0 => {
                    return Err(format!("insn {i} second register exceeds u16"));
                }
                AuxKind::SubOp => {
                    if insn.aux >> 16 != 0 || insn.subop() >= subop_limit(insn.op).unwrap() {
                        return Err(format!("insn {i} sub-op {} out of range", insn.aux));
                    }
                }
                AuxKind::SubOpReg => {
                    if insn.subop() >= subop_limit(insn.op).unwrap() {
                        return Err(format!("insn {i} sub-op {} out of range", insn.subop()));
                    }
                    if insn.op == Op::Branch && insn.subop() >= 6 && insn.aux_reg() != 0 {
                        return Err(format!(
                            "insn {i} zero-test branch second register must be 0"
                        ));
                    }
                }
                AuxKind::Invoke => {
                    if insn.invoke_kind().is_none() || insn.dst & !(0x7 | INVOKE_RANGE_BIT) != 0 {
                        return Err(format!(
                            "insn {i} invoke kind/range dst {} invalid",
                            insn.dst
                        ));
                    }
                }
                AuxKind::RegisterList | AuxKind::InvokePolymorphic
                    if insn.dst & !RANGE_BIT != 0 =>
                {
                    return Err(format!("insn {i} range dst {} invalid", insn.dst));
                }
                _ => {}
            }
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
                Operand::ProtoRef if (insn.src as usize) >= self.protos.len() => {
                    return Err(format!("insn {i} proto {} out of range", insn.src));
                }
                Operand::CallSiteRef if (insn.src as usize) >= self.call_sites.len() => {
                    return Err(format!("insn {i} call site {} out of range", insn.src));
                }
                Operand::MethodHandleRef if (insn.src as usize) >= self.method_handles.len() => {
                    return Err(format!("insn {i} method handle {} out of range", insn.src));
                }
                Operand::PayloadRef if (insn.src as usize) >= code.payloads.len() => {
                    return Err(format!("insn {i} payload {} out of range", insn.src));
                }
                _ => {}
            }
            if matches!(aux_kind, AuxKind::Invoke | AuxKind::RegisterList)
                && (insn.aux as usize) >= code.register_lists.len()
            {
                return Err(format!("insn {i} register list {} out of range", insn.aux));
            }
            if aux_kind == AuxKind::InvokePolymorphic {
                match code.payloads.get(insn.aux as usize) {
                    Some(Payload::InvokePolymorphic { proto, registers }) => {
                        if proto.index() >= self.protos.len() {
                            return Err(format!("insn {i} proto {} out of range", proto.0));
                        }
                        if registers.index() >= code.register_lists.len() {
                            return Err(format!(
                                "insn {i} register list {} out of range",
                                registers.0
                            ));
                        }
                    }
                    _ => return Err(format!("insn {i} invoke-polymorphic payload missing")),
                }
            }
            let (dst_width, src_width, aux_width) = reg_widths(insn);
            if let Some(width) = dst_width {
                Self::check_reg(code, i, insn.dst, width, "dst")?;
            }
            if let Some(width) = src_width {
                Self::check_reg(code, i, insn.src as u16, width, "src")?;
                if insn.src > u16::MAX as u32 {
                    return Err(format!("insn {i} src register {} out of range", insn.src));
                }
            }
            if let Some(width) = aux_width {
                let register = if aux_kind == AuxKind::SecondReg {
                    insn.aux as u16
                } else {
                    insn.aux_reg()
                };
                Self::check_reg(code, i, register, width, "aux")?;
            }
            match insn.op {
                Op::Invoke => {
                    let proto = self.methods[insn.src as usize].proto;
                    let widths =
                        self.proto_widths(proto, insn.invoke_kind() != Some(InvokeKind::Static));
                    self.check_register_list(
                        code,
                        i,
                        code.register_lists[insn.aux as usize],
                        Some(&widths),
                    )?;
                }
                Op::InvokeCustom => {
                    let proto = self.call_sites[insn.src as usize].proto;
                    let widths = self.proto_widths(proto, false);
                    self.check_register_list(
                        code,
                        i,
                        code.register_lists[insn.aux as usize],
                        Some(&widths),
                    )?;
                }
                Op::InvokePolymorphic => {
                    if let Payload::InvokePolymorphic { proto, registers } =
                        &code.payloads[insn.aux as usize]
                    {
                        let widths = self.proto_widths(*proto, true);
                        self.check_register_list(
                            code,
                            i,
                            code.register_lists[registers.index()],
                            Some(&widths),
                        )?;
                    }
                }
                Op::FilledNewArray => {
                    let list = code.register_lists[insn.aux as usize];
                    self.check_register_list(code, i, list, None)?;
                }
                _ => {}
            }
            if insn.op == Op::Return && insn.aux == ReturnKind::Void as u32 && insn.dst != 0 {
                return Err(format!("insn {i} void return dst must be 0"));
            }
            // Reference indexes ride a u16 dex index word, except
            // const-string which has the jumbo form. Register
            // bounds and invoke word counts live in reg_widths and
            // check_register_list above, the one home for both.
            if matches!(
                insn.operand,
                Operand::TypeRef
                    | Operand::FieldRef
                    | Operand::MethodRef
                    | Operand::ProtoRef
                    | Operand::CallSiteRef
                    | Operand::MethodHandleRef
            ) && insn.src > u32::from(u16::MAX)
            {
                return Err(format!(
                    "insn {i} reference index {} exceeds u16 encoding",
                    insn.src
                ));
            }
            let list = match aux_kind {
                AuxKind::Invoke | AuxKind::RegisterList => {
                    code.register_lists.get(insn.aux as usize).copied()
                }
                AuxKind::InvokePolymorphic => match code.payloads.get(insn.aux as usize) {
                    Some(Payload::InvokePolymorphic { registers, .. }) => {
                        code.register_lists.get(registers.index()).copied()
                    }
                    _ => None,
                },
                _ => None,
            };
            if let Some(list) = list {
                if insn.is_range()
                    && list.iter().enumerate().any(|(index, reg)| reg != list.first().unwrap_or(0).saturating_add(index as u16))
                {
                    return Err(format!(
                        "insn {i} range register list is not consecutive"
                    ));
                }
                if insn.is_range() && list.len() > u8::MAX as usize {
                    return Err(format!(
                        "insn {i} range register count {} exceeds 255",
                        list.len()
                    ));
                }
                if insn.op == Op::FilledNewArray {
                    let descriptor = &self.strings[self.types[insn.src as usize].index()];
                    if matches!(descriptor.as_ref(), "[J" | "[D") && list.len() % 2 != 0 {
                        return Err(format!(
                            "insn {i} filled-new-array register list {} words for wide element",
                            list.len()
                        ));
                    }
                }
            }
        }
        for payload in code.payloads.iter() {
            let targets = match payload {
                Payload::PackedSwitch { targets, .. } => targets,
                Payload::SparseSwitch { keys, targets } => {
                    if keys.len() != targets.len() {
                        return Err("sparse switch keys/targets length mismatch".to_string());
                    }
                    targets
                }
                Payload::FillArray { .. }
                | Payload::WideConst(_)
                | Payload::InvokePolymorphic { .. } => continue,
            };
            for id in targets {
                target(*id, "switch")?;
            }
        }
        for item in code.tries.iter() {
            if item.start.index() > item.end.index() || item.end.index() > count {
                return Err(format!(
                    "try range {}..{} out of range ({count} insns)",
                    item.start.0, item.end.0
                ));
            }
            for (position, handler) in item.handlers.iter().enumerate() {
                if handler.catch.is_none() && position + 1 != item.handlers.len() {
                    return Err("catch-all handler must be last".to_string());
                }
                if let Some(catch) = handler.catch {
                    self.check_type(catch, "handler catch")?;
                }
                target(handler.target, "handler")?;
            }
        }
        for (id, _) in &code.debug.lines {
            if id.index() > count {
                return Err(format!(
                    "debug line target {} out of range ({count} insns)",
                    id.0
                ));
            }
        }
        for (id, what) in [(code.debug.prologue, "debug prologue"), (code.debug.epilogue, "debug epilogue")] {
            if let Some(id) = id && id.index() > count {
                return Err(format!("{what} target {} out of range ({count} insns)", id.0));
            }
        }
        for local in &code.debug.locals {
            if let Some(ty) = local.ty {
                self.check_type(ty, "local")?;
            }
            let wide = local.ty.is_some_and(|ty| {
                matches!(
                    self.strings[self.types[ty.index()].index()].as_ref(),
                    "J" | "D"
                )
            });
            if u32::from(local.register) + u32::from(wide) >= u32::from(code.registers) {
                return Err(format!(
                    "local register v{} exceeds registers {}",
                    local.register, code.registers
                ));
            }
            if local.start.index() > local.end.index() || local.end.index() > count {
                return Err(format!(
                    "local range {}..{} out of range",
                    local.start.0, local.end.0
                ));
            }
            if let Some(name) = local.name {
                self.check_string(name, "local name")?;
            }
            if let Some(ty) = local.ty {
                self.check_type(ty, "local type")?;
            }
            if let Some(signature) = local.signature {
                self.check_string(signature, "local signature")?;
            }
            if local.register >= code.registers {
                return Err(format!(
                    "local register {} out of range ({} registers)",
                    local.register, code.registers
                ));
            }
        }
        if !code.debug.parameter_names.is_empty()
            && code.debug.parameter_names.len() != parameters
        {
            return Err(format!(
                "parameter names {} slots for {parameters} parameters",
                code.debug.parameter_names.len()
            ));
        }
        for name in code.debug.parameter_names.iter().flatten() {
            self.check_string(*name, "parameter name")?;
        }
        for marker in [code.debug.prologue_end, code.debug.epilogue_begin]
            .into_iter()
            .flatten()
        {
            if marker.index() > count {
                return Err(format!(
                    "debug marker {} out of range ({count} insns)",
                    marker.0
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
            strings: vec![Arc::from("Ljava/lang/Object;"), Arc::from("main"), Arc::from("L")].into_boxed_slice(),
            types: vec![StringId(0)].into_boxed_slice(),
            protos: vec![Proto {
                shorty: StringId(2),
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
            method_handles: Box::new([]),
            call_sites: Box::new([]),
            classes: vec![ClassDef {
                ty: TypeId(0),
                access: Access::NONE,
                superclass: None,
                interfaces: Box::new([]),
                source_file: None,
                static_fields: Box::new([]),
                instance_fields: Box::new([]),
                direct_methods: vec![MethodDef {
                    reference: MethodId(0),
                    access: Access::PUBLIC | Access::STATIC,
                    code: Some(Arc::new(Code {
                        registers: 2,
                        ins: 0,
                        outs: 0,
                        insns: vec![
                            Insn {
                                op: Op::Branch,
                                operand: Operand::BranchTarget,
                                dst: 0,
                                src: branch_src,
                                aux: 1 << 16,
                            },
                            Insn {
                                op: Op::Return,
                                operand: Operand::None,
                                dst: 0,
                                src: 0,
                                aux: ReturnKind::Void as u32,
                            },
                        ]
                        .into_boxed_slice(),
                        payloads: Arc::from([]),
                        register_lists: Box::new([]),
                        tries: Arc::from([]),
                        debug: DebugInfo::default(),
                    })),
                    annotations: Box::new([]),
                    parameter_annotations: Box::new([]),
                    annotation_default: None,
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
    fn operand_spec_freezes_modern_ops_and_tags() {
        assert_eq!(
            operand_spec(Op::InvokePolymorphic),
            (Operand::MethodRef, AuxKind::InvokePolymorphic)
        );
        assert_eq!(
            operand_spec(Op::Invoke),
            (Operand::MethodRef, AuxKind::Invoke)
        );
        assert_eq!(
            operand_spec(Op::Branch),
            (Operand::BranchTarget, AuxKind::SubOpReg)
        );
        assert_eq!(
            operand_spec(Op::CheckCast),
            (Operand::TypeRef, AuxKind::CheckCast)
        );
        let invoke = Insn {
            op: Op::Invoke,
            operand: Operand::MethodRef,
            dst: InvokeKind::Interface as u16 | INVOKE_RANGE_BIT,
            src: 0,
            aux: 0,
        };
        assert_eq!(invoke.invoke_kind(), Some(InvokeKind::Interface));
        assert!(invoke.is_range());
        assert_eq!(subop_limit(Op::Binary), Some(32));
        assert_eq!(
            operand_spec(Op::InvokeCustom),
            (Operand::CallSiteRef, AuxKind::RegisterList)
        );
        assert_eq!(
            operand_spec(Op::ConstMethodHandle),
            (Operand::MethodHandleRef, AuxKind::None)
        );
        assert_eq!(
            operand_spec(Op::ConstMethodType),
            (Operand::ProtoRef, AuxKind::None)
        );
        assert_eq!(Width::Wide as u32, 1);
        assert_eq!(ReturnKind::Void as u32, 3);
        let insn = Insn {
            op: Op::Const,
            operand: Operand::Lit64,
            dst: 0,
            src: 0,
            aux: 0,
        };
        assert_eq!(insn.const_i64(&[Payload::WideConst(-42)]), Some(-42));
    }

    #[test]
    fn duplicate_class_type_is_rejected_by_name() {
        let mut duplicate = program(1);
        let class = duplicate.classes[0].clone();
        duplicate.classes = vec![duplicate.classes[0].clone(), class].into_boxed_slice();
        assert_eq!(duplicate.validate().unwrap_err(), "duplicate class definition for Ljava/lang/Object;");
        let mut distinct = program(1);
        distinct.strings = vec![Arc::from("Ljava/lang/Object;"), Arc::from("main"), Arc::from("Lb;"), Arc::from("L")].into_boxed_slice();
        distinct.types = vec![StringId(0), StringId(2)].into_boxed_slice();
        distinct.protos[0].shorty = StringId(3);
        let mut second = distinct.classes[0].clone();
        second.ty = TypeId(1);
        second.superclass = Some(TypeId(0));
        second.direct_methods = Box::new([]);
        distinct.classes = vec![distinct.classes[0].clone(), second].into_boxed_slice();
        distinct.validate().unwrap();
    }

    #[test]
    fn register_list_inline_and_range() {
        let list = RegisterList::new(&[3, 1, 4]).unwrap();
        assert_eq!(list.iter().collect::<Vec<_>>(), [3, 1, 4]);
        let range = RegisterList::range(10, 9);
        assert_eq!(range.len(), 9);
        assert_eq!(range.first(), Some(10));
        assert_eq!(range.get(8), Some(18));
        assert_eq!(range.get(9), None);
        assert_eq!(
            range.iter().collect::<Vec<_>>(),
            (10..19).collect::<Vec<_>>()
        );
        let compressed = RegisterList::new(&[5, 6, 7, 8, 9, 10, 11]).unwrap();
        assert_eq!(compressed, RegisterList::range(5, 7));
        assert!(RegisterList::new(&[0, 1, 2, 3, 4, 6]).is_err());
        assert!(RegisterList::new(&[]).unwrap().is_empty());
    }

    #[test]
    fn branch_target_is_insn_index_checked() {
        let err = program(2).validate().unwrap_err();
        assert!(err.contains("branch target 2 out of range"), "{err}");
    }

    #[test]
    fn debug_local_ids_and_register_are_checked() {
        for local in [
            Local {
                name: Some(StringId(99)),
                ty: None,
                signature: None,
                start: InsnId(0),
                end: InsnId(1),
                register: 0,
            },
            Local {
                name: None,
                ty: Some(TypeId(99)),
                signature: None,
                start: InsnId(0),
                end: InsnId(1),
                register: 0,
            },
            Local {
                name: None,
                ty: None,
                signature: Some(StringId(99)),
                start: InsnId(0),
                end: InsnId(1),
                register: 0,
            },
            Local {
                name: None,
                ty: None,
                signature: None,
                start: InsnId(0),
                end: InsnId(1),
                register: 2,
            },
        ] {
            let mut program = program(1);
            Arc::make_mut(
                program.classes[0].direct_methods[0]
                    .code
                    .as_mut()
                    .unwrap(),
            )
            .debug
            .locals = vec![local].into_boxed_slice();
            assert!(program.validate().is_err());
        }
    }

    #[test]
    fn debug_positions_allow_end_and_reject_past_end() {
        let mut valid = program(1);
        let debug = &mut Arc::make_mut(valid.classes[0].direct_methods[0].code.as_mut().unwrap()).debug;
        debug.lines = vec![(InsnId(2), 10)].into_boxed_slice();
        debug.prologue = Some(InsnId(0));
        debug.epilogue = Some(InsnId(2));
        valid.validate().unwrap();
        for set in [
            |debug: &mut DebugInfo| debug.lines = vec![(InsnId(3), 10)].into_boxed_slice(),
            |debug: &mut DebugInfo| debug.prologue = Some(InsnId(3)),
            |debug: &mut DebugInfo| debug.epilogue = Some(InsnId(3)),
        ] {
            let mut bad = program(1);
            set(&mut Arc::make_mut(bad.classes[0].direct_methods[0].code.as_mut().unwrap()).debug);
            assert!(bad.validate().unwrap_err().contains("out of range (2 insns)"));
        }
    }

    #[test]
    fn register_bounds_include_wide_pairs_and_lists() {
        let cases: Vec<Vec<Insn>> = vec![
            vec![Insn { op: Op::Move, operand: Operand::Reg, dst: 1, src: 0, aux: Width::Wide as u32 }],
            vec![Insn { op: Op::Binary, operand: Operand::Reg, dst: 0, src: 1, aux: 11 }],
            vec![Insn { op: Op::Branch, operand: Operand::BranchTarget, dst: 0, src: 0, aux: 2 << 16 }],
            vec![Insn { op: Op::Invoke, operand: Operand::MethodRef, dst: 0, src: 0, aux: 0 }],
        ];
        for insns in cases {
            let mut program = program(1);
            let code = Arc::make_mut(program.classes[0].direct_methods[0].code.as_mut().unwrap());
            code.insns = insns.into_boxed_slice();
            code.register_lists = vec![RegisterList::new(&[2]).unwrap()].into_boxed_slice();
            assert!(program.validate().is_err());
        }
        let mut program = program(1);
        Arc::make_mut(program.classes[0].direct_methods[0].code.as_mut().unwrap()).ins = 3;
        assert!(program.validate().is_err());
    }

    #[test]
    fn placement_payload_and_unused_fields_are_checked() {
        let insn = |op: Op, dst: u16, src: u32, aux: u32| Insn {
            op,
            operand: operand_spec(op).0,
            dst,
            src,
            aux,
        };
        let cases: Vec<Vec<Insn>> = vec![
            vec![insn(Op::MoveResult, 0, 0, 0)],
            vec![
                insn(Op::Const, 0, 0, 0),
                insn(Op::MoveResult, 0, 0, 0),
            ],
            vec![insn(Op::MoveException, 0, 0, Width::Object as u32)],
            vec![insn(Op::Nop, 1, 0, 0)],
            vec![
                insn(Op::Invoke, 0, 0, 0),
                insn(Op::MoveResult, 0, 1, 0),
            ],
            vec![insn(Op::Switch, 0, 0, 0)],
            vec![insn(Op::FillArrayData, 0, 0, 0)],
        ];
        for insns in cases {
            let mut program = program(1);
            let code = Arc::make_mut(program.classes[0].direct_methods[0].code.as_mut().unwrap());
            code.insns = insns.into_boxed_slice();
            code.payloads = vec![Payload::WideConst(0)].into();
            code.register_lists = vec![RegisterList::new(&[0]).unwrap()].into_boxed_slice();
            assert!(program.validate().is_err());
        }
        let mut caught = program(1);
        let code = Arc::make_mut(caught.classes[0].direct_methods[0].code.as_mut().unwrap());
        code.tries = vec![Try {
            start: InsnId(0),
            end: InsnId(1),
            handlers: vec![
                Handler { catch: None, target: InsnId(0) },
                Handler { catch: Some(TypeId(0)), target: InsnId(0) },
            ]
            .into_boxed_slice(),
        }]
        .into();
        assert!(caught.validate().is_err());
        let mut valid = program(1);
        let code = Arc::make_mut(valid.classes[0].direct_methods[0].code.as_mut().unwrap());
        code.insns = vec![
            insn(Op::Invoke, 0, 0, 0),
            insn(Op::MoveResult, 0, 0, 0),
            insn(Op::MoveException, 0, 0, Width::Object as u32),
        ]
        .into_boxed_slice();
        code.register_lists = vec![RegisterList::new(&[0]).unwrap()].into_boxed_slice();
        code.tries = vec![Try {
            start: InsnId(0),
            end: InsnId(1),
            handlers: vec![Handler { catch: None, target: InsnId(2) }].into_boxed_slice(),
        }]
        .into();
        valid.validate().unwrap();
    }

    #[test]
    fn duplicate_tables_classes_and_members_are_rejected() {
        let field = FieldRef { class: TypeId(0), ty: TypeId(0), name: StringId(1) };
        let handle = MethodHandle { kind: 0, target: HandleTarget::Method(MethodId(0)) };
        let site = CallSite {
            bootstrap: MethodHandleId(0),
            name: StringId(1),
            proto: ProtoId(0),
            args: Box::new([]),
        };
        let dup_site = site.clone();
        type Mutate = Box<dyn Fn(&mut Program)>;
        let cases: Vec<Mutate> = vec![
            Box::new(|p| p.strings = vec![Arc::from("Ljava/lang/Object;"), Arc::from("main"), Arc::from("main")].into_boxed_slice()),
            Box::new(|p| p.types = vec![StringId(0), StringId(0)].into_boxed_slice()),
            Box::new(|p| p.protos = vec![p.protos[0].clone(), p.protos[0].clone()].into_boxed_slice()),
            Box::new(move |p| p.fields = vec![field, field].into_boxed_slice()),
            Box::new(|p| p.methods = vec![p.methods[0], p.methods[0]].into_boxed_slice()),
            Box::new(move |p| p.method_handles = vec![handle, handle].into_boxed_slice()),
            Box::new(move |p| {
                p.method_handles = vec![handle].into_boxed_slice();
                p.call_sites = vec![dup_site.clone(), dup_site.clone()].into_boxed_slice();
            }),
            Box::new(|p| p.classes = vec![p.classes[0].clone(), p.classes[0].clone()].into_boxed_slice()),
            Box::new(|p| p.classes[0].interfaces = vec![TypeId(0), TypeId(0)].into_boxed_slice()),
            Box::new(move |p| {
                p.fields = vec![field].into_boxed_slice();
                let member = Field { reference: FieldId(0), access: Access::NONE, annotations: Box::new([]), initial_value: None };
                p.classes[0].static_fields = vec![member.clone()].into_boxed_slice();
                p.classes[0].instance_fields = vec![member].into_boxed_slice();
            }),
            Box::new(|p| {
                let member = p.classes[0].direct_methods[0].clone();
                p.classes[0].virtual_methods = vec![member].into_boxed_slice();
            }),
        ];
        for mutate in cases {
            let mut program = program(1);
            mutate(&mut program);
            let err = program.validate().unwrap_err();
            assert!(err.contains("duplicate"), "{err}");
        }
        let mut distinct_sites = program(1);
        distinct_sites.method_handles = vec![handle].into_boxed_slice();
        distinct_sites.call_sites = vec![
            site.clone(),
            CallSite { args: vec![AnnotationValue::Int(1)].into_boxed_slice(), ..site.clone() },
        ]
        .into_boxed_slice();
        distinct_sites.validate().unwrap();
        for (value, needle) in [
            (AnnotationValue::MethodHandle(MethodHandleId(9)), "annotation method handle 9 out of range"),
            (AnnotationValue::MethodType(ProtoId(9)), "annotation method type 9 out of range"),
        ] {
            let mut program = distinct_sites.clone();
            program.call_sites[0].args = vec![value].into_boxed_slice();
            assert_eq!(program.validate().unwrap_err(), needle);
        }
    }

    #[test]
    fn parameter_annotations_are_proto_aligned() {
        let aligned = |program: &mut Program| {
            program.protos[0].parameters = vec![TypeId(0), TypeId(0)].into_boxed_slice();
            program.strings[2] = Arc::from("LLL");
            program.classes[0].direct_methods[0].parameter_annotations = empty_parameter_annotations(2);
        };
        let mut valid = program(1);
        aligned(&mut valid);
        assert_eq!(valid.classes[0].direct_methods[0].parameter_annotations.len(), 2);
        assert!(valid.classes[0].direct_methods[0].parameter_annotations.iter().all(|inner| inner.is_empty()));
        valid.validate().unwrap();
        for (flags, name) in [(0x8, "main"), (0, "<init>"), (0x400, "main"), (0x100, "main"), (0x1000, "main")] {
            let mut program = program(1);
            aligned(&mut program);
            program.strings[1] = Arc::from(name);
            let method = &mut program.classes[0].direct_methods[0];
            method.access = Access(flags);
            if flags & 0x500 != 0 {
                method.code = None;
            }
            program.validate().unwrap();
        }
        for length in [1, 3] {
            let mut program = program(1);
            aligned(&mut program);
            program.classes[0].direct_methods[0].parameter_annotations = empty_parameter_annotations(length);
            assert_eq!(
                program.validate().unwrap_err(),
                format!("method 0 parameter annotations length {length} does not match 2 parameters")
            );
        }
        let mut bad = program(1);
        aligned(&mut bad);
        bad.classes[0].direct_methods[0].parameter_annotations[1] = vec![Annotation {
            visibility: 3,
            ty: TypeId(0),
            elements: Box::new([]),
        }]
        .into_boxed_slice();
        assert_eq!(
            bad.validate().unwrap_err(),
            "annotation visibility 3 invalid, expected 0 build, 1 runtime, or 2 system"
        );
        bad.classes[0].direct_methods[0].parameter_annotations[1][0].visibility = 1;
        bad.classes[0].direct_methods[0].parameter_annotations[1][0].ty = TypeId(99);
        assert_eq!(bad.validate().unwrap_err(), "annotation type 99 out of range");
    }

    #[test]
    fn member_class_mismatch_is_rejected() {
        let other = |program: &mut Program| {
            program.strings = vec![
                Arc::from("Ljava/lang/Object;"),
                Arc::from("main"),
                Arc::from("Lother;"),
                Arc::from("L"),
            ]
            .into_boxed_slice();
            program.types = vec![StringId(0), StringId(2)].into_boxed_slice();
            program.protos[0].shorty = StringId(3);
        };
        let mut field_mismatch = program(1);
        other(&mut field_mismatch);
        field_mismatch.fields = vec![FieldRef { class: TypeId(1), ty: TypeId(0), name: StringId(1) }]
            .into_boxed_slice();
        field_mismatch.classes[0].static_fields = vec![Field {
            reference: FieldId(0),
            access: Access::NONE,
            annotations: Box::new([]),
            initial_value: None,
        }]
        .into_boxed_slice();
        let err = field_mismatch.validate().unwrap_err();
        assert!(err.contains("field 0 class does not match"), "{err}");
        let mut method_mismatch = program(1);
        other(&mut method_mismatch);
        method_mismatch.methods = vec![MethodRef { class: TypeId(1), proto: ProtoId(0), name: StringId(1) }]
            .into_boxed_slice();
        let err = method_mismatch.validate().unwrap_err();
        assert!(err.contains("method 0 class does not match"), "{err}");
    }

    #[test]
    fn operand_spec_snapshot_all_ops() {
        use AuxKind as A;
        use Operand as O;
        let rows: [(Op, Operand, AuxKind, Option<u32>); 35] = [
            (Op::Nop, O::None, A::None, None),
            (Op::Move, O::Reg, A::Move, None),
            (Op::MoveResult, O::None, A::Move, None),
            (Op::MoveException, O::None, A::Move, None),
            (Op::Return, O::None, A::Return, None),
            (Op::Const, O::Lit32, A::Const, None),
            (Op::ConstString, O::StringRef, A::None, None),
            (Op::ConstClass, O::TypeRef, A::None, None),
            (Op::Monitor, O::Reg, A::SubOp, Some(2)),
            (Op::CheckCast, O::TypeRef, A::CheckCast, None),
            (Op::InstanceOf, O::TypeRef, A::SecondReg, None),
            (Op::ArrayLength, O::Reg, A::None, None),
            (Op::NewInstance, O::TypeRef, A::None, None),
            (Op::NewArray, O::TypeRef, A::SecondReg, None),
            (Op::FilledNewArray, O::TypeRef, A::RegisterList, None),
            (Op::FillArrayData, O::PayloadRef, A::None, None),
            (Op::Throw, O::Reg, A::None, None),
            (Op::Goto, O::BranchTarget, A::None, None),
            (Op::Switch, O::PayloadRef, A::None, None),
            (Op::Compare, O::Reg, A::SubOpReg, Some(5)),
            (Op::Branch, O::BranchTarget, A::SubOpReg, Some(12)),
            (Op::ArrayGet, O::Reg, A::SubOpReg, Some(7)),
            (Op::ArrayPut, O::Reg, A::SubOpReg, Some(7)),
            (Op::InstanceGet, O::FieldRef, A::SubOpReg, Some(7)),
            (Op::InstancePut, O::FieldRef, A::SubOpReg, Some(7)),
            (Op::StaticGet, O::FieldRef, A::SubOp, Some(7)),
            (Op::StaticPut, O::FieldRef, A::SubOp, Some(7)),
            (Op::Invoke, O::MethodRef, A::Invoke, None),
            (Op::Unary, O::Reg, A::SubOp, Some(21)),
            (Op::Binary, O::Reg, A::SubOpReg, Some(32)),
            (Op::BinaryLit, O::Lit32, A::SubOpReg, Some(19)),
            (Op::InvokePolymorphic, O::MethodRef, A::InvokePolymorphic, None),
            (Op::InvokeCustom, O::CallSiteRef, A::RegisterList, None),
            (Op::ConstMethodHandle, O::MethodHandleRef, A::None, None),
            (Op::ConstMethodType, O::ProtoRef, A::None, None),
        ];

        for (op, operand, aux, limit) in rows {
            assert_eq!(operand_spec(op), (operand, aux), "{op:?}");
            assert_eq!(subop_limit(op), limit, "{op:?}");
            assert_eq!(limit.is_some(), matches!(aux, A::SubOp | A::SubOpReg), "{op:?}");
        }
    }

    fn validate_one(insn: Insn, registers: u16) -> Result<(), String> {
        let mut program = program(1);
        program.fields = vec![FieldRef { class: TypeId(0), ty: TypeId(0), name: StringId(1) }].into_boxed_slice();
        let code = Arc::make_mut(program.classes[0].direct_methods[0].code.as_mut().unwrap());
        code.registers = registers;
        code.insns = vec![
            insn,
            Insn { op: Op::Return, operand: Operand::None, dst: 0, src: 0, aux: ReturnKind::Void as u32 },
        ]
        .into_boxed_slice();
        program.validate()
    }

    #[test]
    fn subop_boundaries_per_family() {
        let make = |op: Op, subop: u32| {
            let aux = match operand_spec(op).1 {
                AuxKind::SubOpReg if op != Op::Branch || subop < 6 => subop | 1 << 16,
                _ => subop,
            };
            Insn { op, operand: operand_spec(op).0, dst: 0, src: u32::from(op == Op::Branch), aux }
        };

        for op in [Op::Monitor, Op::Compare, Op::Branch, Op::ArrayGet, Op::InstanceGet, Op::Unary, Op::Binary, Op::BinaryLit] {
            let limit = subop_limit(op).unwrap();
            validate_one(make(op, limit - 1), 4).unwrap();
            assert_eq!(validate_one(make(op, limit), 4).unwrap_err(), format!("insn 0 sub-op {limit} out of range"), "{op:?}");
        }

        let high_subop = Insn { op: Op::Unary, operand: Operand::Reg, dst: 0, src: 0, aux: 1 << 16 };
        assert_eq!(validate_one(high_subop, 4).unwrap_err(), "insn 0 sub-op 65536 out of range");
        let high_register = Insn { op: Op::Binary, operand: Operand::Reg, dst: 0, src: 0, aux: 3 << 16 };
        validate_one(high_register, 4).unwrap();
    }

    #[test]
    fn array_width_pair_and_branch_zero_boundary() {
        for op in [Op::ArrayGet, Op::ArrayPut] {
            for subop in [0, 2] {
                validate_one(Insn { op, operand: Operand::Reg, dst: 1, src: 0, aux: subop }, 2).unwrap();
            }

            let wide = Insn { op, operand: Operand::Reg, dst: 1, src: 0, aux: 1 };
            assert_eq!(validate_one(wide, 2).unwrap_err(), "insn 0 dst register 1 width 2 out of range (2 registers)", "{op:?}");
        }

        let branch = |aux: u32| Insn { op: Op::Branch, operand: Operand::BranchTarget, dst: 0, src: 1, aux };
        validate_one(branch(5 | 1 << 16), 2).unwrap();
        validate_one(branch(6), 2).unwrap();
        assert_eq!(validate_one(branch(6 | 1 << 16), 2).unwrap_err(), "insn 0 zero-test branch second register must be 0");
    }
}
