use std::fs;
use dalvikvm::dex::DexFile;
fn main() {
    let data = fs::read("/home/hatch/.kosei/toolchain/apksigner.dex").unwrap();
    let dex = DexFile::parse(&data).unwrap();
    for def in &dex.class_defs {
        if let Some(name) = dex.get_type_name(def.class_idx) {
            if name == "Lcom/android/apksigner/PasswordRetriever;" {
                for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                    if let Some((_, mname, _)) = dex.get_method(m.method_idx) {
                        if mname == "getConsoleEncoding" {
                            if let Some(code) = &m.code {
                                // Print raw instructions
                                for (i, &u) in code.insns.iter().enumerate().take(30) {
                                    println!("  [{}] {:#06x}", i, u);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
