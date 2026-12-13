//! Regression tests for clone native-state duplication, Class.forName /
//! ClassLoader.loadClass registry validation, bounded String.intern, and
//! streaming MessageDigest state.

use dalvikvm::native::invoke_native;
use dalvikvm::vm::{intern_class_name, ArrayData, DalvikObject, NativeResource, Vm};

fn instance(vm: &mut Vm, class_desc: &str) -> u32 {
    vm.heap.alloc(DalvikObject::Instance {
        class_name: intern_class_name(class_desc),
        fields: dalvikvm::fast_hash::FastHashMap::default().into(),
    })
}

fn instance_with_field(vm: &mut Vm, class_desc: &str, field: &str, value: u32) -> u32 {
    let mut fields = dalvikvm::fast_hash::FastHashMap::default();
    fields.insert(field.to_string(), value);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: intern_class_name(class_desc),
        fields: fields.into(),
    })
}

fn call(vm: &mut Vm, class: &str, method: &str, shorty: &str, args: &[u32]) -> Result<Option<u64>, String> {
    invoke_native(vm, class, method, shorty, None, false, args)
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

// Minimal dex: Lremsec/Plain; extends Object, Lremsec/CloneablePlain;
// extends Object and implements Cloneable.
fn plain_dex() -> Vec<u8> {
    let strings = ["Lremsec/Plain;", "Ljava/lang/Object;", "Lremsec/CloneablePlain;", "Ljava/lang/Cloneable;"];
    let mut bytes = vec![0u8; 1024];
    bytes[0..8].copy_from_slice(b"dex\n035\0");
    put_u32(&mut bytes, 32, 1024);
    put_u32(&mut bytes, 36, 112);
    put_u32(&mut bytes, 40, 0x1234_5678);
    put_u32(&mut bytes, 56, strings.len() as u32);
    put_u32(&mut bytes, 60, 112);
    put_u32(&mut bytes, 64, strings.len() as u32);
    put_u32(&mut bytes, 68, 112 + 4 * strings.len() as u32);
    put_u32(&mut bytes, 96, 2);
    put_u32(&mut bytes, 100, 112 + 8 * strings.len() as u32);

    let mut data = 112 + 8 * strings.len() + 64;
    for (i, s) in strings.iter().enumerate() {
        put_u32(&mut bytes, 112 + 4 * i, data as u32);
        put_u32(&mut bytes, 112 + 4 * strings.len() + 4 * i, i as u32);
        bytes[data] = s.len() as u8;
        bytes[data + 1..data + 1 + s.len()].copy_from_slice(s.as_bytes());
        data += s.len() + 2;
    }

    let class_defs = 112 + 8 * strings.len();
    let interfaces = data;
    put_u32(&mut bytes, interfaces, 1);
    put_u16(&mut bytes, interfaces + 4, 3);
    put_u32(&mut bytes, class_defs, 0);
    put_u32(&mut bytes, class_defs + 4, 0x1);
    put_u32(&mut bytes, class_defs + 8, 1);
    put_u32(&mut bytes, class_defs + 16, u32::MAX);
    put_u32(&mut bytes, class_defs + 32, 2);
    put_u32(&mut bytes, class_defs + 36, 0x1);
    put_u32(&mut bytes, class_defs + 40, 1);
    put_u32(&mut bytes, class_defs + 44, interfaces as u32);
    put_u32(&mut bytes, class_defs + 48, u32::MAX);

    let checksum = dalvikvm::dex::adler32(&bytes[12..]);
    put_u32(&mut bytes, 8, checksum);
    bytes
}

#[test]
fn clone_rejects_non_cloneable_and_native_state() {
    let mut vm = Vm::new();
    vm.add_dex(std::sync::Arc::new(dalvikvm::dex::DexFile::parse(&plain_dex()).unwrap()));

    let text = vm.heap.alloc_string("hello");
    let err = call(&mut vm, "java/lang/Object", "clone", "L", &[text]).unwrap_err();
    assert!(err.contains("CloneNotSupportedException"), "{err}");

    for desc in ["Ljava/lang/Object;", "Ljava/lang/Integer;", "Ljava/lang/StringBuilder;", "Ljava/lang/ref/WeakReference;", "Ljava/math/BigInteger;", "Ljava/util/UUID;", "Ljava/net/Socket;", "Ljava/security/SecureRandom;", "Ljavax/crypto/Cipher;", "Ljava/lang/Thread;", "Lremsec/Plain;"] {
        let obj = instance(&mut vm, desc);
        let err = call(&mut vm, "java/lang/Object", "clone", "L", &[obj]).unwrap_err();
        assert!(err.contains("CloneNotSupportedException"), "{desc}: {err}");
    }

    // Native state must not duplicate even on an otherwise unknown class:
    // a socket handle, cipher key material, SecureRandom state, and a
    // zip native-resource id are ownership, not guest fields.
    for (desc, field) in [("Lcom/example/Fake;", "handle"), ("Lcom/example/Fake;", "socket_handle"), ("Lcom/example/Fake;", "key"), ("Lcom/example/Fake;", "iv"), ("Lcom/example/Fake;", "sr_state"), ("Lcom/example/Fake;", "native")] {
        let obj = instance_with_field(&mut vm, desc, field, 7);
        let err = call(&mut vm, "java/lang/Object", "clone", "L", &[obj]).unwrap_err();
        assert!(err.contains("CloneNotSupportedException"), "{field}: {err}");
    }

    // A native resource reached through Object.clone (forged reference)
    // must not duplicate; MessageDigest.clone is the legitimate path.
    let algo = vm.heap.alloc_string("SHA-256");
    let digest = invoke_native(&mut vm, "java/security/MessageDigest", "getInstance", "L", None, true, &[algo]).unwrap().unwrap() as u32;
    let err = call(&mut vm, "java/lang/Object", "clone", "L", &[digest]).unwrap_err();
    assert!(err.contains("CloneNotSupportedException"), "{err}");

    let class_obj = vm.get_or_create_class_object("Ljava/lang/String;");
    let err = call(&mut vm, "java/lang/Object", "clone", "L", &[class_obj]).unwrap_err();
    assert!(err.contains("CloneNotSupportedException"), "{err}");
}

#[test]
fn clone_allows_cloneable_array_and_dex_cloneable() {
    let mut vm = Vm::new();
    vm.add_dex(std::sync::Arc::new(dalvikvm::dex::DexFile::parse(&plain_dex()).unwrap()));

    let arr = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("I"),
        data: ArrayData::Int(vec![1, 2, 3]),
    });
    let cloned = call(&mut vm, "java/lang/Object", "clone", "L", &[arr]).unwrap().unwrap() as u32;
    assert_ne!(cloned, arr);
    if let Some(DalvikObject::Array { data: ArrayData::Int(v), .. }) = vm.heap.get_mut(cloned) {
        v[0] = 99;
    }
    match vm.heap.get(arr) {
        Some(DalvikObject::Array { data: ArrayData::Int(v), .. }) => assert_eq!(v, &vec![1, 2, 3]),
        _ => panic!("array gone"),
    }

    for desc in ["Ljava/util/ArrayList;", "Ljava/util/HashMap;", "Ljava/util/Date;", "Ljava/util/BitSet;", "Lremsec/CloneablePlain;"] {
        let obj = instance(&mut vm, desc);
        let cloned = call(&mut vm, "java/lang/Object", "clone", "L", &[obj]).unwrap().unwrap() as u32;
        assert_ne!(cloned, obj, "{desc}");
    }
}

fn for_name(vm: &mut Vm, name: &str) -> Result<Option<u64>, String> {
    let name_id = vm.heap.alloc_string(name);
    invoke_native(vm, "java/lang/Class", "forName", "L", None, true, &[name_id])
}

fn load_class(vm: &mut Vm, name: &str) -> Result<Option<u64>, String> {
    let loader = instance(vm, "Ljava/lang/ClassLoader;");
    let name_id = vm.heap.alloc_string(name);
    call(vm, "java/lang/ClassLoader", "loadClass", "LL", &[loader, name_id])
}

#[test]
fn for_name_and_load_class_fail_closed_on_unknown() {
    let mut vm = Vm::new();
    vm.add_dex(std::sync::Arc::new(dalvikvm::dex::DexFile::parse(&plain_dex()).unwrap()));

    for name in ["java.lang.String", "java.util.ArrayList", "java.lang.RuntimeException", "javax.crypto.Cipher", "java.security.MessageDigest", "remsec.Plain", "remsec.CloneablePlain"] {
        assert!(for_name(&mut vm, name).is_ok(), "forName {name}");
        assert!(load_class(&mut vm, name).is_ok(), "loadClass {name}");
    }

    for name in ["java.lang.NoSuchThingXYZ", "java.evil.Pwn", "javax.evil.Pwn", "android.os.Nope", "sun.misc.Unsafe", "com.example.Nope", "no.such.Clazz", "int", ""] {
        let err = for_name(&mut vm, name).unwrap_err();
        assert!(err.contains("ClassNotFoundException"), "forName {name}: {err}");
        let err = load_class(&mut vm, name).unwrap_err();
        assert!(err.contains("ClassNotFoundException"), "loadClass {name}: {err}");
    }

    // Array class names are valid for forName only with a real component.
    assert!(for_name(&mut vm, "[Ljava.lang.String;").is_ok());
    assert!(for_name(&mut vm, "[I").is_ok());
    assert!(for_name(&mut vm, "[[Ljava.util.ArrayList;").is_ok());
    for name in ["[Ljava.evil.Nope;", "[Lno.such.Clazz;", "[Q", "["] {
        let err = for_name(&mut vm, name).unwrap_err();
        assert!(err.contains("ClassNotFoundException"), "forName {name}: {err}");
    }
}

#[test]
fn intern_table_is_bounded_and_existing_entries_still_resolve() {
    let mut vm = Vm::new();
    let first_source = vm.heap.alloc_string("remsec-intern-first");
    let first = call(&mut vm, "java/lang/String", "intern", "L", &[first_source]).unwrap().unwrap() as u32;

    let mut failure = None;
    for i in 0..300_000 {
        let source = vm.heap.alloc_string(&format!("remsec-intern-{i}"));
        match call(&mut vm, "java/lang/String", "intern", "L", &[source]) {
            Ok(_) => {}
            Err(e) => {
                failure = Some(e);
                break;
            }
        }
    }

    let err = failure.expect("interning distinct strings forever must hit the bound");
    assert!(err.contains("OutOfMemoryError"), "{err}");

    let again_source = vm.heap.alloc_string("remsec-intern-first");
    let again = call(&mut vm, "java/lang/String", "intern", "L", &[again_source]).unwrap().unwrap() as u32;
    assert_eq!(again, first, "already-interned strings must still resolve at the bound");
}

fn bytes_obj(vm: &mut Vm, bytes: &[u8]) -> u32 {
    vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("B"),
        data: ArrayData::Byte(bytes.iter().map(|&b| b as i8).collect()),
    })
}

fn read_bytes(vm: &Vm, id: u32) -> Vec<u8> {
    match vm.heap.get(id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.iter().map(|&x| x as u8).collect(),
        _ => panic!("expected byte array"),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest_instance(vm: &mut Vm, algo: &str) -> u32 {
    let algo_id = vm.heap.alloc_string(algo);
    invoke_native(vm, "java/security/MessageDigest", "getInstance", "L", None, true, &[algo_id]).unwrap().unwrap() as u32
}

fn digest_update(vm: &mut Vm, digest: u32, bytes: &[u8]) {
    let arr = bytes_obj(vm, bytes);
    call(vm, "java/security/MessageDigest", "update", "VL", &[digest, arr]).unwrap();
}

fn digest_finish(vm: &mut Vm, digest: u32) -> Vec<u8> {
    let out = call(vm, "java/security/MessageDigest", "digest", "L", &[digest]).unwrap().unwrap() as u32;
    read_bytes(vm, out)
}

#[test]
fn message_digest_streams_with_bounded_state_and_known_vectors() {
    let vectors = [
        ("MD5", "900150983cd24fb0d6963f7d28e17f72"),
        ("SHA-1", "a9993e364706816aba3e25717850c26c9cd0d89d"),
        ("SHA-224", "23097d223405d822864222a477bda255b32aadbce4bda0b3f7e36c9da7"),
        ("SHA-256", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
        ("SHA-384", "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7"),
        ("SHA-512", "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"),
    ];

    let mut vm = Vm::new();
    for (algo, expected) in vectors {
        let digest = digest_instance(&mut vm, algo);
        for byte in b"abc" {
            digest_update(&mut vm, digest, &[*byte]);
        }
        assert_eq!(hex(&digest_finish(&mut vm, digest)), expected, "{algo} abc");

        // digest() resets: empty input next.
        let empty = digest_finish(&mut vm, digest);
        assert_eq!(empty.len(), expected.len() / 2, "{algo} empty length");
    }

    // One million 'a' bytes, fed in chunks: state stays bounded and the
    // result matches the FIPS vector, so input is not buffered whole.
    let digest = digest_instance(&mut vm, "SHA-256");
    let chunk = vec![b'a'; 65_536];
    let mut fed = 0usize;
    while fed < 1_000_000 {
        let take = chunk.len().min(1_000_000 - fed);
        digest_update(&mut vm, digest, &chunk[..take]);
        fed += take;
    }

    match vm.heap.get(digest) {
        Some(DalvikObject::Native(NativeResource::Hasher(_, state))) => {
            assert!(state.len() <= 256, "streaming state must stay bounded, got {} bytes after 1MB", state.len());
        }
        _ => panic!("expected native hasher"),
    }
    assert_eq!(hex(&digest_finish(&mut vm, digest)), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
}

#[test]
fn message_digest_clone_reset_and_bounds() {
    let mut vm = Vm::new();
    let digest = digest_instance(&mut vm, "SHA-256");
    digest_update(&mut vm, digest, b"ab");

    let cloned = call(&mut vm, "java/security/MessageDigest", "clone", "L", &[digest]).unwrap().unwrap() as u32;
    digest_update(&mut vm, cloned, b"c");
    digest_update(&mut vm, digest, b"d");
    assert_eq!(hex(&digest_finish(&mut vm, cloned)), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_ne!(hex(&digest_finish(&mut vm, digest)), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");

    // reset() discards partial input.
    digest_update(&mut vm, digest, b"garbage");
    call(&mut vm, "java/security/MessageDigest", "reset", "V", &[digest]).unwrap();
    digest_update(&mut vm, digest, b"abc");
    assert_eq!(hex(&digest_finish(&mut vm, digest)), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");

    // Out-of-range update slices throw instead of silently hashing less.
    let arr = bytes_obj(&mut vm, b"abc");
    let err = call(&mut vm, "java/security/MessageDigest", "update", "VLII", &[digest, arr, 2, 5]).unwrap_err();
    assert!(err.contains("IndexOutOfBoundsException"), "{err}");
    let err = call(&mut vm, "java/security/MessageDigest", "update", "VLII", &[digest, arr, u32::MAX, 1]).unwrap_err();
    assert!(err.contains("IndexOutOfBoundsException"), "{err}");

    // digest(out, off, len) with too little room throws DigestException
    // and must not consume the state silently.
    let out = bytes_obj(&mut vm, &[0u8; 8]);
    let err = call(&mut vm, "java/security/MessageDigest", "digest", "ILII", &[digest, out, 0, 8]).unwrap_err();
    assert!(err.contains("DigestException"), "{err}");
}
