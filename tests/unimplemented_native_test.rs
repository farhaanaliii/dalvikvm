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
    assert_eq!(res, Ok(Some(0)));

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
    assert_eq!(res, Ok(None));

    let key = "java.util.MissingCollection.doNothing()V";
    let info = vm.unimplemented_natives.get(key).expect("entry must exist");
    assert_eq!(info.count, 1);
    assert_eq!(info.signature, "()V");
}

#[test]
fn test_unimplemented_native_reporting_with_stack_trace() {
    let mut vm = Vm::new();

    vm.push_frame("Lcom/example/MyCaller;", "runComputation", 0);
    vm.update_top_pc(42);

    unsafe {
        std::env::set_var("DALVIKVM_REPORT_UNIMPLEMENTED", "1");
    }

    let res = invoke_native(
        &mut vm,
        "java/util/FakeQueue",
        "phantomPoll",
        "L",
        Some("()Ljava/lang/Object;"),
        false,
        &[],
    );
    assert_eq!(res, Ok(Some(0)));

    vm.print_unimplemented_natives_summary();

    unsafe {
        std::env::remove_var("DALVIKVM_REPORT_UNIMPLEMENTED");
    }

    let key = "java.util.FakeQueue.phantomPoll()Ljava/lang/Object;";
    let info = vm.unimplemented_natives.get(key).expect("entry must exist");
    assert_eq!(info.count, 1);
}
