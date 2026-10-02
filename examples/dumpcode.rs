use std::fs;
use dalvikvm::dex::DexFile;
fn main() {
    let data = fs::read("/home/hatch/workspace/android/opt-bench/loop.dex").unwrap();
    let dex = DexFile::parse(&data).unwrap();
    for def in &dex.class_defs {
        if let Some(name) = dex.get_type_name(def.class_idx) {
            println!("class {}", name);
            for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                if let Some((_, mname, _)) = dex.get_method(m.method_idx) {
                    if let Some(code) = &m.code {
                        println!("  method {} code_units={}", mname, code.insns.len());
                        for (i, &u) in code.insns.iter().enumerate().take(20) {
                            println!("    [{}] {:#06x}", i, u);
                        }
                    }
                }
            }
        }
    }
}
