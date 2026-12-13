use dalvikvm::native::invoke_native;
use dalvikvm::vm::{ArrayData, DalvikObject, Vm};

fn instance(vm: &mut Vm, class_name: &str) -> u32 {
    vm.heap.alloc(DalvikObject::Instance {
        class_name: dalvikvm::vm::intern_class_name(class_name),
        fields: dalvikvm::fast_hash::FastHashMap::default().into(),
    })
}

fn byte_array(vm: &mut Vm, bytes: &[u8]) -> u32 {
    vm.heap.alloc(DalvikObject::Array {
        element_type: dalvikvm::vm::intern_class_name("B"),
        data: ArrayData::Byte(bytes.iter().map(|&b| b as i8).collect()),
    })
}

#[test]
fn riosec_zip_set_input_and_checksum_bounds() {
    let mut vm = Vm::new();
    let inflater = instance(&mut vm, "Ljava/util/zip/Inflater;");
    invoke_native(&mut vm, "java/util/zip/Inflater", "<init>", "V", None, false, &[inflater]).unwrap();

    let data = byte_array(&mut vm, b"abc");
    let bad = invoke_native(&mut vm, "java/util/zip/Inflater", "setInput", "V[BII", None, false, &[inflater, data, 1000000, 1000000]);
    assert!(bad.unwrap_err().contains("IndexOutOfBoundsException"));

    let deflater = instance(&mut vm, "Ljava/util/zip/Deflater;");
    invoke_native(&mut vm, "java/util/zip/Deflater", "<init>", "V", None, false, &[deflater]).unwrap();

    let bad = invoke_native(&mut vm, "java/util/zip/Deflater", "setInput", "V[BII", None, false, &[deflater, data, 0, u32::MAX]);
    assert!(bad.is_err());

    let crc = instance(&mut vm, "Ljava/util/zip/CRC32;");
    invoke_native(&mut vm, "java/util/zip/CRC32", "<init>", "V", None, false, &[crc]).unwrap();

    let bad = invoke_native(&mut vm, "java/util/zip/CRC32", "update", "V[BII", None, false, &[crc, data, 2, 99]);
    assert!(bad.is_err());
}

#[test]
fn riosec_zipfile_missing_and_close() {
    let mut vm = Vm::new();
    let zip = instance(&mut vm, "Ljava/util/zip/ZipFile;");
    let missing = vm.heap.alloc_string("/nonexistent-riosec.zip");

    let res = invoke_native(&mut vm, "java/util/zip/ZipFile", "<init>", "VL", None, false, &[zip, missing]);
    assert!(res.unwrap_err().contains("FileNotFoundException"));
}

#[test]
fn riosec_arrays_copy_of_range_bounds() {
    let mut vm = Vm::new();
    let arr = byte_array(&mut vm, b"abc");

    let bad_from = invoke_native(&mut vm, "java/util/Arrays", "copyOfRange", "[B[BII", None, true, &[arr, u32::MAX, 1]);
    assert!(bad_from.is_err());

    let bad_len = invoke_native(&mut vm, "java/util/Arrays", "copyOfRange", "[B[BII", None, true, &[arr, 0, i32::MAX as u32]);
    assert!(bad_len.unwrap_err().contains("OutOfMemoryError"));

    let ok = invoke_native(&mut vm, "java/util/Arrays", "copyOfRange", "[B[BII", None, true, &[arr, 1, 3]).unwrap().unwrap();
    assert!(ok != 0);
}

#[test]
fn riosec_base64_invalid_decode() {
    let mut vm = Vm::new();
    let decoder = invoke_native(&mut vm, "java/util/Base64", "getDecoder", "L", None, true, &[]).unwrap().unwrap() as u32;
    let bad = vm.heap.alloc_string("!!!not-base64!!!");

    let res = invoke_native(&mut vm, "java/util/Base64$Decoder", "decode", "[BL", None, false, &[decoder, bad]);
    assert!(res.unwrap_err().contains("IllegalArgumentException"));
}

#[test]
fn riosec_util_negative_sizes_and_bitset() {
    let mut vm = Vm::new();
    let arr = byte_array(&mut vm, b"abc");

    let bad_copy = invoke_native(&mut vm, "java/util/Arrays", "copyOf", "[B[BI", None, true, &[arr, u32::MAX]);
    assert!(bad_copy.unwrap_err().contains("NegativeArraySizeException"));

    let obj = vm.heap.alloc_string("x");
    let bad_copies = invoke_native(&mut vm, "java/util/Collections", "nCopies", "LIL", None, true, &[u32::MAX, obj]);
    assert!(bad_copies.is_err());

    let bitset = instance(&mut vm, "Ljava/util/BitSet;");
    invoke_native(&mut vm, "java/util/BitSet", "<init>", "V", None, false, &[bitset]).unwrap();

    let bad_set = invoke_native(&mut vm, "java/util/BitSet", "set", "VI", None, false, &[bitset, u32::MAX]);
    assert!(bad_set.is_err());

    let tz_name = vm.heap.alloc_string("GMT+12é");
    let tz = invoke_native(&mut vm, "java/util/TimeZone", "getTimeZone", "LL", None, true, &[tz_name]);
    assert!(tz.is_ok());
}
