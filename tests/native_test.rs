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

#[test]
fn test_native_reflect_modifier() {
    let mut vm = Vm::new();
    let mods = 0x0001 | 0x0008 | 0x0010; // public static final

    let is_pub = invoke_native(&mut vm, "java/lang/reflect/Modifier", "isPublic", "Z", None, true, &[mods]).unwrap().unwrap();
    assert_eq!(is_pub, 1);

    let is_priv = invoke_native(&mut vm, "java/lang/reflect/Modifier", "isPrivate", "Z", None, true, &[mods]).unwrap().unwrap();
    assert_eq!(is_priv, 0);

    let is_stat = invoke_native(&mut vm, "java/lang/reflect/Modifier", "isStatic", "Z", None, true, &[mods]).unwrap().unwrap();
    assert_eq!(is_stat, 1);

    let is_fin = invoke_native(&mut vm, "java/lang/reflect/Modifier", "isFinal", "Z", None, true, &[mods]).unwrap().unwrap();
    assert_eq!(is_fin, 1);
}

#[test]
fn test_native_reflect_field() {
    let mut vm = Vm::new();
    let name_id = vm.heap.alloc_string("counter");
    let class_id = vm.heap.alloc(DalvikObject::Class("Lcom/example/MyClass;".to_string()));
    let int_type_id = vm.heap.alloc(DalvikObject::Class("I".to_string()));

    let mut field_map = HashMap::new();
    field_map.insert("name".to_string(), name_id as u32);
    field_map.insert("declaringClass".to_string(), class_id as u32);
    field_map.insert("type".to_string(), int_type_id as u32);
    field_map.insert("modifiers".to_string(), 0x0001); // public

    let field_obj = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/lang/reflect/Field;".to_string(),
        fields: field_map,
    });

    let mut target_fields = HashMap::new();
    target_fields.insert("counter".to_string(), 42);
    let target_obj = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Lcom/example/MyClass;".to_string(),
        fields: target_fields,
    });

    // Field.getInt(target)
    let val = invoke_native(&mut vm, "java/lang/reflect/Field", "getInt", "I", None, false, &[field_obj as u32, target_obj as u32]).unwrap().unwrap();
    assert_eq!(val, 42);

    // Field.setInt(target, 100)
    invoke_native(&mut vm, "java/lang/reflect/Field", "setInt", "V", None, false, &[field_obj as u32, target_obj as u32, 100]).unwrap();
    let val_after = invoke_native(&mut vm, "java/lang/reflect/Field", "getInt", "I", None, false, &[field_obj as u32, target_obj as u32]).unwrap().unwrap();
    assert_eq!(val_after, 100);

    // Field.setAccessible(true)
    invoke_native(&mut vm, "java/lang/reflect/Field", "setAccessible", "V", None, false, &[field_obj as u32, 1]).unwrap();
    let is_acc = invoke_native(&mut vm, "java/lang/reflect/Field", "isAccessible", "Z", None, false, &[field_obj as u32]).unwrap().unwrap();
    assert_eq!(is_acc, 1);
}

#[test]
fn test_native_reflect_constructor() {
    let mut vm = Vm::new();
    let class_id = vm.heap.alloc(DalvikObject::Class("Ljava/lang/StringBuilder;".to_string()));

    let mut ctor_map = HashMap::new();
    ctor_map.insert("declaringClass".to_string(), class_id as u32);
    ctor_map.insert("modifiers".to_string(), 0x0001); // public

    let ctor_obj = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/lang/reflect/Constructor;".to_string(),
        fields: ctor_map,
    });

    let empty_args = vm.heap.alloc(DalvikObject::Array {
        element_type: "Ljava/lang/Object;".to_string(),
        data: ArrayData::Object(vec![]),
    });

    // Constructor.newInstance(new Object[0])
    let inst_id = invoke_native(&mut vm, "java/lang/reflect/Constructor", "newInstance", "L", None, false, &[ctor_obj as u32, empty_args as u32]).unwrap().unwrap() as u32;
    match vm.heap.get(inst_id) {
        Some(DalvikObject::Instance { class_name, .. }) => {
            assert_eq!(class_name, "Ljava/lang/StringBuilder;");
        }
        _ => panic!("Expected Instance of StringBuilder"),
    }
}

#[test]
fn test_native_object_wait_notify() {
    let mut vm = Vm::new();
    let obj_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/lang/Object;".to_string(),
        fields: HashMap::new(),
    });

    // notify and notifyAll
    invoke_native(&mut vm, "java/lang/Object", "notify", "V", None, false, &[obj_id as u32]).unwrap();
    invoke_native(&mut vm, "java/lang/Object", "notifyAll", "V", None, false, &[obj_id as u32]).unwrap();

    // wait(1) with 1ms timeout
    invoke_native(&mut vm, "java/lang/Object", "wait", "V", None, false, &[obj_id as u32, 1, 0]).unwrap();

    // wait on null throws NPE
    let npe = invoke_native(&mut vm, "java/lang/Object", "wait", "V", None, false, &[0]);
    assert!(npe.is_err());
    assert!(npe.unwrap_err().contains("NullPointerException"));

    // wait with negative timeout throws IllegalArgumentException
    let iae = invoke_native(&mut vm, "java/lang/Object", "wait", "V", None, false, &[obj_id as u32, (-5i32) as u32, 0xffffffff]);
    assert!(iae.is_err());
    assert!(iae.unwrap_err().contains("IllegalArgumentException"));
}

#[test]
fn test_native_thread_concurrency() {
    let mut vm = Vm::new();

    // Thread.currentThread()
    let cur_id = invoke_native(&mut vm, "java/lang/Thread", "currentThread", "L", None, true, &[]).unwrap().unwrap() as u32;
    assert!(cur_id > 0);

    // Thread.getName() -> "main"
    let name_res = invoke_native(&mut vm, "java/lang/Thread", "getName", "L", None, false, &[cur_id]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(name_res), Some("main"));

    // Thread.setName("custom-main")
    let new_name_id = vm.heap.alloc_string("custom-main");
    invoke_native(&mut vm, "java/lang/Thread", "setName", "V", None, false, &[cur_id, new_name_id as u32]).unwrap();
    let name_after = invoke_native(&mut vm, "java/lang/Thread", "getName", "L", None, false, &[cur_id]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(name_after), Some("custom-main"));

    // Thread.sleep(1)
    invoke_native(&mut vm, "java/lang/Thread", "sleep", "V", None, true, &[1, 0]).unwrap();

    // Thread.sleep with negative millis throws IllegalArgumentException
    let iae = invoke_native(&mut vm, "java/lang/Thread", "sleep", "V", None, true, &[(-10i32) as u32, 0xffffffff]);
    assert!(iae.is_err());
    assert!(iae.unwrap_err().contains("IllegalArgumentException"));

    // New thread instance
    let thread_obj = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/lang/Thread;".to_string(),
        fields: HashMap::new(),
    });
    invoke_native(&mut vm, "java/lang/Thread", "<init>", "V", None, false, &[thread_obj as u32]).unwrap();

    // Before start: isAlive should be false
    let alive = invoke_native(&mut vm, "java/lang/Thread", "isAlive", "Z", None, false, &[thread_obj as u32]).unwrap().unwrap();
    assert_eq!(alive, 0);

    // start()
    invoke_native(&mut vm, "java/lang/Thread", "start", "V", None, false, &[thread_obj as u32]).unwrap();

    // join()
    invoke_native(&mut vm, "java/lang/Thread", "join", "V", None, false, &[thread_obj as u32]).unwrap();

    // After finish: isAlive should be false
    let alive_after = invoke_native(&mut vm, "java/lang/Thread", "isAlive", "Z", None, false, &[thread_obj as u32]).unwrap().unwrap();
    assert_eq!(alive_after, 0);

    // Starting again throws IllegalThreadStateException
    let err = invoke_native(&mut vm, "java/lang/Thread", "start", "V", None, false, &[thread_obj as u32]);
    assert!(err.is_err());
    assert!(err.unwrap_err().contains("IllegalThreadStateException"));

    // Interrupt
    invoke_native(&mut vm, "java/lang/Thread", "interrupt", "V", None, false, &[thread_obj as u32]).unwrap();
    let is_inter = invoke_native(&mut vm, "java/lang/Thread", "isInterrupted", "Z", None, false, &[thread_obj as u32]).unwrap().unwrap();
    assert_eq!(is_inter, 1);
}

#[test]
fn test_native_byte_and_short() {
    let mut vm = Vm::new();

    // Byte.valueOf(42)
    let b_obj = invoke_native(&mut vm, "java/lang/Byte", "valueOf", "L", None, true, &[42]).unwrap().unwrap() as u32;
    let b_val = invoke_native(&mut vm, "java/lang/Byte", "byteValue", "B", None, false, &[b_obj]).unwrap().unwrap();
    assert_eq!(b_val, 42);

    // Byte.parseByte("123")
    let str_123 = vm.heap.alloc_string("123");
    let parsed_b = invoke_native(&mut vm, "java/lang/Byte", "parseByte", "B", None, true, &[str_123 as u32]).unwrap().unwrap();
    assert_eq!(parsed_b, 123);

    // Short.valueOf(32000)
    let s_obj = invoke_native(&mut vm, "java/lang/Short", "valueOf", "L", None, true, &[32000]).unwrap().unwrap() as u32;
    let s_val = invoke_native(&mut vm, "java/lang/Short", "shortValue", "S", None, false, &[s_obj]).unwrap().unwrap();
    assert_eq!(s_val, 32000);

    // Short.parseShort("-1500")
    let str_neg = vm.heap.alloc_string("-1500");
    let parsed_s = invoke_native(&mut vm, "java/lang/Short", "parseShort", "S", None, true, &[str_neg as u32]).unwrap().unwrap();
    assert_eq!(parsed_s as i16, -1500);

    // Short.reverseBytes
    let rev = invoke_native(&mut vm, "java/lang/Short", "reverseBytes", "S", None, true, &[0x1234]).unwrap().unwrap();
    assert_eq!(rev, 0x3412);
}

#[test]
fn test_native_character() {
    let mut vm = Vm::new();

    // Character.isDigit
    assert_eq!(invoke_native(&mut vm, "java/lang/Character", "isDigit", "Z", None, true, &['5' as u32]).unwrap().unwrap(), 1);
    assert_eq!(invoke_native(&mut vm, "java/lang/Character", "isDigit", "Z", None, true, &['a' as u32]).unwrap().unwrap(), 0);

    // Character.isLetter
    assert_eq!(invoke_native(&mut vm, "java/lang/Character", "isLetter", "Z", None, true, &['X' as u32]).unwrap().unwrap(), 1);
    assert_eq!(invoke_native(&mut vm, "java/lang/Character", "isLetter", "Z", None, true, &['9' as u32]).unwrap().unwrap(), 0);

    // Character.isWhitespace
    assert_eq!(invoke_native(&mut vm, "java/lang/Character", "isWhitespace", "Z", None, true, &[' ' as u32]).unwrap().unwrap(), 1);
    assert_eq!(invoke_native(&mut vm, "java/lang/Character", "isWhitespace", "Z", None, true, &['\n' as u32]).unwrap().unwrap(), 1);
    assert_eq!(invoke_native(&mut vm, "java/lang/Character", "isWhitespace", "Z", None, true, &['A' as u32]).unwrap().unwrap(), 0);

    // Character.toUpperCase / toLowerCase
    assert_eq!(invoke_native(&mut vm, "java/lang/Character", "toUpperCase", "C", None, true, &['g' as u32]).unwrap().unwrap(), 'G' as u64);
    assert_eq!(invoke_native(&mut vm, "java/lang/Character", "toLowerCase", "C", None, true, &['Z' as u32]).unwrap().unwrap(), 'z' as u64);

    // Character.digit('f', 16) -> 15
    assert_eq!(invoke_native(&mut vm, "java/lang/Character", "digit", "I", None, true, &['f' as u32, 16]).unwrap().unwrap(), 15);
    // Character.digit('9', 8) -> -1
    assert_eq!(invoke_native(&mut vm, "java/lang/Character", "digit", "I", None, true, &['9' as u32, 8]).unwrap().unwrap() as i32, -1);
}

#[test]
fn test_native_math_advanced() {
    let mut vm = Vm::new();

    // Math.pow(2.0, 10.0) -> 1024.0
    let two = 2.0f64.to_bits();
    let ten = 10.0f64.to_bits();
    let pow_res = invoke_native(&mut vm, "java/lang/Math", "pow", "D", None, true, &[two as u32, (two >> 32) as u32, ten as u32, (ten >> 32) as u32]).unwrap().unwrap();
    assert_eq!(f64::from_bits(pow_res), 1024.0);

    // Math.round(5.7) -> 6
    let d_val = 5.7f64.to_bits();
    let round_res = invoke_native(&mut vm, "java/lang/Math", "round", "J", None, true, &[d_val as u32, (d_val >> 32) as u32]).unwrap().unwrap();
    assert_eq!(round_res, 6);

    // Math.sin(0.0) -> 0.0
    let zero = 0.0f64.to_bits();
    let sin_res = invoke_native(&mut vm, "java/lang/Math", "sin", "D", None, true, &[zero as u32, (zero >> 32) as u32]).unwrap().unwrap();
    assert_eq!(f64::from_bits(sin_res), 0.0);

    // Math.cos(0.0) -> 1.0
    let cos_res = invoke_native(&mut vm, "java/lang/Math", "cos", "D", None, true, &[zero as u32, (zero >> 32) as u32]).unwrap().unwrap();
    assert_eq!(f64::from_bits(cos_res), 1.0);

    // Math.log(1.0) -> 0.0
    let one = 1.0f64.to_bits();
    let log_res = invoke_native(&mut vm, "java/lang/Math", "log", "D", None, true, &[one as u32, (one >> 32) as u32]).unwrap().unwrap();
    assert_eq!(f64::from_bits(log_res), 0.0);

    // Math.random() in [0.0, 1.0)
    let rand_res = invoke_native(&mut vm, "java/lang/Math", "random", "D", None, true, &[]).unwrap().unwrap();
    let rand_f = f64::from_bits(rand_res);
    assert!((0.0..1.0).contains(&rand_f));
}

#[test]
fn test_native_regex_pattern_and_matcher() {
    let mut vm = Vm::new();

    // Pattern.compile("(\\w+):(\\d+)")
    let regex_str = vm.heap.alloc_string("(\\w+):(\\d+)");
    let pat_id = invoke_native(&mut vm, "java/util/regex/Pattern", "compile", "L", None, true, &[regex_str as u32]).unwrap().unwrap() as u32;

    // Pattern.matcher("foo:123 bar:456")
    let input_str = vm.heap.alloc_string("foo:123 bar:456");
    let mat_id = invoke_native(&mut vm, "java/util/regex/Pattern", "matcher", "L", None, false, &[pat_id, input_str as u32]).unwrap().unwrap() as u32;

    // Matcher.matches() -> false (whole string is not matched)
    let is_full_match = invoke_native(&mut vm, "java/util/regex/Matcher", "matches", "Z", None, false, &[mat_id]).unwrap().unwrap();
    assert_eq!(is_full_match, 0);

    // Matcher.find() -> true (first match "foo:123")
    let found1 = invoke_native(&mut vm, "java/util/regex/Matcher", "find", "Z", None, false, &[mat_id]).unwrap().unwrap();
    assert_eq!(found1, 1);

    // group(0) -> "foo:123"
    let g0 = invoke_native(&mut vm, "java/util/regex/Matcher", "group", "L", None, false, &[mat_id, 0]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(g0), Some("foo:123"));

    // group(1) -> "foo"
    let g1 = invoke_native(&mut vm, "java/util/regex/Matcher", "group", "L", None, false, &[mat_id, 1]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(g1), Some("foo"));

    // group(2) -> "123"
    let g2 = invoke_native(&mut vm, "java/util/regex/Matcher", "group", "L", None, false, &[mat_id, 2]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(g2), Some("123"));

    // Matcher.find() -> true (second match "bar:456")
    let found2 = invoke_native(&mut vm, "java/util/regex/Matcher", "find", "Z", None, false, &[mat_id]).unwrap().unwrap();
    assert_eq!(found2, 1);

    let g0_2 = invoke_native(&mut vm, "java/util/regex/Matcher", "group", "L", None, false, &[mat_id, 0]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(g0_2), Some("bar:456"));

    // Matcher.find() -> false (no third match)
    let found3 = invoke_native(&mut vm, "java/util/regex/Matcher", "find", "Z", None, false, &[mat_id]).unwrap().unwrap();
    assert_eq!(found3, 0);

    // Matcher.replaceAll
    let repl_str = vm.heap.alloc_string("[$1->$2]");
    let rep_res = invoke_native(&mut vm, "java/util/regex/Matcher", "replaceAll", "L", None, false, &[mat_id, repl_str as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(rep_res), Some("[foo->123] [bar->456]"));

    // Pattern.matches("a.*b", "axxxb") -> true
    let p_full = vm.heap.alloc_string("a.*b");
    let s_full = vm.heap.alloc_string("axxxb");
    let matches_res = invoke_native(&mut vm, "java/util/regex/Pattern", "matches", "Z", None, true, &[p_full as u32, s_full as u32]).unwrap().unwrap();
    assert_eq!(matches_res, 1);

    // Pattern.compile with invalid regex throws PatternSyntaxException
    let inv_str = vm.heap.alloc_string("(unclosed");
    let err = invoke_native(&mut vm, "java/util/regex/Pattern", "compile", "L", None, true, &[inv_str as u32]);
    assert!(err.is_err());
    assert!(err.unwrap_err().contains("PatternSyntaxException"));
}

#[test]
fn test_native_random() {
    let mut vm = Vm::new();

    let rand_obj = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/util/Random;".to_string(),
        fields: HashMap::new(),
    });
    // Random(seed = 42)
    invoke_native(&mut vm, "java/util/Random", "<init>", "V", None, false, &[rand_obj as u32, 42, 0]).unwrap();

    let n1 = invoke_native(&mut vm, "java/util/Random", "nextInt", "I", None, false, &[rand_obj as u32]).unwrap().unwrap();
    let n2 = invoke_native(&mut vm, "java/util/Random", "nextInt", "I", None, false, &[rand_obj as u32]).unwrap().unwrap();
    assert_ne!(n1, n2);

    let bounded = invoke_native(&mut vm, "java/util/Random", "nextInt", "I", None, false, &[rand_obj as u32, 10]).unwrap().unwrap() as i32;
    assert!(bounded >= 0 && bounded < 10);

    let l = invoke_native(&mut vm, "java/util/Random", "nextLong", "J", None, false, &[rand_obj as u32]).unwrap().unwrap();
    assert_ne!(l, 0);

    let d_bits = invoke_native(&mut vm, "java/util/Random", "nextDouble", "D", None, false, &[rand_obj as u32]).unwrap().unwrap();
    let d = f64::from_bits(d_bits);
    assert!(d >= 0.0 && d < 1.0);

    let f_bits = invoke_native(&mut vm, "java/util/Random", "nextFloat", "F", None, false, &[rand_obj as u32]).unwrap().unwrap();
    let f = f32::from_bits(f_bits as u32);
    assert!(f >= 0.0 && f < 1.0);

    let _b = invoke_native(&mut vm, "java/util/Random", "nextBoolean", "Z", None, false, &[rand_obj as u32]).unwrap().unwrap();

    let byte_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(vec![0; 8]),
    });
    invoke_native(&mut vm, "java/util/Random", "nextBytes", "V", None, false, &[rand_obj as u32, byte_arr as u32]).unwrap();
    if let Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) = vm.heap.get(byte_arr as u32) {
        assert_eq!(bytes.len(), 8);
        assert!(bytes.iter().any(|&b| b != 0));
    } else {
        panic!("expected byte array");
    }

    // Invalid bound throws IllegalArgumentException
    let inv = invoke_native(&mut vm, "java/util/Random", "nextInt", "I", None, false, &[rand_obj as u32, (-5i32) as u32]);
    assert!(inv.is_err());
    assert!(inv.unwrap_err().contains("IllegalArgumentException"));
}

#[test]
fn test_native_uuid() {
    let mut vm = Vm::new();

    // UUID.randomUUID()
    let uuid_id = invoke_native(&mut vm, "java/util/UUID", "randomUUID", "L", None, true, &[]).unwrap().unwrap() as u32;

    // UUID.toString()
    let str_id = invoke_native(&mut vm, "java/util/UUID", "toString", "L", None, false, &[uuid_id]).unwrap().unwrap() as u32;
    let uuid_str = vm.heap.get_string(str_id).unwrap().to_string();
    assert_eq!(uuid_str.len(), 36);
    assert_eq!(&uuid_str[14..15], "4"); // UUID v4 version bit

    // UUID.fromString()
    let parsed_id = invoke_native(&mut vm, "java/util/UUID", "fromString", "L", None, true, &[str_id]).unwrap().unwrap() as u32;

    // UUID.equals()
    let eq = invoke_native(&mut vm, "java/util/UUID", "equals", "Z", None, false, &[uuid_id, parsed_id]).unwrap().unwrap();
    assert_eq!(eq, 1);

    let msb = invoke_native(&mut vm, "java/util/UUID", "getMostSignificantBits", "J", None, false, &[uuid_id]).unwrap().unwrap();
    let lsb = invoke_native(&mut vm, "java/util/UUID", "getLeastSignificantBits", "J", None, false, &[uuid_id]).unwrap().unwrap();
    let msb_parsed = invoke_native(&mut vm, "java/util/UUID", "getMostSignificantBits", "J", None, false, &[parsed_id]).unwrap().unwrap();
    let lsb_parsed = invoke_native(&mut vm, "java/util/UUID", "getLeastSignificantBits", "J", None, false, &[parsed_id]).unwrap().unwrap();
    assert_eq!(msb, msb_parsed);
    assert_eq!(lsb, lsb_parsed);

    // UUID.hashCode()
    let _hash = invoke_native(&mut vm, "java/util/UUID", "hashCode", "I", None, false, &[uuid_id]).unwrap().unwrap();

    // Invalid fromString throws IllegalArgumentException
    let bad_str = vm.heap.alloc_string("invalid-uuid-string");
    let err = invoke_native(&mut vm, "java/util/UUID", "fromString", "L", None, true, &[bad_str as u32]);
    assert!(err.is_err());
    assert!(err.unwrap_err().contains("IllegalArgumentException"));
}

#[test]
fn test_native_date_and_calendar() {
    let mut vm = Vm::new();

    let d1_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/util/Date;".to_string(),
        fields: HashMap::new(),
    });
    // Date(1000L)
    invoke_native(&mut vm, "java/util/Date", "<init>", "V", None, false, &[d1_id as u32, 1000, 0]).unwrap();
    let t1 = invoke_native(&mut vm, "java/util/Date", "getTime", "J", None, false, &[d1_id as u32]).unwrap().unwrap();
    assert_eq!(t1, 1000);

    let d2_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/util/Date;".to_string(),
        fields: HashMap::new(),
    });
    // Date(2000L)
    invoke_native(&mut vm, "java/util/Date", "<init>", "V", None, false, &[d2_id as u32, 2000, 0]).unwrap();

    let before = invoke_native(&mut vm, "java/util/Date", "before", "Z", None, false, &[d1_id as u32, d2_id as u32]).unwrap().unwrap();
    assert_eq!(before, 1);

    let after = invoke_native(&mut vm, "java/util/Date", "after", "Z", None, false, &[d1_id as u32, d2_id as u32]).unwrap().unwrap();
    assert_eq!(after, 0);

    let eq = invoke_native(&mut vm, "java/util/Date", "equals", "Z", None, false, &[d1_id as u32, d2_id as u32]).unwrap().unwrap();
    assert_eq!(eq, 0);

    // Calendar.getInstance()
    let cal_id = invoke_native(&mut vm, "java/util/Calendar", "getInstance", "L", None, true, &[]).unwrap().unwrap() as u32;

    // setTimeInMillis(1700000000000L)
    let ms_1700b: u64 = 1700000000000;
    invoke_native(&mut vm, "java/util/Calendar", "setTimeInMillis", "V", None, false, &[cal_id, (ms_1700b & 0xFFFFFFFF) as u32, (ms_1700b >> 32) as u32]).unwrap();

    let cal_time = invoke_native(&mut vm, "java/util/Calendar", "getTimeInMillis", "J", None, false, &[cal_id]).unwrap().unwrap();
    assert_eq!(cal_time, ms_1700b);

    // getTime() -> Date
    let date_from_cal = invoke_native(&mut vm, "java/util/Calendar", "getTime", "L", None, false, &[cal_id]).unwrap().unwrap() as u32;
    let d_time = invoke_native(&mut vm, "java/util/Date", "getTime", "J", None, false, &[date_from_cal]).unwrap().unwrap();
    assert_eq!(d_time, ms_1700b);

    // get(Calendar.YEAR = 1) -> 2023 for 1700000000000ms (Wed Nov 15 2023 22:13:20 UTC)
    let year = invoke_native(&mut vm, "java/util/Calendar", "get", "I", None, false, &[cal_id, 1]).unwrap().unwrap();
    assert_eq!(year, 2023);

    // set(Calendar.YEAR = 1, 2025)
    invoke_native(&mut vm, "java/util/Calendar", "set", "V", None, false, &[cal_id, 1, 2025]).unwrap();
    let year_new = invoke_native(&mut vm, "java/util/Calendar", "get", "I", None, false, &[cal_id, 1]).unwrap().unwrap();
    assert_eq!(year_new, 2025);
}

#[test]
fn test_native_inet_address() {
    let mut vm = Vm::new();

    let loopback_str = vm.heap.alloc_string("127.0.0.1");
    let addr_id = invoke_native(&mut vm, "java/net/InetAddress", "getByName", "L", None, true, &[loopback_str as u32]).unwrap().unwrap() as u32;

    let ip_id = invoke_native(&mut vm, "java/net/InetAddress", "getHostAddress", "L", None, false, &[addr_id]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(ip_id), Some("127.0.0.1"));

    let is_lb = invoke_native(&mut vm, "java/net/InetAddress", "isLoopbackAddress", "Z", None, false, &[addr_id]).unwrap().unwrap();
    assert_eq!(is_lb, 1);

    // getByAddress with 4 bytes [192, 168, 1, 100]
    let bytes_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(vec![-64, -88, 1, 100]), // 192 as i8 is -64, 168 is -88
    });
    let by_addr_id = invoke_native(&mut vm, "java/net/InetAddress", "getByAddress", "L", None, true, &[bytes_arr as u32]).unwrap().unwrap() as u32;
    let ip2_id = invoke_native(&mut vm, "java/net/InetAddress", "getHostAddress", "L", None, false, &[by_addr_id]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(ip2_id), Some("192.168.1.100"));

    // UnknownHostException for invalid domain
    let bad_host = vm.heap.alloc_string("nonexistent.invalid.domain.test123456");
    let err = invoke_native(&mut vm, "java/net/InetAddress", "getByName", "L", None, true, &[bad_host as u32]);
    assert!(err.is_err());
    assert!(err.unwrap_err().contains("UnknownHostException"));
}

#[test]
fn test_native_url_and_http_connection() {
    let mut vm = Vm::new();

    let spec_str = vm.heap.alloc_string("http://example.com:8080/api/v1?user=123#top");
    let url_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/net/URL;".to_string(),
        fields: HashMap::new(),
    });
    invoke_native(&mut vm, "java/net/URL", "<init>", "V", None, false, &[url_id as u32, spec_str as u32]).unwrap();

    let proto_id = invoke_native(&mut vm, "java/net/URL", "getProtocol", "L", None, false, &[url_id as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(proto_id), Some("http"));

    let host_id = invoke_native(&mut vm, "java/net/URL", "getHost", "L", None, false, &[url_id as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(host_id), Some("example.com"));

    let port = invoke_native(&mut vm, "java/net/URL", "getPort", "I", None, false, &[url_id as u32]).unwrap().unwrap();
    assert_eq!(port, 8080);

    let path_id = invoke_native(&mut vm, "java/net/URL", "getPath", "L", None, false, &[url_id as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(path_id), Some("/api/v1"));

    let query_id = invoke_native(&mut vm, "java/net/URL", "getQuery", "L", None, false, &[url_id as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(query_id), Some("user=123"));

    let ref_id = invoke_native(&mut vm, "java/net/URL", "getRef", "L", None, false, &[url_id as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(ref_id), Some("top"));

    // toURI
    let uri_id = invoke_native(&mut vm, "java/net/URL", "toURI", "L", None, false, &[url_id as u32]).unwrap().unwrap() as u32;
    let uri_str_id = invoke_native(&mut vm, "java/net/URI", "toString", "L", None, false, &[uri_id]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(uri_str_id), Some("http://example.com:8080/api/v1?user=123#top"));

    // openConnection
    let conn_id = invoke_native(&mut vm, "java/net/URL", "openConnection", "L", None, false, &[url_id as u32]).unwrap().unwrap() as u32;

    // setRequestMethod("POST")
    let post_str = vm.heap.alloc_string("POST");
    invoke_native(&mut vm, "java/net/HttpURLConnection", "setRequestMethod", "V", None, false, &[conn_id, post_str as u32]).unwrap();
    let m_id = invoke_native(&mut vm, "java/net/HttpURLConnection", "getRequestMethod", "L", None, false, &[conn_id]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(m_id), Some("POST"));

    // setRequestProperty / getRequestProperty
    let k_id = vm.heap.alloc_string("Content-Type");
    let v_id = vm.heap.alloc_string("application/json");
    invoke_native(&mut vm, "java/net/HttpURLConnection", "setRequestProperty", "V", None, false, &[conn_id, k_id as u32, v_id as u32]).unwrap();
    let got_v_id = invoke_native(&mut vm, "java/net/HttpURLConnection", "getRequestProperty", "L", None, false, &[conn_id, k_id as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(got_v_id), Some("application/json"));

    // setDoOutput / getDoOutput
    invoke_native(&mut vm, "java/net/HttpURLConnection", "setDoOutput", "V", None, false, &[conn_id, 1]).unwrap();
    let do_out = invoke_native(&mut vm, "java/net/HttpURLConnection", "getDoOutput", "Z", None, false, &[conn_id]).unwrap().unwrap();
    assert_eq!(do_out, 1);

    // setConnectTimeout / getConnectTimeout
    invoke_native(&mut vm, "java/net/HttpURLConnection", "setConnectTimeout", "V", None, false, &[conn_id, 3000]).unwrap();
    let to = invoke_native(&mut vm, "java/net/HttpURLConnection", "getConnectTimeout", "I", None, false, &[conn_id]).unwrap().unwrap();
    assert_eq!(to, 3000);

    // MalformedURLException
    let bad_spec = vm.heap.alloc_string("no_protocol_here");
    let bad_url = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/net/URL;".to_string(),
        fields: HashMap::new(),
    });
    let err = invoke_native(&mut vm, "java/net/URL", "<init>", "V", None, false, &[bad_url as u32, bad_spec as u32]);
    assert!(err.is_err());
    assert!(err.unwrap_err().contains("MalformedURLException"));
}

#[test]
fn test_native_socket_and_server_socket() {
    let mut vm = Vm::new();

    // ServerSocket(0) -> bind to ephemeral port
    let ss_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/net/ServerSocket;".to_string(),
        fields: HashMap::new(),
    });
    invoke_native(&mut vm, "java/net/ServerSocket", "<init>", "V", None, false, &[ss_id as u32, 0]).unwrap();

    let bound = invoke_native(&mut vm, "java/net/ServerSocket", "isBound", "Z", None, false, &[ss_id as u32]).unwrap().unwrap();
    assert_eq!(bound, 1);

    let port = invoke_native(&mut vm, "java/net/ServerSocket", "getLocalPort", "I", None, false, &[ss_id as u32]).unwrap().unwrap();
    assert!(port > 0);

    // Socket("127.0.0.1", port)
    let host_id = vm.heap.alloc_string("127.0.0.1");
    let client_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/net/Socket;".to_string(),
        fields: HashMap::new(),
    });
    invoke_native(&mut vm, "java/net/Socket", "<init>", "V", None, false, &[client_id as u32, host_id as u32, port as u32]).unwrap();

    let client_conn = invoke_native(&mut vm, "java/net/Socket", "isConnected", "Z", None, false, &[client_id as u32]).unwrap().unwrap();
    assert_eq!(client_conn, 1);

    // ServerSocket.accept()
    let server_sock_id = invoke_native(&mut vm, "java/net/ServerSocket", "accept", "L", None, false, &[ss_id as u32]).unwrap().unwrap() as u32;
    let srv_conn = invoke_native(&mut vm, "java/net/Socket", "isConnected", "Z", None, false, &[server_sock_id]).unwrap().unwrap();
    assert_eq!(srv_conn, 1);

    // Write on client socket output stream
    let client_out = invoke_native(&mut vm, "java/net/Socket", "getOutputStream", "L", None, false, &[client_id as u32]).unwrap().unwrap() as u32;
    let send_bytes = vec![72, 101, 108, 108, 111]; // "Hello"
    let send_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(send_bytes.clone()),
    });
    invoke_native(&mut vm, "java/io/OutputStream", "write", "V", None, false, &[client_out, send_arr as u32]).unwrap();
    invoke_native(&mut vm, "java/io/OutputStream", "flush", "V", None, false, &[client_out]).unwrap();

    // Read on server socket input stream
    let server_in = invoke_native(&mut vm, "java/net/Socket", "getInputStream", "L", None, false, &[server_sock_id]).unwrap().unwrap() as u32;
    let recv_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(vec![0; 5]),
    });
    let read_count = invoke_native(&mut vm, "java/io/InputStream", "read", "I", None, false, &[server_in, recv_arr as u32]).unwrap().unwrap();
    assert_eq!(read_count, 5);

    if let Some(DalvikObject::Array { data: ArrayData::Byte(recv_bytes), .. }) = vm.heap.get(recv_arr as u32) {
        assert_eq!(recv_bytes, &send_bytes);
    } else {
        panic!("expected byte array");
    }

    // Close sockets
    invoke_native(&mut vm, "java/net/Socket", "close", "V", None, false, &[client_id as u32]).unwrap();
    invoke_native(&mut vm, "java/net/Socket", "close", "V", None, false, &[server_sock_id]).unwrap();
    invoke_native(&mut vm, "java/net/ServerSocket", "close", "V", None, false, &[ss_id as u32]).unwrap();

    let closed = invoke_native(&mut vm, "java/net/ServerSocket", "isClosed", "Z", None, false, &[ss_id as u32]).unwrap().unwrap();
    assert_eq!(closed, 1);
}

#[test]
fn test_native_url_encoder_decoder() {
    let mut vm = Vm::new();

    let raw_str = vm.heap.alloc_string("hello world!");
    let enc_str = vm.heap.alloc_string("UTF-8");
    let enc_id = invoke_native(&mut vm, "java/net/URLEncoder", "encode", "L", None, true, &[raw_str as u32, enc_str as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(enc_id), Some("hello+world%21"));

    let dec_id = invoke_native(&mut vm, "java/net/URLDecoder", "decode", "L", None, true, &[enc_id, enc_str as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(dec_id), Some("hello world!"));
}

#[test]
fn test_native_aes_cipher() {
    let mut vm = Vm::new();

    let key_bytes: Vec<i8> = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
    let iv_bytes: Vec<i8> = vec![16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1];
    let key_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(key_bytes),
    });
    let iv_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(iv_bytes),
    });

    let algo_str = vm.heap.alloc_string("AES");
    let key_spec = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljavax/crypto/spec/SecretKeySpec;".to_string(),
        fields: HashMap::new(),
    });
    invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "<init>", "V", None, false, &[key_spec as u32, key_arr as u32, algo_str as u32]).unwrap();

    let iv_spec = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljavax/crypto/spec/IvParameterSpec;".to_string(),
        fields: HashMap::new(),
    });
    invoke_native(&mut vm, "javax/crypto/spec/IvParameterSpec", "<init>", "V", None, false, &[iv_spec as u32, iv_arr as u32]).unwrap();

    let trans_str = vm.heap.alloc_string("AES/CBC/PKCS5Padding");
    let cipher_id = invoke_native(&mut vm, "javax/crypto/Cipher", "getInstance", "L", None, true, &[trans_str as u32]).unwrap().unwrap() as u32;

    assert_eq!(invoke_native(&mut vm, "javax/crypto/Cipher", "getBlockSize", "I", None, false, &[cipher_id]).unwrap().unwrap(), 16);

    invoke_native(&mut vm, "javax/crypto/Cipher", "init", "V", None, false, &[cipher_id, 1, key_spec as u32, iv_spec as u32]).unwrap();

    let iv_out = invoke_native(&mut vm, "javax/crypto/Cipher", "getIV", "L", None, false, &[cipher_id]).unwrap().unwrap() as u32;
    assert_ne!(iv_out, 0);

    let plain_bytes: Vec<i8> = b"Secret Dalvik Payload".iter().map(|&b| b as i8).collect();
    let plain_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(plain_bytes.clone()),
    });

    let enc_arr = invoke_native(&mut vm, "javax/crypto/Cipher", "doFinal", "L", None, false, &[cipher_id, plain_arr as u32]).unwrap().unwrap() as u32;
    let enc_len = match vm.heap.get(enc_arr) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => {
            assert_eq!(b.len() % 16, 0);
            assert_ne!(b, &plain_bytes);
            b.len()
        }
        _ => panic!("expected encrypted byte array"),
    };
    assert!(enc_len >= 32);

    invoke_native(&mut vm, "javax/crypto/Cipher", "init", "V", None, false, &[cipher_id, 2, key_spec as u32, iv_spec as u32]).unwrap();

    let dec_arr = invoke_native(&mut vm, "javax/crypto/Cipher", "doFinal", "L", None, false, &[cipher_id, enc_arr as u32]).unwrap().unwrap() as u32;
    if let Some(DalvikObject::Array { data: ArrayData::Byte(dec_bytes), .. }) = vm.heap.get(dec_arr) {
        assert_eq!(dec_bytes, &plain_bytes);
    } else {
        panic!("expected decrypted byte array");
    }

    invoke_native(&mut vm, "javax/crypto/Cipher", "init", "V", None, false, &[cipher_id, 1, key_spec as u32, iv_spec as u32]).unwrap();
    invoke_native(&mut vm, "javax/crypto/Cipher", "update", "L", None, false, &[cipher_id, plain_arr as u32]).unwrap();
    let enc_stream_arr = invoke_native(&mut vm, "javax/crypto/Cipher", "doFinal", "L", None, false, &[cipher_id]).unwrap().unwrap() as u32;

    invoke_native(&mut vm, "javax/crypto/Cipher", "init", "V", None, false, &[cipher_id, 2, key_spec as u32, iv_spec as u32]).unwrap();
    let dec_stream_arr = invoke_native(&mut vm, "javax/crypto/Cipher", "doFinal", "L", None, false, &[cipher_id, enc_stream_arr as u32]).unwrap().unwrap() as u32;
    if let Some(DalvikObject::Array { data: ArrayData::Byte(dec_bytes), .. }) = vm.heap.get(dec_stream_arr) {
        assert_eq!(dec_bytes, &plain_bytes);
    } else {
        panic!("expected decrypted byte array");
    }
}

#[test]
fn test_native_hmac() {
    let mut vm = Vm::new();

    let key_bytes: Vec<i8> = b"Jefe".iter().map(|&b| b as i8).collect();
    let key_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(key_bytes),
    });
    let algo_str = vm.heap.alloc_string("HmacSHA256");

    let key_spec = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljavax/crypto/spec/SecretKeySpec;".to_string(),
        fields: HashMap::new(),
    });
    invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "<init>", "V", None, false, &[key_spec as u32, key_arr as u32, algo_str as u32]).unwrap();

    let mac_id = invoke_native(&mut vm, "javax/crypto/Mac", "getInstance", "L", None, true, &[algo_str as u32]).unwrap().unwrap() as u32;

    let mac_len = invoke_native(&mut vm, "javax/crypto/Mac", "getMacLength", "I", None, false, &[mac_id]).unwrap().unwrap();
    assert_eq!(mac_len, 32);

    invoke_native(&mut vm, "javax/crypto/Mac", "init", "V", None, false, &[mac_id, key_spec as u32]).unwrap();

    let data_bytes: Vec<i8> = b"what do ya want for nothing?".iter().map(|&b| b as i8).collect();
    let data_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(data_bytes),
    });

    let hmac_arr = invoke_native(&mut vm, "javax/crypto/Mac", "doFinal", "L", None, false, &[mac_id, data_arr as u32]).unwrap().unwrap() as u32;

    if let Some(DalvikObject::Array { data: ArrayData::Byte(res), .. }) = vm.heap.get(hmac_arr) {
        let hex_str: String = res.iter().map(|&b| format!("{:02x}", b as u8)).collect();
        assert_eq!(hex_str, "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    } else {
        panic!("expected hmac byte array");
    }
}

#[test]
fn test_native_crypto_specs_and_keygen() {
    let mut vm = Vm::new();

    let key_bytes: Vec<i8> = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
    let key_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(key_bytes.clone()),
    });
    let algo_str = vm.heap.alloc_string("AES");

    let spec_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljavax/crypto/spec/SecretKeySpec;".to_string(),
        fields: HashMap::new(),
    });
    invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "<init>", "V", None, false, &[spec_id as u32, key_arr as u32, algo_str as u32]).unwrap();

    let fmt_id = invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "getFormat", "L", None, false, &[spec_id as u32]).unwrap().unwrap() as u32;
    assert_eq!(vm.heap.get_string(fmt_id), Some("RAW"));

    let enc_id = invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "getEncoded", "L", None, false, &[spec_id as u32]).unwrap().unwrap() as u32;
    if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(enc_id) {
        assert_eq!(b, &key_bytes);
    } else {
        panic!("expected encoded byte array");
    }

    let iv_bytes: Vec<i8> = vec![9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 1, 2, 3, 4, 5, 6];
    let iv_arr = vm.heap.alloc(DalvikObject::Array {
        element_type: "B".to_string(),
        data: ArrayData::Byte(iv_bytes.clone()),
    });
    let iv_spec = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljavax/crypto/spec/IvParameterSpec;".to_string(),
        fields: HashMap::new(),
    });
    invoke_native(&mut vm, "javax/crypto/spec/IvParameterSpec", "<init>", "V", None, false, &[iv_spec as u32, iv_arr as u32]).unwrap();

    let iv_ret = invoke_native(&mut vm, "javax/crypto/spec/IvParameterSpec", "getIV", "L", None, false, &[iv_spec as u32]).unwrap().unwrap() as u32;
    if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(iv_ret) {
        assert_eq!(b, &iv_bytes);
    } else {
        panic!("expected iv byte array");
    }

    let kg_id = invoke_native(&mut vm, "javax/crypto/KeyGenerator", "getInstance", "L", None, true, &[algo_str as u32]).unwrap().unwrap() as u32;
    invoke_native(&mut vm, "javax/crypto/KeyGenerator", "init", "V", None, false, &[kg_id, 256]).unwrap();
    let gen_key = invoke_native(&mut vm, "javax/crypto/KeyGenerator", "generateKey", "L", None, false, &[kg_id]).unwrap().unwrap() as u32;
    let gen_enc = invoke_native(&mut vm, "javax/crypto/spec/SecretKeySpec", "getEncoded", "L", None, false, &[gen_key]).unwrap().unwrap() as u32;
    if let Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) = vm.heap.get(gen_enc) {
        assert_eq!(b.len(), 32);
    } else {
        panic!("expected generated key bytes");
    }
}

#[test]
fn test_native_android_log() {
    let mut vm = Vm::new();

    let tag = vm.heap.alloc_string("MyApp");
    let msg = vm.heap.alloc_string("Hello Android Log!");

    let v_res = invoke_native(&mut vm, "android/util/Log", "v", "I", None, true, &[tag as u32, msg as u32]).unwrap().unwrap();
    assert!(v_res > 0);

    let d_res = invoke_native(&mut vm, "android/util/Log", "d", "I", None, true, &[tag as u32, msg as u32]).unwrap().unwrap();
    assert!(d_res > 0);

    let i_res = invoke_native(&mut vm, "android/util/Log", "i", "I", None, true, &[tag as u32, msg as u32]).unwrap().unwrap();
    assert!(i_res > 0);

    let w_res = invoke_native(&mut vm, "android/util/Log", "w", "I", None, true, &[tag as u32, msg as u32]).unwrap().unwrap();
    assert!(w_res > 0);

    let e_res = invoke_native(&mut vm, "android/util/Log", "e", "I", None, true, &[tag as u32, msg as u32]).unwrap().unwrap();
    assert!(e_res > 0);

    let wtf_res = invoke_native(&mut vm, "android/util/Log", "wtf", "I", None, true, &[tag as u32, msg as u32]).unwrap().unwrap();
    assert!(wtf_res > 0);

    let p_res = invoke_native(&mut vm, "android/util/Log", "println", "I", None, true, &[4, tag as u32, msg as u32]).unwrap().unwrap();
    assert!(p_res > 0);

    let ex_msg = vm.heap.alloc_string("Something went wrong");
    let ex_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/lang/RuntimeException;".to_string(),
        fields: {
            let mut f = HashMap::new();
            f.insert("detailMessage".to_string(), ex_msg as u32);
            f
        },
    });

    let e_ex_res = invoke_native(&mut vm, "android/util/Log", "e", "I", None, true, &[tag as u32, msg as u32, ex_id as u32]).unwrap().unwrap();
    assert!(e_ex_res > 0);

    let w_tr_res = invoke_native(&mut vm, "android/util/Log", "w", "I", None, true, &[tag as u32, ex_id as u32]).unwrap().unwrap();
    assert!(w_tr_res > 0);

    let is_loggable = invoke_native(&mut vm, "android/util/Log", "isLoggable", "Z", None, true, &[tag as u32, 3]).unwrap().unwrap();
    assert_eq!(is_loggable, 1);

    let trace_str_id = invoke_native(&mut vm, "android/util/Log", "getStackTraceString", "L", None, true, &[ex_id as u32]).unwrap().unwrap() as u32;
    let trace_str = vm.heap.get_string(trace_str_id).unwrap();
    assert!(trace_str.contains("RuntimeException: Something went wrong"));

    assert_eq!(vm.get_static_field("android/util/Log", "VERBOSE"), 2);
    assert_eq!(vm.get_static_field("android/util/Log", "DEBUG"), 3);
    assert_eq!(vm.get_static_field("android/util/Log", "INFO"), 4);
    assert_eq!(vm.get_static_field("android/util/Log", "WARN"), 5);
    assert_eq!(vm.get_static_field("android/util/Log", "ERROR"), 6);
    assert_eq!(vm.get_static_field("android/util/Log", "ASSERT"), 7);
}





