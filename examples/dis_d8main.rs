use std::fs;
use dalvikvm::dex::DexFile;
fn main() {
    let data = fs::read("/home/hatch/.kosei/toolchain/d8.dex").unwrap();
    let dex = DexFile::parse(&data).unwrap();
    for def in &dex.class_defs {
        if let Some(name) = dex.get_type_name(def.class_idx) {
            if name == "Lcom/android/tools/r8/D8;" {
                println!("class {}", name);
                for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                    if let Some((_, mname, proto)) = dex.get_method(m.method_idx) {
                        if mname == "main" {
                            if let Some(sig) = dex.get_proto_signature(&proto) {
                                println!("  method main{} code_units={}", sig, m.code.as_ref().map(|c| c.insns.len()).unwrap_or(0));
                            }
                            if let Some(code) = &m.code {
                                for (i, &u) in code.insns.iter().enumerate() {
                                    println!("    [{}] {:#06x}", i, u);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
