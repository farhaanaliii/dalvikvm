//! Integration tests for dalvikvm native method fixes.
//!
//! Each test corresponds to a specific correctness fix and prevents regression.

use dalvikvm::native::invoke_native;
use dalvikvm::vm::{DalvikObject, Vm, ArrayData};

/// Helper to create a ByteBuffer with given bytes
fn create_byte_buffer(vm: &mut Vm, bytes: &[u8], little_endian: bool) -> u32 {
    let i8_bytes: Vec<i8> = bytes.iter().map(|&b| b as i8).collect();
    let arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(i8_bytes),
    });

    let mut fields = dalvikvm::hash::InternalMap::default();
    fields.insert("_array".to_string(), arr_id);
    fields.insert("_offset".to_string(), 0);
    fields.insert("_position".to_string(), 0);
    fields.insert("_limit".to_string(), bytes.len() as u32);
    fields.insert("_capacity".to_string(), bytes.len() as u32);
    fields.insert("_le".to_string(), if little_endian { 1 } else { 0 });

    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/nio/ByteBuffer;"),
        fields: fields.into(),
    })
}

fn create_path(vm: &mut Vm, path: &std::path::Path) -> u32 {
    let str_id = vm.heap.alloc_string(&path.to_string_lossy());
    let mut fields = dalvikvm::hash::InternalMap::default();
    fields.insert("path".to_string(), str_id);

    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/nio/file/Path;"),
        fields: fields.into(),
    })
}

#[test]
fn test_string_get_chars_and_alternate_constructor() {
    use dalvikvm::native::invoke_native;
    let mut vm = Vm::new();
    let str_id = vm.heap.alloc_string("hello world");

    let dst_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("C"),
        data: ArrayData::Char(vec![0; 11]),
    });

    let res = invoke_native(
        &mut vm,
        "java/lang/String",
        "getChars",
        "VII[CI",
        None,
        false,
        &[str_id, 0, 5, dst_arr as u32, 0],
    );
    assert!(res.is_ok());

    if let Some(DalvikObject::Array { data: ArrayData::Char(chars), .. }) = vm.heap.get(dst_arr) {
        let s: String = chars[..5].iter().map(|&c| char::from_u32(c as u32).unwrap()).collect();
        assert_eq!(s, "hello");
    } else {
        panic!("dst_arr not found");
    }

    let raw_chars = vec!['f' as u16, 'o' as u16, 'o' as u16, 'b' as u16, 'a' as u16, 'r' as u16];
    let src_char_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("C"),
        data: ArrayData::Char(raw_chars),
    });

    let new_str_inst = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/String;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let res2 = invoke_native(
        &mut vm,
        "java/lang/String",
        "<init>",
        "VII[C",
        Some("(II[C)V"),
        false,
        &[new_str_inst as u32, 0, 3, src_char_arr as u32],
    );
    assert!(res2.is_ok());
    assert_eq!(vm.heap.get_string(new_str_inst), Some("foo"));
}

#[test]
fn test_byte_array_output_stream_polymorphic_write() {
    use dalvikvm::native::invoke_native;
    let mut vm = Vm::new();
    let baos_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/io/ByteArrayOutputStream;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let _ = invoke_native(&mut vm, "java/io/ByteArrayOutputStream", "<init>", "V", None, false, &[baos_id]);

    let data_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(vec![65, 66, 67, 68]),
    });

    let res = invoke_native(
        &mut vm,
        "java/io/OutputStream",
        "write",
        "V[BII",
        Some("([BII)V"),
        false,
        &[baos_id, data_arr, 1, 2],
    );
    assert!(res.is_ok());

    let to_bytes_res = invoke_native(
        &mut vm,
        "java/io/ByteArrayOutputStream",
        "toByteArray",
        "[B",
        Some("()[B"),
        false,
        &[baos_id],
    );
    assert!(to_bytes_res.is_ok());
    let out_arr_id = to_bytes_res.unwrap().unwrap() as u32;

    if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(out_arr_id) {
        assert_eq!(b, &[66, 67]);
    } else {
        panic!("Expected byte array");
    }
}

#[test]
fn test_byte_buffer_as_read_only_buffer() {
    use dalvikvm::native::invoke_native;
    let mut vm = Vm::new();
    let buf_id = create_byte_buffer(&mut vm, &[10, 20, 30, 40], false);

    let res = invoke_native(
        &mut vm,
        "java/nio/ByteBuffer",
        "asReadOnlyBuffer",
        "L",
        None,
        false,
        &[buf_id],
    );
    assert!(res.is_ok());
    let ro_id = res.unwrap().unwrap() as u32;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(ro_id) {
        assert_eq!(fields.get("_limit"), Some(&4));
        assert_eq!(fields.get("_capacity"), Some(&4));
    } else {
        panic!("Read only buffer not allocated");
    }
}

#[test]
fn test_list_iterator_and_remove() {
    use dalvikvm::native::invoke_native;
    let mut vm = Vm::new();
    let list_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let _ = invoke_native(&mut vm, "java/util/ArrayList", "<init>", "V", None, false, &[list_id]);

    let str_a = vm.heap.alloc_string("alpha");
    let str_b = vm.heap.alloc_string("beta");
    let _ = invoke_native(&mut vm, "java/util/ArrayList", "add", "ZL", None, false, &[list_id, str_a]);
    let _ = invoke_native(&mut vm, "java/util/ArrayList", "add", "ZL", None, false, &[list_id, str_b]);

    let iter_res = invoke_native(&mut vm, "java/util/List", "listIterator", "L", None, false, &[list_id]);
    assert!(iter_res.is_ok());
    let iter_id = iter_res.unwrap().unwrap() as u32;

    let has_next = invoke_native(&mut vm, "java/util/Iterator", "hasNext", "Z", None, false, &[iter_id]);
    assert_eq!(has_next.unwrap(), Some(1));

    let next_val = invoke_native(&mut vm, "java/util/Iterator", "next", "L", None, false, &[iter_id]);
    assert_eq!(next_val.unwrap(), Some(str_a as u64));

    let rm_res = invoke_native(&mut vm, "java/util/Iterator", "remove", "V", None, false, &[iter_id]);
    assert!(rm_res.is_ok());

    let size_res = invoke_native(&mut vm, "java/util/ArrayList", "size", "I", None, false, &[list_id]);
    assert_eq!(size_res.unwrap(), Some(1));

    let get_res = invoke_native(&mut vm, "java/util/ArrayList", "get", "LI", None, false, &[list_id, 0]);
    assert_eq!(get_res.unwrap(), Some(str_b as u64));
}

#[test]
fn test_classpath_resource_stream() {
    use dalvikvm::native::invoke_native;

    let root = std::env::temp_dir().join(format!("dalvikvm-resource-{}", std::process::id()));
    let package = root.join("com/example");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("help.txt"), "USAGE: example").unwrap();

    let mut vm = Vm::new();
    vm.properties.insert("java.class.path".to_string(), root.to_string_lossy().to_string());

    let cls_id = vm.heap.alloc(DalvikObject::Class("Lcom/example/Tool;".to_string()));
    let name_id = vm.heap.alloc_string("help.txt");
    let res = invoke_native(&mut vm, "java/lang/Class", "getResourceAsStream", "LL", None, false, &[cls_id, name_id]);
    let stream_id = res.unwrap().unwrap() as u32;
    assert_ne!(stream_id, 0);

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(stream_id) {
        let buf_id = fields.get("buf").copied().unwrap();
        if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(buf_id) {
            let bytes: Vec<u8> = b.iter().map(|&x| x as u8).collect();
            assert_eq!(String::from_utf8_lossy(&bytes), "USAGE: example");
        } else {
            panic!("Expected byte array in stream");
        }
    } else {
        panic!("Expected stream object");
    }

    let missing_id = vm.heap.alloc_string("missing.txt");
    let missing = invoke_native(&mut vm, "java/lang/Class", "getResourceAsStream", "LL", None, false, &[cls_id, missing_id]);
    assert_eq!(missing.unwrap(), Some(0));

    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn test_arrays_hash_code_primitive_and_object() {
    use dalvikvm::native::invoke_native;
    let mut vm = Vm::new();
    let char_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("[C"),
        data: ArrayData::Char(vec!['a' as u16, 'b' as u16, 'c' as u16]),
    });
    let res = invoke_native(&mut vm, "java/util/Arrays", "hashCode", "IL", None, true, &[char_arr]);
    assert_eq!(res.unwrap(), Some(126145));

    let int_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("[I"),
        data: ArrayData::Int(vec![1, 2, 3]),
    });
    let res_int = invoke_native(&mut vm, "java/util/Arrays", "hashCode", "IL", None, true, &[int_arr]);
    assert_eq!(res_int.unwrap(), Some(30817));
}

#[test]
fn test_string_builder_char_array_ops_and_value_of() {
    use dalvikvm::native::invoke_native;
    let mut vm = Vm::new();
    let sb_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/StringBuilder;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let chars = vec!['H' as u16, 'e' as u16, 'l' as u16, 'l' as u16, 'o' as u16];
    let arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("[C"),
        data: ArrayData::Char(chars),
    });

    let append_res = invoke_native(
        &mut vm,
        "java/lang/StringBuilder",
        "append",
        "LL",
        Some("([C)Ljava/lang/StringBuilder;"),
        false,
        &[sb_id, arr_id],
    );
    assert_eq!(append_res.unwrap(), Some(sb_id as u64));

    let len_res = invoke_native(&mut vm, "java/lang/StringBuilder", "length", "I", None, false, &[sb_id]);
    assert_eq!(len_res.unwrap(), Some(5));

    let dst_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("[C"),
        data: ArrayData::Char(vec![0; 5]),
    });
    let get_chars_res = invoke_native(
        &mut vm,
        "java/lang/StringBuilder",
        "getChars",
        "VII[CI",
        Some("(II[CI)V"),
        false,
        &[sb_id, 0, 5, dst_arr, 0],
    );
    assert!(get_chars_res.is_ok());

    if let Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) = vm.heap.get(dst_arr) {
        let s: String = c.iter().map(|&x| char::from_u32(x as u32).unwrap()).collect();
        assert_eq!(s, "Hello");
    } else {
        panic!("Expected char array");
    }

    let val_res = invoke_native(
        &mut vm,
        "java/lang/String",
        "valueOf",
        "LL",
        Some("([C)Ljava/lang/String;"),
        true,
        &[arr_id],
    );
    let str_id = val_res.unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(str_id), Some("Hello"));
}

#[test]
fn test_linked_list_queue_operations() {
    let mut vm = Vm::new();
    let list_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/LinkedList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let init_res = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "<init>",
        "V",
        Some("()V"),
        false,
        &[list_id],
    );
    assert_eq!(init_res, Ok(None));

    let empty_res = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "isEmpty",
        "Z",
        Some("()Z"),
        false,
        &[list_id],
    );
    assert_eq!(empty_res, Ok(Some(1)));

    let elem1 = vm.heap.alloc_string("item1");
    let elem2 = vm.heap.alloc_string("item2");

    let add1 = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "add",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[list_id, elem1],
    );
    assert_eq!(add1, Ok(Some(1)));

    let add2 = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "add",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[list_id, elem2],
    );
    assert_eq!(add2, Ok(Some(1)));

    let not_empty_res = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "isEmpty",
        "Z",
        Some("()Z"),
        false,
        &[list_id],
    );
    assert_eq!(not_empty_res, Ok(Some(0)));

    let rem1 = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "remove",
        "L",
        Some("()Ljava/lang/Object;"),
        false,
        &[list_id],
    );
    assert_eq!(rem1, Ok(Some(elem1 as u64)));

    let rem2 = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "remove",
        "L",
        Some("()Ljava/lang/Object;"),
        false,
        &[list_id],
    );
    assert_eq!(rem2, Ok(Some(elem2 as u64)));

    let empty_again = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "isEmpty",
        "Z",
        Some("()Z"),
        false,
        &[list_id],
    );
    assert_eq!(empty_again, Ok(Some(1)));
}

#[test]
fn test_throwable_get_cause_and_set_stack_trace() {
    let mut vm = Vm::new();
    let cause_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/IllegalArgumentException;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let npe_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/NullPointerException;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let init_res = invoke_native(
        &mut vm,
        "java/lang/NullPointerException",
        "<init>",
        "VL",
        Some("(Ljava/lang/Throwable;)V"),
        false,
        &[npe_id, cause_id],
    );
    assert_eq!(init_res, Ok(None));

    let get_cause_res = invoke_native(
        &mut vm,
        "java/lang/NullPointerException",
        "getCause",
        "L",
        Some("()Ljava/lang/Throwable;"),
        false,
        &[npe_id],
    );
    assert_eq!(get_cause_res, Ok(Some(cause_id as u64)));

    let trace_elem_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("Ljava/lang/StackTraceElement;"),
        data: ArrayData::Object(vec![]),
    });

    let set_st_res = invoke_native(
        &mut vm,
        "java/lang/NullPointerException",
        "setStackTrace",
        "V[L",
        Some("([Ljava/lang/StackTraceElement;)V"),
        false,
        &[npe_id, trace_elem_arr],
    );
    assert_eq!(set_st_res, Ok(None));

    let get_st_res = invoke_native(
        &mut vm,
        "java/lang/NullPointerException",
        "getStackTrace",
        "[L",
        Some("()[Ljava/lang/StackTraceElement;"),
        false,
        &[npe_id],
    );
    assert_eq!(get_st_res, Ok(Some(trace_elem_arr as u64)));
}

#[test]
fn test_throwable_suppressed_exceptions() {
    let mut vm = Vm::new();
    let npe_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/NullPointerException;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let supp_ex_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/IllegalStateException;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let add_res = invoke_native(
        &mut vm,
        "java/lang/NullPointerException",
        "addSuppressed",
        "VL",
        Some("(Ljava/lang/Throwable;)V"),
        false,
        &[npe_id, supp_ex_id],
    );
    assert_eq!(add_res, Ok(None));

    let get_res = invoke_native(
        &mut vm,
        "java/lang/NullPointerException",
        "getSuppressed",
        "[L",
        Some("()[Ljava/lang/Throwable;"),
        false,
        &[npe_id],
    );
    let arr_id = get_res.unwrap().unwrap() as u32;

    if let Some(DalvikObject::Array { data, .. }) = vm.heap.get(arr_id) {
        if let ArrayData::Object(objs) = data {
            assert_eq!(objs.len(), 1);
            assert_eq!(objs[0], supp_ex_id);
        } else {
            panic!("Expected Object array");
        }
    } else {
        panic!("Suppressed array not found");
    }
}

#[test]
fn test_function_and_then_and_identity() {
    let mut vm = Vm::new();
    let fn1_res = invoke_native(
        &mut vm,
        "java/util/function/Function",
        "identity",
        "L",
        Some("()Ljava/util/function/Function;"),
        true,
        &[],
    );
    let fn1_id = fn1_res.unwrap().unwrap() as u32;

    let fn2_res = invoke_native(
        &mut vm,
        "java/util/function/Function",
        "identity",
        "L",
        Some("()Ljava/util/function/Function;"),
        true,
        &[],
    );
    let fn2_id = fn2_res.unwrap().unwrap() as u32;

    let chained_res = invoke_native(
        &mut vm,
        "java/util/function/Function",
        "andThen",
        "LL",
        Some("(Ljava/util/function/Function;)Ljava/util/function/Function;"),
        false,
        &[fn1_id, fn2_id],
    );
    let chained_id = chained_res.unwrap().unwrap() as u32;

    let test_val = vm.heap.alloc_string("hello");
    let apply_res = invoke_native(
        &mut vm,
        "java/util/function/Function$AndThen",
        "apply",
        "LL",
        Some("(Ljava/lang/Object;)Ljava/lang/Object;"),
        false,
        &[chained_id, test_val],
    );
    assert_eq!(apply_res, Ok(Some(test_val as u64)));
}

#[test]
fn test_hashmap_get_or_default() {
    let mut vm = Vm::new();
    let map_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/HashMap;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let k = vm.heap.alloc_string("key1");
    let v = vm.heap.alloc_string("val1");
    let missing_k = vm.heap.alloc_string("key2");
    let def_v = vm.heap.alloc_string("default");

    let _ = invoke_native(
        &mut vm,
        "java/util/HashMap",
        "put",
        "LLL",
        Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
        false,
        &[map_id, k, v],
    );

    let found_res = invoke_native(
        &mut vm,
        "java/util/HashMap",
        "getOrDefault",
        "LLL",
        Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
        false,
        &[map_id, k, def_v],
    );
    assert_eq!(found_res, Ok(Some(v as u64)));

    let missing_res = invoke_native(
        &mut vm,
        "java/util/HashMap",
        "getOrDefault",
        "LLL",
        Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
        false,
        &[map_id, missing_k, def_v],
    );
    assert_eq!(missing_res, Ok(Some(def_v as u64)));
}

#[test]
fn test_linked_list_add_all() {
    let mut vm = Vm::new();
    let list_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/LinkedList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let src_list_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let e1 = vm.heap.alloc_string("item1");
    let e2 = vm.heap.alloc_string("item2");

    let _ = invoke_native(
        &mut vm,
        "java/util/ArrayList",
        "add",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[src_list_id, e1],
    );
    let _ = invoke_native(
        &mut vm,
        "java/util/ArrayList",
        "add",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[src_list_id, e2],
    );

    let add_all_res = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "addAll",
        "ZL",
        Some("(Ljava/util/Collection;)Z"),
        false,
        &[list_id, src_list_id],
    );
    assert_eq!(add_all_res, Ok(Some(1)));

    let size_res = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "size",
        "I",
        Some("()I"),
        false,
        &[list_id],
    );
    assert_eq!(size_res, Ok(Some(2)));
}

#[test]
fn test_list_iterator_bidirectional() {
    let mut vm = Vm::new();
    let list_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/LinkedList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let e1 = vm.heap.alloc_string("e1");
    let e2 = vm.heap.alloc_string("e2");

    let _ = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "add",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[list_id, e1],
    );
    let _ = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "add",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[list_id, e2],
    );

    let iter_res = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "listIterator",
        "L",
        Some("()Ljava/util/ListIterator;"),
        false,
        &[list_id],
    );
    let iter_id = iter_res.unwrap().unwrap() as u32;

    assert_eq!(
        invoke_native(&mut vm, "java/util/ListIterator", "hasPrevious", "Z", None, false, &[iter_id]),
        Ok(Some(0))
    );
    assert_eq!(
        invoke_native(&mut vm, "java/util/ListIterator", "hasNext", "Z", None, false, &[iter_id]),
        Ok(Some(1))
    );

    let next_e1 = invoke_native(&mut vm, "java/util/ListIterator", "next", "L", None, false, &[iter_id]).unwrap().unwrap();
    assert_eq!(next_e1, e1 as u64);

    assert_eq!(
        invoke_native(&mut vm, "java/util/ListIterator", "hasPrevious", "Z", None, false, &[iter_id]),
        Ok(Some(1))
    );

    let prev_e1 = invoke_native(&mut vm, "java/util/ListIterator", "previous", "L", None, false, &[iter_id]).unwrap().unwrap();
    assert_eq!(prev_e1, e1 as u64);
}

#[test]
fn test_bitset_operations() {
    let mut vm = Vm::new();
    let bs_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/BitSet;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let _ = invoke_native(&mut vm, "java/util/BitSet", "<init>", "V", None, false, &[bs_id]);

    assert_eq!(
        invoke_native(&mut vm, "java/util/BitSet", "get", "ZI", Some("(I)Z"), false, &[bs_id, 42]),
        Ok(Some(0))
    );

    let _ = invoke_native(&mut vm, "java/util/BitSet", "set", "VI", Some("(I)V"), false, &[bs_id, 42]);
    assert_eq!(
        invoke_native(&mut vm, "java/util/BitSet", "get", "ZI", Some("(I)Z"), false, &[bs_id, 42]),
        Ok(Some(1))
    );
    assert_eq!(
        invoke_native(&mut vm, "java/util/BitSet", "cardinality", "I", Some("()I"), false, &[bs_id]),
        Ok(Some(1))
    );
    assert_eq!(
        invoke_native(&mut vm, "java/util/BitSet", "length", "I", Some("()I"), false, &[bs_id]),
        Ok(Some(43))
    );
    assert_eq!(
        invoke_native(&mut vm, "java/util/BitSet", "nextSetBit", "II", Some("(I)I"), false, &[bs_id, 0]),
        Ok(Some(42))
    );

    let _ = invoke_native(&mut vm, "java/util/BitSet", "clear", "VI", Some("(I)V"), false, &[bs_id, 42]);
    assert_eq!(
        invoke_native(&mut vm, "java/util/BitSet", "get", "ZI", Some("(I)Z"), false, &[bs_id, 42]),
        Ok(Some(0))
    );
    assert_eq!(
        invoke_native(&mut vm, "java/util/BitSet", "isEmpty", "Z", Some("()Z"), false, &[bs_id]),
        Ok(Some(1))
    );
}

#[test]
fn test_linked_hash_set_operations() {
    let mut vm = Vm::new();
    let set_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/LinkedHashSet;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let e1 = vm.heap.alloc_string("apple");
    let e2 = vm.heap.alloc_string("banana");

    let add1 = invoke_native(&mut vm, "java/util/LinkedHashSet", "add", "ZL", Some("(Ljava/lang/Object;)Z"), false, &[set_id, e1]);
    assert_eq!(add1, Ok(Some(1)));

    let add1_dup = invoke_native(&mut vm, "java/util/LinkedHashSet", "add", "ZL", Some("(Ljava/lang/Object;)Z"), false, &[set_id, e1]);
    assert_eq!(add1_dup, Ok(Some(0)));

    let add2 = invoke_native(&mut vm, "java/util/LinkedHashSet", "add", "ZL", Some("(Ljava/lang/Object;)Z"), false, &[set_id, e2]);
    assert_eq!(add2, Ok(Some(1)));

    assert_eq!(
        invoke_native(&mut vm, "java/util/LinkedHashSet", "size", "I", Some("()I"), false, &[set_id]),
        Ok(Some(2))
    );

    let rem_res = invoke_native(&mut vm, "java/util/LinkedHashSet", "remove", "ZL", Some("(Ljava/lang/Object;)Z"), false, &[set_id, e1]);
    assert_eq!(rem_res, Ok(Some(1)));

    assert_eq!(
        invoke_native(&mut vm, "java/util/LinkedHashSet", "contains", "ZL", Some("(Ljava/lang/Object;)Z"), false, &[set_id, e1]),
        Ok(Some(0))
    );
    assert_eq!(
        invoke_native(&mut vm, "java/util/LinkedHashSet", "size", "I", Some("()I"), false, &[set_id]),
        Ok(Some(1))
    );
}

#[test]
fn test_array_list_sort() {
    let mut vm = Vm::new();
    let list_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let s_cherry = vm.heap.alloc_string("cherry");
    let s_apple = vm.heap.alloc_string("apple");
    let s_banana = vm.heap.alloc_string("banana");

    let _ = invoke_native(&mut vm, "java/util/ArrayList", "add", "ZL", None, false, &[list_id, s_cherry]);
    let _ = invoke_native(&mut vm, "java/util/ArrayList", "add", "ZL", None, false, &[list_id, s_apple]);
    let _ = invoke_native(&mut vm, "java/util/ArrayList", "add", "ZL", None, false, &[list_id, s_banana]);

    let sort_res = invoke_native(
        &mut vm,
        "java/util/ArrayList",
        "sort",
        "VL",
        Some("(Ljava/util/Comparator;)V"),
        false,
        &[list_id, 0],
    );
    assert_eq!(sort_res, Ok(None));

    let first = invoke_native(&mut vm, "java/util/ArrayList", "get", "LI", None, false, &[list_id, 0]).unwrap().unwrap() as u32;
    let second = invoke_native(&mut vm, "java/util/ArrayList", "get", "LI", None, false, &[list_id, 1]).unwrap().unwrap() as u32;
    let third = invoke_native(&mut vm, "java/util/ArrayList", "get", "LI", None, false, &[list_id, 2]).unwrap().unwrap() as u32;

    assert_eq!(vm.heap.get_string(first), Some("apple"));
    assert_eq!(vm.heap.get_string(second), Some("banana"));
    assert_eq!(vm.heap.get_string(third), Some("cherry"));
}

#[test]
fn test_priority_queue() {
    let mut vm = Vm::new();
    let pq_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/PriorityQueue;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let _ = invoke_native(&mut vm, "java/util/PriorityQueue", "<init>", "V", None, false, &[pq_id]);

    let s3 = vm.heap.alloc_string("z");
    let s1 = vm.heap.alloc_string("a");
    let s2 = vm.heap.alloc_string("m");

    let _ = invoke_native(&mut vm, "java/util/PriorityQueue", "add", "ZL", None, false, &[pq_id, s3]);
    let _ = invoke_native(&mut vm, "java/util/PriorityQueue", "add", "ZL", None, false, &[pq_id, s1]);
    let _ = invoke_native(&mut vm, "java/util/PriorityQueue", "add", "ZL", None, false, &[pq_id, s2]);

    assert_eq!(
        invoke_native(&mut vm, "java/util/PriorityQueue", "size", "I", None, false, &[pq_id]),
        Ok(Some(3))
    );

    let p1 = invoke_native(&mut vm, "java/util/PriorityQueue", "poll", "L", None, false, &[pq_id]).unwrap().unwrap() as u32;
    let p2 = invoke_native(&mut vm, "java/util/PriorityQueue", "poll", "L", None, false, &[pq_id]).unwrap().unwrap() as u32;
    let p3 = invoke_native(&mut vm, "java/util/PriorityQueue", "poll", "L", None, false, &[pq_id]).unwrap().unwrap() as u32;

    assert_eq!(vm.heap.get_string(p1), Some("a"));
    assert_eq!(vm.heap.get_string(p2), Some("m"));
    assert_eq!(vm.heap.get_string(p3), Some("z"));

    assert_eq!(
        invoke_native(&mut vm, "java/util/PriorityQueue", "isEmpty", "Z", None, false, &[pq_id]),
        Ok(Some(1))
    );
}

#[test]
fn test_tree_set() {
    let mut vm = Vm::new();
    let ts_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/TreeSet;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let _ = invoke_native(&mut vm, "java/util/TreeSet", "<init>", "V", None, false, &[ts_id]);

    let s3 = vm.heap.alloc_string("orange");
    let s1 = vm.heap.alloc_string("apple");
    let s2 = vm.heap.alloc_string("banana");

    let _ = invoke_native(&mut vm, "java/util/TreeSet", "add", "ZL", None, false, &[ts_id, s3]);
    let _ = invoke_native(&mut vm, "java/util/TreeSet", "add", "ZL", None, false, &[ts_id, s1]);
    let _ = invoke_native(&mut vm, "java/util/TreeSet", "add", "ZL", None, false, &[ts_id, s2]);

    let first = invoke_native(&mut vm, "java/util/TreeSet", "first", "L", None, false, &[ts_id]).unwrap().unwrap() as u32;
    let last = invoke_native(&mut vm, "java/util/TreeSet", "last", "L", None, false, &[ts_id]).unwrap().unwrap() as u32;

    assert_eq!(vm.heap.get_string(first), Some("apple"));
    assert_eq!(vm.heap.get_string(last), Some("orange"));

    let poll1 = invoke_native(&mut vm, "java/util/TreeSet", "pollFirst", "L", None, false, &[ts_id]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(poll1), Some("apple"));

    let poll2 = invoke_native(&mut vm, "java/util/TreeSet", "pollLast", "L", None, false, &[ts_id]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(poll2), Some("orange"));

    let remaining = invoke_native(&mut vm, "java/util/TreeSet", "first", "L", None, false, &[ts_id]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(remaining), Some("banana"));
}

#[test]
fn test_collection_remove_all() {
    let mut vm = Vm::new();
    let list_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/LinkedList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let to_remove_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/HashSet;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let s1 = vm.heap.alloc_string("alpha");
    let s2 = vm.heap.alloc_string("beta");
    let s3 = vm.heap.alloc_string("gamma");

    let _ = invoke_native(&mut vm, "java/util/LinkedList", "add", "ZL", None, false, &[list_id, s1]);
    let _ = invoke_native(&mut vm, "java/util/LinkedList", "add", "ZL", None, false, &[list_id, s2]);
    let _ = invoke_native(&mut vm, "java/util/LinkedList", "add", "ZL", None, false, &[list_id, s3]);

    let _ = invoke_native(&mut vm, "java/util/HashSet", "add", "ZL", None, false, &[to_remove_id, s2]);

    let res = invoke_native(
        &mut vm,
        "java/util/LinkedList",
        "removeAll",
        "ZL",
        None,
        false,
        &[list_id, to_remove_id],
    );
    assert_eq!(res, Ok(Some(1)));
    assert_eq!(
        invoke_native(&mut vm, "java/util/LinkedList", "size", "I", None, false, &[list_id]),
        Ok(Some(2))
    );

    let e0 = invoke_native(&mut vm, "java/util/LinkedList", "get", "LI", None, false, &[list_id, 0]).unwrap().unwrap() as u32;
    let e1 = invoke_native(&mut vm, "java/util/LinkedList", "get", "LI", None, false, &[list_id, 1]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(e0), Some("alpha"));
    assert_eq!(vm.heap.get_string(e1), Some("gamma"));
}

#[test]
fn test_collection_remove_if() {
    let mut vm = Vm::new();
    let set_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/HashSet;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let s1 = vm.heap.alloc_string("cat");
    let s2 = vm.heap.alloc_string("dog");
    let s3 = vm.heap.alloc_string("mouse");

    let _ = invoke_native(&mut vm, "java/util/HashSet", "add", "ZL", None, false, &[set_id, s1]);
    let _ = invoke_native(&mut vm, "java/util/HashSet", "add", "ZL", None, false, &[set_id, s2]);
    let _ = invoke_native(&mut vm, "java/util/HashSet", "add", "ZL", None, false, &[set_id, s3]);

    let mut pred_fields = dalvikvm::hash::InternalMap::default();
    pred_fields.insert("test".to_string(), 0);
    let pred_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("LMyPredicate;"),
        fields: pred_fields.into(),
    });

    let res = invoke_native(
        &mut vm,
        "java/util/HashSet",
        "removeIf",
        "ZL",
        None,
        false,
        &[set_id, pred_id],
    );
    assert_eq!(res, Ok(Some(0)));
    assert_eq!(
        invoke_native(&mut vm, "java/util/HashSet", "size", "I", None, false, &[set_id]),
        Ok(Some(3))
    );
}

#[test]
fn test_structural_equality_array_instance() {
    let mut vm = Vm::new();
    let bytes1 = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(vec![106, 97, 118, 97]),
    });
    let bytes2 = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(vec![106, 97, 118, 97]),
    });

    assert!(dalvikvm::native::common::objects_equal(&vm, bytes1, bytes2));

    let mut f1 = dalvikvm::hash::InternalMap::default();
    f1.insert("d".to_string(), 4);
    f1.insert("e".to_string(), bytes1);
    let s1 = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Lcom/android/tools/r8/graph/u2;"),
        fields: f1.into(),
    });

    let mut f2 = dalvikvm::hash::InternalMap::default();
    f2.insert("d".to_string(), 4);
    f2.insert("e".to_string(), bytes2);
    let s2 = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Lcom/android/tools/r8/graph/u2;"),
        fields: f2.into(),
    });

    assert!(dalvikvm::native::common::objects_equal(&vm, s1, s2));
}

#[test]
fn test_collection_contains_all() {
    let mut vm = Vm::new();
    let set_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/HashSet;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let sub_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let s1 = vm.heap.alloc_string("x");
    let s2 = vm.heap.alloc_string("y");
    let s3 = vm.heap.alloc_string("z");

    let _ = invoke_native(&mut vm, "java/util/HashSet", "add", "ZL", None, false, &[set_id, s1]);
    let _ = invoke_native(&mut vm, "java/util/HashSet", "add", "ZL", None, false, &[set_id, s2]);

    let _ = invoke_native(&mut vm, "java/util/ArrayList", "add", "ZL", None, false, &[sub_id, s1]);

    assert_eq!(
        invoke_native(&mut vm, "java/util/HashSet", "containsAll", "ZL", None, false, &[set_id, sub_id]),
        Ok(Some(1))
    );

    let _ = invoke_native(&mut vm, "java/util/ArrayList", "add", "ZL", None, false, &[sub_id, s3]);
    assert_eq!(
        invoke_native(&mut vm, "java/util/HashSet", "containsAll", "ZL", None, false, &[set_id, sub_id]),
        Ok(Some(0))
    );
}

#[test]
fn test_comparator_comparing() {
    let mut vm = Vm::new();
    let comp_id = invoke_native(
        &mut vm,
        "java/util/Comparator",
        "naturalOrder",
        "L",
        None,
        true,
        &[],
    ).unwrap().unwrap() as u32;

    let s_apple = vm.heap.alloc_string("apple");
    let s_banana = vm.heap.alloc_string("banana");

    let cmp_res = invoke_native(
        &mut vm,
        "java/util/Comparator$NaturalOrder",
        "compare",
        "ILL",
        None,
        false,
        &[comp_id, s_apple, s_banana],
    ).unwrap().unwrap() as i32;

    assert!(cmp_res < 0);
}

#[test]
fn test_dexstring_equality_with_cached_hash() {
    // R8's DexString (graph/u2) declares no equals/hashCode of its own: like on a
    // real JVM it is an identity key, interned by R8's factory. A distinct
    // instance must NOT match; the same instance must.
    let mut vm = Vm::new();
    let record_bytes: Vec<i8> = b"Ljava/lang/Record;".iter().map(|&b| b as i8).collect();
    let b1 = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("[B"),
        data: ArrayData::Byte(record_bytes.clone()),
    });
    let b2 = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("[B"),
        data: ArrayData::Byte(record_bytes),
    });

    let mut f1 = dalvikvm::hash::InternalMap::default();
    f1.insert("d".to_string(), 18);
    f1.insert("e".to_string(), b1);
    f1.insert("a".to_string(), 123456);
    let str1 = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Lcom/android/tools/r8/graph/u2;"),
        fields: f1.into(),
    });

    let mut f2 = dalvikvm::hash::InternalMap::default();
    f2.insert("d".to_string(), 18);
    f2.insert("e".to_string(), b2);
    f2.insert("a".to_string(), u32::MAX);
    let str2 = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Lcom/android/tools/r8/graph/u2;"),
        fields: f2.into(),
    });

    let map_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/concurrent/ConcurrentHashMap;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let val = 42u32;
    let _ = invoke_native(
        &mut vm,
        "java/util/concurrent/ConcurrentHashMap",
        "put",
        "LLL",
        None,
        false,
        &[map_id, str1, val],
    );

    let got_same = invoke_native(
        &mut vm,
        "java/util/concurrent/ConcurrentHashMap",
        "get",
        "LL",
        None,
        false,
        &[map_id, str1],
    ).unwrap().unwrap();
    assert_eq!(got_same, val as u64);

    let got_distinct = invoke_native(
        &mut vm,
        "java/util/concurrent/ConcurrentHashMap",
        "get",
        "LL",
        None,
        false,
        &[map_id, str2],
    ).unwrap().unwrap();
    assert_eq!(got_distinct, 0);
}

#[test]
fn test_short_buffer_operations() {
    let mut vm = Vm::new();
    let short_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("S"),
        data: ArrayData::Short(vec![0i16; 4]),
    });
    let sbuf = invoke_native(
        &mut vm,
        "java/nio/ShortBuffer",
        "wrap",
        "L",
        Some("([S)Ljava/nio/ShortBuffer;"),
        true,
        &[short_arr],
    ).unwrap().unwrap() as u32;

    let pos0 = invoke_native(
        &mut vm,
        "java/nio/ShortBuffer",
        "position",
        "I",
        Some("()I"),
        false,
        &[sbuf],
    ).unwrap().unwrap() as u32;
    assert_eq!(pos0, 0);

    let _ = invoke_native(
        &mut vm,
        "java/nio/ShortBuffer",
        "put",
        "LS",
        Some("(S)Ljava/nio/ShortBuffer;"),
        false,
        &[sbuf, 42],
    ).unwrap().unwrap();

    let _ = invoke_native(
        &mut vm,
        "java/nio/ShortBuffer",
        "put",
        "LS",
        Some("(S)Ljava/nio/ShortBuffer;"),
        false,
        &[sbuf, 100],
    ).unwrap().unwrap();

    let pos2 = invoke_native(
        &mut vm,
        "java/nio/ShortBuffer",
        "position",
        "I",
        Some("()I"),
        false,
        &[sbuf],
    ).unwrap().unwrap() as u32;
    assert_eq!(pos2, 2);

    let _ = invoke_native(
        &mut vm,
        "java/nio/ShortBuffer",
        "position",
        "LI",
        Some("(I)Ljava/nio/Buffer;"),
        false,
        &[sbuf, 0],
    ).unwrap().unwrap();

    let v0 = invoke_native(
        &mut vm,
        "java/nio/ShortBuffer",
        "get",
        "S",
        Some("()S"),
        false,
        &[sbuf],
    ).unwrap().unwrap() as i16;
    assert_eq!(v0, 42);

    let v1 = invoke_native(
        &mut vm,
        "java/nio/ShortBuffer",
        "get",
        "S",
        Some("()S"),
        false,
        &[sbuf],
    ).unwrap().unwrap() as i16;
    assert_eq!(v1, 100);

    let bb = invoke_native(
        &mut vm,
        "java/nio/ByteBuffer",
        "allocate",
        "LI",
        Some("(I)Ljava/nio/ByteBuffer;"),
        true,
        &[8],
    ).unwrap().unwrap() as u32;

    let bb_short = invoke_native(
        &mut vm,
        "java/nio/ByteBuffer",
        "asShortBuffer",
        "L",
        Some("()Ljava/nio/ShortBuffer;"),
        false,
        &[bb],
    ).unwrap().unwrap() as u32;

    let _ = invoke_native(
        &mut vm,
        "java/nio/ShortBuffer",
        "put",
        "LS",
        Some("(S)Ljava/nio/ShortBuffer;"),
        false,
        &[bb_short, 0x1234],
    ).unwrap().unwrap();

    let _ = invoke_native(
        &mut vm,
        "java/nio/ShortBuffer",
        "position",
        "LI",
        Some("(I)Ljava/nio/Buffer;"),
        false,
        &[bb_short, 0],
    ).unwrap().unwrap();

    let read_back = invoke_native(
        &mut vm,
        "java/nio/ShortBuffer",
        "get",
        "S",
        Some("()S"),
        false,
        &[bb_short],
    ).unwrap().unwrap() as i16;
    assert_eq!(read_back, 0x1234);
}

#[test]
fn test_abstract_collection_operations() {
    let mut vm = Vm::new();
    let coll_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let empty = invoke_native(
        &mut vm,
        "java/util/AbstractCollection",
        "isEmpty",
        "Z",
        Some("()Z"),
        false,
        &[coll_id],
    ).unwrap().unwrap() as u32;
    assert_eq!(empty, 1);

    let elem = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/Object;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let _ = invoke_native(
        &mut vm,
        "java/util/AbstractCollection",
        "add",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[coll_id, elem],
    ).unwrap().unwrap();

    let not_empty = invoke_native(
        &mut vm,
        "java/util/AbstractCollection",
        "isEmpty",
        "Z",
        Some("()Z"),
        false,
        &[coll_id],
    ).unwrap().unwrap() as u32;
    assert_eq!(not_empty, 0);

    let sz = invoke_native(
        &mut vm,
        "java/util/AbstractCollection",
        "size",
        "I",
        Some("()I"),
        false,
        &[coll_id],
    ).unwrap().unwrap() as u32;
    assert_eq!(sz, 1);

    let map_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/HashMap;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let map_empty = invoke_native(
        &mut vm,
        "java/util/AbstractMap",
        "isEmpty",
        "Z",
        Some("()Z"),
        false,
        &[map_id],
    ).unwrap().unwrap() as u32;
    assert_eq!(map_empty, 1);
}

#[test]
fn test_optional_operations() {
    let mut vm = Vm::new();
    let opt_empty = invoke_native(
        &mut vm,
        "java/util/Optional",
        "empty",
        "L",
        Some("()Ljava/util/Optional;"),
        true,
        &[],
    ).unwrap().unwrap() as u32;

    let is_present = invoke_native(
        &mut vm,
        "java/util/Optional",
        "isPresent",
        "Z",
        Some("()Z"),
        false,
        &[opt_empty],
    ).unwrap().unwrap() as u32;
    assert_eq!(is_present, 0);

    let is_empty = invoke_native(
        &mut vm,
        "java/util/Optional",
        "isEmpty",
        "Z",
        Some("()Z"),
        false,
        &[opt_empty],
    ).unwrap().unwrap() as u32;
    assert_eq!(is_empty, 1);

    let _ = invoke_native(
        &mut vm,
        "java/util/Optional",
        "ifPresent",
        "VL",
        Some("(Ljava/util/function/Consumer;)V"),
        false,
        &[opt_empty, 0],
    ).unwrap();

    let opt_null = invoke_native(
        &mut vm,
        "java/util/Optional",
        "ofNullable",
        "LL",
        Some("(Ljava/lang/Object;)Ljava/util/Optional;"),
        true,
        &[0],
    ).unwrap().unwrap() as u32;

    let is_present_null = invoke_native(
        &mut vm,
        "java/util/Optional",
        "isPresent",
        "Z",
        Some("()Z"),
        false,
        &[opt_null],
    ).unwrap().unwrap() as u32;
    assert_eq!(is_present_null, 0);

    let obj = vm.heap.alloc_string("hello");
    let opt_obj = invoke_native(
        &mut vm,
        "java/util/Optional",
        "of",
        "LL",
        Some("(Ljava/lang/Object;)Ljava/util/Optional;"),
        true,
        &[obj],
    ).unwrap().unwrap() as u32;

    let is_present_obj = invoke_native(
        &mut vm,
        "java/util/Optional",
        "isPresent",
        "Z",
        Some("()Z"),
        false,
        &[opt_obj],
    ).unwrap().unwrap() as u32;
    assert_eq!(is_present_obj, 1);

    let got_val = invoke_native(
        &mut vm,
        "java/util/Optional",
        "get",
        "L",
        Some("()Ljava/lang/Object;"),
        false,
        &[opt_obj],
    ).unwrap().unwrap() as u32;
    assert_eq!(got_val, obj);
}

#[test]
fn test_adler32() {
    let mut vm = Vm::new();
    let adler_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/zip/Adler32;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let _ = invoke_native(
        &mut vm,
        "java/util/zip/Adler32",
        "<init>",
        "V",
        Some("()V"),
        false,
        &[adler_id],
    ).unwrap();

    let initial = invoke_native(
        &mut vm,
        "java/util/zip/Adler32",
        "getValue",
        "J",
        Some("()J"),
        false,
        &[adler_id],
    ).unwrap().unwrap();
    assert_eq!(initial, 1);

    let bytes = b"Wikipedia";
    let byte_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(bytes.iter().map(|&b| b as i8).collect()),
    });

    let _ = invoke_native(
        &mut vm,
        "java/util/zip/Adler32",
        "update",
        "VLII",
        Some("([BII)V"),
        false,
        &[adler_id, byte_arr, 0, bytes.len() as u32],
    ).unwrap();

    let val = invoke_native(
        &mut vm,
        "java/util/zip/Adler32",
        "getValue",
        "J",
        Some("()J"),
        false,
        &[adler_id],
    ).unwrap().unwrap();
    assert_eq!(val, 0x11E60398);

    let _ = invoke_native(
        &mut vm,
        "java/util/zip/Adler32",
        "reset",
        "V",
        Some("()V"),
        false,
        &[adler_id],
    ).unwrap();

    let reset_val = invoke_native(
        &mut vm,
        "java/util/zip/Adler32",
        "getValue",
        "J",
        Some("()J"),
        false,
        &[adler_id],
    ).unwrap().unwrap();
    assert_eq!(reset_val, 1);

    // Past the 5552-byte deferred-modulo chunk, fed in splits that cross
    // chunk boundaries: streaming and one-shot must agree with zlib.
    let pattern: Vec<u8> = (0..20_000usize).map(|i| (i * 31 + 7) as u8).collect();
    assert_eq!(dalvikvm::dex::adler32(&pattern), 0xa42ceb2b);
    assert_eq!(dalvikvm::dex::adler32(&pattern[..5552]), 0x2cf4cdbf);
    assert_eq!(dalvikvm::dex::adler32(&[]), 1);

    let mut off = 0;
    for chunk in [5551usize, 1, 2, 7000, 13] {
        let end = (off + chunk).min(pattern.len());
        let arr = vm.heap.alloc(DalvikObject::Array {
            element_type: dalvikvm::vm::intern_class_name("B"),
            data: ArrayData::Byte(pattern[off..end].iter().map(|&b| b as i8).collect()),
        });
        invoke_native(&mut vm, "java/util/zip/Adler32", "update", "VL", Some("([B)V"), false, &[adler_id, arr]).unwrap();
        off = end;
    }
    let arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(pattern[off..].iter().map(|&b| b as i8).collect()),
    });
    invoke_native(&mut vm, "java/util/zip/Adler32", "update", "VL", Some("([B)V"), false, &[adler_id, arr]).unwrap();

    let streamed = invoke_native(&mut vm, "java/util/zip/Adler32", "getValue", "J", Some("()J"), false, &[adler_id]).unwrap().unwrap();
    assert_eq!(streamed, 0xa42ceb2b);
}

#[test]
fn test_comparator_comparing_int() {
    let mut vm = Vm::new();
    let comp_id = invoke_native(
        &mut vm,
        "java/util/Comparator",
        "comparingInt",
        "LL",
        Some("(Ljava/util/function/ToIntFunction;)Ljava/util/Comparator;"),
        true,
        &[0],
    ).unwrap().unwrap() as u32;

    let res_less = invoke_native(
        &mut vm,
        "java/util/Comparator$Comparing",
        "compare",
        "ILL",
        Some("(Ljava/lang/Object;Ljava/lang/Object;)I"),
        false,
        &[comp_id, 10, 20],
    ).unwrap().unwrap() as i32;
    assert_eq!(res_less, -1);

    let res_greater = invoke_native(
        &mut vm,
        "java/util/Comparator$Comparing",
        "compare",
        "ILL",
        Some("(Ljava/lang/Object;Ljava/lang/Object;)I"),
        false,
        &[comp_id, 30, 15],
    ).unwrap().unwrap() as i32;
    assert_eq!(res_greater, 1);

    let res_eq = invoke_native(
        &mut vm,
        "java/util/Comparator$Comparing",
        "compare",
        "ILL",
        Some("(Ljava/lang/Object;Ljava/lang/Object;)I"),
        false,
        &[comp_id, 42, 42],
    ).unwrap().unwrap() as i32;
    assert_eq!(res_eq, 0);
}

#[test]
fn test_files_list() {
    let mut vm = Vm::new();
    let dir = std::env::temp_dir().join(format!("dalvikvm_test_files_list_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("entry.txt"), b"entry").unwrap();

    let str_id = vm.heap.alloc_string(&dir.to_string_lossy());
    let mut fields = dalvikvm::hash::InternalMap::default();
    fields.insert("path".to_string(), str_id);
    let path_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/nio/file/Path;"),
        fields: fields.into(),
    });

    let stream_id = invoke_native(
        &mut vm,
        "java/nio/file/Files",
        "list",
        "LL",
        Some("(Ljava/nio/file/Path;)Ljava/util/stream/Stream;"),
        true,
        &[path_id],
    ).unwrap().unwrap() as u32;

    let count = invoke_native(
        &mut vm,
        "java/util/stream/Stream",
        "count",
        "J",
        Some("()J"),
        false,
        &[stream_id],
    ).unwrap().unwrap();
    assert_eq!(count, 1);

    let _ = invoke_native(
        &mut vm,
        "java/util/stream/Stream",
        "close",
        "V",
        Some("()V"),
        false,
        &[stream_id],
    ).unwrap();

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn test_stream_sorted() {
    let mut vm = Vm::new();
    let s_banana = vm.heap.alloc_string("banana");
    let s_apple = vm.heap.alloc_string("apple");
    let s_cherry = vm.heap.alloc_string("cherry");

    let stream_id = vm.heap.alloc(DalvikObject::Native(dalvikvm::vm::NativeResource::Stream(
        dalvikvm::vm::StreamData::objects(vec![s_banana, s_apple, s_cherry]),
    )));

    let sorted_stream = invoke_native(
        &mut vm,
        "java/util/stream/Stream",
        "sorted",
        "L",
        Some("()Ljava/util/stream/Stream;"),
        false,
        &[stream_id],
    ).unwrap().unwrap() as u32;

    let iter_id = invoke_native(
        &mut vm,
        "java/util/stream/Stream",
        "iterator",
        "L",
        Some("()Ljava/util/Iterator;"),
        false,
        &[sorted_stream],
    ).unwrap().unwrap() as u32;

    let e0 = invoke_native(&mut vm, "java/util/Iterator", "next", "L", None, false, &[iter_id]).unwrap().unwrap() as u32;
    let e1 = invoke_native(&mut vm, "java/util/Iterator", "next", "L", None, false, &[iter_id]).unwrap().unwrap() as u32;
    let e2 = invoke_native(&mut vm, "java/util/Iterator", "next", "L", None, false, &[iter_id]).unwrap().unwrap() as u32;

    assert_eq!(e0, s_apple);
    assert_eq!(e1, s_banana);
    assert_eq!(e2, s_cherry);
}

#[test]
fn test_files_create_directories_and_output_stream() {
    let mut vm = Vm::new();
    let base_dir = std::env::temp_dir().join(format!("dalvikvm_test_create_dirs_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base_dir);
    let dir = base_dir.join("nested");
    let dir_str = dir.to_string_lossy().into_owned();

    let dir_str_id = vm.heap.alloc_string(&dir_str);
    let mut dir_fields = dalvikvm::hash::InternalMap::default();
    dir_fields.insert("path".to_string(), dir_str_id);
    let dir_path_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/nio/file/Path;"),
        fields: dir_fields.into(),
    });

    let _ = invoke_native(
        &mut vm,
        "java/nio/file/Files",
        "createDirectories",
        "LL",
        Some("(Ljava/nio/file/Path;[Ljava/nio/file/attribute/FileAttribute;)Ljava/nio/file/Path;"),
        true,
        &[dir_path_id],
    ).unwrap();

    assert!(dir.is_dir());

    let file_str = dir.join("test.txt").to_string_lossy().into_owned();
    let file_str_id = vm.heap.alloc_string(&file_str);
    let mut file_fields = dalvikvm::hash::InternalMap::default();
    file_fields.insert("path".to_string(), file_str_id);
    let file_path_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/nio/file/Path;"),
        fields: file_fields.into(),
    });

    let os_id = invoke_native(
        &mut vm,
        "java/nio/file/Files",
        "newOutputStream",
        "LL",
        Some("(Ljava/nio/file/Path;[Ljava/nio/file/OpenOption;)Ljava/io/OutputStream;"),
        true,
        &[file_path_id],
    ).unwrap().unwrap() as u32;

    let test_bytes = b"hello dex";
    let byte_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(test_bytes.iter().map(|&b| b as i8).collect()),
    });

    let _ = invoke_native(
        &mut vm,
        "java/io/OutputStream",
        "write",
        "VL",
        Some("([B)V"),
        false,
        &[os_id, byte_arr],
    ).unwrap();

    let content = std::fs::read(&file_str).unwrap();
    assert_eq!(content, test_bytes);

    std::fs::remove_dir_all(&base_dir).unwrap();
}

#[test]
fn test_files_missing_path_errors() {
    let mut vm = Vm::new();
    let base_dir = std::env::temp_dir().join(format!("dalvikvm_test_files_missing_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base_dir);
    std::fs::create_dir_all(&base_dir).unwrap();

    let missing_id = create_path(&mut vm, &base_dir.join("missing"));
    let list_err = invoke_native(&mut vm, "java/nio/file/Files", "list", "LL", Some("(Ljava/nio/file/Path;)Ljava/util/stream/Stream;"), true, &[missing_id]).unwrap_err();
    assert!(list_err.starts_with("java.nio.file.NoSuchFileException"), "{}", list_err);

    let file = base_dir.join("file.txt");
    std::fs::write(&file, b"x").unwrap();
    let under_file_id = create_path(&mut vm, &file.join("nested"));
    let create_err = invoke_native(&mut vm, "java/nio/file/Files", "createDirectories", "LL", Some("(Ljava/nio/file/Path;[Ljava/nio/file/attribute/FileAttribute;)Ljava/nio/file/Path;"), true, &[under_file_id]).unwrap_err();
    assert!(create_err.contains("Exception"), "{}", create_err);

    let orphan_id = create_path(&mut vm, &base_dir.join("missing").join("out.txt"));
    let stream_err = invoke_native(&mut vm, "java/nio/file/Files", "newOutputStream", "LL", Some("(Ljava/nio/file/Path;[Ljava/nio/file/OpenOption;)Ljava/io/OutputStream;"), true, &[orphan_id]).unwrap_err();
    assert!(stream_err.starts_with("java.nio.file.NoSuchFileException"), "{}", stream_err);

    std::fs::remove_dir_all(&base_dir).unwrap();
}

#[test]
fn test_custom_collection_and_abstract_collection_dispatch() {
    let mut vm = Vm::new();
    let coll_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let elem1 = vm.heap.alloc_string("item1");
    let elem2 = vm.heap.alloc_string("item2");

    let _ = invoke_native(
        &mut vm,
        "java/util/AbstractCollection",
        "add",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[coll_id, elem1],
    ).unwrap().unwrap();

    let _ = invoke_native(
        &mut vm,
        "java/util/AbstractCollection",
        "add",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[coll_id, elem2],
    ).unwrap().unwrap();

    let arr = invoke_native(
        &mut vm,
        "java/util/AbstractCollection",
        "toArray",
        "L",
        Some("()[Ljava/lang/Object;"),
        false,
        &[coll_id],
    ).unwrap().unwrap() as u32;

    match vm.heap.get(arr) {
        Some(DalvikObject::Array { data: ArrayData::Object(items), .. }) => {
            assert_eq!(items.len(), 2);
            assert_eq!(items[0], elem1);
            assert_eq!(items[1], elem2);
        }
        _ => panic!("Expected Object array"),
    }

    let has_item1 = invoke_native(
        &mut vm,
        "java/util/AbstractCollection",
        "contains",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[coll_id, elem1],
    ).unwrap().unwrap() as u32;
    assert_eq!(has_item1, 1);
}

#[test]
fn test_arrays_sort() {
    use dalvikvm::native::invoke_native;
    let mut vm = Vm::new();
    let arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("[I"),
        data: ArrayData::Int(vec![5, 2, 8, 1, 9]),
    });

    let res = invoke_native(&mut vm, "java/util/Arrays", "sort", "V[I", None, true, &[arr_id]);
    assert!(res.is_ok());

    if let Some(DalvikObject::Array { data: ArrayData::Int(items), .. }) = vm.heap.get(arr_id) {
        assert_eq!(items, &[1, 2, 5, 8, 9]);
    } else {
        panic!("Expected int array");
    }

    let s1 = vm.heap.alloc_string("banana");
    let s2 = vm.heap.alloc_string("apple");
    let s3 = vm.heap.alloc_string("cherry");
    let obj_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("[Ljava/lang/String;"),
        data: ArrayData::Object(vec![s1, s2, s3]),
    });

    let res_obj = invoke_native(
        &mut vm,
        "java/util/Arrays",
        "sort",
        "V[Ljava/lang/Object;",
        None,
        true,
        &[obj_arr],
    );
    assert!(res_obj.is_ok());

    if let Some(DalvikObject::Array { data: ArrayData::Object(items), .. }) = vm.heap.get(obj_arr) {
        assert_eq!(items, &[s2, s1, s3]);
    } else {
        panic!("Expected object array");
    }
}

#[test]
fn test_arraylist_set() {
    use dalvikvm::native::invoke_native;
    let mut vm = Vm::new();
    let list_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let s1 = vm.heap.alloc_string("first");
    let s2 = vm.heap.alloc_string("second");
    let s3 = vm.heap.alloc_string("replacement");

    let _ = invoke_native(
        &mut vm,
        "java/util/ArrayList",
        "add",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[list_id, s1],
    ).unwrap();
    let _ = invoke_native(
        &mut vm,
        "java/util/ArrayList",
        "add",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[list_id, s2],
    ).unwrap();

    let old_res = invoke_native(
        &mut vm,
        "java/util/ArrayList",
        "set",
        "LIL",
        Some("(ILjava/lang/Object;)Ljava/lang/Object;"),
        false,
        &[list_id, 1, s3],
    ).unwrap().unwrap() as u32;

    assert_eq!(old_res, s2);

    let get_res = invoke_native(
        &mut vm,
        "java/util/ArrayList",
        "get",
        "LI",
        Some("(I)Ljava/lang/Object;"),
        false,
        &[list_id, 1],
    ).unwrap().unwrap() as u32;

    assert_eq!(get_res, s3);
}

#[test]
fn test_arraylist_sublist() {
    use dalvikvm::native::invoke_native;
    let mut vm = Vm::new();
    let list_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let s0 = vm.heap.alloc_string("zero");
    let s1 = vm.heap.alloc_string("one");
    let s2 = vm.heap.alloc_string("two");
    let s3 = vm.heap.alloc_string("three");

    for s in [s0, s1, s2, s3] {
        let _ = invoke_native(
            &mut vm,
            "java/util/ArrayList",
            "add",
            "ZL",
            Some("(Ljava/lang/Object;)Z"),
            false,
            &[list_id, s],
        ).unwrap();
    }

    let sub_id = invoke_native(
        &mut vm,
        "java/util/ArrayList",
        "subList",
        "LII",
        Some("(II)Ljava/util/List;"),
        false,
        &[list_id, 1, 3],
    ).unwrap().unwrap() as u32;

    let sub_size = invoke_native(
        &mut vm,
        "java/util/ArrayList",
        "size",
        "I",
        Some("()I"),
        false,
        &[sub_id],
    ).unwrap().unwrap() as u32;

    assert_eq!(sub_size, 2);

    let elem0 = invoke_native(
        &mut vm,
        "java/util/ArrayList",
        "get",
        "LI",
        Some("(I)Ljava/lang/Object;"),
        false,
        &[sub_id, 0],
    ).unwrap().unwrap() as u32;
    assert_eq!(elem0, s1);

    let elem1 = invoke_native(
        &mut vm,
        "java/util/ArrayList",
        "get",
        "LI",
        Some("(I)Ljava/lang/Object;"),
        false,
        &[sub_id, 1],
    ).unwrap().unwrap() as u32;
    assert_eq!(elem1, s2);
}

#[test]
fn test_atomic_operations() {
    let mut vm = Vm::new();
    let int_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/concurrent/atomic/AtomicInteger;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    invoke_native(
        &mut vm,
        "java/util/concurrent/atomic/AtomicInteger",
        "<init>",
        "VI",
        Some("(I)V"),
        false,
        &[int_id, 10],
    ).unwrap();

    let inc = invoke_native(
        &mut vm,
        "java/util/concurrent/atomic/AtomicInteger",
        "getAndIncrement",
        "I",
        Some("()I"),
        false,
        &[int_id],
    ).unwrap().unwrap();
    assert_eq!(inc, 10);

    let cur = invoke_native(
        &mut vm,
        "java/util/concurrent/atomic/AtomicInteger",
        "get",
        "I",
        Some("()I"),
        false,
        &[int_id],
    ).unwrap().unwrap();
    assert_eq!(cur, 11);

    let bool_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/concurrent/atomic/AtomicBoolean;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    invoke_native(
        &mut vm,
        "java/util/concurrent/atomic/AtomicBoolean",
        "<init>",
        "VZ",
        Some("(Z)V"),
        false,
        &[bool_id, 0],
    ).unwrap();

    let cas = invoke_native(
        &mut vm,
        "java/util/concurrent/atomic/AtomicBoolean",
        "compareAndSet",
        "ZZZ",
        Some("(ZZ)Z"),
        false,
        &[bool_id, 0, 1],
    ).unwrap().unwrap();
    assert_eq!(cas, 1);

    let cur_b = invoke_native(
        &mut vm,
        "java/util/concurrent/atomic/AtomicBoolean",
        "get",
        "Z",
        Some("()Z"),
        false,
        &[bool_id],
    ).unwrap().unwrap();
    assert_eq!(cur_b, 1);
}

#[test]
fn test_thread_pool_executor_and_locks() {
    use dalvikvm::native::invoke_native;
    use dalvikvm::vm::{DalvikObject, Vm};
    let mut vm = Vm::new();
    let pool_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/concurrent/ThreadPoolExecutor;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let shutdown_res = invoke_native(
        &mut vm,
        "java/util/concurrent/ThreadPoolExecutor",
        "shutdownNow",
        "V",
        Some("()V"),
        false,
        &[pool_id],
    );
    assert!(shutdown_res.is_ok());

    let rw_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/concurrent/locks/ReentrantReadWriteLock;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let lock_id = invoke_native(
        &mut vm,
        "java/util/concurrent/locks/ReentrantReadWriteLock",
        "readLock",
        "L",
        Some("()Ljava/util/concurrent/locks/Lock;"),
        false,
        &[rw_id],
    ).unwrap().unwrap() as u32;
    assert_ne!(lock_id, 0);

    let lock_res = invoke_native(
        &mut vm,
        "java/util/concurrent/locks/Lock",
        "lock",
        "V",
        Some("()V"),
        false,
        &[lock_id],
    );
    assert!(lock_res.is_ok());

    let phaser_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/concurrent/Phaser;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let phaser_init = invoke_native(
        &mut vm,
        "java/util/concurrent/Phaser",
        "<init>",
        "VI",
        Some("(I)V"),
        false,
        &[phaser_id, 1],
    );
    assert!(phaser_init.is_ok());
    let phaser_res = invoke_native(
        &mut vm,
        "java/util/concurrent/Phaser",
        "arriveAndAwaitAdvance",
        "I",
        Some("()I"),
        false,
        &[phaser_id],
    );
    assert_eq!(phaser_res.unwrap().unwrap(), 1);
    let phaser_null = invoke_native(
        &mut vm,
        "java/util/concurrent/Phaser",
        "arriveAndAwaitAdvance",
        "I",
        Some("()I"),
        false,
        &[0],
    );
    assert!(phaser_null.is_err());
}

#[test]
fn test_field_generic_type_and_type_name() {
    use dalvikvm::native::invoke_native;
    use dalvikvm::native::lang::annotation::sig_to_type_name;
    use dalvikvm::vm::{DalvikObject, Vm};
    let sig = "Ljava/util/List<Lcom/android/apksig/internal/asn1/Asn1OpaqueObject;>;";
    let formatted = sig_to_type_name(sig);
    assert_eq!(formatted, "java.util.List<com.android.apksig.internal.asn1.Asn1OpaqueObject>");

    let mut vm = Vm::new();
    let tn_id = vm.heap.alloc_string(&formatted);
    let mut pfields = dalvikvm::hash::InternalMap::default();
    pfields.insert("typeName".to_string(), tn_id);
    let pt_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/reflect/ParameterizedType;"),
        fields: pfields.into(),
    });

    let mut ffields = dalvikvm::hash::InternalMap::default();
    ffields.insert("genericType".to_string(), pt_id);
    let field_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/reflect/Field;"),
        fields: ffields.into(),
    });

    let gt_id = invoke_native(
        &mut vm,
        "java/lang/reflect/Field",
        "getGenericType",
        "L",
        Some("()Ljava/lang/reflect/Type;"),
        false,
        &[field_id],
    ).unwrap().unwrap() as u32;
    assert_eq!(gt_id, pt_id);

    let res_name_id = invoke_native(
        &mut vm,
        "java/lang/reflect/Type",
        "getTypeName",
        "L",
        Some("()Ljava/lang/String;"),
        false,
        &[gt_id],
    ).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(res_name_id), Some("java.util.List<com.android.apksig.internal.asn1.Asn1OpaqueObject>"));
}

#[test]
fn test_x500_principal_encoded() {
    use dalvikvm::native::invoke_native;
    use dalvikvm::vm::{ArrayData, DalvikObject, Vm};
    let mut vm = Vm::new();
    // Valid X.501 Name DER for CN=abc; the JDK rejects a bare
    // PrintableString sequence as an X500Principal encoding.
    let der_bytes = vec![
        0x30i8, 0x0e, 0x31, 0x0c, 0x30, 0x0a, 0x06, 0x03, 0x55, 0x04, 0x03, 0x13, 0x03, 0x61, 0x62,
        0x63,
    ];
    let arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(der_bytes),
    });

    let p_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljavax/security/auth/x500/X500Principal;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });

    let init_res = invoke_native(
        &mut vm,
        "javax/security/auth/x500/X500Principal",
        "<init>",
        "V[B",
        Some("([B)V"),
        false,
        &[p_id, arr_id],
    );
    assert!(init_res.is_ok());

    let enc_id = invoke_native(
        &mut vm,
        "javax/security/auth/x500/X500Principal",
        "getEncoded",
        "[B",
        Some("()[B"),
        false,
        &[p_id],
    ).unwrap().unwrap() as u32;
    assert_eq!(enc_id, arr_id);

    let eq = invoke_native(
        &mut vm,
        "javax/security/auth/x500/X500Principal",
        "equals",
        "ZL",
        Some("(Ljava/lang/Object;)Z"),
        false,
        &[p_id, p_id],
    ).unwrap().unwrap();
    assert_eq!(eq, 1);
}

#[test]
fn test_sortedmap_methods() {
    let mut vm = Vm::new();
    let map_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/SortedMap;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let k = vm.heap.alloc_string("k1");
    let v = vm.heap.alloc_string("v1");

    // Test putIfAbsent on SortedMap
    let put_res = invoke_native(
        &mut vm,
        "java/util/SortedMap",
        "putIfAbsent",
        "LLL",
        Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
        false,
        &[map_id, k, v],
    );
    assert!(put_res.is_ok());

    // Verify key was actually inserted
    let get_res = invoke_native(
        &mut vm,
        "java/util/SortedMap",
        "get",
        "LL",
        Some("(Ljava/lang/Object;)Ljava/lang/Object;"),
        false,
        &[map_id, k],
    );
    assert_eq!(get_res, Ok(Some(v as u64)));
}

#[test]
fn test_properties_get_set_load() {
    let mut vm = Vm::new();
    let props_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/Properties;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let k = vm.heap.alloc_string("foo");
    let v = vm.heap.alloc_string("bar");
    let missing_k = vm.heap.alloc_string("missing");
    let def_v = vm.heap.alloc_string("default_val");

    // 1. setProperty
    let set_res = invoke_native(
        &mut vm,
        "java/util/Properties",
        "setProperty",
        "LLL",
        Some("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/Object;"),
        false,
        &[props_id, k, v],
    );
    assert!(set_res.is_ok());

    // 2. getProperty (single arg)
    let get_res = invoke_native(
        &mut vm,
        "java/util/Properties",
        "getProperty",
        "LL",
        Some("(Ljava/lang/String;)Ljava/lang/String;"),
        false,
        &[props_id, k],
    );
    assert_eq!(get_res, Ok(Some(v as u64)));

    // 3. getProperty missing returns null (0)
    let missing_res = invoke_native(
        &mut vm,
        "java/util/Properties",
        "getProperty",
        "LL",
        Some("(Ljava/lang/String;)Ljava/lang/String;"),
        false,
        &[props_id, missing_k],
    );
    assert_eq!(missing_res, Ok(Some(0)));

    // 4. getProperty with default returns default_val
    let def_res = invoke_native(
        &mut vm,
        "java/util/Properties",
        "getProperty",
        "LLL",
        Some("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
        false,
        &[props_id, missing_k, def_v],
    );
    assert_eq!(def_res, Ok(Some(def_v as u64)));

    // 5. load from ByteArrayInputStream
    let content = b"# comment line\nhello=world\ncolon:separated\n";
    let i8_bytes: Vec<i8> = content.iter().map(|&b| b as i8).collect();
    let arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(i8_bytes),
    });
    let mut sfields = dalvikvm::hash::InternalMap::default();
    sfields.insert("buf".to_string(), arr_id);
    sfields.insert("pos".to_string(), 0);
    sfields.insert("count".to_string(), content.len() as u32);
    let stream_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/io/ByteArrayInputStream;"),
        fields: sfields.into(),
    });

    let load_res = invoke_native(
        &mut vm,
        "java/util/Properties",
        "load",
        "VL",
        Some("(Ljava/io/InputStream;)V"),
        false,
        &[props_id, stream_id],
    );
    assert_eq!(load_res, Ok(None));

    let k_hello = vm.heap.alloc_string("hello");
    let get_hello = invoke_native(
        &mut vm,
        "java/util/Properties",
        "getProperty",
        "LL",
        Some("(Ljava/lang/String;)Ljava/lang/String;"),
        false,
        &[props_id, k_hello],
    ).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(get_hello), Some("world"));

    let k_colon = vm.heap.alloc_string("colon");
    let get_colon = invoke_native(
        &mut vm,
        "java/util/Properties",
        "getProperty",
        "LL",
        Some("(Ljava/lang/String;)Ljava/lang/String;"),
        false,
        &[props_id, k_colon],
    ).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(get_colon), Some("separated"));
}

#[test]
fn test_file_get_absolute_file() {
    let mut vm = Vm::new();
    let path_str = vm.heap.alloc_string("sub/file.txt");
    let mut f = dalvikvm::hash::InternalMap::default();
    f.insert("path".to_string(), path_str);
    let file_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/io/File;"),
        fields: f.into(),
    });

    let res = invoke_native(
        &mut vm,
        "java/io/File",
        "getAbsoluteFile",
        "L",
        Some("()Ljava/io/File;"),
        false,
        &[file_id],
    );
    let abs_file_id = res.unwrap().unwrap() as u32;
    assert_ne!(abs_file_id, 0);

    let get_path_res = invoke_native(
        &mut vm,
        "java/io/File",
        "getPath",
        "L",
        Some("()Ljava/lang/String;"),
        false,
        &[abs_file_id],
    );
    let p_id = get_path_res.unwrap().unwrap() as u32;
    let path_val = vm.heap.get_string(p_id).unwrap();
    assert!(path_val.ends_with("sub/file.txt"));
    assert!(std::path::Path::new(path_val).is_absolute());
}

#[test]
fn test_field_get_set_byte_short_char() {
    let mut vm = Vm::new();
    let name_id = vm.heap.alloc_string("byteField");
    let byte_class_id = vm.heap.alloc(DalvikObject::Class("B".to_string()));
    let target_class_id = vm.heap.alloc(DalvikObject::Class("Lcom/example/Test;".to_string()));

    let mut field_map = dalvikvm::hash::InternalMap::default();
    field_map.insert("name".to_string(), name_id);
    field_map.insert("declaringClass".to_string(), target_class_id);
    field_map.insert("type".to_string(), byte_class_id);
    field_map.insert("modifiers".to_string(), 0x0001);

    let field_obj = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/reflect/Field;"),
        fields: field_map.into(),
    });

    let mut target_fields = dalvikvm::hash::InternalMap::default();
    target_fields.insert("byteField".to_string(), 42);
    let target_obj = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Lcom/example/Test;"),
        fields: target_fields.into(),
    });

    // 1. Field.get(target_obj) should return a boxed Byte object, NOT raw int 42
    let val_id = invoke_native(
        &mut vm,
        "java/lang/reflect/Field",
        "get",
        "LL",
        Some("(Ljava/lang/Object;)Ljava/lang/Object;"),
        false,
        &[field_obj, target_obj],
    ).unwrap().unwrap() as u32;

    match vm.heap.get(val_id) {
        Some(DalvikObject::Instance { class_name, fields }) => {
            assert_eq!(&**class_name, "Ljava/lang/Byte;");
            assert_eq!(fields.get("value"), Some(&42));
        }
        _ => panic!("Expected boxed Ljava/lang/Byte;, got: {:?}", vm.heap.get(val_id)),
    }

    // 2. Field.set(target_obj, Byte.valueOf(99))
    let mut bfields = dalvikvm::hash::InternalMap::default();
    bfields.insert("value".to_string(), 99);
    let byte_obj = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/Byte;"),
        fields: bfields.into(),
    });
    let _ = invoke_native(
        &mut vm,
        "java/lang/reflect/Field",
        "set",
        "VLL",
        Some("(Ljava/lang/Object;Ljava/lang/Object;)V"),
        false,
        &[field_obj, target_obj, byte_obj],
    );

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_obj) {
        assert_eq!(fields.get("byteField"), Some(&99));
    } else {
        panic!("target_obj not found");
    }
}

#[test]
fn test_system_map_library_name() {
    let mut vm = Vm::new();
    let name_id = vm.heap.alloc_string("native-crypto");

    let res = invoke_native(
        &mut vm,
        "java/lang/System",
        "mapLibraryName",
        "LL",
        Some("(Ljava/lang/String;)Ljava/lang/String;"),
        true,
        &[name_id],
    );
    let mapped_id = res.unwrap().unwrap() as u32;
    assert_ne!(mapped_id, 0);
    assert_eq!(vm.heap.get_string(mapped_id), Some("libnative-crypto.so"));

    let sec_res = invoke_native(
        &mut vm,
        "java/lang/System",
        "getSecurityManager",
        "L",
        Some("()Ljava/lang/SecurityManager;"),
        true,
        &[],
    );
    assert_eq!(sec_res, Ok(Some(0)));
    assert!(!vm.unimplemented_natives.contains_key("java.lang.System.getSecurityManager()Ljava/lang/SecurityManager;"));
}

#[test]
fn test_boolean_get_boolean() {
    let mut vm = Vm::new();
    vm.properties.insert("my.flag".to_string(), "true".to_string());
    vm.properties.insert("other.flag".to_string(), "false".to_string());

    let k_true = vm.heap.alloc_string("my.flag");
    let k_false = vm.heap.alloc_string("other.flag");
    let k_missing = vm.heap.alloc_string("missing.flag");

    let r_true = invoke_native(
        &mut vm,
        "java/lang/Boolean",
        "getBoolean",
        "ZL",
        Some("(Ljava/lang/String;)Z"),
        true,
        &[k_true],
    );
    assert_eq!(r_true, Ok(Some(1)));

    let r_false = invoke_native(
        &mut vm,
        "java/lang/Boolean",
        "getBoolean",
        "ZL",
        Some("(Ljava/lang/String;)Z"),
        true,
        &[k_false],
    );
    assert_eq!(r_false, Ok(Some(0)));

    let r_missing = invoke_native(
        &mut vm,
        "java/lang/Boolean",
        "getBoolean",
        "ZL",
        Some("(Ljava/lang/String;)Z"),
        true,
        &[k_missing],
    );
    assert_eq!(r_missing, Ok(Some(0)));
}

#[test]
fn test_enum_value_of() {
    let mut vm = Vm::new();
    let class_desc = "Lcom/example/MyEnum;";
    let class_id = vm.heap.alloc(DalvikObject::Class(class_desc.to_string()));

    let const_name = vm.heap.alloc_string("FOO");
    let enum_val_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name(class_desc),
        fields: [("name".to_string(), const_name), ("ordinal".to_string(), 0)].into_iter().collect(),
    });
    vm.set_static_field(class_desc, "FOO", enum_val_id as u64);

    let res = invoke_native(
        &mut vm,
        "java/lang/Enum",
        "valueOf",
        "LLL",
        Some("(Ljava/lang/Class;Ljava/lang/String;)Ljava/lang/Enum;"),
        true,
        &[class_id, const_name],
    );
    assert_eq!(res, Ok(Some(enum_val_id as u64)));
}

#[test]
fn test_security_provider_put_get() {
    let mut vm = Vm::new();
    let prov_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/security/Provider;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let k = vm.heap.alloc_string("MessageDigest.SHA-256");
    let v = vm.heap.alloc_string("org.conscrypt.OpenSSLMessageDigestJDK$SHA256");

    let put_res = invoke_native(
        &mut vm,
        "java/security/Provider",
        "put",
        "LLL",
        Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
        false,
        &[prov_id, k, v],
    );
    assert!(put_res.is_ok());

    let get_res = invoke_native(
        &mut vm,
        "java/security/Provider",
        "get",
        "LL",
        Some("(Ljava/lang/Object;)Ljava/lang/Object;"),
        false,
        &[prov_id, k],
    );
    assert_eq!(get_res, Ok(Some(v as u64)));
}

#[test]
fn test_access_controller_do_privileged_null() {
    let mut vm = Vm::new();
    let res = invoke_native(
        &mut vm,
        "java/security/AccessController",
        "doPrivileged",
        "LL",
        Some("(Ljava/security/PrivilegedAction;)Ljava/lang/Object;"),
        true,
        &[0],
    );
    assert!(res.is_err());
}

#[test]
fn test_system_load_and_object_clinit() {
    let mut vm = Vm::new();
    let lib_name = vm.heap.alloc_string("conscrypt_jni");

    let load_res = invoke_native(
        &mut vm,
        "java/lang/System",
        "loadLibrary",
        "VL",
        Some("(Ljava/lang/String;)V"),
        true,
        &[lib_name],
    );
    assert_eq!(load_res, Err("java.lang.UnsatisfiedLinkError: no conscrypt_jni in java.library.path".to_string()));
    assert!(!vm.unimplemented_natives.contains_key("java.lang.System.loadLibrary(Ljava/lang/String;)V"));

    let clinit_res = invoke_native(
        &mut vm,
        "java/lang/Object",
        "<clinit>",
        "V",
        Some("()V"),
        true,
        &[],
    );
    assert_eq!(clinit_res, Ok(None));
    assert!(!vm.unimplemented_natives.contains_key("java.lang.Object.<clinit>()V"));
}

fn alloc_instance(vm: &mut Vm, class: &str) -> u32 {
    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name(class),
        fields: dalvikvm::hash::InternalMap::default().into(),
    })
}

#[test]
fn test_coll_state_equals_hash_clone() {
    let mut vm = Vm::new();
    let a = vm.heap.alloc_string("alpha");
    let b = vm.heap.alloc_string("beta");

    let list1 = alloc_instance(&mut vm, "Ljava/util/ArrayList;");
    let list2 = alloc_instance(&mut vm, "Ljava/util/LinkedList;");

    for (class, list) in [("java/util/ArrayList", list1), ("java/util/LinkedList", list2)] {
        let _ = invoke_native(&mut vm, class, "add", "ZL", None, false, &[list, a]);
        let _ = invoke_native(&mut vm, class, "add", "ZL", None, false, &[list, b]);
    }

    assert_eq!(invoke_native(&mut vm, "java/util/ArrayList", "equals", "ZL", None, false, &[list1, list2]), Ok(Some(1)));
    let list_hash1 = invoke_native(&mut vm, "java/util/ArrayList", "hashCode", "I", None, false, &[list1]);
    let list_hash2 = invoke_native(&mut vm, "java/util/LinkedList", "hashCode", "I", None, false, &[list2]);
    assert_eq!(list_hash1, list_hash2);
    assert_ne!(list_hash1, Ok(Some(1)));

    let cloned = invoke_native(&mut vm, "java/lang/Object", "clone", "L", None, false, &[list1]).unwrap().unwrap() as u32;
    let _ = invoke_native(&mut vm, "java/util/ArrayList", "add", "ZL", None, false, &[cloned, a]);
    assert_eq!(invoke_native(&mut vm, "java/util/ArrayList", "size", "I", None, false, &[list1]), Ok(Some(2)));
    assert_eq!(invoke_native(&mut vm, "java/util/ArrayList", "size", "I", None, false, &[cloned]), Ok(Some(3)));

    let map1 = alloc_instance(&mut vm, "Ljava/util/HashMap;");
    let map2 = alloc_instance(&mut vm, "Ljava/util/LinkedHashMap;");
    vm.map_put(map1, a, b);
    vm.map_put(map1, b, a);
    vm.map_put(map2, b, a);
    vm.map_put(map2, a, b);

    assert_eq!(invoke_native(&mut vm, "java/util/HashMap", "equals", "ZL", None, false, &[map1, map2]), Ok(Some(1)));
    assert_eq!(
        invoke_native(&mut vm, "java/util/HashMap", "hashCode", "I", None, false, &[map1]),
        invoke_native(&mut vm, "java/util/LinkedHashMap", "hashCode", "I", None, false, &[map2])
    );

    let set1 = alloc_instance(&mut vm, "Ljava/util/HashSet;");
    let set2 = alloc_instance(&mut vm, "Ljava/util/LinkedHashSet;");
    vm.set_add(set1, a);
    vm.set_add(set1, b);
    vm.set_add(set2, b);
    vm.set_add(set2, a);

    assert_eq!(invoke_native(&mut vm, "java/util/HashSet", "equals", "ZL", None, false, &[set1, set2]), Ok(Some(1)));
    assert_eq!(
        invoke_native(&mut vm, "java/util/HashSet", "hashCode", "I", None, false, &[set1]),
        invoke_native(&mut vm, "java/util/LinkedHashSet", "hashCode", "I", None, false, &[set2])
    );
}

#[test]
fn test_gc_weak_hash_map_prunes_dead_keys() {
    let mut vm = Vm::new();
    let weak_map = alloc_instance(&mut vm, "Ljava/util/WeakHashMap;");
    let live_key = alloc_instance(&mut vm, "Ljava/lang/Object;");
    let dead_key = alloc_instance(&mut vm, "Ljava/lang/Object;");
    let value = vm.heap.alloc_string("value");
    vm.map_put(weak_map, live_key, value);
    vm.map_put(weak_map, dead_key, value);
    assert_eq!(vm.map_size(weak_map), 2);

    vm.static_fields.entry("test".to_string()).or_default().insert("weak_map".to_string(), weak_map as u64);
    vm.static_fields.entry("test".to_string()).or_default().insert("live_key".to_string(), live_key as u64);

    for _ in 0..9000 {
        alloc_instance(&mut vm, "Ljava/lang/Object;");
    }

    vm.collect_garbage();

    assert_eq!(vm.map_size(weak_map), 1);
    assert_eq!(vm.map_get(weak_map, live_key), Some(value));
}

#[test]
fn test_weak_soft_phantom_reference_gc() {
    let mut vm = Vm::new();
    let queue = alloc_instance(&mut vm, "Ljava/lang/ref/ReferenceQueue;");
    let weak_referent = alloc_instance(&mut vm, "Ljava/lang/Object;");
    let soft_referent = alloc_instance(&mut vm, "Ljava/lang/Object;");
    let phantom_referent = alloc_instance(&mut vm, "Ljava/lang/Object;");
    let weak = alloc_instance(&mut vm, "Ljava/lang/ref/WeakReference;");
    let soft = alloc_instance(&mut vm, "Ljava/lang/ref/SoftReference;");
    let phantom = alloc_instance(&mut vm, "Ljava/lang/ref/PhantomReference;");
    invoke_native(&mut vm, "java/lang/ref/WeakReference", "<init>", "VLL", None, false, &[weak, weak_referent, queue]).unwrap();
    invoke_native(&mut vm, "java/lang/ref/SoftReference", "<init>", "VLL", None, false, &[soft, soft_referent, queue]).unwrap();
    invoke_native(&mut vm, "java/lang/ref/PhantomReference", "<init>", "VLL", None, false, &[phantom, phantom_referent, queue]).unwrap();

    assert!(invoke_native(&mut vm, "java/lang/Object", "clone", "L", None, false, &[weak]).is_err());

    let manual_queue = alloc_instance(&mut vm, "Ljava/lang/ref/ReferenceQueue;");
    let manual_referent = alloc_instance(&mut vm, "Ljava/lang/Object;");
    let manual = alloc_instance(&mut vm, "Ljava/lang/ref/WeakReference;");
    invoke_native(&mut vm, "java/lang/ref/WeakReference", "<init>", "VLL", None, false, &[manual, manual_referent, manual_queue]).unwrap();
    assert_eq!(invoke_native(&mut vm, "java/lang/ref/WeakReference", "enqueue", "Z", None, false, &[manual]), Ok(Some(1)));
    assert_eq!(invoke_native(&mut vm, "java/lang/ref/WeakReference", "get", "L", None, false, &[manual]), Ok(Some(manual_referent as u64)));
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(manual_queue) {
        fields.insert("queue_count".to_string(), u32::MAX);
        fields.insert("referent".to_string(), 12345);
    }
    assert_eq!(invoke_native(&mut vm, "java/lang/ref/ReferenceQueue", "poll", "L", None, false, &[manual_queue]), Ok(Some(manual as u64)));
    assert_eq!(invoke_native(&mut vm, "java/lang/ref/ReferenceQueue", "poll", "L", None, false, &[manual_queue]), Ok(Some(0)));
    assert_eq!(invoke_native(&mut vm, "java/lang/ref/WeakReference", "isEnqueued", "Z", None, false, &[manual]), Ok(Some(0)));
    assert_eq!(invoke_native(&mut vm, "java/lang/ref/WeakReference", "enqueue", "Z", None, false, &[manual]), Ok(Some(0)));
    assert_eq!(invoke_native(&mut vm, "java/lang/ref/Reference", "get", "L", None, false, &[phantom]), Ok(Some(0)));

    for (name, id) in [("queue", queue), ("weak", weak), ("soft", soft), ("phantom", phantom)] {
        vm.static_fields.entry("test".to_string()).or_default().insert(name.to_string(), id as u64);
    }
    for _ in 0..9000 {
        alloc_instance(&mut vm, "Ljava/lang/Object;");
    }
    vm.collect_garbage();

    assert_eq!(invoke_native(&mut vm, "java/lang/ref/WeakReference", "get", "L", None, false, &[weak]), Ok(Some(0)));
    assert_eq!(invoke_native(&mut vm, "java/lang/ref/SoftReference", "get", "L", None, false, &[soft]), Ok(Some(soft_referent as u64)));
    assert_eq!(invoke_native(&mut vm, "java/lang/ref/PhantomReference", "isEnqueued", "Z", None, false, &[phantom]), Ok(Some(1)));
    assert!(vm.heap.get(phantom_referent).is_some());
    let first = invoke_native(&mut vm, "java/lang/ref/ReferenceQueue", "poll", "L", None, false, &[queue]).unwrap().unwrap() as u32;
    let second = invoke_native(&mut vm, "java/lang/ref/ReferenceQueue", "poll", "L", None, false, &[queue]).unwrap().unwrap() as u32;
    assert!((first == weak && second == phantom) || (first == phantom && second == weak));
}

#[test]
fn test_native_dispatch_receiver_spoofing() {
    let mut vm = Vm::new();
    let fake = alloc_instance(&mut vm, "Lcom/example/Fake;");
    let key = vm.heap.alloc_string("key");
    let value = vm.heap.alloc_string("value");
    for (class, method, args) in [
        ("java/util/HashMap", "put", vec![fake, key, value]),
        ("java/net/InetAddress", "isLoopbackAddress", vec![fake]),
        ("java/lang/ref/WeakReference", "<init>", vec![fake, value, 0]),
        ("java/lang/ref/WeakReference", "get", vec![fake]),
        ("java/lang/String", "length", vec![fake]),
    ] {
        let err = invoke_native(&mut vm, class, method, "L", None, false, &args).unwrap_err();
        assert!(err.contains("IncompatibleClassChangeError"), "{} {} {}", class, method, err);
    }

    let linked = alloc_instance(&mut vm, "Ljava/util/LinkedHashMap;");
    invoke_native(&mut vm, "java/util/HashMap", "put", "L", None, false, &[linked, key, value]).unwrap();
    assert_eq!(invoke_native(&mut vm, "java/util/HashMap", "get", "L", None, false, &[linked, key]), Ok(Some(value as u64)));

    let inet4 = alloc_instance(&mut vm, "Ljava/net/Inet4Address;");
    assert!(invoke_native(&mut vm, "java/net/InetAddress", "isLoopbackAddress", "Z", None, false, &[inet4]).is_ok());

    let put_body = dalvikvm::native::bodies::registered_body("java/util/HashMap", "put", Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"), Some(false)).unwrap();
    let put_sig = Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;");
    assert!(put_body(&mut vm, &dalvikvm::native::NativeIdentity::new("java/util/HashMap", "put", "", put_sig, false), &[fake, key, value], 0).is_err());
    assert!(put_body(&mut vm, &dalvikvm::native::NativeIdentity::new("java/util/HashMap", "put", "", put_sig, false), &[linked, key, value], 0).is_ok());
    assert!(dalvikvm::native::bodies::registered_body("java/lang/String", "length", Some("(I)I"), Some(false)).is_none());
    assert!(dalvikvm::native::bodies::registered_body("java/lang/String", "length", Some("()I"), Some(false)).is_some());
}

#[test]
fn test_coll_presence_equals_hash() {
    use dalvikvm::native::common::{object_hash, objects_equal};
    let mut vm = Vm::new();
    let a = vm.heap.alloc_string("alpha");
    let b = vm.heap.alloc_string("beta");

    let list = alloc_instance(&mut vm, "Ljava/util/ArrayList;");
    let vector = alloc_instance(&mut vm, "Ljava/util/Vector;");
    let stack = alloc_instance(&mut vm, "Ljava/util/Stack;");
    let bag = alloc_instance(&mut vm, "Ltest/Bag;");

    for (class, id) in [("java/util/ArrayList", list), ("java/util/Vector", vector), ("java/util/Stack", stack)] {
        invoke_native(&mut vm, class, "add", "ZL", None, false, &[id, a]).unwrap();
        invoke_native(&mut vm, class, "add", "ZL", None, false, &[id, b]).unwrap();
        assert!(objects_equal(&vm, list, id));
        assert_eq!(object_hash(&vm, list), object_hash(&vm, id));
    }
    if let Some(dalvikvm::vm::DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(bag) {
        fields.insert("elem_0".to_string(), a);
        fields.insert("elem_1".to_string(), b);
    }
    assert!(objects_equal(&vm, list, bag));
    assert_eq!(object_hash(&vm, list), object_hash(&vm, bag));

    assert_ne!(object_hash(&vm, list), 0);
    assert_eq!(
        invoke_native(&mut vm, "java/util/Vector", "hashCode", "I", None, false, &[vector]),
        invoke_native(&mut vm, "java/util/ArrayList", "hashCode", "I", None, false, &[list])
    );

    let reversed = alloc_instance(&mut vm, "Ltest/Bag;");
    if let Some(dalvikvm::vm::DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(reversed) {
        fields.insert("elem_0".to_string(), b);
        fields.insert("elem_1".to_string(), a);
    }
    assert!(!objects_equal(&vm, list, reversed));
    assert_ne!(object_hash(&vm, list), object_hash(&vm, reversed));

    let registry = alloc_instance(&mut vm, "Ltest/Registry;");
    let map = alloc_instance(&mut vm, "Ljava/util/HashMap;");
    vm.map_put(registry, a, b);
    vm.map_put(map, a, b);
    assert!(objects_equal(&vm, registry, map));
    assert_eq!(object_hash(&vm, registry), object_hash(&vm, map));
    assert_eq!(invoke_native(&mut vm, "java/util/HashMap", "equals", "ZL", None, false, &[map, registry]), Ok(Some(1)));

    let group = alloc_instance(&mut vm, "Ltest/Group;");
    let set = alloc_instance(&mut vm, "Ljava/util/HashSet;");
    vm.set_add(group, a);
    vm.set_add(group, b);
    vm.set_add(set, b);
    vm.set_add(set, a);
    assert!(objects_equal(&vm, group, set));
    assert_eq!(object_hash(&vm, group), object_hash(&vm, set));
    assert!(!objects_equal(&vm, group, list));

    let empty_vector = alloc_instance(&mut vm, "Ljava/util/Vector;");
    let empty_list = alloc_instance(&mut vm, "Ljava/util/ArrayList;");
    let _ = invoke_native(&mut vm, "java/util/Vector", "<init>", "V", None, false, &[empty_vector]);
    let _ = invoke_native(&mut vm, "java/util/ArrayList", "<init>", "V", None, false, &[empty_list]);
    assert!(objects_equal(&vm, empty_vector, empty_list));
    assert_eq!(object_hash(&vm, empty_vector), object_hash(&vm, empty_list));

    let plain = alloc_instance(&mut vm, "Ljava/lang/Object;");
    assert!(!objects_equal(&vm, empty_list, plain));
}

#[test]
fn test_coll_equals_distinct_equal_and_hash_collision() {
    let mut vm = Vm::new();
    let keys1: Vec<u32> = ["alpha", "Aa", "BB", "gamma"].iter().map(|s| vm.heap.alloc_string(s)).collect();
    let keys2: Vec<u32> = ["gamma", "BB", "Aa", "alpha"].iter().map(|s| vm.heap.alloc_string(s)).collect();
    let vals1: Vec<u32> = ["1", "2", "3", "4"].iter().map(|s| vm.heap.alloc_string(s)).collect();
    let vals2: Vec<u32> = ["4", "3", "2", "1"].iter().map(|s| vm.heap.alloc_string(s)).collect();

    let map1 = alloc_instance(&mut vm, "Ljava/util/HashMap;");
    let map2 = alloc_instance(&mut vm, "Ljava/util/HashMap;");

    for i in 0..4 {
        vm.map_put(map1, keys1[i], vals1[i]);
        vm.map_put(map2, keys2[i], vals2[i]);
    }

    assert_eq!(invoke_native(&mut vm, "java/util/HashMap", "equals", "ZL", None, false, &[map1, map2]), Ok(Some(1)));

    let wrong_val = vm.heap.alloc_string("9");
    vm.map_put(map2, keys2[0], wrong_val);
    assert_eq!(invoke_native(&mut vm, "java/util/HashMap", "equals", "ZL", None, false, &[map1, map2]), Ok(Some(0)));

    let set1 = alloc_instance(&mut vm, "Ljava/util/HashSet;");
    let set2 = alloc_instance(&mut vm, "Ljava/util/HashSet;");

    for i in 0..4 {
        vm.set_add(set1, keys1[i]);
        vm.set_add(set2, keys2[i]);
    }

    assert_eq!(invoke_native(&mut vm, "java/util/HashSet", "equals", "ZL", None, false, &[set1, set2]), Ok(Some(1)));

    let other = vm.heap.alloc_string("delta");
    vm.set_remove(set2, keys2[0]);
    vm.set_add(set2, other);
    assert_eq!(invoke_native(&mut vm, "java/util/HashSet", "equals", "ZL", None, false, &[set1, set2]), Ok(Some(0)));
}

#[test]
fn test_coll_equals_integer_keys_reversed() {
    let mut vm = Vm::new();
    let n = 64u32;
    let val = vm.heap.alloc_string("v");
    let map1 = alloc_instance(&mut vm, "Ljava/util/HashMap;");
    let map2 = alloc_instance(&mut vm, "Ljava/util/HashMap;");
    let set1 = alloc_instance(&mut vm, "Ljava/util/HashSet;");
    let set2 = alloc_instance(&mut vm, "Ljava/util/HashSet;");

    for i in 0..n {
        let key = vm.heap.integer_value_of(i);
        vm.map_put(map1, key, val);
        vm.set_add(set1, key);
    }

    for i in (0..n).rev() {
        let key = alloc_instance(&mut vm, "Ljava/lang/Integer;");
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(key) {
            fields.insert("value".to_string(), i);
        }
        vm.map_put(map2, key, val);
        vm.set_add(set2, key);
    }

    assert_eq!(invoke_native(&mut vm, "java/util/HashMap", "equals", "ZL", None, false, &[map1, map2]), Ok(Some(1)));
    assert_eq!(invoke_native(&mut vm, "java/util/HashSet", "equals", "ZL", None, false, &[set1, set2]), Ok(Some(1)));

    let missing = vm.heap.integer_value_of(n + 1000);
    let zero = vm.heap.integer_value_of(0);
    vm.set_remove(set2, zero);
    vm.set_add(set2, missing);
    assert_eq!(invoke_native(&mut vm, "java/util/HashSet", "equals", "ZL", None, false, &[set1, set2]), Ok(Some(0)));
}

#[test]
fn test_sorted_set_lookup_respects_comparator_field() {
    let mut vm = Vm::new();
    let set = alloc_instance(&mut vm, "Ljava/util/TreeSet;");
    let apple = vm.heap.alloc_string("apple");
    let banana = vm.heap.alloc_string("banana");
    let orange = vm.heap.alloc_string("orange");

    for elem in [orange, apple, banana] {
        assert!(vm.set_add(set, elem));
    }

    assert!(vm.set_contains(set, apple));

    let reverse = invoke_native(&mut vm, "java/util/Comparator", "reverseOrder", "L", None, true, &[]).unwrap().unwrap() as u32;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(set) {
        fields.insert("comparator".to_string(), reverse);
    }

    assert!(!vm.set_contains(set, apple), "sorted lookup must not use natural order once a comparator field is present");
}

#[test]
fn test_declared_field_equality_hash_clone() {
    use dalvikvm::native::common::{object_hash, objects_equal};
    let mut vm = Vm::new();
    let make_point = |vm: &mut Vm, x: u32, y: u32| {
        let mut fields = dalvikvm::hash::InternalMap::default();
        fields.insert("x".to_string(), x);
        fields.insert("y".to_string(), y);
        vm.heap.alloc(DalvikObject::Instance {
            class_name: dalvikvm::vm::intern_class_name("Ltest/Point;"),
            fields: fields.into(),
        })
    };
    let a = make_point(&mut vm, 3, 4);
    let b = make_point(&mut vm, 3, 4);
    let c = make_point(&mut vm, 3, 5);

    assert!(objects_equal(&vm, a, b));
    assert_eq!(object_hash(&vm, a), object_hash(&vm, b));
    assert!(!objects_equal(&vm, a, c));

    let cloned = invoke_native(&mut vm, "java/lang/Object", "clone", "L", None, false, &[a]).unwrap().unwrap() as u32;
    assert!(objects_equal(&vm, a, cloned));

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cloned) {
        fields.insert("x".to_string(), 9);
    }

    assert!(objects_equal(&vm, a, b), "mutating the clone must not change the original");
    assert!(!objects_equal(&vm, a, cloned));
}

#[test]
fn test_intern_copy_not_aliased_to_source_string() {
    let mut vm = Vm::new();
    let source = vm.heap.alloc_string("intern-alias-check");
    let interned = vm.intern_string_id(source);
    assert_ne!(interned, source, "interning must copy so later mutation cannot change the interned string");

    assert!(vm.heap.append_str_to_string(source, "-mutated"));
    assert_eq!(vm.heap.get_string(interned), Some("intern-alias-check"));

    let again_source = vm.heap.alloc_string("intern-alias-check");
    assert_eq!(vm.intern_string_id(again_source), interned);
}

#[test]
fn test_builder_append_resolves_string_instance() {
    let mut vm = Vm::new();
    let value = vm.heap.alloc_string("world");
    let mut fields = dalvikvm::hash::InternalMap::default();
    fields.insert("value".to_string(), value);
    let string_instance = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/String;"),
        fields: fields.into(),
    });
    let dst = vm.heap.alloc_string("hello ");

    assert!(vm.heap.append_to_string(dst, string_instance));
    assert_eq!(vm.heap.get_string(dst), Some("hello world"));
}

// Security fail-closed regressions: unknown algorithms must throw instead
// of silently downgrading, and key material must come from the OS RNG.

fn sec_bytes(vm: &mut Vm, bytes: &[u8]) -> u32 {
    vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(bytes.iter().map(|&b| b as i8).collect()),
    })
}

fn sec_read_bytes(vm: &Vm, id: u32) -> Vec<u8> {
    match vm.heap.get(id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.iter().map(|&x| x as u8).collect(),
        _ => panic!("expected byte array"),
    }
}

fn sec_get_instance(vm: &mut Vm, class: &str, algo: &str) -> Result<Option<u64>, String> {
    let algo_id = vm.heap.alloc_string(algo);
    invoke_native(vm, class, "getInstance", "L", Some("(Ljava/lang/String;)Ljava/lang/Object;"), true, &[algo_id])
}

fn sec_hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn sec_cipher_unknown_algo_or_mode_throws() {
    let mut vm = Vm::new();

    for trans in ["DES", "DES/CBC/PKCS5Padding", "ChaCha20", "AES/GCM/NoPadding", "AES/CTR/NoPadding", "AES/CFB/PKCS5Padding", "AES/OFB/NoPadding", "AESWrap", "PBEWithMD5AndDES", ""] {
        let err = sec_get_instance(&mut vm, "javax/crypto/Cipher", trans).unwrap_err();
        assert!(err.contains("NoSuchAlgorithmException"), "{trans}: {err}");
    }

    let err = sec_get_instance(&mut vm, "javax/crypto/Cipher", "AES/CBC/ISO10126Padding").unwrap_err();
    assert!(err.contains("NoSuchPaddingException"), "{err}");

    for trans in ["AES", "AES/ECB/PKCS5Padding", "AES/ECB/NoPadding", "AES/CBC/PKCS5Padding", "AES/CBC/NoPadding", "RSA", "RSA/ECB/PKCS1Padding"] {
        assert!(sec_get_instance(&mut vm, "javax/crypto/Cipher", trans).is_ok(), "{trans}");
    }
}

#[test]
fn sec_cipher_aes_roundtrip_and_cbc_decrypt_needs_iv() {
    let mut vm = Vm::new();
    let key_arr = sec_bytes(&mut vm, &[7u8; 16]);
    let algo_id = vm.heap.alloc_string("AES");
    let key_spec = alloc_instance(&mut vm, "Ljavax/crypto/spec/SecretKeySpec;");
    invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "<init>", "V", None, false, &[key_spec, key_arr, algo_id]).unwrap();

    let cipher = sec_get_instance(&mut vm, "javax/crypto/Cipher", "AES/ECB/PKCS5Padding").unwrap().unwrap() as u32;
    invoke_native(&mut vm, "javax/crypto/Cipher", "init", "V", None, false, &[cipher, 1, key_spec]).unwrap();
    let plain = sec_bytes(&mut vm, b"hello secret world");
    let ct_id = invoke_native(&mut vm, "javax/crypto/Cipher", "doFinal", "L", None, false, &[cipher, plain]).unwrap().unwrap() as u32;
    let ct = sec_read_bytes(&vm, ct_id);
    assert_ne!(ct, b"hello secret world".to_vec());

    invoke_native(&mut vm, "javax/crypto/Cipher", "init", "V", None, false, &[cipher, 2, key_spec]).unwrap();
    let ct_arr = sec_bytes(&mut vm, &ct);
    let pt_id = invoke_native(&mut vm, "javax/crypto/Cipher", "doFinal", "L", None, false, &[cipher, ct_arr]).unwrap().unwrap() as u32;
    assert_eq!(sec_read_bytes(&vm, pt_id), b"hello secret world".to_vec());

    let cbc = sec_get_instance(&mut vm, "javax/crypto/Cipher", "AES/CBC/PKCS5Padding").unwrap().unwrap() as u32;
    let err = invoke_native(&mut vm, "javax/crypto/Cipher", "init", "V", None, false, &[cbc, 2, key_spec]).unwrap_err();
    assert!(err.contains("InvalidAlgorithmParameterException"), "{err}");
}

#[test]
fn sec_digest_and_mac_unknown_algo_throws() {
    let mut vm = Vm::new();

    for algo in ["SHA3-256", "BLAKE2b-256", "SHA-512/256", ""] {
        let err = sec_get_instance(&mut vm, "java/security/MessageDigest", algo).unwrap_err();
        assert!(err.contains("NoSuchAlgorithmException"), "{algo}: {err}");
    }

    for algo in ["MD5", "SHA-1", "SHA-224", "SHA-256", "SHA-384", "SHA-512"] {
        assert!(sec_get_instance(&mut vm, "java/security/MessageDigest", algo).is_ok(), "{algo}");
    }

    for algo in ["HmacSHA3-256", "CMAC", "HmacRIPEMD160", ""] {
        let err = sec_get_instance(&mut vm, "javax/crypto/Mac", algo).unwrap_err();
        assert!(err.contains("NoSuchAlgorithmException"), "{algo}: {err}");
    }

    let mac = sec_get_instance(&mut vm, "javax/crypto/Mac", "HmacSHA256").unwrap().unwrap() as u32;
    let empty_arr = sec_bytes(&mut vm, &[]);
    let algo_id = vm.heap.alloc_string("HmacSHA256");
    let empty_key = alloc_instance(&mut vm, "Ljavax/crypto/spec/SecretKeySpec;");
    invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "<init>", "V", None, false, &[empty_key, empty_arr, algo_id]).unwrap();
    let err = invoke_native(&mut vm, "javax/crypto/Mac", "init", "V", None, false, &[mac, empty_key]).unwrap_err();
    assert!(err.contains("InvalidKeyException"), "{err}");
}

#[test]
fn sec_signature_algo_arg_and_unknown_throws() {
    let mut vm = Vm::new();

    let sig = sec_get_instance(&mut vm, "java/security/Signature", "SHA512withRSA").unwrap().unwrap() as u32;
    let algo_id = invoke_native(&mut vm, "java/security/Signature", "getAlgorithm", "L", None, false, &[sig]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(algo_id), Some("SHA512withRSA"));

    for algo in ["SHA256withECDSA", "MD5withRSA", "Ed25519", ""] {
        let err = sec_get_instance(&mut vm, "java/security/Signature", algo).unwrap_err();
        assert!(err.contains("NoSuchAlgorithmException"), "{algo}: {err}");
    }
}

#[test]
fn sec_pbkdf2_actually_derives() {
    let mut vm = Vm::new();

    let err = sec_get_instance(&mut vm, "javax/crypto/SecretKeyFactory", "PBEWithMD5AndDES").unwrap_err();
    assert!(err.contains("NoSuchAlgorithmException"), "{err}");

    let factory = sec_get_instance(&mut vm, "javax/crypto/SecretKeyFactory", "PBKDF2WithHmacSHA1").unwrap().unwrap() as u32;
    let pw_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("C"),
        data: ArrayData::Char("password".chars().map(|c| c as u16).collect()),
    });
    let salt_arr = sec_bytes(&mut vm, b"salt");
    let spec = alloc_instance(&mut vm, "Ljavax/crypto/spec/PBEKeySpec;");
    invoke_native(&mut vm, "javax/crypto/spec/PBEKeySpec", "<init>", "V", Some("([C[BII)V"), false, &[spec, pw_arr, salt_arr, 1, 160]).unwrap();

    let key = invoke_native(&mut vm, "javax/crypto/SecretKeyFactory", "generateSecret", "L", None, false, &[factory, spec]).unwrap().unwrap() as u32;
    assert_ne!(key, spec);
    let enc_id = invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "getEncoded", "L", None, false, &[key]).unwrap().unwrap() as u32;
    assert_eq!(sec_read_bytes(&vm, enc_id), sec_hex("0c60c80f961f0e71f3a9b524af6012062fe037a6"));
}

#[test]
fn sec_securerandom_os_entropy_and_unknown_throws() {
    let mut vm = Vm::new();

    let err = sec_get_instance(&mut vm, "java/security/SecureRandom", "FooPRNG").unwrap_err();
    assert!(err.contains("NoSuchAlgorithmException"), "{err}");

    let mut outputs = Vec::new();
    for _ in 0..2 {
        let sr = sec_get_instance(&mut vm, "java/security/SecureRandom", "SHA1PRNG").unwrap().unwrap() as u32;
        let arr = sec_bytes(&mut vm, &[0u8; 32]);
        invoke_native(&mut vm, "java/security/SecureRandom", "nextBytes", "V", None, false, &[sr, arr]).unwrap();
        outputs.push(sec_read_bytes(&vm, arr));

        let seed_id = invoke_native(&mut vm, "java/security/SecureRandom", "generateSeed", "L", None, false, &[sr, 32]).unwrap().unwrap() as u32;
        outputs.push(sec_read_bytes(&vm, seed_id));
    }

    assert!(outputs.iter().all(|o| o.len() == 32 && o.iter().any(|&b| b != 0)));
    assert_ne!(outputs[0], outputs[2]);
    assert_ne!(outputs[1], outputs[3]);

    let mut seeded = Vec::new();
    for _ in 0..2 {
        let sr = sec_get_instance(&mut vm, "java/security/SecureRandom", "SHA1PRNG").unwrap().unwrap() as u32;
        invoke_native(&mut vm, "java/security/SecureRandom", "setSeed", "V", Some("(J)V"), false, &[sr, 42, 0]).unwrap();
        let arr = sec_bytes(&mut vm, &[0u8; 16]);
        invoke_native(&mut vm, "java/security/SecureRandom", "nextBytes", "V", None, false, &[sr, arr]).unwrap();
        seeded.push(sec_read_bytes(&vm, arr));
    }

    assert_eq!(seeded[0], seeded[1], "seeded SHA1PRNG stays deterministic");
}

#[test]
fn sec_keygenerator_and_cbc_iv_from_os_rng() {
    let mut vm = Vm::new();

    let err = sec_get_instance(&mut vm, "javax/crypto/KeyGenerator", "FooCipher").unwrap_err();
    assert!(err.contains("NoSuchAlgorithmException"), "{err}");

    let mut keys = Vec::new();
    for _ in 0..2 {
        let kg = sec_get_instance(&mut vm, "javax/crypto/KeyGenerator", "AES").unwrap().unwrap() as u32;
        invoke_native(&mut vm, "javax/crypto/KeyGenerator", "init", "V", Some("(I)V"), false, &[kg, 256]).unwrap();
        let key = invoke_native(&mut vm, "javax/crypto/KeyGenerator", "generateKey", "L", None, false, &[kg]).unwrap().unwrap() as u32;
        let enc_id = invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "getEncoded", "L", None, false, &[key]).unwrap().unwrap() as u32;
        keys.push(sec_read_bytes(&vm, enc_id));
    }

    assert!(keys.iter().all(|k| k.len() == 32));
    assert_ne!(keys[0], keys[1]);

    let kg = sec_get_instance(&mut vm, "javax/crypto/KeyGenerator", "DES").unwrap().unwrap() as u32;
    let key = invoke_native(&mut vm, "javax/crypto/KeyGenerator", "generateKey", "L", None, false, &[kg]).unwrap().unwrap() as u32;
    let enc_id = invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "getEncoded", "L", None, false, &[key]).unwrap().unwrap() as u32;
    assert_eq!(sec_read_bytes(&vm, enc_id).len(), 8);

    let key_arr = sec_bytes(&mut vm, &[7u8; 16]);
    let algo_id = vm.heap.alloc_string("AES");
    let key_spec = alloc_instance(&mut vm, "Ljavax/crypto/spec/SecretKeySpec;");
    invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "<init>", "V", None, false, &[key_spec, key_arr, algo_id]).unwrap();

    let mut ivs = Vec::new();
    for _ in 0..2 {
        let cipher = sec_get_instance(&mut vm, "javax/crypto/Cipher", "AES/CBC/PKCS5Padding").unwrap().unwrap() as u32;
        invoke_native(&mut vm, "javax/crypto/Cipher", "init", "V", None, false, &[cipher, 1, key_spec]).unwrap();
        let iv_id = invoke_native(&mut vm, "javax/crypto/Cipher", "getIV", "L", None, false, &[cipher]).unwrap().unwrap() as u32;
        ivs.push(sec_read_bytes(&vm, iv_id));
    }

    assert!(ivs.iter().all(|iv| iv.len() == 16));
    assert_ne!(ivs[0], ivs[1]);
}

#[test]
fn sec_certificate_verify_and_validity_fail_closed() {
    let mut vm = Vm::new();
    let cert_der = sec_hex("30820307308201efa0030201020214243969d532351c5c6eb52c592d0e69eab52e9df1300d06092a864886f70d01010b050030133111300f06035504030c087365632d74657374301e170d3236313231333134323834375a170d3336313231303134323834375a30133111300f06035504030c087365632d7465737430820122300d06092a864886f70d01010105000382010f003082010a0282010100b96c0a394f1406774e2ad5e3c444ddd10c5347cce6ff4810edf780e109e11aff30335cf640793dda536e517001f873724c6fac57d74f77c5eada750c9a2e1b2b1e53c53bcff132d6b11b9f767d5877370c91610b3a67fa25ab1e5d3558db4ae6e6c30dea9037e2a268f0fe8d32de6ac61d1087d2f2f03f42be6e7ba7aa9e8aabe91fce602fb69b6c6705add77e24c47902c6afc6accb0b4eda46ad3d530dad90ca386e89a95529df3ed8c3b0bc6e4acee3b4e3bbb40fbd5baffff9eb2e46383aaf0b49e3eed899ed6229c4d1e2b89f7d1477109b3af389521966372db45cc6a7ab71b886e6e73e4ece67c1c0d629bbfaa94107ed0e0d94b2b835a60430a9f0fb0203010001a3533051301d0603551d0e04160414fafff395ffd8efbeffe71c8d7625afff95a7a607301f0603551d23041830168014fafff395ffd8efbeffe71c8d7625afff95a7a607300f0603551d130101ff040530030101ff300d06092a864886f70d01010b05000382010100454758c1d3899a92ba0625b9a9e70b9a20d597ad0f885dec64c1ee7a57296335bc3e6787bdd3c86965b4251a6e120adf0e9ba3ae8a9f602a99333b54874d80a4507a3f5fce99f955fe12da35d9253a87a30f2ab36b1ec9f8c12dadfc2638d28c9e00ceeec732e76bdbc520f157077836dd1f9e3138f50efc5433d8a89d3f84a4cf2dcfcdcf8d78e11192600a0fb3e177fc8bf2c55f45d74448890dd9edaebca25442b2d7ab2a9fd45787308f58d9b6381bdcf9d8d05256d9c11038b0b9392047e2c2f7f85ea0889a9f0fc05c26a44ebba1ff164e74afeac811ffe5bbe8c584634eb45b2314bccd25989aa4011bb468b3c55b965d969e87321f7464e627654c57");
    let pub_der = sec_hex("30820122300d06092a864886f70d01010105000382010f003082010a0282010100b96c0a394f1406774e2ad5e3c444ddd10c5347cce6ff4810edf780e109e11aff30335cf640793dda536e517001f873724c6fac57d74f77c5eada750c9a2e1b2b1e53c53bcff132d6b11b9f767d5877370c91610b3a67fa25ab1e5d3558db4ae6e6c30dea9037e2a268f0fe8d32de6ac61d1087d2f2f03f42be6e7ba7aa9e8aabe91fce602fb69b6c6705add77e24c47902c6afc6accb0b4eda46ad3d530dad90ca386e89a95529df3ed8c3b0bc6e4acee3b4e3bbb40fbd5baffff9eb2e46383aaf0b49e3eed899ed6229c4d1e2b89f7d1477109b3af389521966372db45cc6a7ab71b886e6e73e4ece67c1c0d629bbfaa94107ed0e0d94b2b835a60430a9f0fb0203010001");

    let make_cert = |vm: &mut Vm, der: &[u8]| {
        let enc_id = sec_bytes(vm, der);
        let cert = alloc_instance(vm, "Ljava/security/cert/X509Certificate;");
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(cert) {
            fields.insert("encoded".to_string(), enc_id);
        }

        cert
    };

    let pub_arr = sec_bytes(&mut vm, &pub_der);
    let pubkey = alloc_instance(&mut vm, "Ljava/security/interfaces/RSAPublicKey;");
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(pubkey) {
        fields.insert("encoded".to_string(), pub_arr);
    }

    let cert = make_cert(&mut vm, &cert_der);
    invoke_native(&mut vm, "java/security/cert/Certificate", "verify", "V", None, false, &[cert, pubkey]).unwrap();
    invoke_native(&mut vm, "java/security/cert/X509Certificate", "checkValidity", "V", None, false, &[cert]).unwrap();

    let future_ms: u64 = 4102444800000;
    let date = alloc_instance(&mut vm, "Ljava/util/Date;");
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(date) {
        fields.insert("time_low".to_string(), future_ms as u32);
        fields.insert("time_high".to_string(), (future_ms >> 32) as u32);
    }

    let err = invoke_native(&mut vm, "java/security/cert/X509Certificate", "checkValidity", "V", None, false, &[cert, date]).unwrap_err();
    assert!(err.contains("CertificateExpiredException"), "{err}");

    let mut tampered = cert_der.clone();
    *tampered.last_mut().unwrap() ^= 0xff;
    let bad_cert = make_cert(&mut vm, &tampered);
    assert!(invoke_native(&mut vm, "java/security/cert/Certificate", "verify", "V", None, false, &[bad_cert, pubkey]).is_err());

    let garbage = make_cert(&mut vm, &[1, 2, 3]);
    assert!(invoke_native(&mut vm, "java/security/cert/Certificate", "verify", "V", None, false, &[garbage, pubkey]).is_err());
    assert!(invoke_native(&mut vm, "java/security/cert/X509Certificate", "checkValidity", "V", None, false, &[garbage]).is_err());
}


fn thrsec_instance(vm: &mut Vm, class_name: &str, fields: &[(&str, u32)]) -> u32 {
    let mut map = dalvikvm::hash::InternalMap::default();
    for (name, value) in fields {
        map.insert(name.to_string(), *value);
    }

    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name(class_name),
        fields: map.into(),
    })
}

fn thrsec_field_value(vm: &Vm, id: u32, name: &str) -> u32 {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(name).copied().unwrap_or(0),
        _ => 0,
    }
}

#[test]
fn thrsec_guest_thread_panic_releases_gil() {
    let handle = std::thread::spawn(|| {
        dalvikvm::threading::run_guest_thread(|| panic!("thrsec deliberate panic"));
    });

    handle.join().unwrap();
    dalvikvm::threading::acquire();
    dalvikvm::threading::release();
}

#[test]
fn thrsec_daemon_thread_joined_by_join_all() {
    let mut vm = Vm::new();
    let thread_id = thrsec_instance(&mut vm, "Ljava/lang/Thread;", &[("daemon", 1), ("started", 0), ("alive", 0), ("target", 0)]);
    invoke_native(&mut vm, "java/lang/Thread", "start", "V", None, false, &[thread_id]).unwrap();
    dalvikvm::threading::join_all_threads();
    assert_eq!(thrsec_field_value(&vm, thread_id, "done"), 1);
    assert_eq!(thrsec_field_value(&vm, thread_id, "alive"), 0);
}

#[test]
fn thrsec_reflection_native_state_protected() {
    let mut vm = Vm::new();
    let secret_id = vm.heap.alloc_string("secret-key-material");
    let cipher_id = thrsec_instance(&mut vm, "Ljavax/crypto/Cipher;", &[("key", secret_id)]);
    let class_id = vm.get_or_create_class_object("Ljavax/crypto/Cipher;");
    let name_id = vm.heap.alloc_string("key");

    let declared = invoke_native(&mut vm, "java/lang/Class", "getDeclaredField", "LL", None, false, &[class_id, name_id]);
    assert!(declared.unwrap_err().contains("NoSuchFieldException"), "native-state field must not be reflected");

    let type_id = vm.get_or_create_class_object("Ljava/lang/Object;");
    let field_id = thrsec_instance(&mut vm, "Ljava/lang/reflect/Field;", &[("name", name_id), ("declaringClass", class_id), ("type", type_id), ("modifiers", 1)]);
    let got = invoke_native(&mut vm, "java/lang/reflect/Field", "get", "LL", None, false, &[field_id, cipher_id]);
    assert!(got.unwrap_err().contains("IllegalAccessException"), "forged Field must not read native state");

    let replacement_id = vm.heap.alloc_string("attacker");
    let set = invoke_native(&mut vm, "java/lang/reflect/Field", "set", "VLL", None, false, &[field_id, cipher_id, replacement_id]);
    assert!(set.unwrap_err().contains("IllegalAccessException"), "forged Field must not write native state");
    assert_eq!(thrsec_field_value(&vm, cipher_id, "key"), secret_id);
}

#[test]
fn thrsec_reflection_missing_member_throws() {
    let mut vm = Vm::new();
    let dex_bytes = std::fs::read("tests/fixtures/ReflectionBehavior.dex").unwrap();
    let dex = dalvikvm::dex::DexFile::parse(&dex_bytes).unwrap();
    vm.dex_files.push(std::sync::Arc::new(dex));
    let class_id = vm.get_or_create_class_object("LReflectionBehavior$Target;");

    let missing_field = vm.heap.alloc_string("noSuchFieldXyz");
    let res = invoke_native(&mut vm, "java/lang/Class", "getDeclaredField", "LL", None, false, &[class_id, missing_field]);
    assert!(res.unwrap_err().contains("NoSuchFieldException"));

    let real_field = vm.heap.alloc_string("pubField");
    let res = invoke_native(&mut vm, "java/lang/Class", "getDeclaredField", "LL", None, false, &[class_id, real_field]);
    assert!(res.unwrap().unwrap() != 0, "declared field must still reflect");

    let empty_params = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("Ljava/lang/Class;"),
        data: ArrayData::Object(Vec::new()),
    });

    let missing_method = vm.heap.alloc_string("noSuchMethodXyz");
    let res = invoke_native(&mut vm, "java/lang/Class", "getDeclaredMethod", "LLL", None, false, &[class_id, missing_method, empty_params]);
    assert!(res.unwrap_err().contains("NoSuchMethodException"));

    let real_method = vm.heap.alloc_string("getPriv");
    let res = invoke_native(&mut vm, "java/lang/Class", "getDeclaredMethod", "LLL", None, false, &[class_id, real_method, empty_params]);
    assert!(res.unwrap().unwrap() != 0, "declared method must still reflect");
}

#[test]
fn thrsec_resource_path_cannot_escape_classpath() {
    let base = std::env::temp_dir().join(format!("thrsec-resource-{}", std::process::id()));
    let classpath = base.join("cp");
    std::fs::create_dir_all(&classpath).unwrap();
    std::fs::write(base.join("secret.txt"), "outside").unwrap();
    std::fs::write(classpath.join("ok.txt"), "inside").unwrap();

    let mut vm = Vm::new();
    vm.properties.insert("java.class.path".to_string(), classpath.to_string_lossy().to_string());

    let escape = vm.heap.alloc_string("../secret.txt");
    let res = invoke_native(&mut vm, "java/lang/ClassLoader", "getSystemResourceAsStream", "LL", None, true, &[escape]).unwrap();
    assert_eq!(res, Some(0), "resource path must not escape the classpath root");

    let ok = vm.heap.alloc_string("ok.txt");
    let res = invoke_native(&mut vm, "java/lang/ClassLoader", "getSystemResourceAsStream", "LL", None, true, &[ok]).unwrap();
    assert!(res.unwrap() != 0, "resource inside the classpath must still load");

    std::fs::remove_dir_all(&base).unwrap();
}

#[test]
fn thrsec_socket_handles_random_and_scoped() {
    let mut vm = Vm::new();
    let server_id = thrsec_instance(&mut vm, "Ljava/net/ServerSocket;", &[]);
    invoke_native(&mut vm, "java/net/ServerSocket", "<init>", "VI", None, false, &[server_id, 0]).unwrap();
    let port = thrsec_field_value(&vm, server_id, "port");
    assert!(port != 0);
    let server_handle = thrsec_field_value(&vm, server_id, "handle");
    assert!(server_handle > 1, "handle must not be a small sequential id");

    let socket_id = thrsec_instance(&mut vm, "Ljava/net/Socket;", &[]);
    let host_id = vm.heap.alloc_string("127.0.0.1");
    invoke_native(&mut vm, "java/net/Socket", "<init>", "VLI", None, false, &[socket_id, host_id, port]).unwrap();
    let socket_handle = thrsec_field_value(&vm, socket_id, "handle");
    assert!(socket_handle != 0 && socket_handle != server_handle);
    assert!(socket_handle.abs_diff(server_handle) > 1, "handles must not be sequential");

    let mut other_vm = Vm::new();
    let forged_stream = thrsec_instance(&mut other_vm, "Ljava/net/SocketInputStream;", &[("socket_handle", socket_handle)]);
    let read = invoke_native(&mut other_vm, "java/net/SocketInputStream", "read", "I", None, false, &[forged_stream]);
    assert!(read.is_err(), "a handle from another Vm must not resolve");

    let forged_socket = thrsec_instance(&mut other_vm, "Ljava/net/Socket;", &[("handle", socket_handle)]);
    invoke_native(&mut other_vm, "java/net/Socket", "close", "V", None, false, &[forged_socket]).unwrap();

    let out_stream = invoke_native(&mut vm, "java/net/Socket", "getOutputStream", "L", None, false, &[socket_id]).unwrap().unwrap() as u32;
    let payload = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(vec![42]),
    });

    invoke_native(&mut vm, "java/net/SocketOutputStream", "write", "VL", None, false, &[out_stream, payload]).unwrap();
    invoke_native(&mut vm, "java/net/Socket", "close", "V", None, false, &[socket_id]).unwrap();
    invoke_native(&mut vm, "java/net/ServerSocket", "close", "V", None, false, &[server_id]).unwrap();
}

fn csec_instance(vm: &mut Vm, class_name: &str, fields: &[(&str, u32)]) -> u32 {
    let mut map = dalvikvm::hash::InternalMap::default();
    for (name, value) in fields {
        map.insert(name.to_string(), *value);
    }

    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name(class_name),
        fields: map.into(),
    })
}

fn csec_field(vm: &Vm, id: u32, name: &str) -> u32 {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(name).copied().unwrap_or(0),
        _ => 0,
    }
}

fn csec_set_field(vm: &mut Vm, id: u32, name: &str, value: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.insert(name.to_string(), value);
    }
}

#[test]
fn csec_http_header_crlf_rejected() {
    let mut vm = Vm::new();
    let conn = csec_instance(&mut vm, "Ljava/net/HttpURLConnection;", &[]);

    for (method, key, value) in [
        ("setRequestProperty", "X-Test", "ok\r\nInjected: 1"),
        ("setRequestProperty", "X-Test\r\nInjected", "1"),
        ("setRequestProperty", "Bad:Key", "1"),
        ("addRequestProperty", "X-Test", "\nInjected: 1"),
        ("addRequestProperty", "", "1"),
    ] {
        let key_id = vm.heap.alloc_string(key);
        let value_id = vm.heap.alloc_string(value);
        let res = invoke_native(&mut vm, "java/net/HttpURLConnection", method, "VLL", None, false, &[conn, key_id, value_id]);
        assert!(res.unwrap_err().contains("IllegalArgumentException"), "{} {:?} must be rejected", method, key);
    }

    assert_eq!(csec_field(&vm, conn, "req_hdr_count"), 0);

    let key_id = vm.heap.alloc_string("X-Test");
    let value_id = vm.heap.alloc_string("one");
    invoke_native(&mut vm, "java/net/HttpURLConnection", "setRequestProperty", "VLL", None, false, &[conn, key_id, value_id]).unwrap();

    let value_id = vm.heap.alloc_string("two");
    invoke_native(&mut vm, "java/net/HttpURLConnection", "setRequestProperty", "VLL", None, false, &[conn, key_id, value_id]).unwrap();
    assert_eq!(csec_field(&vm, conn, "req_hdr_count"), 1, "setRequestProperty replaces");

    let got = invoke_native(&mut vm, "java/net/HttpURLConnection", "getRequestProperty", "LL", None, false, &[conn, key_id]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(got), Some("two"));

    invoke_native(&mut vm, "java/net/HttpURLConnection", "addRequestProperty", "VLL", None, false, &[conn, key_id, value_id]).unwrap();
    assert_eq!(csec_field(&vm, conn, "req_hdr_count"), 2, "addRequestProperty appends");
}

#[test]
fn csec_http_forged_header_and_target_never_connect() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();

    let mut vm = Vm::new();
    let url = csec_instance(&mut vm, "Ljava/net/URL;", &[]);
    let spec = vm.heap.alloc_string(&format!("http://127.0.0.1:{}/", port));
    invoke_native(&mut vm, "java/net/URL", "<init>", "VL", None, false, &[url, spec]).unwrap();
    let conn = invoke_native(&mut vm, "java/net/URL", "openConnection", "L", None, false, &[url]).unwrap().unwrap() as u32;

    let key_id = vm.heap.alloc_string("X-Test");
    let value_id = vm.heap.alloc_string("ok\r\nInjected: 1");
    csec_set_field(&mut vm, conn, "req_hdr_k_0", key_id);
    csec_set_field(&mut vm, conn, "req_hdr_v_0", value_id);
    csec_set_field(&mut vm, conn, "req_hdr_count", 1);

    let res = invoke_native(&mut vm, "java/net/HttpURLConnection", "connect", "V", None, false, &[conn]);
    assert!(res.unwrap_err().contains("IllegalArgumentException"));
    assert!(listener.accept().is_err(), "injected request must not reach the server");

    let url = csec_instance(&mut vm, "Ljava/net/URL;", &[]);
    let spec = vm.heap.alloc_string(&format!("http://127.0.0.1:{}/x\r\nInjected: 1", port));
    invoke_native(&mut vm, "java/net/URL", "<init>", "VL", None, false, &[url, spec]).unwrap();
    let conn = invoke_native(&mut vm, "java/net/URL", "openConnection", "L", None, false, &[url]).unwrap().unwrap() as u32;
    let res = invoke_native(&mut vm, "java/net/HttpURLConnection", "connect", "V", None, false, &[conn]);
    assert!(res.unwrap_err().contains("MalformedURLException"));
    assert!(listener.accept().is_err(), "injected request target must not reach the server");
}

#[test]
fn csec_port_truncation_rejected() {
    let mut vm = Vm::new();

    for port in [65536u32, 70000, u32::MAX] {
        let addr = csec_instance(&mut vm, "Ljava/net/InetSocketAddress;", &[]);
        let res = invoke_native(&mut vm, "java/net/InetSocketAddress", "<init>", "VI", None, false, &[addr, port]);
        assert!(res.unwrap_err().contains("IllegalArgumentException"), "InetSocketAddress port {} must be rejected", port as i32);

        let server = csec_instance(&mut vm, "Ljava/net/ServerSocket;", &[]);
        let res = invoke_native(&mut vm, "java/net/ServerSocket", "<init>", "VI", None, false, &[server, port]);
        assert!(res.unwrap_err().contains("IllegalArgumentException"), "ServerSocket port {} must be rejected", port as i32);

        let socket = csec_instance(&mut vm, "Ljava/net/Socket;", &[]);
        let host = vm.heap.alloc_string("127.0.0.1");
        let res = invoke_native(&mut vm, "java/net/Socket", "<init>", "VLI", None, false, &[socket, host, port]);
        assert!(res.unwrap_err().contains("IllegalArgumentException"), "Socket port {} must be rejected", port as i32);
    }

    let addr = csec_instance(&mut vm, "Ljava/net/InetSocketAddress;", &[]);
    invoke_native(&mut vm, "java/net/InetSocketAddress", "<init>", "VI", None, false, &[addr, 65535]).unwrap();
    assert_eq!(csec_field(&vm, addr, "port"), 65535);

    let server = csec_instance(&mut vm, "Ljava/net/ServerSocket;", &[]);
    invoke_native(&mut vm, "java/net/ServerSocket", "<init>", "V", None, false, &[server]).unwrap();
    let forged = csec_instance(&mut vm, "Ljava/net/InetSocketAddress;", &[("port", 65536)]);
    let res = invoke_native(&mut vm, "java/net/ServerSocket", "bind", "VL", None, false, &[server, forged]);
    assert!(res.unwrap_err().contains("IllegalArgumentException"), "forged bind port must not truncate to 0");

    let socket = csec_instance(&mut vm, "Ljava/net/Socket;", &[]);
    let res = invoke_native(&mut vm, "java/net/Socket", "connect", "VL", None, false, &[socket, forged]);
    assert!(res.unwrap_err().contains("IllegalArgumentException"), "forged connect port must not truncate");
}

#[test]
fn csec_url_port_validation() {
    let mut vm = Vm::new();

    for spec in ["http://127.0.0.1:65536/", "http://127.0.0.1:99999999999999999999/", "http://127.0.0.1:abc/", "http://127.0.0.1:-1/"] {
        let url = csec_instance(&mut vm, "Ljava/net/URL;", &[]);
        let spec_id = vm.heap.alloc_string(spec);
        let res = invoke_native(&mut vm, "java/net/URL", "<init>", "VL", None, false, &[url, spec_id]);
        assert!(res.unwrap_err().contains("MalformedURLException"), "{} must be rejected", spec);
    }

    let url = csec_instance(&mut vm, "Ljava/net/URL;", &[]);
    let spec_id = vm.heap.alloc_string("http://user:pass@127.0.0.1:8080/x");
    invoke_native(&mut vm, "java/net/URL", "<init>", "VL", None, false, &[url, spec_id]).unwrap();
    assert_eq!(vm.heap.get_string(csec_field(&vm, url, "host")), Some("127.0.0.1"));
    assert_eq!(csec_field(&vm, url, "port"), 8080);
    assert_eq!(vm.heap.get_string(csec_field(&vm, url, "authority")), Some("user:pass@127.0.0.1:8080"));

    let url = csec_instance(&mut vm, "Ljava/net/URL;", &[]);
    let spec_id = vm.heap.alloc_string("http://[::1]:8080/x");
    invoke_native(&mut vm, "java/net/URL", "<init>", "VL", None, false, &[url, spec_id]).unwrap();
    assert_eq!(csec_field(&vm, url, "port"), 8080);

    let url = csec_instance(&mut vm, "Ljava/net/URL;", &[]);
    let proto = vm.heap.alloc_string("http");
    let host = vm.heap.alloc_string("127.0.0.1");
    let file = vm.heap.alloc_string("/");
    let res = invoke_native(&mut vm, "java/net/URL", "<init>", "VLLIL", None, false, &[url, proto, host, 65536, file]);
    assert!(res.unwrap_err().contains("MalformedURLException"));
}

#[test]
fn csec_server_socket_bind_address_honored() {
    let mut vm = Vm::new();

    let server = csec_instance(&mut vm, "Ljava/net/ServerSocket;", &[]);
    invoke_native(&mut vm, "java/net/ServerSocket", "<init>", "V", None, false, &[server]).unwrap();
    let unbound_port = invoke_native(&mut vm, "java/net/ServerSocket", "getLocalPort", "I", None, false, &[server]).unwrap().unwrap() as u32;
    assert_eq!(unbound_port, u32::MAX, "unbound getLocalPort is -1");
    let unbound_addr = invoke_native(&mut vm, "java/net/ServerSocket", "getInetAddress", "L", None, false, &[server]).unwrap().unwrap();
    assert_eq!(unbound_addr, 0, "unbound getInetAddress is null");

    let endpoint = csec_instance(&mut vm, "Ljava/net/InetSocketAddress;", &[]);
    let host = vm.heap.alloc_string("127.0.0.1");
    invoke_native(&mut vm, "java/net/InetSocketAddress", "<init>", "VLI", None, false, &[endpoint, host, 0]).unwrap();
    invoke_native(&mut vm, "java/net/ServerSocket", "bind", "VL", None, false, &[server, endpoint]).unwrap();
    assert_eq!(vm.heap.get_string(csec_field(&vm, server, "bindIp")), Some("127.0.0.1"));
    let port = csec_field(&vm, server, "port");
    assert!(port != 0);

    let inet = invoke_native(&mut vm, "java/net/ServerSocket", "getInetAddress", "L", None, false, &[server]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(csec_field(&vm, inet, "ip")), Some("127.0.0.1"));

    let res = invoke_native(&mut vm, "java/net/ServerSocket", "bind", "VL", None, false, &[server, endpoint]);
    assert!(res.unwrap_err().contains("BindException"), "second bind must fail");

    let socket = csec_instance(&mut vm, "Ljava/net/Socket;", &[]);
    invoke_native(&mut vm, "java/net/Socket", "<init>", "VLI", None, false, &[socket, host, port]).unwrap();
    invoke_native(&mut vm, "java/net/Socket", "close", "V", None, false, &[socket]).unwrap();
    invoke_native(&mut vm, "java/net/ServerSocket", "close", "V", None, false, &[server]).unwrap();

    let server = csec_instance(&mut vm, "Ljava/net/ServerSocket;", &[]);
    invoke_native(&mut vm, "java/net/ServerSocket", "<init>", "V", None, false, &[server]).unwrap();
    let endpoint = csec_instance(&mut vm, "Ljava/net/InetSocketAddress;", &[]);
    let host = vm.heap.alloc_string("192.0.2.1");
    invoke_native(&mut vm, "java/net/InetSocketAddress", "<init>", "VLI", None, false, &[endpoint, host, 0]).unwrap();
    let res = invoke_native(&mut vm, "java/net/ServerSocket", "bind", "VL", None, false, &[server, endpoint]);
    assert!(res.unwrap_err().contains("BindException"), "non-local bind address must fail, not fall back to loopback");
    assert_eq!(csec_field(&vm, server, "bound"), 0);
}

#[test]
fn csec_server_socket_default_wildcard_and_ctor_address() {
    let mut vm = Vm::new();

    let server = csec_instance(&mut vm, "Ljava/net/ServerSocket;", &[]);
    invoke_native(&mut vm, "java/net/ServerSocket", "<init>", "VI", None, false, &[server, 0]).unwrap();
    assert_eq!(vm.heap.get_string(csec_field(&vm, server, "bindIp")), Some("0.0.0.0"), "Java default is the wildcard address");
    invoke_native(&mut vm, "java/net/ServerSocket", "close", "V", None, false, &[server]).unwrap();

    let loopback = invoke_native(&mut vm, "java/net/InetAddress", "getLoopbackAddress", "L", None, true, &[]).unwrap().unwrap() as u32;
    let server = csec_instance(&mut vm, "Ljava/net/ServerSocket;", &[]);
    invoke_native(&mut vm, "java/net/ServerSocket", "<init>", "VIIL", None, false, &[server, 0, 50, loopback]).unwrap();
    assert_eq!(vm.heap.get_string(csec_field(&vm, server, "bindIp")), Some("127.0.0.1"));
    invoke_native(&mut vm, "java/net/ServerSocket", "close", "V", None, false, &[server]).unwrap();
}

#[test]
fn csec_socket_stream_bounds_checked() {
    let mut vm = Vm::new();
    let server = csec_instance(&mut vm, "Ljava/net/ServerSocket;", &[]);
    invoke_native(&mut vm, "java/net/ServerSocket", "<init>", "VI", None, false, &[server, 0]).unwrap();
    let port = csec_field(&vm, server, "port");

    let client = csec_instance(&mut vm, "Ljava/net/Socket;", &[]);
    let host = vm.heap.alloc_string("127.0.0.1");
    invoke_native(&mut vm, "java/net/Socket", "<init>", "VLI", None, false, &[client, host, port]).unwrap();
    let accepted = invoke_native(&mut vm, "java/net/ServerSocket", "accept", "L", None, false, &[server]).unwrap().unwrap() as u32;
    let in_stream = invoke_native(&mut vm, "java/net/Socket", "getInputStream", "L", None, false, &[accepted]).unwrap().unwrap() as u32;
    let out_stream = invoke_native(&mut vm, "java/net/Socket", "getOutputStream", "L", None, false, &[client]).unwrap().unwrap() as u32;

    let buf = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(vec![0; 4]),
    });

    for (off, len) in [(0u32, u32::MAX), (u32::MAX, 1), (0, 5), (3, 2), (5, 0)] {
        let res = invoke_native(&mut vm, "java/net/SocketInputStream", "read", "ILII", None, false, &[in_stream, buf, off, len]);
        assert!(res.unwrap_err().contains("IndexOutOfBoundsException"), "read off {} len {} must be rejected", off as i32, len as i32);

        let res = invoke_native(&mut vm, "java/net/SocketOutputStream", "write", "VLII", None, false, &[out_stream, buf, off, len]);
        assert!(res.unwrap_err().contains("IndexOutOfBoundsException"), "write off {} len {} must be rejected", off as i32, len as i32);
    }

    let res = invoke_native(&mut vm, "java/net/SocketInputStream", "read", "ILII", None, false, &[in_stream, 0, 0, 1]);
    assert!(res.unwrap_err().contains("NullPointerException"));
    let res = invoke_native(&mut vm, "java/net/SocketOutputStream", "write", "VLII", None, false, &[out_stream, 0, 0, 1]);
    assert!(res.unwrap_err().contains("NullPointerException"));

    let zero = invoke_native(&mut vm, "java/net/SocketInputStream", "read", "ILII", None, false, &[in_stream, buf, 0, 0]).unwrap().unwrap();
    assert_eq!(zero, 0);

    invoke_native(&mut vm, "java/net/SocketOutputStream", "write", "VI", None, false, &[out_stream, 42]).unwrap();
    let n = invoke_native(&mut vm, "java/net/SocketInputStream", "read", "ILII", None, false, &[in_stream, buf, 1, 2]).unwrap().unwrap();
    assert_eq!(n, 1);
    match vm.heap.get(buf) {
        Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => assert_eq!(bytes[1], 42),
        _ => panic!("buffer missing"),
    }

    invoke_native(&mut vm, "java/net/Socket", "close", "V", None, false, &[client]).unwrap();
    invoke_native(&mut vm, "java/net/Socket", "close", "V", None, false, &[accepted]).unwrap();
    invoke_native(&mut vm, "java/net/ServerSocket", "close", "V", None, false, &[server]).unwrap();
}

#[test]
fn csec_negative_timeouts_rejected() {
    let mut vm = Vm::new();
    let conn = csec_instance(&mut vm, "Ljava/net/HttpURLConnection;", &[]);

    for method in ["setConnectTimeout", "setReadTimeout"] {
        let res = invoke_native(&mut vm, "java/net/HttpURLConnection", method, "VI", None, false, &[conn, u32::MAX]);
        assert!(res.unwrap_err().contains("IllegalArgumentException"), "{}(-1) must be rejected", method);
    }

    let socket = csec_instance(&mut vm, "Ljava/net/Socket;", &[]);
    let res = invoke_native(&mut vm, "java/net/Socket", "setSoTimeout", "VI", None, false, &[socket, u32::MAX]);
    assert!(res.unwrap_err().contains("IllegalArgumentException"));

    let endpoint = csec_instance(&mut vm, "Ljava/net/InetSocketAddress;", &[("port", 80)]);
    let res = invoke_native(&mut vm, "java/net/Socket", "connect", "VLI", None, false, &[socket, endpoint, u32::MAX]);
    assert!(res.unwrap_err().contains("IllegalArgumentException"));
}

fn csec_http_connect(vm: &mut Vm, response: Vec<u8>) -> Result<u32, String> {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut request = [0u8; 4096];
            let _ = stream.read(&mut request);
            let _ = stream.write_all(&response);
        }
    });

    let url = csec_instance(vm, "Ljava/net/URL;", &[]);
    let spec = vm.heap.alloc_string(&format!("http://127.0.0.1:{}/", port));
    invoke_native(vm, "java/net/URL", "<init>", "VL", None, false, &[url, spec]).unwrap();
    let conn = invoke_native(vm, "java/net/URL", "openConnection", "L", None, false, &[url]).unwrap().unwrap() as u32;
    let result = invoke_native(vm, "java/net/HttpURLConnection", "connect", "V", None, false, &[conn]).map(|_| conn);
    let _ = server.join();
    result
}

#[test]
fn csec_chunked_overflow_and_truncation_rejected() {
    let mut vm = Vm::new();

    for body in [
        "ffffffffffffffff\r\nabc\r\n0\r\n\r\n",
        "5\r\nabc",
        "3\r\nabcXX0\r\n\r\n",
        "zz\r\nabc\r\n0\r\n\r\n",
    ] {
        let response = format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{}", body).into_bytes();
        let res = csec_http_connect(&mut vm, response);
        assert!(res.unwrap_err().contains("IOException"), "chunked body {:?} must be rejected", body);
    }

    let response = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3; ext=1\r\nabc\r\n0\r\n\r\n".to_vec();
    let conn = csec_http_connect(&mut vm, response).unwrap();
    assert_eq!(csec_field(&vm, conn, "contentLength"), 3);
}

#[test]
fn csec_http_response_validation() {
    let mut vm = Vm::new();

    let res = csec_http_connect(&mut vm, b"GARBAGE\r\n\r\n".to_vec());
    assert!(res.unwrap_err().contains("IOException"));

    let res = csec_http_connect(&mut vm, b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc".to_vec());
    assert!(res.unwrap_err().contains("IOException"), "truncated body must be rejected");

    let mut response = String::from("HTTP/1.1 200 OK\r\n");
    for i in 0..1025 {
        response.push_str(&format!("X-H-{}: v\r\n", i));
    }
    response.push_str("Content-Length: 0\r\n\r\n");
    let res = csec_http_connect(&mut vm, response.into_bytes());
    assert!(res.unwrap_err().contains("IOException"), "header flood must be rejected");
}

#[test]
fn csec_http_response_size_bounded() {
    let mut vm = Vm::new();
    let mut response = b"HTTP/1.1 200 OK\r\nContent-Length: 33554433\r\n\r\n".to_vec();
    response.resize(response.len() + 33 * 1024 * 1024, b'x');
    let res = csec_http_connect(&mut vm, response);
    assert!(res.unwrap_err().contains("IOException"), "oversized buffered response must fail closed");
}

#[test]
fn csec_file_url_size_bounded() {
    let path = std::env::temp_dir().join(format!("csec-file-url-{}.bin", std::process::id()));
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(33 * 1024 * 1024).unwrap();
    drop(file);

    let mut vm = Vm::new();
    let url = csec_instance(&mut vm, "Ljava/net/URL;", &[]);
    let spec = vm.heap.alloc_string(&format!("file:{}", path.display()));
    invoke_native(&mut vm, "java/net/URL", "<init>", "VL", None, false, &[url, spec]).unwrap();
    let conn = invoke_native(&mut vm, "java/net/URL", "openConnection", "L", None, false, &[url]).unwrap().unwrap() as u32;
    let res = invoke_native(&mut vm, "java/net/URLConnection", "connect", "V", None, false, &[conn]);
    assert!(res.unwrap_err().contains("IOException"));

    std::fs::remove_file(&path).unwrap();
}

fn zip_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }

    !crc
}

fn stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = zip_crc32(data);
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0800u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);

        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }

    let central_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[test]
fn test_zip_file_entries_enumerates_names_and_directories() {
    let dir = std::env::temp_dir().join(format!("dalvikvm-zip-entries-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("entries.zip");
    std::fs::write(&path, stored_zip(&[("dir/", b""), ("dir/file.txt", b"hello")])).unwrap();

    let mut vm = Vm::new();
    let zip_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/zip/ZipFile;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let path_id = vm.heap.alloc_string(&path.to_string_lossy());
    invoke_native(&mut vm, "java/util/zip/ZipFile", "<init>", "VL", None, false, &[zip_id, path_id]).unwrap();

    let enumeration_id = invoke_native(&mut vm, "java/util/zip/ZipFile", "entries", "L", None, false, &[zip_id]).unwrap().unwrap() as u32;
    let elements_id = match vm.heap.get(enumeration_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("elements").copied().unwrap(),
        _ => panic!("enumeration object missing"),
    };
    let entry_ids = match vm.heap.get(elements_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) => ids.clone(),
        _ => panic!("enumeration elements missing"),
    };
    assert_eq!(entry_ids.len(), 2);

    let mut names = Vec::new();
    for entry_id in entry_ids {
        match vm.heap.get(entry_id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let name_id = fields.get("name").copied().unwrap();
                names.push((vm.heap.get_string(name_id).unwrap().to_string(), fields.get("is_dir").copied().unwrap()));
            }
            _ => panic!("zip entry object missing"),
        }
    }
    assert_eq!(names, vec![("dir/".to_string(), 1), ("dir/file.txt".to_string(), 0)]);

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn test_abstract_map_clear_and_is_empty() {
    let mut vm = Vm::new();
    let key = vm.heap.alloc_string("key");
    let value = vm.heap.alloc_string("value");
    let map = alloc_instance(&mut vm, "Ljava/util/AbstractMap;");
    vm.map_put(map, key, value);

    assert_eq!(invoke_native(&mut vm, "java/util/AbstractMap", "isEmpty", "Z", None, false, &[map]), Ok(Some(0)));
    assert_eq!(invoke_native(&mut vm, "java/util/AbstractMap", "clear", "V", None, false, &[map]), Ok(None));
    assert_eq!(invoke_native(&mut vm, "java/util/AbstractMap", "isEmpty", "Z", None, false, &[map]), Ok(Some(1)));
}

#[test]
fn test_sort_nan_and_missing_state_defaults() {
    let mut vm = Vm::new();
    let arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("[D"),
        data: ArrayData::Double(vec![f64::NAN, 0.0, -0.0, -1.0, f64::INFINITY]),
    });
    invoke_native(&mut vm, "java/util/Arrays", "sort", "V[D", None, true, &[arr]).unwrap();
    if let Some(DalvikObject::Array { data: ArrayData::Double(items), .. }) = vm.heap.get(arr) {
        assert_eq!(items[0], -1.0);
        assert!(items[1] == 0.0 && items[1].is_sign_negative(), "-0.0 before 0.0: {items:?}");
        assert!(items[2] == 0.0 && items[2].is_sign_positive());
        assert_eq!(items[3], f64::INFINITY);
        assert!(items[4].is_nan(), "NaN greatest: {items:?}");
    } else {
        panic!("double array missing");
    }

    let sr = alloc_instance(&mut vm, "Ljava/security/SecureRandom;");
    assert_eq!(invoke_native(&mut vm, "java/security/SecureRandom", "getAlgorithm", "L", None, false, &[sr]), Ok(Some(0)));

    let conn = alloc_instance(&mut vm, "Ljava/net/HttpURLConnection;");
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(conn) {
        fields.insert("connected".to_string(), 1);
    }
    let err = invoke_native(&mut vm, "java/net/HttpURLConnection", "getResponseCode", "I", None, false, &[conn]).unwrap_err();
    assert!(err.starts_with("java.io.IOException"), "{err}");

    let socket = alloc_instance(&mut vm, "Ljava/net/Socket;");
    let endpoint = alloc_instance(&mut vm, "Ljava/net/InetSocketAddress;");
    let err = invoke_native(&mut vm, "java/net/Socket", "connect", "VL", None, false, &[socket, endpoint]).unwrap_err();
    assert!(err.starts_with("java.net.UnknownHostException"), "{err}");
}

#[test]
fn test_io_write_errors_throw_and_print_trouble() {
    let mut vm = Vm::new();
    let dir = std::env::temp_dir().join(format!("dalvikvm-io-err-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let blocker = dir.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let bad_path = blocker.join("child.txt");
    let bad_id = vm.heap.alloc_string(&bad_path.to_string_lossy());

    let writer = alloc_instance(&mut vm, "Ljava/io/FileWriter;");
    let err = invoke_native(&mut vm, "java/io/FileWriter", "<init>", "VL", None, false, &[writer, bad_id]).unwrap_err();
    assert!(err.starts_with("java.io."), "{err}");

    let corrupt = dir.join("corrupt.zip");
    std::fs::write(&corrupt, b"not a zip").unwrap();
    let corrupt_id = vm.heap.alloc_string(&corrupt.to_string_lossy());
    let zip = alloc_instance(&mut vm, "Ljava/util/zip/ZipFile;");
    let err = invoke_native(&mut vm, "java/util/zip/ZipFile", "<init>", "VL", None, false, &[zip, corrupt_id]).unwrap_err();
    assert!(err.starts_with("java.util.zip.ZipException"), "{err}");

    // PrintWriter over a writer whose path cannot be opened: no throw,
    // checkError reports the trouble.
    let file_writer = alloc_instance(&mut vm, "Ljava/io/FileWriter;");
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(file_writer) {
        fields.insert("path".to_string(), bad_id);
    }
    let print_writer = alloc_instance(&mut vm, "Ljava/io/PrintWriter;");
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(print_writer) {
        fields.insert("out".to_string(), file_writer);
    }
    let text = vm.heap.alloc_string("hello");
    invoke_native(&mut vm, "java/io/PrintWriter", "println", "VL", None, false, &[print_writer, text]).unwrap();
    assert_eq!(invoke_native(&mut vm, "java/io/PrintWriter", "checkError", "Z", None, false, &[print_writer]), Ok(Some(1)));

    let _ = std::fs::remove_dir_all(&dir);
}

// MessageDigest vectors: every supported algorithm at padding and block
// boundaries, fed in split updates, plus clone/reset/auto-reset. Expected
// values are the standard digests of the pattern byte i = i*31+7 (mod 256).

fn sec_digest_update(vm: &mut Vm, digest: u32, data: &[u8]) {
    let arr = sec_bytes(vm, data);
    invoke_native(vm, "java/security/MessageDigest", "update", "VL", None, false, &[digest, arr]).unwrap();
}

fn sec_digest_finish(vm: &mut Vm, digest: u32) -> Vec<u8> {
    let out = invoke_native(vm, "java/security/MessageDigest", "digest", "L", None, false, &[digest]).unwrap().unwrap() as u32;
    sec_read_bytes(vm, out)
}

#[test]
fn sec_digest_vectors_boundaries_split_updates() {
    let cases: &[(&str, &[(usize, &str)])] = &[
        ("MD5", &[
            (0, "d41d8cd98f00b204e9800998ecf8427e"),
            (1, "89e74e640b8c46257a29de0616794d5d"),
            (55, "c9e512626618c9980ef21a96597af94c"),
            (56, "ecde7caa08e9f5657c863df107cac60a"),
            (63, "2f0301069e1c40af7f6c8f843b1b13f2"),
            (64, "b6bf87c24b1bc334e2541387a92b981b"),
            (65, "f168246f08b6134d66bd2a10343fa9f1"),
            (119, "d5dc3d8264de3aa24dee105910ee27fe"),
            (120, "bcc139b3848923904860d1eefd6e5923"),
            (127, "27670172396247fa5f68637f13f8933d"),
            (128, "3e85b70ffc8df5c735ecf2a8f14f1bee"),
            (1000, "2b1e78d5765de9e10495a01412a1cf22"),
        ]),
        ("SHA-1", &[
            (0, "da39a3ee5e6b4b0d3255bfef95601890afd80709"),
            (1, "5d1be7e9dda1ee8896be5b7e34a85ee16452a7b4"),
            (55, "749bbefb28edc4638b28b2b9a9e03ab9a4032b90"),
            (56, "a5b6e9c29d201c774753ff8e7fb64931656f5e63"),
            (63, "d1a454409359fc372b4d22b3cea6488d6ba1be00"),
            (64, "39a0d8b645ad85f1f976731ed112ac9455e28b78"),
            (65, "d0c96e18890114a14716e9686528d2e3fdba8d9e"),
            (119, "562ecf8a430f8e1056e3619bae33628e9a1d0a4e"),
            (120, "353f6d2bf0e91aa91b74a2e0b3f297510f7d825f"),
            (127, "bebc42d2d3d1e5fb8ad8895c2dcef2d68a6c279a"),
            (128, "0060f2a7e34b6e4d459f560197ef93243732a400"),
            (1000, "414475341017ec91703435a6f290324818f983e9"),
        ]),
        ("SHA-224", &[
            (0, "d14a028c2a3a2bc9476102bb288234c415a2b01f828ea62ac5b3e42f"),
            (1, "00ecd5f138422b8ad74c9799fd826c531bad2fcabc7450bee2aa8c2a"),
            (55, "c0c292e161a463ae5b77f08438f45cc0b34c0fa8e2fe0c6a8ddce7f5"),
            (56, "ad0e4dae43e8b3bbcb2755e9bb1ef283a363a8155ff2531ef38c83d7"),
            (63, "c6ba0426bcdb6fc8de3db3147ae140e48c003ddae8898acc1af67e81"),
            (64, "0d8dc940d62a2c2926eb2602fec283d0e12a9cf9fac0db61a466a550"),
            (65, "136e6cc78e857fdd1fa55c9e2fd6dec806e80ee988cccf7d80631b1d"),
            (119, "e41b7ee02edc3d63ddc6c1ac516c63dcce10848609324f0726139a94"),
            (120, "255bce819431c9f94932fc9f3e45bf92f1f0a33b5eaab71d443b1a83"),
            (127, "99962c7ff8b4bd587556cd580ed2ed51549ed3300c9c36ab980682df"),
            (128, "65d5a809d2ab2fde48a321060b4eb97d28fc6700df36dcf5c5db18b2"),
            (1000, "2dc7f66b50af36588ccf95cf6374a6c0722d9ea1b03cb637b1f40488"),
        ]),
        ("SHA-256", &[
            (0, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
            (1, "ca358758f6d27e6cf45272937977a748fd88391db679ceda7dc7bf1f005ee879"),
            (55, "8aa994584139d128848eeebc4e815639ba5ab6e6e39574195a63ac4f14f7c43b"),
            (56, "ad574708f75c044c9b85de64cb568ee7711ff4f36448c6242f053ba8f6cc2b63"),
            (63, "280ed3e8ff1df845b2e7dfe6ac6cee817bef20e783cc65abc41b818b4d2fe076"),
            (64, "c6ab9724ade5b6a7a1edfffb12f3aa9181351355af8fd08c919952ad211339dd"),
            (65, "788367c73c7ddf4c53f65e68cc0d943e6227ab55b0e78ba63ace822b1c6301c0"),
            (119, "3d610547d68216dedf7435a4fb6260353911f6b3fd3f18805ddb8be285d726fe"),
            (120, "1f80156a804cb7862ad113e8200e9d74499723e7c7854d5f48776d3148e09656"),
            (127, "192409cd280e14b743642ad1343fbd3e82d9305de72c078117745a679210cc3d"),
            (128, "cc548ca2dec1f6fe4f58b2e27aa9c7521607df1130d140b55a4dad0665302356"),
            (1000, "5097e7d587352f5097062ae679f37bda5802d9f875aba14c8cb4d1a188ada179"),
        ]),
        ("SHA-384", &[
            (0, "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b"),
            (1, "f12be95011fa37de81bf76bee4e73a992f431a7c69b60d2495c7383ae0545569842a0c019d89c208ae48f843562b56ff"),
            (55, "c3fc2efb3f7f03957fed594638fc1a9e5b790844913e7fd43ad29a26bd5e5aaf494a137cc3f282d73e778d77d3c1c036"),
            (56, "29d62ede666ed78653a8f02f92eb8a02b4b627d15f0e6d61291f63b0ec159586316fbe3f2450d01c82d86e52ae754483"),
            (63, "cd8621421f3eca8f41d9d35b21009846018e276278195798fb84e46700baddd94dd0ae8e8230d1f3bac66997fb62a369"),
            (64, "5a7c058de8f3c7e5eb66aca0f99b51860f936baca131c77d90de19fa1bbf7c208408b6dbe4354a9b279ef4eab09acd6e"),
            (65, "d4209320edae695766368cc942300d25931a7695a9af8885e950e1757d66da8ae1eb51a4ffb13b49745204ca84a1b217"),
            (119, "1a2bd69d2b680db1d83eb9b0c9ecf947c3fe4792965833e3de4785dabcddd726d997be6cc0abedb7b6d3455ccb936596"),
            (120, "7f33a13dc302aa532d01170692b78535d5c846eb9543de7a8d13a97054ddb7357abc5edf28eb6d0321634b81253df229"),
            (127, "e0cc0da38b3a32572851d199e9e485afe1e62f5c24ac1c7f0b6680a1ea9febbe49d02923617d02074dd2ad70b5671389"),
            (128, "95ab88109cbf117548a8ad35909ffefa175d06a9c42614b9d359548cff5d550b30affb36ff638cd32aa5f5409066c68a"),
            (1000, "4f33e6bdc22d2129245d832f3b149770b799aa9e63b4c79bd3073aca7e5afc8332c83cace1f5d81c22a256f09dcb3f98"),
        ]),
        ("SHA-512", &[
            (0, "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"),
            (1, "365d11a1dfe610b60efa996136d37ab8afd2715b8c6bc2850dc5e6005b702bb9f59b0f306ecb2c43ee44c429967d45843524eb2f7c16aab9bde142ee268b51c6"),
            (55, "330eb5e81b4d722cae1e0efbf883efb180c3e346d2b3b797dafc90409583ed35af65dc2d7974a353f0c21663e196b60d3ee5a2c70c50b7b3bccdb93a5dbce6bf"),
            (56, "1b5b63bfd5420b2dc480abce3dbdb3e19e5f9d4fabffba7764883937eaae878a55362c938c141712c44c3076c3fabb2c60814c2994c311c33049a8d6de2a8898"),
            (63, "b16f76c30db64b5ee1ef166d2d37e13ff6cee9fd88bae9ba283cd58e0a2133b220a76db56279406461f84ce2cffd1d116d38fd9f38fc5df18770a987ff695499"),
            (64, "4c7aba3659929c4fd87604c532a3b5f174d0626b2d661dbbbfac76c97a49a5a7789d2c68324c754f66bf629fa72054f334feaad8b1cf4c885ae03a1e634afc18"),
            (65, "31ad8ce60482e91ec7f83455c280f2dbb4940a400795ae90815bc86891210ebe07b51995eb2d123d6a55a79a998e20cc07716aea7848f6c955b4a4bf14ad0b0a"),
            (119, "c6203c98db894a187e332570d8b0c317766be115afc7afa530e00ef42f2aa7492a7a4bba9b81762cf2a635c9bd22bde8fd85868d1214e48ae057cd7b69fdd7ff"),
            (120, "f138c42e1f58da8b1e7a14810a424cbe8b1baa4976b7853f4c9a856609fea684a6e9ee070abe81b88f3289b6711687eb751da453942e4eb6e5609212e8b08739"),
            (127, "a7a75593826fd37d4e60f6101eabb9f8ab1cf4d5319ebc805266d5da8deb5097de1a235fc5d9d3d73c50ac100ffc75089fb454674ab61232091bd19cbdc67396"),
            (128, "df007a08f3aaae47e0c92ef840ecd43645ae6098c819f2a4a66174ef1cd49e5c6dfccf0616895e570b7564af641de5863dff9f89c752913d30cf0ecf678e1635"),
            (1000, "b41d42e106eca6bf57123566b7ed1550c37d33af23afbfa8e302dfd44c988b3003a26b4140ef42f535e66ea424e7c4a31616307269e6d520a6508f726da23d0a"),
        ]),
    ];

    for (algo, vectors) in cases {
        for (len, expected) in *vectors {
            let mut vm = Vm::new();
            let digest = sec_get_instance(&mut vm, "java/security/MessageDigest", algo).unwrap().unwrap() as u32;
            let data: Vec<u8> = (0..*len).map(|i| (i * 31 + 7) as u8).collect();
            // Split so partial blocks, block boundaries and the padding
            // edge are crossed mid-update, including 1-byte drips.
            let mut off = 0;
            for chunk in [1usize, 63, 2, 64, 3, 127, 5, 128].into_iter().cycle() {
                if off >= data.len() { break; }
                let end = (off + chunk).min(data.len());
                sec_digest_update(&mut vm, digest, &data[off..end]);
                off = end;
            }
            assert_eq!(sec_digest_finish(&mut vm, digest), sec_hex(expected), "{algo} len {len}");
            // digest() auto-resets: digesting again gives the empty digest.
            assert_eq!(sec_digest_finish(&mut vm, digest), sec_hex(vectors[0].1), "{algo} auto-reset");
        }
    }
}

#[test]
fn sec_digest_clone_and_reset_mid_stream() {
    // (algo, clone-at-55 original, clone-at-55 clone, clone-at-128 original, clone-at-128 clone, empty, abc)
    let cases: &[(&str, &str, &str, &str, &str, &str, &str)] = &[
        ("MD5", "c2c88944787b8a585ba61d7865a6237d", "0622fb488e8956feaba37f50575237a2", "34b7fab9e5ef042f78d98d1fdf8a52b6", "6581b2e0fbc61d3a1e998a4458263c3a", "d41d8cd98f00b204e9800998ecf8427e", "900150983cd24fb0d6963f7d28e17f72"),
        ("SHA-1", "9184c849bae4c7d2dadb1f94679dee4c53cc7a8b", "6daf57e173cea96a9e324e09057eba3ba3ca16b9", "5e18a08b60e817735dbe17ee508bf458893f3a9e", "5886591d506e08b4320ac94a03a0f91ad68f81a2", "da39a3ee5e6b4b0d3255bfef95601890afd80709", "a9993e364706816aba3e25717850c26c9cd0d89d"),
        ("SHA-224", "d2f7f30c158f58eabbf6af0e92de968d4e592fc8c9eb6334ddd6a232", "c09f4dfdecf7e21d59198eff0543a9264749cb1a1e13c7bc02507ebf", "d5ea747eec6496283947a8369b85287f57e9be5bf5fc4e84af3f3955", "b662a57c6f06e4e377553d399d690c3a199074d66327f7a2bc94da4b", "d14a028c2a3a2bc9476102bb288234c415a2b01f828ea62ac5b3e42f", "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7"),
        ("SHA-256", "94665021a23934733a3c721dc0e72419a71d054e6305f6aa8602d7b3128d6ce2", "ca8499ef012e268fe6c23865c8d3298210835b10422d46dba2b5848ba1bbe287", "047db2130ed4dee01f8519e371ce10128e61a82e485c7858f5b50a3442ac7af7", "9391329009be3ca170c8c51cc795f93a4ff8af61817577ad4665b0e8566ecc21", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
        ("SHA-384", "da8f2a0c931c813718058adca6f0758bb6848c4a2b8b3ee63bbd39b86d8ea72195e16ab02ce719d7d20e6571cdd5979c", "1c31045c6b74b461a4071a4076d783418516c593f8373ddb5aebaff638c09ba3e01ba5bebe40e572ef8d0f29d293b40c", "f86373758c3581568da998bcc91a8984bc084c3c7a14ef4ada874fcf6ec92ec563cffd3e21d925578b01571e1b8147f1", "80d26943014e4b97512c2ff3f61ce524c91d2ba8aa34cb0b1ae74dab377af727cb23c941408c1693c79db0de7bd28179", "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b", "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"),
        ("SHA-512", "39519b42d8d65ec9226dd0913721bc8f6035f8dd9776fe689a94ee3e4254244946cafb9d445ca1e227d7b88b8c785e746a96a2efb8617fddffde3ce4cc129eb8", "740f5677799dee2b588a50fedb6802ce3d72a512fae7343790d53249406e4e843aebeb96cf9130a05125ad18f2de974b8296965d2f5109e9bf3ee4c18b95a26f", "5203b3146fe59c3f65d4999b48bd372e1a2275b803e28640d2b30aa8041cb0be22a26362af50cfe54d07212e1a595aa4542668e9e886ea81f11fd38e4eb8050c", "ec0af0b90d1c876814d47c9b7dd62f15f835e72a3bc59ca3f5dc0dd5dda7fe8245001e46297c7db24cae9f585ce1266a71b0ed9a1fbc8e0c539f445ea5302b67", "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e", "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"),
    ];

    for (algo, orig55, clone55, orig128, clone128, empty, abc) in cases {
        for (base, orig_expected, clone_expected) in [(55usize, orig55, clone55), (128, orig128, clone128)] {
            let mut vm = Vm::new();
            let digest = sec_get_instance(&mut vm, "java/security/MessageDigest", algo).unwrap().unwrap() as u32;
            let data: Vec<u8> = (0..base).map(|i| (i * 31 + 7) as u8).collect();
            sec_digest_update(&mut vm, digest, &data);
            let cloned = invoke_native(&mut vm, "java/security/MessageDigest", "clone", "L", None, false, &[digest]).unwrap().unwrap() as u32;
            sec_digest_update(&mut vm, digest, b"XXXXXXXXXX");
            sec_digest_update(&mut vm, cloned, b"YYYYYYYYYY");
            assert_eq!(sec_digest_finish(&mut vm, digest), sec_hex(orig_expected), "{algo} clone base {base} original");
            assert_eq!(sec_digest_finish(&mut vm, cloned), sec_hex(clone_expected), "{algo} clone base {base} clone");
        }

        let mut vm = Vm::new();
        let digest = sec_get_instance(&mut vm, "java/security/MessageDigest", algo).unwrap().unwrap() as u32;
        sec_digest_update(&mut vm, digest, b"partial data that must be discarded");
        invoke_native(&mut vm, "java/security/MessageDigest", "reset", "V", None, false, &[digest]).unwrap();
        assert_eq!(sec_digest_finish(&mut vm, digest), sec_hex(empty), "{algo} reset");
        sec_digest_update(&mut vm, digest, b"abc");
        assert_eq!(sec_digest_finish(&mut vm, digest), sec_hex(abc), "{algo} reuse after reset");
    }
}

#[test]
fn provider_put_all_is_routed_to_map_implementation() {
    let mut vm = Vm::new();
    let provider = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/security/Provider;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let source = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/HashMap;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let key = vm.heap.alloc_string("alpha");
    let value = vm.heap.alloc_string("one");
    invoke_native(&mut vm, "java/util/HashMap", "put", "LLL", None, false, &[source, key, value]).unwrap();

    invoke_native(&mut vm, "java/security/Provider", "putAll", "VL", Some("(Ljava/util/Map;)V"), false, &[provider, source]).unwrap();
    let got = invoke_native(&mut vm, "java/security/Provider", "get", "LL", Some("(Ljava/lang/Object;)Ljava/lang/Object;"), false, &[provider, key]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(got), Some("one"));
    assert!(vm.unimplemented_natives.is_empty());
}

#[test]
fn random_uuid_uses_os_entropy_shape_and_uniqueness() {
    let mut vm = Vm::new();
    let mut seen = std::collections::HashSet::new();
    for _ in 0..256 {
        let id = invoke_native(&mut vm, "java/util/UUID", "randomUUID", "L", Some("()Ljava/util/UUID;"), true, &[]).unwrap().unwrap() as u32;
        let text_id = invoke_native(&mut vm, "java/util/UUID", "toString", "L", Some("()Ljava/lang/String;"), false, &[id]).unwrap().unwrap() as u32;
        let text = vm.heap.get_string(text_id).unwrap().to_string();
        assert_eq!(text.len(), 36);
        assert_eq!(text.as_bytes()[14], b'4', "version nibble in {text}");
        assert!(matches!(text.as_bytes()[19], b'8' | b'9' | b'a' | b'b'), "variant nibble in {text}");
        assert!(seen.insert(text));
    }
    assert_eq!(vm.get_static_field("java/util/UUID", "__uuidSeed"), 0);
}

#[test]
fn string_hash_code_folds_utf16_units_for_supplementary_characters() {
    // U+1F600 is the surrogate pair D83D DE00 in UTF-16; Java folds both
    // units: ((0 * 31 + 0xD83D) * 31 + 0xDE00) = 1772899. Folding the
    // scalar value instead would give 128512.
    let mut vm = Vm::new();
    let id = vm.heap.alloc_string("\u{1F600}");
    let hash = invoke_native(&mut vm, "java/lang/String", "hashCode", "I", Some("()I"), false, &[id]).unwrap().unwrap() as u32 as i32;
    assert_eq!(hash, 1772899);

    let mixed = vm.heap.alloc_string("a\u{1F600}b");
    let expected = "a\u{1F600}b".encode_utf16().fold(0i32, |acc, unit| acc.wrapping_mul(31).wrapping_add(unit as i32));
    let hash = invoke_native(&mut vm, "java/lang/String", "hashCode", "I", Some("()I"), false, &[mixed]).unwrap().unwrap() as u32 as i32;
    assert_eq!(hash, expected);
}

#[test]
fn zip_entry_time_round_trips_and_defaults_to_unset() {
    let mut vm = Vm::new();
    let name = vm.heap.alloc_string("entry.txt");
    let entry = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/zip/ZipEntry;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    invoke_native(&mut vm, "java/util/zip/ZipEntry", "<init>", "VL", Some("(Ljava/lang/String;)V"), false, &[entry, name]).unwrap();
    let unset = invoke_native(&mut vm, "java/util/zip/ZipEntry", "getTime", "J", Some("()J"), false, &[entry]).unwrap().unwrap() as i64;
    assert_eq!(unset, -1);

    let stamp: i64 = 1_700_000_000_123;
    invoke_native(&mut vm, "java/util/zip/ZipEntry", "setTime", "VJ", Some("(J)V"), false, &[entry, stamp as u64 as u32, (stamp as u64 >> 32) as u32]).unwrap();
    let got = invoke_native(&mut vm, "java/util/zip/ZipEntry", "getTime", "J", Some("()J"), false, &[entry]).unwrap().unwrap() as i64;
    assert_eq!(got, stamp);
}

#[test]
fn executor_shutdown_state_is_real() {
    let mut vm = Vm::new();
    let executor = invoke_native(&mut vm, "java/util/concurrent/Executors", "newSingleThreadExecutor", "L", None, true, &[]).unwrap().unwrap() as u32;
    let call = |vm: &mut Vm, method: &str, shorty: &str| invoke_native(vm, "java/util/concurrent/ExecutorService", method, shorty, None, false, &[executor]);
    assert_eq!(call(&mut vm, "isShutdown", "Z").unwrap(), Some(0));
    assert_eq!(call(&mut vm, "isTerminated", "Z").unwrap(), Some(0));
    let mut unit_fields = dalvikvm::hash::InternalMap::default();
    unit_fields.insert("ordinal".to_string(), 3);
    let unit = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/concurrent/TimeUnit;"),
        fields: unit_fields.into(),
    });
    assert_eq!(invoke_native(&mut vm, "java/util/concurrent/ExecutorService", "awaitTermination", "ZJL", None, false, &[executor, 0, 0, unit]).unwrap(), Some(0));

    call(&mut vm, "shutdown", "V").unwrap();
    assert_eq!(call(&mut vm, "isShutdown", "Z").unwrap(), Some(1));
    assert_eq!(call(&mut vm, "isTerminated", "Z").unwrap(), Some(1));
    assert_eq!(invoke_native(&mut vm, "java/util/concurrent/ExecutorService", "awaitTermination", "ZJL", None, false, &[executor, 0, 0, unit]).unwrap(), Some(1));

    let task = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/Object;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let rejected = invoke_native(&mut vm, "java/util/concurrent/ExecutorService", "execute", "VL", Some("(Ljava/lang/Runnable;)V"), false, &[executor, task]);
    assert!(rejected.unwrap_err().starts_with("java.util.concurrent.RejectedExecutionException"), "execute after shutdown must reject");

    let pending = call(&mut vm, "shutdownNow", "L").unwrap().unwrap() as u32;
    assert_ne!(pending, 0);
    assert_eq!(invoke_native(&mut vm, "java/util/ArrayList", "size", "I", Some("()I"), false, &[pending]).unwrap(), Some(0));
}

#[test]
fn thread_context_class_loader_is_stable_and_settable() {
    let mut vm = Vm::new();
    let thread = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/Thread;"),
        fields: dalvikvm::hash::InternalMap::default().into(),
    });
    let first = invoke_native(&mut vm, "java/lang/Thread", "getContextClassLoader", "L", Some("()Ljava/lang/ClassLoader;"), false, &[thread]).unwrap().unwrap();
    let second = invoke_native(&mut vm, "java/lang/Thread", "getContextClassLoader", "L", Some("()Ljava/lang/ClassLoader;"), false, &[thread]).unwrap().unwrap();
    assert_eq!(first, second);
    assert_ne!(first, 0);

    invoke_native(&mut vm, "java/lang/Thread", "setContextClassLoader", "VL", Some("(Ljava/lang/ClassLoader;)V"), false, &[thread, 0]).unwrap();
    assert_eq!(invoke_native(&mut vm, "java/lang/Thread", "getContextClassLoader", "L", Some("()Ljava/lang/ClassLoader;"), false, &[thread]).unwrap(), Some(0));
}

// Mac streaming: bounded inner-hash state instead of buffering all input.

fn sec_key_spec(vm: &mut Vm, key: &[u8], algo: &str) -> u32 {
    let key_arr = sec_bytes(vm, key);
    let algo_id = vm.heap.alloc_string(algo);
    let spec = alloc_instance(vm, "Ljavax/crypto/spec/SecretKeySpec;");
    invoke_native(vm, "javax/crypto/spec/SecretKeySpec", "<init>", "V", None, false, &[spec, key_arr, algo_id]).unwrap();
    spec
}

fn sec_mac_init(vm: &mut Vm, algo: &str, key: &[u8]) -> u32 {
    let mac = sec_get_instance(vm, "javax/crypto/Mac", algo).unwrap().unwrap() as u32;
    let spec = sec_key_spec(vm, key, algo);
    invoke_native(vm, "javax/crypto/Mac", "init", "V", None, false, &[mac, spec]).unwrap();
    mac
}

fn sec_mac_update(vm: &mut Vm, mac: u32, data: &[u8]) {
    let arr = sec_bytes(vm, data);
    invoke_native(vm, "javax/crypto/Mac", "update", "VL", None, false, &[mac, arr]).unwrap();
}

fn sec_mac_finish(vm: &mut Vm, mac: u32) -> Vec<u8> {
    let out = invoke_native(vm, "javax/crypto/Mac", "doFinal", "L", None, false, &[mac]).unwrap().unwrap() as u32;
    sec_read_bytes(vm, out)
}

fn sec_field_bytes_len(vm: &Vm, id: u32, field: &str) -> usize {
    let buf_id = match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(field).copied().unwrap_or(0),
        _ => panic!("expected instance"),
    };
    match vm.heap.get(buf_id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
        _ => panic!("expected byte array field"),
    }
}

#[test]
fn sec_mac_streaming_vectors_clone_reset_bounded() {
    // RFC 4231 case 1 (RFC 2202 for MD5/SHA-1), fed in split updates.
    let cases = [
        ("HmacMD5", "5ccec34ea9656392457fa1ac27f08fbc"),
        ("HmacSHA1", "b617318655057264e28bc0b6fb378c8ef146be00"),
        ("HmacSHA224", "896fb1128abbdf196832107cd49df33f47b4b1169912ba4f53684b22"),
        ("HmacSHA256", "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"),
        ("HmacSHA384", "afd03944d84895626b0825f4ab46907f15f9dadbe4101ec682aa034c7cebc59cfaea9ea9076ede7f4af152e8b2fa9cb6"),
        ("HmacSHA512", "87aa7cdea5ef619d4ff0b4241a1d6cb02379f4e2ce4ec2787ad0b30545e17cdedaa833b7d6b8a702038b274eaea3f4e4be9d914eeb61f1702e696c203a126854"),
    ];
    for (algo, expected) in cases {
        let mut vm = Vm::new();
        let mac = sec_mac_init(&mut vm, algo, &[0x0b; 20]);
        sec_mac_update(&mut vm, mac, b"Hi ");
        sec_mac_update(&mut vm, mac, b"There");
        assert_eq!(sec_mac_finish(&mut vm, mac), sec_hex(expected), "{algo} split");
        // doFinal resets to the initialized state: same input, same MAC.
        sec_mac_update(&mut vm, mac, b"Hi There");
        assert_eq!(sec_mac_finish(&mut vm, mac), sec_hex(expected), "{algo} reuse after doFinal");
    }

    // Key longer than the block size is hashed first (RFC 4231 case 6).
    let mut vm = Vm::new();
    let mac = sec_mac_init(&mut vm, "HmacSHA256", &[0xaa; 131]);
    sec_mac_update(&mut vm, mac, b"Test Using Larger Than Block-Size Key - Hash Key First");
    assert_eq!(sec_mac_finish(&mut vm, mac), sec_hex("60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"));

    // Clone mid-stream, then diverge; reset discards partial input.
    let mut vm = Vm::new();
    let mac = sec_mac_init(&mut vm, "HmacSHA256", b"Jefe");
    sec_mac_update(&mut vm, mac, b"what do ya ");
    let cloned = invoke_native(&mut vm, "javax/crypto/Mac", "clone", "L", None, false, &[mac]).unwrap().unwrap() as u32;
    sec_mac_update(&mut vm, mac, b"want for nothing?");
    sec_mac_update(&mut vm, cloned, b"want for something?");
    assert_eq!(sec_mac_finish(&mut vm, mac), sec_hex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"));
    assert_ne!(sec_mac_finish(&mut vm, cloned), sec_hex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"));

    sec_mac_update(&mut vm, mac, b"garbage");
    invoke_native(&mut vm, "javax/crypto/Mac", "reset", "V", None, false, &[mac]).unwrap();
    sec_mac_update(&mut vm, mac, b"what do ya want for nothing?");
    assert_eq!(sec_mac_finish(&mut vm, mac), sec_hex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"));

    // One million bytes in chunks: state stays bounded, result is exact.
    let chunk = vec![b'a'; 65_536];
    let mut fed = 0usize;
    while fed < 1_000_000 {
        let take = chunk.len().min(1_000_000 - fed);
        sec_mac_update(&mut vm, mac, &chunk[..take]);
        fed += take;
    }
    assert!(sec_field_bytes_len(&vm, mac, "buffer") <= 256, "Mac state must stay bounded");
    assert_eq!(sec_mac_finish(&mut vm, mac), sec_hex("abce68067d665c96b6f4491fdc3de999dc09731b2d50a1f5e758d9ed583319d6"));

    // Uninitialized use throws; ByteBuffer update advances position;
    // a too-small doFinal output keeps the state for a retry.
    let mut vm = Vm::new();
    let mac = sec_get_instance(&mut vm, "javax/crypto/Mac", "HmacSHA256").unwrap().unwrap() as u32;
    let arr = sec_bytes(&mut vm, b"abc");
    let err = invoke_native(&mut vm, "javax/crypto/Mac", "update", "VL", None, false, &[mac, arr]).unwrap_err();
    assert!(err.contains("IllegalStateException"), "{err}");
    let err = invoke_native(&mut vm, "javax/crypto/Mac", "doFinal", "L", None, false, &[mac]).unwrap_err();
    assert!(err.contains("IllegalStateException"), "{err}");
    invoke_native(&mut vm, "javax/crypto/Mac", "reset", "V", None, false, &[mac]).unwrap();

    let mac = sec_mac_init(&mut vm, "HmacSHA256", b"Jefe");
    let buffer = create_byte_buffer(&mut vm, b"what do ya want for nothing?", false);
    invoke_native(&mut vm, "javax/crypto/Mac", "update", "VL", None, false, &[mac, buffer]).unwrap();
    let position = match vm.heap.get(buffer) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("_position").copied().unwrap_or(0),
        _ => panic!("expected ByteBuffer"),
    };
    assert_eq!(position, 28);

    let small = sec_bytes(&mut vm, &[0u8; 4]);
    let err = invoke_native(&mut vm, "javax/crypto/Mac", "doFinal", "VLI", None, false, &[mac, small, 0]).unwrap_err();
    assert!(err.contains("ShortBufferException"), "{err}");
    assert_eq!(sec_mac_finish(&mut vm, mac), sec_hex("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"));
}

#[test]
fn sec_signature_streaming_reset_bounded() {
    // Fixed 1024-bit RSA test keypair (PKCS#8 private, SPKI public).
    let key_der = sec_hex("30820278020100300d06092a864886f70d0101010500048202623082025e02010002818100cdc339ba074d7c7877f49bbfda001493b5c28b3a37b64bc750239288cf57432bbbbafb6c78c60736effd0bfc1fa93c1d64c60d9144d1f79ce007b9325717a9671777ac083ed11a52385cdb63104d4699fe70a3aaf401a663a3e16b10af06d9a883d725be75de7fe7da533263253f6459ff4028bacac2c9244e442a1b8bd9dae9020301000102818100a6f750148070841c4d5a9437edf23ac051b177c0da0c771959124489f795dbcfd51a39831fcdb17506f0d394d72c40b7a95a7d0ff04461254f357536402dd72b776a695363064bed66f56bd303f70f83e1945074509da4e05e986681ec81a3751b37602c137685672058041e277cfd68d62e981534b804963bf9827bf293c1c1024100f321fae7145bc3b28330dd8faaed2bf4708841d1f24156e045e1ebcd68ea9a965bfc98505cb0e9c4b356a318d9cb229333f7bb5bf6286f0a1df50d250f7a12bd024100d8a6f22a5e44342880cd8cc195f747c94e67129bddad2ececfeda4603d19d6f1a8b550c7409eab45928d169651199e1dcf9e3cca4582ae4b8e86d876e9fa219d02407a1b2cb9753e08f0d4766c2fc5364c06fda550f931e3a2d00c08c4b66ae4b8329f8c22aae9826845439455611bb0ab72a67cda79fb0c9f87c337d91c2dc3af3902410081d348ba6ad2a40ec1606b4076054057394c3ab27c1c13388b10f4b756e5ed0fd2f113fed292423fe699f5370e523395d99c110184b5d28c245459d2a852e361024100d8df663b4748beb985e23ef402d48c68f955167df488eeeb3642e66d1f9897ec4828447186f92f68d6ec1c94c73080f618c9f271a30cee26f5035b5ce8fff86b");
    let pub_der = sec_hex("30819f300d06092a864886f70d010101050003818d0030818902818100cdc339ba074d7c7877f49bbfda001493b5c28b3a37b64bc750239288cf57432bbbbafb6c78c60736effd0bfc1fa93c1d64c60d9144d1f79ce007b9325717a9671777ac083ed11a52385cdb63104d4699fe70a3aaf401a663a3e16b10af06d9a883d725be75de7fe7da533263253f6459ff4028bacac2c9244e442a1b8bd9dae90203010001");

    let mut vm = Vm::new();
    let make_key = |vm: &mut Vm, class: &str, field: &str, der: &[u8]| {
        let der_id = sec_bytes(vm, der);
        let id = alloc_instance(vm, class);
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
            fields.insert(field.to_string(), der_id);
        }
        id
    };
    let private_key = make_key(&mut vm, "Ljava/security/interfaces/RSAPrivateKey;", "keyBytes", &key_der);
    let public_key = make_key(&mut vm, "Ljava/security/interfaces/RSAPublicKey;", "encoded", &pub_der);

    // Uninitialized update/sign/verify throw SignatureException.
    let sig = sec_get_instance(&mut vm, "java/security/Signature", "SHA256withRSA").unwrap().unwrap() as u32;
    let arr = sec_bytes(&mut vm, b"abc");
    let err = invoke_native(&mut vm, "java/security/Signature", "update", "VL", None, false, &[sig, arr]).unwrap_err();
    assert!(err.contains("SignatureException"), "{err}");
    let err = invoke_native(&mut vm, "java/security/Signature", "sign", "L", None, false, &[sig]).unwrap_err();
    assert!(err.contains("SignatureException"), "{err}");

    // Split updates sign the same as one update; sign resets, so
    // feeding the same message again reproduces the signature.
    invoke_native(&mut vm, "java/security/Signature", "initSign", "V", None, false, &[sig, private_key]).unwrap();
    for chunk in [&b"a"[..], &b"b"[..], &b"c"[..]] {
        let arr = sec_bytes(&mut vm, chunk);
        invoke_native(&mut vm, "java/security/Signature", "update", "VL", None, false, &[sig, arr]).unwrap();
    }
    let sig1_id = invoke_native(&mut vm, "java/security/Signature", "sign", "L", None, false, &[sig]).unwrap().unwrap() as u32;
    let sig1 = sec_read_bytes(&vm, sig1_id);
    assert_eq!(sig1.len(), 128);

    let arr = sec_bytes(&mut vm, b"abc");
    invoke_native(&mut vm, "java/security/Signature", "update", "VL", None, false, &[sig, arr]).unwrap();
    let sig2_id = invoke_native(&mut vm, "java/security/Signature", "sign", "L", None, false, &[sig]).unwrap().unwrap() as u32;
    assert_eq!(sec_read_bytes(&vm, sig2_id), sig1, "sign must reset to the initialized state");

    // Verify in split updates, reuse after verify, tamper fails,
    // truncated signature is an exception rather than false.
    let verifier = sec_get_instance(&mut vm, "java/security/Signature", "SHA256withRSA").unwrap().unwrap() as u32;
    invoke_native(&mut vm, "java/security/Signature", "initVerify", "V", None, false, &[verifier, public_key]).unwrap();
    for chunk in [&b"ab"[..], &b"c"[..]] {
        let arr = sec_bytes(&mut vm, chunk);
        invoke_native(&mut vm, "java/security/Signature", "update", "VL", None, false, &[verifier, arr]).unwrap();
    }
    let sig_arr = sec_bytes(&mut vm, &sig1);
    assert_eq!(invoke_native(&mut vm, "java/security/Signature", "verify", "Z", None, false, &[verifier, sig_arr]).unwrap(), Some(1));

    let arr = sec_bytes(&mut vm, b"abd");
    invoke_native(&mut vm, "java/security/Signature", "update", "VL", None, false, &[verifier, arr]).unwrap();
    let sig_arr = sec_bytes(&mut vm, &sig1);
    assert_eq!(invoke_native(&mut vm, "java/security/Signature", "verify", "Z", None, false, &[verifier, sig_arr]).unwrap(), Some(0));

    let arr = sec_bytes(&mut vm, b"abc");
    invoke_native(&mut vm, "java/security/Signature", "update", "VL", None, false, &[verifier, arr]).unwrap();
    let short_sig = sec_bytes(&mut vm, &sig1[..64]);
    let err = invoke_native(&mut vm, "java/security/Signature", "verify", "Z", None, false, &[verifier, short_sig]).unwrap_err();
    assert!(err.contains("SignatureException"), "{err}");

    // One million bytes in chunks: state stays bounded.
    invoke_native(&mut vm, "java/security/Signature", "initSign", "V", None, false, &[sig, private_key]).unwrap();
    let chunk = vec![b'a'; 65_536];
    let mut fed = 0usize;
    while fed < 1_000_000 {
        let take = chunk.len().min(1_000_000 - fed);
        let arr = sec_bytes(&mut vm, &chunk[..take]);
        invoke_native(&mut vm, "java/security/Signature", "update", "VL", None, false, &[sig, arr]).unwrap();
        fed += take;
    }
    assert!(sec_field_bytes_len(&vm, sig, "data") <= 256, "Signature state must stay bounded");
    let big_sig_id = invoke_native(&mut vm, "java/security/Signature", "sign", "L", None, false, &[sig]).unwrap().unwrap() as u32;
    assert_eq!(sec_read_bytes(&vm, big_sig_id).len(), 128);
}

fn sec_cipher_init(vm: &mut Vm, trans: &str, opmode: u32, key: &[u8], iv: Option<&[u8]>) -> u32 {
    let cipher = sec_get_instance(vm, "javax/crypto/Cipher", trans).unwrap().unwrap() as u32;
    let spec = sec_key_spec(vm, key, "AES");
    match iv {
        Some(iv) => {
            let iv_arr = sec_bytes(vm, iv);
            let iv_spec = alloc_instance(vm, "Ljavax/crypto/spec/IvParameterSpec;");
            invoke_native(vm, "javax/crypto/spec/IvParameterSpec", "<init>", "V", None, false, &[iv_spec, iv_arr]).unwrap();
            invoke_native(vm, "javax/crypto/Cipher", "init", "V", None, false, &[cipher, opmode, spec, iv_spec]).unwrap();
        }
        None => {
            invoke_native(vm, "javax/crypto/Cipher", "init", "V", None, false, &[cipher, opmode, spec]).unwrap();
        }
    }
    cipher
}

fn sec_cipher_update(vm: &mut Vm, cipher: u32, data: &[u8]) -> Vec<u8> {
    let arr = sec_bytes(vm, data);
    let out = invoke_native(vm, "javax/crypto/Cipher", "update", "L", None, false, &[cipher, arr]).unwrap().unwrap() as u32;
    sec_read_bytes(vm, out)
}

fn sec_cipher_final(vm: &mut Vm, cipher: u32, data: &[u8]) -> Vec<u8> {
    let arr = sec_bytes(vm, data);
    let out = invoke_native(vm, "javax/crypto/Cipher", "doFinal", "L", None, false, &[cipher, arr]).unwrap().unwrap() as u32;
    sec_read_bytes(vm, out)
}

#[test]
fn sec_cipher_streaming_nist_vectors_and_state() {
    // NIST SP 800-38A AES-128 ECB/CBC vectors, NoPadding, split updates.
    let key = sec_hex("2b7e151628aed2a6abf7158809cf4f3c");
    let iv = sec_hex("000102030405060708090a0b0c0d0e0f");
    let plain = sec_hex("6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e5130c81c46a35ce411e5fbc1191a0a52eff69f2445df4f9b17ad2b417be66c3710");
    let cases = [
        ("AES/ECB/NoPadding", None, "3ad77bb40d7a3660a89ecaf32466ef97f5d3d58503b9699de785895a96fdbaaf43b1cd7f598ece23881b00e3ed0306887b0c785e27e8ad3f8223207104725dd4"),
        ("AES/CBC/NoPadding", Some(&iv[..]), "7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b273bed6b8e3c1743b7116e69e222295163ff1caa1681fac09120eca307586e1a7"),
    ];
    for (trans, iv_arg, expected) in cases {
        let mut vm = Vm::new();
        let cipher = sec_cipher_init(&mut vm, trans, 1, &key, iv_arg);
        let mut ct = Vec::new();
        ct.extend(sec_cipher_update(&mut vm, cipher, &plain[..10]));
        assert!(sec_field_bytes_len(&vm, cipher, "buffer") <= 31);
        ct.extend(sec_cipher_update(&mut vm, cipher, &plain[10..40]));
        ct.extend(sec_cipher_final(&mut vm, cipher, &plain[40..]));
        assert_eq!(ct, sec_hex(expected), "{trans} encrypt split");

        // doFinal reset the cipher: encrypting again without init
        // reproduces the same ciphertext, IV included.
        assert_eq!(sec_cipher_final(&mut vm, cipher, &plain), sec_hex(expected), "{trans} reuse after doFinal");

        let cipher = sec_cipher_init(&mut vm, trans, 2, &key, iv_arg);
        let mut pt = Vec::new();
        pt.extend(sec_cipher_update(&mut vm, cipher, &ct[..17]));
        pt.extend(sec_cipher_update(&mut vm, cipher, &ct[17..]));
        pt.extend(sec_cipher_final(&mut vm, cipher, &[]));
        assert_eq!(pt, plain, "{trans} decrypt split");
    }

    // Padded decrypt holds the last full block until doFinal.
    let mut vm = Vm::new();
    let cipher = sec_cipher_init(&mut vm, "AES/CBC/PKCS5Padding", 1, &key, Some(&iv));
    assert_eq!(invoke_native(&mut vm, "javax/crypto/Cipher", "getOutputSize", "I", None, false, &[cipher, 0]).unwrap(), Some(16));
    assert_eq!(invoke_native(&mut vm, "javax/crypto/Cipher", "getOutputSize", "I", None, false, &[cipher, 17]).unwrap(), Some(32));
    let mut ct = sec_cipher_update(&mut vm, cipher, &plain[..10]);
    assert_eq!(ct.len(), 0);
    ct.extend(sec_cipher_update(&mut vm, cipher, &plain[10..]));
    assert_eq!(ct.len(), 64);
    ct.extend(sec_cipher_final(&mut vm, cipher, &[]));
    assert_eq!(ct.len(), 80);

    let cipher = sec_cipher_init(&mut vm, "AES/CBC/PKCS5Padding", 2, &key, Some(&iv));
    assert_eq!(sec_cipher_update(&mut vm, cipher, &ct[..16]).len(), 0, "padded decrypt holds first block");
    let mut pt = sec_cipher_update(&mut vm, cipher, &ct[16..]);
    assert_eq!(pt.len(), 64);
    pt.extend(sec_cipher_final(&mut vm, cipher, &[]));
    assert_eq!(pt, plain);

    // Output-array and ByteBuffer forms, short buffers keep state.
    let cipher = sec_cipher_init(&mut vm, "AES/ECB/PKCS5Padding", 1, &key, None);
    let input = sec_bytes(&mut vm, &plain[..32]);
    let out_arr = sec_bytes(&mut vm, &[0u8; 64]);
    let n = invoke_native(&mut vm, "javax/crypto/Cipher", "update", "ILIIL", None, false, &[cipher, input, 0, 32, out_arr]).unwrap().unwrap();
    assert_eq!(n, 32);
    let small = sec_bytes(&mut vm, &[0u8; 4]);
    let empty = sec_bytes(&mut vm, &[]);
    let err = invoke_native(&mut vm, "javax/crypto/Cipher", "doFinal", "ILIILI", None, false, &[cipher, empty, 0, 0, small, 0]).unwrap_err();
    assert!(err.contains("ShortBufferException"), "{err}");
    let final_arr = sec_bytes(&mut vm, &[0u8; 16]);
    let n = invoke_native(&mut vm, "javax/crypto/Cipher", "doFinal", "ILIILI", None, false, &[cipher, empty, 0, 0, final_arr, 0]).unwrap().unwrap();
    assert_eq!(n, 16, "short-buffer doFinal must not consume state");

    let cipher = sec_cipher_init(&mut vm, "AES/ECB/PKCS5Padding", 1, &key, None);
    let in_buffer = create_byte_buffer(&mut vm, &plain[..20], false);
    let out_buffer = create_byte_buffer(&mut vm, &[0u8; 64], false);
    let n = invoke_native(&mut vm, "javax/crypto/Cipher", "update", "ILL", None, false, &[cipher, in_buffer, out_buffer]).unwrap().unwrap();
    assert_eq!(n, 16);
    let in_empty = create_byte_buffer(&mut vm, &[], false);
    let n = invoke_native(&mut vm, "javax/crypto/Cipher", "doFinal", "ILL", None, false, &[cipher, in_empty, out_buffer]).unwrap().unwrap();
    assert_eq!(n, 16);

    // IllegalBlockSize keeps held bytes; BadPadding resets.
    let cipher = sec_cipher_init(&mut vm, "AES/ECB/NoPadding", 2, &key, None);
    sec_cipher_update(&mut vm, cipher, &[0u8; 10]);
    let arr = sec_bytes(&mut vm, &[0u8; 7]);
    let err = invoke_native(&mut vm, "javax/crypto/Cipher", "doFinal", "L", None, false, &[cipher, arr]).unwrap_err();
    assert!(err.contains("IllegalBlockSizeException"), "{err}");
    assert_eq!(sec_cipher_final(&mut vm, cipher, &[0u8; 6]).len(), 16, "held bytes survive IllegalBlockSize");

    let cipher = sec_cipher_init(&mut vm, "AES/ECB/PKCS5Padding", 1, &key, None);
    let mut bad = sec_cipher_final(&mut vm, cipher, b"0123456789abcdef");
    *bad.last_mut().unwrap() ^= 1;
    let cipher = sec_cipher_init(&mut vm, "AES/ECB/PKCS5Padding", 2, &key, None);
    let arr = sec_bytes(&mut vm, &bad);
    let err = invoke_native(&mut vm, "javax/crypto/Cipher", "doFinal", "L", None, false, &[cipher, arr]).unwrap_err();
    assert!(err.contains("BadPaddingException"), "{err}");
    assert_eq!(invoke_native(&mut vm, "javax/crypto/Cipher", "getOutputSize", "I", None, false, &[cipher, 0]).unwrap(), Some(0), "BadPadding resets");

    // Uninitialized use throws; 1MB in chunks keeps held state bounded.
    let cipher = sec_get_instance(&mut vm, "javax/crypto/Cipher", "AES/ECB/PKCS5Padding").unwrap().unwrap() as u32;
    let arr = sec_bytes(&mut vm, &[0u8; 16]);
    let err = invoke_native(&mut vm, "javax/crypto/Cipher", "update", "L", None, false, &[cipher, arr]).unwrap_err();
    assert!(err.contains("IllegalStateException"), "{err}");
    let err = invoke_native(&mut vm, "javax/crypto/Cipher", "getOutputSize", "I", None, false, &[cipher, 16]).unwrap_err();
    assert!(err.contains("IllegalStateException"), "{err}");

    let cipher = sec_cipher_init(&mut vm, "AES/CBC/PKCS5Padding", 1, &key, Some(&iv));
    let chunk = vec![b'a'; 65_536];
    let mut produced = 0usize;
    let mut fed = 0usize;
    while fed < 1_000_000 {
        let take = chunk.len().min(1_000_000 - fed);
        produced += sec_cipher_update(&mut vm, cipher, &chunk[..take]).len();
        fed += take;
    }
    assert!(sec_field_bytes_len(&vm, cipher, "buffer") <= 31, "Cipher held state must stay bounded");
    produced += sec_cipher_final(&mut vm, cipher, &[]).len();
    assert_eq!(produced, 1_000_016);
}

#[test]
fn sec_keygenerator_generate_then_use_and_des_parity() {
    let mut vm = Vm::new();

    // Generated AES key actually encrypts and decrypts; algorithm name
    // is canonical even when requested in lower case.
    let kg = sec_get_instance(&mut vm, "javax/crypto/KeyGenerator", "aes").unwrap().unwrap() as u32;
    let algo_id = invoke_native(&mut vm, "javax/crypto/KeyGenerator", "getAlgorithm", "L", None, false, &[kg]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(algo_id), Some("AES"));
    let key = invoke_native(&mut vm, "javax/crypto/KeyGenerator", "generateKey", "L", None, false, &[kg]).unwrap().unwrap() as u32;
    let enc_id = invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "getEncoded", "L", None, false, &[key]).unwrap().unwrap() as u32;
    let key_bytes = sec_read_bytes(&vm, enc_id);
    assert!(matches!(key_bytes.len(), 16 | 24 | 32));

    let cipher = sec_cipher_init(&mut vm, "AES/ECB/PKCS5Padding", 1, &key_bytes, None);
    let ct = sec_cipher_final(&mut vm, cipher, b"generated key roundtrip");
    let cipher = sec_cipher_init(&mut vm, "AES/ECB/PKCS5Padding", 2, &key_bytes, None);
    assert_eq!(sec_cipher_final(&mut vm, cipher, &ct), b"generated key roundtrip".to_vec());

    // Generated HMAC key actually MACs.
    let kg = sec_get_instance(&mut vm, "javax/crypto/KeyGenerator", "HmacSHA256").unwrap().unwrap() as u32;
    let key = invoke_native(&mut vm, "javax/crypto/KeyGenerator", "generateKey", "L", None, false, &[kg]).unwrap().unwrap() as u32;
    let mac = sec_get_instance(&mut vm, "javax/crypto/Mac", "HmacSHA256").unwrap().unwrap() as u32;
    invoke_native(&mut vm, "javax/crypto/Mac", "init", "V", None, false, &[mac, key]).unwrap();
    sec_mac_update(&mut vm, mac, b"abc");
    assert_eq!(sec_mac_finish(&mut vm, mac).len(), 32);

    // DES/DESede keys have odd parity in every byte.
    for (algo, len) in [("DES", 8usize), ("DESede", 24), ("ARCFOUR", 16), ("ChaCha20", 32), ("Blowfish", 16)] {
        let kg = sec_get_instance(&mut vm, "javax/crypto/KeyGenerator", algo).unwrap().unwrap() as u32;
        let key = invoke_native(&mut vm, "javax/crypto/KeyGenerator", "generateKey", "L", None, false, &[kg]).unwrap().unwrap() as u32;
        let enc_id = invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "getEncoded", "L", None, false, &[key]).unwrap().unwrap() as u32;
        let bytes = sec_read_bytes(&vm, enc_id);
        assert_eq!(bytes.len(), len, "{algo} key length");
        if algo == "DES" || algo == "DESede" {
            assert!(bytes.iter().all(|b| b.count_ones() % 2 == 1), "{algo} odd parity: {bytes:02x?}");
        }
    }

    // Invalid key size throws at init, not at generateKey.
    let kg = sec_get_instance(&mut vm, "javax/crypto/KeyGenerator", "AES").unwrap().unwrap() as u32;
    let err = invoke_native(&mut vm, "javax/crypto/KeyGenerator", "init", "V", Some("(I)V"), false, &[kg, 129]).unwrap_err();
    assert!(err.contains("InvalidParameterException"), "{err}");
}

#[test]
fn sec_pbkdf2_utf8_password_and_spec_copies() {
    // Expected values captured from a JDK: password chars are UTF-8
    // encoded, including surrogate pairs, with '?' for unpaired
    // surrogates. Low-byte truncation derives different keys here.
    let cases: &[(&[u16], &str)] = &[
        (&[0x00e9], "4080872b14459b4502cd37b532400593bbd50cef"),
        (&[0x20ac], "88685b0b768514ab2f958dd0da9c94eab4eecab5"),
        (&[0x0100], "26e62febac9b2790296cb68bc913906f5c900b42"),
        (&[0x0080], "44de54a53d462ed9eaa0ea9f434753995af66292"),
        (&[0x00e9, 0x20ac, 0x0078], "913278dd956d9f66c4dc7e1741a4e4a4e8f196fb"),
        (&[0xd83d, 0xde00], "3b79a17c48e6b7f6554cadcc8089279e5e40a08b"),
        (&[0xd800], "33efe6ebb151e9922d37986c56bf577fa28e0780"),
    ];

    for (password, expected) in cases {
        let mut vm = Vm::new();
        let factory = sec_get_instance(&mut vm, "javax/crypto/SecretKeyFactory", "PBKDF2WithHmacSHA1").unwrap().unwrap() as u32;
        let pw_arr = vm.heap.alloc(DalvikObject::Array {
            element_type: dalvikvm::vm::intern_class_name("C"),
            data: ArrayData::Char(password.to_vec()),
        });
        let salt_arr = sec_bytes(&mut vm, b"salt");
        let spec = alloc_instance(&mut vm, "Ljavax/crypto/spec/PBEKeySpec;");
        invoke_native(&mut vm, "javax/crypto/spec/PBEKeySpec", "<init>", "V", Some("([C[BII)V"), false, &[spec, pw_arr, salt_arr, 1, 160]).unwrap();

        // Mutating the guest arrays after construction must not
        // change the spec, and getPassword returns a copy.
        if let Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) = vm.heap.get_mut(pw_arr) {
            c[0] = 'z' as u16;
        }
        let got_pw = invoke_native(&mut vm, "javax/crypto/spec/PBEKeySpec", "getPassword", "L", None, false, &[spec]).unwrap().unwrap() as u32;
        assert_ne!(got_pw, pw_arr);
        match vm.heap.get(got_pw) {
            Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => assert_eq!(c, password),
            _ => panic!("expected password copy"),
        }

        let key = invoke_native(&mut vm, "javax/crypto/SecretKeyFactory", "generateSecret", "L", None, false, &[factory, spec]).unwrap().unwrap() as u32;
        let enc_id = invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "getEncoded", "L", None, false, &[key]).unwrap().unwrap() as u32;
        assert_eq!(sec_read_bytes(&vm, enc_id), sec_hex(expected), "password {password:04x?}");
    }

    // No key length in the spec is an error, not a silent default;
    // clearPassword zeroes only the spec copy and blocks reuse.
    let mut vm = Vm::new();
    let factory = sec_get_instance(&mut vm, "javax/crypto/SecretKeyFactory", "PBKDF2WithHmacSHA256").unwrap().unwrap() as u32;
    let pw_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("C"),
        data: ArrayData::Char("password".chars().map(|c| c as u16).collect()),
    });
    let salt_arr = sec_bytes(&mut vm, b"salt");
    let spec = alloc_instance(&mut vm, "Ljavax/crypto/spec/PBEKeySpec;");
    invoke_native(&mut vm, "javax/crypto/spec/PBEKeySpec", "<init>", "V", Some("([C[BI)V"), false, &[spec, pw_arr, salt_arr, 1]).unwrap();
    assert_eq!(invoke_native(&mut vm, "javax/crypto/spec/PBEKeySpec", "getIterationCount", "I", None, false, &[spec]).unwrap(), Some(1));
    let err = invoke_native(&mut vm, "javax/crypto/SecretKeyFactory", "generateSecret", "L", None, false, &[factory, spec]).unwrap_err();
    assert!(err.contains("InvalidKeySpecException"), "{err}");

    let spec = alloc_instance(&mut vm, "Ljavax/crypto/spec/PBEKeySpec;");
    invoke_native(&mut vm, "javax/crypto/spec/PBEKeySpec", "<init>", "V", Some("([C[BII)V"), false, &[spec, pw_arr, salt_arr, 1, 256]).unwrap();
    invoke_native(&mut vm, "javax/crypto/spec/PBEKeySpec", "clearPassword", "V", None, false, &[spec]).unwrap();
    match vm.heap.get(pw_arr) {
        Some(DalvikObject::Array { data: ArrayData::Char(c), .. }) => assert_eq!(c[0], 'p' as u16, "guest array must not be cleared"),
        _ => panic!("expected guest password array"),
    }
    let err = invoke_native(&mut vm, "javax/crypto/spec/PBEKeySpec", "getPassword", "L", None, false, &[spec]).unwrap_err();
    assert!(err.contains("IllegalStateException"), "{err}");
    let err = invoke_native(&mut vm, "javax/crypto/SecretKeyFactory", "generateSecret", "L", None, false, &[factory, spec]).unwrap_err();
    assert!(err.contains("InvalidKeySpecException"), "{err}");

    // Empty salt and non-positive iterations throw at construction.
    let empty_salt = sec_bytes(&mut vm, &[]);
    let spec = alloc_instance(&mut vm, "Ljavax/crypto/spec/PBEKeySpec;");
    let err = invoke_native(&mut vm, "javax/crypto/spec/PBEKeySpec", "<init>", "V", Some("([C[BII)V"), false, &[spec, pw_arr, empty_salt, 1, 256]).unwrap_err();
    assert!(err.contains("IllegalArgumentException"), "{err}");
}

#[test]
fn test_resource_bundle_key_enumeration() {
    let mut vm = Vm::new();
    let first = vm.heap.alloc_string("alpha");
    let second = vm.heap.alloc_string("beta");
    let elements = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(vec![first, second]),
    });
    let mut fields = dalvikvm::hash::InternalMap::default();
    fields.insert("elements".to_string(), elements);
    fields.insert("cursor".to_string(), 0);
    let enumeration = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/util/ResourceBundle$KeyEnumeration;"),
        fields: fields.into(),
    });

    let class = "java/util/ResourceBundle$KeyEnumeration";
    assert_eq!(invoke_native(&mut vm, class, "hasMoreElements", "Z", None, false, &[enumeration]).unwrap(), Some(1));
    assert_eq!(invoke_native(&mut vm, class, "nextElement", "L", None, false, &[enumeration]).unwrap(), Some(first as u64));
    assert_eq!(invoke_native(&mut vm, class, "nextElement", "L", None, false, &[enumeration]).unwrap(), Some(second as u64));
    assert_eq!(invoke_native(&mut vm, class, "hasMoreElements", "Z", None, false, &[enumeration]).unwrap(), Some(0));
    let err = invoke_native(&mut vm, class, "nextElement", "L", None, false, &[enumeration]).unwrap_err();
    assert!(err.contains("NoSuchElementException"), "{err}");
}

#[test]
fn test_char_sequence_is_empty_uses_receiver_length() {
    let mut vm = Vm::new();
    let class = "java/lang/CharSequence";

    let text = vm.heap.alloc_string("abc");
    assert_eq!(invoke_native(&mut vm, class, "isEmpty", "Z", Some("()Z"), false, &[text]).unwrap(), Some(0));
    let empty = vm.heap.alloc_string("");
    assert_eq!(invoke_native(&mut vm, class, "isEmpty", "Z", Some("()Z"), false, &[empty]).unwrap(), Some(1));

    let value = vm.heap.alloc_string("xy");
    let mut fields = dalvikvm::hash::InternalMap::default();
    fields.insert("value".to_string(), value);
    let builder = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/StringBuilder;"),
        fields: fields.into(),
    });
    assert_eq!(invoke_native(&mut vm, class, "isEmpty", "Z", Some("()Z"), false, &[builder]).unwrap(), Some(0));

    let hb = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("C"),
        data: ArrayData::Char(vec!['a' as u16, 'b' as u16, 'c' as u16]),
    });
    let mut fields = dalvikvm::hash::InternalMap::default();
    fields.insert("hb".to_string(), hb);
    fields.insert("position".to_string(), 1);
    fields.insert("limit".to_string(), 3);
    fields.insert("capacity".to_string(), 3);
    let buffer = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/nio/CharBuffer;"),
        fields: fields.into(),
    });
    assert_eq!(invoke_native(&mut vm, class, "isEmpty", "Z", Some("()Z"), false, &[buffer]).unwrap(), Some(0));

    let mut fields = dalvikvm::hash::InternalMap::default();
    fields.insert("hb".to_string(), hb);
    fields.insert("position".to_string(), 3);
    fields.insert("limit".to_string(), 3);
    fields.insert("capacity".to_string(), 3);
    let drained = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/nio/CharBuffer;"),
        fields: fields.into(),
    });
    assert_eq!(invoke_native(&mut vm, class, "isEmpty", "Z", Some("()Z"), false, &[drained]).unwrap(), Some(1));
}
