pub mod common;
pub mod call;
pub mod bodies;
pub mod io;
pub mod lang;
pub mod math;
pub mod net;
pub mod nio;
pub mod registry;
pub mod security;
pub mod text;
pub mod time;
pub mod util;
pub mod xml;

pub use common::objects_equal;
pub use call::{NativeBodyFn, NativeCall, NativeIdentity, UNIMPLEMENTED};


use crate::vm::{ArrayData, DalvikObject, Vm};

fn lang_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (lang::invoke(call, 0).or_else(|| if call.class == "java/lang/Iterable" { util::invoke(call, 0) } else { None })).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn lang_reflect_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (lang::invoke(call, 1)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn lang_string_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (lang::invoke(call, 2)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn lang_primitives_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (lang::invoke(call, 3)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn util_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (util::invoke(call, 0)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn util_base64_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (util::invoke(call, 1)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn util_zip_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (util::invoke(call, 2)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn util_concurrent_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (util::invoke(call, 3)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn io_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (io::invoke(call, 0)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn io_file_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (io::invoke(call, 1)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn nio_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (nio::invoke(call)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn security_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (security::invoke(call)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn net_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (net::invoke(call)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn text_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (text::invoke(call)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn time_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (time::invoke(call)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn math_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (math::invoke(call)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn xml_body<'b>(vm: &mut Vm, identity: &'b NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let mut call_owned = NativeCall::with_state(vm, identity, args, state);
    let call = &mut call_owned;
    (xml::invoke(call)).unwrap_or_else(|| Err(UNIMPLEMENTED.to_string()))
}

fn unimplemented_body<'b>(_vm: &mut Vm, _identity: &'b NativeIdentity<'b>, _args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Err(UNIMPLEMENTED.to_string())
}

// Registration-time body selection. This runs once when a native
// target is resolved, never on the invocation hot path. Exact
// registered bodies win for their declaring identity; every other
// native identity resolves to its package body. Both are the same
// NativeBodyFn ABI and the resolved target carries the one body.
fn package_body(clean_class: &str) -> NativeBodyFn {
    if let Some(rest) = clean_class.strip_prefix("java/") {
        return match rest.as_bytes().first() {
            Some(b'l') if rest.starts_with("lang/reflect/") => lang_reflect_body,
            Some(b'l') if matches!(clean_class, "java/lang/String" | "java/lang/StringBuilder" | "java/lang/StringBuffer" | "java/lang/AbstractStringBuilder" | "java/lang/CharSequence" | "java/lang/String$CaseInsensitiveComparator") => lang_string_body,
            Some(b'l') if matches!(clean_class, "java/lang/Boolean" | "java/lang/Byte" | "java/lang/Character" | "java/lang/Double" | "java/lang/Float" | "java/lang/Integer" | "java/lang/Long" | "java/lang/Short") => lang_primitives_body,
            Some(b'l') if rest.starts_with("lang/") => lang_body,
            Some(b'u') if clean_class.starts_with("java/util/Base64") || clean_class == "java/util/HexFormat" || clean_class == "java/util/StringTokenizer" || clean_class.starts_with("java/util/logging/") => util_base64_body,
            Some(b'u') if rest.starts_with("util/zip/") => util_zip_body,
            Some(b'u') if rest.starts_with("util/concurrent/") && !matches!(clean_class, "java/util/concurrent/ConcurrentHashMap" | "java/util/concurrent/ConcurrentHashMap$KeySetView" | "java/util/concurrent/ConcurrentLinkedQueue" | "java/util/concurrent/ConcurrentSkipListSet" | "java/util/concurrent/ConcurrentSkipListMap") => util_concurrent_body,
            Some(b'u') if rest.starts_with("util/") => util_body,
            Some(b'i') if matches!(clean_class, "java/io/File" | "java/io/FileInputStream" | "java/io/FileOutputStream" | "java/io/RandomAccessFile") => io_file_body,
            Some(b'i') if rest.starts_with("io/") => io_body,
            Some(b'n') if rest.starts_with("nio/") => nio_body,
            Some(b's') if rest.starts_with("security/") => security_body,
            Some(b's') if clean_class == "java/sql/Date" => time_body,
            Some(b'n') if rest.starts_with("net/") => net_body,
            Some(b't') if rest.starts_with("text/") => text_body,
            Some(b't') if rest.starts_with("time/") => time_body,
            Some(b'm') if rest.starts_with("math/") => math_body,
            _ => unimplemented_body,
        };
    }

    match clean_class.as_bytes().first() {
        Some(b'a') if clean_class.starts_with("android/net/") || clean_class.starts_with("android/security/") => net_body,
        Some(b'a') if clean_class.starts_with("android/") => util_body,
        Some(b'j') if clean_class.starts_with("javax/lang/model/") => lang_body,
        Some(b'j') if clean_class.starts_with("javax/xml/") => xml_body,
        Some(b'j') if clean_class.starts_with("javax/net/") => net_body,
        Some(b'j') if clean_class.starts_with("javax/") => security_body,
        Some(b'o') if clean_class.starts_with("org/w3c/dom/") || clean_class.starts_with("org/xml/sax/") => xml_body,
        Some(b's') if clean_class.starts_with("sun/net/") => net_body,
        Some(b's') if clean_class == "sun/misc/Unsafe" => lang_body,
        _ => unimplemented_body,
    }
}

pub fn resolve_native_body(clean_class: &str, method_name: &str, sig: Option<&str>, is_static: bool) -> NativeBodyFn {
    resolve_native_body_exact(clean_class, method_name, sig, is_static).0
}

fn resolve_native_body_exact(clean_class: &str, method_name: &str, sig: Option<&str>, is_static: bool) -> (NativeBodyFn, bool) {
    if let Some(body) = bodies::registered_body(clean_class, method_name, sig, Some(is_static)) {
        return (body, true);
    }

    (package_body(clean_class), false)
}

pub fn is_native_class(class_name: &str) -> bool {
    let clean = common::clean_class_name(class_name);
    match clean.as_bytes().first() {
        Some(b'j') => (clean.starts_with("java/") && !clean.starts_with("java/text/")) || clean.starts_with("javax/"),
        Some(b'o') => clean.starts_with("org/w3c/dom/") || clean.starts_with("org/xml/sax/"),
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
    if let Ok(cache) = vm.receiver_belongs_cache.try_borrow()
        && let Some(entries) = cache.get(&key_hash) {
        for entry in entries {
            if entry.0 == receiver_class && entry.1 == clean_class {
                return entry.2;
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
    sig.rsplit('(').next().is_some_and(|params| {
        let params = params.split(')').next().unwrap_or("");
        params.rfind('[').is_some_and(|i| params[i..].ends_with(';') || params.len() - i == 2)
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

    if let Some((want_static, overloads)) = sensitive_overload(clean_class, method_name)
        && (is_static != want_static || !overloads.contains(&sig)) {
        return Err(format!("java.lang.NoSuchMethodError: {}.{}{}", clean_class.replace('/', "."), method_name, sig));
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
    let route_started = vm.profiling.then(std::time::Instant::now);
    let clean_class = common::clean_class_name(class_name);
    if sig.is_none() && !is_static {
        let receiver_id = args.first().copied().unwrap_or(0);
        if receiver_id != 0 && !receiver_matches_native_class(vm, clean_class, receiver_id) {
            return Err(format!("java.lang.IncompatibleClassChangeError: receiver is not a {}", clean_class.replace('/', ".")));
        }
    }
    validate_dispatch(vm, clean_class, method_name, sig, is_static, args)?;

    let body = resolve_native_body(clean_class, method_name, sig, is_static);
    let mut identity = NativeIdentity::new(clean_class, method_name, shorty, sig, is_static);
    identity.generation = vm.cache_tag;
    if vm.profiling { invoke_native_body::<true>(vm, &identity, args, body, false, route_started) } else { invoke_native_body::<false>(vm, &identity, args, body, false, route_started) }
}

// Static half of native validation, resolved once when the target
// is baked: signature slots, overload table, sensitive-overload
// table, and the one registered body for the declaring identity.
// Everything here depends only on class, method, signature and
// static-ness. A reference that fails any of it bakes expected_args
// as u32::MAX and keeps taking full validation, so forged
// references keep their exact errors.
pub(crate) fn registered_native_dispatch(clean_class: &str, method_name: &str, sig: Option<&str>, is_static: bool) -> (NativeBodyFn, u32, bool, bool) {
    let (body, exact_body) = resolve_native_body_exact(clean_class, method_name, sig, is_static);
    let Some(sig) = sig else {
        return (body, u32::MAX, false, exact_body);
    };

    let Some(slots) = sig_param_slots(sig) else {
        return (body, u32::MAX, false, exact_body);
    };

    if crate::vm::validate_native_dispatch(clean_class, method_name, Some(sig), is_static).is_err() {
        return (body, u32::MAX, false, exact_body);
    }

    if let Some((want_static, overloads)) = sensitive_overload(clean_class, method_name)
        && (is_static != want_static || !overloads.contains(&sig)) {
        return (body, u32::MAX, false, exact_body);
    }

    (body, (slots + usize::from(!is_static)) as u32, varargs_omitted(sig) || slots == 0, exact_body)
}

pub(crate) fn receiver_proven_at_bake(vm: &Vm, clean_class: &str, receiver_id: u32) -> bool {
    receiver_id != 0 && receiver_belongs_to(vm, receiver_id, clean_class)
}

#[inline(always)]
pub fn invoke_native_target<const PROFILING: bool>(vm: &mut Vm, target: &crate::vm::NativeTarget, args: &[u32]) -> Result<Option<u64>, String> {
    if !PROFILING
        && target.generation == vm.cache_tag
        && (args.len() as u32 == target.expected_args() || (target.allow_short_args() && args.len() as u32 + 1 == target.expected_args()))
        && (target.is_static || target.receiver_class_id != 0)
    {
        vm.sandbox_gate(target.identity.class, target.identity.method, target.identity.sig, target.identity.is_static, args, true);
        return match (target.body)(vm, target.identity, args, if target.receiver_exact() { 1 << 32 } else { 0 }) {
            Err(e) if e == UNIMPLEMENTED => native_fallthrough(vm, target.identity, args),
            res => res,
        };
    }

    let route_started = PROFILING.then(std::time::Instant::now);
    let expected = target.expected_args() as usize;
    let count_ok = args.len() == expected || (target.allow_short_args() && args.len() + 1 == expected);
    if target.expected_args() == u32::MAX || target.generation != vm.cache_tag || !count_ok {
        return invoke_native(vm, target.class, target.method, target.shorty, target.sig, target.is_static, args);
    }

    let clean_class = common::clean_class_name(target.class);
    let mut receiver_exact = false;
    if !target.is_static {
        let receiver_id = args.first().copied().unwrap_or(0);
        if receiver_id != 0 {
            if target.receiver_class_id != 0 {
                // The callsite or callback guard already matched
                // this receiver class id at resolution.
                receiver_exact = target.receiver_exact();
            } else {
                let class_id = vm.heap.class_id(receiver_id);
                receiver_exact = class_id != 0 && class_id == target.declaring_class_id;
                let cached = target.receiver_ok.load(std::sync::atomic::Ordering::Relaxed);
                if class_id == 0 || cached != class_id as u64 {
                    if !receiver_belongs_to(vm, receiver_id, clean_class) {
                        return Err(format!(
                            "java.lang.IncompatibleClassChangeError: {}.{} receiver is not a {}",
                            clean_class.replace('/', "."),
                            target.method,
                            clean_class.replace('/', ".")
                        ));
                    }

                    if class_id != 0 {
                        target.receiver_ok.store(class_id as u64, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            }
        }
    }

    invoke_native_body::<PROFILING>(vm, target.identity, args, target.body, receiver_exact, route_started)
}

#[inline(always)]
fn invoke_native_body<const PROFILING: bool>(
    vm: &mut Vm,
    identity: &NativeIdentity,
    args: &[u32],
    body: NativeBodyFn,
    receiver_exact: bool,
    route_started: Option<std::time::Instant>,
) -> Result<Option<u64>, String> {
    if PROFILING {
        vm.profiler.native_invocations += 1;
        vm.profiler.native_target_invocations += 1;
        *vm.profiler.native_counts.entry((identity.class.to_string(), identity.method.to_string())).or_default() += 1;
    }

    vm.sandbox_gate(identity.class, identity.method, identity.sig, identity.is_static, args, true);

    if let Some(route_started) = route_started {
        vm.profiler.native_setup_ns += route_started.elapsed().as_nanos() as u64;
        vm.profiler.native_timed_calls += 1;
    }

    let body_started = route_started.map(|_| std::time::Instant::now());
    let result = body(vm, identity, args, if receiver_exact { 1 << 32 } else { 0 });
    if let Some(body_started) = body_started {
        vm.profiler.native_body_ns += body_started.elapsed().as_nanos() as u64;
    }

    match result {
        Err(e) if e == UNIMPLEMENTED => native_fallthrough(vm, identity, args),
        res => res,
    }
}

// Declaring-ancestor resolution: dispatch identity is the receiver
// or reference class, but the arm that implements an inherited
// method is keyed on the ancestor that declares it. When the
// identity class has no arm, walk registry parents in Java dispatch
// order (superclass chain first, then interfaces) and run the first
// ancestor body that handles the method, receiver unchanged. One
// body, one route; the retry only runs on the cold miss path.
// Constructors are excluded: their semantics are exact-class and an
// ancestor constructor arm takes different arguments.
fn ancestor_identities(clean_class: &str) -> Vec<&'static str> {
    let mut chain: Vec<&'static str> = Vec::new();
    let mut curr = clean_class;
    for _ in 0..32 {
        let parents = common::native_parents(curr);
        let Some(&superclass) = parents.first() else {
            break;
        };

        if chain.contains(&superclass) {
            break;
        }

        chain.push(superclass);
        curr = superclass;
    }

    let mut ordered = chain.clone();
    let mut queue: Vec<&'static str> = Vec::new();
    for class in std::iter::once(clean_class).chain(chain.iter().copied()) {
        for parent in common::native_parents(class).iter().skip(1) {
            queue.push(parent);
        }
    }

    let mut index = 0;
    while index < queue.len() {
        let iface = queue[index];
        index += 1;
        if ordered.contains(&iface) {
            continue;
        }

        ordered.push(iface);
        for parent in common::native_parents(iface) {
            queue.push(parent);
        }
    }

    ordered
}

fn ancestor_body_result(vm: &mut Vm, identity: &NativeIdentity, args: &[u32]) -> Option<Result<Option<u64>, String>> {
    if identity.method == "<clinit>" {
        return None;
    }

    // Constructors retry ancestors only through the loop below,
    // which requires the ancestor arm to handle the exact same
    // signature. That models the super(...) call with identical
    // arguments initializing inherited state, for example
    // Properties() through Hashtable() and IOException(String)
    // through Exception(String). A subclass constructor whose
    // semantics differ needs its own arm; no same-signature
    // ancestor arm means visible failure, never silent success.

    for ancestor in ancestor_identities(identity.class) {
        // Object arms for these names are plainer than the fallthrough
        // Object semantics below, which know receiver-specific forms
        // such as Attributes$Name.toString. Non-Object ancestors
        // still win, they carry the real override.
        // Enum.valueOf(Class, String) must not serve the synthetic
        // subclass valueOf(String) with shifted arguments; the
        // fallthrough resolves that against the identity class.
        if ancestor == "java/lang/Enum"
            && identity.method == "valueOf"
            && identity.sig.is_some_and(|sig| sig.starts_with("(Ljava/lang/String;)"))
        {
            continue;
        }

        if ancestor == "java/lang/Object"
            && matches!(identity.method, crate::vm::METHOD_HASH_CODE | crate::vm::METHOD_EQUALS | crate::vm::METHOD_TO_STRING | "getClass" | "wait" | "notify" | "notifyAll")
        {
            continue;
        }

        vm.sandbox_gate(ancestor, identity.method, identity.sig, identity.is_static, args, false);
        let body = resolve_native_body(ancestor, identity.method, identity.sig, identity.is_static);
        let mut ancestor_identity = *identity;
        ancestor_identity.class = ancestor;
        ancestor_identity.declaring_class_id = 0;
        match body(vm, &ancestor_identity, args, 0) {
            Err(e) if e == UNIMPLEMENTED => continue,
            res => return Some(res),
        }
    }

    None
}

// Intentional optional-probe exceptions to visible failure. Empty:
// Stage 1 found no harmless probe in supported tools. A future entry
// is one exact identity (class, method, signature, is_static) with a
// reason here and a COMPATIBILITY.md entry, still counted in the
// --report-unimplemented summary. No package-wide or name-only entry.
const UNIMPLEMENTED_ALLOWLIST: &[(&str, &str, &str, bool)] = &[];

fn unimplemented_error(vm: &mut Vm, identity: &NativeIdentity) -> Result<Option<u64>, String> {
    vm.report_unimplemented_native(identity.class, identity.method, identity.sig, identity.shorty);

    let allowlisted = identity.sig.is_some_and(|sig| {
        UNIMPLEMENTED_ALLOWLIST.iter().any(|(class, method, allow_sig, is_static)| {
            *class == identity.class && *method == identity.method && *allow_sig == sig && *is_static == identity.is_static
        })
    });
    if allowlisted {
        let ret = identity.shorty.chars().next().unwrap_or('V');
        return if ret == 'V' { Ok(None) } else { Ok(Some(0)) };
    }

    Err(format!(
        "java.lang.UnsatisfiedLinkError: dalvikvm: unimplemented native {}.{}{}",
        identity.class.replace('/', "."),
        identity.method,
        identity.sig.unwrap_or(identity.shorty)
    ))
}

#[cold]
pub(crate) fn native_fallthrough(
    vm: &mut Vm,
    identity: &NativeIdentity,
    args: &[u32],
) -> Result<Option<u64>, String> {
    let clean_class = identity.class;
    let method_name = identity.method;
    if vm.profiling {
        vm.profiler.native_fallthroughs += 1;
    }

    if let Some(res) = ancestor_body_result(vm, identity, args) {
        return res;
    }

    match method_name {
        // Constructors and class initializers fail like any other
        // unimplemented native. Static-init failure reaches guest
        // code wrapped in ExceptionInInitializerError by class-init
        // machinery, and the class stays erroneous after it.
        "<init>" | "<clinit>" => unimplemented_error(vm, identity),

        crate::vm::METHOD_HASH_CODE => lang::object_hash_code(vm, identity, args, 0),

        crate::vm::METHOD_EQUALS => lang::object_equals(vm, identity, args, 0),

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

            if clean_class == "java/util/jar/Attributes$Name"
                && let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id)
                && let Some(&name_id) = fields.get(crate::vm::FIELD_NAME) {
                return Ok(Some(name_id as u64));
            }

            let s = format!("{}@{:x}", clean_class.replace('/', "."), this_id);
            let id = vm.heap.alloc_string(&s);

            Ok(Some(id as u64))
        }

        "getClass" => lang::object_get_class(vm, identity, args, 0),

        "ordinal" => {
            let this_id = args.first().copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id)
                && let Some(&ord) = fields.get(crate::vm::FIELD_ORDINAL) {
                return Ok(Some(ord as u64));
            }

            unimplemented_error(vm, identity)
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

            unimplemented_error(vm, identity)
        }

        "valueOf" if identity.sig.is_some_and(|sig| sig.starts_with("(Ljava/lang/String;)")) => {
            // Synthetic enum valueOf(String) on a seeded JDK enum:
            // resolve the constant on the identity class itself.
            let name_id = args.first().copied().unwrap_or(0);
            if name_id == 0 {
                return Err("java.lang.NullPointerException".to_string());
            }
            let name = vm.heap.get_string(name_id).unwrap_or("").to_string();
            let desc = format!("L{};", clean_class);
            let val = vm.get_static_field(&desc, &name);
            if val != 0 {
                return Ok(Some(val));
            }
            if vm.enum_values.contains_key(&desc) {
                return Err(format!(
                    "java.lang.IllegalArgumentException: No enum constant {}.{}",
                    clean_class.replace(['/', '$'], "."),
                    name
                ));
            }
            unimplemented_error(vm, identity)
        }

        _ => unimplemented_error(vm, identity),
    }
}
