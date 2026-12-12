use dalvikvm::vm::{DalvikObject, Vm};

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
    vm.push_frame("Ljava/io/FileInputStream;", "open", 0, 0, 0);
    vm.update_top_pc(12);
    let cause_msg = vm.heap.alloc_string("file not found");
    let mut cause_fields = dalvikvm::fast_hash::FastHashMap::default();
    cause_fields.insert("detailMessage".to_string(), cause_msg);
    let cause_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/io/FileNotFoundException;"),
        fields: cause_fields.into(),
    });
    vm.record_exception_trace(cause_id);
    vm.pop_frame();

    // Outer exception stack
    vm.push_frame("Lcom/android/apksigner/ApkSignerTool;", "main", 0, 0, 0);
    vm.update_top_pc(88);
    let outer_msg = vm.heap.alloc_string("failed to sign");
    let mut outer_fields = dalvikvm::fast_hash::FastHashMap::default();
    outer_fields.insert("detailMessage".to_string(), outer_msg);
    outer_fields.insert("cause".to_string(), cause_id);
    let outer_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/IllegalStateException;"),
        fields: outer_fields.into(),
    });
    vm.record_exception_trace(outer_id);

    let formatted = vm.format_exception(outer_id);
    assert!(formatted.contains("java.lang.IllegalStateException: failed to sign"));
    assert!(formatted.contains("at com.android.apksigner.ApkSignerTool.main(ApkSignerTool.java) [pc 88]"));
    assert!(formatted.contains("Caused by: java.io.FileNotFoundException: file not found"));
    assert!(formatted.contains("at java.io.FileInputStream.open(FileInputStream.java) [pc 12]"));
}

#[test]
fn test_message_format_resolves_to_native() {
    let mut vm = Vm::new();
    let target = vm.resolve_method_target(
        "Ljava/text/MessageFormat;",
        "Ljava/text/MessageFormat;",
        "format",
        Some("(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;"),
    );
    assert!(
        matches!(target, dalvikvm::vm::ResolvedMethodTarget::Native(_)),
        "MessageFormat.format must resolve to the native implementation"
    );
}


#[test]
fn test_push_frame_truncates_names_on_char_boundary() {
    let mut vm = Vm::new();
    let class_name = format!("{}é", "a".repeat(65534));
    let method_name = format!("{}é", "b".repeat(65534));

    vm.push_frame(&class_name, &method_name, 0, 0, 0);

    let frame = vm.call_stack.last().unwrap();
    assert_eq!(frame.class_name().len(), 65534);
    assert_eq!(frame.method_name().len(), 65534);
    vm.pop_frame();
}

#[test]
fn test_predecode_max_reg_clamped_to_registers_size() {
    let insns = [0xffffu16; 16];
    let pre = dalvikvm::opcode::predecode_code(&insns, 4);
    assert!(pre.max_reg <= 4, "payload words must not size frames, got max_reg {}", pre.max_reg);
}
