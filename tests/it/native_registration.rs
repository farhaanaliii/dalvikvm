use dalvikvm::native::bodies::registered_body;
use dalvikvm::native::{invoke_native, is_native_class, is_native_override_class, resolve_native_body};
use dalvikvm::vm::{intern_class_name, ArrayData, DalvikObject, Vm};

// Registration resolves a declaring identity to one body once, at
// target resolution. These tests pin that selection: an implemented
// native whose identity resolves to the unimplemented body looks
// exactly like an unimplemented one.

fn instance(vm: &mut Vm, class: &str) -> u32 {
    vm.heap.alloc(DalvikObject::Instance {
        class_name: intern_class_name(&format!("L{};", class)),
        fields: dalvikvm::hash::InternalMap::default().into(),
    })
}

fn call(vm: &mut Vm, class: &str, method: &str, shorty: &str, is_static: bool, args: &[u32]) -> Result<Option<u64>, String> {
    invoke_native(vm, class, method, shorty, None, is_static, args)
}

fn call_val(vm: &mut Vm, class: &str, method: &str, shorty: &str, is_static: bool, args: &[u32]) -> u64 {
    call(vm, class, method, shorty, is_static, args).unwrap().unwrap()
}

fn call_string(vm: &mut Vm, class: &str, method: &str, is_static: bool, args: &[u32]) -> String {
    let id = call_val(vm, class, method, "L", is_static, args) as u32;
    vm.heap.get_string(id).unwrap().to_string()
}

fn body_id(class: &str) -> usize {
    resolve_native_body(class, "noSuchMethod", None, false) as usize
}

#[test]
fn package_bodies_are_distinct() {
    let representatives = [
        "java/lang/Object",
        "java/util/HashMap",
        "java/io/InputStream",
        "java/nio/ByteBuffer",
        "java/security/MessageDigest",
        "java/net/Socket",
        "java/text/Format",
        "java/math/BigInteger",
    ];

    let mut bodies: Vec<usize> = representatives.iter().map(|class| body_id(class)).collect();
    bodies.sort_unstable();
    bodies.dedup();
    assert_eq!(bodies.len(), representatives.len(), "each package needs its own body");
    assert_ne!(body_id("java/lang/Object"), body_id("com/example/Main"));
}

#[test]
fn lang_package_bodies() {
    for class in ["java/lang/reflect/Array", "java/lang/reflect/Method", "java/lang/reflect/Field"] {
        assert_eq!(body_id(class), body_id("java/lang/reflect/Array"), "{}", class);
    }

    for class in ["java/lang/String", "java/lang/StringBuilder", "java/lang/StringBuffer", "java/lang/AbstractStringBuilder"] {
        assert_eq!(body_id(class), body_id("java/lang/String"), "{}", class);
    }

    for class in ["java/lang/Boolean", "java/lang/Byte", "java/lang/Character", "java/lang/Double", "java/lang/Float", "java/lang/Integer", "java/lang/Long", "java/lang/Short"] {
        assert_eq!(body_id(class), body_id("java/lang/Integer"), "{}", class);
    }

    for class in ["java/lang/Object", "java/lang/Class", "java/lang/Math", "java/lang/System", "java/lang/Iterable", "java/lang/Void", "java/lang/Number"] {
        assert_eq!(body_id(class), body_id("java/lang/Object"), "{}", class);
    }
}

#[test]
fn util_package_bodies() {
    for class in ["java/util/Base64", "java/util/Base64$Encoder", "java/util/Base64$Decoder", "java/util/StringTokenizer", "java/util/logging/Logger"] {
        assert_eq!(body_id(class), body_id("java/util/Base64"), "{}", class);
    }

    assert_eq!(body_id("java/util/zip/CRC32"), body_id("java/util/zip/ZipFile"));
    assert_eq!(body_id("java/util/jar/JarFile"), body_id("java/util/HashMap"));

    for class in ["java/util/concurrent/CountDownLatch", "java/util/concurrent/atomic/AtomicInteger", "java/util/concurrent/locks/ReentrantLock"] {
        assert_eq!(body_id(class), body_id("java/util/concurrent/CountDownLatch"), "{}", class);
    }

    // These are implemented in the main util match, not concurrent.rs.
    for class in ["java/util/concurrent/ConcurrentHashMap", "java/util/concurrent/ConcurrentLinkedQueue", "java/util/concurrent/ConcurrentSkipListSet", "java/util/concurrent/ConcurrentSkipListMap"] {
        assert_eq!(body_id(class), body_id("java/util/HashMap"), "{}", class);
    }

    for class in ["java/util/HashMap", "java/util/ArrayList", "java/util/Collections", "android/util/Log", "android/os/Build"] {
        assert_eq!(body_id(class), body_id("java/util/HashMap"), "{}", class);
    }
}

#[test]
fn io_package_bodies() {
    for class in ["java/io/File", "java/io/FileInputStream", "java/io/FileOutputStream", "java/io/RandomAccessFile"] {
        assert_eq!(body_id(class), body_id("java/io/File"), "{}", class);
    }

    for class in ["java/io/InputStream", "java/io/ByteArrayOutputStream", "java/io/PrintStream"] {
        assert_eq!(body_id(class), body_id("java/io/InputStream"), "{}", class);
    }

    assert_eq!(body_id("javax/crypto/Cipher"), body_id("java/security/MessageDigest"));
    assert_eq!(body_id("javax/security/auth/x500/X500Principal"), body_id("java/security/MessageDigest"));
    assert_eq!(body_id("sun/net/www/protocol/http/HttpURLConnection"), body_id("java/net/Socket"));
    assert_eq!(body_id("java/text/SimpleDateFormat"), body_id("java/text/Format"));
    assert_eq!(body_id("java/math/MathContext"), body_id("java/math/BigInteger"));
}

#[test]
fn package_prefix_boundaries() {
    // Sibling packages sharing a prefix stem must not be captured.
    let unimplemented = body_id("com/example/Main");
    for class in ["java/langx/Foo", "java/utilx/Foo", "java/iox/Foo", "java/niox/Foo", "java/netx/Foo", "java/textx/Foo", "java/mathx/Foo", "java/securityx/Foo", "", "java/", "java", "kotlin/Unit"] {
        assert_eq!(body_id(class), unimplemented, "{:?}", class);
    }

    // nio and net share the first letter after java/; keep them apart.
    assert_ne!(body_id("java/nio/ByteBuffer"), body_id("java/net/URL"));
}

#[test]
fn native_class_table_matches_registration() {
    for class in ["java/lang/Object", "java/util/HashMap", "java/io/File", "java/nio/ByteBuffer", "java/security/Provider", "java/net/URL", "java/math/BigDecimal", "java/time/LocalDate", "java/sql/Date", "javax/crypto/Cipher", "android/util/Log", "sun/net/www/protocol/http/HttpURLConnection"] {
        assert!(is_native_class(class), "{}", class);
        assert_ne!(body_id(class), body_id("com/example/Main"), "{}", class);
    }

    assert!(!is_native_class("java/text/SimpleDateFormat"));
    assert_eq!(body_id("java/text/SimpleDateFormat"), body_id("java/text/Format"));

    // Known gap, pinned honestly: these prefixes count as native
    // classes but resolve to the unimplemented body, so any native
    // added under them is unreachable until registration grows.
    for class in ["java/sql/DriverManager", "com/sun/management/OperatingSystemMXBean"] {
        assert!(is_native_class(class), "{}", class);
        assert_eq!(body_id(class), body_id("com/example/Main"), "{} is native but unregistered", class);
    }

    assert!(is_native_class("sun/misc/Unsafe"));
    assert_ne!(body_id("sun/misc/Unsafe"), body_id("com/example/Main"));

    assert!(!is_native_class("com/example/Main"));
}

#[test]
fn native_override_table_is_registered() {
    let overrides = [
        "java/lang/StringBuffer",
        "java/text/DateFormat",
        "java/text/SimpleDateFormat",
        "java/text/NumberFormat",
        "java/text/DecimalFormat",
        "java/text/DecimalFormatSymbols",
        "java/text/DateFormatSymbols",
        "java/text/Format",
        "java/text/MessageFormat",
        "java/text/ChoiceFormat",
        "java/text/FieldPosition",
        "java/text/ParsePosition",
    ];

    for class in overrides {
        assert!(is_native_override_class(class), "{}", class);
        assert_ne!(body_id(class), body_id("com/example/Main"), "{} override has no body", class);
    }

    assert_eq!(body_id("java/lang/StringBuffer"), body_id("java/lang/String"));
    assert!(!is_native_override_class("java/text/Normalizer"));
    assert!(!is_native_override_class("java/lang/StringBuilder"));
}

#[test]
fn registered_bodies_are_sig_gated() {
    let entries = [
        ("java/lang/Math", "max", Some("(II)I"), true),
        ("java/lang/String", "length", Some("()I"), false),
        ("java/lang/StringBuilder", "append", Some("(Ljava/lang/String;)Ljava/lang/StringBuilder;"), false),
        ("java/lang/System", "arraycopy", Some("(Ljava/lang/Object;ILjava/lang/Object;II)V"), true),
        ("java/lang/Object", "hashCode", Some("()I"), false),
        ("java/util/Collections", "emptyList", Some("()Ljava/util/List;"), true),
        ("java/util/Objects", "requireNonNull", Some("(Ljava/lang/Object;)Ljava/lang/Object;"), true),
    ];

    for (class, method, sig, is_static) in entries {
        assert!(registered_body(class, method, sig, Some(is_static)).is_some(), "{}.{} registered body missing", class, method);
        assert_ne!(body_id(class), body_id("com/example/Main"), "{}.{} class unregistered", class, method);
    }

    // Wrong signature must not select the int overload, and forged
    // static-ness must not select a body either.
    assert!(registered_body("java/lang/Math", "max", Some("(Ljava/lang/Object;)I"), Some(true)).is_none());
    assert!(registered_body("java/lang/Math", "max", Some("(II)I"), Some(false)).is_none());
    assert!(registered_body("java/lang/String", "length", Some("()I"), Some(true)).is_none());
    assert!(registered_body("java/lang/Math", "noSuchMethod", None, None).is_none());
    assert!(registered_body("com/example/Main", "max", Some("(II)I"), Some(true)).is_none());

    // Sig-None is the internal contract: unambiguous util identities
    // resolve to their one body, overload-ambiguous ones do not.
    assert!(registered_body("java/util/ArrayList", "size", None, Some(false)).is_some());
    assert!(registered_body("java/util/Iterator", "hasNext", None, Some(false)).is_some());
    assert!(registered_body("java/util/HashMap", "put", None, Some(false)).is_some());
    assert!(registered_body("java/util/ArrayList", "add", None, Some(false)).is_none());
    assert!(registered_body("java/util/LinkedList", "remove", None, Some(false)).is_none());
    assert!(registered_body("java/util/BitSet", "set", None, Some(false)).is_none());
    assert!(registered_body("java/util/Objects", "requireNonNull", None, Some(true)).is_none());
    assert!(registered_body("java/util/HashMap", "<init>", None, Some(false)).is_none());
}

#[test]
fn lang_bodies_are_reachable() {
    let mut vm = Vm::new();

    // lang body: Math.max
    assert_eq!(call_val(&mut vm, "java/lang/Math", "max", "III", true, &[3, 7]), 7);

    // reflect body: Array.getLength
    let arr = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(vec![0, 0, 0]),
    });
    assert_eq!(call_val(&mut vm, "java/lang/reflect/Array", "getLength", "I", true, &[arr]), 3);

    // string body: String.length, descriptor form cleans to the same identity
    let s = vm.heap.alloc_string("hello");
    assert_eq!(call_val(&mut vm, "java/lang/String", "length", "I", false, &[s]), 5);
    assert_eq!(call_val(&mut vm, "Ljava/lang/String;", "length", "I", false, &[s]), 5);

    // primitives body: Integer.parseInt
    let digits = vm.heap.alloc_string("42");
    assert_eq!(call_val(&mut vm, "java/lang/Integer", "parseInt", "I", true, &[digits]), 42);
}

#[test]
fn util_handlers_are_reachable() {
    let mut vm = Vm::new();

    // util sub 0: UUID.fromString/toString round trip
    let text = vm.heap.alloc_string("123e4567-e89b-12d3-a456-426614174000");
    let uuid = call_val(&mut vm, "java/util/UUID", "fromString", "L", true, &[text]) as u32;
    assert_ne!(uuid, 0);
    assert_eq!(call_string(&mut vm, "java/util/UUID", "toString", false, &[uuid]), "123e4567-e89b-12d3-a456-426614174000");

    // util sub 1: StringTokenizer.countTokens
    let tokenizer = instance(&mut vm, "java/util/StringTokenizer");
    let words = vm.heap.alloc_string("a b c");
    call(&mut vm, "java/util/StringTokenizer", "<init>", "V", false, &[tokenizer, words]).unwrap();
    assert_eq!(call_val(&mut vm, "java/util/StringTokenizer", "countTokens", "I", false, &[tokenizer]), 3);

    // util sub 2: CRC32 update/getValue, CRC32 of "a"
    let crc = instance(&mut vm, "java/util/zip/CRC32");
    call(&mut vm, "java/util/zip/CRC32", "<init>", "V", false, &[crc]).unwrap();
    call(&mut vm, "java/util/zip/CRC32", "update", "V", false, &[crc, b'a' as u32]).unwrap();
    assert_eq!(call_val(&mut vm, "java/util/zip/CRC32", "getValue", "J", false, &[crc]), 0xe8b7_be43);

    // util sub 3: AtomicInteger.incrementAndGet
    let atomic = instance(&mut vm, "java/util/concurrent/atomic/AtomicInteger");
    call(&mut vm, "java/util/concurrent/atomic/AtomicInteger", "<init>", "V", false, &[atomic, 41]).unwrap();
    assert_eq!(call_val(&mut vm, "java/util/concurrent/atomic/AtomicInteger", "incrementAndGet", "I", false, &[atomic]), 42);

    // android classes land in the main util handler
    let tag = vm.heap.alloc_string("route");
    assert_eq!(call_val(&mut vm, "android/util/Log", "isLoggable", "Z", true, &[tag, 3]), 1);
}

#[test]
fn io_handlers_are_reachable() {
    let mut vm = Vm::new();

    // io sub 0: ByteArrayOutputStream write/size
    let baos = instance(&mut vm, "java/io/ByteArrayOutputStream");
    call(&mut vm, "java/io/ByteArrayOutputStream", "<init>", "V", false, &[baos]).unwrap();
    call(&mut vm, "java/io/ByteArrayOutputStream", "write", "V", false, &[baos, 65]).unwrap();
    assert_eq!(call_val(&mut vm, "java/io/ByteArrayOutputStream", "size", "I", false, &[baos]), 1);

    // io sub 1: File.getName reaches the file handler
    let file = instance(&mut vm, "java/io/File");
    let path = vm.heap.alloc_string("/tmp/route-check.txt");
    call(&mut vm, "java/io/File", "<init>", "V", false, &[file, path]).unwrap();
    assert_eq!(call_string(&mut vm, "java/io/File", "getName", false, &[file]), "route-check.txt");
}

#[test]
fn flat_handlers_are_reachable() {
    let mut vm = Vm::new();

    // nio: Charset.forName/name
    let utf8 = vm.heap.alloc_string("UTF-8");
    let charset = call_val(&mut vm, "java/nio/charset/Charset", "forName", "L", true, &[utf8]) as u32;
    assert_ne!(charset, 0);
    assert_eq!(call_string(&mut vm, "java/nio/charset/Charset", "name", false, &[charset]), "UTF-8");

    // security: MessageDigest.getInstance/getAlgorithm
    let sha = vm.heap.alloc_string("SHA-256");
    let digest = call_val(&mut vm, "java/security/MessageDigest", "getInstance", "L", true, &[sha]) as u32;
    assert_ne!(digest, 0);
    assert_eq!(call_string(&mut vm, "java/security/MessageDigest", "getAlgorithm", false, &[digest]), "SHA-256");

    // javax routes to security: Cipher.getInstance/getAlgorithm
    let aes = vm.heap.alloc_string("AES");
    let cipher = call_val(&mut vm, "javax/crypto/Cipher", "getInstance", "L", true, &[aes]) as u32;
    assert_ne!(cipher, 0);
    assert_eq!(call_string(&mut vm, "javax/crypto/Cipher", "getAlgorithm", false, &[cipher]), "AES");

    // net: URL.getProtocol
    let url = instance(&mut vm, "java/net/URL");
    let spec = vm.heap.alloc_string("https://example.com/path");
    call(&mut vm, "java/net/URL", "<init>", "V", false, &[url, spec]).unwrap();
    assert_eq!(call_string(&mut vm, "java/net/URL", "getProtocol", false, &[url]), "https");

    // sun/net routes to net: set then read the request method
    let conn = instance(&mut vm, "sun/net/www/protocol/http/HttpURLConnection");
    let post = vm.heap.alloc_string("POST");
    call(&mut vm, "sun/net/www/protocol/http/HttpURLConnection", "setRequestMethod", "V", false, &[conn, post]).unwrap();
    assert_eq!(call_string(&mut vm, "sun/net/www/protocol/http/HttpURLConnection", "getRequestMethod", false, &[conn]), "POST");

    // text: SimpleDateFormat.toPattern
    let format = instance(&mut vm, "java/text/SimpleDateFormat");
    let pattern = vm.heap.alloc_string("yyyy-MM-dd");
    call(&mut vm, "java/text/SimpleDateFormat", "<init>", "V", false, &[format, pattern]).unwrap();
    assert_eq!(call_string(&mut vm, "java/text/SimpleDateFormat", "toPattern", false, &[format]), "yyyy-MM-dd");

    // math: BigInteger.valueOf/intValue
    let big = call_val(&mut vm, "java/math/BigInteger", "valueOf", "L", true, &[42, 0]) as u32;
    assert_ne!(big, 0);
    assert_eq!(call_val(&mut vm, "java/math/BigInteger", "intValue", "I", false, &[big]), 42);
}

#[test]
fn provider_map_methods_delegate_from_security_to_util() {
    // Provider arms live in the util match; the security handler must
    // delegate or they would be unreachable behind route 5.
    let mut vm = Vm::new();
    let provider = instance(&mut vm, "java/security/Provider");
    call(&mut vm, "java/security/Provider", "<init>", "V", false, &[provider]).unwrap();

    let key = vm.heap.alloc_string("MessageDigest.SHA-256");
    let value = vm.heap.alloc_string("sun.security.provider.SHA2");
    assert_eq!(call_val(&mut vm, "java/security/Provider", "put", "L", false, &[provider, key, value]), 0);
    assert_eq!(call_val(&mut vm, "java/security/Provider", "size", "I", false, &[provider]), 1);
    assert_eq!(call_string(&mut vm, "java/security/Provider", "get", false, &[provider, key]), "sun.security.provider.SHA2");
}

#[test]
fn iterable_for_each_falls_back_from_lang_to_util() {
    // Iterable routes to lang sub 0, but forEach is implemented in the
    // util match; the lang handler must fall back for this class.
    // A non-empty receiver with a null consumer only errors if the
    // util arm actually runs.
    let mut vm = Vm::new();
    let list = instance(&mut vm, "java/util/ArrayList");
    call(&mut vm, "java/util/ArrayList", "<init>", "V", false, &[list]).unwrap();

    let item = vm.heap.alloc_string("item");
    call(&mut vm, "java/util/ArrayList", "add", "Z", false, &[list, item]).unwrap();

    let result = call(&mut vm, "java/lang/Iterable", "forEach", "V", false, &[list, 0]);
    assert!(result.is_err(), "Iterable.forEach did not reach the util handler: {:?}", result);
}
