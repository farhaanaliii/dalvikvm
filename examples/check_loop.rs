use std::fs;
use dalvikvm::dex::DexFile;
fn main() {
    let data = fs::read("/home/hatch/workspace/android/opt-bench/loop.dex").unwrap();
    let dex = DexFile::parse(&data).unwrap();
    println!("Classes: {}", dex.class_defs.len());
    for def in &dex.class_defs {
        if let Some(name) = dex.get_type_name(def.class_idx) {
            println!("  {}", name);
        }
    }
}
