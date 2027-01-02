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
    let mut cause_fields = dalvikvm::hash::InternalMap::default();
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
    let mut outer_fields = dalvikvm::hash::InternalMap::default();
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
        Some(false),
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
    let code = dalvikvm::ir::Code {
        registers: 4,
        ins: 0,
        outs: 0,
        insns: vec![dalvikvm::ir::Insn {
            op: dalvikvm::ir::Op::Binary,
            operand: dalvikvm::ir::Operand::Reg,
            dst: u16::MAX,
            src: u16::MAX as u32,
            aux: (u16::MAX as u32) << 16,
        }]
        .into_boxed_slice(),
        payloads: std::sync::Arc::from([]),
        register_lists: Box::new([]),
        tries: std::sync::Arc::from([]),
        debug: dalvikvm::ir::DebugInfo::default(),
    };
    let pre = dalvikvm::opcode::predecode_ir(&code);

    assert!(pre.max_reg <= 4, "forged operands must not size frames, got max_reg {}", pre.max_reg);
}

// Malformed dex regression corpus: mutated header/table/annotation bytes
// must return Err, never panic or attempt a giant allocation.

fn dexsec_put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn dexsec_fix_checksum(bytes: &mut [u8]) {
    let checksum = dalvikvm::dex::adler32(&bytes[12..]);
    dexsec_put_u32(bytes, 8, checksum);
}

fn dexsec_minimal_dex() -> Vec<u8> {
    let mut bytes = vec![0u8; 1024];
    bytes[0..8].copy_from_slice(b"dex\n035\0");
    dexsec_put_u32(&mut bytes, 32, 1024);
    dexsec_put_u32(&mut bytes, 36, 112);
    dexsec_put_u32(&mut bytes, 40, 0x1234_5678);
    dexsec_put_u32(&mut bytes, 56, 1);
    dexsec_put_u32(&mut bytes, 60, 112);
    dexsec_put_u32(&mut bytes, 64, 1);
    dexsec_put_u32(&mut bytes, 68, 116);
    dexsec_put_u32(&mut bytes, 96, 1);
    dexsec_put_u32(&mut bytes, 100, 120);
    dexsec_put_u32(&mut bytes, 112, 152);
    dexsec_put_u32(&mut bytes, 116, 0);
    dexsec_put_u32(&mut bytes, 120, 0);
    dexsec_put_u32(&mut bytes, 124, 1);
    dexsec_put_u32(&mut bytes, 128, 0xffff_ffff);
    dexsec_put_u32(&mut bytes, 136, 0xffff_ffff);
    bytes[152..157].copy_from_slice(&[3, b'L', b'A', b';', 0]);
    dexsec_fix_checksum(&mut bytes);
    bytes
}

fn dexsec_with_annotation_value(value: &[u8]) -> Vec<u8> {
    let mut bytes = dexsec_minimal_dex();
    dexsec_put_u32(&mut bytes, 140, 160);
    dexsec_put_u32(&mut bytes, 160, 176);
    dexsec_put_u32(&mut bytes, 176, 1);
    dexsec_put_u32(&mut bytes, 180, 184);
    bytes[184] = 0;
    bytes[185] = 0;
    bytes[186] = 1;
    bytes[187] = 0;
    bytes[188..188 + value.len()].copy_from_slice(value);
    dexsec_fix_checksum(&mut bytes);
    bytes
}

#[test]
fn dexsec_minimal_dex_parses() {
    assert!(dalvikvm::dex::DexFile::parse(&dexsec_minimal_dex()).is_ok());
}

#[test]
fn dexsec_string_ids_huge_count_rejected() {
    let mut bytes = dexsec_minimal_dex();
    dexsec_put_u32(&mut bytes, 56, 0xffff_ffff);
    dexsec_fix_checksum(&mut bytes);
    assert!(dalvikvm::dex::DexFile::parse(&bytes).is_err());
}

#[test]
fn dexsec_class_defs_huge_count_rejected() {
    let mut bytes = dexsec_minimal_dex();
    dexsec_put_u32(&mut bytes, 96, 0xffff_ffff);
    dexsec_fix_checksum(&mut bytes);
    assert!(dalvikvm::dex::DexFile::parse(&bytes).is_err());
}

#[test]
fn dexsec_bad_class_idx_rejected() {
    let mut bytes = dexsec_minimal_dex();
    dexsec_put_u32(&mut bytes, 120, 999);
    dexsec_fix_checksum(&mut bytes);
    assert!(dalvikvm::dex::DexFile::parse(&bytes).is_err());
}

#[test]
fn dexsec_bad_table_indices_rejected() {
    fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    let mut bytes = dexsec_minimal_dex();
    dexsec_put_u32(&mut bytes, 116, 999);
    dexsec_fix_checksum(&mut bytes);
    assert!(dalvikvm::dex::DexFile::parse(&bytes).is_err(), "type string_idx");

    for (shorty, ret, params_off) in [(999, 0, 0), (0, 999, 0), (0, 0, 220)] {
        let mut bytes = dexsec_minimal_dex();
        dexsec_put_u32(&mut bytes, 72, 1);
        dexsec_put_u32(&mut bytes, 76, 200);
        dexsec_put_u32(&mut bytes, 200, shorty);
        dexsec_put_u32(&mut bytes, 204, ret);
        dexsec_put_u32(&mut bytes, 208, params_off);
        dexsec_put_u32(&mut bytes, 220, 1);
        put_u16(&mut bytes, 224, 999);
        dexsec_fix_checksum(&mut bytes);
        assert!(dalvikvm::dex::DexFile::parse(&bytes).is_err(), "proto {shorty} {ret} {params_off}");
    }

    let mut bytes = dexsec_minimal_dex();
    dexsec_put_u32(&mut bytes, 80, 1);
    dexsec_put_u32(&mut bytes, 84, 240);
    put_u16(&mut bytes, 240, 999);
    dexsec_fix_checksum(&mut bytes);
    assert!(dalvikvm::dex::DexFile::parse(&bytes).is_err(), "field class_idx");

    let mut bytes = dexsec_minimal_dex();
    dexsec_put_u32(&mut bytes, 88, 1);
    dexsec_put_u32(&mut bytes, 92, 260);
    put_u16(&mut bytes, 262, 999);
    dexsec_fix_checksum(&mut bytes);
    assert!(dalvikvm::dex::DexFile::parse(&bytes).is_err(), "method proto_idx");
}

#[test]
fn dexsec_duplicate_class_def_rejected() {
    let mut bytes = dexsec_minimal_dex();
    dexsec_put_u32(&mut bytes, 96, 2);
    let first_def: Vec<u8> = bytes[120..152].to_vec();
    bytes[152..184].copy_from_slice(&first_def);
    bytes[184..189].copy_from_slice(&[3, b'L', b'A', b';', 0]);
    dexsec_put_u32(&mut bytes, 112, 184);
    dexsec_fix_checksum(&mut bytes);
    assert!(dalvikvm::dex::DexFile::parse(&bytes).is_err());
}

#[test]
fn dexsec_nested_annotation_depth_rejected() {
    let mut value = Vec::new();
    for _ in 0..300 {
        value.push(0x1c);
        value.push(1);
    }

    value.push(0x1e);
    let bytes = dexsec_with_annotation_value(&value);
    assert!(dalvikvm::dex::DexFile::parse(&bytes).is_err());
}

#[test]
fn dexsec_encoded_annotation_width_rejected() {
    let value = [0xe4, 1, 2, 3, 4, 5, 6, 7, 8];
    let bytes = dexsec_with_annotation_value(&value);
    assert!(dalvikvm::dex::DexFile::parse(&bytes).is_err());
}

#[test]
fn dexsec_encoded_array_huge_count_rejected() {
    let value = [0x1c, 0xff, 0xff, 0xff, 0xff, 0x0f];
    let bytes = dexsec_with_annotation_value(&value);
    assert!(dalvikvm::dex::DexFile::parse(&bytes).is_err());
}


#[test]
fn vmsec_small_xmx_alloc_loop_throws_oom_not_abort() {
    let mut vm = Vm::new();
    vm.max_heap_bytes = 1024 * 1024;
    let mut retained = Vec::new();

    for _ in 0..64 {
        let id = vm.heap.alloc(dalvikvm::vm::DalvikObject::Array {
            element_type: dalvikvm::vm::intern_class_name("B"),
            data: dalvikvm::vm::ArrayData::Byte(vec![0; 64 * 1024]),
        });
        if id != 0 {
            retained.push(id);
        }
        vm.enum_values.insert("vmsec_retained".to_string(), retained.clone());
        vm.maybe_collect();
    }

    let err = vm.check_heap_limit().unwrap_err();
    assert!(err.contains("java.lang.OutOfMemoryError"), "got: {}", err);
    assert!(vm.pending_oom);
    let ex_id = vm.caught_exception.expect("pending OOM exception object");
    match vm.heap.get(ex_id) {
        Some(DalvikObject::Instance { class_name, .. }) => assert_eq!(*class_name, "Ljava/lang/OutOfMemoryError;"),
        other => panic!("expected OOM instance, got {:?}", other.map(|_| "non-instance")),
    }
    assert!(vm.heap.allocated_bytes < 4 * 1024 * 1024, "heap grew unbounded: {}", vm.heap.allocated_bytes);
}

#[test]
fn vmsec_garbage_arrays_collected_by_bytes_under_xmx() {
    let mut vm = Vm::new();
    vm.max_heap_bytes = 1024 * 1024;

    for _ in 0..200 {
        vm.heap.alloc(dalvikvm::vm::DalvikObject::Array {
            element_type: dalvikvm::vm::intern_class_name("B"),
            data: dalvikvm::vm::ArrayData::Byte(vec![0; 64 * 1024]),
        });
        vm.maybe_collect();
    }

    vm.check_heap_limit().expect("garbage must be collected, not OOM");
    assert!(vm.heap.post_gc_bytes <= 1024 * 1024, "live bytes {}", vm.heap.post_gc_bytes);
}

#[test]
fn vmsec_unheld_interned_strings_collect() {
    let mut vm = Vm::new();
    vm.max_heap_bytes = 256 * 1024;

    let held = vm.get_or_create_interned_string("vmsec-held");
    vm.enum_values.insert("vmsec_held".to_string(), vec![held]);
    for i in 0..512 {
        vm.get_or_create_interned_string(&format!("vmsec-intern-{}-{}", i, "x".repeat(1024)));
        vm.maybe_collect();
    }

    vm.check_heap_limit().expect("unheld interned strings are a weak cache, not roots");
    assert_eq!(vm.get_or_create_interned_string("vmsec-held"), held, "held interned identity survives GC");
}

#[test]
fn vmsec_live_thread_rooted_and_dropped_file_closed() {
    let mut vm = Vm::new();
    let target = vm.heap.alloc_string("vmsec-target");
    let mut fields = dalvikvm::hash::InternalMap::default();
    fields.insert("target".to_string(), target);
    fields.insert("started".to_string(), 1);
    fields.insert("alive".to_string(), 1);
    let thread_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Ljava/lang/Thread;"),
        fields: fields.into(),
    });
    let mut impostor_fields = dalvikvm::hash::InternalMap::default();
    impostor_fields.insert("started".to_string(), 1);
    impostor_fields.insert("alive".to_string(), 1);
    let impostor = vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name("Lcom/example/Worker;"),
        fields: impostor_fields.into(),
    });
    let dropped = vm.heap.alloc_string("vmsec-dropped");
    let dropped_path = std::env::temp_dir().join(format!("vmsec-dropped-{}", std::process::id()));
    let thread_path = std::env::temp_dir().join(format!("vmsec-thread-{}", std::process::id()));
    std::fs::write(&dropped_path, []).unwrap();
    std::fs::write(&thread_path, []).unwrap();
    vm.open_files.insert(dropped, std::fs::File::open(&dropped_path).unwrap());
    vm.open_files.insert(thread_id, std::fs::File::open(&thread_path).unwrap());

    for _ in 0..9000 {
        vm.heap.alloc_string("filler");
    }
    vm.collect_garbage();

    assert!(vm.heap.get(thread_id).is_some(), "live Thread object must be a GC root");
    assert!(vm.heap.get(impostor).is_none(), "alive/started fields alone must not root a non-Thread");
    assert!(vm.heap.get(target).is_some(), "live Thread target must stay reachable");
    assert!(vm.heap.get(dropped).is_none(), "unrooted object must be swept");
    assert!(!vm.open_files.contains_key(&dropped), "dropped file owner must not root itself; fd closes at sweep");
    assert!(vm.open_files.contains_key(&thread_id));

    drop(vm);
    let _ = std::fs::remove_file(dropped_path);
    let _ = std::fs::remove_file(thread_path);
}

#[test]
fn vmsec_zip_dir_cache_capped() {
    let mut vm = Vm::new();
    let dir = std::env::temp_dir().join(format!("vmsec-zip-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut paths = Vec::new();

    for i in 0..40 {
        let path = dir.join(format!("archive-{}.zip", i));
        std::fs::write(&path, vec![7u8; 1024]).unwrap();
        let path = path.to_string_lossy().to_string();
        let _ = vm.get_zip_dir(&path);
        paths.push(path);
    }

    assert!(vm.zip_dir_cache_len() <= dalvikvm::vm::MAX_ZIP_CACHE_ENTRIES * 2, "zip dir cache entries {}", vm.zip_dir_cache_len());
    for path in paths {
        let _ = std::fs::remove_file(path);
    }
    let _ = std::fs::remove_dir(dir);
}

#[test]
fn vmsec_string_value_cycle_terminates() {
    let mut vm = Vm::new();
    let make = |vm: &mut Vm| {
        let mut fields = dalvikvm::hash::InternalMap::default();
        fields.insert("value".to_string(), 0);
        vm.heap.alloc(DalvikObject::Instance {
            class_name: dalvikvm::vm::intern_class_name("Ljava/lang/String;"),
            fields: fields.into(),
        })
    };
    let a = make(&mut vm);
    let b = make(&mut vm);
    for (id, other) in [(a, b), (b, a)] {
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
            fields.insert("value".to_string(), other);
        }
    }

    assert_eq!(vm.heap.get_string(a), None);
    assert_eq!(vm.heap.string_len_ascii(a), None);
    let dst = vm.heap.alloc_string("dst");
    assert!(!vm.heap.append_to_string(dst, a));
}

fn source_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            source_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

fn quoted_strings(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('"') {
        rest = &rest[start + 1..];
        let Some(end) = rest.find('"') else { break };
        out.push(rest[..end].to_string());
        rest = &rest[end + 1..];
    }
    out
}

fn package_body_id(path: &std::path::Path) -> Option<usize> {
    let text = path.to_string_lossy().replace('\\', "/");
    let marker = "src/native/";
    let rel = &text[text.find(marker)? + marker.len()..];
    let top = rel.split('/').next()?;
    let representative = match rel {
        "lang/reflect.rs" => "java/lang/reflect/Array",
        "lang/string.rs" => "java/lang/String",
        "lang/primitives.rs" => "java/lang/Integer",
        "util/base64.rs" => "java/util/Base64",
        "util/zip.rs" => "java/util/zip/ZipFile",
        "util/concurrent.rs" => "java/util/concurrent/CountDownLatch",
        "io/file.rs" => "java/io/File",
        _ => match top {
        "lang" | "lang.rs" => "java/lang/Object",
        "util" | "util.rs" => "java/util/HashMap",
        "io" | "io.rs" => "java/io/InputStream",
        "nio" | "nio.rs" => "java/nio/ByteBuffer",
        "security" | "security.rs" => "java/security/MessageDigest",
        "net" | "net.rs" => "java/net/Socket",
        "text" | "text.rs" => "java/text/Format",
        "math" | "math.rs" => "java/math/BigInteger",
        _ => return None,
        }
    };
    Some(dalvikvm::native::resolve_native_body(representative, "noSuchMethod", None, false) as usize)
}

#[test]
fn native_package_arms_are_reachable_through_registration() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    source_files(&root.join("src/native"), &mut files);
    let texts: Vec<(std::path::PathBuf, String)> = files.iter().map(|path| (path.clone(), std::fs::read_to_string(path).unwrap())).collect();
    let native_rs = std::fs::read_to_string(root.join("src/native.rs")).unwrap();
    let mut unreachable = Vec::new();

    for (path, text) in &texts {
        let Some(file_body) = package_body_id(path) else { continue };
        let strings = quoted_strings(text);
        for pair in strings.windows(2) {
            let (class, method) = (&pair[0], &pair[1]);
            if !class.contains('/') || !class.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
                continue;
            }
            if method.contains('/') || method.contains(' ') || method.is_empty() {
                continue;
            }
            // Only match-arm shaped pairs: the class literal is directly
            // followed by the method literal in the source text.
            let arm = format!("(\"{}\", \"{}\")", class, method);
            if !text.contains(&arm) {
                continue;
            }
            let body = dalvikvm::native::resolve_native_body(class, "noSuchMethod", None, false) as usize;
            if body == file_body {
                continue;
            }
            // Cross-package arms are reachable only when the registered
            // package body delegates the same pair, or native.rs names
            // the class explicitly (java/lang/Iterable).
            let delegated = texts.iter().any(|(other_path, other_text)| package_body_id(other_path) == Some(body) && other_text.contains(&arm));
            let explicit = native_rs.contains(&format!("\"{}\"", class));
            if !delegated && !explicit {
                unreachable.push(format!("{} {}.{} registers elsewhere but is implemented in this package", path.display(), class, method));
            }
        }
    }

    assert!(unreachable.is_empty(), "unreachable native arms:\n{}", unreachable.join("\n"));
}

#[test]
fn native_registry_and_parent_tables_agree() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let registry = std::fs::read_to_string(root.join("src/native/registry.rs")).unwrap();
    let start = registry.find("NATIVE_CLASSES").unwrap();
    let body = &registry[start..];
    let names: Vec<String> = body.lines().filter_map(|line| {
        let rest = line.trim().strip_prefix("NativeClass { name: \"")?;
        rest.split('"').next().map(|name| name.to_string())
    }).collect();
    assert!(names.len() > 400, "registry scan found only {}", names.len());
    let unique: std::collections::BTreeSet<&String> = names.iter().collect();
    assert_eq!(names.len(), unique.len(), "registry names must not duplicate");
    for name in &names {
        assert_ne!(
            dalvikvm::native::resolve_native_body(name, "noSuchMethod", None, false) as usize,
            dalvikvm::native::resolve_native_body("com/example/Main", "noSuchMethod", None, false) as usize,
            "registry class {name} resolves to the unimplemented body"
        );
    }

    for name in quoted_strings(body) {
        if name.contains('/') {
            assert!(names.contains(&name), "registry parents name {name}, which is missing from the registry");
        }
    }
}

#[test]
fn exception_strings_use_fully_qualified_dotted_names() {
    // Catch matching recovers the exception type by splitting the error
    // string at the first colon, so a simple name, a slash form, or a
    // plain sentence produces a bogus descriptor that only catch
    // Throwable/Object can match. Every thrown name must be the fully
    // qualified dotted form.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    source_files(&root.join("src"), &mut files);
    let mut bad = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path).unwrap();
        for literal in quoted_strings(&text) {
            let head = literal.split(':').next().unwrap_or("");
            let simple = !head.contains('.') && !head.contains('/') && (head.ends_with("Exception") || head.ends_with("Error")) && head.chars().all(|c| c.is_ascii_alphanumeric());
            let slash = head.contains('/') && (head.ends_with("Exception") || head.ends_with("Error")) && head.chars().all(|c| c.is_ascii_alphanumeric() || c == '/' || c == '$');
            if (simple || slash) && text.contains(&format!("Err(\"{}\"", literal)) || (simple || slash) && text.contains(&format!("Err(format!(\"{}\"", literal)) {
                bad.push(format!("{}: {:?}", path.display(), literal));
            }
        }
    }
    assert!(bad.is_empty(), "non-qualified exception names:\n{}", bad.join("\n"));
}

#[test]
fn vm_error_fault_report_attaches_once_and_displays_once() {
    let mut err = dalvikvm::vm::VmError::new("java.lang.RuntimeException: --- dalvikvm fault report ---".to_string());
    assert!(!err.fault_attached());
    err.attach_fault("--- dalvikvm fault report ---\nfault at Main.main".to_string());
    assert!(err.fault_attached());
    err.attach_fault("second report must not replace the first".to_string());
    let shown = err.to_string();
    assert_eq!(shown.matches("fault at Main.main").count(), 1);
    assert!(!shown.contains("second report"));
    assert_eq!(err.message(), "java.lang.RuntimeException: --- dalvikvm fault report ---");
}

// Hostile zip central directories: truncated zip64 extra fields and
// overflowing offsets must return None, never panic.
fn hostile_zip(extra: &[u8], size: u32, comp: u32, local_off: u32) -> Vec<u8> {
    let name = b"a.txt";
    let mut cd = Vec::new();
    cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    cd.extend_from_slice(&45u16.to_le_bytes());
    cd.extend_from_slice(&45u16.to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&0u32.to_le_bytes());
    cd.extend_from_slice(&0u32.to_le_bytes());
    cd.extend_from_slice(&comp.to_le_bytes());
    cd.extend_from_slice(&size.to_le_bytes());
    cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
    cd.extend_from_slice(&(extra.len() as u16).to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&0u16.to_le_bytes());
    cd.extend_from_slice(&0u32.to_le_bytes());
    cd.extend_from_slice(&local_off.to_le_bytes());
    cd.extend_from_slice(name);
    cd.extend_from_slice(extra);
    let mut out = cd.clone();
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(cd.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn parse_zip_dir_bytes(bytes: &[u8]) -> Option<dalvikvm::vm::ZipDir> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("zipdir-{}-{}", std::process::id(), COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    std::fs::write(&path, bytes).unwrap();
    let mut file = std::fs::File::open(&path).unwrap();
    let dir = dalvikvm::vm::parse_zip_dir_file(&mut file);
    let _ = std::fs::remove_file(&path);
    dir
}

#[test]
fn zip64_truncated_extra_is_none_not_panic() {
    // Zip64 extra tag with no payload while size/comp/local are sentinels.
    let mut extra = Vec::new();
    extra.extend_from_slice(&1u16.to_le_bytes());
    extra.extend_from_slice(&0u16.to_le_bytes());
    let bytes = hostile_zip(&extra, u32::MAX, u32::MAX, u32::MAX);
    assert!(parse_zip_dir_bytes(&bytes).is_none());

    // Extra field length running past the central directory entry.
    let mut extra = Vec::new();
    extra.extend_from_slice(&1u16.to_le_bytes());
    extra.extend_from_slice(&0xffffu16.to_le_bytes());
    let bytes = hostile_zip(&extra, u32::MAX, u32::MAX, u32::MAX);
    assert!(parse_zip_dir_bytes(&bytes).is_none());
}

#[test]
fn zip64_huge_local_offset_entry_read_is_none_not_panic() {
    let mut extra = Vec::new();
    extra.extend_from_slice(&1u16.to_le_bytes());
    extra.extend_from_slice(&24u16.to_le_bytes());
    extra.extend_from_slice(&10u64.to_le_bytes());
    extra.extend_from_slice(&10u64.to_le_bytes());
    extra.extend_from_slice(&0xffff_ffff_ffff_fff0u64.to_le_bytes());
    let bytes = hostile_zip(&extra, u32::MAX, u32::MAX, u32::MAX);
    let dir = parse_zip_dir_bytes(&bytes).expect("directory parses");
    assert_eq!(dir.order().len(), 1);

    let path = std::env::temp_dir().join(format!("hostile2-zip-{}", std::process::id()));
    std::fs::write(&path, &bytes).expect("write hostile zip");
    let mut vm = Vm::new();
    let result = vm.read_zip_entry(path.to_str().expect("utf8 path"), "a.txt");
    let _ = std::fs::remove_file(&path);
    assert!(result.is_none());
}

fn synthetic_dex(class_count: usize) -> Vec<u8> {
    // Header, string_ids, type_ids, class_defs, then string data.
    // Each class is LC{i}; with no superclass, interfaces, or class data.
    let header_size = 112usize;
    let string_ids_off = header_size;
    let type_ids_off = string_ids_off + class_count * 4;
    let class_defs_off = type_ids_off + class_count * 4;
    let data_off = class_defs_off + class_count * 32;
    let mut bytes = vec![0u8; data_off];
    let mut string_offsets = Vec::with_capacity(class_count);
    for i in 0..class_count {
        string_offsets.push(bytes.len() as u32);
        let name = format!("LC{};", i);
        assert!(name.len() < 128);
        bytes.push(name.len() as u8);
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
    }

    fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[0..8].copy_from_slice(b"dex\n035\0");
    let file_size = bytes.len() as u32;
    put_u32(&mut bytes, 32, file_size);
    put_u32(&mut bytes, 36, header_size as u32);
    put_u32(&mut bytes, 40, 0x1234_5678);
    put_u32(&mut bytes, 56, class_count as u32);
    put_u32(&mut bytes, 60, string_ids_off as u32);
    put_u32(&mut bytes, 64, class_count as u32);
    put_u32(&mut bytes, 68, type_ids_off as u32);
    put_u32(&mut bytes, 96, class_count as u32);
    put_u32(&mut bytes, 100, class_defs_off as u32);
    let data_size = (bytes.len() - data_off) as u32;
    put_u32(&mut bytes, 104, data_size);
    put_u32(&mut bytes, 108, data_off as u32);
    for (i, string_offset) in string_offsets.iter().enumerate() {
        put_u32(&mut bytes, string_ids_off + i * 4, *string_offset);
        put_u32(&mut bytes, type_ids_off + i * 4, i as u32);
        let def = class_defs_off + i * 32;
        put_u32(&mut bytes, def, i as u32);
        put_u32(&mut bytes, def + 8, 0xffff_ffff);
        put_u32(&mut bytes, def + 16, 0xffff_ffff);
    }

    let checksum = dalvikvm::dex::adler32(&bytes[12..]);
    put_u32(&mut bytes, 8, checksum);
    bytes
}

#[test]
fn parallel_class_defs_parse_keeps_order_and_first_error() {
    // 600 classes crosses the parallel threshold on multi-core hosts
    // and stays a plain sequential parse on single-core hosts. The
    // observable contract is identical either way.
    let bytes = synthetic_dex(600);
    let dex = dalvikvm::dex::DexFile::parse(&bytes).unwrap();
    assert_eq!(dex.class_defs.len(), 600);
    for (i, def) in dex.class_defs.iter().enumerate() {
        assert_eq!(def.class_idx as usize, i);
    }
    assert!(dex.find_class("LC599;").is_some());

    // Small dex files take the sequential path below the threshold.
    let small = dalvikvm::dex::DexFile::parse(&synthetic_dex(10)).unwrap();
    assert_eq!(small.class_defs.len(), 10);
    assert_eq!(small.class_defs[9].class_idx, 9);

    // Two bad class indices: the lower class index error wins,
    // matching sequential parse order.
    let mut bad = bytes;
    let class_defs_off = 112 + 600 * 8;
    bad[class_defs_off + 10 * 32..class_defs_off + 10 * 32 + 4].copy_from_slice(&9999u32.to_le_bytes());
    bad[class_defs_off + 500 * 32..class_defs_off + 500 * 32 + 4].copy_from_slice(&8888u32.to_le_bytes());
    let checksum = dalvikvm::dex::adler32(&bad[12..]);
    bad[8..12].copy_from_slice(&checksum.to_le_bytes());
    let err = match dalvikvm::dex::DexFile::parse(&bad) { Ok(_) => panic!("bad dex must fail"), Err(err) => err };
    assert!(err.contains("class_idx 9999"), "first error by class index must win: {}", err);
}
