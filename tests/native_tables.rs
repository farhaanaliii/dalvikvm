use std::collections::BTreeSet;
use std::path::PathBuf;

// Native class facts live in several tables: the known-class registry,
// the parent table, the Cloneable list, and the direct-dispatch table.
// They drifted before (Cloneable named classes the registry did not
// know), so this test scans the sources and pins the tables together
// until they are generated from one typed registry.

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

fn registry() -> Vec<String> {
    let text = source("src/native/lang/registry.rs");
    let body = text.split("static KNOWN_NATIVE_CLASSES").nth(1).expect("registry table");
    body.lines().filter_map(|line| {
        let line = line.trim();
        line.strip_prefix('"')?.split('"').next().map(|s| s.to_string())
    }).collect()
}

fn section(text: &str, start: &str, end: &str) -> String {
    let from = text.find(start).unwrap_or_else(|| panic!("missing {}", start));
    let rest = &text[from..];
    let to = rest.find(end).unwrap_or(rest.len());
    rest[..to].to_string()
}

#[test]
fn registry_is_sorted_and_unique() {
    let reg = registry();
    assert!(reg.len() > 400, "registry scan found only {}", reg.len());
    let mut sorted = reg.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(reg, sorted, "registry must stay sorted for binary search, no duplicates");
}

#[test]
fn parent_table_classes_are_registered() {
    let reg: BTreeSet<String> = registry().into_iter().collect();
    let text = source("src/native/common.rs");
    let body = section(&text, "fn native_parents", "\npub(crate) fn");
    let names = quoted_names(&body);
    assert!(names.len() > 200, "parent scan found only {}", names.len());
    let missing: Vec<&String> = names.iter().filter(|n| !reg.contains(*n)).collect();
    assert!(missing.is_empty(), "native_parents names unregistered classes: {:?}", missing);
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
fn direct_dispatch_classes_are_registered() {
    let reg: BTreeSet<String> = registry().into_iter().collect();
    let text = source("src/native/direct.rs");
    let body = section(&text, "fn find_direct_native", "\n}\n");
    let mut classes = BTreeSet::new();
    for line in body.lines() {
        let line = line.trim_start();
        if line.starts_with("(\"") {
            if let Some(name) = line[2..].split('"').next() {
                classes.insert(name.to_string());
            }
        }
    }
    assert!(classes.len() > 30, "direct scan found only {}", classes.len());
    let missing: Vec<&String> = classes.iter().filter(|n| !reg.contains(*n)).collect();
    assert!(missing.is_empty(), "direct dispatch names unregistered classes: {:?}", missing);
}

#[test]
fn throwable_classes_have_parents() {
    // Catch matching and instanceof walk native_parents. A registered
    // exception or error with no entry stops the walk at itself, so
    // catch (IOException) never matches its subclasses. Every
    // registered throwable must name its parent chain.
    let text = source("src/native/common.rs");
    let body = section(&text, "fn native_parents", "\npub(crate) fn");
    let mut keys = BTreeSet::new();
    for line in body.lines() {
        let line = line.trim_start();
        if line.starts_with('"') {
            if let Some(arm) = line.split("=>").next() {
                for name in quoted_names(arm) {
                    assert!(keys.insert(name.clone()), "duplicate native_parents key {}", name);
                }
            }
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
    let text = source("src/native/common.rs");
    let body = section(&text, "fn native_parents", "\npub(crate) fn");
    let mut keys = BTreeSet::new();
    for line in body.lines() {
        let line = line.trim_start();
        if line.starts_with('"') {
            if let Some(arm) = line.split("=>").next() {
                for name in quoted_names(arm) {
                    keys.insert(name);
                }
            }
        }
    }

    let missing: Vec<String> = registry().into_iter().filter(|name| !keys.contains(name)).collect();
    let expected: Vec<&str> = vec![
        "android/os/Parcelable", "java/io/DataInput", "java/io/DataOutput",
        "java/io/FileFilter", "java/io/FilenameFilter", "java/io/Flushable",
        "java/io/Serializable", "java/lang/AutoCloseable", "java/lang/CharSequence",
        "java/lang/Cloneable", "java/lang/Comparable", "java/lang/Iterable",
        "java/lang/Object", "java/lang/Runnable", "java/lang/Thread$UncaughtExceptionHandler",
        "java/lang/annotation/Annotation", "java/lang/reflect/AnnotatedElement", "java/lang/reflect/Member",
        "java/lang/reflect/Type", "java/nio/file/CopyOption", "java/nio/file/OpenOption",
        "java/nio/file/Watchable", "java/security/Principal", "java/security/cert/X509Extension",
        "java/security/spec/AlgorithmParameterSpec", "java/security/spec/KeySpec", "java/util/Comparator",
        "java/util/Enumeration", "java/util/Iterator", "java/util/Map",
        "java/util/Map$Entry", "java/util/RandomAccess", "java/util/Spliterator",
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
        "javax/security/auth/Destroyable",
    ];
    assert_eq!(missing, expected, "registered classes without parents must be exactly the root/interface list");
}
