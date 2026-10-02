use dalvikvm::vm::{ArrayData, DalvikObject, Vm};
use dalvikvm::native::invoke_native;
use std::collections::HashMap;

#[test]
fn test_native_string_operations() {
    let mut vm = Vm::new();
    let hello_id = vm.heap.alloc_string("Hello World");
    let target_id = vm.heap.alloc_string("World");
    let replacement_id = vm.heap.alloc_string("Dalvik");
    
    // replace
    let res = invoke_native(&mut vm, "java/lang/String", "replace", "LL", None, false, &[hello_id as u32, target_id as u32, replacement_id as u32]).unwrap().unwrap();
    assert_eq!(vm.heap.get_string(res as u32), Some("Hello Dalvik"));

    // indexOf
    let res = invoke_native(&mut vm, "java/lang/String", "indexOf", "ILI", None, false, &[hello_id as u32, target_id as u32, 0]).unwrap().unwrap();
    assert_eq!(res, 6);

    // length
    let res = invoke_native(&mut vm, "java/lang/String", "length", "I", None, false, &[hello_id as u32]).unwrap().unwrap();
    assert_eq!(res, 11);

    // toLowerCase
    let res = invoke_native(&mut vm, "java/lang/String", "toLowerCase", "L", None, false, &[hello_id as u32]).unwrap().unwrap();
    assert_eq!(vm.heap.get_string(res as u32), Some("hello world"));

    // startsWith
    let prefix_id = vm.heap.alloc_string("Hello");
    let res = invoke_native(&mut vm, "java/lang/String", "startsWith", "Z", None, false, &[hello_id as u32, prefix_id as u32]).unwrap().unwrap();
    assert_eq!(res, 1);
    
    // endsWith
    let res = invoke_native(&mut vm, "java/lang/String", "endsWith", "Z", None, false, &[hello_id as u32, prefix_id as u32]).unwrap().unwrap();
    assert_eq!(res, 0);

    // substring
    let res = invoke_native(&mut vm, "java/lang/String", "substring", "L", None, false, &[hello_id as u32, 6]).unwrap().unwrap();
    assert_eq!(vm.heap.get_string(res as u32), Some("World"));

    // split
    let split_target_id = vm.heap.alloc_string("a,b,c");
    let delim_id = vm.heap.alloc_string(",");
    let res = invoke_native(&mut vm, "java/lang/String", "split", "[L", None, false, &[split_target_id as u32, delim_id as u32]).unwrap().unwrap();
    if let Some(DalvikObject::Array { data: ArrayData::Object(objs), .. }) = vm.heap.get(res as u32) {
        assert_eq!(objs.len(), 3);
        assert_eq!(vm.heap.get_string(objs[0]), Some("a"));
        assert_eq!(vm.heap.get_string(objs[1]), Some("b"));
        assert_eq!(vm.heap.get_string(objs[2]), Some("c"));
    } else {
        panic!("split did not return an object array");
    }
}

#[test]
fn test_native_class_resolution() {
    let mut vm = Vm::new();
    let class_obj = vm.heap.alloc(DalvikObject::Class("Ljava/util/HashMap;".to_string()));
    
    // getName
    let res = invoke_native(&mut vm, "java/lang/Class", "getName", "L", None, false, &[class_obj as u32]).unwrap().unwrap();
    assert_eq!(vm.heap.get_string(res as u32), Some("java.util.HashMap"));

    // getSimpleName
    let res = invoke_native(&mut vm, "java/lang/Class", "getSimpleName", "L", None, false, &[class_obj as u32]).unwrap().unwrap();
    assert_eq!(vm.heap.get_string(res as u32), Some("HashMap"));
}

#[test]
fn test_native_system_arraycopy() {
    let mut vm = Vm::new();
    
    // Create source array
    let src_id = vm.heap.alloc(DalvikObject::Array {
        element_type: "[I".to_string(),
        data: ArrayData::Int(vec![10, 20, 30, 40, 50]),
    });
    
    // Create dest array
    let dst_id = vm.heap.alloc(DalvikObject::Array {
        element_type: "[I".to_string(),
        data: ArrayData::Int(vec![0, 0, 0, 0, 0]),
    });
    
    // System.arraycopy(src, 1, dst, 2, 3)
    invoke_native(&mut vm, "java/lang/System", "arraycopy", "V", None, true, &[src_id as u32, 1, dst_id as u32, 2, 3]).unwrap();
    
    if let Some(DalvikObject::Array { data: ArrayData::Int(dst_data), .. }) = vm.heap.get(dst_id as u32) {
        assert_eq!(dst_data, &vec![0, 0, 20, 30, 40]);
    } else {
        panic!("Dest array corrupted");
    }
}

#[test]
fn test_native_reflect_array() {
    let mut vm = Vm::new();
    let class_id = vm.heap.alloc(DalvikObject::Class("Ljava/lang/String;".to_string()));
    
    // Array.newInstance(String.class, 5)
    let arr_id = invoke_native(&mut vm, "java/lang/reflect/Array", "newInstance", "L", None, true, &[class_id as u32, 5]).unwrap().unwrap() as u32;
    
    if let Some(DalvikObject::Array { data: ArrayData::Object(objs), element_type }) = vm.heap.get(arr_id) {
        assert_eq!(element_type, "Ljava/lang/String;");
        assert_eq!(objs.len(), 5);
    } else {
        panic!("newInstance failed");
    }
    
    // Array.getLength(arr)
    let len = invoke_native(&mut vm, "java/lang/reflect/Array", "getLength", "I", None, true, &[arr_id]).unwrap().unwrap();
    assert_eq!(len, 5);
    
    // Array.set(arr, 2, "Test")
    let test_str_id = vm.heap.alloc_string("Test");
    invoke_native(&mut vm, "java/lang/reflect/Array", "set", "V", None, true, &[arr_id, 2, test_str_id as u32]).unwrap();
    
    // Array.get(arr, 2)
    let res = invoke_native(&mut vm, "java/lang/reflect/Array", "get", "L", None, true, &[arr_id, 2]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(res), Some("Test"));
}

#[test]
fn test_native_stringbuilder() {
    let mut vm = Vm::new();
    
    let sb_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/lang/StringBuilder;".to_string(),
        fields: HashMap::new(),
    });
    
    // StringBuilder.<init>("Start: ")
    let init_str = vm.heap.alloc_string("Start: ");
    invoke_native(&mut vm, "java/lang/StringBuilder", "<init>", "V", None, false, &[sb_id as u32, init_str as u32]).unwrap();
    
    // append("middle")
    let append_str1 = vm.heap.alloc_string("middle");
    invoke_native(&mut vm, "java/lang/StringBuilder", "append", "L", None, false, &[sb_id as u32, append_str1 as u32]).unwrap();
    
    // append(" end")
    let append_str2 = vm.heap.alloc_string(" end");
    invoke_native(&mut vm, "java/lang/StringBuilder", "append", "L", None, false, &[sb_id as u32, append_str2 as u32]).unwrap();
    
    // toString()
    let res = invoke_native(&mut vm, "java/lang/StringBuilder", "toString", "L", None, false, &[sb_id as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(res), Some("Start: middle end"));
}

#[test]
fn test_native_throwable() {
    let mut vm = Vm::new();
    let ex_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/lang/RuntimeException;".to_string(),
        fields: HashMap::new(),
    });
    
    let msg_id = vm.heap.alloc_string("Something went wrong");
    
    // Throwable.<init>(msg)
    invoke_native(&mut vm, "java/lang/RuntimeException", "<init>", "V", None, false, &[ex_id as u32, msg_id as u32]).unwrap();
    
    // Throwable.getMessage()
    let res = invoke_native(&mut vm, "java/lang/Throwable", "getMessage", "L", None, false, &[ex_id as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(res), Some("Something went wrong"));
}

#[test]
fn test_native_enum() {
    let mut vm = Vm::new();
    let enum_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/lang/Enum;".to_string(),
        fields: HashMap::new(),
    });
    
    let name_id = vm.heap.alloc_string("MY_ENUM_VALUE");
    let ordinal = 5;
    
    // Enum.<init>(name, ordinal)
    invoke_native(&mut vm, "java/lang/Enum", "<init>", "V", None, false, &[enum_id as u32, name_id as u32, ordinal]).unwrap();
    
    // Enum.name()
    let res = invoke_native(&mut vm, "java/lang/Enum", "name", "L", None, false, &[enum_id as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(res), Some("MY_ENUM_VALUE"));
    
    // Enum.ordinal()
    let res = invoke_native(&mut vm, "java/lang/Enum", "ordinal", "I", None, false, &[enum_id as u32]).unwrap().unwrap() as u32;
    assert_eq!(res, 5);
}
