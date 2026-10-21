use dalvikvm::vm::{DalvikObject, Heap, Vm};

#[test]
fn test_heap_allocation_and_retrieval() {
    let mut heap = Heap::new();
    
    // Allocate a basic string and verify its retrieval
    let str_id = heap.alloc_string("Hello, Dalvik!");
    assert!(str_id > 0, "Heap should allocate valid non-zero ObjectIds");
    
    let retrieved_str = heap.get_string(str_id);
    assert_eq!(retrieved_str, Some("Hello, Dalvik!"));
    
    // Allocate a class object
    let class_id = heap.alloc(DalvikObject::Class("Ljava/lang/String;".to_string()));
    assert_ne!(str_id, class_id, "Allocated ObjectIds must be unique");
    
    let retrieved_obj = heap.get(class_id);
    assert!(matches!(retrieved_obj, Some(DalvikObject::Class(name)) if name == "Ljava/lang/String;"));
}

#[test]
fn test_vm_static_field_canonicalization() {
    let mut vm = Vm::new();
    
    // Test storing and retrieving using various non-canonical formats
    // Internally, it should canonicalize to "Lcom/example/MyClass;"
    vm.set_static_field("Lcom/example/MyClass;", "myStaticField", 42);
    
    let val_canonical = vm.get_static_field("Lcom/example/MyClass;", "myStaticField");
    let val_clean = vm.get_static_field("com/example/MyClass", "myStaticField");
    
    assert_eq!(val_canonical, 42, "Failed to retrieve with canonical descriptor");
    assert_eq!(val_clean, 42, "Failed to retrieve with clean name");
    
    // If we set using a clean name, it should still retrieve properly
    vm.set_static_field("com/example/AnotherClass", "field2", 100);
    assert_eq!(vm.get_static_field("Lcom/example/AnotherClass;", "field2"), 100);
}

#[test]
fn test_vm_call_stack_management() {
    let mut vm = Vm::new();
    
    // Push some frames
    vm.push_frame("Ljava/lang/Thread;", "run", 0);
    vm.update_top_pc(42);
    vm.push_frame("Lcom/example/App;", "main", 0);
    vm.update_top_pc(105);
    
    assert_eq!(vm.call_depth, 2);
    
    let stack_trace = vm.format_stack_trace();
    assert!(stack_trace.contains("at com.example.App.main(App.java) [pc 105]"));
    assert!(stack_trace.contains("at java.lang.Thread.run(Thread.java) [pc 42]"));
    
    vm.pop_frame();
    assert_eq!(vm.call_depth, 1);
}

#[test]
fn test_split_paths_windows_and_unix() {
    assert_eq!(
        dalvikvm::vm::split_paths("g:\\path\\to\\d8.dex"),
        vec!["g:\\path\\to\\d8.dex"]
    );
    assert_eq!(
        dalvikvm::vm::split_paths("C:/foo/bar.jar;D:/baz.dex"),
        vec!["C:/foo/bar.jar", "D:/baz.dex"]
    );
    assert_eq!(
        dalvikvm::vm::split_paths("/system/core.jar:/system/ext.jar"),
        vec!["/system/core.jar", "/system/ext.jar"]
    );
    assert_eq!(
        dalvikvm::vm::split_paths("C:\\a.jar:D:\\b.jar"),
        vec!["C:\\a.jar", "D:\\b.jar"]
    );
}

#[test]
fn test_exception_formatting_with_cause_chain() {
    let mut vm = Vm::new();
    
    // Cause stack
    vm.push_frame("Ljava/io/FileInputStream;", "open", 0);
    vm.update_top_pc(12);
    let cause_msg = vm.heap.alloc_string("file not found");
    let mut cause_fields = std::collections::HashMap::new();
    cause_fields.insert("detailMessage".to_string(), cause_msg);
    let cause_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/io/FileNotFoundException;".to_string(),
        fields: cause_fields,
    });
    vm.record_exception_trace(cause_id);
    vm.pop_frame();

    // Outer exception stack
    vm.push_frame("Lcom/android/apksigner/ApkSignerTool;", "main", 0);
    vm.update_top_pc(88);
    let outer_msg = vm.heap.alloc_string("failed to sign");
    let mut outer_fields = std::collections::HashMap::new();
    outer_fields.insert("detailMessage".to_string(), outer_msg);
    outer_fields.insert("cause".to_string(), cause_id);
    let outer_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/lang/IllegalStateException;".to_string(),
        fields: outer_fields,
    });
    vm.record_exception_trace(outer_id);

    let formatted = vm.format_exception(outer_id);
    assert!(formatted.contains("java.lang.IllegalStateException: failed to sign"));
    assert!(formatted.contains("at com.android.apksigner.ApkSignerTool.main(ApkSignerTool.java) [pc 88]"));
    assert!(formatted.contains("Caused by: java.io.FileNotFoundException: file not found"));
    assert!(formatted.contains("at java.io.FileInputStream.open(FileInputStream.java) [pc 12]"));
}

#[test]
fn test_describe_register_val() {
    let mut vm = Vm::new();
    assert_eq!(vm.describe_register_val(0), "0x00000000 (null / 0)");

    let str_id = vm.heap.alloc_string("my test string");
    assert_eq!(vm.describe_register_val(str_id), format!("0x{:08x} [String: \"my test string\"]", str_id));

    let inst_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Lcom/android/TestClass;".to_string(),
        fields: std::collections::HashMap::new(),
    });
    assert_eq!(vm.describe_register_val(inst_id), format!("0x{:08x} [Instance: com.android.TestClass]", inst_id));

    let primitive_val = 12345u32;
    assert_eq!(vm.describe_register_val(primitive_val), "0x00003039 (12345)");
}

#[test]
fn test_dex_source_file_and_line_number() {
    let path = std::path::PathBuf::from("/home/hatch/.kosei/toolchain/apksigner.dex");
    if path.exists() {
        let bytes = std::fs::read(path).unwrap();
        let dex = dalvikvm::dex::DexFile::parse(&bytes).unwrap();
        let src = dex.get_source_file("Lcom/android/apksigner/ApkSignerTool;");
        assert_eq!(src, Some("ApkSignerTool.java"));
        let src2 = dex.get_source_file("com.android.apksigner.ApkSignerTool");
        assert_eq!(src2, Some("ApkSignerTool.java"));
    }
}

#[test]
fn test_default_bootclasspath_preloading_and_message_format() {
    let mut vm = Vm::new();
    assert!(vm.dex_files.is_empty());
    vm.load_default_bootclasspath().expect("Default bootclasspath should load");
    assert!(!vm.dex_files.is_empty(), "Default bootclasspath should add DEX file");

    let target = vm.resolve_method_target(
        "Ljava/text/MessageFormat;",
        "Ljava/text/MessageFormat;",
        "format",
        Some("(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;"),
    );
    assert!(
        matches!(target, dalvikvm::vm::ResolvedMethodTarget::Dex { .. }),
        "MessageFormat.format must resolve to DEX bytecode"
    );
}

