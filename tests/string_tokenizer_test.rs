use dalvikvm::vm::Vm;

#[test]
fn test_string_tokenizer_default_delimiters() {
    let mut vm = Vm::new();
    let text = vm.heap.alloc_string("SHA SHA1");
    let this_id = vm.heap.alloc(dalvikvm::vm::DalvikObject::Instance {
        class_name: "Ljava/util/StringTokenizer;".to_string(),
        fields: std::collections::HashMap::new(),
    });

    dalvikvm::native::invoke_native(
        &mut vm,
        "Ljava/util/StringTokenizer;",
        "<init>",
        "VL",
        Some("(Ljava/lang/String;)V"),
        false,
        &[this_id, text],
    ).expect("StringTokenizer init");

    // hasMoreTokens should be true
    let ret = dalvikvm::native::invoke_native(
        &mut vm,
        "Ljava/util/StringTokenizer;",
        "hasMoreTokens",
        "Z",
        Some("()Z"),
        false,
        &[this_id],
    ).expect("hasMoreTokens").unwrap();
    assert_eq!(ret, 1);

    // nextToken should return "SHA"
    let tok1 = dalvikvm::native::invoke_native(
        &mut vm,
        "Ljava/util/StringTokenizer;",
        "nextToken",
        "L",
        Some("()Ljava/lang/String;"),
        false,
        &[this_id],
    ).expect("nextToken").unwrap() as u32;
    assert_eq!(dalvikvm::native::common::string_arg(&vm, tok1), "SHA");

    // nextToken should return "SHA1"
    let tok2 = dalvikvm::native::invoke_native(
        &mut vm,
        "Ljava/util/StringTokenizer;",
        "nextToken",
        "L",
        Some("()Ljava/lang/String;"),
        false,
        &[this_id],
    ).expect("nextToken").unwrap() as u32;
    assert_eq!(dalvikvm::native::common::string_arg(&vm, tok2), "SHA1");

    // hasMoreTokens should now be false
    let ret = dalvikvm::native::invoke_native(
        &mut vm,
        "Ljava/util/StringTokenizer;",
        "hasMoreTokens",
        "Z",
        Some("()Z"),
        false,
        &[this_id],
    ).expect("hasMoreTokens").unwrap();
    assert_eq!(ret, 0);
}
