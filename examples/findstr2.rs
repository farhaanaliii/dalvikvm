use std::fs;
use dalvikvm::dex::DexFile;
fn main() {
    let raw = fs::read("/home/hatch/.kosei/toolchain/d8.dex").expect("read");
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
    let dex = DexFile::parse(&data).expect("parse");
    // find which methods reference the string "--version"
    let target = "--version";
    for (ci, def) in dex.class_defs.iter().enumerate() {
        let cls = dex.get_type_name(def.class_idx).unwrap_or("?");
        for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
            if let Some(code) = &m.code {
                let mut pc = 0usize;
                let mut found = false;
                while pc < code.insns.len() {
                    match dalvikvm::opcode::decode_insn(&code.insns, pc) {
                        Ok(insn) => {
                            use dalvikvm::opcode::Opcode;
                            if insn.opcode == Opcode::ConstString {
                                if let Some(s) = dex.get_string(insn.index) {
                                    if s == target { found = true; break; }
                                }
                            }
                            pc += insn.length;
                        }
                        Err(_) => break,
                    }
                }
                if found {
                    if let Some((_, name, proto)) = dex.get_method(m.method_idx) {
                        println!("{} {}.{} {:?}", ci, cls, name, dex.get_proto_signature(proto));
                    }
                }
            }
        }
    }
}
