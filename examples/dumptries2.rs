use std::fs;
use dalvikvm::dex::DexFile;
fn main() {
    let raw = fs::read("/home/hatch/.kosei/toolchain/ecj.jar").unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&raw)).unwrap();
    let mut buf = Vec::new();
    let mut f = archive.by_name("classes.dex").unwrap();
    std::io::Read::read_to_end(&mut f, &mut buf).unwrap();
    let dex = DexFile::parse(&buf).unwrap();
    let def = dex.find_class("Lorg/eclipse/jdt/internal/compiler/parser/Parser;").unwrap();
    for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
        if let Some((_, name, proto)) = dex.get_method(m.method_idx) {
            let sig = dex.get_proto_signature(proto).unwrap_or_default();
            if name == "readTable" && sig == "(Ljava/lang/String;)[C" {
                if let Some(code) = &m.code {
                    for t in &code.tries {
                        println!("try start={} count={} handler_off={}", t.start_addr, t.insn_count, t.handler_off);
                    }
                    for h in &code.handlers {
                        println!("handler off={} catch_all={:?} pairs={:?}", h.offset, h.catch_all_addr, h.pairs.iter().map(|(ti,addr)| {
                            (dex.get_type_name(*ti).unwrap_or("?"), *addr)
                        }).collect::<Vec<_>>());
                    }
                }
            }
        }
    }
}
