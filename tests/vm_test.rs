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
    vm.push_frame("Ljava/lang/Thread;", "run");
    vm.update_top_pc(42);
    vm.push_frame("Lcom/example/App;", "main");
    vm.update_top_pc(105);
    
    assert_eq!(vm.call_depth, 2);
    
    let stack_trace = vm.format_stack_trace();
    assert!(stack_trace.contains("at com.example.App.main(pc 105)"));
    assert!(stack_trace.contains("at java.lang.Thread.run(pc 42)"));
    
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

