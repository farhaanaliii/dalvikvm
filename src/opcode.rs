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
        MoveFrom16 = 0x02,
        Move16 = 0x03,
        MoveWide = 0x04,
        MoveWideFrom16 = 0x05,
        MoveWide16 = 0x06,
        MoveObject = 0x07,
        MoveObjectFrom16 = 0x08,
        MoveObject16 = 0x09,

        MoveResult = 0x0a,
        MoveResultWide = 0x0b,
        MoveResultObject = 0x0c,
        MoveException = 0x0d,

        ReturnVoid = 0x0e,
        Return = 0x0f,
        ReturnWide = 0x10,
        ReturnObject = 0x11,

        Const4 = 0x12,
        Const16 = 0x13,
        Const = 0x14,
        ConstHigh16 = 0x15,
        ConstWide16 = 0x16,
        ConstWide32 = 0x17,
        ConstWide = 0x18,
        ConstWideHigh16 = 0x19,
        ConstString = 0x1a,
        ConstStringJumbo = 0x1b,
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
        Goto16 = 0x29,
        Goto32 = 0x2a,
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

        AddInt2Addr = 0xb0,
        SubInt2Addr = 0xb1,
        MulInt2Addr = 0xb2,
        DivInt2Addr = 0xb3,
        RemInt2Addr = 0xb4,
        AndInt2Addr = 0xb5,
        OrInt2Addr = 0xb6,
        XorInt2Addr = 0xb7,
        ShlInt2Addr = 0xb8,
        ShrInt2Addr = 0xb9,
        UshrInt2Addr = 0xba,
        AddLong2Addr = 0xbb,
        SubLong2Addr = 0xbc,
        MulLong2Addr = 0xbd,
        DivLong2Addr = 0xbe,
        RemLong2Addr = 0xbf,
        AndLong2Addr = 0xc0,
        OrLong2Addr = 0xc1,
        XorLong2Addr = 0xc2,
        ShlLong2Addr = 0xc3,
        ShrLong2Addr = 0xc4,
        UshrLong2Addr = 0xc5,
        AddFloat2Addr = 0xc6,
        SubFloat2Addr = 0xc7,
        MulFloat2Addr = 0xc8,
        DivFloat2Addr = 0xc9,
        RemFloat2Addr = 0xca,
        AddDouble2Addr = 0xcb,
        SubDouble2Addr = 0xcc,
        MulDouble2Addr = 0xcd,
        DivDouble2Addr = 0xce,
        RemDouble2Addr = 0xcf,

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
    }
}

#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct DecodedInsn {
    pub opcode: Opcode,
    pub length: u8,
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
    pub fn new(opcode: Opcode, length: usize, va: u16, vb: u16, vc: u16) -> Self {
        Self {
            literal: 0,
            va,
            vb,
            vc,
            index: 0,
            result_reg: 0,
            opcode,
            length: length as u8,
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

pub fn decode_insn(insns: &[u16], pc: usize) -> Result<DecodedInsn, String> {
    if pc >= insns.len() {
        return Err("PC out of bounds".to_string());
    }

    let unit0 = insns[pc];
    let op_byte = (unit0 & 0xff) as u8;
    let opcode = Opcode::from_u8(op_byte)
        .ok_or_else(|| format!("Unknown opcode: 0x{:02x} at pc {}", op_byte, pc))?;

    let aa = (unit0 >> 8) & 0xff;
    let a = (unit0 >> 8) & 0x0f;
    let b = (unit0 >> 12) & 0x0f;

    match opcode {
        Opcode::Nop => Ok(DecodedInsn::new(opcode, 1, 0, 0, 0)),

        Opcode::Move
        | Opcode::MoveWide
        | Opcode::MoveObject
        | Opcode::ArrayLength
        | Opcode::NegInt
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
        | Opcode::IntToShort
        | Opcode::AddInt2Addr
        | Opcode::SubInt2Addr
        | Opcode::MulInt2Addr
        | Opcode::DivInt2Addr
        | Opcode::RemInt2Addr
        | Opcode::AndInt2Addr
        | Opcode::OrInt2Addr
        | Opcode::XorInt2Addr
        | Opcode::ShlInt2Addr
        | Opcode::ShrInt2Addr
        | Opcode::UshrInt2Addr
        | Opcode::AddLong2Addr
        | Opcode::SubLong2Addr
        | Opcode::MulLong2Addr
        | Opcode::DivLong2Addr
        | Opcode::RemLong2Addr
        | Opcode::AndLong2Addr
        | Opcode::OrLong2Addr
        | Opcode::XorLong2Addr
        | Opcode::ShlLong2Addr
        | Opcode::ShrLong2Addr
        | Opcode::UshrLong2Addr
        | Opcode::AddFloat2Addr
        | Opcode::SubFloat2Addr
        | Opcode::MulFloat2Addr
        | Opcode::DivFloat2Addr
        | Opcode::RemFloat2Addr
        | Opcode::AddDouble2Addr
        | Opcode::SubDouble2Addr
        | Opcode::MulDouble2Addr
        | Opcode::DivDouble2Addr
        | Opcode::RemDouble2Addr => Ok(DecodedInsn::new(opcode, 1, a, b, 0)),

        Opcode::MoveFrom16
        | Opcode::MoveWideFrom16
        | Opcode::MoveObjectFrom16 => {
            let unit1 = insns.get(pc + 1).ok_or("Incomplete instruction")?;
            Ok(DecodedInsn::new(opcode, 2, aa, *unit1, 0))
        }

        Opcode::Move16 | Opcode::MoveWide16 | Opcode::MoveObject16 => {
            let unit1 = insns.get(pc + 1).ok_or("Incomplete instruction")?;
            let unit2 = insns.get(pc + 2).ok_or("Incomplete instruction")?;
            Ok(DecodedInsn::new(opcode, 3, *unit1, *unit2, 0))
        }

        Opcode::MoveResult
        | Opcode::MoveResultWide
        | Opcode::MoveResultObject
        | Opcode::MoveException
        | Opcode::Return
        | Opcode::ReturnWide
        | Opcode::ReturnObject
        | Opcode::MonitorEnter
        | Opcode::MonitorExit
        | Opcode::Throw => Ok(DecodedInsn::new(opcode, 1, aa, 0, 0)),

        Opcode::ReturnVoid => Ok(DecodedInsn::new(opcode, 1, 0, 0, 0)),

        Opcode::Const4 => {
            let mut lit = b as i32;
            if (lit & 0x8) != 0 {
                lit |= !0xf;
            }
            Ok(DecodedInsn::new(opcode, 1, a, 0, 0).with_lit(lit as i64))
        }

        Opcode::Const16 | Opcode::ConstWide16 => {
            let unit1 = insns.get(pc + 1).ok_or("Incomplete instruction")?;
            let lit = (*unit1 as i16) as i64;
            Ok(DecodedInsn::new(opcode, 2, aa, 0, 0).with_lit(lit))
        }

        Opcode::Const | Opcode::ConstWide32 => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as u32;
            let unit2 = *insns.get(pc + 2).ok_or("Incomplete instruction")? as u32;
            let lit = (unit1 | (unit2 << 16)) as i32 as i64;
            Ok(DecodedInsn::new(opcode, 3, aa, 0, 0).with_lit(lit))
        }

        Opcode::ConstHigh16 => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as u32;
            let lit = (unit1 << 16) as i32 as i64;
            Ok(DecodedInsn::new(opcode, 2, aa, 0, 0).with_lit(lit))
        }

        Opcode::ConstWide => {
            let u1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as u64;
            let u2 = *insns.get(pc + 2).ok_or("Incomplete instruction")? as u64;
            let u3 = *insns.get(pc + 3).ok_or("Incomplete instruction")? as u64;
            let u4 = *insns.get(pc + 4).ok_or("Incomplete instruction")? as u64;
            let lit = (u1 | (u2 << 16) | (u3 << 32) | (u4 << 48)) as i64;
            Ok(DecodedInsn::new(opcode, 5, aa, 0, 0).with_lit(lit))
        }

        Opcode::ConstWideHigh16 => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as u64;
            let lit = (unit1 << 48) as i64;
            Ok(DecodedInsn::new(opcode, 2, aa, 0, 0).with_lit(lit))
        }

        Opcode::ConstString
        | Opcode::ConstClass
        | Opcode::CheckCast
        | Opcode::NewInstance
        | Opcode::Sget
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
        | Opcode::SputShort => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as u32;
            Ok(DecodedInsn::new(opcode, 2, aa, 0, 0).with_idx(unit1))
        }

        Opcode::ConstStringJumbo => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as u32;
            let unit2 = *insns.get(pc + 2).ok_or("Incomplete instruction")? as u32;
            let index = unit1 | (unit2 << 16);
            Ok(DecodedInsn::new(opcode, 3, aa, 0, 0).with_idx(index))
        }

        Opcode::InstanceOf
        | Opcode::NewArray
        | Opcode::Iget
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
        | Opcode::IputShort => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as u32;
            Ok(DecodedInsn::new(opcode, 2, a, b, 0).with_idx(unit1))
        }

        Opcode::Goto => {
            let offset = (aa as u8 as i8) as i64;
            Ok(DecodedInsn::new(opcode, 1, 0, 0, 0).with_lit(offset))
        }

        Opcode::Goto16 => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as i16;
            Ok(DecodedInsn::new(opcode, 2, 0, 0, 0).with_lit(unit1 as i64))
        }

        Opcode::Goto32 => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as u32;
            let unit2 = *insns.get(pc + 2).ok_or("Incomplete instruction")? as u32;
            let offset = (unit1 | (unit2 << 16)) as i32 as i64;
            Ok(DecodedInsn::new(opcode, 3, 0, 0, 0).with_lit(offset))
        }

        Opcode::PackedSwitch
        | Opcode::SparseSwitch
        | Opcode::FillArrayData => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as u32;
            let unit2 = *insns.get(pc + 2).ok_or("Incomplete instruction")? as u32;
            let offset = (unit1 | (unit2 << 16)) as i32 as i64;
            Ok(DecodedInsn::new(opcode, 3, aa, 0, 0).with_lit(offset))
        }

        Opcode::IfEq
        | Opcode::IfNe
        | Opcode::IfLt
        | Opcode::IfGe
        | Opcode::IfGt
        | Opcode::IfLe => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as i16;
            Ok(DecodedInsn::new(opcode, 2, a, b, 0).with_lit(unit1 as i64))
        }

        Opcode::IfEqz
        | Opcode::IfNez
        | Opcode::IfLtz
        | Opcode::IfGez
        | Opcode::IfGtz
        | Opcode::IfLez => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as i16;
            Ok(DecodedInsn::new(opcode, 2, aa, 0, 0).with_lit(unit1 as i64))
        }

        Opcode::CmplFloat
        | Opcode::CmpgFloat
        | Opcode::CmplDouble
        | Opcode::CmpgDouble
        | Opcode::CmpLong
        | Opcode::Aget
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
        | Opcode::AputShort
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
        | Opcode::RemDouble => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")?;
            let vb = unit1 & 0xff;
            let vc = (unit1 >> 8) & 0xff;
            Ok(DecodedInsn::new(opcode, 2, aa, vb, vc))
        }

        Opcode::AddIntLit16
        | Opcode::RsubInt
        | Opcode::MulIntLit16
        | Opcode::DivIntLit16
        | Opcode::RemIntLit16
        | Opcode::AndIntLit16
        | Opcode::OrIntLit16
        | Opcode::XorIntLit16 => {
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")? as i16;
            Ok(DecodedInsn::new(opcode, 2, a, b, 0).with_lit(unit1 as i64))
        }

        Opcode::AddIntLit8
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
            let unit1 = *insns.get(pc + 1).ok_or("Incomplete instruction")?;
            let vb = unit1 & 0xff;
            let lit = ((unit1 >> 8) as u8 as i8) as i64;
            Ok(DecodedInsn::new(opcode, 2, aa, vb, 0).with_lit(lit))
        }

        Opcode::InvokeVirtual
        | Opcode::InvokeSuper
        | Opcode::InvokeDirect
        | Opcode::InvokeStatic
        | Opcode::InvokeInterface
        | Opcode::FilledNewArray => {
            let meth_idx = *insns.get(pc + 1).ok_or("Incomplete instruction")? as u32;
            let unit2 = *insns.get(pc + 2).ok_or("Incomplete instruction")?;
            let count = ((unit0 >> 12) & 0x0f) as u8;

            let c = unit2 & 0x0f;
            let d = (unit2 >> 4) & 0x0f;
            let e = (unit2 >> 8) & 0x0f;
            let f = (unit2 >> 12) & 0x0f;
            let g = a;

            Ok(DecodedInsn::new(opcode, 3, count as u16, 0, 0)
                .with_idx(meth_idx)
                .with_args(count, [c, d, e, f, g]))
        }

        Opcode::InvokeVirtualRange
        | Opcode::InvokeSuperRange
        | Opcode::InvokeDirectRange
        | Opcode::InvokeStaticRange
        | Opcode::InvokeInterfaceRange
        | Opcode::FilledNewArrayRange => {
            let meth_idx = *insns.get(pc + 1).ok_or("Incomplete instruction")? as u32;
            let start_reg = *insns.get(pc + 2).ok_or("Incomplete instruction")?;
            let count = aa as u8;

            Ok(DecodedInsn::new(opcode, 3, count as u16, start_reg, 0)
                .with_idx(meth_idx)
                .with_range(count, start_reg))
        }

        _ => Err("fused opcode has no dex encoding".to_string()),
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

        Opcode::ConstString | Opcode::ConstStringJumbo => {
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

        Opcode::Const4 | Opcode::Const16 | Opcode::Const | Opcode::ConstHigh16 => {
            format!("v{}, #{}", insn.va, insn.literal)
        }
        Opcode::ConstWide16
        | Opcode::ConstWide32
        | Opcode::ConstWide
        | Opcode::ConstWideHigh16 => format!("v{}, #{}", insn.va, insn.literal),

        Opcode::Move
        | Opcode::MoveFrom16
        | Opcode::Move16
        | Opcode::MoveWide
        | Opcode::MoveWideFrom16
        | Opcode::MoveWide16
        | Opcode::MoveObject
        | Opcode::MoveObjectFrom16
        | Opcode::MoveObject16 => format!("v{}, v{}", insn.va, insn.vb),

        Opcode::MoveResult | Opcode::MoveResultWide | Opcode::MoveResultObject | Opcode::MoveException => {
            format!("v{}", insn.va)
        }

        Opcode::Return | Opcode::ReturnWide | Opcode::ReturnObject => format!("v{}", insn.va),
        Opcode::ReturnVoid | Opcode::Nop => String::new(),

        Opcode::MonitorEnter | Opcode::MonitorExit | Opcode::Throw => {
            format!("v{}", insn.va)
        }

        Opcode::ArrayLength => format!("v{}, v{}", insn.va, insn.vb),

        Opcode::Goto | Opcode::Goto16 | Opcode::Goto32 => format!("{:+}", insn.literal),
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

        Opcode::AddInt2Addr
        | Opcode::SubInt2Addr
        | Opcode::MulInt2Addr
        | Opcode::DivInt2Addr
        | Opcode::RemInt2Addr
        | Opcode::AndInt2Addr
        | Opcode::OrInt2Addr
        | Opcode::XorInt2Addr
        | Opcode::ShlInt2Addr
        | Opcode::ShrInt2Addr
        | Opcode::UshrInt2Addr
        | Opcode::AddLong2Addr
        | Opcode::SubLong2Addr
        | Opcode::MulLong2Addr
        | Opcode::DivLong2Addr
        | Opcode::RemLong2Addr
        | Opcode::AndLong2Addr
        | Opcode::OrLong2Addr
        | Opcode::XorLong2Addr
        | Opcode::ShlLong2Addr
        | Opcode::ShrLong2Addr
        | Opcode::UshrLong2Addr
        | Opcode::AddFloat2Addr
        | Opcode::SubFloat2Addr
        | Opcode::MulFloat2Addr
        | Opcode::DivFloat2Addr
        | Opcode::RemFloat2Addr
        | Opcode::AddDouble2Addr
        | Opcode::SubDouble2Addr
        | Opcode::MulDouble2Addr
        | Opcode::DivDouble2Addr
        | Opcode::RemDouble2Addr => format!("v{}, v{}", insn.va, insn.vb),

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
    fn new() -> Self {
        Self {
            keys: std::array::from_fn(|_| std::sync::atomic::AtomicU64::new(0)),
            entries: [
                std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
                std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
                std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
                std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
            ],
        }
    }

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
    fn new() -> Self {
        Self { entries: std::array::from_fn(|_| (std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicU64::new(0), std::sync::atomic::AtomicBool::new(false))) }
    }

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

#[derive(Debug)]
pub struct PredecodedCode {
    pub insns: Vec<DecodedInsn>,
    pub pc_to_idx: Vec<u32>,

    pub static_targets: Box<[BakedCell<StaticEntry>]>,
    pub mono_targets: Box<[BakedCell<CallsiteEntry>]>,
    pub callsite_caches: Box<[CallsiteCache]>,
    pub type_caches: Box<[TypeCache]>,
    pub alloc_caches: Box<[BakedCell<AllocEntry>]>,
    pub field_slots: Box<[FieldSlotCell]>,

    pub insn_pcs: Box<[u32]>,
    pub max_reg: u32,
    pub tiny_plan: BakedCell<TinyPlan>,
}

pub fn predecode_code(insns: &[u16], registers_size: u16) -> PredecodedCode {
    let mut decoded: Vec<DecodedInsn> = Vec::new();
    let mut pc_to_idx = vec![u32::MAX; insns.len()];
    let mut insn_pcs: Vec<u32> = Vec::new();
    let mut pc = 0usize;
    while pc < insns.len() {
        match decode_insn(insns, pc) {
            Ok(insn) => {
                let len = insn.length as usize;
                if matches!(insn.opcode, Opcode::Nop)
                    && !decoded.is_empty()
                    && decoded.last().unwrap().length as usize + len <= u8::MAX as usize
                {
                    pc_to_idx[pc] = decoded.len() as u32;
                    decoded.last_mut().unwrap().length += insn.length;
                } else {
                    pc_to_idx[pc] = decoded.len() as u32;
                    insn_pcs.push(pc as u32);
                    decoded.push(insn);
                }

                pc += len.max(1);
            }

            Err(_) => break,
        }
    }
    for (i, insn) in decoded.iter_mut().enumerate() {
        if matches!(insn.opcode, Opcode::Goto | Opcode::Goto16 | Opcode::Goto32 | Opcode::IfEq | Opcode::IfNe | Opcode::IfLt | Opcode::IfGe | Opcode::IfGt | Opcode::IfLe | Opcode::IfEqz | Opcode::IfNez | Opcode::IfLtz | Opcode::IfGez | Opcode::IfGtz | Opcode::IfLez) {
            let cur_pc = insn_pcs[i] as usize;
            let target_pc = (cur_pc as i64 + insn.literal) as usize;
            insn.index = if target_pc < pc_to_idx.len() {
                pc_to_idx[target_pc]
            } else {
                u32::MAX
            };
            if (insn.index as usize) <= i {
                insn.result_kind |= 32;
            }
        }
    }

    for i in 0..decoded.len().saturating_sub(1) {
        let produces_result = matches!(
            decoded[i].opcode,
            Opcode::InvokeVirtual
                | Opcode::InvokeSuper
                | Opcode::InvokeDirect
                | Opcode::InvokeStatic
                | Opcode::InvokeInterface
                | Opcode::InvokeVirtualRange
                | Opcode::InvokeSuperRange
                | Opcode::InvokeDirectRange
                | Opcode::InvokeStaticRange
                | Opcode::InvokeInterfaceRange
                | Opcode::FilledNewArray
                | Opcode::FilledNewArrayRange
        );

        if produces_result {
            let next = decoded[i + 1];
            decoded[i].result_kind = (decoded[i].result_kind & !3) | match next.opcode {
                Opcode::MoveResult => 1,
                Opcode::MoveResultObject => 2,
                Opcode::MoveResultWide => 3,
                _ => 0,
            };

            decoded[i].result_reg = next.va;
            decoded[i].vc = next.length as u16;
            if matches!(decoded[i].result_kind & 3, 1 | 2)
                && i + 2 < decoded.len() {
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
        }
    }

    for i in 0..decoded.len().saturating_sub(1) {
        if !matches!(decoded[i].opcode, Opcode::AddIntLit8 | Opcode::AddIntLit16) {
            continue;
        }

        let next = decoded[i + 1];
        if next.va != decoded[i].va || next.index == u32::MAX {
            continue;
        }

        let fused = match next.opcode {
            Opcode::IfEq => Opcode::AddLitIfEq,
            Opcode::IfNe => Opcode::AddLitIfNe,
            Opcode::IfLt => Opcode::AddLitIfLt,
            Opcode::IfGe => Opcode::AddLitIfGe,
            Opcode::IfGt => Opcode::AddLitIfGt,
            Opcode::IfLe => Opcode::AddLitIfLe,

            Opcode::IfEqz => Opcode::AddLitIfEqz,
            Opcode::IfNez => Opcode::AddLitIfNez,
            Opcode::IfLtz => Opcode::AddLitIfLtz,
            Opcode::IfGez => Opcode::AddLitIfGez,
            Opcode::IfGtz => Opcode::AddLitIfGtz,
            Opcode::IfLez => Opcode::AddLitIfLez,

            _ => continue,
        };
        decoded[i].opcode = fused;
        decoded[i].index = next.index;
        decoded[i].vc = next.vb;
        decoded[i].result_kind |= next.result_kind & 32;
    }

    for i in 0..decoded.len().saturating_sub(1) {
        let is_iget = matches!(decoded[i].opcode, Opcode::Iget | Opcode::IgetObject | Opcode::IgetBoolean | Opcode::IgetByte | Opcode::IgetChar | Opcode::IgetShort);
        let is_sget = matches!(decoded[i].opcode, Opcode::Sget | Opcode::SgetObject | Opcode::SgetBoolean | Opcode::SgetByte | Opcode::SgetChar | Opcode::SgetShort);
        let is_const = matches!(decoded[i].opcode, Opcode::Const4 | Opcode::Const16 | Opcode::Const | Opcode::ConstHigh16);
        if !is_iget && !is_sget && !is_const {
            continue;
        }

        let next = decoded[i + 1];
        if next.va != decoded[i].va {
            continue;
        }

        match next.opcode {
            Opcode::IfEqz | Opcode::IfNez if next.index != u32::MAX && !is_const => {
                decoded[i].opcode = match (is_iget, next.opcode) {
                    (true, Opcode::IfEqz) => Opcode::IgetIfEqz,
                    (true, _) => Opcode::IgetIfNez,
                    (false, Opcode::IfEqz) => Opcode::SgetIfEqz,
                    (false, _) => Opcode::SgetIfNez,
                };
                decoded[i].literal = next.index as i64;
                decoded[i].result_kind |= next.result_kind & 32;
            }

            Opcode::Return | Opcode::ReturnObject => {
                decoded[i].opcode = if is_iget {
                    Opcode::IgetReturn
                } else if is_sget {
                    Opcode::SgetReturn
                } else {
                    Opcode::ConstReturn
                };
            }

            _ => {}
        }
    }

    // Payload data after the code decodes as fake instructions with huge
    // register operands. Real operands stay below registers_size, so clamp
    // there instead of sizing frames from payload words.
    let mut max_reg = 0u32;
    for insn in &mut decoded {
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
            for i in 0..5 {
                let reg = ((insn.literal as u32) >> (4 * i)) & 0xf;
                packed |= reg.min(registers_size as u32) << (4 * i);
            }
            insn.literal = packed as i64;
        }

        max_reg = max_reg.max(insn.va as u32).max(insn.vb as u32).max(insn.vc as u32).max(insn.result_reg as u32);
        for i in 0..insn.arg_count as usize {
            max_reg = max_reg.max(insn.get_arg(i));
        }
    }

    for (i, insn) in decoded.iter_mut().enumerate() {
        if matches!(insn.opcode, Opcode::InvokeVirtual | Opcode::InvokeSuper | Opcode::InvokeDirect | Opcode::InvokeStatic | Opcode::InvokeInterface | Opcode::InvokeVirtualRange | Opcode::InvokeSuperRange | Opcode::InvokeDirectRange | Opcode::InvokeStaticRange | Opcode::InvokeInterfaceRange) {
            insn.vc = if insn_pcs[i] < u16::MAX as u32 { insn_pcs[i] as u16 } else { u16::MAX };
        }
    }

    let count = decoded.len();
    let static_targets = (0..count).map(|_| BakedCell::new()).collect();
    let mono_targets = (0..count).map(|_| BakedCell::new()).collect();
    let callsite_caches = (0..count).map(|_| CallsiteCache::new()).collect();
    let type_caches = (0..count).map(|_| TypeCache::new()).collect();
    let alloc_caches = (0..count).map(|_| BakedCell::new()).collect();
    let field_slots = (0..count).map(|_| FieldSlotCell::new()).collect();
    PredecodedCode {
        insns: decoded,
        pc_to_idx,
        static_targets,
        mono_targets,
        callsite_caches,
        type_caches,
        alloc_caches,
        field_slots,
        insn_pcs: insn_pcs.into_boxed_slice(),
        max_reg: max_reg.min(registers_size as u32),
        tiny_plan: BakedCell::new(),
    }
}
