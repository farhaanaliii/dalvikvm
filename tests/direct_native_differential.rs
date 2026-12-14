//! Differential pins: the generic native path and the direct-dispatch
//! body must agree for methods that have both entries. Helper names
//! carry a differential_ prefix so they cannot collide with helpers
//! in other test files.

use dalvikvm::native::fast::find_fast_native;
use dalvikvm::native::invoke_native;
use dalvikvm::vm::{intern_class_name, ArrayData, DalvikObject, InstanceFields, Vm};

fn differential_instance(vm: &mut Vm, class_desc: &str, fields: &[(&str, u32)]) -> u32 {
    let mut map = dalvikvm::fast_hash::FastHashMap::default();
    for (name, value) in fields {
        map.insert(name.to_string(), *value);
    }

    vm.heap.alloc(DalvikObject::Instance {
        class_name: intern_class_name(class_desc),
        fields: map.into(),
    })
}

fn differential_wrapper(vm: &mut Vm, class_desc: &str, low: u32, high: Option<u32>) -> u32 {
    vm.heap.alloc(DalvikObject::Instance {
        class_name: intern_class_name(class_desc),
        fields: InstanceFields::wrapper(low, high),
    })
}

fn differential_direct(
    vm: &mut Vm,
    class: &str,
    method: &str,
    sig: &str,
    args: &[u32],
) -> Result<Option<u64>, String> {
    let func = find_fast_native(class, method, Some(sig)).expect("direct entry exists");
    func(vm, args)
}

fn differential_generic(
    vm: &mut Vm,
    class: &str,
    method: &str,
    sig: Option<&str>,
    is_static: bool,
    args: &[u32],
) -> Result<Option<u64>, String> {
    invoke_native(vm, class, method, "", sig, is_static, args)
}

#[test]
fn differential_string_starts_with_offset() {
    for (text, prefix, offset, want) in [
        ("hello", "ell", 1, 1),
        ("hello", "ell", 0, 0),
        ("hello", "hello", 0, 1),
        ("hello", "", 5, 1),
        ("hello", "o", 5, 0),
        ("hello", "h", -1, 0),
    ] {
        let mut vm = Vm::new();
        let text_id = vm.heap.alloc_string(text);
        let prefix_id = vm.heap.alloc_string(prefix);
        let args = [text_id, prefix_id, offset as u32];
        let sig = "(Ljava/lang/String;I)Z";

        assert_eq!(differential_direct(&mut vm, "java/lang/String", "startsWith", sig, &args), Ok(Some(want)), "{text} {prefix} {offset}");
        assert_eq!(differential_generic(&mut vm, "java/lang/String", "startsWith", Some(sig), false, &args), Ok(Some(want)), "{text} {prefix} {offset}");
        assert_eq!(differential_generic(&mut vm, "java/lang/String", "startsWith", None, false, &args), Ok(Some(want)), "{text} {prefix} {offset}");
    }
}

#[test]
fn differential_arrays_short_hash_code_sign_extends() {
    let mut vm = Vm::new();
    let arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("S"),
        data: ArrayData::Short(vec![-1, 2]),
    });

    // JDK: result = 1; result = 31 * result + (-1); result = 31 * result + 2.
    let want = Ok(Some(932u64));
    assert_eq!(differential_direct(&mut vm, "java/util/Arrays", "hashCode", "([S)I", &[arr_id]), want);
    assert_eq!(differential_generic(&mut vm, "java/util/Arrays", "hashCode", Some("([S)I"), true, &[arr_id]), want);
    assert_eq!(differential_generic(&mut vm, "java/util/Arrays", "hashCode", None, true, &[arr_id]), want);
    assert_eq!(differential_generic(&mut vm, "java/util/Arrays", "hashCode", Some("([S)I"), true, &[0]), Ok(Some(0)));
}

#[test]
fn differential_iterator_exhaustion_throws() {
    let mut vm = Vm::new();
    let iter_id = differential_instance(&mut vm, "Ljava/util/Iterator;", &[("target", 0), ("cursor", 0)]);

    let want_err = Err("java.util.NoSuchElementException".to_string());
    assert_eq!(differential_direct(&mut vm, "java/util/Iterator", "next", "()Ljava/lang/Object;", &[iter_id]), want_err);
    assert_eq!(differential_generic(&mut vm, "java/util/Iterator", "next", Some("()Ljava/lang/Object;"), false, &[iter_id]), want_err);
    assert_eq!(differential_generic(&mut vm, "java/util/ListIterator", "previous", None, false, &[iter_id]), want_err);
    assert_eq!(differential_direct(&mut vm, "java/util/ListIterator", "previous", "()Ljava/lang/Object;", &[iter_id]), want_err);

    // A failed next must not move the cursor.
    assert_eq!(differential_direct(&mut vm, "java/util/Iterator", "nextIndex", "()I", &[iter_id]), Ok(Some(0)));
    assert_eq!(differential_generic(&mut vm, "java/util/Iterator", "hasNext", Some("()Z"), false, &[iter_id]), Ok(Some(0)));
}

#[test]
fn differential_iterator_delegate_exhaustion_keeps_cursor() {
    let mut vm = Vm::new();
    let delegate_id = differential_instance(&mut vm, "Ljava/util/Iterator;", &[("target", 0), ("cursor", 0)]);
    let iter_id = differential_instance(&mut vm, "Ljava/util/Iterator;", &[("_delegate_iter", delegate_id), ("target", 0), ("cursor", 0)]);

    assert_eq!(
        differential_generic(&mut vm, "java/util/Iterator", "next", Some("()Ljava/lang/Object;"), false, &[iter_id]),
        Err("java.util.NoSuchElementException".to_string())
    );
    assert_eq!(differential_direct(&mut vm, "java/util/Iterator", "nextIndex", "()I", &[iter_id]), Ok(Some(0)));
}

fn differential_class_desc(vm: &Vm, class_id: u64) -> String {
    match vm.heap.get(class_id as u32) {
        Some(DalvikObject::Class(desc)) => desc.clone(),
        other => panic!("expected Class object, got {:?}", other.map(|_| "non-class")),
    }
}

#[test]
fn differential_get_class_returns_actual_class() {
    let mut vm = Vm::new();
    let list_id = differential_instance(&mut vm, "Ljava/util/ArrayList;", &[]);
    let string_id = vm.heap.alloc_string("x");
    let array_id = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("I"),
        data: ArrayData::Int(vec![1]),
    });
    let class_id = vm.get_or_create_class_object("Ljava/lang/String;");

    for (receiver, want) in [
        (list_id, "Ljava/util/ArrayList;"),
        (string_id, "Ljava/lang/String;"),
        (array_id, "[I"),
        (class_id, "Ljava/lang/Class;"),
    ] {
        let direct = differential_direct(&mut vm, "java/lang/Object", "getClass", "()Ljava/lang/Class;", &[receiver]).unwrap().unwrap();
        assert_eq!(differential_class_desc(&vm, direct), want);

        let generic = differential_generic(&mut vm, "java/lang/Object", "getClass", Some("()Ljava/lang/Class;"), false, &[receiver]).unwrap().unwrap();
        assert_eq!(generic, direct);

    }

    assert_eq!(
        differential_direct(&mut vm, "java/lang/Object", "getClass", "()Ljava/lang/Class;", &[0]),
        Err("java.lang.NullPointerException".to_string())
    );
    assert_eq!(
        differential_generic(&mut vm, "java/lang/Object", "getClass", Some("()Ljava/lang/Class;"), false, &[0]),
        Err("java.lang.NullPointerException".to_string())
    );
}

#[test]
fn differential_require_non_null() {
    let mut vm = Vm::new();
    let obj_id = differential_instance(&mut vm, "Ljava/lang/Object;", &[]);
    let sig = "(Ljava/lang/Object;)Ljava/lang/Object;";

    assert_eq!(differential_direct(&mut vm, "java/util/Objects", "requireNonNull", sig, &[obj_id]), Ok(Some(obj_id as u64)));
    assert_eq!(differential_generic(&mut vm, "java/util/Objects", "requireNonNull", Some(sig), true, &[obj_id]), Ok(Some(obj_id as u64)));

    let want_err = Err("java.lang.NullPointerException: ".to_string());
    assert_eq!(differential_direct(&mut vm, "java/util/Objects", "requireNonNull", sig, &[0]), want_err);
    assert_eq!(differential_generic(&mut vm, "java/util/Objects", "requireNonNull", Some(sig), true, &[0]), want_err);
    assert_eq!(differential_generic(&mut vm, "java/util/Objects", "requireNonNull", None, true, &[0]), want_err);

    // The two-argument overload keeps its message on the generic path.
    let msg_id = vm.heap.alloc_string("must not be null");
    assert_eq!(
        differential_generic(&mut vm, "java/util/Objects", "requireNonNull", Some("(Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/Object;"), true, &[0, msg_id]),
        Err("java.lang.NullPointerException: must not be null".to_string())
    );
}

#[test]
fn differential_enum_name_ordinal_compare_to() {
    let mut vm = Vm::new();
    let name_id = vm.heap.alloc_string("RED");
    let red_id = differential_instance(&mut vm, "Ljava/lang/Enum;", &[("name", name_id), ("ordinal", 2)]);
    let other_name_id = vm.heap.alloc_string("BLUE");
    let blue_id = differential_instance(&mut vm, "Ljava/lang/Enum;", &[("name", other_name_id), ("ordinal", 5)]);
    let unnamed_id = differential_instance(&mut vm, "Ljava/lang/Enum;", &[("ordinal", 0)]);

    for method_sig in [("name", "()Ljava/lang/String;"), ("toString", "()Ljava/lang/String;")] {
        assert_eq!(differential_direct(&mut vm, "java/lang/Enum", method_sig.0, method_sig.1, &[red_id]), Ok(Some(name_id as u64)));
        assert_eq!(differential_generic(&mut vm, "java/lang/Enum", method_sig.0, Some(method_sig.1), false, &[red_id]), Ok(Some(name_id as u64)));
        assert_eq!(differential_generic(&mut vm, "java/lang/Enum", method_sig.0, Some(method_sig.1), false, &[unnamed_id]), Ok(Some(0)));
        assert_eq!(differential_direct(&mut vm, "java/lang/Enum", method_sig.0, method_sig.1, &[unnamed_id]), Ok(Some(0)));
    }

    assert_eq!(differential_direct(&mut vm, "java/lang/Enum", "ordinal", "()I", &[red_id]), Ok(Some(2)));
    assert_eq!(differential_generic(&mut vm, "java/lang/Enum", "ordinal", Some("()I"), false, &[red_id]), Ok(Some(2)));
    assert_eq!(differential_direct(&mut vm, "java/lang/Enum", "compareTo", "(Ljava/lang/Enum;)I", &[red_id, blue_id]), Ok(Some((-3i32) as u32 as u64)));
    assert_eq!(differential_generic(&mut vm, "java/lang/Enum", "compareTo", Some("(Ljava/lang/Enum;)I"), false, &[red_id, blue_id]), Ok(Some((-3i32) as u32 as u64)));
}

#[test]
fn differential_wrapper_equals_all_eight() {
    let cases: [(&str, &str, u32, Option<u32>, u32, Option<u32>); 8] = [
        ("java/lang/Boolean", "Ljava/lang/Boolean;", 1, None, 0, None),
        ("java/lang/Byte", "Ljava/lang/Byte;", 250, None, 251, None),
        ("java/lang/Character", "Ljava/lang/Character;", 97, None, 98, None),
        ("java/lang/Short", "Ljava/lang/Short;", 65000, None, 65001, None),
        ("java/lang/Integer", "Ljava/lang/Integer;", 123456, None, 123457, None),
        ("java/lang/Long", "Ljava/lang/Long;", 1, Some(2), 1, Some(3)),
        ("java/lang/Float", "Ljava/lang/Float;", f32::NAN.to_bits(), None, 0.0f32.to_bits(), None),
        ("java/lang/Double", "Ljava/lang/Double;", 0, Some(0x8000_0000), 0, Some(0)),
    ];

    for (class, desc, low, high, other_low, other_high) in cases {
        let mut vm = Vm::new();
        let a_id = differential_wrapper(&mut vm, desc, low, high);
        let b_id = differential_wrapper(&mut vm, desc, low, high);
        let c_id = differential_wrapper(&mut vm, desc, other_low, other_high);
        let sig = "(Ljava/lang/Object;)Z";

        // Float NaN equals itself; the unequal case below covers
        // Double -0.0 versus 0.0.
        assert_eq!(differential_direct(&mut vm, class, "equals", sig, &[a_id, b_id]), Ok(Some(1)), "{class} equal");
        assert_eq!(differential_generic(&mut vm, class, "equals", Some(sig), false, &[a_id, b_id]), Ok(Some(1)), "{class} equal generic");
        assert_eq!(differential_generic(&mut vm, class, "equals", None, false, &[a_id, b_id]), Ok(Some(1)), "{class} equal generic sig-none");
        assert_eq!(differential_direct(&mut vm, class, "equals", sig, &[a_id, c_id]), Ok(Some(0)), "{class} unequal");
        assert_eq!(differential_generic(&mut vm, class, "equals", Some(sig), false, &[a_id, c_id]), Ok(Some(0)), "{class} unequal generic");
        assert_eq!(differential_generic(&mut vm, class, "equals", Some(sig), false, &[a_id, 0]), Ok(Some(0)), "{class} null generic");
    }

    // A different wrapper class never equals, even with the same bits.
    let mut vm = Vm::new();
    let int_id = differential_wrapper(&mut vm, "Ljava/lang/Integer;", 7, None);
    let long_id = differential_wrapper(&mut vm, "Ljava/lang/Long;", 7, Some(0));
    assert_eq!(differential_generic(&mut vm, "java/lang/Integer", "equals", Some("(Ljava/lang/Object;)Z"), false, &[int_id, long_id]), Ok(Some(0)));
}

#[test]
fn differential_atomic_reference_weak_compare_and_set() {
    let mut vm = Vm::new();
    let first_id = differential_instance(&mut vm, "Ljava/lang/Object;", &[]);
    let second_id = differential_instance(&mut vm, "Ljava/lang/Object;", &[]);
    let third_id = differential_instance(&mut vm, "Ljava/lang/Object;", &[]);
    let ref_id = differential_instance(&mut vm, "Ljava/util/concurrent/atomic/AtomicReference;", &[("value", first_id)]);
    let sig = "(Ljava/lang/Object;Ljava/lang/Object;)Z";
    let class = "java/util/concurrent/atomic/AtomicReference";

    assert_eq!(differential_generic(&mut vm, class, "weakCompareAndSet", Some(sig), false, &[ref_id, second_id, third_id]), Ok(Some(0)));
    assert_eq!(differential_generic(&mut vm, class, "weakCompareAndSet", Some(sig), false, &[ref_id, first_id, second_id]), Ok(Some(1)));
    assert_eq!(differential_direct(&mut vm, class, "weakCompareAndSet", sig, &[ref_id, second_id, third_id]), Ok(Some(1)));
    assert_eq!(differential_generic(&mut vm, class, "compareAndSet", Some(sig), false, &[ref_id, third_id, first_id]), Ok(Some(1)));
    assert_eq!(differential_generic(&mut vm, class, "get", Some("()Ljava/lang/Object;"), false, &[ref_id]), Ok(Some(first_id as u64)));
}
