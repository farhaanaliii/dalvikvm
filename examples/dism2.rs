use std::fs;
use dalvikvm::dex::DexFile;
use dalvikvm::opcode::{decode_insn, describe_insn};
fn main() {
    let raw = fs::read("/home/hatch/.kosei/toolchain/d8.dex").unwrap();
    let data: Vec<u8> = if raw.starts_with(b"PK\x03\x04") {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&raw)).unwrap();
        let mut names: Vec<String> = (0..archive.len())
            .filter_map(|i| archive.by_index(i).ok().map(|f| f.name().to_string()))
            .filter(|n| n.ends_with(".dex")).collect();
        names.sort();
        let mut f = archive.by_name(&names[0]).unwrap();
        let mut buf = Vec::new();
        std::io::Read::read_to_end(&mut f, &mut buf).unwrap();
        buf
    } else { raw };
    let dex = DexFile::parse(&data).unwrap();
    let target_class = std::env::args().nth(1).unwrap();
    let target_method = std::env::args().nth(2).unwrap();
    let pc_lo: usize = std::env::args().nth(3).unwrap().parse().unwrap();
    let pc_hi: usize = std::env::args().nth(4).unwrap().parse().unwrap();
    let def = dex.find_class(&target_class).expect("class not found");
    for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
        if let Some((_, name, proto)) = dex.get_method(m.method_idx) {
            if name == target_method {
                let sig = dex.get_proto_signature(proto).unwrap_or_default();
                println!("{}.{}{} code len: {}", target_class, name, sig, m.code.as_ref().map(|c| c.insns.len()).unwrap_or(0));
                if let Some(code) = m.code.clone() {
                    let mut pc = pc_lo;
                    while pc <= pc_hi && pc < code.insns.len() {
                        match decode_insn(&code.insns, pc) {
                            Ok(insn) => {
                                let next = pc + insn.length;
                                println!("  pc {:3}: {}", pc, describe_insn(&dex, &insn));
                                pc = next;
                            }
                            Err(e) => { println!("  pc {}: decode err {}", pc, e); break; }
                        }
                    }
                }
            }
        }
    }
}
