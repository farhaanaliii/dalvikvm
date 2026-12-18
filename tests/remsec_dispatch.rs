use dalvikvm::vm::{native_method_overloads, validate_native_dispatch, ResolvedMethodTarget, Vm};

fn resolves_to_not_found(class_name: &str, target_class: &str, method_name: &str, signature: Option<&str>) -> bool {
    let mut vm = Vm::new();

    matches!(vm.resolve_method_target(class_name, target_class, method_name, signature, None), ResolvedMethodTarget::NotFound)
}

#[test]
fn remsec_dispatch_forged_receiver_param_signature_rejected_at_resolve() {
    // invoke-static smuggling the receiver in as a fake first
    // parameter: File.delete takes no arguments in reality.
    assert!(resolves_to_not_found("Ljava/io/File;", "Ljava/io/File;", "delete", Some("(Ljava/io/File;)Z")));
    assert!(resolves_to_not_found("Ljava/io/FileOutputStream;", "Ljava/io/FileOutputStream;", "write", Some("(Ljava/io/FileOutputStream;I)V")));
    assert!(resolves_to_not_found("Ljava/lang/Thread;", "Ljava/lang/Thread;", "start", Some("(Ljava/lang/Thread;)V")));
    assert!(resolves_to_not_found("Ljava/lang/reflect/Method;", "Ljava/lang/reflect/Method;", "invoke", Some("(Ljava/lang/reflect/Method;Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;")));
    assert!(resolves_to_not_found("Ljava/lang/Runtime;", "Ljava/lang/Runtime;", "exec", Some("(Ljava/lang/Runtime;Ljava/lang/String;)Ljava/lang/Process;")));
}

#[test]
fn remsec_dispatch_forged_extra_arg_signature_rejected_at_resolve() {
    // Extra args a fixed-slot handler would silently ignore.
    assert!(resolves_to_not_found("Ljava/lang/String;", "Ljava/lang/String;", "length", Some("(Ljava/lang/String;)I")));
    assert!(resolves_to_not_found("Ljava/lang/String;", "Ljava/lang/String;", "charAt", Some("(II)C")));
    assert!(resolves_to_not_found("Ljava/lang/System;", "Ljava/lang/System;", "arraycopy", Some("(Ljava/lang/Object;ILjava/lang/Object;IIZ)V")));
    assert!(resolves_to_not_found("Ljava/util/Arrays;", "Ljava/util/Arrays;", "equals", Some("([I[I[Z)Z")));
    assert!(resolves_to_not_found("Ljava/lang/Object;", "Ljava/lang/Object;", "wait", Some("(Ljava/lang/Object;)V")));
}

#[test]
fn remsec_dispatch_forged_signature_rejected_via_target_class() {
    // Polymorphic resolve: receiver class is a guest subclass, the
    // reference target is the tabled declaring class.
    assert!(resolves_to_not_found("Lcom/example/MyFile;", "Ljava/io/File;", "delete", Some("(Ljava/io/File;)Z")));
}

#[test]
fn remsec_dispatch_legit_signatures_still_resolve() {
    assert!(!resolves_to_not_found("Ljava/io/File;", "Ljava/io/File;", "delete", Some("()Z")));
    assert!(!resolves_to_not_found("Ljava/io/FileOutputStream;", "Ljava/io/FileOutputStream;", "write", Some("(I)V")));
    assert!(!resolves_to_not_found("Ljava/io/FileOutputStream;", "Ljava/io/FileOutputStream;", "write", Some("([BII)V")));
    assert!(!resolves_to_not_found("Ljava/lang/String;", "Ljava/lang/String;", "length", Some("()I")));
    assert!(!resolves_to_not_found("Ljava/lang/String;", "Ljava/lang/String;", "valueOf", Some("(Ljava/lang/Object;)Ljava/lang/String;")));
    assert!(!resolves_to_not_found("Ljava/lang/Integer;", "Ljava/lang/Integer;", "parseInt", Some("(Ljava/lang/String;I)I")));
    assert!(!resolves_to_not_found("Ljava/lang/Object;", "Ljava/lang/Object;", "wait", Some("(JI)V")));
    assert!(!resolves_to_not_found("Ljava/lang/Runtime;", "Ljava/lang/Runtime;", "exec", Some("([Ljava/lang/String;[Ljava/lang/String;Ljava/io/File;)Ljava/lang/Process;")));
}

#[test]
fn remsec_dispatch_internal_call_without_signature_keeps_contract() {
    assert!(!resolves_to_not_found("Ljava/io/File;", "Ljava/io/File;", "delete", None));
    assert!(validate_native_dispatch("java/io/File", "delete", None, true).is_ok());
    assert!(validate_native_dispatch("java/lang/Integer", "parseInt", None, false).is_ok());
}

#[test]
fn remsec_dispatch_static_spoofing_rejected_by_validator() {
    // Instance native reached through invoke-static, real signature.
    assert!(validate_native_dispatch("java/io/File", "delete", Some("()Z"), true).is_err());
    assert!(validate_native_dispatch("java/io/FileOutputStream", "write", Some("(I)V"), true).is_err());
    assert!(validate_native_dispatch("java/lang/Thread", "start", Some("()V"), true).is_err());
    assert!(validate_native_dispatch("java/lang/reflect/Field", "set", Some("(Ljava/lang/Object;Ljava/lang/Object;)V"), true).is_err());

    // Static native reached through invoke-virtual, real signature.
    assert!(validate_native_dispatch("java/lang/Integer", "parseInt", Some("(Ljava/lang/String;)I"), false).is_err());
    assert!(validate_native_dispatch("java/lang/Math", "max", Some("(II)I"), false).is_err());
    assert!(validate_native_dispatch("java/lang/System", "arraycopy", Some("(Ljava/lang/Object;ILjava/lang/Object;II)V"), false).is_err());
    assert!(validate_native_dispatch("java/nio/file/Files", "delete", Some("(Ljava/nio/file/Path;)V"), false).is_err());
}

#[test]
fn remsec_dispatch_legit_staticness_accepted_by_validator() {
    assert!(validate_native_dispatch("java/io/File", "delete", Some("()Z"), false).is_ok());
    assert!(validate_native_dispatch("java/lang/Integer", "parseInt", Some("(Ljava/lang/String;)I"), true).is_ok());
    assert!(validate_native_dispatch("java/lang/String", "valueOf", Some("([CII)Ljava/lang/String;"), true).is_ok());
}

#[test]
fn remsec_dispatch_untabled_method_unchanged() {
    assert!(native_method_overloads("java/util/ArrayList", "add").is_none());
    assert!(validate_native_dispatch("java/util/ArrayList", "add", Some("(Ljava/lang/Object;)Z"), true).is_ok());
    assert!(!resolves_to_not_found("Ljava/util/ArrayList;", "Ljava/util/ArrayList;", "add", Some("(Ljava/lang/Object;)Z")));
}

#[test]
fn remsec_dispatch_encapsulated_state_readable_via_accessors() {
    let mut vm = Vm::new();

    assert_eq!(vm.profiler().native_invocations, 0);
    assert!(!vm.is_class_initialized("Ljava/lang/String;"));
    assert!(vm.exception_trace(999).is_none());
    assert!(vm.heap.live_count() > 0);
    assert_eq!(vm.heap.max_bytes(), dalvikvm::vm::DEFAULT_MAX_HEAP_BYTES);

    let _id = vm.heap.alloc_string("remsec");
    assert!(vm.heap.live_count() > 1);
}

#[test]
fn remsec_dispatch_forged_declared_slots_len_cannot_panic() {
    let mut slots = dalvikvm::vm::DeclaredSlots::Inline { buf: [1, 2, 3, 4, 5, 6, 7], len: 255 };

    assert_eq!(slots.len(), 7);
    assert_eq!(slots.get_slot(6), Some(7));
    assert_eq!(slots.get_slot(100), None);
    assert!(!slots.set_slot(100, 9));
    assert_eq!(slots.get_wide_slot(0), Some(1 | (2u64 << 32)));

    slots.resize(3, 0);
    assert_eq!(&slots[..], &[1, 2, 3]);
}

#[test]
fn remsec_dispatch_forged_field_id_cannot_panic() {
    assert_eq!(dalvikvm::vm::field_name(u32::MAX), "");

    let mut extra = dalvikvm::vm::ExtraFields::One(u32::MAX, 42);
    assert_eq!(extra.keys().collect::<Vec<_>>(), vec![""]);
    extra.insert("remsec_field".to_string(), 1);
    assert_eq!(extra.get("remsec_field"), Some(&1));
}

#[test]
fn remsec_dispatch_coll_state_via_accessor() {
    let mut vm = Vm::new();
    let list_id = vm.heap.alloc_list("Ljava/util/ArrayList;", &[10, 20]);

    match vm.heap.get(list_id) {
        Some(dalvikvm::vm::DalvikObject::Instance { fields, .. }) => {
            let coll = fields.coll_state().expect("list must carry coll state");
            assert_eq!(coll.kind(), dalvikvm::vm::CollKind::List);
            assert_eq!(coll.len(), 2);
        }
        _ => panic!("expected instance"),
    }
}
