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

fn path_obj(vm: &mut Vm, path: &std::path::Path) -> u32 {
    let path_id = vm.heap.alloc_string(&path.to_string_lossy());
    instance(vm, "Ljava/nio/file/Path;", &[("path", path_id)])
}

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("riosec-nio-{}-{}", std::process::id(), name))
}

#[test]
fn riosec_bytebuffer_allocate_wrap_position_limit() {
    let mut vm = Vm::new();

    let neg = invoke_native(&mut vm, "java/nio/ByteBuffer", "allocate", "LI", None, true, &[u32::MAX]);
    assert!(neg.unwrap_err().contains("IllegalArgumentException"));

    let huge = invoke_native(&mut vm, "java/nio/ByteBuffer", "allocate", "LI", None, true, &[i32::MAX as u32]);
    assert!(huge.unwrap_err().contains("OutOfMemoryError"));

    let arr = vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(vec![1]),
    });

    let bad_wrap = invoke_native(&mut vm, "java/nio/ByteBuffer", "wrap", "L[BII", None, true, &[arr, 0, 99]);
    assert!(bad_wrap.is_err());

    let buf = invoke_native(&mut vm, "java/nio/ByteBuffer", "wrap", "L[B", None, true, &[arr]).unwrap().unwrap() as u32;

    let bad_limit = invoke_native(&mut vm, "java/nio/ByteBuffer", "limit", "LI", None, false, &[buf, u32::MAX]);
    assert!(bad_limit.is_err());

    let bad_pos = invoke_native(&mut vm, "java/nio/ByteBuffer", "position", "LI", None, false, &[buf, 99]);
    assert!(bad_pos.is_err());

    invoke_native(&mut vm, "java/nio/ByteBuffer", "compact", "L", None, false, &[buf]).unwrap();
}

#[test]
fn riosec_channel_close_terminal_no_phantom() {
    let path = temp_path("channel.bin");
    std::fs::write(&path, b"hello").unwrap();

    let mut vm = Vm::new();
    let raf = instance(&mut vm, "Ljava/io/RandomAccessFile;", &[]);
    let path_id = vm.heap.alloc_string(&path.to_string_lossy());
    let mode_id = vm.heap.alloc_string("rw");
    invoke_native(&mut vm, "java/io/RandomAccessFile", "<init>", "VLL", None, false, &[raf, path_id, mode_id]).unwrap();

    let channel = invoke_native(&mut vm, "java/io/RandomAccessFile", "getChannel", "L", None, false, &[raf]).unwrap().unwrap() as u32;
    let buf = invoke_native(&mut vm, "java/nio/ByteBuffer", "allocate", "LI", None, true, &[5]).unwrap().unwrap() as u32;

    let read = invoke_native(&mut vm, "java/nio/channels/FileChannel", "read", "IL", None, false, &[channel, buf]).unwrap().unwrap();
    assert_eq!(read, 5);

    invoke_native(&mut vm, "java/nio/channels/FileChannel", "close", "V", None, false, &[channel]).unwrap();

    let after = invoke_native(&mut vm, "java/nio/channels/FileChannel", "read", "IL", None, false, &[channel, buf]);
    assert!(after.unwrap_err().contains("ClosedChannelException"));

    std::fs::remove_file(path).ok();
}

#[test]
fn riosec_files_delete_copy_move_write() {
    let dir = temp_path("files");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub/file.txt"), b"keep").unwrap();
    std::fs::write(dir.join("src.txt"), b"src").unwrap();
    std::fs::write(dir.join("dst.txt"), b"dst").unwrap();

    let mut vm = Vm::new();
    let dir_path = path_obj(&mut vm, &dir);
    let deleted = invoke_native(&mut vm, "java/nio/file/Files", "delete", "VL", None, true, &[dir_path]);
    assert!(deleted.is_err());
    assert!(dir.join("sub/file.txt").exists());

    let missing = path_obj(&mut vm, &dir.join("missing.txt"));
    let exists = invoke_native(&mut vm, "java/nio/file/Files", "deleteIfExists", "ZL", None, true, &[missing]).unwrap().unwrap();
    assert_eq!(exists, 0);

    let src = path_obj(&mut vm, &dir.join("src.txt"));
    let dst = path_obj(&mut vm, &dir.join("dst.txt"));
    let copy = invoke_native(&mut vm, "java/nio/file/Files", "copy", "LLL", None, true, &[src, dst]);
    assert!(copy.unwrap_err().contains("FileAlreadyExistsException"));

    let missing_src = path_obj(&mut vm, &dir.join("nope.txt"));
    let new_dst = path_obj(&mut vm, &dir.join("new.txt"));
    let copy_missing = invoke_native(&mut vm, "java/nio/file/Files", "copy", "LLL", None, true, &[missing_src, new_dst]);
    assert!(copy_missing.unwrap_err().contains("NoSuchFileException"));

    let read_missing = invoke_native(&mut vm, "java/nio/file/Files", "readAllBytes", "[BL", None, true, &[missing]);
    assert!(read_missing.unwrap_err().contains("NoSuchFileException"));

    std::fs::remove_dir_all(dir).ok();
}
