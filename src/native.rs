pub mod common;
pub mod context;
pub mod direct;
pub mod io;
pub mod lang;
pub mod math;
pub mod net;
pub mod nio;
pub mod registry;
pub mod security;
pub mod text;
pub mod util;

pub use common::objects_equal;
pub use direct::DirectNativeFn;

pub type NativeHandlerFn = for<'a, 'b> fn(&mut NativeContext<'a, 'b>, u8) -> Option<Result<Option<u64>, String>>;

fn lang_handler(ctx: &mut NativeContext, sub: u8) -> Option<Result<Option<u64>, String>> {
    lang::invoke(ctx, sub).or_else(|| if ctx.class == "java/lang/Iterable" { util::invoke(ctx, 0) } else { None })
}

fn util_handler(ctx: &mut NativeContext, sub: u8) -> Option<Result<Option<u64>, String>> {
    util::invoke(ctx, sub)
}

fn io_handler(ctx: &mut NativeContext, sub: u8) -> Option<Result<Option<u64>, String>> {
    io::invoke(ctx, sub)
}

fn nio_handler(ctx: &mut NativeContext, _sub: u8) -> Option<Result<Option<u64>, String>> {
    nio::invoke(ctx)
}

fn security_handler(ctx: &mut NativeContext, _sub: u8) -> Option<Result<Option<u64>, String>> {
    security::invoke(ctx)
}

fn net_handler(ctx: &mut NativeContext, _sub: u8) -> Option<Result<Option<u64>, String>> {
    net::invoke(ctx)
}

fn text_handler(ctx: &mut NativeContext, _sub: u8) -> Option<Result<Option<u64>, String>> {
    text::invoke(ctx)
}

fn math_handler(ctx: &mut NativeContext, _sub: u8) -> Option<Result<Option<u64>, String>> {
    math::invoke(ctx)
}

pub fn native_handler(route: u8) -> Option<NativeHandlerFn> {
    match route & 0x0f {
        1 => Some(lang_handler),
        2 => Some(util_handler),
        3 => Some(io_handler),
        4 => Some(nio_handler),
        5 => Some(security_handler),
        6 => Some(net_handler),
        7 => Some(text_handler),
        8 => Some(math_handler),
        _ => None,
    }
}

use context::NativeContext;

use crate::vm::{ArrayData, DalvikObject, Vm};

pub fn is_native_class(class_name: &str) -> bool {
    let clean = common::clean_class_name(class_name);
    match clean.as_bytes().first() {
        Some(b'j') => (clean.starts_with("java/") && !clean.starts_with("java/text/")) || clean.starts_with("javax/"),
        Some(b'a') => clean.starts_with("android/"),
        Some(b's') => clean.starts_with("sun/"),
        Some(b'c') => clean.starts_with("com/sun/"),
        _ => false,
    }
}

pub fn is_native_override_class(class_name: &str) -> bool {
    let clean = common::clean_class_name(class_name);
    if !clean.starts_with("java/text/") && clean != "java/lang/StringBuffer" {
        return false;
    }

    matches!(clean,
        "java/lang/StringBuffer"
            | "java/text/DateFormat"
            | "java/text/SimpleDateFormat"
            | "java/text/NumberFormat"
            | "java/text/DecimalFormat"
            | "java/text/DecimalFormatSymbols"
            | "java/text/DateFormatSymbols"
            | "java/text/Format"
            | "java/text/MessageFormat"
            | "java/text/ChoiceFormat"
            | "java/text/FieldPosition"
            | "java/text/ParsePosition")
}

pub fn native_route(clean_class: &str) -> u8 {
    let top = if let Some(rest) = clean_class.strip_prefix("java/") {
        match rest.as_bytes().first() {
            Some(b'l') if rest.starts_with("lang/") => 1,
            Some(b'u') if rest.starts_with("util/") => 2,
            Some(b'i') if rest.starts_with("io/") => 3,
            Some(b'n') if rest.starts_with("nio/") => 4,
            Some(b's') if rest.starts_with("security/") => 5,
            Some(b'n') if rest.starts_with("net/") => 6,
            Some(b't') if rest.starts_with("text/") => 7,
            Some(b'm') if rest.starts_with("math/") => 8,
            _ => 0,
        }
    } else {
        match clean_class.as_bytes().first() {
            Some(b'a') if clean_class.starts_with("android/") => 2,
            Some(b'j') if clean_class.starts_with("javax/lang/model/") => 1,
            Some(b'j') if clean_class.starts_with("javax/") => 5,
            Some(b's') if clean_class.starts_with("sun/net/") => 6,
            _ => 0,
        }
    };

    let sub = match top {
        1 => {
            if clean_class.starts_with("java/lang/reflect/") {
                1
            } else if matches!(clean_class, "java/lang/String" | "java/lang/StringBuilder" | "java/lang/StringBuffer" | "java/lang/AbstractStringBuilder" | "java/lang/CharSequence") {
                2
            } else if matches!(clean_class, "java/lang/Boolean" | "java/lang/Byte" | "java/lang/Character" | "java/lang/Double" | "java/lang/Float" | "java/lang/Integer" | "java/lang/Long" | "java/lang/Short") {
                3
            } else {
                0
            }
        }

        2 => {
            if clean_class.starts_with("java/util/Base64") || clean_class == "java/util/StringTokenizer" || clean_class == "java/util/logging/Logger" {
                1
            } else if clean_class.starts_with("java/util/zip/") {
                2
            } else if clean_class.starts_with("java/util/concurrent/") && !matches!(clean_class, "java/util/concurrent/ConcurrentHashMap" | "java/util/concurrent/ConcurrentHashMap$KeySetView" | "java/util/concurrent/ConcurrentLinkedQueue" | "java/util/concurrent/ConcurrentSkipListSet" | "java/util/concurrent/ConcurrentSkipListMap") {
                3
            } else {
                0
            }
        }

        3 => {
            if matches!(clean_class, "java/io/File" | "java/io/FileInputStream" | "java/io/FileOutputStream" | "java/io/RandomAccessFile") {
                1
            } else {
                0
            }
        }

        _ => 0,
    };

    top | (sub << 4)
}


// Guest-originated dispatch carries the method-reference signature.
// Handlers match on (class, method) and read fixed arg slots, so a
// forged reference with a different signature, static-ness or
// receiver class would otherwise reach a native with attacker-chosen
// arity and types (the System.getenv 2-arg spoof). Validate before
// routing: arg slots must match the signature, security-sensitive
// methods must match a real Java overload exactly, and an instance
// receiver must belong to the declaring class. Internal
// native-to-native calls pass no signature and keep their contract.
fn sig_param_slots(sig: &str) -> Option<usize> {
    let bytes = sig.as_bytes();
    if bytes.first() != Some(&b'(') {
        return None;
    }

    let mut slots = 0usize;
    let mut i = 1usize;
    while i < bytes.len() && bytes[i] != b')' {
        match bytes[i] {
            b'J' | b'D' => {
                slots += 2;
                i += 1;
            }

            b'L' => {
                let end = sig[i..].find(';')? + i;
                slots += 1;
                i = end + 1;
            }

            b'[' => {
                while i < bytes.len() && bytes[i] == b'[' {
                    i += 1;
                }

                if i >= bytes.len() {
                    return None;
                }

                if bytes[i] == b'L' {
                    let end = sig[i..].find(';')? + i;
                    i = end + 1;
                } else {
                    i += 1;
                }

                slots += 1;
            }

            b'Z' | b'B' | b'C' | b'S' | b'I' | b'F' => {
                slots += 1;
                i += 1;
            }

            _ => return None,
        }
    }

    if i >= bytes.len() || i + 1 >= bytes.len() {
        return None;
    }

    Some(slots)
}

fn sensitive_overload(clean_class: &str, method_name: &str) -> Option<(bool, &'static [&'static str])> {
    let entry = match (clean_class, method_name) {
        ("java/lang/System", "getenv") => (true, &["(Ljava/lang/String;)Ljava/lang/String;", "()Ljava/util/Map;"][..]),
        ("java/lang/System", "getProperty") => (true, &["(Ljava/lang/String;)Ljava/lang/String;", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"][..]),
        ("java/lang/System", "setProperty") => (true, &["(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"][..]),
        ("java/lang/System", "clearProperty") => (true, &["(Ljava/lang/String;)Ljava/lang/String;"][..]),
        ("java/lang/System", "exit") => (true, &["(I)V"][..]),
        ("java/lang/System", "load") | ("java/lang/System", "loadLibrary") => (true, &["(Ljava/lang/String;)V"][..]),
        ("java/lang/System", "setIn") => (true, &["(Ljava/io/InputStream;)V"][..]),
        ("java/lang/System", "setOut") | ("java/lang/System", "setErr") => (true, &["(Ljava/io/PrintStream;)V"][..]),
        ("java/lang/Runtime", "exit") | ("java/lang/Runtime", "halt") => (false, &["(I)V"][..]),
        ("java/lang/Class", "forName") => (true, &["(Ljava/lang/String;)Ljava/lang/Class;", "(Ljava/lang/String;ZLjava/lang/ClassLoader;)Ljava/lang/Class;"][..]),
        ("java/lang/Thread", "sleep") => (true, &["(J)V", "(JI)V"][..]),
        ("java/net/Socket", crate::vm::METHOD_CLOSE) | ("java/net/ServerSocket", crate::vm::METHOD_CLOSE) => (false, &["()V"][..]),
        ("java/net/Socket", "connect") => (false, &["(Ljava/net/SocketAddress;)V", "(Ljava/net/SocketAddress;I)V"][..]),
        ("java/net/Socket", "getInputStream") => (false, &["()Ljava/io/InputStream;"][..]),
        ("java/net/Socket", "getOutputStream") => (false, &["()Ljava/io/OutputStream;"][..]),
        ("java/net/ServerSocket", crate::vm::METHOD_ACCEPT) => (false, &["()Ljava/net/Socket;"][..]),
        ("java/net/ServerSocket", "bind") => (false, &["(Ljava/net/SocketAddress;)V", "(Ljava/net/SocketAddress;I)V"][..]),
        ("java/net/URL", "openConnection") => (false, &["()Ljava/net/URLConnection;", "(Ljava/net/Proxy;)Ljava/net/URLConnection;"][..]),
        ("java/net/URL", "openStream") => (false, &["()Ljava/io/InputStream;"][..]),
        _ => return None,
    };

    Some(entry)
}

pub(crate) fn receiver_belongs_to(vm: &Vm, receiver_id: u32, clean_class: &str) -> bool {
    let receiver_class: &str = match vm.heap.get(receiver_id) {
        Some(DalvikObject::Instance { class_name, .. }) => common::clean_class_name(class_name),
        Some(DalvikObject::String(_)) => "java/lang/String",
        Some(DalvikObject::Class(_)) => "java/lang/Class",
        _ => return receiver_belongs_uncached(vm, receiver_id, clean_class),
    };

    if receiver_class == clean_class || clean_class == "java/lang/Object" {
        return true;
    }

    let key_hash = {
        use std::hash::Hasher;
        let mut hasher = crate::hash::InternalHasher::default();
        hasher.write(receiver_class.as_bytes());
        hasher.write_u8(0);
        hasher.write(clean_class.as_bytes());
        hasher.finish()
    };
    if let Ok(cache) = vm.receiver_belongs_cache.try_borrow() {
        if let Some(entries) = cache.get(&key_hash) {
            for entry in entries {
                if entry.0 == receiver_class && entry.1 == clean_class {
                    return entry.2;
                }
            }
        }
    }

    let result = receiver_belongs_uncached(vm, receiver_id, clean_class);
    if let Ok(mut cache) = vm.receiver_belongs_cache.try_borrow_mut() {
        cache.entry(key_hash).or_default().push((receiver_class.to_string(), clean_class.to_string(), result));
    }
    result
}

fn receiver_belongs_uncached(vm: &Vm, receiver_id: u32, clean_class: &str) -> bool {
    if clean_class == "java/lang/Object" {
        return true;
    }

    let receiver_class: &str = match vm.heap.get(receiver_id) {
        Some(DalvikObject::Instance { class_name, .. }) => common::clean_class_name(class_name),
        Some(DalvikObject::String(_)) => "java/lang/String",
        Some(DalvikObject::Class(_)) => "java/lang/Class",
        Some(DalvikObject::Array { .. }) => {
            return clean_class.starts_with('[')
                || matches!(clean_class, "java/lang/Object" | "java/lang/Cloneable" | "java/io/Serializable");
        }

        // Native-resource receivers carry no class name here; the
        // handler that allocated the resource owns its checks.
        Some(DalvikObject::Native(_)) => return true,
        None => return false,
    };

    if receiver_class == clean_class {
        return true;
    }

    // Walk the receiver hierarchy through dex definitions and the
    // native parent table. Reject only when the hierarchy is known
    // well enough to prove the declaring class is not in it: the
    // receiver is dex-defined, a String/Class, or has a native
    // parent entry, and the walk reached Object without a match.
    // Synthetic native classes with no table entry stay allowed.
    let receiver_desc = format!("L{};", receiver_class);
    let known = receiver_class == "java/lang/String"
        || receiver_class == "java/lang/Class"
        || !common::native_parents(receiver_class).is_empty()
        || vm.dex_files.iter().any(|dex| dex.find_class(&receiver_desc).is_some());
    let mut reached_object = false;
    let walk = common::HierarchyWalk { interfaces: true, native_parents: true, object_fallback: true, limit: None, check_seen_first: false };
    let found = common::walk_hierarchy(vm, receiver_class, walk, |cur, _| {
        if cur == clean_class {
            return true;
        }

        if cur == "java/lang/Object" {
            reached_object = true;
        }

        false
    });

    if found {
        return true;
    }

    !(known && reached_object) && (known || is_native_class(receiver_class))
}

pub(crate) fn receiver_matches_native_class(vm: &Vm, clean_class: &str, this_id: u32) -> bool {
    this_id == 0 || vm.heap.has_object_flag(this_id, 1) || receiver_belongs_to(vm, this_id, clean_class)
}

// Direct-call embedders omit a trailing varargs array; guest dex
// always passes it. Extra or missing non-array args still fail.
fn varargs_omitted(sig: &str) -> bool {
    sig.rsplit('(').next().map_or(false, |params| {
        let params = params.split(')').next().unwrap_or("");
        params.rfind('[').map_or(false, |i| params[i..].ends_with(';') || params.len() - i == 2)
    })
}

fn validate_dispatch(
    vm: &Vm,
    clean_class: &str,
    method_name: &str,
    sig: Option<&str>,
    is_static: bool,
    args: &[u32],
) -> Result<(), String> {
    let Some(sig) = sig else {
        return Ok(());
    };

    let slots = sig_param_slots(sig)
        .ok_or_else(|| format!("java.lang.NoSuchMethodError: {}.{}{}", clean_class.replace('/', "."), method_name, sig))?;
    let expected = slots + usize::from(!is_static);
    if args.len() != expected && !((varargs_omitted(sig) || slots == 0) && args.len() + 1 == expected) {
        return Err(format!("java.lang.NoSuchMethodError: {}.{}{}", clean_class.replace('/', "."), method_name, sig));
    }

    crate::vm::validate_native_dispatch(clean_class, method_name, Some(sig), is_static)?;

    if let Some((want_static, overloads)) = sensitive_overload(clean_class, method_name) {
        if is_static != want_static || !overloads.contains(&sig) {
            return Err(format!("java.lang.NoSuchMethodError: {}.{}{}", clean_class.replace('/', "."), method_name, sig));
        }
    }

    if !is_static {
        let receiver_id = args.first().copied().unwrap_or(0);
        if receiver_id != 0 && !receiver_belongs_to(vm, receiver_id, clean_class) {
            return Err(format!(
                "java.lang.IncompatibleClassChangeError: {}.{} receiver is not a {}",
                clean_class.replace('/', "."),
                method_name,
                clean_class.replace('/', ".")
            ));
        }
    }

    Ok(())
}

pub fn invoke_native(
    vm: &mut Vm,
    class_name: &str,
    method_name: &str,
    shorty: &str,
    sig: Option<&str>,
    is_static: bool,
    args: &[u32],
) -> Result<Option<u64>, String> {
    let route = native_route(common::clean_class_name(class_name));
    invoke_native_routed(vm, class_name, method_name, shorty, sig, is_static, args, route)
}

pub fn invoke_native_routed(
    vm: &mut Vm,
    class_name: &str,
    method_name: &str,
    shorty: &str,
    sig: Option<&str>,
    is_static: bool,
    args: &[u32],
    route: u8,
) -> Result<Option<u64>, String> {
    invoke_native_handled(vm, class_name, method_name, shorty, sig, is_static, args, native_handler(route), route >> 4)
}

fn direct_receiver_matches(vm: &Vm, clean_class: &str, is_static: bool, args: &[u32]) -> bool {
    if is_static {
        return true;
    }

    let receiver_id = args.first().copied().unwrap_or(0);
    if receiver_id == 0 {
        return true;
    }

    // Interface callsites reach native-backed receivers whose class
    // is a concrete JDK collection or iterator. Dex subclasses are
    // excluded by class name, so an overriding dex size, isEmpty,
    // hasNext or next keeps its own dispatch. Object callsites stay
    // exact-only: a subclass equals or hashCode override must win.
    if matches!(clean_class, "java/util/Iterator" | "java/util/ListIterator") {
        return match vm.heap.get(receiver_id) {
            Some(DalvikObject::Instance { class_name, fields, .. }) => {
                matches!(common::clean_class_name(class_name), "java/util/Iterator" | "java/util/ListIterator")
                    && (fields.iterator_state().0.is_some() || fields.iterator_state().1 != 0)
            }
            _ => false,
        };
    }

    if matches!(clean_class, "java/util/Collection" | "java/util/Set" | "java/util/List" | "java/util/Queue" | "java/util/Deque" | "java/util/Map" | "java/lang/Iterable") {
        return match vm.heap.get(receiver_id) {
            Some(DalvikObject::Instance { class_name, fields, .. }) => {
                matches!(
                    common::clean_class_name(class_name),
                    "java/util/ArrayList"
                        | "java/util/LinkedList"
                        | "java/util/HashSet"
                        | "java/util/LinkedHashSet"
                        | "java/util/TreeSet"
                        | "java/util/ArrayDeque"
                        | "java/util/HashMap"
                        | "java/util/LinkedHashMap"
                        | "java/util/TreeMap"
                        | "java/util/IdentityHashMap"
                        | "java/util/concurrent/ConcurrentHashMap"
                        | "java/util/concurrent/ConcurrentSkipListSet"
                        | "java/util/concurrent/ConcurrentSkipListMap"
                        | "java/util/Collections$EmptyList"
                        | "java/util/Collections$EmptySet"
                        | "java/util/Collections$EmptyMap"
                        | "java/util/Collections$SingletonList"
                        | "java/util/Collections$SingletonSet"
                        | "java/util/Collections$SingletonMap"
                        | "java/util/Collections$UnmodifiableList"
                        | "java/util/Collections$UnmodifiableSet"
                        | "java/util/Collections$UnmodifiableMap"
                        | "java/util/Collections$UnmodifiableCollection"
                        | "java/util/Collections$SynchronizedList"
                        | "java/util/Collections$SynchronizedSet"
                        | "java/util/Collections$SynchronizedMap"
                        | "java/util/Collections$SynchronizedCollection"
                ) && (fields.coll.is_some() || fields.view_target().is_some())
            }
            _ => false,
        };
    }

    match vm.heap.get(receiver_id) {
        Some(DalvikObject::Instance { class_name, .. }) => common::clean_class_name(class_name) == clean_class,
        Some(DalvikObject::String(_)) => clean_class == "java/lang/String",
        Some(DalvikObject::Class(_)) => clean_class == "java/lang/Class",
        Some(DalvikObject::Array { element_type, .. }) => {
            clean_class.len() == element_type.len() + 1 && clean_class.starts_with('[') && &clean_class[1..] == &**element_type
        }
        _ => false,
    }
}

// Static half of generic native validation, resolved once at bake
// time: signature slots, overload table, sensitive-overload table,
// and the direct body for an exact receiver. Everything here depends
// only on class, method, signature and static-ness. A reference that
// fails any of it bakes expected_args as u32::MAX and keeps taking
// the full path, so forged references keep their exact errors.
pub(crate) fn baked_native_dispatch(clean_class: &str, method_name: &str, sig: Option<&str>, is_static: bool) -> (Option<DirectNativeFn>, u32, bool) {
    let Some(sig) = sig else {
        return (None, u32::MAX, false);
    };

    let Some(slots) = sig_param_slots(sig) else {
        return (None, u32::MAX, false);
    };

    if crate::vm::validate_native_dispatch(clean_class, method_name, Some(sig), is_static).is_err() {
        return (None, u32::MAX, false);
    }

    if let Some((want_static, overloads)) = sensitive_overload(clean_class, method_name) {
        if is_static != want_static || !overloads.contains(&sig) {
            return (None, u32::MAX, false);
        }
    }

    // Collection iterator creation stays on the generic arm, matching
    // invoke_native_handled: its direct body falls back to generic
    // dispatch for non-backed receivers.
    let direct = if method_name != crate::vm::METHOD_ITERATOR && method_name != "listIterator" {
        direct::find_direct_native(clean_class, method_name, Some(sig), Some(is_static))
    } else {
        None
    };

    (direct, (slots + usize::from(!is_static)) as u32, varargs_omitted(sig) || slots == 0)
}

pub(crate) fn receiver_proven_at_bake(vm: &Vm, clean_class: &str, receiver_id: u32) -> bool {
    receiver_id != 0 && receiver_belongs_to(vm, receiver_id, clean_class)
}

pub fn invoke_native_baked(vm: &mut Vm, baked: &crate::vm::NativeBaked, args: &[u32]) -> Result<Option<u64>, String> {
    let route_started = vm.profiling.then(std::time::Instant::now);
    let expected = baked.expected_args as usize;
    let count_ok = args.len() == expected || (baked.allow_short_args && args.len() + 1 == expected);
    if baked.expected_args == u32::MAX || baked.generation != vm.cache_tag || !count_ok {
        return invoke_native_handled(vm, baked.class, baked.method, baked.shorty, baked.sig, baked.is_static, args, baked.handler, baked.sub);
    }

    let clean_class = common::clean_class_name(baked.class);
    let mut direct_exact = baked.direct_exact;
    if !baked.is_static {
        let receiver_id = args.first().copied().unwrap_or(0);
        if receiver_id == 0 {
            // Parity with validate_dispatch and direct_receiver_matches,
            // which both let a null receiver reach the handler body.
            direct_exact = true;
        } else if baked.receiver_class_id != 0 {
            if vm.heap.class_id(receiver_id) != baked.receiver_class_id {
                return invoke_native_handled(vm, baked.class, baked.method, baked.shorty, baked.sig, baked.is_static, args, baked.handler, baked.sub);
            }
        } else {
            let class_id = vm.heap.class_id(receiver_id);
            let cached = baked.receiver_ok.load(std::sync::atomic::Ordering::Relaxed);
            if class_id != 0 && cached >> 1 == class_id as u64 {
                direct_exact = cached & 1 != 0;
            } else {
                if !receiver_belongs_to(vm, receiver_id, clean_class) {
                    return Err(format!(
                        "java.lang.IncompatibleClassChangeError: {}.{} receiver is not a {}",
                        clean_class.replace('/', "."),
                        baked.method,
                        clean_class.replace('/', ".")
                    ));
                }

                direct_exact = direct_receiver_matches(vm, clean_class, false, args);
                if class_id != 0 {
                    baked.receiver_ok.store(((class_id as u64) << 1) | direct_exact as u64, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
    }

    if direct_exact {
        if let Some(func) = baked.direct {
            return invoke_timed_body(vm, route_started, |vm| func(vm, args));
        }
    }

    invoke_native_validated(vm, clean_class, baked.method, baked.shorty, baked.sig, baked.is_static, args, baked.handler, baked.sub, route_started)
}

pub fn invoke_native_handled(
    vm: &mut Vm,
    class_name: &str,
    method_name: &str,
    shorty: &str,
    sig: Option<&str>,
    is_static: bool,
    args: &[u32],
    handler: Option<NativeHandlerFn>,
    sub: u8,
) -> Result<Option<u64>, String> {
    let route_started = vm.profiling.then(std::time::Instant::now);
    let clean_class = common::clean_class_name(class_name);
    // With a signature, validate_dispatch performs the stricter
    // receiver check below; running both walks the hierarchy twice.
    if sig.is_none() && !is_static {
        let receiver_id = args.first().copied().unwrap_or(0);
        if receiver_id != 0 && !receiver_matches_native_class(vm, clean_class, receiver_id) {
            return Err(format!("java.lang.IncompatibleClassChangeError: receiver is not a {}", clean_class.replace('/', ".")));
        }
    }
    validate_dispatch(vm, clean_class, method_name, sig, is_static, args)?;

    // Exact-signature generic calls run the same body as direct
    // dispatch, so the two entries cannot drift. Collection
    // iterator creation stays on the generic arm: its direct body
    // falls back to generic dispatch for non-backed receivers.
    // Instance calls only take the direct body when the receiver
    // class is exactly the declaring class; subclass, view and
    // dex receivers keep the grouped generic arm, which delegates
    // to the same body where one exists.
    if let Some(sig) = sig {
        if method_name != crate::vm::METHOD_ITERATOR && method_name != "listIterator" {
            if let Some(func) = direct::find_direct_native(clean_class, method_name, Some(sig), Some(is_static)) {
                if direct_receiver_matches(vm, clean_class, is_static, args) {
                    return invoke_timed_body(vm, route_started, |vm| func(vm, args));
                }
            }
        }
    }

    invoke_native_validated(vm, clean_class, method_name, shorty, sig, is_static, args, handler, sub, route_started)
}

fn invoke_timed_body(vm: &mut Vm, route_started: Option<std::time::Instant>, body: impl FnOnce(&mut Vm) -> Result<Option<u64>, String>) -> Result<Option<u64>, String> {
    let Some(route_started) = route_started else {
        return body(vm);
    };

    vm.profiler.native_route_ns += route_started.elapsed().as_nanos() as u64;
    vm.profiler.native_timed_calls += 1;
    let body_started = std::time::Instant::now();
    let result = body(vm);
    vm.profiler.native_body_ns += body_started.elapsed().as_nanos() as u64;
    result
}

fn invoke_native_validated(
    vm: &mut Vm,
    clean_class: &str,
    method_name: &str,
    shorty: &str,
    sig: Option<&str>,
    is_static: bool,
    args: &[u32],
    handler: Option<NativeHandlerFn>,
    sub: u8,
    route_started: Option<std::time::Instant>,
) -> Result<Option<u64>, String> {
    if vm.profiling {
        vm.profiler.native_invocations += 1;
        *vm.profiler.native_counts.entry((clean_class.to_string(), method_name.to_string())).or_default() += 1;
    }

    if let Some(route_started) = route_started {
        vm.profiler.native_route_ns += route_started.elapsed().as_nanos() as u64;
        vm.profiler.native_timed_calls += 1;
    }

    let body_started = route_started.map(|_| std::time::Instant::now());
    let result = {
        let mut ctx = NativeContext::new(vm, clean_class, method_name, shorty, sig, is_static, args);
        match handler {
            Some(handler) => handler(&mut ctx, sub),
            None => None,
        }
    };
    if let Some(body_started) = body_started {
        vm.profiler.native_body_ns += body_started.elapsed().as_nanos() as u64;
    }

    if let Some(res) = result {
        return res;
    }

    if vm.profiling {
        vm.profiler.native_fallthroughs += 1;
    }

    match method_name {
        "<init>" => Ok(None),

        crate::vm::METHOD_HASH_CODE => lang::object_hash_code(vm, args),

        crate::vm::METHOD_EQUALS => lang::object_equals(vm, args),

        "wait" => {
            let this_id = args.first().copied().unwrap_or(0);
            if this_id == 0 {
                return Err("java.lang.NullPointerException".to_string());
            }

            let timeout = if args.len() >= 3 {
                let low = args.get(1).copied().unwrap_or(0) as u64;
                let high = args.get(2).copied().unwrap_or(0) as u64;

                (low | (high << 32)) as i64
            } else if args.len() == 2 {
                args.get(1).copied().unwrap_or(0) as i32 as i64
            } else {
                0
            };

            if timeout < 0 {
                return Err("java.lang.IllegalArgumentException: timeout value is negative".to_string());
            }

            let nanos = if args.len() >= 4 { args[3] } else { 0 };
            if nanos > 999999 {
                return Err("java.lang.IllegalArgumentException: nanosecond timeout value out of range".to_string());
            }

            let wait_timeout = if timeout == 0 && nanos == 0 {
                None
            } else {
                Some(std::time::Duration::from_millis(timeout as u64) + std::time::Duration::from_nanos(nanos as u64))
            };

            vm.object_wait(this_id, wait_timeout)?;
            Ok(None)
        }

        "notify" | "notifyAll" => {
            let this_id = args.first().copied().unwrap_or(0);
            vm.object_notify(this_id, method_name == "notifyAll")?;
            Ok(None)
        }

        crate::vm::METHOD_TO_STRING => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::String(_)) = vm.heap.get(this_id) {
                return Ok(Some(this_id as u64));
            }

            if clean_class == "java/util/jar/Attributes$Name" {
                if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                    if let Some(&name_id) = fields.get(crate::vm::FIELD_NAME) {
                        return Ok(Some(name_id as u64));
                    }
                }
            }

            let s = format!("{}@{:x}", clean_class.replace('/', "."), this_id);
            let id = vm.heap.alloc_string(&s);

            Ok(Some(id as u64))
        }

        "getClass" => lang::object_get_class(vm, args),

        "ordinal" => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
                if let Some(&ord) = fields.get(crate::vm::FIELD_ORDINAL) {
                    return Ok(Some(ord as u64));
                }
            }

            let ret = shorty.chars().next().unwrap_or('V');

            if ret == 'V' {
                Ok(None)
            } else {
                Ok(Some(0))
            }
        }

        "values" => {
            let key = format!("L{};", clean_class);
            if let Some(ids) = vm.enum_values.get(&key).cloned() {
                let id = vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name(&key),
                    data: ArrayData::Object(ids),
                });

                return Ok(Some(id as u64));
            }

            let ret = shorty.chars().next().unwrap_or('V');

            if ret == 'V' {
                Ok(None)
            } else {
                Ok(Some(0))
            }
        }

        _ => {
            vm.report_unimplemented_native(&clean_class, method_name, sig, shorty);
            let ret = shorty.chars().next().unwrap_or('V');
            if ret == 'V' {
                Ok(None)
            } else {
                Ok(Some(0))
            }
        }
    }
}
