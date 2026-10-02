use std::fs;
use dalvikvm::dex::DexFile;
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
    let def = dex.find_class("Lcom/android/tools/r8/dex/B;").expect("B not found");
    for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
        if let Some((_, name, proto)) = dex.get_method(m.method_idx) {
            if name == "h" && dex.get_proto_signature(proto).unwrap_or_default() == "()Lcom/android/tools/r8/graph/B2;" {
                let code = m.code.clone().unwrap();
                let tp = 456usize;
                println!("ident: {:#x}", code.insns[tp]);
                println!("size: {}", code.insns[tp+1]);
                let low = (code.insns[tp+2] as u32 | ((code.insns[tp+3] as u32) << 16)) as i32;
                println!("first_key: {}", low);
                let size = code.insns[tp+1] as usize;
                for i in 0..size {
                    let t = (code.insns[tp+4+i*2] as u32 | ((code.insns[tp+4+i*2+1] as u32) << 16)) as i32;
                    println!("  key {} -> target offset {:+} (pc {})", low + i as i32, t, 34 + t);
                }
            }
        }
    }
}
