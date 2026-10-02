use std::fs;
use dalvikvm::dex::DexFile;
fn main() {
    let data = fs::read("/tmp/d8zip/classes.dex").unwrap();
    let dex = DexFile::parse(&data).unwrap();
    for def in &dex.class_defs {
        if let Some(name) = dex.get_type_name(def.class_idx) {
            if name == "Lcom/android/tools/r8/internal/SS;" {
                println!("Superclass idx: {}", def.superclass_idx);
                if let Some(sname) = dex.get_type_name(def.superclass_idx) {
                    println!("Superclass: {}", sname);
                }
                print!("Interfaces: ");
                for &iface_idx in &def.interfaces {
                    if let Some(iname) = dex.get_type_name(iface_idx as u32) {
                        print!("{} ", iname);
                    }
                }
                println!();
            }
        }
    }
}
