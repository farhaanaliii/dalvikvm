use dalvikvm::native::invoke_native;
use dalvikvm::vm::{ArrayData, DalvikObject, Vm};

fn instance(vm: &mut Vm, class_name: &str, fields: &[(&str, u32)]) -> u32 {
    let mut map = dalvikvm::fast_hash::FastHashMap::default();
    for (name, value) in fields {
        map.insert(name.to_string(), *value);
    }

    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name(class_name),
        fields: map.into(),
    })
}

fn byte_array(vm: &mut Vm, bytes: &[u8]) -> u32 {
    vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(bytes.iter().map(|&b| b as i8).collect()),
    })
}

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("riosec-{}-{}", std::process::id(), name))
}

#[test]
fn riosec_raf_close_terminal_and_bounds() {
    let path = temp_path("raf.bin");
    std::fs::write(&path, b"hello").unwrap();

    let mut vm = Vm::new();
    let raf = instance(&mut vm, "Ljava/io/RandomAccessFile;", &[]);
    let path_id = vm.heap.alloc_string(&path.to_string_lossy());
    let mode_id = vm.heap.alloc_string("r");

    invoke_native(&mut vm, "java/io/RandomAccessFile", "<init>", "VLL", None, false, &[raf, path_id, mode_id]).unwrap();

    let dst = byte_array(&mut vm, &[0; 4]);
    let bad = invoke_native(&mut vm, "java/io/RandomAccessFile", "read", "I[BII", None, false, &[raf, dst, 0, u32::MAX]);
    assert!(bad.unwrap_err().contains("IndexOutOfBoundsException"));

    let data = byte_array(&mut vm, b"x");
    let write = invoke_native(&mut vm, "java/io/RandomAccessFile", "write", "V[B", None, false, &[raf, data]);
    assert!(write.is_err(), "read-mode RAF write must fail");

    invoke_native(&mut vm, "java/io/RandomAccessFile", "close", "V", None, false, &[raf]).unwrap();

    let after = invoke_native(&mut vm, "java/io/RandomAccessFile", "read", "I", None, false, &[raf]);
    assert!(after.unwrap_err().contains("Stream closed"));

    std::fs::remove_file(path).ok();
}

#[test]
fn riosec_raf_ctor_missing_and_bad_mode() {
    let mut vm = Vm::new();
    let raf = instance(&mut vm, "Ljava/io/RandomAccessFile;", &[]);
    let path_id = vm.heap.alloc_string("/nonexistent-riosec-dir/file.bin");
    let mode_id = vm.heap.alloc_string("r");

    let res = invoke_native(&mut vm, "java/io/RandomAccessFile", "<init>", "VLL", None, false, &[raf, path_id, mode_id]);
    assert!(res.unwrap_err().contains("FileNotFoundException"));

    let bad_mode = vm.heap.alloc_string("x");
    let res = invoke_native(&mut vm, "java/io/RandomAccessFile", "<init>", "VLL", None, false, &[raf, path_id, bad_mode]);
    assert!(res.unwrap_err().contains("IllegalArgumentException"));
}

#[test]
fn riosec_file_create_new_delete_and_temp() {
    let dir = temp_path("dir");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub/file.txt"), b"keep").unwrap();

    let mut vm = Vm::new();
    let dir_id = vm.heap.alloc_string(&dir.to_string_lossy());
    let file = instance(&mut vm, "Ljava/io/File;", &[("path", dir_id)]);

    let deleted = invoke_native(&mut vm, "java/io/File", "delete", "Z", None, false, &[file]).unwrap().unwrap();
    assert_eq!(deleted, 0);
    assert!(dir.join("sub/file.txt").exists());

    let existing = dir.join("sub/file.txt");
    let existing_id = vm.heap.alloc_string(&existing.to_string_lossy());
    let existing_file = instance(&mut vm, "Ljava/io/File;", &[("path", existing_id)]);

    let created = invoke_native(&mut vm, "java/io/File", "createNewFile", "Z", None, false, &[existing_file]).unwrap().unwrap();
    assert_eq!(created, 0);
    assert_eq!(std::fs::read(&existing).unwrap(), b"keep");

    let prefix = vm.heap.alloc_string("../evil");
    let suffix = vm.heap.alloc_string(".tmp");
    let temp = invoke_native(&mut vm, "java/io/File", "createTempFile", "LLL", None, true, &[prefix, suffix]);
    assert!(temp.is_err());

    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn riosec_fos_close_terminal_and_bounds() {
    let path = temp_path("fos.bin");
    std::fs::remove_file(&path).ok();

    let mut vm = Vm::new();
    let fos = instance(&mut vm, "Ljava/io/FileOutputStream;", &[]);
    let path_id = vm.heap.alloc_string(&path.to_string_lossy());

    invoke_native(&mut vm, "java/io/FileOutputStream", "<init>", "VLZ", None, false, &[fos, path_id, 0]).unwrap();

    let data = byte_array(&mut vm, b"ab");
    let bad = invoke_native(&mut vm, "java/io/FileOutputStream", "write", "V[BII", None, false, &[fos, data, 0, 99]);
    assert!(bad.is_err());

    invoke_native(&mut vm, "java/io/FileOutputStream", "close", "V", None, false, &[fos]).unwrap();

    let after = invoke_native(&mut vm, "java/io/FileOutputStream", "write", "V[B", None, false, &[fos, data]);
    assert!(after.unwrap_err().contains("Stream closed"));

    std::fs::remove_file(path).ok();
}

#[test]
fn riosec_wrapper_close_and_baos_bounds() {
    let mut vm = Vm::new();
    let buf = byte_array(&mut vm, b"hi");
    let inner = instance(&mut vm, "Ljava/io/ByteArrayInputStream;", &[("buf", buf), ("pos", 0), ("count", 2)]);
    let wrapper = instance(&mut vm, "Ljava/io/BufferedInputStream;", &[("in", inner)]);

    invoke_native(&mut vm, "java/io/BufferedInputStream", "close", "V", None, false, &[wrapper]).unwrap();

    let after = invoke_native(&mut vm, "java/io/BufferedInputStream", "read", "I", None, false, &[wrapper]);
    assert!(after.unwrap_err().contains("Stream closed"));

    let baos_buf = byte_array(&mut vm, &[]);
    let baos = instance(&mut vm, "Ljava/io/ByteArrayOutputStream;", &[("buf", baos_buf), ("count", 0)]);
    let src = byte_array(&mut vm, b"ab");

    let bad = invoke_native(&mut vm, "java/io/ByteArrayOutputStream", "write", "V[BII", None, false, &[baos, src, 99, 1]);
    assert!(bad.is_err());
}

#[test]
fn riosec_bais_count_clamped_and_raf_write_int() {
    let mut vm = Vm::new();
    let buf = byte_array(&mut vm, b"hi");
    let bais = instance(&mut vm, "Ljava/io/ByteArrayInputStream;", &[]);

    invoke_native(&mut vm, "java/io/ByteArrayInputStream", "<init>", "V[BII", None, false, &[bais, buf, 0, 100]).unwrap();
    let avail = invoke_native(&mut vm, "java/io/ByteArrayInputStream", "available", "I", None, false, &[bais]).unwrap().unwrap();
    assert_eq!(avail, 2);

    let path = temp_path("raf-int.bin");
    std::fs::write(&path, b"").unwrap();
    let raf = instance(&mut vm, "Ljava/io/RandomAccessFile;", &[]);
    let path_id = vm.heap.alloc_string(&path.to_string_lossy());
    let mode_id = vm.heap.alloc_string("rw");

    invoke_native(&mut vm, "java/io/RandomAccessFile", "<init>", "VLL", None, false, &[raf, path_id, mode_id]).unwrap();
    invoke_native(&mut vm, "java/io/RandomAccessFile", "write", "VI", None, false, &[raf, 0x41]).unwrap();
    invoke_native(&mut vm, "java/io/RandomAccessFile", "close", "V", None, false, &[raf]).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"A");

    std::fs::remove_file(path).ok();
}
