use std::fs;
use dalvikvm::dex::DexFile;
use dalvikvm::opcode::decode_insn;

fn main() {
    let target_class = std::env::args().nth(1).expect("usage: disasm <class-desc> [dex-file]");
    let dex_path = std::env::args().nth(2).unwrap_or_else(|| "/home/hatch/.kosei/toolchain/d8.dex".to_string());
    let raw = fs::read(&dex_path).expect("read dex");
    let data: Vec<u8> = if raw.starts_with(b"PK\x03\x04") {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&raw)).expect("open zip");
        let mut names: Vec<String> = (0..archive.len())
            .filter_map(|i| archive.by_index(i).ok().map(|f| f.name().to_string()))
            .filter(|n| n.ends_with(".dex"))
            .collect();
        names.sort();
        let name = names.into_iter().next().expect("no dex in zip");
        let mut f = archive.by_name(&name).expect("dex entry");
        let mut buf = Vec::new();
        std::io::Read::read_to_end(&mut f, &mut buf).expect("read dex entry");
        buf
    } else {
        raw
    };
    let dex = DexFile::parse(&data).expect("parse dex");
    let def = dex.find_class(&target_class).expect("class not found");
    println!("class {} super_idx={}", target_class, def.superclass_idx);
    if let Some(n) = dex.get_type_name(def.superclass_idx) {
        println!("  super: {}", n);
    }
    for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
        if let Some((cls, name, proto)) = dex.get_method(m.method_idx) {
            let sig = dex.get_proto_signature(proto).unwrap_or_default();
            println!("method {}.{}{} code={}", cls, name, sig, m.code.is_some());
            if let Some(code) = &m.code {
                let mut pc = 0usize;
                while pc < code.insns.len() {
                    match decode_insn(&code.insns, pc) {
                        Ok(insn) => {
                            let extra = describe(&dex, &insn);
                            println!("  pc {}: {:?} va={} vb={} vc={} args={:?} lit={} idx={} {}",
                                pc, insn.opcode, insn.va, insn.vb, insn.vc, insn.arg_list(), insn.literal, insn.index, extra);
                            pc += insn.length;
                        }
                        Err(e) => { println!("  pc {}: decode error {}", pc, e); break; }
                    }
                }
            }
        }
    }
}

fn describe(dex: &DexFile, insn: &dalvikvm::opcode::DecodedInsn) -> String {
    use dalvikvm::opcode::Opcode;
    match insn.opcode {
        Opcode::SgetObject | Opcode::Sget | Opcode::SgetWide | Opcode::SgetBoolean
        | Opcode::SgetByte | Opcode::SgetChar | Opcode::SgetShort
        | Opcode::SputObject | Opcode::Sput | Opcode::SputWide | Opcode::SputBoolean
        | Opcode::SputByte | Opcode::SputChar | Opcode::SputShort
        | Opcode::IgetObject | Opcode::Iget | Opcode::IputObject | Opcode::Iput => {
            match dex.get_field(insn.index) {
                Some((c, t, n)) => format!("field {}.{}:{}", c, n, t),
                None => format!("field#{}", insn.index),
            }
        }
        Opcode::InvokeStatic | Opcode::InvokeVirtual | Opcode::InvokeDirect
        | Opcode::InvokeSuper | Opcode::InvokeInterface
        | Opcode::InvokeStaticRange | Opcode::InvokeVirtualRange | Opcode::InvokeDirectRange
        | Opcode::InvokeSuperRange | Opcode::InvokeInterfaceRange => {
            match dex.get_method(insn.index) {
                Some((c, n, p)) => format!("method {}.{}{:?}", c, n, dex.get_proto_signature(p)),
                None => format!("method#{}", insn.index),
            }
        }
        Opcode::NewInstance | Opcode::CheckCast | Opcode::NewArray => {
            match dex.get_type_name(insn.index) {
                Some(t) => format!("type {}", t),
                None => format!("type#{}", insn.index),
            }
        }
        Opcode::ConstString => {
            match dex.get_string(insn.index) {
                Some(s) => format!("string {:?}", s),
                None => format!("string#{}", insn.index),
            }
        }
        _ => String::new(),
    }
}
