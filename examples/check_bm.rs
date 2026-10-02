use std::fs;
use dalvikvm::dex::DexFile;
fn main() {
    let data = fs::read("/tmp/d8zip/classes.dex").unwrap();
    let dex = DexFile::parse(&data).unwrap();
    for def in &dex.class_defs {
        if let Some(name) = dex.get_type_name(def.class_idx) {
            if name == "Lcom/android/tools/r8/internal/bm;" {
                if let Some(sname) = dex.get_type_name(def.superclass_idx) {
                    println!("bm superclass: {}", sname);
                }
                print!("bm interfaces: ");
                for &iface_idx in &def.interfaces {
                    if let Some(iname) = dex.get_type_name(iface_idx as u32) {
                        print!("{} ", iname);
                    }
                }
                println!();
                // Check for iterator method
                for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                    if let Some((_, mname, _)) = dex.get_method(m.method_idx) {
                        if mname == "iterator" {
                            println!("  has iterator method!");
                        }
                    }
                }
            }
        }
    }
}
