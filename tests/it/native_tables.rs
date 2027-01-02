use std::collections::BTreeSet;
use std::path::PathBuf;

// Known native classes and their parents live in one typed registry
// (src/native/registry.rs). The Cloneable list and the registered-body
// table still name classes separately, and they drifted before
// (Cloneable named classes the registry did not know), so this test
// scans the sources and pins those tables to the registry.

fn source(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {}", path.display(), e))
}

fn quoted_names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        match after.find('"') {
            Some(end) => {
                let name = &after[..end];
                if name.contains('/') && name.chars().all(|c| c.is_ascii_alphanumeric() || "/$_".contains(c)) {
                    names.push(name.to_string());
                }
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    names
}

fn registry_entries() -> Vec<(String, Vec<String>)> {
    let text = source("src/native/registry.rs");
    let body = text.split("static NATIVE_CLASSES").nth(1).expect("registry table");
    body.lines().filter_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix("NativeClass { name: \"")?;
        let (name, rest) = rest.split_once('"')?;
        let parents = rest.split("parents: &[").nth(1)?.split(']').next()?;
        Some((name.to_string(), quoted_names(parents)))
    }).collect()
}

fn registry() -> Vec<String> {
    registry_entries().into_iter().map(|(name, _)| name).collect()
}

fn section(text: &str, start: &str, end: &str) -> String {
    let from = text.find(start).unwrap_or_else(|| panic!("missing {}", start));
    let rest = &text[from..];
    let to = rest.find(end).unwrap_or(rest.len());
    rest[..to].to_string()
}

#[test]
fn registry_is_sorted_and_unique() {
    // Entries sort by name hash for binary search; names stay unique.
    let reg = registry();
    assert!(reg.len() > 400, "registry scan found only {}", reg.len());
    let unique: BTreeSet<&String> = reg.iter().collect();
    assert_eq!(reg.len(), unique.len(), "registry names must not duplicate");
    let hash = |name: &str| {
        let mut hash: u32 = 0x811c_9dc5;
        for byte in name.bytes() {
            hash ^= byte as u32;
            hash = hash.wrapping_mul(0x0100_0193);
        }
        hash
    };
    for pair in reg.windows(2) {
        assert!(hash(&pair[0]) <= hash(&pair[1]), "registry out of hash order: {} before {}", pair[0], pair[1]);
    }
}

#[test]
fn parent_table_classes_are_registered() {
    let reg: BTreeSet<String> = registry().into_iter().collect();
    let names: Vec<String> = registry_entries().into_iter().flat_map(|(_, parents)| parents).collect();
    assert!(names.len() > 200, "parent scan found only {}", names.len());
    let missing: Vec<&String> = names.iter().filter(|n| !reg.contains(*n)).collect();
    assert!(missing.is_empty(), "registry parents name unregistered classes: {:?}", missing);
}

#[test]
fn cloneable_classes_are_registered() {
    let reg: BTreeSet<String> = registry().into_iter().collect();
    let text = source("src/native/lang/mod.rs");
    let body = section(&text, "fn native_cloneable", "\n}\n");
    let names = quoted_names(&body);
    assert!(names.len() > 20, "cloneable scan found only {}", names.len());
    let missing: Vec<&String> = names.iter().filter(|n| !reg.contains(*n)).collect();
    assert!(missing.is_empty(), "native_cloneable names unregistered classes: {:?}", missing);
}

#[test]
fn registered_body_classes_are_registered() {
    let reg: BTreeSet<String> = registry().into_iter().collect();
    let text = source("src/native/bodies.rs");
    let body = section(&text, "fn registered_body", "\n}\n");
    let mut classes = BTreeSet::new();
    for line in body.lines() {
        let line = line.trim_start();
        if let Some(rest) = line.strip_prefix("(\"") && let Some(name) = rest.split('"').next() {
            classes.insert(name.to_string());
        }
    }
    assert!(classes.len() > 30, "registered body scan found only {}", classes.len());
    let missing: Vec<&String> = classes.iter().filter(|n| !reg.contains(*n)).collect();
    assert!(missing.is_empty(), "registered bodies name unregistered classes: {:?}", missing);
}

#[test]
fn throwable_classes_have_parents() {
    // Catch matching and instanceof walk native_parents. A registered
    // exception or error with no entry stops the walk at itself, so
    // catch (IOException) never matches its subclasses. Every
    // registered throwable must name its parent chain.
    let mut keys = BTreeSet::new();
    for (name, parents) in registry_entries() {
        if !parents.is_empty() {
            assert!(keys.insert(name.clone()), "duplicate registry entry {}", name);
        }
    }
    assert!(keys.len() > 200, "parent key scan found only {}", keys.len());

    let missing: Vec<String> = registry().into_iter()
        .filter(|name| (name.ends_with("Exception") || name.ends_with("Error")) && !keys.contains(name))
        .collect();
    assert!(missing.is_empty(), "registered throwables without parents: {:?}", missing);
}

#[test]
fn only_root_and_interface_classes_lack_parents() {
    // Every registered class names its parents in native_parents,
    // Object-only classes explicitly. The only registered names with
    // no entry are Object and root interfaces, which have no parent
    // to name. A new registered class must either add its parents or
    // join this list as a root interface.
    let keys: BTreeSet<String> = registry_entries().into_iter()
        .filter(|(_, parents)| !parents.is_empty())
        .map(|(name, _)| name)
        .collect();

    let missing: Vec<String> = registry().into_iter().filter(|name| !keys.contains(name)).collect();
    let expected: Vec<&str> = vec![
        "android/os/Parcelable", "java/io/DataInput", "java/io/DataOutput",
        "java/io/FileFilter", "java/io/FilenameFilter", "java/io/Flushable",
        "java/io/Serializable", "java/lang/Appendable",
        "java/lang/AutoCloseable", "java/lang/CharSequence",
        "java/lang/Cloneable", "java/lang/Comparable", "java/lang/Iterable",
        "java/lang/Object", "java/lang/Readable",
        "java/lang/Runnable", "java/lang/Thread$UncaughtExceptionHandler",
        "java/lang/annotation/Annotation", "java/lang/reflect/AnnotatedElement", "java/lang/reflect/Member",
        "java/lang/reflect/Type", "java/nio/file/CopyOption", "java/nio/file/DirectoryStream$Filter",
        "java/nio/file/OpenOption",
        "java/nio/file/Watchable", "java/security/Principal", "java/security/cert/X509Extension",
        "java/security/spec/AlgorithmParameterSpec", "java/security/spec/KeySpec", "java/util/Comparator",
        "java/util/Enumeration", "java/util/Iterator", "java/util/Map",
        "java/util/Map$Entry", "java/util/RandomAccess", "java/time/temporal/TemporalAccessor", "java/time/temporal/TemporalAdjuster",
        "java/time/temporal/TemporalAmount", "java/time/temporal/TemporalField",
        "java/time/temporal/TemporalUnit", "java/util/Spliterator",
        "java/util/concurrent/Callable", "java/util/concurrent/CompletionService", "java/util/concurrent/CompletionStage",
        "java/util/concurrent/Executor", "java/util/concurrent/Future", "java/util/concurrent/RejectedExecutionHandler",
        "java/util/concurrent/locks/Condition", "java/util/concurrent/locks/Lock", "java/util/concurrent/locks/ReadWriteLock",
        "java/util/function/BiConsumer", "java/util/function/BiFunction", "java/util/function/BiPredicate",
        "java/util/function/BooleanSupplier", "java/util/function/Consumer", "java/util/function/DoubleBinaryOperator",
        "java/util/function/DoubleConsumer", "java/util/function/DoublePredicate", "java/util/function/DoubleSupplier",
        "java/util/function/DoubleUnaryOperator", "java/util/function/Function", "java/util/function/IntBinaryOperator",
        "java/util/function/IntConsumer", "java/util/function/IntFunction", "java/util/function/IntPredicate",
        "java/util/function/IntSupplier", "java/util/function/IntUnaryOperator", "java/util/function/LongBinaryOperator",
        "java/util/function/LongConsumer", "java/util/function/LongPredicate", "java/util/function/LongSupplier",
        "java/util/function/LongUnaryOperator", "java/util/function/Predicate", "java/util/function/Supplier",
        "java/util/function/ToDoubleFunction", "java/util/function/ToIntFunction", "java/util/function/ToLongFunction",
        "java/util/regex/MatchResult", "java/util/stream/Collector", "java/util/zip/Checksum",
        "javax/net/ssl/HostnameVerifier", "javax/net/ssl/KeyManager", "javax/net/ssl/SSLSession", "javax/net/ssl/TrustManager", "javax/security/auth/Destroyable",
        "javax/xml/transform/SourceLocator",
        "org/w3c/dom/Node",
        "org/w3c/dom/NamedNodeMap",
        "org/w3c/dom/NodeList",
        "org/w3c/dom/DOMImplementation",
        "org/w3c/dom/DOMConfiguration",
        "org/w3c/dom/DOMStringList",
        "org/w3c/dom/NameList",
        "org/w3c/dom/TypeInfo",
        "org/w3c/dom/UserDataHandler",
        "org/w3c/dom/DOMErrorHandler",
        "org/w3c/dom/DOMLocator",
        "javax/xml/transform/Source",
        "javax/xml/transform/Result",
        "javax/xml/transform/ErrorListener",
        "javax/xml/transform/URIResolver",
        "javax/xml/transform/Templates",
        "javax/xml/namespace/NamespaceContext",
        "org/xml/sax/ContentHandler",
        "org/xml/sax/Attributes",
        "org/xml/sax/Locator",
        "org/xml/sax/XMLReader",
        "org/xml/sax/ErrorHandler",
        "org/xml/sax/DTDHandler",
        "org/xml/sax/EntityResolver",
        "org/xml/sax/ext/DeclHandler",
        "org/xml/sax/ext/LexicalHandler",
    ];
    assert_eq!(missing.iter().map(|name| name.as_str()).collect::<BTreeSet<_>>(), expected.iter().copied().collect::<BTreeSet<_>>(), "registered classes without parents must be exactly the root/interface list");
}
