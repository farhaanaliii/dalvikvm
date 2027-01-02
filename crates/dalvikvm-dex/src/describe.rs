//! Human-readable disassembly of one decoded instruction against
//! a parsed dex. Lives with the dex crate because it reads dex
//! tables; the decoded form itself is `dalvikvm_ir::opcode`.

use dalvikvm_ir::clean_class_name;
use dalvikvm_ir::opcode::{DecodedInsn, Opcode};

use crate::DexFile;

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

