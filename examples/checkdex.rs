use std::fs;
use dalvikvm::dex::DexFile;
fn main() {
    for p in ["/tmp/d8test/minimal.dex", "/tmp/d8test/classes.dex"] {
        let data = fs::read(p).unwrap();
        match DexFile::parse(&data) {
            Ok(dex) => println!("{}: OK, {} classes", p, dex.class_defs.len()),
            Err(e) => println!("{}: PARSE FAIL: {}", p, e),
        }
    }
}
