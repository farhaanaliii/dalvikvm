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
    if let Some(def) = dex.find_class("Lcom/android/tools/r8/utils/R0;") {
        for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
            if let Some((_, name, proto)) = dex.get_method(m.method_idx) {
                if name == "a" {
                    if let Some(sig) = dex.get_proto_signature(proto) {
                        if sig.contains("Throwable") {
                            println!("R0.a sig: {}", sig);
                        }
                    }
                }
            }
        }
    }
    // Check O2 exists
    println!("O2 exists: {}", dex.find_class("Lcom/android/tools/r8/utils/O2;").is_some());
}
