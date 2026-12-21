use dalvikvm::native::invoke_native;
use dalvikvm::vm::Vm;

#[test]
fn test_unimplemented_native_tracking_and_deduplication() {
    let mut vm = Vm::new();

    let res = invoke_native(
        &mut vm,
        "java/lang/NonExistentClass",
        "missingMethod",
        "I",
        Some("()I"),
        false,
        &[],
    );
    let err = res.expect_err("unimplemented native must throw, not return 0");
    assert_eq!(
        err,
        "java.lang.UnsatisfiedLinkError: dalvikvm: unimplemented native java.lang.NonExistentClass.missingMethod()I"
    );

    let key = "java.lang.NonExistentClass.missingMethod()I";
    assert_eq!(vm.unimplemented_natives.len(), 1);
    let info = vm.unimplemented_natives.get(key).expect("entry must exist");
    assert_eq!(info.class_name, "java.lang.NonExistentClass");
    assert_eq!(info.method_name, "missingMethod");
    assert_eq!(info.signature, "()I");

    assert_eq!(info.count, 1);

    for _ in 0..4 {
        let _ = invoke_native(
            &mut vm,
            "java/lang/NonExistentClass",
            "missingMethod",
            "I",
            Some("()I"),
            false,
            &[],
        );
    }

    assert_eq!(vm.unimplemented_natives.len(), 1);
    let info = vm.unimplemented_natives.get(key).expect("entry must exist");
    assert_eq!(info.count, 5);
}

#[test]
fn test_unimplemented_native_void_return() {
    let mut vm = Vm::new();

    let res = invoke_native(
        &mut vm,
        "java/util/MissingCollection",
        "doNothing",
        "V",
        Some("()V"),
        false,
        &[],
    );
    let err = res.expect_err("unimplemented void native must throw, not succeed silently");
    assert!(err.starts_with("java.lang.UnsatisfiedLinkError:"), "{}", err);
    assert!(err.contains("java.util.MissingCollection.doNothing()V"), "{}", err);

    let key = "java.util.MissingCollection.doNothing()V";
    let info = vm.unimplemented_natives.get(key).expect("entry must exist");
    assert_eq!(info.count, 1);

    assert_eq!(info.signature, "()V");
}

#[test]
fn test_unimplemented_native_every_return_kind_throws() {
    let mut vm = Vm::new();

    for (shorty, sig) in [
        ("V", "()V"),
        ("Z", "()Z"),
        ("I", "()I"),
        ("J", "()J"),
        ("D", "()D"),
        ("L", "()Ljava/lang/String;"),
    ] {
        let res = invoke_native(&mut vm, "java/util/MissingCollection", "missing", shorty, Some(sig), false, &[]);
        let err = res.expect_err("every return kind must throw");
        assert!(err.starts_with("java.lang.UnsatisfiedLinkError:"), "{}", err);
        assert!(err.contains(sig), "{}", err);
    }
}

#[test]
fn test_unimplemented_constructor_and_clinit_throw() {
    let mut vm = Vm::new();

    for method in ["<init>", "<clinit>"] {
        let res = invoke_native(&mut vm, "java/io/CharArrayWriter", method, "V", Some("()V"), false, &[0]);
        let err = res.expect_err("unimplemented constructor and clinit must throw");
        assert!(err.starts_with("java.lang.UnsatisfiedLinkError:"), "{}", err);
        assert!(err.contains(method), "{}", err);
    }
}

#[test]
fn test_unimplemented_interface_default_names_interface() {
    let mut vm = Vm::new();

    let res = invoke_native(
        &mut vm,
        "java/lang/Readable",
        "read",
        "I",
        Some("(Ljava/nio/CharBuffer;)I"),
        false,
        &[0, 0],
    );
    let err = res.expect_err("interface method with no arm must throw");
    assert!(err.contains("java.lang.Readable.read(Ljava/nio/CharBuffer;)I"), "{}", err);
}

#[test]
fn test_missing_enum_values_and_ordinal_throw() {
    let mut vm = Vm::new();

    let res = invoke_native(
        &mut vm,
        "java/lang/MissingEnum",
        "values",
        "L",
        Some("()[Ljava/lang/MissingEnum;"),
        true,
        &[],
    );
    assert!(res.is_err(), "values with no seeded constants must throw, not return null");

    let res = invoke_native(&mut vm, "java/lang/MissingEnum", "ordinal", "I", Some("()I"), false, &[0]);
    assert!(res.is_err(), "ordinal with no stored value must throw, not return 0");
}
