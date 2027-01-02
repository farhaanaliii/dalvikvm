use dalvikvm::native::invoke_native;
use dalvikvm::vm::{ArrayData, DalvikObject, Vm};
use std::io::{Seek, SeekFrom, Write};

fn crc32_zeros(len: u64) -> u32 {
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut crc = i as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
        *slot = crc;
    }
    let mut crc = 0xffff_ffffu32;
    for _ in 0..len {
        crc = table[((crc) & 0xff) as usize] ^ (crc >> 8);
    }
    !crc
}

// Stored entry whose data is a sparse hole: the archive declares and
// logically contains `size` zero bytes without the test writing or
// holding them.
fn sparse_stored_zip(path: &std::path::Path, name: &str, size: u64) {
    let crc = crc32_zeros(size);
    let mut file = std::fs::File::create(path).unwrap();
    let mut local = Vec::new();
    local.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    local.extend_from_slice(&20u16.to_le_bytes());
    local.extend_from_slice(&0x0800u16.to_le_bytes());
    local.extend_from_slice(&0u16.to_le_bytes());
    local.extend_from_slice(&0u16.to_le_bytes());
    local.extend_from_slice(&0u16.to_le_bytes());
    local.extend_from_slice(&crc.to_le_bytes());
    local.extend_from_slice(&(size as u32).to_le_bytes());
    local.extend_from_slice(&(size as u32).to_le_bytes());
    local.extend_from_slice(&(name.len() as u16).to_le_bytes());
    local.extend_from_slice(&0u16.to_le_bytes());
    local.extend_from_slice(name.as_bytes());
    file.write_all(&local).unwrap();
    file.seek(SeekFrom::Current(size as i64)).unwrap();

    let central_offset = local.len() as u64 + size;
    let mut central = Vec::new();
    central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    central.extend_from_slice(&20u16.to_le_bytes());
    central.extend_from_slice(&20u16.to_le_bytes());
    central.extend_from_slice(&0x0800u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&crc.to_le_bytes());
    central.extend_from_slice(&(size as u32).to_le_bytes());
    central.extend_from_slice(&(size as u32).to_le_bytes());
    central.extend_from_slice(&(name.len() as u16).to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u16.to_le_bytes());
    central.extend_from_slice(&0u32.to_le_bytes());
    central.extend_from_slice(&0u32.to_le_bytes());
    central.extend_from_slice(name.as_bytes());
    file.write_all(&central).unwrap();

    let mut eocd = Vec::new();
    eocd.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    eocd.extend_from_slice(&1u16.to_le_bytes());
    eocd.extend_from_slice(&1u16.to_le_bytes());
    eocd.extend_from_slice(&(central.len() as u32).to_le_bytes());
    eocd.extend_from_slice(&(central_offset as u32).to_le_bytes());
    eocd.extend_from_slice(&0u16.to_le_bytes());
    file.write_all(&eocd).unwrap();
}

fn instance(vm: &mut Vm, class: &str) -> u32 {
    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name(class),
        fields: dalvikvm::hash::InternalMap::default().into(),
    })
}

#[test]
fn zip_file_entry_over_old_cap_streams_in_bounded_chunks() {
    let size = 512 * 1024 * 1024 + 1024 * 1024;
    let dir = std::env::temp_dir().join(format!("dalvikvm-zip-stream-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("large.zip");
    sparse_stored_zip(&path, "large.bin", size);

    let mut vm = Vm::new();
    let zip_id = instance(&mut vm, "Ljava/util/zip/ZipFile;");
    let path_id = vm.heap.alloc_string(&path.to_string_lossy());
    invoke_native(
        &mut vm,
        "java/util/zip/ZipFile",
        "<init>",
        "VL",
        None,
        false,
        &[zip_id, path_id],
    )
    .unwrap();
    let name_id = vm.heap.alloc_string("large.bin");
    let entry_id = invoke_native(
        &mut vm,
        "java/util/zip/ZipFile",
        "getEntry",
        "LL",
        None,
        false,
        &[zip_id, name_id],
    )
    .unwrap()
    .unwrap() as u32;
    assert_ne!(entry_id, 0);
    let stream_id = invoke_native(
        &mut vm,
        "java/util/zip/ZipFile",
        "getInputStream",
        "LL",
        None,
        false,
        &[zip_id, entry_id],
    )
    .expect("entry over the old 512MiB cap must stream, not refuse")
    .unwrap() as u32;
    assert_ne!(stream_id, 0);

    let buf_id = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(vec![0; 64 * 1024]),
    });
    let mut total = 0u64;
    let mut nonzero = 0u64;
    loop {
        let n = invoke_native(
            &mut vm,
            "java/io/InputStream",
            "read",
            "I[BII",
            Some("([BII)I"),
            false,
            &[stream_id, buf_id, 0, 64 * 1024],
        )
        .unwrap()
        .unwrap() as u32 as i32;
        if n < 0 {
            break;
        }
        assert!(n > 0 && n <= 64 * 1024, "chunk {n}");
        total += n as u64;
        if let Some(DalvikObject::Array {
            data: ArrayData::Byte(bytes),
            ..
        }) = vm.heap.get(buf_id)
        {
            nonzero += bytes[..n as usize].iter().filter(|&&b| b != 0).count() as u64;
        }
    }
    assert_eq!(total, size);
    assert_eq!(nonzero, 0);

    let _ = std::fs::remove_dir_all(&dir);
}

fn stored_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = out.len() as u32;
        let crc = {
            let mut table = [0u32; 256];
            for (i, slot) in table.iter_mut().enumerate() {
                let mut c = i as u32;
                for _ in 0..8 {
                    c = if c & 1 != 0 {
                        (c >> 1) ^ 0xedb8_8320
                    } else {
                        c >> 1
                    };
                }
                *slot = c;
            }
            let mut crc = 0xffff_ffffu32;
            for &b in *data {
                crc = table[((crc ^ b as u32) & 0xff) as usize] ^ (crc >> 8);
            }
            !crc
        };
        for (sig, extra) in [(0x0403_4b50u32, false), (0x0201_4b50u32, true)] {
            let mut rec = Vec::new();
            rec.extend_from_slice(&sig.to_le_bytes());
            if extra {
                rec.extend_from_slice(&20u16.to_le_bytes());
            }
            rec.extend_from_slice(&20u16.to_le_bytes());
            rec.extend_from_slice(&0x0800u16.to_le_bytes());
            rec.extend_from_slice(&0u16.to_le_bytes());
            rec.extend_from_slice(&0u16.to_le_bytes());
            rec.extend_from_slice(&0u16.to_le_bytes());
            rec.extend_from_slice(&crc.to_le_bytes());
            rec.extend_from_slice(&(data.len() as u32).to_le_bytes());
            rec.extend_from_slice(&(data.len() as u32).to_le_bytes());
            rec.extend_from_slice(&(name.len() as u16).to_le_bytes());
            rec.extend_from_slice(&0u16.to_le_bytes());
            if extra {
                rec.extend_from_slice(&0u16.to_le_bytes());
                rec.extend_from_slice(&0u16.to_le_bytes());
                rec.extend_from_slice(&0u16.to_le_bytes());
                rec.extend_from_slice(&0u32.to_le_bytes());
                rec.extend_from_slice(&offset.to_le_bytes());
            }
            rec.extend_from_slice(name.as_bytes());
            if extra {
                central.extend_from_slice(&rec);
            } else {
                out.extend_from_slice(&rec);
                out.extend_from_slice(data);
            }
        }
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

fn temp_zip(tag: &str, bytes: &[u8]) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("dalvikvm-zip-stream-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.zip");
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn budget_charges_actual_bytes_not_declared_size() {
    let data = vec![7u8; 100_000];
    let path = temp_zip("budget", &stored_zip_bytes(&[("a.bin", &data)]));
    let mut file = std::fs::File::open(&path).unwrap();
    let dir = dalvikvm::vm::parse_zip_dir_file(&mut file).unwrap();
    let meta = dir.get("a.bin").unwrap().clone();
    let budget = dalvikvm::vm::ZipBudget::new(10_000);
    let len = file.metadata().unwrap().len();
    let mut reader = dalvikvm::vm::ZipEntryReader::open_shared(
        std::sync::Arc::new(file),
        len,
        None,
        "a.bin",
        &meta,
        budget,
    )
    .unwrap();

    // Exact delivery charging: 100 + 8192 + 1708 reaches the
    // 10,000 budget precisely, so the next delivered byte stops.
    // A declared-size charge would fail the first read instead.
    let mut chunk = [0u8; 100];
    assert_eq!(reader.read(&mut chunk).unwrap(), 100);
    let mut big = vec![0u8; 8192];
    assert_eq!(reader.read(&mut big).unwrap(), 8192);
    let mut rest = vec![0u8; 1708];
    assert_eq!(reader.read(&mut rest).unwrap(), 1708);
    let err = reader.read(&mut chunk).unwrap_err().to_string();
    assert!(
        err.contains("budget"),
        "actual bytes over budget must stop the read: {err}"
    );
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn crc_and_declared_size_consistency_enforced() {
    let data = b"hello zip streaming world";
    let mut bytes = stored_zip_bytes(&[("a.txt", data)]);
    // Corrupt CRC in local header and central directory.
    bytes[14] ^= 0xff;
    let cd = bytes
        .windows(4)
        .position(|w| w == [0x50, 0x4b, 0x01, 0x02])
        .unwrap();
    bytes[cd + 16] ^= 0xff;
    let path = temp_zip("crc", &bytes);
    let mut vm = Vm::new();
    assert!(vm.read_zip_entry(path.to_str().unwrap(), "a.txt").is_none());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());

    // Declared size smaller than actual stored data.
    let mut bytes = stored_zip_bytes(&[("a.txt", data)]);
    bytes[22..26].copy_from_slice(&5u32.to_le_bytes());
    bytes[18..22].copy_from_slice(&5u32.to_le_bytes());
    let cd = bytes
        .windows(4)
        .position(|w| w == [0x50, 0x4b, 0x01, 0x02])
        .unwrap();
    bytes[cd + 24..cd + 28].copy_from_slice(&5u32.to_le_bytes());
    bytes[cd + 20..cd + 24].copy_from_slice(&5u32.to_le_bytes());
    let path = temp_zip("size", &bytes);
    let mut vm = Vm::new();
    assert!(vm.read_zip_entry(path.to_str().unwrap(), "a.txt").is_none());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn entry_count_cap_and_materialised_cap() {
    let mut bytes = stored_zip_bytes(&[("a.txt", b"x")]);
    let eocd = bytes.len() - 22;
    bytes[eocd + 8..eocd + 10].copy_from_slice(&0xffffu16.to_le_bytes());
    bytes[eocd + 10..eocd + 12].copy_from_slice(&0xffffu16.to_le_bytes());
    let path = temp_zip("count", &bytes);
    let mut file = std::fs::File::open(&path).unwrap();
    assert!(
        dalvikvm::vm::parse_zip_dir_file(&mut file).is_none(),
        "zip64 locator missing for saturated count"
    );
    let _ = std::fs::remove_dir_all(path.parent().unwrap());

    let size = 512 * 1024 * 1024 + 1024;
    let dir = std::env::temp_dir().join(format!("dalvikvm-zip-stream-mat-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("large.zip");
    sparse_stored_zip(&path, "large.bin", size);
    let mut vm = Vm::new();
    assert!(
        vm.read_zip_entry(path.to_str().unwrap(), "large.bin")
            .is_none(),
        "materialised read keeps its RAM cap"
    );
    let mut reader = vm
        .open_zip_entry_stream(path.to_str().unwrap(), "large.bin")
        .unwrap()
        .unwrap();
    assert_eq!(reader.skip(size).unwrap(), size);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn zip_input_stream_entries_stream_sequentially() {
    let bytes = stored_zip_bytes(&[("one.txt", b"first"), ("two.txt", b"second entry")]);
    let mut vm = Vm::new();
    let arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(bytes.iter().map(|&b| b as i8).collect()),
    });
    let in_id = instance(&mut vm, "Ljava/io/ByteArrayInputStream;");
    invoke_native(
        &mut vm,
        "java/io/ByteArrayInputStream",
        "<init>",
        "V[B",
        Some("([B)V"),
        false,
        &[in_id, arr_id],
    )
    .unwrap();
    let zip_id = instance(&mut vm, "Ljava/util/zip/ZipInputStream;");
    invoke_native(
        &mut vm,
        "java/util/zip/ZipInputStream",
        "<init>",
        "VL",
        None,
        false,
        &[zip_id, in_id],
    )
    .unwrap();

    let mut seen = Vec::new();
    loop {
        let entry_id = invoke_native(
            &mut vm,
            "java/util/zip/ZipInputStream",
            "getNextEntry",
            "L",
            None,
            false,
            &[zip_id],
        )
        .unwrap()
        .unwrap() as u32;
        if entry_id == 0 {
            break;
        }
        let name_id = invoke_native(
            &mut vm,
            "java/util/zip/ZipEntry",
            "getName",
            "L",
            None,
            false,
            &[entry_id],
        )
        .unwrap()
        .unwrap() as u32;
        let name = vm.heap.get_string(name_id).unwrap().to_string();
        let buf_id = vm.heap.alloc(DalvikObject::Array {
            element_type: dalvikvm::vm::intern_class_name("B"),
            data: ArrayData::Byte(vec![0; 64]),
        });
        let n = invoke_native(
            &mut vm,
            "java/util/zip/ZipInputStream",
            "read",
            "I[BII",
            Some("([BII)I"),
            false,
            &[zip_id, buf_id, 0, 64],
        )
        .unwrap()
        .unwrap() as u32 as i32;
        let text = match vm.heap.get(buf_id) {
            Some(DalvikObject::Array {
                data: ArrayData::Byte(b),
                ..
            }) => String::from_utf8(b[..n as usize].iter().map(|&x| x as u8).collect()).unwrap(),
            _ => panic!("buffer missing"),
        };
        seen.push((name, text));
    }
    assert_eq!(
        seen,
        vec![
            ("one.txt".to_string(), "first".to_string()),
            ("two.txt".to_string(), "second entry".to_string())
        ]
    );
    invoke_native(
        &mut vm,
        "java/util/zip/ZipInputStream",
        "close",
        "V",
        None,
        false,
        &[zip_id],
    )
    .unwrap();
}

// Classpath jars are read through a wrapper: a compiler enumerates
// the entries, then reads each class entry through a
// BufferedInputStream over ZipFile.getInputStream. Bulk reads must
// find the entry reader behind the wrapper, not fail on it.
#[test]
fn classpath_jar_entries_read_through_wrapper_stream() {
    let string_class = vec![b'S'; 5000];
    let activity_class = vec![b'A'; 3000];
    let path = temp_zip(
        "classpath",
        &stored_zip_bytes(&[
            ("java/lang/String.class", &string_class),
            ("android/app/Activity.class", &activity_class),
        ]),
    );
    let mut vm = Vm::new();
    let zip_id = instance(&mut vm, "Ljava/util/zip/ZipFile;");
    let path_id = vm.heap.alloc_string(&path.to_string_lossy());
    invoke_native(
        &mut vm,
        "java/util/zip/ZipFile",
        "<init>",
        "VL",
        None,
        false,
        &[zip_id, path_id],
    )
    .unwrap();
    let size = invoke_native(
        &mut vm,
        "java/util/zip/ZipFile",
        "size",
        "I",
        None,
        false,
        &[zip_id],
    )
    .unwrap()
    .unwrap();
    assert_eq!(size, 2);

    let enum_id = invoke_native(
        &mut vm,
        "java/util/zip/ZipFile",
        "entries",
        "L",
        None,
        false,
        &[zip_id],
    )
    .unwrap()
    .unwrap() as u32;
    let mut names = Vec::new();
    loop {
        let more = invoke_native(
            &mut vm,
            "java/util/zip/ZipFile$ZipFileEnumeration",
            "hasMoreElements",
            "Z",
            None,
            false,
            &[enum_id],
        )
        .unwrap()
        .unwrap();
        if more == 0 {
            break;
        }
        let entry_id = invoke_native(
            &mut vm,
            "java/util/zip/ZipFile$ZipFileEnumeration",
            "nextElement",
            "L",
            None,
            false,
            &[enum_id],
        )
        .unwrap()
        .unwrap() as u32;
        let name_id = invoke_native(
            &mut vm,
            "java/util/zip/ZipEntry",
            "getName",
            "L",
            None,
            false,
            &[entry_id],
        )
        .unwrap()
        .unwrap() as u32;
        names.push(vm.heap.get_string(name_id).unwrap().to_string());
    }
    assert_eq!(
        names,
        vec![
            "java/lang/String.class".to_string(),
            "android/app/Activity.class".to_string()
        ]
    );

    for (name, expected) in [
        ("java/lang/String.class", &string_class),
        ("android/app/Activity.class", &activity_class),
    ] {
        let name_id = vm.heap.alloc_string(name);
        let entry_id = invoke_native(
            &mut vm,
            "java/util/zip/ZipFile",
            "getEntry",
            "LL",
            None,
            false,
            &[zip_id, name_id],
        )
        .unwrap()
        .unwrap() as u32;
        assert_ne!(entry_id, 0, "{name} entry lost");
        let stream_id = invoke_native(
            &mut vm,
            "java/util/zip/ZipFile",
            "getInputStream",
            "LL",
            None,
            false,
            &[zip_id, entry_id],
        )
        .unwrap()
        .unwrap() as u32;
        let wrapped_id = instance(&mut vm, "Ljava/io/BufferedInputStream;");
        invoke_native(
            &mut vm,
            "java/io/BufferedInputStream",
            "<init>",
            "VL",
            None,
            false,
            &[wrapped_id, stream_id],
        )
        .unwrap();

        if name.contains("String") {
            let buf_id = vm.heap.alloc(DalvikObject::Array {
                element_type: dalvikvm::vm::intern_class_name("B"),
                data: ArrayData::Byte(vec![0; 8192]),
            });
            let mut got = Vec::new();
            loop {
                let n = invoke_native(
                    &mut vm,
                    "java/io/BufferedInputStream",
                    "read",
                    "I[BII",
                    Some("([BII)I"),
                    false,
                    &[wrapped_id, buf_id, 0, 8192],
                )
                .unwrap_or_else(|e| panic!("{name} wrapped bulk read failed: {e}"))
                .unwrap() as u32 as i32;
                if n < 0 {
                    break;
                }
                if let Some(DalvikObject::Array {
                    data: ArrayData::Byte(bytes),
                    ..
                }) = vm.heap.get(buf_id)
                {
                    got.extend(bytes[..n as usize].iter().map(|&b| b as u8));
                }
            }
            assert_eq!(&got, expected, "{name} bytes through wrapper");
        } else {
            let bytes_id = invoke_native(
                &mut vm,
                "java/io/BufferedInputStream",
                "readAllBytes",
                "[B",
                Some("()[B"),
                false,
                &[wrapped_id],
            )
            .unwrap_or_else(|e| panic!("{name} wrapped readAllBytes failed: {e}"))
            .unwrap() as u32;
            let got = match vm.heap.get(bytes_id) {
                Some(DalvikObject::Array {
                    data: ArrayData::Byte(bytes),
                    ..
                }) => bytes.iter().map(|&b| b as u8).collect::<Vec<u8>>(),
                _ => panic!("readAllBytes result missing"),
            };
            assert_eq!(&got, expected, "{name} bytes through wrapper");
        }
    }

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn hybrid_small_archive_slice_large_archive_streaming() {
    let small = temp_zip("hybrid-small", &stored_zip_bytes(&[("a.txt", b"hello hybrid")]));
    let mut vm = Vm::new();
    let cache = vm.get_zip_archive_cache(small.to_str().unwrap()).unwrap();
    assert!(cache.bytes.is_some(), "small archive must be slice-backed");
    assert_eq!(
        vm.read_zip_entry(small.to_str().unwrap(), "a.txt").unwrap(),
        b"hello hybrid"
    );

    let large = std::env::temp_dir().join(format!("dalvikvm-hybrid-large-{}.zip", std::process::id()));
    sparse_stored_zip(&large, "large.bin", 9 * 1024 * 1024);
    let cache = vm.get_zip_archive_cache(large.to_str().unwrap()).unwrap();
    assert!(cache.bytes.is_none(), "large archive must stay streaming");
    let mut reader = vm
        .open_zip_entry_stream(large.to_str().unwrap(), "large.bin")
        .unwrap()
        .unwrap();
    let mut buf = [0u8; 16];
    assert_eq!(reader.read(&mut buf).unwrap(), 16);
    assert!(buf.iter().all(|&b| b == 0));
}

fn zip_file(vm: &mut Vm, path: &std::path::Path) -> u32 {
    let zip_id = instance(vm, "Ljava/util/zip/ZipFile;");
    let path_id = vm.heap.alloc_string(&path.to_string_lossy());
    invoke_native(vm, "java/util/zip/ZipFile", "<init>", "VL", None, false, &[zip_id, path_id]).unwrap();
    zip_id
}

fn zip_get_entry(vm: &mut Vm, zip_id: u32, name: &str) -> u32 {
    let name_id = vm.heap.alloc_string(name);
    invoke_native(vm, "java/util/zip/ZipFile", "getEntry", "LL", None, false, &[zip_id, name_id]).unwrap().unwrap() as u32
}

fn zip_entry_names(vm: &mut Vm, zip_id: u32) -> Vec<String> {
    let enum_id = invoke_native(vm, "java/util/zip/ZipFile", "entries", "L", None, false, &[zip_id]).unwrap().unwrap() as u32;
    let mut names = Vec::new();
    loop {
        let more = invoke_native(vm, "java/util/zip/ZipFile$ZipFileEnumeration", "hasMoreElements", "Z", None, false, &[enum_id]).unwrap().unwrap();
        if more == 0 {
            break;
        }
        let entry_id = invoke_native(vm, "java/util/zip/ZipFile$ZipFileEnumeration", "nextElement", "L", None, false, &[enum_id]).unwrap().unwrap() as u32;
        let name_id = invoke_native(vm, "java/util/zip/ZipEntry", "getName", "L", None, false, &[entry_id]).unwrap().unwrap() as u32;
        names.push(vm.heap.get_string(name_id).unwrap().to_string());
    }
    names
}

// A parsed central directory is the authority for its archive:
// a getEntry miss must not fall back to re-reading the whole
// archive, which also mixed a fresh file snapshot into a cached
// directory. Replacing the file after open proves the miss stays
// a miss and the cached directory keeps serving its own entries.
#[test]
fn zip_get_entry_miss_does_not_fall_back_when_dir_parsed() {
    let path = temp_zip("dir-authority", &stored_zip_bytes(&[("a.txt", b"alpha")]));
    let mut vm = Vm::new();
    let zip_id = zip_file(&mut vm, &path);
    assert_ne!(zip_get_entry(&mut vm, zip_id, "a.txt"), 0);

    std::fs::write(&path, stored_zip_bytes(&[("b.txt", b"beta"), ("c.txt", b"gamma")])).unwrap();
    assert_eq!(zip_get_entry(&mut vm, zip_id, "b.txt"), 0, "dir miss must not re-read the archive");
    assert_ne!(zip_get_entry(&mut vm, zip_id, "a.txt"), 0);
    assert_eq!(zip_entry_names(&mut vm, zip_id), vec!["a.txt".to_string()]);
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

// Archives the central parser rejects (here a self-extracting
// prefix shifting every offset) go through the zip-crate
// fallback. Its bytes are cached under the old cache cap, so
// repeated fallback calls serve one snapshot instead of
// re-reading and re-parsing the whole archive per call.
#[test]
fn zip_fallback_bytes_cached_as_one_snapshot() {
    let mut first = b"self-extracting prefix".to_vec();
    first.extend_from_slice(&stored_zip_bytes(&[("one.txt", b"first")]));
    let path = temp_zip("fallback-cached", &first);
    let mut file = std::fs::File::open(&path).unwrap();
    assert!(dalvikvm::vm::parse_zip_dir_file(&mut file).is_none(), "prefix must reject the central parser");
    drop(file);

    let mut vm = Vm::new();
    let zip_id = zip_file(&mut vm, &path);
    assert_eq!(zip_entry_names(&mut vm, zip_id), vec!["one.txt".to_string()]);
    assert_ne!(zip_get_entry(&mut vm, zip_id, "one.txt"), 0);

    let mut second = b"self-extracting prefix".to_vec();
    second.extend_from_slice(&stored_zip_bytes(&[("two.txt", b"second"), ("three.txt", b"third")]));
    std::fs::write(&path, second).unwrap();
    assert_eq!(zip_entry_names(&mut vm, zip_id), vec!["one.txt".to_string()], "fallback must serve cached bytes");
    assert_eq!(zip_get_entry(&mut vm, zip_id, "two.txt"), 0);
    assert_ne!(zip_get_entry(&mut vm, zip_id, "one.txt"), 0);
    assert_eq!(vm.read_zip_entry(path.to_str().unwrap(), "one.txt").unwrap(), b"first");
    assert!(vm.read_zip_entry(path.to_str().unwrap(), "two.txt").is_none());
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
