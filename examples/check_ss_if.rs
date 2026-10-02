use std::fs;
use dalvikvm::dex::DexFile;
fn main() {
    let data = fs::read("/tmp/d8zip/classes.dex").unwrap();
    let dex = DexFile::parse(&data).unwrap();
    for def in &dex.class_defs {
        if let Some(name) = dex.get_type_name(def.class_idx) {
            if name == "Lcom/android/tools/r8/internal/SS;" {
                println!("Superclass: {:?}", dex.get_type_name(def.superclass_idx));
                println!("Interfaces: {:?}", def.interfaces);
                if !def.interfaces.is_empty() {
                    println!("  (has interfaces)");
                }
            }
        }
    }
}
