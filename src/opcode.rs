use crate::dex::DexFile;
use crate::native::common::clean_class_name;

macro_rules! define_opcodes {
    (dex { $($name:ident = $value:expr),* $(,)? } internal { $($internal:ident = $internal_value:expr),* $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        #[repr(u8)]
        pub enum Opcode {
            $($name = $value,)*
            $($internal = $internal_value),*
        }

        impl Opcode {
            pub fn from_u8(val: u8) -> Option<Self> {
                match val {
                    $($value => Some(Opcode::$name),)*
                    _ => None,
                }
            }
        }
    };
}

define_opcodes! {
    dex {
        Nop = 0x00,

        Move = 0x01,
        MoveWide = 0x04,
        MoveObject = 0x07,

        MoveResult = 0x0a,
        MoveResultWide = 0x0b,
        MoveResultObject = 0x0c,
        MoveException = 0x0d,

        ReturnVoid = 0x0e,
        Return = 0x0f,
        ReturnWide = 0x10,
        ReturnObject = 0x11,

        Const = 0x14,
        ConstWide = 0x18,
        ConstString = 0x1a,
        ConstClass = 0x1c,

        MonitorEnter = 0x1d,
        MonitorExit = 0x1e,

        CheckCast = 0x1f,
        InstanceOf = 0x20,
        ArrayLength = 0x21,

        NewInstance = 0x22,
        NewArray = 0x23,
        FilledNewArray = 0x24,
        FilledNewArrayRange = 0x25,
        FillArrayData = 0x26,

        Throw = 0x27,
        Goto = 0x28,
        PackedSwitch = 0x2b,
        SparseSwitch = 0x2c,

        CmplFloat = 0x2d,
        CmpgFloat = 0x2e,
        CmplDouble = 0x2f,
        CmpgDouble = 0x30,
        CmpLong = 0x31,

        IfEq = 0x32,
        IfNe = 0x33,
        IfLt = 0x34,
        IfGe = 0x35,
        IfGt = 0x36,
        IfLe = 0x37,

        IfEqz = 0x38,
        IfNez = 0x39,
        IfLtz = 0x3a,
        IfGez = 0x3b,
        IfGtz = 0x3c,
        IfLez = 0x3d,

        Aget = 0x44,
        AgetWide = 0x45,
        AgetObject = 0x46,
        AgetBoolean = 0x47,
        AgetByte = 0x48,
        AgetChar = 0x49,
        AgetShort = 0x4a,

        Aput = 0x4b,
        AputWide = 0x4c,
        AputObject = 0x4d,
        AputBoolean = 0x4e,
        AputByte = 0x4f,
        AputChar = 0x50,
        AputShort = 0x51,

        Iget = 0x52,
        IgetWide = 0x53,
        IgetObject = 0x54,
        IgetBoolean = 0x55,
        IgetByte = 0x56,
        IgetChar = 0x57,
        IgetShort = 0x58,

        Iput = 0x59,
        IputWide = 0x5a,
        IputObject = 0x5b,
        IputBoolean = 0x5c,
        IputByte = 0x5d,
        IputChar = 0x5e,
        IputShort = 0x5f,

        Sget = 0x60,
        SgetWide = 0x61,
        SgetObject = 0x62,
        SgetBoolean = 0x63,
        SgetByte = 0x64,
        SgetChar = 0x65,
        SgetShort = 0x66,

        Sput = 0x67,
        SputWide = 0x68,
        SputObject = 0x69,
        SputBoolean = 0x6a,
        SputByte = 0x6b,
        SputChar = 0x6c,
        SputShort = 0x6d,

        InvokeVirtual = 0x6e,
        InvokeSuper = 0x6f,
        InvokeDirect = 0x70,
        InvokeStatic = 0x71,
        InvokeInterface = 0x72,
        InvokeVirtualRange = 0x74,
        InvokeSuperRange = 0x75,
        InvokeDirectRange = 0x76,
        InvokeStaticRange = 0x77,
        InvokeInterfaceRange = 0x78,

        NegInt = 0x7b,
        NotInt = 0x7c,
        NegLong = 0x7d,
        NotLong = 0x7e,
        NegFloat = 0x7f,
        NegDouble = 0x80,

        IntToLong = 0x81,
        IntToFloat = 0x82,
        IntToDouble = 0x83,
        LongToInt = 0x84,
        LongToFloat = 0x85,
        LongToDouble = 0x86,
        FloatToInt = 0x87,
        FloatToLong = 0x88,
        FloatToDouble = 0x89,
        DoubleToInt = 0x8a,
        DoubleToLong = 0x8b,
        DoubleToFloat = 0x8c,
        IntToByte = 0x8d,
        IntToChar = 0x8e,
        IntToShort = 0x8f,

        AddInt = 0x90,
        SubInt = 0x91,
        MulInt = 0x92,
        DivInt = 0x93,
        RemInt = 0x94,
        AndInt = 0x95,
        OrInt = 0x96,
        XorInt = 0x97,
        ShlInt = 0x98,
        ShrInt = 0x99,
        UshrInt = 0x9a,

        AddLong = 0x9b,
        SubLong = 0x9c,
        MulLong = 0x9d,
        DivLong = 0x9e,
        RemLong = 0x9f,
        AndLong = 0xa0,
        OrLong = 0xa1,
        XorLong = 0xa2,
        ShlLong = 0xa3,
        ShrLong = 0xa4,
        UshrLong = 0xa5,

        AddFloat = 0xa6,
        SubFloat = 0xa7,
        MulFloat = 0xa8,
        DivFloat = 0xa9,
        RemFloat = 0xaa,

        AddDouble = 0xab,
        SubDouble = 0xac,
        MulDouble = 0xad,
        DivDouble = 0xae,
        RemDouble = 0xaf,


        AddIntLit16 = 0xd0,
        RsubInt = 0xd1,
        MulIntLit16 = 0xd2,
        DivIntLit16 = 0xd3,
        RemIntLit16 = 0xd4,
        AndIntLit16 = 0xd5,
        OrIntLit16 = 0xd6,
        XorIntLit16 = 0xd7,

        AddIntLit8 = 0xd8,
        RsubIntLit8 = 0xd9,
        MulIntLit8 = 0xda,
        DivIntLit8 = 0xdb,
        RemIntLit8 = 0xdc,
        AndIntLit8 = 0xdd,
        OrIntLit8 = 0xde,
        XorIntLit8 = 0xdf,
        ShlIntLit8 = 0xe0,
        ShrIntLit8 = 0xe1,
        UshrIntLit8 = 0xe2,

    }
    internal {
        AddLitIfEq = 0xe3,
        AddLitIfNe = 0xe4,
        AddLitIfLt = 0xe5,
        AddLitIfGe = 0xe6,
        AddLitIfGt = 0xe7,
        AddLitIfLe = 0xe8,
        AddLitIfEqz = 0xe9,
        AddLitIfNez = 0xea,
        AddLitIfLtz = 0xeb,
        AddLitIfGez = 0xec,
        AddLitIfGtz = 0xed,
        AddLitIfLez = 0xee,

        IgetIfEqz = 0xef,
        IgetIfNez = 0xf0,
        IgetReturn = 0xf1,

        SgetIfEqz = 0xf2,
        SgetIfNez = 0xf3,
        SgetReturn = 0xf4,

        ConstReturn = 0xf5,
        InvokePolymorphic = 0xf6,
        InvokeCustom = 0xf7,
        ConstMethodHandle = 0xf8,
        ConstMethodType = 0xf9,
    }
}

#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct DecodedInsn {
    pub opcode: Opcode,
    pub arg_count: u8,
    pub result_kind: u8,

    pub va: u16,
    pub vb: u16,
    pub vc: u16,
    pub result_reg: u16,

    pub index: u32,
    pub literal: i64,
}

const _: () = assert!(std::mem::size_of::<DecodedInsn>() == 24);

impl DecodedInsn {
    #[inline(always)]
    pub fn new(opcode: Opcode, va: u16, vb: u16, vc: u16) -> Self {
        Self {
            literal: 0,
            va,
            vb,
            vc,
            index: 0,
            result_reg: 0,
            opcode,
            arg_count: 0,
            result_kind: match opcode {
                Opcode::InvokeStatic => 4,
                Opcode::InvokeStaticRange => 4 | 16,
                Opcode::InvokeVirtual | Opcode::InvokeInterface => 8,
                Opcode::InvokeVirtualRange | Opcode::InvokeInterfaceRange => 8 | 16,
                Opcode::InvokeDirectRange | Opcode::InvokeSuperRange => 16,
                _ => 0,
            },
        }
    }

    #[inline(always)]
    pub fn with_lit(mut self, literal: i64) -> Self {
        self.literal = literal;
        self
    }

    #[inline(always)]
    pub fn with_idx(mut self, index: u32) -> Self {
        self.index = index;
        self
    }

    #[inline(always)]
    pub fn with_args(mut self, count: u8, regs: [u16; 5]) -> Self {
        self.arg_count = count;
        self.literal = regs.iter().enumerate().fold(0u32, |acc, (i, r)| {
            assert!(*r <= 15);
            acc | ((*r as u32) << (4 * i))
        }) as i64;
        self
    }

    #[inline(always)]
    pub fn with_range(mut self, count: u8, start_reg: u16) -> Self {
        self.result_kind |= 16;
        self.arg_count = count;
        self.literal = start_reg as i64;
        self
    }

    #[inline(always)]
    pub fn get_arg(&self, idx: usize) -> u32 {
        if self.result_kind & 16 != 0 {
            (self.literal as u32 & 0xffff) + (idx as u32)
        } else {
            ((self.literal as u32) >> (4 * idx)) & 0xf
        }
    }

    pub fn arg_list(&self) -> Vec<u32> {
        (0..self.arg_count as usize).map(|i| self.get_arg(i)).collect()
    }
}

fn dot_class(desc: &str) -> String {
    clean_class_name(desc).replace('/', ".")
}

fn mnemonic(opcode: Opcode) -> String {
    let name = format!("{:?}", opcode);
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn reg_list(args: &[u32]) -> String {
    args.iter()
        .map(|r| format!("v{}", r))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Human-readable disassembly of one decoded instruction, e.g.
/// `invoke-virtual {v3}, java.lang.Enum.ordinal()I`.
pub fn describe_insn(dex: &DexFile, insn: &DecodedInsn) -> String {
    let head = mnemonic(insn.opcode);
    let method_target = || {
        dex.get_method(insn.index)
            .map(|(c, n, p)| {
                format!(
                    "{}.{}{}",
                    dot_class(c),
                    n,
                    dex.get_proto_signature(p).unwrap_or_default()
                )
            })
            .unwrap_or_else(|| format!("method#{}", insn.index))
    };

    let field_target = || {
        dex.get_field(insn.index)
            .map(|(c, t, n)| format!("{}.{}:{}", dot_class(c), n, t))
            .unwrap_or_else(|| format!("field#{}", insn.index))
    };

    let type_target = || {
        dex.get_type_name(insn.index)
            .map(str::to_string)
            .unwrap_or_else(|| format!("type#{}", insn.index))
    };

    let tail = match insn.opcode {
        Opcode::InvokeVirtual
        | Opcode::InvokeSuper
        | Opcode::InvokeDirect
        | Opcode::InvokeStatic
        | Opcode::InvokeInterface => format!("{{{}}}, {}", reg_list(&insn.arg_list()), method_target()),
        Opcode::InvokeVirtualRange
        | Opcode::InvokeSuperRange
        | Opcode::InvokeDirectRange
        | Opcode::InvokeStaticRange
        | Opcode::InvokeInterfaceRange => {
            let last = insn.vb as u32 + (insn.va as u32).saturating_sub(1);
            let range = if insn.va == 1 {
                format!("v{}", insn.vb)
            } else {
                format!("v{}..v{}", insn.vb, last)
            };
            format!("{{{}}}, {}", range, method_target())
        }

        Opcode::Iget
        | Opcode::IgetWide
        | Opcode::IgetObject
        | Opcode::IgetBoolean
        | Opcode::IgetByte
        | Opcode::IgetChar
        | Opcode::IgetShort
        | Opcode::Iput
        | Opcode::IputWide
        | Opcode::IputObject
        | Opcode::IputBoolean
        | Opcode::IputByte
        | Opcode::IputChar
        | Opcode::IputShort => format!("v{}, v{}, {}", insn.va, insn.vb, field_target()),

        Opcode::Sget
        | Opcode::SgetWide
        | Opcode::SgetObject
        | Opcode::SgetBoolean
        | Opcode::SgetByte
        | Opcode::SgetChar
        | Opcode::SgetShort
        | Opcode::Sput
        | Opcode::SputWide
        | Opcode::SputObject
        | Opcode::SputBoolean
        | Opcode::SputByte
        | Opcode::SputChar
        | Opcode::SputShort => format!("v{}, {}", insn.va, field_target()),

        Opcode::ConstString => {
            let text = dex
                .get_string(insn.index)
                .map(|t| {
                    let mut e = format!("{:?}", t);
                    if e.len() > 62 {
                        e.truncate(59);
                        e.push_str("...\"");
                    }
                    e
                })
                .unwrap_or_else(|| format!("string#{}", insn.index));
            format!("v{}, {}", insn.va, text)
        }

        Opcode::ConstClass | Opcode::NewInstance | Opcode::CheckCast => {
            format!("v{}, {}", insn.va, type_target())
        }

        Opcode::InstanceOf | Opcode::NewArray => {
            format!("v{}, v{}, {}", insn.va, insn.vb, type_target())
        }

        Opcode::FilledNewArray => format!("{{{}}}, {}", reg_list(&insn.arg_list()), type_target()),
        Opcode::FilledNewArrayRange => {
            let last = insn.vb as u32 + (insn.va as u32).saturating_sub(1);
            format!("{{v{}..v{}}}, {}", insn.vb, last, type_target())
        }

        Opcode::Const => {
            format!("v{}, #{}", insn.va, insn.literal)
        }
        Opcode::ConstWide => format!("v{}, #{}", insn.va, insn.literal),

        Opcode::Move | Opcode::MoveWide | Opcode::MoveObject => {
            format!("v{}, v{}", insn.va, insn.vb)
        }

        Opcode::MoveResult | Opcode::MoveResultWide | Opcode::MoveResultObject | Opcode::MoveException => {
            format!("v{}", insn.va)
        }

        Opcode::Return | Opcode::ReturnWide | Opcode::ReturnObject => format!("v{}", insn.va),
        Opcode::ReturnVoid | Opcode::Nop => String::new(),

        Opcode::MonitorEnter | Opcode::MonitorExit | Opcode::Throw => {
            format!("v{}", insn.va)
        }

        Opcode::ArrayLength => format!("v{}, v{}", insn.va, insn.vb),

        Opcode::Goto => format!("{:+}", insn.literal),
        Opcode::PackedSwitch | Opcode::SparseSwitch | Opcode::FillArrayData => {
            format!("v{}, {:+}", insn.va, insn.literal)
        }

        Opcode::IfEq
        | Opcode::IfNe
        | Opcode::IfLt
        | Opcode::IfGe
        | Opcode::IfGt
        | Opcode::IfLe
        | Opcode::AddLitIfEq
        | Opcode::AddLitIfNe
        | Opcode::AddLitIfLt
        | Opcode::AddLitIfGe
        | Opcode::AddLitIfGt
        | Opcode::AddLitIfLe => format!("v{}, v{}, {:+}", insn.va, insn.vc, insn.literal),

        Opcode::IfEqz
        | Opcode::IfNez
        | Opcode::IfLtz
        | Opcode::IfGez
        | Opcode::IfGtz
        | Opcode::IfLez
        | Opcode::AddLitIfEqz
        | Opcode::AddLitIfNez
        | Opcode::AddLitIfLtz
        | Opcode::AddLitIfGez
        | Opcode::AddLitIfGtz
        | Opcode::AddLitIfLez => format!("v{}, {:+}", insn.va, insn.literal),

        Opcode::Aget
        | Opcode::AgetWide
        | Opcode::AgetObject
        | Opcode::AgetBoolean
        | Opcode::AgetByte
        | Opcode::AgetChar
        | Opcode::AgetShort
        | Opcode::Aput
        | Opcode::AputWide
        | Opcode::AputObject
        | Opcode::AputBoolean
        | Opcode::AputByte
        | Opcode::AputChar
        | Opcode::AputShort => format!("v{}, v{}, v{}", insn.va, insn.vb, insn.vc),

        Opcode::NegInt
        | Opcode::NotInt
        | Opcode::NegLong
        | Opcode::NotLong
        | Opcode::NegFloat
        | Opcode::NegDouble
        | Opcode::IntToLong
        | Opcode::IntToFloat
        | Opcode::IntToDouble
        | Opcode::LongToInt
        | Opcode::LongToFloat
        | Opcode::LongToDouble
        | Opcode::FloatToInt
        | Opcode::FloatToLong
        | Opcode::FloatToDouble
        | Opcode::DoubleToInt
        | Opcode::DoubleToLong
        | Opcode::DoubleToFloat
        | Opcode::IntToByte
        | Opcode::IntToChar
        | Opcode::IntToShort => format!("v{}, v{}", insn.va, insn.vb),

        Opcode::CmplFloat
        | Opcode::CmpgFloat
        | Opcode::CmplDouble
        | Opcode::CmpgDouble
        | Opcode::CmpLong
        | Opcode::AddInt
        | Opcode::SubInt
        | Opcode::MulInt
        | Opcode::DivInt
        | Opcode::RemInt
        | Opcode::AndInt
        | Opcode::OrInt
        | Opcode::XorInt
        | Opcode::ShlInt
        | Opcode::ShrInt
        | Opcode::UshrInt
        | Opcode::AddLong
        | Opcode::SubLong
        | Opcode::MulLong
        | Opcode::DivLong
        | Opcode::RemLong
        | Opcode::AndLong
        | Opcode::OrLong
        | Opcode::XorLong
        | Opcode::ShlLong
        | Opcode::ShrLong
        | Opcode::UshrLong
        | Opcode::AddFloat
        | Opcode::SubFloat
        | Opcode::MulFloat
        | Opcode::DivFloat
        | Opcode::RemFloat
        | Opcode::AddDouble
        | Opcode::SubDouble
        | Opcode::MulDouble
        | Opcode::DivDouble
        | Opcode::RemDouble => format!("v{}, v{}, v{}", insn.va, insn.vb, insn.vc),


        Opcode::AddIntLit16
        | Opcode::RsubInt
        | Opcode::MulIntLit16
        | Opcode::DivIntLit16
        | Opcode::RemIntLit16
        | Opcode::AndIntLit16
        | Opcode::OrIntLit16
        | Opcode::XorIntLit16
        | Opcode::AddIntLit8
        | Opcode::RsubIntLit8
        | Opcode::MulIntLit8
        | Opcode::DivIntLit8
        | Opcode::RemIntLit8
        | Opcode::AndIntLit8
        | Opcode::OrIntLit8
        | Opcode::XorIntLit8
        | Opcode::ShlIntLit8
        | Opcode::ShrIntLit8
        | Opcode::UshrIntLit8 => {
            format!("v{}, v{}, #{}", insn.va, insn.vb, insn.literal)
        }

        Opcode::IgetIfEqz | Opcode::IgetIfNez => format!("v{}, v{}, @{}", insn.va, insn.vb, insn.index),
        Opcode::IgetReturn => format!("v{}, v{}, @{}", insn.va, insn.vb, insn.index),

        Opcode::SgetIfEqz | Opcode::SgetIfNez | Opcode::SgetReturn => format!("v{}, @{}", insn.va, insn.index),

        Opcode::ConstReturn => format!("v{}, #{}", insn.va, insn.literal),
        Opcode::InvokePolymorphic => format!("{{{}}}, {}", reg_list(&insn.arg_list()), method_target()),
        Opcode::InvokeCustom => format!("{{{}}}, call-site#{}", reg_list(&insn.arg_list()), insn.index),
        Opcode::ConstMethodHandle => format!("v{}, method-handle#{}", insn.va, insn.index),
        Opcode::ConstMethodType => format!("v{}, proto#{}", insn.va, insn.index),
    };
    if tail.is_empty() {
        head
    } else {
        format!("{} {}", head, tail)
    }
}

pub struct BakedCell<T> {
    ptr: std::sync::atomic::AtomicPtr<T>,
}

impl<T> BakedCell<T> {
    pub fn new() -> Self {
        Self { ptr: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()) }
    }

    #[inline(always)]
    pub fn get(&self) -> Option<&T> {
        let ptr = self.ptr.load(std::sync::atomic::Ordering::Relaxed);
        // SAFETY: Entries are Box::leak'ed, never freed and never mutated after publication. Cache access runs under the GIL, which orders publication against later reads.
        if ptr.is_null() { None } else { Some(unsafe { &*ptr }) }
    }

    pub fn store(&self, entry: T) -> &T {
        let leaked = Box::leak(Box::new(entry));
        self.ptr.store(leaked, std::sync::atomic::Ordering::Relaxed);
        leaked
    }

    pub fn store_ptr(&self, entry: &'static T) {
        self.ptr.store(entry as *const T as *mut T, std::sync::atomic::Ordering::Relaxed);
    }
}

impl<T> Default for BakedCell<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> std::fmt::Debug for BakedCell<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BakedCell").finish()
    }
}

#[derive(Debug)]
pub struct CallsiteEntry {
    pub kind: u8,
    pub payload: usize,

    pub generation: u64,
    pub class_id: u32,

    pub actual_class: &'static str,
    pub target_method: &'static str,
}

#[inline(always)]
fn packed_callsite_key(class_id: u32, generation: u64) -> u64 {
    (((generation ^ (generation >> 32)) as u32 as u64) << 32) | class_id as u64
}

#[derive(Debug)]
pub struct StaticEntry {
    pub kind: u8,
    pub payload: usize,
    pub generation: u64,

    pub target_class: &'static str,
    pub target_method: &'static str,
}

pub struct CallsiteCache {
    keys: [std::sync::atomic::AtomicU64; 4],
    entries: [std::sync::atomic::AtomicPtr<CallsiteEntry>; 4],
}

impl CallsiteCache {
    #[inline(always)]
    pub fn lookup(&self, class_id: u32, generation: u64) -> Option<&'static CallsiteEntry> {
        let preferred = (class_id as usize) & 3;
        let packed = packed_callsite_key(class_id, generation);
        for offset in 0..4 {
            let idx = (preferred + offset) & 3;
            if self.keys[idx].load(std::sync::atomic::Ordering::Relaxed) != packed {
                continue;
            }

            let ptr = self.entries[idx].load(std::sync::atomic::Ordering::Relaxed);
            if !ptr.is_null() {
                // SAFETY: Entries are Box::leak'ed, never freed and never mutated after publication. Cache access runs under the GIL, which orders publication against later reads.
                let entry = unsafe { &*ptr };
                if entry.class_id == class_id && entry.generation == generation {
                    return Some(entry);
                }
            }
        }

        None
    }

    pub fn has_slot(&self, class_id: u32, generation: u64) -> bool {
        self.entries.iter().any(|slot| {
            let ptr = slot.load(std::sync::atomic::Ordering::Relaxed);
            // SAFETY: Entries are Box::leak'ed, never freed and never mutated after publication. Cache access runs under the GIL, which orders publication against later reads.
            ptr.is_null() || unsafe { (*ptr).generation != generation || (*ptr).class_id == class_id }
        })
    }

    pub fn store(&self, entry: CallsiteEntry) -> Result<&CallsiteEntry, CallsiteEntry> {
        let preferred = (entry.class_id as usize) & 3;
        for offset in 0..4 {
            let idx = (preferred + offset) & 3;
            let slot = &self.entries[idx];
            let ptr = slot.load(std::sync::atomic::Ordering::Relaxed);

            // SAFETY: Entries are Box::leak'ed, never freed and never mutated after publication. Cache access runs under the GIL, which orders publication against later reads.
            let reclaim = ptr.is_null() || unsafe { (*ptr).generation != entry.generation || (*ptr).class_id == entry.class_id };
            if reclaim {
                let leaked = Box::leak(Box::new(entry));
                let packed = packed_callsite_key(leaked.class_id, leaked.generation);
                match slot.compare_exchange(
                    ptr,
                    leaked,
                    std::sync::atomic::Ordering::Relaxed,
                    std::sync::atomic::Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        self.keys[idx].store(packed, std::sync::atomic::Ordering::Relaxed);
                        return Ok(leaked);
                    }

                    Err(existing) => {
                        // SAFETY: Entries are Box::leak'ed, never freed and never mutated after publication. Cache access runs under the GIL, which orders publication against later reads.
                        let existing = unsafe { &*existing };
                        if existing.class_id == leaked.class_id && existing.generation == leaked.generation {
                            self.keys[idx].store(packed, std::sync::atomic::Ordering::Relaxed);
                            return Ok(existing);
                        }
                        return Ok(leaked);
                    }
                }
            }
        }

        Err(entry)
    }
}

impl std::fmt::Debug for CallsiteCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallsiteCache").finish()
    }
}

pub struct TypeCache {
    entries: [(std::sync::atomic::AtomicU64, std::sync::atomic::AtomicU64, std::sync::atomic::AtomicBool); 4],
}

impl TypeCache {
    #[inline(always)]
    pub fn lookup(&self, key: u64, generation: u64) -> Option<bool> {
        let preferred = (key as usize) & 3;
        for offset in 0..4 {
            let (cell_key, cell_gen, cell_val) = &self.entries[(preferred + offset) & 3];
            if cell_key.load(std::sync::atomic::Ordering::Relaxed) == key && cell_gen.load(std::sync::atomic::Ordering::Relaxed) == generation {
                return Some(cell_val.load(std::sync::atomic::Ordering::Relaxed));
            }
        }
        None
    }

    pub fn store(&self, key: u64, generation: u64, val: bool) {
        let preferred = (key as usize) & 3;
        let mut slot = &self.entries[preferred];
        for offset in 0..4 {
            let entry = &self.entries[(preferred + offset) & 3];
            let existing_key = entry.0.load(std::sync::atomic::Ordering::Relaxed);
            if existing_key == 0 || existing_key == key || entry.1.load(std::sync::atomic::Ordering::Relaxed) != generation {
                slot = entry;
                break;
            }
        }

        slot.2.store(val, std::sync::atomic::Ordering::Relaxed);
        slot.1.store(generation, std::sync::atomic::Ordering::Relaxed);
        slot.0.store(key, std::sync::atomic::Ordering::Relaxed);
    }
}

impl std::fmt::Debug for TypeCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TypeCache").finish()
    }
}

#[derive(Debug)]
pub struct AllocEntry {
    pub generation: u64,
    pub class_id: u32,

    pub layout: Option<&'static crate::vm::FieldLayout>,
    pub num_slots: usize,

    pub type_name: &'static str,
    pub array_kind: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct TinyPlan {
    pub generation: u64,
    pub supported: bool,
    pub bucket: u8,
    pub start: u8,
    pub shape: u8,

    pub slots: [u32; 32],
}

pub struct FieldSlotCell {
    packed: std::sync::atomic::AtomicU64,
}

impl FieldSlotCell {
    pub fn new() -> Self {
        Self { packed: std::sync::atomic::AtomicU64::new(0) }
    }

    #[inline(always)]
    pub fn load(&self, epoch: u32) -> Option<u32> {
        let packed = self.packed.load(std::sync::atomic::Ordering::Relaxed);
        if epoch != 0 && (packed >> 32) as u32 == epoch {
            Some(packed as u32)
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn store(&self, epoch: u32, slot: u32) {
        if epoch != 0 {
            self.packed.store(((epoch as u64) << 32) | slot as u64, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

impl Default for FieldSlotCell {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for FieldSlotCell {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FieldSlotCell").finish()
    }
}

/// Every cache in one zeroed allocation. The four 8-byte cells
/// (static, mono, alloc, field) stay dense per instruction, so a
/// hot mono-target hit strides 8 bytes between neighbouring
/// instructions. The 64-byte callsite and 96-byte type caches
/// exist only at their own sites: virtual/interface invokes and
/// check-cast/instance-of, addressed by the site ordinal packed
/// into the high half of the instruction literal (the low half
/// keeps the argument registers; cast/instance literals are
/// otherwise unused). Allocation count stays one per method.
/// All cells are atomics whose empty state is all zero bits.
pub struct InsnCaches {
    base: *mut u8,
    layout: std::alloc::Layout,
    len: usize,
    static_target: *mut BakedCell<StaticEntry>,
    mono_target: *mut BakedCell<CallsiteEntry>,
    callsite: *mut CallsiteCache,
    type_cache: *mut TypeCache,
    alloc: *mut BakedCell<AllocEntry>,
    field_slot: *mut FieldSlotCell,
}

// SAFETY: every cell is atomic with an all-zero empty state, the
// allocation is owned solely by this value, and accessors only
// hand out shared references to those atomic cells.
unsafe impl Send for InsnCaches {}
// SAFETY: same atomic cells and sole ownership as Send above.
unsafe impl Sync for InsnCaches {}

impl std::fmt::Debug for InsnCaches {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InsnCaches").field("len", &self.len).finish()
    }
}

impl Drop for InsnCaches {
    fn drop(&mut self) {
        if self.len != 0 {
            // SAFETY: base and layout are exactly the allocation
            // made in new, and no accessor reference can outlive
            // this value.
            unsafe { std::alloc::dealloc(self.base, self.layout) };
        }
    }
}

impl InsnCaches {
    pub fn new(count: usize, callsite_count: usize, type_count: usize) -> Self {
        fn place<T>(offset: &mut usize, count: usize) -> usize {
            let align = std::mem::align_of::<T>();
            *offset = offset.checked_add(align - 1).expect("cache layout fits") & !(align - 1);
            let at = *offset;
            *offset = offset.checked_add(count.checked_mul(std::mem::size_of::<T>()).expect("cache layout fits")).expect("cache layout fits");
            at
        }
        let mut offset = 0usize;
        let static_at = place::<BakedCell<StaticEntry>>(&mut offset, count);
        let mono_at = place::<BakedCell<CallsiteEntry>>(&mut offset, count);
        let callsite_at = place::<CallsiteCache>(&mut offset, callsite_count);
        let type_at = place::<TypeCache>(&mut offset, type_count);
        let alloc_at = place::<BakedCell<AllocEntry>>(&mut offset, count);
        let field_at = place::<FieldSlotCell>(&mut offset, count);
        let layout = std::alloc::Layout::from_size_align(offset.max(1), 8).expect("cache layout fits");
        let base = if count == 0 {
            std::ptr::NonNull::dangling().as_ptr()
        } else {
            // SAFETY: layout is nonzero (count checked) and every
            // cell is an atomic with an all-zero empty state, so
            // the zeroed allocation holds the dense arrays plus
            // the site-only callsite and type arrays.
            let ptr = unsafe { std::alloc::alloc_zeroed(layout) };
            if ptr.is_null() {
                std::alloc::handle_alloc_error(layout);
            }
            ptr
        };
        // SAFETY: each offset was placed inside the allocation
        // with its cell alignment; for count zero the dangling
        // base is never dereferenced because accessors require
        // an in-range index.
        unsafe {
            Self {
                base,
                layout,
                len: count,
                static_target: base.add(static_at) as *mut BakedCell<StaticEntry>,
                mono_target: base.add(mono_at) as *mut BakedCell<CallsiteEntry>,
                callsite: base.add(callsite_at) as *mut CallsiteCache,
                type_cache: base.add(type_at) as *mut TypeCache,
                alloc: base.add(alloc_at) as *mut BakedCell<AllocEntry>,
                field_slot: base.add(field_at) as *mut FieldSlotCell,
            }
        }
    }

    pub fn alloc_get(&self, index: usize) -> Option<&BakedCell<AllocEntry>> {
        if index < self.len {
            // SAFETY: index checked against the array length.
            Some(unsafe { &*self.alloc.add(index) })
        } else {
            None
        }
    }

    /// # Safety
    /// Index must name a decoded instruction of this method.
    #[inline(always)]
    pub unsafe fn static_target_unchecked(&self, index: usize) -> &BakedCell<StaticEntry> {
        // SAFETY: caller guarantees index names a decoded instruction.
        unsafe { &*self.static_target.add(index) }
    }

    /// # Safety
    /// Index must name a decoded instruction of this method.
    #[inline(always)]
    pub unsafe fn mono_target_unchecked(&self, index: usize) -> &BakedCell<CallsiteEntry> {
        // SAFETY: caller guarantees index names a decoded instruction.
        unsafe { &*self.mono_target.add(index) }
    }

    /// # Safety
    /// Ordinal must be the site ordinal predecode packed into a
    /// virtual/interface invoke literal of this method.
    #[inline(always)]
    pub unsafe fn callsite_unchecked(&self, ordinal: usize) -> &CallsiteCache {
        // SAFETY: caller guarantees ordinal names a callsite of this method.
        unsafe { &*self.callsite.add(ordinal) }
    }

    /// # Safety
    /// Ordinal must be the site ordinal predecode packed into a
    /// check-cast/instance-of literal of this method.
    #[inline(always)]
    pub unsafe fn type_cache_unchecked(&self, ordinal: usize) -> &TypeCache {
        // SAFETY: caller guarantees ordinal names a type site of this method.
        unsafe { &*self.type_cache.add(ordinal) }
    }

    /// # Safety
    /// Index must name a decoded instruction of this method.
    #[inline(always)]
    pub unsafe fn field_slot_unchecked(&self, index: usize) -> &FieldSlotCell {
        // SAFETY: caller guarantees index names a decoded instruction.
        unsafe { &*self.field_slot.add(index) }
    }
}

const _: () = assert!(std::mem::size_of::<BakedCell<CallsiteEntry>>() == 8);
const _: () = assert!(std::mem::size_of::<CallsiteCache>() == 64);
const _: () = assert!(std::mem::size_of::<TypeCache>() == 96);

#[derive(Debug)]
pub struct PredecodedCode {
    pub insns: Vec<DecodedInsn>,
    pub payloads: std::sync::Arc<[crate::ir::Payload]>,
    pub tries: std::sync::Arc<[crate::ir::Try]>,
    pub debug: crate::ir::DebugInfo,

    pub caches: InsnCaches,

    pub max_reg: u32,
    pub tiny_plan: BakedCell<TinyPlan>,
}

/// Predecode is the one translation out of canonical IR: the
/// interpreter reads only this form, with the same fused shapes
/// and cache cells the dex-stream predecode produced, so the hot
/// loop is unchanged. Branch and payload targets arrive as
/// instruction indexes; references arrive as interned ids.
#[inline(never)]
pub fn predecode_ir(code: &crate::ir::Code) -> PredecodedCode {
    let decoded = code
        .insns
        .iter()
        .map(|insn| decode_ir_insn(insn, &code.payloads, &code.register_lists))
        .collect();
    finish_predecode(decoded, code)
}

#[inline]
pub(crate) fn decode_ir_insn(
    insn: &crate::ir::Insn,
    payloads: &[crate::ir::Payload],
    register_lists: &[crate::ir::RegisterList],
) -> DecodedInsn {
    use crate::ir::{Op, Payload};
    use Opcode as O;
    const UNARY: [Opcode; 21] = [O::NegInt, O::NotInt, O::NegLong, O::NotLong, O::NegFloat, O::NegDouble, O::IntToLong, O::IntToFloat, O::IntToDouble, O::LongToInt, O::LongToFloat, O::LongToDouble, O::FloatToInt, O::FloatToLong, O::FloatToDouble, O::DoubleToInt, O::DoubleToLong, O::DoubleToFloat, O::IntToByte, O::IntToChar, O::IntToShort];
    const BINARY: [Opcode; 32] = [O::AddInt, O::SubInt, O::MulInt, O::DivInt, O::RemInt, O::AndInt, O::OrInt, O::XorInt, O::ShlInt, O::ShrInt, O::UshrInt, O::AddLong, O::SubLong, O::MulLong, O::DivLong, O::RemLong, O::AndLong, O::OrLong, O::XorLong, O::ShlLong, O::ShrLong, O::UshrLong, O::AddFloat, O::SubFloat, O::MulFloat, O::DivFloat, O::RemFloat, O::AddDouble, O::SubDouble, O::MulDouble, O::DivDouble, O::RemDouble];
    const BINARY_LIT: [Opcode; 19] = [O::AddIntLit16, O::RsubInt, O::MulIntLit16, O::DivIntLit16, O::RemIntLit16, O::AndIntLit16, O::OrIntLit16, O::XorIntLit16, O::AddIntLit8, O::RsubIntLit8, O::MulIntLit8, O::DivIntLit8, O::RemIntLit8, O::AndIntLit8, O::OrIntLit8, O::XorIntLit8, O::ShlIntLit8, O::ShrIntLit8, O::UshrIntLit8];
    const COMPARE: [Opcode; 5] = [O::CmpLong, O::CmplFloat, O::CmpgFloat, O::CmplDouble, O::CmpgDouble];
    const BRANCH: [Opcode; 12] = [O::IfEq, O::IfNe, O::IfLt, O::IfGe, O::IfGt, O::IfLe, O::IfEqz, O::IfNez, O::IfLtz, O::IfGez, O::IfGtz, O::IfLez];
    const AGET: [Opcode; 7] = [O::Aget, O::AgetWide, O::AgetObject, O::AgetBoolean, O::AgetByte, O::AgetChar, O::AgetShort];
    const APUT: [Opcode; 7] = [O::Aput, O::AputWide, O::AputObject, O::AputBoolean, O::AputByte, O::AputChar, O::AputShort];
    const IGET: [Opcode; 7] = [O::Iget, O::IgetWide, O::IgetObject, O::IgetBoolean, O::IgetByte, O::IgetChar, O::IgetShort];
    const IPUT: [Opcode; 7] = [O::Iput, O::IputWide, O::IputObject, O::IputBoolean, O::IputByte, O::IputChar, O::IputShort];
    const SGET: [Opcode; 7] = [O::Sget, O::SgetWide, O::SgetObject, O::SgetBoolean, O::SgetByte, O::SgetChar, O::SgetShort];
    const SPUT: [Opcode; 7] = [O::Sput, O::SputWide, O::SputObject, O::SputBoolean, O::SputByte, O::SputChar, O::SputShort];
    const INVOKE: [Opcode; 5] = [O::InvokeVirtual, O::InvokeSuper, O::InvokeDirect, O::InvokeStatic, O::InvokeInterface];
    const INVOKE_RANGE: [Opcode; 5] = [O::InvokeVirtualRange, O::InvokeSuperRange, O::InvokeDirectRange, O::InvokeStaticRange, O::InvokeInterfaceRange];
    let pick = |table: &[Opcode], sub: u32| table[(sub as usize).min(table.len() - 1)];
    let (dst, src, aux_reg, sub) = (insn.dst, insn.src as u16, insn.aux_reg(), insn.subop());
    match insn.op {
            Op::Nop => DecodedInsn::new(O::Nop, 0, 0, 0),
            Op::Move => DecodedInsn::new(pick(&[O::Move, O::MoveWide, O::MoveObject], insn.aux), dst, src, 0),
            Op::MoveResult => DecodedInsn::new(pick(&[O::MoveResult, O::MoveResultWide, O::MoveResultObject], insn.aux), dst, 0, 0),
            Op::MoveException => DecodedInsn::new(O::MoveException, dst, 0, 0),
            Op::Return => DecodedInsn::new(pick(&[O::Return, O::ReturnWide, O::ReturnObject, O::ReturnVoid], insn.aux), dst, 0, 0),
            Op::Const => match insn.const_i64(payloads) {
                Some(value) => DecodedInsn::new(O::ConstWide, dst, 0, 0).with_lit(value),
                None => DecodedInsn::new(O::Const, dst, 0, 0).with_lit(insn.src as i32 as i64),
            },
            Op::ConstString => DecodedInsn::new(O::ConstString, dst, 0, 0).with_idx(insn.src),
            Op::ConstClass => DecodedInsn::new(O::ConstClass, dst, 0, 0).with_idx(insn.src),
            Op::Monitor => DecodedInsn::new(pick(&[O::MonitorEnter, O::MonitorExit], sub), src, 0, 0),
            Op::CheckCast => DecodedInsn::new(O::CheckCast, dst, 0, 0).with_idx(insn.src),
            Op::InstanceOf => DecodedInsn::new(O::InstanceOf, dst, insn.aux as u16, 0).with_idx(insn.src),
            Op::ArrayLength => DecodedInsn::new(O::ArrayLength, dst, src, 0),
            Op::NewInstance => DecodedInsn::new(O::NewInstance, dst, 0, 0).with_idx(insn.src),
            Op::NewArray => DecodedInsn::new(O::NewArray, dst, insn.aux as u16, 0).with_idx(insn.src),
            Op::FilledNewArray => {
                let regs = register_lists[insn.aux as usize];
                with_register_list(DecodedInsn::new(if insn.is_range() { O::FilledNewArrayRange } else { O::FilledNewArray }, regs.len() as u16, regs.first().unwrap_or(0), 0).with_idx(insn.src), regs, insn.is_range())
            }
            Op::FillArrayData => DecodedInsn::new(O::FillArrayData, dst, 0, 0).with_idx(insn.src),
            Op::Throw => DecodedInsn::new(O::Throw, src, 0, 0),
            Op::Goto => DecodedInsn::new(O::Goto, 0, 0, 0).with_idx(insn.src),
            Op::Switch => {
                let opcode = match payloads.get(insn.src as usize) {
                    Some(Payload::SparseSwitch { .. }) => O::SparseSwitch,
                    _ => O::PackedSwitch,
                };
                DecodedInsn::new(opcode, dst, 0, 0).with_idx(insn.src)
            }
            Op::Compare => DecodedInsn::new(pick(&COMPARE, sub), dst, src, aux_reg),
            Op::Branch => DecodedInsn::new(pick(&BRANCH, sub), dst, aux_reg, 0).with_idx(insn.src),
            Op::ArrayGet => DecodedInsn::new(pick(&AGET, sub), dst, src, aux_reg),
            Op::ArrayPut => DecodedInsn::new(pick(&APUT, sub), dst, src, aux_reg),
            Op::InstanceGet => DecodedInsn::new(pick(&IGET, sub), dst, aux_reg, 0).with_idx(insn.src),
            Op::InstancePut => DecodedInsn::new(pick(&IPUT, sub), dst, aux_reg, 0).with_idx(insn.src),
            Op::StaticGet => DecodedInsn::new(pick(&SGET, sub), dst, 0, 0).with_idx(insn.src),
            Op::StaticPut => DecodedInsn::new(pick(&SPUT, sub), dst, 0, 0).with_idx(insn.src),
            Op::Invoke => {
                let regs = register_lists[insn.aux as usize];
                let kind = insn.invoke_kind().unwrap_or(crate::ir::InvokeKind::Virtual) as usize;
                let opcode = if insn.is_range() { INVOKE_RANGE[kind] } else { INVOKE[kind] };
                with_register_list(DecodedInsn::new(opcode, regs.len() as u16, regs.first().unwrap_or(0), 0).with_idx(insn.src), regs, insn.is_range())
            }
            Op::Unary => DecodedInsn::new(pick(&UNARY, sub), dst, src, 0),
            Op::Binary => DecodedInsn::new(pick(&BINARY, sub), dst, src, aux_reg),
            Op::BinaryLit => DecodedInsn::new(pick(&BINARY_LIT, sub), dst, aux_reg, 0).with_lit(insn.src as i32 as i64),
            Op::InvokePolymorphic => {
                let regs = match payloads.get(insn.aux as usize) {
                    Some(Payload::InvokePolymorphic { registers, .. }) => register_lists[registers.index()],
                    _ => crate::ir::RegisterList::range(0, 0),
                };
                with_register_list(DecodedInsn::new(O::InvokePolymorphic, regs.len() as u16, regs.first().unwrap_or(0), 0).with_idx(insn.src), regs, insn.is_range())
            }
            Op::InvokeCustom => {
                let regs = register_lists[insn.aux as usize];
                with_register_list(DecodedInsn::new(O::InvokeCustom, regs.len() as u16, regs.first().unwrap_or(0), 0).with_idx(insn.src), regs, insn.is_range())
            }
            Op::ConstMethodHandle => DecodedInsn::new(O::ConstMethodHandle, dst, 0, 0).with_idx(insn.src),
            Op::ConstMethodType => DecodedInsn::new(O::ConstMethodType, dst, 0, 0).with_idx(insn.src),
    }
}

fn with_register_list(decoded: DecodedInsn, regs: crate::ir::RegisterList, range: bool) -> DecodedInsn {
    let count = regs.len().min(u8::MAX as usize) as u8;
    if range {
        decoded.with_range(count, regs.first().unwrap_or(0))
    } else {
        let mut packed = [0u16; 5];
        for (slot, index) in packed.iter_mut().zip(0..regs.len()) {
            *slot = regs.get(index).unwrap_or(0).min(15);
        }
        decoded.with_args(count.min(5), packed)
    }
}

/// Shared dex-operand decode: the dex frontend already extracted
/// va/vb/vc/lit and the reference in `src` while emitting IR, so
/// predecode on that path reads those operands directly instead
/// of decoding the IR instruction a second time. Opcode values
/// are the dex opcode bytes; only the width/literal variants IR
/// normalizes away need folding back. Equality with
/// `decode_ir_insn` is pinned by the dex frontend test stream.
#[inline]
pub(crate) fn decode_dex_insn(op_byte: u8, va: u16, vb: u16, vc: u16, lit: i64, src: u32, regs: crate::ir::RegisterList) -> DecodedInsn {
    use Opcode as O;
    let opcode = match op_byte {
        0x01..=0x03 => O::Move,
        0x04..=0x06 => O::MoveWide,
        0x07..=0x09 => O::MoveObject,
        0x12..=0x15 => O::Const,
        0x16..=0x19 => O::ConstWide,
        0x1b => O::ConstString,
        0x28..=0x2a => O::Goto,
        0xb0..=0xcf => O::from_u8(op_byte - 0x20).unwrap_or(O::Nop),
        0xfa | 0xfb => O::InvokePolymorphic,
        0xfc | 0xfd => O::InvokeCustom,
        0xfe => O::ConstMethodHandle,
        0xff => O::ConstMethodType,
        _ => O::from_u8(op_byte).unwrap_or(O::Nop),
    };
    match op_byte {
        0x24 | 0x25 | 0x6e..=0x72 | 0x74..=0x78 | 0xfa..=0xfd => {
            let range = matches!(op_byte, 0x25 | 0x74..=0x78 | 0xfb | 0xfd);
            with_register_list(DecodedInsn::new(opcode, regs.len() as u16, regs.first().unwrap_or(0), 0).with_idx(src), regs, range)
        }
        0x12..=0x19 => DecodedInsn::new(opcode, va, 0, 0).with_lit(lit),
        0xd0..=0xe2 => DecodedInsn::new(opcode, va, vb, 0).with_lit(lit),
        0x20 | 0x23 | 0x52..=0x5f => DecodedInsn::new(opcode, va, vb, 0).with_idx(src),
        0x1a | 0x1b | 0x1c | 0x1f | 0x22 | 0x26 | 0x2b | 0x2c | 0x60..=0x6d | 0xfe | 0xff => DecodedInsn::new(opcode, va, 0, 0).with_idx(src),
        0x28..=0x2a => DecodedInsn::new(opcode, 0, 0, 0).with_idx(src),
        0x32..=0x37 => DecodedInsn::new(opcode, va, vb, 0).with_idx(src),
        0x38..=0x3d => DecodedInsn::new(opcode, va, 0, 0).with_idx(src),
        0xb0..=0xcf => DecodedInsn::new(opcode, va, va, vb),
        _ => DecodedInsn::new(opcode, va, vb, vc),
    }
}

pub(crate) fn finish_predecode_for(
    decoded: Vec<DecodedInsn>,
    code: &crate::ir::Code,
) -> PredecodedCode {
    finish_predecode(decoded, code)
}

fn finish_predecode(mut decoded: Vec<DecodedInsn>, code: &crate::ir::Code) -> PredecodedCode {
    let registers_size = code.registers;
    // One pass: backward-branch flag, result/add-lit/get fusions,
    // operand clamp, invoke index. Fusion reads of the next
    // instruction see it unclamped, as the separate passes did;
    // the backward flag a fusion copies from its branch is
    // computed from the branch target directly.
    let mut max_reg = 0u32;
    let mut callsite_count = 0usize;
    let mut type_count = 0usize;
    for i in 0..decoded.len() {
        let opcode = decoded[i].opcode;
        if matches!(opcode, Opcode::Goto | Opcode::IfEq | Opcode::IfNe | Opcode::IfLt | Opcode::IfGe | Opcode::IfGt | Opcode::IfLe | Opcode::IfEqz | Opcode::IfNez | Opcode::IfLtz | Opcode::IfGez | Opcode::IfGtz | Opcode::IfLez)
            && (decoded[i].index as usize) <= i {
            decoded[i].result_kind |= 32;
        }
        if i + 1 < decoded.len() {
            let next = decoded[i + 1];
            let next_backward = if (next.index as usize) <= i + 1 { 32 } else { 0 };
            if matches!(opcode, Opcode::InvokeVirtual | Opcode::InvokeSuper | Opcode::InvokeDirect | Opcode::InvokeStatic | Opcode::InvokeInterface | Opcode::InvokeVirtualRange | Opcode::InvokeSuperRange | Opcode::InvokeDirectRange | Opcode::InvokeStaticRange | Opcode::InvokeInterfaceRange | Opcode::FilledNewArray | Opcode::FilledNewArrayRange) {
                decoded[i].result_kind = (decoded[i].result_kind & !3) | match next.opcode {
                    Opcode::MoveResult => 1,
                    Opcode::MoveResultObject => 2,
                    Opcode::MoveResultWide => 3,
                    _ => 0,
                };
                decoded[i].result_reg = next.va;
                decoded[i].vc = 1;
                if matches!(decoded[i].result_kind & 3, 1 | 2) && i + 2 < decoded.len() {
                    let consumer = decoded[i + 2];
                    if consumer.va == next.va {
                        decoded[i].result_kind |= match consumer.opcode {
                            Opcode::IfEqz if consumer.index != u32::MAX => 32,
                            Opcode::IfNez if consumer.index != u32::MAX => 64,
                            Opcode::IfLtz if consumer.index != u32::MAX => 96,
                            Opcode::Return | Opcode::ReturnObject => 128,
                            Opcode::IfGez if consumer.index != u32::MAX => 160,
                            Opcode::IfGtz if consumer.index != u32::MAX => 192,
                            Opcode::IfLez if consumer.index != u32::MAX => 224,
                            _ => 0,
                        };
                    }
                }
            } else if matches!(opcode, Opcode::AddIntLit8 | Opcode::AddIntLit16) && next.va == decoded[i].va && next.index != u32::MAX {
                let fused = match next.opcode {
                    Opcode::IfEq => Some(Opcode::AddLitIfEq),
                    Opcode::IfNe => Some(Opcode::AddLitIfNe),
                    Opcode::IfLt => Some(Opcode::AddLitIfLt),
                    Opcode::IfGe => Some(Opcode::AddLitIfGe),
                    Opcode::IfGt => Some(Opcode::AddLitIfGt),
                    Opcode::IfLe => Some(Opcode::AddLitIfLe),
                    Opcode::IfEqz => Some(Opcode::AddLitIfEqz),
                    Opcode::IfNez => Some(Opcode::AddLitIfNez),
                    Opcode::IfLtz => Some(Opcode::AddLitIfLtz),
                    Opcode::IfGez => Some(Opcode::AddLitIfGez),
                    Opcode::IfGtz => Some(Opcode::AddLitIfGtz),
                    Opcode::IfLez => Some(Opcode::AddLitIfLez),
                    _ => None,
                };
                if let Some(fused) = fused {
                    decoded[i].opcode = fused;
                    decoded[i].index = next.index;
                    decoded[i].vc = next.vb;
                    decoded[i].result_kind |= next_backward;
                }
            } else {
                let is_iget = matches!(opcode, Opcode::Iget | Opcode::IgetObject | Opcode::IgetBoolean | Opcode::IgetByte | Opcode::IgetChar | Opcode::IgetShort);
                let is_sget = matches!(opcode, Opcode::Sget | Opcode::SgetObject | Opcode::SgetBoolean | Opcode::SgetByte | Opcode::SgetChar | Opcode::SgetShort);
                let is_const = opcode == Opcode::Const;
                if (is_iget || is_sget || is_const) && next.va == decoded[i].va {
                    match next.opcode {
                        Opcode::IfEqz | Opcode::IfNez if next.index != u32::MAX && !is_const => {
                            decoded[i].opcode = match (is_iget, next.opcode) {
                                (true, Opcode::IfEqz) => Opcode::IgetIfEqz,
                                (true, _) => Opcode::IgetIfNez,
                                (false, Opcode::IfEqz) => Opcode::SgetIfEqz,
                                (false, _) => Opcode::SgetIfNez,
                            };
                            decoded[i].literal = next.index as i64;
                            decoded[i].result_kind |= next_backward;
                        }
                        Opcode::Return | Opcode::ReturnObject => {
                            decoded[i].opcode = if is_iget { Opcode::IgetReturn } else if is_sget { Opcode::SgetReturn } else { Opcode::ConstReturn };
                        }
                        _ => {}
                    }
                }
            }
        }
        // Guest operands are untrusted: clamp to the declared
        // register count instead of sizing frames from forged
        // operands.
        let insn = &mut decoded[i];
        insn.va = insn.va.min(registers_size);
        insn.vb = insn.vb.min(registers_size);
        insn.vc = insn.vc.min(registers_size);
        insn.result_reg = insn.result_reg.min(registers_size);
        if insn.arg_count > 0 && insn.result_kind & 16 != 0 {
            let start = (insn.literal as u32 & 0xffff).min(registers_size as u32);
            insn.literal = start as i64;
            insn.arg_count = (insn.arg_count as u32).min((registers_size as u32).saturating_sub(start)) as u8;
        } else if insn.arg_count > 0 {
            let mut packed = 0u32;
            for arg in 0..5 {
                let reg = ((insn.literal as u32) >> (4 * arg)) & 0xf;
                packed |= reg.min(registers_size as u32) << (4 * arg);
            }
            insn.literal = packed as i64;
        }
        max_reg = max_reg.max(insn.va as u32).max(insn.vb as u32).max(insn.vc as u32).max(insn.result_reg as u32);
        for arg in 0..insn.arg_count as usize {
            max_reg = max_reg.max(insn.get_arg(arg));
        }
        if matches!(insn.opcode, Opcode::InvokeVirtual | Opcode::InvokeSuper | Opcode::InvokeDirect | Opcode::InvokeStatic | Opcode::InvokeInterface | Opcode::InvokeVirtualRange | Opcode::InvokeSuperRange | Opcode::InvokeDirectRange | Opcode::InvokeStaticRange | Opcode::InvokeInterfaceRange | Opcode::InvokePolymorphic | Opcode::InvokeCustom) {
            insn.vc = i.min(u16::MAX as usize) as u16;
        }
        // Site-only caches: pack each site ordinal into the
        // literal high half, after the argument clamp rewrote
        // the low half. No cap: ordinals are bounded by the
        // instruction count the allocation is sized from.
        if matches!(insn.opcode, Opcode::InvokeVirtual | Opcode::InvokeInterface | Opcode::InvokeVirtualRange | Opcode::InvokeInterfaceRange) {
            insn.literal = (insn.literal as u64 & 0xffff_ffff | (callsite_count as u64) << 32) as i64;
            callsite_count += 1;
        } else if matches!(insn.opcode, Opcode::CheckCast | Opcode::InstanceOf) {
            insn.literal = ((type_count as u64) << 32) as i64;
            type_count += 1;
        }
    }

    // One zeroed allocation, dense plus site-only: see InsnCaches.
    let caches = InsnCaches::new(decoded.len(), callsite_count, type_count);
    PredecodedCode {
        insns: decoded,
        payloads: std::sync::Arc::clone(&code.payloads),
        tries: std::sync::Arc::clone(&code.tries),
        debug: code.debug.clone(),
        caches,
        max_reg: max_reg.min(registers_size as u32),
        tiny_plan: BakedCell::new(),
    }
}
