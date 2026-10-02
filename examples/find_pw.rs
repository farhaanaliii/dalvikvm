use std::fs;
use dalvikvm::dex::DexFile;
fn main() {
    let data = fs::read("/home/hatch/.kosei/toolchain/apksigner.dex").unwrap();
    let dex = DexFile::parse(&data).unwrap();
    for def in &dex.class_defs {
        if let Some(name) = dex.get_type_name(def.class_idx) {
            if name.contains("PasswordRetriever") {
                println!("Class: {}", name);
                for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                    if let Some((_, mname, proto)) = dex.get_method(m.method_idx) {
                        if mname == "getConsoleEncoding" {
                            if let Some(sig) = dex.get_proto_signature(&proto) {
                                println!("  {}{}", mname, sig);
                            }
                        }
                    }
                }
            }
        }
    }
}
