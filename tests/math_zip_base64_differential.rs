use dalvikvm::native::invoke_native;
use dalvikvm::vm::{intern_class_name, ArrayData, DalvikObject, Vm};

// Differential pins: every expected value below is the JDK result for
// the same call, hardcoded from the Java specification and JDK
// behavior. No JDK is needed at test time and no fixture files are
// involved.

fn instance(vm: &mut Vm, class: &str) -> u32 {
    vm.heap.alloc(DalvikObject::Instance {
        class_name: intern_class_name(&format!("L{};", class)),
        fields: dalvikvm::fast_hash::FastHashMap::default().into(),
    })
}

fn call(vm: &mut Vm, class: &str, method: &str, shorty: &str, sig: Option<&str>, is_static: bool, args: &[u32]) -> Result<Option<u64>, String> {
    invoke_native(vm, class, method, shorty, sig, is_static, args)
}

fn call_val(vm: &mut Vm, class: &str, method: &str, shorty: &str, sig: Option<&str>, is_static: bool, args: &[u32]) -> u64 {
    call(vm, class, method, shorty, sig, is_static, args).unwrap().unwrap()
}

fn byte_array(vm: &mut Vm, bytes: &[u8]) -> u32 {
    vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("B"),
        data: ArrayData::Byte(bytes.iter().map(|b| *b as i8).collect()),
    })
}

fn read_bytes(vm: &Vm, id: u32) -> Vec<u8> {
    match vm.heap.get(id) {
        Some(DalvikObject::Array { data: ArrayData::Byte(bytes), .. }) => bytes.iter().map(|b| *b as u8).collect(),
        _ => panic!("expected byte array"),
    }
}

fn bigint(vm: &mut Vm, text: &str) -> u32 {
    let id = instance(vm, "java/math/BigInteger");
    let text_id = vm.heap.alloc_string(text);
    call(vm, "java/math/BigInteger", "<init>", "VL", Some("(Ljava/lang/String;)V"), false, &[id, text_id]).unwrap();
    id
}

fn bigint_string(vm: &mut Vm, id: u32) -> String {
    let out = call_val(vm, "java/math/BigInteger", "toString", "L", None, false, &[id]) as u32;
    vm.heap.get_string(out).unwrap().to_string()
}

fn bigdecimal(vm: &mut Vm, text: &str) -> u32 {
    let id = instance(vm, "java/math/BigDecimal");
    let text_id = vm.heap.alloc_string(text);
    call(vm, "java/math/BigDecimal", "<init>", "VL", Some("(Ljava/lang/String;)V"), false, &[id, text_id]).unwrap();
    id
}

fn bigdecimal_string(vm: &mut Vm, id: u32) -> String {
    let out = call_val(vm, "java/math/BigDecimal", "toString", "L", None, false, &[id]) as u32;
    vm.heap.get_string(out).unwrap().to_string()
}

fn wide(value: i64) -> [u32; 2] {
    [value as u32, (value >> 32) as u32]
}

#[test]
fn zip_entry_time_defaults_to_minus_one_and_round_trips() {
    let mut vm = Vm::new();
    let entry = instance(&mut vm, "java/util/zip/ZipEntry");
    let name = vm.heap.alloc_string("a.txt");
    call(&mut vm, "java/util/zip/ZipEntry", "<init>", "VL", None, false, &[entry, name]).unwrap();

    // JDK: a fresh ZipEntry has no modification time, getTime is -1.
    let time = call_val(&mut vm, "java/util/zip/ZipEntry", "getTime", "J", None, false, &[entry]);
    assert_eq!(time as i64, -1);

    // 2023-11-14T22:13:20Z in epoch millis, stored verbatim.
    let stamp = 1_700_000_000_000i64;
    let args = [entry, wide(stamp)[0], wide(stamp)[1]];
    call(&mut vm, "java/util/zip/ZipEntry", "setTime", "VJ", None, false, &args).unwrap();
    let time = call_val(&mut vm, "java/util/zip/ZipEntry", "getTime", "J", None, false, &[entry]);
    assert_eq!(time as i64, stamp);

    // Pre-epoch values round-trip too; DOS clamping only happens when
    // an entry is written to an archive.
    let args = [entry, wide(-1)[0], wide(-1)[1]];
    call(&mut vm, "java/util/zip/ZipEntry", "setTime", "VJ", None, false, &args).unwrap();
    let time = call_val(&mut vm, "java/util/zip/ZipEntry", "getTime", "J", None, false, &[entry]);
    assert_eq!(time as i64, -1);
}

#[test]
fn zip_entry_stored_fields_match_jdk_defaults_and_validation() {
    let mut vm = Vm::new();
    let entry = instance(&mut vm, "java/util/zip/ZipEntry");
    let name = vm.heap.alloc_string("dir/");
    call(&mut vm, "java/util/zip/ZipEntry", "<init>", "VL", None, false, &[entry, name]).unwrap();

    // JDK defaults: method -1, crc -1, size -1, compressedSize -1,
    // comment null, extra null.
    assert_eq!(call_val(&mut vm, "java/util/zip/ZipEntry", "getMethod", "I", None, false, &[entry]) as i32, -1);
    assert_eq!(call_val(&mut vm, "java/util/zip/ZipEntry", "getCrc", "J", None, false, &[entry]) as i64, -1);
    assert_eq!(call_val(&mut vm, "java/util/zip/ZipEntry", "getSize", "J", None, false, &[entry]) as i64, -1);
    assert_eq!(call_val(&mut vm, "java/util/zip/ZipEntry", "getCompressedSize", "J", None, false, &[entry]) as i64, -1);
    assert_eq!(call_val(&mut vm, "java/util/zip/ZipEntry", "getComment", "L", None, false, &[entry]), 0);
    assert_eq!(call_val(&mut vm, "java/util/zip/ZipEntry", "getExtra", "L", None, false, &[entry]), 0);

    // STORED is 0, DEFLATED is 8, anything else is rejected.
    call(&mut vm, "java/util/zip/ZipEntry", "setMethod", "VI", None, false, &[entry, 8]).unwrap();
    assert_eq!(call_val(&mut vm, "java/util/zip/ZipEntry", "getMethod", "I", None, false, &[entry]), 8);
    let err = call(&mut vm, "java/util/zip/ZipEntry", "setMethod", "VI", None, false, &[entry, 9]).unwrap_err();
    assert!(err.starts_with("java.lang.IllegalArgumentException"), "{}", err);

    // CRC of "123456789" is the standard check value 0xCBF43926.
    let crc = 0xcbf4_3926i64;
    let args = [entry, wide(crc)[0], wide(crc)[1]];
    call(&mut vm, "java/util/zip/ZipEntry", "setCrc", "VJ", None, false, &args).unwrap();
    assert_eq!(call_val(&mut vm, "java/util/zip/ZipEntry", "getCrc", "J", None, false, &[entry]) as i64, crc);
    let args = [entry, wide(-5)[0], wide(-5)[1]];
    let err = call(&mut vm, "java/util/zip/ZipEntry", "setCrc", "VJ", None, false, &args).unwrap_err();
    assert!(err.starts_with("java.lang.IllegalArgumentException"), "{}", err);

    let args = [entry, wide(12345)[0], wide(12345)[1]];
    call(&mut vm, "java/util/zip/ZipEntry", "setSize", "VJ", None, false, &args).unwrap();
    assert_eq!(call_val(&mut vm, "java/util/zip/ZipEntry", "getSize", "J", None, false, &[entry]), 12345);
    let args = [entry, wide(-1)[0], wide(-1)[1]];
    let err = call(&mut vm, "java/util/zip/ZipEntry", "setSize", "VJ", None, false, &args).unwrap_err();
    assert!(err.starts_with("java.lang.IllegalArgumentException"), "{}", err);

    // Null name is a NullPointerException in the JDK constructor.
    let bad = instance(&mut vm, "java/util/zip/ZipEntry");
    let err = call(&mut vm, "java/util/zip/ZipEntry", "<init>", "VL", None, false, &[bad, 0]).unwrap_err();
    assert!(err.starts_with("java.lang.NullPointerException"), "{}", err);
}

#[test]
fn base64_rfc4648_vectors_and_alphabets() {
    let mut vm = Vm::new();
    let encoder = call_val(&mut vm, "java/util/Base64", "getEncoder", "L", None, true, &[]) as u32;
    let decoder = call_val(&mut vm, "java/util/Base64", "getDecoder", "L", None, true, &[]) as u32;

    // RFC 4648 section 10 test vectors.
    let vectors: [(&[u8], &str); 7] = [
        (b"", ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
        (b"foob", "Zm9vYg=="),
        (b"fooba", "Zm9vYmE="),
        (b"foobar", "Zm9vYmFy"),
    ];
    for (raw, encoded) in vectors {
        let input = byte_array(&mut vm, raw);
        let out = call_val(&mut vm, "java/util/Base64$Encoder", "encodeToString", "LL", None, false, &[encoder, input]) as u32;
        assert_eq!(vm.heap.get_string(out).unwrap(), encoded);

        let text = vm.heap.alloc_string(encoded);
        let back = call_val(&mut vm, "java/util/Base64$Decoder", "decode", "LL", None, false, &[decoder, text]) as u32;
        assert_eq!(read_bytes(&vm, back), raw);
    }

    // URL-safe alphabet differs at values 62 and 63: 0xFB 0xFF is
    // "+/8=" in basic and "-_8=" in URL-safe.
    let url_encoder = call_val(&mut vm, "java/util/Base64", "getUrlEncoder", "L", None, true, &[]) as u32;
    let input = byte_array(&mut vm, &[0xfb, 0xff]);
    let out = call_val(&mut vm, "java/util/Base64$Encoder", "encodeToString", "LL", None, false, &[encoder, input]) as u32;
    assert_eq!(vm.heap.get_string(out).unwrap(), "+/8=");
    let out = call_val(&mut vm, "java/util/Base64$Encoder", "encodeToString", "LL", None, false, &[url_encoder, input]) as u32;
    assert_eq!(vm.heap.get_string(out).unwrap(), "-_8=");

    // withoutPadding drops the pad characters.
    let no_pad = call_val(&mut vm, "java/util/Base64$Encoder", "withoutPadding", "L", None, false, &[encoder]) as u32;
    let input = byte_array(&mut vm, b"f");
    let out = call_val(&mut vm, "java/util/Base64$Encoder", "encodeToString", "LL", None, false, &[no_pad, input]) as u32;
    assert_eq!(vm.heap.get_string(out).unwrap(), "Zg");

    // The basic decoder rejects whitespace and URL-safe characters.
    for bad in ["Zm9v Yg==", "-_8=", "Zg==\n"] {
        let text = vm.heap.alloc_string(bad);
        let err = call(&mut vm, "java/util/Base64$Decoder", "decode", "LL", None, false, &[decoder, text]).unwrap_err();
        assert!(err.starts_with("java.lang.IllegalArgumentException"), "{}: {}", bad, err);
    }

    // Null input is a NullPointerException, not an empty result.
    let err = call(&mut vm, "java/util/Base64$Encoder", "encodeToString", "LL", None, false, &[encoder, 0]).unwrap_err();
    assert!(err.starts_with("java.lang.NullPointerException"), "{}", err);
}

#[test]
fn base64_mime_encoder_line_length_separator_and_dest_overload() {
    let mut vm = Vm::new();

    // JDK default MIME: lines of at most 76 chars, CRLF separated, no
    // trailing separator. 60 zero bytes encode to 80 'A' characters.
    let mime = call_val(&mut vm, "java/util/Base64", "getMimeEncoder", "L", Some("()Ljava/util/Base64$Encoder;"), true, &[]) as u32;
    let input = byte_array(&mut vm, &[0u8; 60]);
    let out = call_val(&mut vm, "java/util/Base64$Encoder", "encodeToString", "LL", None, false, &[mime, input]) as u32;
    let expected = format!("{}\r\n{}", "A".repeat(76), "A".repeat(4));
    assert_eq!(vm.heap.get_string(out).unwrap(), expected);

    // getMimeEncoder(8, "\n"): line length 8, LF separator.
    let separator = byte_array(&mut vm, b"\n");
    let custom = call_val(
        &mut vm,
        "java/util/Base64",
        "getMimeEncoder",
        "LIL",
        Some("(I[B)Ljava/util/Base64$Encoder;"),
        true,
        &[8, separator],
    ) as u32;
    let input = byte_array(&mut vm, b"foobarfoobar");
    let out = call_val(&mut vm, "java/util/Base64$Encoder", "encodeToString", "LL", None, false, &[custom, input]) as u32;
    assert_eq!(vm.heap.get_string(out).unwrap(), "Zm9vYmFy\nZm9vYmFy");

    // A separator from the base64 alphabet is rejected by the JDK.
    let bad_separator = byte_array(&mut vm, b"A");
    let err = call(
        &mut vm,
        "java/util/Base64",
        "getMimeEncoder",
        "LIL",
        Some("(I[B)Ljava/util/Base64$Encoder;"),
        true,
        &[8, bad_separator],
    )
    .unwrap_err();
    assert!(err.starts_with("java.lang.IllegalArgumentException"), "{}", err);

    // encode(byte[], byte[]) writes into the destination and returns
    // the number of bytes written; a short destination is rejected.
    let encoder = call_val(&mut vm, "java/util/Base64", "getEncoder", "L", None, true, &[]) as u32;
    let input = byte_array(&mut vm, b"foobar");
    let dest = byte_array(&mut vm, &[0u8; 16]);
    let written = call_val(
        &mut vm,
        "java/util/Base64$Encoder",
        "encode",
        "ILL",
        Some("([B[B)I"),
        false,
        &[encoder, input, dest],
    );
    assert_eq!(written, 8);
    assert_eq!(&read_bytes(&vm, dest)[..8], b"Zm9vYmFy");

    let short_dest = byte_array(&mut vm, &[0u8; 4]);
    let err = call(
        &mut vm,
        "java/util/Base64$Encoder",
        "encode",
        "ILL",
        Some("([B[B)I"),
        false,
        &[encoder, input, short_dest],
    )
    .unwrap_err();
    assert!(err.starts_with("java.lang.IllegalArgumentException"), "{}", err);
}

#[test]
fn bigint_jdk_differential_values() {
    let mut vm = Vm::new();

    // 2^100, a standard JDK-documented magnitude.
    let two = bigint(&mut vm, "2");
    let pow = call_val(&mut vm, "java/math/BigInteger", "pow", "LI", None, false, &[two, 100]) as u32;
    assert_eq!(bigint_string(&mut vm, pow), "1267650600228229401496703205376");

    // gcd is always non-negative; gcd(0, 0) is 0.
    let a = bigint(&mut vm, "-1071");
    let b = bigint(&mut vm, "462");
    let gcd = call_val(&mut vm, "java/math/BigInteger", "gcd", "LL", None, false, &[a, b]) as u32;
    assert_eq!(bigint_string(&mut vm, gcd), "21");
    let zero = bigint(&mut vm, "0");
    let gcd = call_val(&mut vm, "java/math/BigInteger", "gcd", "LL", None, false, &[zero, zero]) as u32;
    assert_eq!(bigint_string(&mut vm, gcd), "0");

    // mod always returns a non-negative result for a positive modulus;
    // remainder keeps the dividend sign.
    let neg = bigint(&mut vm, "-7");
    let three = bigint(&mut vm, "3");
    let modulo = call_val(&mut vm, "java/math/BigInteger", "mod", "LL", None, false, &[neg, three]) as u32;
    assert_eq!(bigint_string(&mut vm, modulo), "2");
    let remainder = call_val(&mut vm, "java/math/BigInteger", "remainder", "LL", None, false, &[neg, three]) as u32;
    assert_eq!(bigint_string(&mut vm, remainder), "-1");

    // 3^-1 mod 11 is 4; 4^13 mod 497 is 445 (JDK docs example shape).
    let eleven = bigint(&mut vm, "11");
    let inv = call_val(&mut vm, "java/math/BigInteger", "modInverse", "LL", None, false, &[three, eleven]) as u32;
    assert_eq!(bigint_string(&mut vm, inv), "4");
    let base = bigint(&mut vm, "4");
    let exp = bigint(&mut vm, "13");
    let modulus = bigint(&mut vm, "497");
    let mod_pow = call_val(&mut vm, "java/math/BigInteger", "modPow", "LLL", None, false, &[base, exp, modulus]) as u32;
    assert_eq!(bigint_string(&mut vm, mod_pow), "445");

    // Negative shift counts reverse direction; i32::MIN must not
    // panic. 1 shifted right by 2^31 is 0, -1 stays -1, and shifting
    // left by 2^31 overflows the supported range.
    let one = bigint(&mut vm, "1");
    let shifted = call_val(&mut vm, "java/math/BigInteger", "shiftLeft", "LI", None, false, &[one, i32::MIN as u32]) as u32;
    assert_eq!(bigint_string(&mut vm, shifted), "0");
    let minus_one = bigint(&mut vm, "-1");
    let shifted = call_val(&mut vm, "java/math/BigInteger", "shiftRight", "LI", None, false, &[minus_one, i32::MAX as u32]) as u32;
    assert_eq!(bigint_string(&mut vm, shifted), "-1");
    let err = call(&mut vm, "java/math/BigInteger", "shiftRight", "LI", None, false, &[one, i32::MIN as u32]).unwrap_err();
    assert!(err.starts_with("java.lang.ArithmeticException"), "{}", err);
}

#[test]
fn bigdecimal_jdk_differential_values() {
    let mut vm = Vm::new();

    // Preferred scale of a quotient is dividend scale minus divisor
    // scale: 1.00 / 2 is 0.50, not 0.5.
    let a = bigdecimal(&mut vm, "1.00");
    let b = bigdecimal(&mut vm, "2");
    let q = call_val(&mut vm, "java/math/BigDecimal", "divide", "LL", Some("(Ljava/math/BigDecimal;)Ljava/math/BigDecimal;"), false, &[a, b]) as u32;
    assert_eq!(bigdecimal_string(&mut vm, q), "0.50");

    // Non-terminating exact divide throws ArithmeticException.
    let one = bigdecimal(&mut vm, "1");
    let three = bigdecimal(&mut vm, "3");
    let err = call(&mut vm, "java/math/BigDecimal", "divide", "LL", Some("(Ljava/math/BigDecimal;)Ljava/math/BigDecimal;"), false, &[one, three]).unwrap_err();
    assert!(err.starts_with("java.lang.ArithmeticException"), "{}", err);

    // setScale without a rounding mode is UNNECESSARY: 2.5 to scale 0
    // throws, 2.0 to scale 0 is exactly 2.
    let two_five = bigdecimal(&mut vm, "2.5");
    let err = call(&mut vm, "java/math/BigDecimal", "setScale", "LI", Some("(I)Ljava/math/BigDecimal;"), false, &[two_five, 0]).unwrap_err();
    assert!(err.starts_with("java.lang.ArithmeticException"), "{}", err);
    let two_zero = bigdecimal(&mut vm, "2.0");
    let scaled = call_val(&mut vm, "java/math/BigDecimal", "setScale", "LI", Some("(I)Ljava/math/BigDecimal;"), false, &[two_zero, 0]) as u32;
    assert_eq!(bigdecimal_string(&mut vm, scaled), "2");

    // Scale of a product is the sum of scales: 1.20 * 3.0 is 3.600.
    let a = bigdecimal(&mut vm, "1.20");
    let b = bigdecimal(&mut vm, "3.0");
    let product = call_val(&mut vm, "java/math/BigDecimal", "multiply", "LL", None, false, &[a, b]) as u32;
    assert_eq!(bigdecimal_string(&mut vm, product), "3.600");

    // equals is scale-sensitive, compareTo is not.
    let a = bigdecimal(&mut vm, "2.0");
    let b = bigdecimal(&mut vm, "2.00");
    assert_eq!(call_val(&mut vm, "java/math/BigDecimal", "equals", "ZL", None, false, &[a, b]), 0);
    assert_eq!(call_val(&mut vm, "java/math/BigDecimal", "compareTo", "IL", None, false, &[a, b]) as i32, 0);
}
