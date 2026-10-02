use std::fs;
use std::sync::Arc;
use dalvikvm::dex::DexFile;
use dalvikvm::vm::Vm;

fn main() {
    let data = fs::read("/tmp/d8zip/classes.dex").unwrap();
    let dex = DexFile::parse(&data).unwrap();
    let dex_arc = Arc::new(dex);
    
    let mut vm = Vm::new();
    vm.dex_files.push(dex_arc);
    
    let result = vm.find_method(
        "Lcom/android/tools/r8/internal/SS;",
        "iterator",
        Some("()Ljava/util/Iterator;"),
    );
    
    match result {
        Some((_, def, _, _)) => {
            println!("Found! Class def idx: {}", def.class_idx);
        }
        None => {
            println!("NOT FOUND");
        }
    }
}
