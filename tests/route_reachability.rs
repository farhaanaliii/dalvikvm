use dalvikvm::native::direct::find_direct_native;
use dalvikvm::native::{invoke_native, is_native_class, is_native_override_class, native_handler, native_route};
use dalvikvm::vm::{intern_class_name, ArrayData, DalvikObject, Vm};

// Route encoding: low nibble is the top-level package handler, high
// nibble is the sub-handler inside lang/util/io. These tests pin the
// table in src/native.rs against the handlers it must reach: an
// implemented native behind a route that never selects its handler
// looks exactly like an unimplemented one.

fn instance(vm: &mut Vm, class: &str) -> u32 {
    vm.heap.alloc(DalvikObject::Instance {
        class_name: intern_class_name(&format!("L{};", class)),
        fields: dalvikvm::fast_hash::FastHashMap::default().into(),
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

#[test]
fn top_level_routes_select_distinct_handlers() {
    let representatives = [
        ("java/lang/Object", 1),
        ("java/util/HashMap", 2),
        ("java/io/InputStream", 3),
        ("java/nio/ByteBuffer", 4),
        ("java/security/MessageDigest", 5),
        ("java/net/Socket", 6),
        ("java/text/Format", 7),
        ("java/math/BigInteger", 8),
    ];

    let mut handlers = Vec::new();
    for (class, top) in representatives {
        let route = native_route(class);
        assert_eq!(route & 0x0f, top, "{} route", class);

        let handler = native_handler(route).unwrap_or_else(|| panic!("{} has no handler", class));
        handlers.push(handler as usize);
    }

    handlers.sort_unstable();
    handlers.dedup();
    assert_eq!(handlers.len(), representatives.len(), "each top route needs its own handler");
}

#[test]
fn handler_selection_ignores_subroute_bits_and_rejects_unknown_tops() {
    for top in 1..=8u8 {
        let base = native_handler(top).unwrap() as usize;
        for sub in 0..=15u8 {
            assert_eq!(native_handler(top | (sub << 4)).unwrap() as usize, base, "top {} sub {}", top, sub);
        }
    }

    for top in [0u8, 9, 10, 11, 12, 13, 14, 15] {
        assert!(native_handler(top).is_none(), "top {} must not select a handler", top);
        assert!(native_handler(top | 0x30).is_none(), "top {} with sub bits must not select a handler", top);
    }
}

#[test]
fn lang_subroutes() {
    for class in ["java/lang/reflect/Array", "java/lang/reflect/Method", "java/lang/reflect/Field"] {
        assert_eq!(native_route(class), 1 | (1 << 4), "{}", class);
    }

    for class in ["java/lang/String", "java/lang/StringBuilder", "java/lang/StringBuffer", "java/lang/AbstractStringBuilder"] {
        assert_eq!(native_route(class), 1 | (2 << 4), "{}", class);
    }

    for class in ["java/lang/Boolean", "java/lang/Byte", "java/lang/Character", "java/lang/Double", "java/lang/Float", "java/lang/Integer", "java/lang/Long", "java/lang/Short"] {
        assert_eq!(native_route(class), 1 | (3 << 4), "{}", class);
    }

    for class in ["java/lang/Object", "java/lang/Class", "java/lang/Math", "java/lang/System", "java/lang/Iterable", "java/lang/Void", "java/lang/Number"] {
        assert_eq!(native_route(class), 1, "{}", class);
    }
}

#[test]
fn util_subroutes() {
    for class in ["java/util/Base64", "java/util/Base64$Encoder", "java/util/Base64$Decoder", "java/util/StringTokenizer", "java/util/logging/Logger"] {
        assert_eq!(native_route(class), 2 | (1 << 4), "{}", class);
    }

    for class in ["java/util/zip/CRC32", "java/util/zip/ZipFile", "java/util/jar/JarFile"] {
        let expected = if class.starts_with("java/util/zip/") { 2 | (2 << 4) } else { 2 };
        assert_eq!(native_route(class), expected, "{}", class);
    }

    for class in ["java/util/concurrent/CountDownLatch", "java/util/concurrent/atomic/AtomicInteger", "java/util/concurrent/locks/ReentrantLock"] {
        assert_eq!(native_route(class), 2 | (3 << 4), "{}", class);
    }

    // These two are implemented in the main util match, not concurrent.rs.
    for class in ["java/util/concurrent/ConcurrentHashMap", "java/util/concurrent/ConcurrentLinkedQueue"] {
        assert_eq!(native_route(class), 2, "{}", class);
    }

    for class in ["java/util/HashMap", "java/util/ArrayList", "java/util/Collections", "android/util/Log", "android/os/Build"] {
        assert_eq!(native_route(class), 2, "{}", class);
    }
}

#[test]
fn io_subroutes_and_flat_routes() {
    for class in ["java/io/File", "java/io/FileInputStream", "java/io/FileOutputStream", "java/io/RandomAccessFile"] {
        assert_eq!(native_route(class), 3 | (1 << 4), "{}", class);
    }

    for class in ["java/io/InputStream", "java/io/ByteArrayOutputStream", "java/io/PrintStream"] {
        assert_eq!(native_route(class), 3, "{}", class);
    }

    // nio, security, net, text and math handlers take no subroute.
    for (class, top) in [
        ("java/nio/channels/FileChannel", 4),
        ("javax/crypto/Cipher", 5),
        ("javax/security/auth/x500/X500Principal", 5),
        ("sun/net/www/protocol/http/HttpURLConnection", 6),
        ("java/text/SimpleDateFormat", 7),
        ("java/math/MathContext", 8),
    ] {
        assert_eq!(native_route(class), top, "{}", class);
    }
}

#[test]
fn route_prefix_boundaries() {
    // Sibling packages sharing a prefix stem must not be captured.
    for class in ["java/langx/Foo", "java/utilx/Foo", "java/iox/Foo", "java/niox/Foo", "java/netx/Foo", "java/textx/Foo", "java/mathx/Foo", "java/securityx/Foo"] {
        assert_eq!(native_route(class), 0, "{}", class);
    }

    // nio and net share the first letter after java/; keep them apart.
    assert_eq!(native_route("java/nio/ByteBuffer") & 0x0f, 4);
    assert_eq!(native_route("java/net/URL") & 0x0f, 6);

    for class in ["", "java/", "java", "com/example/Main", "kotlin/Unit"] {
        assert_eq!(native_route(class), 0, "{:?}", class);
    }
}

#[test]
fn native_class_table_matches_routing() {
    // Every routed package is a native class, except java/text: text
    // classes are native-override only, so dex definitions do not win.
    for class in ["java/lang/Object", "java/util/HashMap", "java/io/File", "java/nio/ByteBuffer", "java/security/Provider", "java/net/URL", "java/math/BigDecimal", "javax/crypto/Cipher", "android/util/Log", "sun/net/www/protocol/http/HttpURLConnection"] {
        assert!(is_native_class(class), "{}", class);
        assert_ne!(native_route(class), 0, "{}", class);
    }

    assert!(!is_native_class("java/text/SimpleDateFormat"));
    assert_eq!(native_route("java/text/SimpleDateFormat"), 7);

    // Known gap, pinned honestly: these prefixes count as native
    // classes but have no route and no handler, so any native added
    // under them would be unreachable until routing grows a top slot.
    for class in ["java/sql/DriverManager", "java/time/LocalDate", "sun/misc/Unsafe", "com/sun/management/OperatingSystemMXBean"] {
        assert!(is_native_class(class), "{}", class);
        assert_eq!(native_route(class), 0, "{} is native but unrouted", class);
        assert!(native_handler(native_route(class)).is_none(), "{}", class);
    }

    assert!(!is_native_class("com/example/Main"));
    assert_eq!(native_route("com/example/Main"), 0);
}

#[test]
fn native_override_table_is_routed() {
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
        assert!(native_handler(native_route(class)).is_some(), "{} override has no handler", class);
    }

    assert_eq!(native_route("java/lang/StringBuffer"), 1 | (2 << 4));
    assert!(!is_native_override_class("java/text/Normalizer"));
    assert!(!is_native_override_class("java/lang/StringBuilder"));
}

#[test]
fn direct_native_entries_are_routed_and_sig_gated() {
    // A DirectNative entry whose class has no route could never be
    // reached through native dispatch consistency checks.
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
        assert!(find_direct_native(class, method, sig, Some(is_static)).is_some(), "{}.{} direct entry missing", class, method);
        assert_ne!(native_route(class), 0, "{}.{} direct entry class unrouted", class, method);
    }

    // Wrong signature must not select the int overload, and forged
    // static-ness must not select an entry either.
    assert!(find_direct_native("java/lang/Math", "max", Some("(Ljava/lang/Object;)I"), Some(true)).is_none());
    assert!(find_direct_native("java/lang/Math", "max", Some("(II)I"), Some(false)).is_none());
    assert!(find_direct_native("java/lang/String", "length", Some("()I"), Some(true)).is_none());
    assert!(find_direct_native("java/lang/Math", "noSuchMethod", None, None).is_none());
    assert!(find_direct_native("com/example/Main", "max", Some("(II)I"), Some(true)).is_none());
}

#[test]
fn lang_handlers_are_reachable() {
    let mut vm = Vm::new();

    // lang sub 0: Math.max
    assert_eq!(call_val(&mut vm, "java/lang/Math", "max", "III", true, &[3, 7]), 7);

    // lang sub 1: reflect Array.getLength
    let arr = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(vec![0, 0, 0]),
    });
    assert_eq!(call_val(&mut vm, "java/lang/reflect/Array", "getLength", "I", true, &[arr]), 3);

    // lang sub 2: String.length, descriptor form cleans to the same route
    let s = vm.heap.alloc_string("hello");
    assert_eq!(call_val(&mut vm, "java/lang/String", "length", "I", false, &[s]), 5);
    assert_eq!(call_val(&mut vm, "Ljava/lang/String;", "length", "I", false, &[s]), 5);

    // lang sub 3: Integer.parseInt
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
