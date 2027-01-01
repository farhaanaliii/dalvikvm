pub mod annotation;
pub mod invoke;
pub mod primitives;
pub mod reflect;
pub mod string;

use crate::interp::invoke_instance_method;
use crate::native::common::{field_u32, to_i8_vec};
use crate::native::call::NativeCall;
use crate::vm::{ArrayData, DalvikObject, Vm};
use crate::native::common::clean_class_name;

// Native implementation state stored in the same field map as guest
// fields. Reflection must never hand these to guest code on a native
// class: they are cipher keys, IVs, SecureRandom state, and socket
// handles. A dex-defined class may legitimately declare a field with
// one of these names; that field is guest state and stays accessible.
pub(crate) fn is_protected_native_field(name: &str) -> bool {
    matches!(name, "handle" | crate::vm::FIELD_SOCKET_HANDLE | crate::vm::FIELD_KEY | "iv" | "sr_state")
}

pub(crate) fn class_defined_in_dex(vm: &Vm, class_desc: &str) -> bool {
    vm.dex_files.iter().any(|dex| dex.find_class(class_desc).is_some())
}

// Resolve a guest-supplied binary class name to a descriptor, or None
// when the class does not exist here. A class exists only when a dex
// defines it or the native registry implements/models it; any other
// name, java/* included, fails closed instead of minting a class
// object for a class that is not there. Array names ("[I",
// "[Ljava.lang.String;") are accepted only when allow_array is set
// (Class.forName, not ClassLoader.loadClass) and the component exists.
fn resolve_class_name(vm: &Vm, name: &str, allow_array: bool) -> Option<String> {
    if name.starts_with('[') {
        if !allow_array {
            return None;
        }

        let dims = name.bytes().take_while(|&b| b == b'[').count();
        let component = &name[dims..];
        if component.len() == 1 && matches!(component.as_bytes()[0], b'Z' | b'B' | b'C' | b'S' | b'I' | b'J' | b'F' | b'D') {
            return Some(name.to_string());
        }

        let inner = component.strip_prefix('L')?.strip_suffix(';')?;
        let clean = inner.replace('.', "/");
        if !class_exists(vm, &clean) {
            return None;
        }

        return Some(format!("{}L{};", "[".repeat(dims), clean));
    }

    if name.is_empty() || name.contains([';', '[', ']']) {
        return None;
    }

    let clean = name.replace('.', "/");
    if clean.split('/').any(|part| part.is_empty()) || !class_exists(vm, &clean) {
        return None;
    }

    Some(format!("L{};", clean))
}

fn class_exists(vm: &Vm, clean: &str) -> bool {
    crate::native::registry::is_known_native_class(clean) || class_defined_in_dex(vm, &format!("L{};", clean))
}

// Native classes that implement Cloneable but have no native_parents
// entry to prove it. Collections mostly prove it through that table.
fn native_cloneable(clean: &str) -> bool {
    matches!(clean,
        "java/util/Date" | "java/util/Calendar" | "java/util/GregorianCalendar"
            | "java/util/Locale" | "java/util/BitSet" | "java/util/EnumSet"
            | "java/util/EnumMap" | "java/util/IdentityHashMap" | "java/util/WeakHashMap"
            | "java/util/Properties" | "java/util/PriorityQueue" | "java/util/TimeZone"
            | "java/util/AbstractMap$SimpleEntry" | "java/util/jar/Attributes"
            | "java/util/jar/Manifest" | "java/util/zip/ZipEntry"
            | "java/security/Provider" | "java/security/MessageDigest"
            | "java/security/Signature" | "javax/crypto/Mac"
            | "java/text/Format" | "java/text/DateFormat" | "java/text/SimpleDateFormat"
            | "java/text/NumberFormat" | "java/text/DecimalFormat"
            | "java/text/MessageFormat" | "java/text/ChoiceFormat"
            | "java/text/DateFormatSymbols" | "java/text/DecimalFormatSymbols"
            | "android/os/Bundle" | "android/content/Intent")
}

// Modifiers for native classes with no dex definition. Interface and
// abstract shapes must be truthful: reflective construction code
// (serializers, DI) branches on isInterface/isAbstract, and a false
// answer sends it down a constructor path that cannot work.
pub(crate) fn native_class_modifiers(clean: &str) -> u32 {
    const PUBLIC: u32 = 0x0001;
    const ABSTRACT: u32 = 0x0400;
    const INTERFACE: u32 = 0x0200;
    const FINAL: u32 = 0x0010;
    if matches!(clean,
        "java/lang/Comparable" | "java/lang/CharSequence" | "java/lang/Iterable"
        | "java/lang/Cloneable" | "java/lang/Runnable" | "java/io/Serializable"
        | "java/io/Closeable" | "java/io/Flushable" | "java/lang/AutoCloseable"
        | "java/lang/Appendable" | "java/lang/Readable" | "java/util/Collection"
        | "java/util/List" | "java/util/Set" | "java/util/SortedSet"
        | "java/util/NavigableSet" | "java/util/Map" | "java/util/SortedMap"
        | "java/util/NavigableMap" | "java/util/Queue" | "java/util/Deque"
        | "java/util/Iterator" | "java/util/ListIterator" | "java/util/Enumeration"
        | "java/util/Comparator" | "java/util/RandomAccess" | "java/util/Observer"
        | "java/util/Map$Entry" | "java/lang/reflect/Type" | "java/lang/reflect/ParameterizedType"
        | "java/lang/reflect/TypeVariable" | "java/lang/reflect/WildcardType"
        | "java/lang/reflect/GenericArrayType" | "java/lang/reflect/AnnotatedElement"
        | "java/lang/reflect/Member" | "java/lang/reflect/GenericDeclaration"
        | "java/lang/annotation/Annotation" | "java/lang/invoke/TypeDescriptor"
        | "java/util/concurrent/Callable" | "java/util/concurrent/Future"
        | "java/util/concurrent/Executor" | "java/util/concurrent/ExecutorService"
        | "java/util/concurrent/ScheduledExecutorService" | "java/util/concurrent/BlockingQueue"
        | "java/util/concurrent/BlockingDeque" | "java/util/concurrent/ConcurrentMap"
        | "java/util/concurrent/ConcurrentNavigableMap" | "java/util/concurrent/Lock"
        | "java/util/concurrent/locks/Lock" | "java/util/concurrent/locks/Condition"
        | "java/util/concurrent/locks/ReadWriteLock" | "java/util/function/Function"
        | "java/util/function/Supplier" | "java/util/function/Consumer"
        | "java/util/function/Predicate" | "java/util/function/BiFunction"
        | "java/util/function/BiConsumer" | "java/util/function/BiPredicate"
        | "java/util/function/UnaryOperator" | "java/util/function/BinaryOperator"
        | "java/util/function/IntFunction" | "java/util/function/ToIntFunction"
        | "java/util/function/ToLongFunction" | "java/util/function/ToDoubleFunction"
        | "java/util/stream/Stream" | "java/util/stream/IntStream"
        | "java/util/stream/LongStream" | "java/util/stream/DoubleStream"
        | "java/util/stream/BaseStream" | "java/util/Spliterator"
        | "java/nio/file/Path" | "java/nio/file/Watchable" | "java/nio/channels/Channel"
        | "java/nio/channels/ByteChannel" | "java/nio/channels/ReadableByteChannel"
        | "java/nio/channels/WritableByteChannel" | "java/net/SocketOption"
        | "java/security/Key" | "java/security/PublicKey" | "java/security/PrivateKey"
        | "java/sql/Connection" | "java/sql/Statement"
        | "java/sql/PreparedStatement" | "java/sql/ResultSet" | "java/sql/Driver"
        | "javax/net/ssl/TrustManager" | "javax/net/ssl/KeyManager"
        | "javax/net/ssl/HostnameVerifier"
        | "java/lang/ProcessHandle" | "java/time/temporal/Temporal"
        | "java/time/temporal/TemporalAccessor" | "java/time/temporal/TemporalAdjuster"
        | "java/time/chrono/ChronoLocalDate" | "java/time/chrono/ChronoLocalDateTime"
        | "java/time/chrono/ChronoZonedDateTime" | "java/util/EventListener"
        | "java/beans/PropertyChangeListener" | "java/lang/Thread$UncaughtExceptionHandler"
    ) {
        return PUBLIC | ABSTRACT | INTERFACE;
    }
    if matches!(clean,
        "java/lang/Number" | "java/lang/Enum" | "java/lang/Record"
        | "java/util/AbstractCollection" | "java/util/AbstractList"
        | "java/util/AbstractSet" | "java/util/AbstractMap" | "java/util/AbstractQueue"
        | "java/util/AbstractSequentialList" | "java/io/InputStream" | "java/io/OutputStream"
        | "java/io/Reader" | "java/io/Writer" | "java/lang/reflect/AccessibleObject"
        | "java/lang/reflect/Executable" | "java/lang/ClassLoader"
        | "java/text/Format" | "java/text/DateFormat" | "java/text/NumberFormat"
        | "java/util/Calendar" | "java/util/TimeZone" | "java/nio/Buffer"
        | "java/nio/ByteBuffer" | "java/nio/CharBuffer" | "java/nio/IntBuffer"
        | "java/nio/LongBuffer" | "java/nio/ShortBuffer" | "java/nio/FloatBuffer"
        | "java/nio/DoubleBuffer" | "java/security/MessageDigest"
        | "java/security/Signature" | "javax/crypto/Mac" | "javax/crypto/Cipher"
        | "java/lang/invoke/MethodHandle" | "java/lang/invoke/CallSite"
        | "java/security/cert/Certificate" | "javax/net/SocketFactory"
        | "javax/net/ssl/SSLSocketFactory" | "javax/net/ServerSocketFactory"
    ) {
        return PUBLIC | ABSTRACT;
    }
    if matches!(clean,
        "java/lang/String" | "java/lang/Integer" | "java/lang/Long"
        | "java/lang/Boolean" | "java/lang/Byte" | "java/lang/Short"
        | "java/lang/Character" | "java/lang/Float" | "java/lang/Double"
        | "java/lang/Math" | "java/lang/StrictMath" | "java/lang/System"
        | "java/lang/Runtime" | "java/lang/ProcessBuilder" | "sun/misc/Unsafe"
    ) {
        return PUBLIC | FINAL;
    }
    PUBLIC
}

// True when the class hierarchy proves Cloneable: a dex class or any
// ancestor implements it, or a native ancestor is Cloneable. The walk
// mixes dex definitions with the native parent table, so a dex class
// extending ArrayList or WeakReference is judged by the real chain.
fn hierarchy_is_cloneable(vm: &Vm, clean: &str) -> bool {
    let walk = crate::native::common::HierarchyWalk { interfaces: true, native_parents: true, object_fallback: false, limit: Some(128), check_seen_first: false };
    crate::native::common::walk_hierarchy(vm, clean, walk, |cur, _| cur == "java/lang/Cloneable" || native_cloneable(cur))
}

fn hierarchy_is_known(vm: &Vm, clean: &str) -> bool {
    class_defined_in_dex(vm, &format!("L{};", clean))
        || !crate::native::common::native_parents(clean).is_empty()
        || crate::native::registry::is_known_native_class(clean)
        || clean.starts_with("java/")
        || clean.starts_with("javax/")
        || clean.starts_with("android/")
        || clean.starts_with("sun/")
        || clean.starts_with("com/sun/")
}

// A protected field name is native state unless a dex class in the
// chain declares a field with that name, in which case it is guest
// state. "native" holds a zip native-resource id the same way.
fn has_native_state_field(vm: &Vm, clean: &str, fields: &crate::vm::InstanceFields) -> bool {
    let present: Vec<&str> = ["handle", crate::vm::FIELD_SOCKET_HANDLE, crate::vm::FIELD_KEY, "iv", "sr_state", "native"]
        .into_iter()
        .filter(|name| fields.get(name).is_some())
        .collect();
    if present.is_empty() {
        return false;
    }

    let walk = crate::native::common::HierarchyWalk { interfaces: false, native_parents: false, object_fallback: false, limit: Some(128), check_seen_first: true };
    let guest_declared = crate::native::common::walk_hierarchy(vm, clean, walk, |_, dex_def| {
        let Some((dex, def)) = dex_def else {
            return false;
        };

        def.instance_fields.iter().chain(def.static_fields.iter()).any(|f| {
            matches!(dex.get_field(f.field_idx), Some((_, _, fname)) if present.contains(&fname))
        })
    });

    !guest_declared
}

fn dex_class_chain(vm: &Vm, class_desc: &str, declared_only: bool) -> Vec<String> {
    let mut chain = Vec::new();
    let mut current = class_desc.to_string();
    loop {
        if chain.contains(&current) || chain.len() > 64 {
            break;
        }

        let superclass = vm.dex_files.iter().find_map(|dex| {
            let def = dex.find_class(&current)?;
            if def.superclass_idx == u32::MAX {
                return Some(String::new());
            }

            Some(dex.get_type_name(def.superclass_idx).unwrap_or("").to_string())
        });

        match superclass {
            Some(super_desc) => {
                chain.push(current);
                if declared_only || super_desc.is_empty() {
                    break;
                }

                current = super_desc;
            }
            None => break,
        }
    }

    chain
}

// Split a method signature into parameter descriptors and the return
// descriptor, for reflection metadata on native methods.
fn parse_sig_params_ret(sig: &str) -> (Vec<String>, String) {
    let bytes = sig.as_bytes();
    let mut params = Vec::new();
    let mut i = 1usize;
    while i < bytes.len() && bytes[i] != b')' {
        let start = i;
        while i < bytes.len() && bytes[i] == b'[' {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'L' {
            while i < bytes.len() && bytes[i] != b';' {
                i += 1;
            }
            i += 1;
        } else {
            i += 1;
        }
        params.push(sig[start..i].to_string());
    }
    (params, sig[i + 1..].to_string())
}

fn normalize_resource_path(path: &str) -> Option<String> {
    let cleaned = path.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for part in cleaned.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }

    if parts.is_empty() {
        return None;
    }

    Some(parts.join("/"))
}

fn guest_exit(ctx: &mut NativeCall, code: i32) -> Option<Result<Option<u64>, String>> {
    use std::io::Write;

    if ctx.vm.exit_behavior == crate::vm::ExitBehavior::Throw {
        ctx.vm.requested_exit_code = Some(code);
        return Some(Err(format!("java.lang.SecurityException: exit({}) blocked by embedder exit behavior", code)));
    }

    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    if code != 0 {
        eprintln!("[dalvikvm] System.exit({}) called from:\n{}", code, ctx.vm.format_stack_trace());
        if let Some(ex_id) = ctx.vm.caught_exception {
            eprintln!("[dalvikvm] Last caught exception:");
            eprint!("{}", ctx.vm.format_exception(ex_id));
        }
    }

    ctx.vm.print_unimplemented_natives_summary();
    ctx.vm.print_profile();
    std::process::exit(code);
}

// ThreadLocal storage lives on the current Thread instance, keyed by
// the ThreadLocal object id. A separate presence marker distinguishes
// "set to null" from "never set", so initialValue runs once per
// thread until remove. Values are ordinary instance fields, so GC
// roots them through the thread object.
fn thread_local_value_key(local_id: u32) -> String {
    format!("_tlv_{}", local_id)
}

fn thread_local_present_key(local_id: u32) -> String {
    format!("_tlp_{}", local_id)
}

fn thread_local_set(vm: &mut Vm, local_id: u32, value: u32) {
    let thread_id = vm.current_thread_object();
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(thread_id) {
        fields.insert(thread_local_value_key(local_id), value);
        fields.insert(thread_local_present_key(local_id), 1);
    }
}

// Copy inheritable values from the current thread into a child thread
// being started, applying childValue on each InheritableThreadLocal.
fn inherit_thread_locals(vm: &mut Vm, child_id: u32) -> Result<(), String> {
    let parent_id = vm.current_thread_object();
    if parent_id == child_id {
        return Ok(());
    }
    let entries: Vec<(u32, u32)> = match vm.heap.get(parent_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.iter()
            .filter_map(|(name, &value)| {
                let local_id: u32 = name.strip_prefix("_tlv_")?.parse().ok()?;
                Some((local_id, value))
            })
            .collect(),
        _ => Vec::new(),
    };
    for (local_id, value) in entries {
        let inheritable = field_u32(vm, local_id, "_tl_inheritable") != 0;
        if !inheritable {
            continue;
        }
        // A throwing childValue is visible, never silently replaced
        // with the parent value.
        let child_value = invoke_instance_method(vm, local_id, "childValue", &[value])? as u32;
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(child_id) {
            fields.insert(thread_local_value_key(local_id), child_value);
            fields.insert(thread_local_present_key(local_id), 1);
        }
    }
    Ok(())
}

// The single Unsafe instance, seeded into the theUnsafe static slot
// so reflective Field.get and getUnsafe() agree on identity.
pub(crate) fn unsafe_instance(vm: &mut Vm) -> u32 {
    let existing = vm.get_static_field("Lsun/misc/Unsafe;", "theUnsafe") as u32;
    if existing != 0 {
        return existing;
    }
    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Lsun/misc/Unsafe;"),
        fields: crate::hash::InternalMap::default().into(),
    });
    vm.set_static_field("Lsun/misc/Unsafe;", "theUnsafe", id as u64);
    id
}


// Unsafe field access by offset. Offsets are opaque tokens: the hash
// of declaring class plus field name, registered on the Unsafe
// instance against "declaring\0name\0type\0mods" so get/put/CAS by
// offset resolve back to the real field and read/write through the
// same layout-aware path as reflection. Array bases use a fixed
// 16-byte base offset and element-size scale. An offset that was
// never registered fails by name, never a guessed field.
fn unsafe_register_offset(ctx: &mut NativeCall, field_id: u32) -> Result<u64, String> {
    let (name, dclass, type_desc, mods) = reflect::field_info(ctx.vm, field_id);
    if name.is_empty() {
        return Err("java.lang.NullPointerException: field offset".to_string());
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in dclass.bytes().chain([0]).chain(name.bytes()) {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let offset = hash | 1;
    let record = format!("{dclass}\0{name}\0{type_desc}\0{mods}");
    let record_id = ctx.vm.heap.alloc_string(&record);
    let this_id = ctx.this();
    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
        fields.insert(format!("_unsafe_off_{offset}"), record_id);
    }
    Ok(offset)
}

fn unsafe_field_for_offset(ctx: &NativeCall, offset: u64) -> Option<(String, String, String, u32)> {
    let record_id = field_u32(ctx.vm, ctx.this(), &format!("_unsafe_off_{offset}"));
    let record = ctx.vm.heap.get_string(record_id)?;
    let mut parts = record.split('\0');
    let dclass = parts.next()?.to_string();
    let name = parts.next()?.to_string();
    let type_desc = parts.next().unwrap_or("").to_string();
    let mods = parts.next().and_then(|m| m.parse().ok()).unwrap_or(0);
    Some((name, dclass, type_desc, mods))
}

fn unsafe_array_scale(elem: &str) -> u64 {
    match elem {
        "Z" | "B" => 1,
        "C" | "S" => 2,
        "J" | "D" => 8,
        _ => 4,
    }
}

// Read (low, high) at base+offset. Base is an instance, a Class
// object for statics, or an array.
fn unsafe_read(ctx: &mut NativeCall, base_id: u32, offset: u64) -> Result<(u32, u32), String> {
    if base_id == 0 {
        return Err("java.lang.NullPointerException: Unsafe base".to_string());
    }
    if let Some(DalvikObject::Array { element_type, data }) = ctx.vm.heap.get(base_id).cloned() {
        let elem = element_type.trim_start_matches('[');
        let scale = unsafe_array_scale(elem);
        if offset < 16 || !(offset - 16).is_multiple_of(scale) {
            return Err(format!("java.lang.IllegalArgumentException: Unsafe array offset {offset}"));
        }
        let idx = ((offset - 16) / scale) as usize;
        if idx >= data.len() {
            return Err("java.lang.IndexOutOfBoundsException: Unsafe array offset".to_string());
        }
        return Ok(match &data {
            ArrayData::Boolean(v) => (v[idx] as u32, 0),
            ArrayData::Byte(v) => (v[idx] as i32 as u32, 0),
            ArrayData::Char(v) => (v[idx] as u32, 0),
            ArrayData::Short(v) => (v[idx] as i32 as u32, 0),
            ArrayData::Int(v) => (v[idx] as u32, 0),
            ArrayData::Float(v) => (v[idx].to_bits(), 0),
            ArrayData::Long(v) => (v[idx] as u32, (v[idx] >> 32) as u32),
            ArrayData::Double(v) => (v[idx].to_bits() as u32, (v[idx].to_bits() >> 32) as u32),
            ArrayData::Object(v) => (v[idx], 0),
        });
    }
    let (name, dclass, _type_desc, mods) = unsafe_field_for_offset(ctx, offset)
        .ok_or_else(|| format!("java.lang.IllegalArgumentException: unregistered Unsafe offset {offset}"))?;
    let is_class_base = matches!(ctx.vm.heap.get(base_id), Some(DalvikObject::Class(_)));
    let obj_id = if is_class_base { 0 } else { base_id };
    let mods = if is_class_base { mods | 0x0008 } else { mods };
    Ok(reflect::read_field_val(ctx.vm, obj_id, &name, &dclass, mods))
}

fn unsafe_write(ctx: &mut NativeCall, base_id: u32, offset: u64, low: u32, high: u32, is_wide: bool) -> Result<(), String> {
    if base_id == 0 {
        return Err("java.lang.NullPointerException: Unsafe base".to_string());
    }
    if let Some(DalvikObject::Array { element_type, .. }) = ctx.vm.heap.get(base_id).cloned() {
        let elem = element_type.trim_start_matches('[').to_string();
        let scale = unsafe_array_scale(&elem);
        if offset < 16 || !(offset - 16).is_multiple_of(scale) {
            return Err(format!("java.lang.IllegalArgumentException: Unsafe array offset {offset}"));
        }
        let idx = ((offset - 16) / scale) as usize;
        if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get_mut(base_id) {
            if idx >= data.len() {
                return Err("java.lang.IndexOutOfBoundsException: Unsafe array offset".to_string());
            }
            match data {
                ArrayData::Boolean(v) => v[idx] = (low != 0) as u8,
                ArrayData::Byte(v) => v[idx] = low as i8,
                ArrayData::Char(v) => v[idx] = low as u16,
                ArrayData::Short(v) => v[idx] = low as i16,
                ArrayData::Int(v) => v[idx] = low as i32,
                ArrayData::Float(v) => v[idx] = f32::from_bits(low),
                ArrayData::Long(v) => v[idx] = ((high as u64) << 32 | low as u64) as i64,
                ArrayData::Double(v) => v[idx] = f64::from_bits((high as u64) << 32 | low as u64),
                ArrayData::Object(v) => v[idx] = low,
            }
        }
        return Ok(());
    }
    let (name, dclass, _type_desc, mods) = unsafe_field_for_offset(ctx, offset)
        .ok_or_else(|| format!("java.lang.IllegalArgumentException: unregistered Unsafe offset {offset}"))?;
    let is_class_base = matches!(ctx.vm.heap.get(base_id), Some(DalvikObject::Class(_)));
    let obj_id = if is_class_base { 0 } else { base_id };
    let mods = if is_class_base { mods | 0x0008 } else { mods };
    reflect::write_field_val(ctx.vm, reflect::FieldWrite { obj_id, fname: &name, dclass: &dclass, mods, low, high, is_wide });
    Ok(())
}

fn unsafe_invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    let method = ctx.method;
    match method {
        "objectFieldOffset" | "staticFieldOffset" => {
            let field_id = ctx.arg(1);
            Some(match unsafe_register_offset(ctx, field_id) {
                Ok(offset) => ctx.ok_val(offset),
                Err(e) => Err(e),
            })
        }
        "staticFieldBase" => {
            let field_id = ctx.arg(1);
            let (_name, dclass, _type_desc, _mods) = reflect::field_info(ctx.vm, field_id);
            if dclass.is_empty() {
                return Some(Err("java.lang.NullPointerException: staticFieldBase".to_string()));
            }
            let id = ctx.vm.heap.alloc(DalvikObject::Class(dclass));
            Some(ctx.ok_val(id as u64))
        }
        "arrayBaseOffset" => Some(ctx.ok_val(16)),
        "arrayIndexScale" => {
            let class_id = ctx.arg(1);
            let scale = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(desc)) => unsafe_array_scale(desc.trim_start_matches('[')),
                _ => return Some(Err("java.lang.NullPointerException: arrayIndexScale".to_string())),
            };
            Some(ctx.ok_val(scale))
        }
        "addressSize" => Some(ctx.ok_val(8)),
        "pageSize" => Some(ctx.ok_val(4096)),
        "loadFence" | "storeFence" | "fullFence" => Some(ctx.ok_void()),
        _ if method.starts_with("get") || method.starts_with("put")
            || method.starts_with("compareAnd") || method.starts_with("getAnd") => {
            let base_id = ctx.arg(1);
            let offset = ctx.arg_u64(2);
            let wide = method.contains("Long") || method.contains("Double");
            let (low, high) = match unsafe_read(ctx, base_id, offset) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };
            let current = (low as u64) | ((high as u64) << 32);
            if method.starts_with("get") && !method.starts_with("getAnd") {
                let val = match method {
                    m if m.contains("Boolean") => (low != 0) as u64,
                    m if m.contains("Byte") => low as u8 as i8 as i64 as u64,
                    m if m.contains("Short") => low as u16 as i16 as i64 as u64,
                    m if m.contains("Char") => (low & 0xffff) as u64,
                    _ if wide => current,
                    _ => low as i32 as i64 as u64,
                };
                return Some(ctx.ok_val(val));
            }
            // Value argument follows base + offset (wide offset).
            let value_at = 4;
            let value = if wide { ctx.arg_u64(value_at) } else { ctx.arg(value_at) as u64 };
            if method.starts_with("put") {
                return Some(match unsafe_write(ctx, base_id, offset, value as u32, (value >> 32) as u32, wide) {
                    Ok(()) => ctx.ok_void(),
                    Err(e) => Err(e),
                });
            }
            if method.starts_with("compareAnd") {
                let expect = value;
                let update = if wide { ctx.arg_u64(value_at + 2) } else { ctx.arg(value_at + 1) as u64 };
                let matches = if wide { current == expect } else { low == expect as u32 };
                if matches && let Err(e) = unsafe_write(ctx, base_id, offset, update as u32, (update >> 32) as u32, wide) {
                    return Some(Err(e));
                }
                if method.contains("Exchange") {
                    return Some(ctx.ok_val(if wide { current } else { low as i32 as i64 as u64 }));
                }
                return Some(ctx.ok_bool(matches));
            }
            // getAndAdd / getAndSet
            let new_val = if method.contains("Add") {
                current.wrapping_add(value)
            } else {
                value
            };
            if let Err(e) = unsafe_write(ctx, base_id, offset, new_val as u32, (new_val >> 32) as u32, wide) {
                return Some(Err(e));
            }
            Some(ctx.ok_val(if wide { current } else { low as i32 as i64 as u64 }))
        }
        _ => None,
    }
}

pub fn invoke(ctx: &mut NativeCall, sub: u8) -> Option<Result<Option<u64>, String>> {
    let clean = clean_class_name(ctx.class);

    if sub != 0 {
        return match sub {
            1 => reflect::invoke(ctx),
            2 => string::invoke(ctx),
            _ => primitives::invoke(ctx),
        };
    }

    if clean.starts_with("java/lang/invoke/") {
        return invoke::invoke(ctx);
    }

    match (clean, ctx.method) {
        ("java/lang/Object", "<init>") | ("java/lang/Object", "<clinit>") => Some(object_init(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Package", "getName") => {
            Some(ctx.ok_val(field_u32(ctx.vm, ctx.arg(0), crate::vm::FIELD_NAME) as u64))
        }

        ("java/lang/Package", "getPackage") => {
            let mut fields = crate::hash::InternalMap::default();
            if let Some(&name_id) = ctx.args.first() {
                fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/Package;"),
                fields: fields.into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Object", crate::vm::METHOD_HASH_CODE) => Some(object_hash_code(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Object", crate::vm::METHOD_EQUALS) | ("java/lang/Class", crate::vm::METHOD_EQUALS) => {
            let a = ctx.arg(0);
            let b = ctx.arg(1);

            Some(ctx.ok_bool(a == b))
        }

        ("java/lang/Object", "getClass") => Some(object_get_class(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Object", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.arg(0);
            let class_name = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => {
                    clean_class_name(class_name).replace('/', ".")
                }
                Some(DalvikObject::String(_)) => "java.lang.String".to_string(),
                Some(DalvikObject::Array { element_type, .. }) => {
                    format!("[{}", element_type.replace('/', "."))
                }
                Some(DalvikObject::Class(_)) => "java.lang.Class".to_string(),
                _ => "java.lang.Object".to_string(),
            };

            let s = format!("{}@{:x}", class_name, this_id);
            let id = ctx.vm.heap.alloc_string(&s);

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Class", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.arg(0);
            let name = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) if desc.starts_with('[') => {
                    desc.replace('/', ".")
                }
                Some(DalvikObject::Class(desc)) => {
                    let clean = clean_class_name(desc);
                    match primitive_name(clean) {
                        Some(name) => name.to_string(),
                        None => clean.replace('/', "."),
                    }
                }
                _ => "java.lang.Object".to_string(),
            };

            let is_interface = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) => {
                    native_class_modifiers(clean_class_name(desc)) & 0x0200 != 0
                        || ctx.vm.dex_files.iter().any(|dex| {
                            dex.find_class(desc).is_some_and(|def| def.access_flags & 0x0200 != 0)
                        })
                }
                _ => false,
            };
            let s = if matches!(name.as_str(), "boolean" | "byte" | "char" | "short" | "int" | "long" | "float" | "double" | "void") || name.starts_with('[') {
                name
            } else if is_interface {
                format!("interface {}", name)
            } else {
                format!("class {}", name)
            };
            let id = ctx.vm.heap.alloc_string(&s);

            Some(ctx.ok_val(id as u64))
        }

        ("sun/misc/Unsafe", "getUnsafe") => {
            let id = unsafe_instance(ctx.vm);
            Some(ctx.ok_val(id as u64))
        }

        ("sun/misc/Unsafe", "allocateInstance") => {
            let class_id = ctx.arg(1);
            let class_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => return Some(Err("java.lang.NullPointerException: allocateInstance".to_string())),
            };
            let clean = clean_class_name(&class_desc).to_string();
            let mut flags = native_class_modifiers(&clean);
            for dex in &ctx.vm.dex_files {
                if let Some(def) = dex.find_class(&class_desc) {
                    flags = def.access_flags;
                    break;
                }
            }
            if class_desc.starts_with('[') || class_desc.len() == 1 || flags & 0x0600 != 0 {
                return Some(Err(format!(
                    "java.lang.InstantiationException: {}",
                    clean.replace('/', ".")
                )));
            }
            // No constructor, no field initializers: every field keeps
            // its default value until reflective writes land.
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(&class_desc),
                fields: crate::hash::InternalMap::default().into(),
            });
            ctx.vm.attach_layout(id);
            Some(ctx.ok_val(id as u64))
        }

        ("sun/misc/Unsafe", _) if ctx.method != "getUnsafe" && ctx.method != "allocateInstance" => unsafe_invoke(ctx),

        ("java/lang/Object", "clone") => {
            let this_id = ctx.arg(0);
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException: clone".to_string()));
            }
            let exact_reference = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => matches!(&**class_name, "Ljava/lang/ref/Reference;" | "Ljava/lang/ref/WeakReference;" | "Ljava/lang/ref/SoftReference;" | "Ljava/lang/ref/PhantomReference;"),
                _ => false,
            };
            if exact_reference {
                return Some(Err("java.lang.CloneNotSupportedException".to_string()));
            }

            // Object.clone is not a native-state duplicator: strings,
            // class objects, and native resources are not Cloneable,
            // instances carrying native state (socket handle, cipher
            // key/IV, SecureRandom state, zip resource id) must not
            // fork that ownership, and a class whose hierarchy is
            // known must actually implement Cloneable. Arrays are
            // Cloneable. A synthetic class with no known hierarchy
            // and no native state keeps the historical shallow copy.
            let cloneable = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Array { .. }) => true,
                Some(DalvikObject::Instance { class_name, fields }) => {
                    let clean = clean_class_name(class_name).to_string();
                    !has_native_state_field(ctx.vm, &clean, fields)
                        && (hierarchy_is_cloneable(ctx.vm, &clean) || !hierarchy_is_known(ctx.vm, &clean))
                }
                Some(_) => false,
                None => return Some(Err("java.lang.NullPointerException: clone".to_string())),
            };
            if !cloneable {
                return Some(Err("java.lang.CloneNotSupportedException".to_string()));
            }

            let cloned = match ctx.vm.heap.get(this_id) {
                Some(obj) => obj.clone(),
                None => return Some(Err("java.lang.NullPointerException: clone".to_string())),
            };

            let builder_value = match &cloned {
                DalvikObject::Instance { class_name, fields }
                    if &**class_name == "Ljava/lang/StringBuilder;" || &**class_name == "Ljava/lang/StringBuffer;" =>
                {
                    fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0)
                }

                _ => 0,
            };

            let new_id = ctx.vm.heap.alloc(cloned);
            ctx.vm.heap.clone_slots(this_id, new_id);

            if ctx.vm.heap.has_object_flag(new_id, crate::vm::WEAK_REF_FLAG | crate::vm::SOFT_REF_FLAG | 32) {
                // clone_slots copies the reference flag and the
                // referent field, so the clone is a live weak/soft
                // reference. Register it, or GC never clears it and
                // get() returns a dead, possibly reused, id.
                ctx.vm.weak_refs.push(new_id);
            }

            if builder_value != 0 {
                let text = ctx.vm.heap.get_string(builder_value).unwrap_or("").to_string();
                let copy_id = ctx.vm.heap.alloc_string(&text);

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(new_id) {
                    fields.insert(crate::vm::FIELD_VALUE.to_string(), copy_id);
                }
            }

            Some(ctx.ok_val(new_id as u64))
        }

        ("java/lang/ref/Reference", "<init>")
        | ("java/lang/ref/WeakReference", "<init>")
        | ("java/lang/ref/SoftReference", "<init>")
        | ("java/lang/ref/PhantomReference", "<init>") => {
            let this_id = ctx.this();
            let referent = ctx.arg(1);
            let queue = ctx.arg(2);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("java/lang/ref/referent".to_string(), referent);
                fields.insert("java/lang/ref/queue".to_string(), queue);
                fields.insert("java/lang/ref/enqueued".to_string(), 0);
            }

            let flag = if ctx.class == "java/lang/ref/SoftReference" {
                crate::vm::SOFT_REF_FLAG
            } else if ctx.class == "java/lang/ref/PhantomReference" {
                32
            } else {
                crate::vm::WEAK_REF_FLAG
            };
            if !ctx.vm.heap.has_object_flag(this_id, flag) {
                ctx.vm.heap.set_object_flag(this_id, flag);
                ctx.vm.weak_refs.push(this_id);
            }

            Some(ctx.ok_void())
        }

        ("java/lang/ref/Reference", crate::vm::METHOD_GET) => {
            let this_id = ctx.this();
            if ctx.vm.heap.has_object_flag(this_id, 32) {
                return Some(ctx.ok_val(0));
            }
            let referent = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("java/lang/ref/referent").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(referent as u64))
        }

        ("java/lang/ref/PhantomReference", crate::vm::METHOD_GET) => Some(ctx.ok_val(0)),

        ("java/lang/ref/Reference", crate::vm::METHOD_CLEAR) => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("java/lang/ref/referent".to_string(), 0);
            }

            Some(ctx.ok_void())
        }

        ("java/lang/ref/Reference", "enqueue") => {
            let this_id = ctx.this();
            let (queue, enqueued) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("java/lang/ref/queue").copied().unwrap_or(0),
                    fields.get("java/lang/ref/enqueued").copied().unwrap_or(0),
                ),
                _ => (0, 0),
            };

            if queue == 0 || enqueued != 0 {
                return Some(ctx.ok_bool(false));
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(queue) {
                let count = fields.get("java/lang/ref/queue_count").copied().unwrap_or(0);
                fields.insert(format!("java/lang/ref/queue_{}", count), this_id);
                fields.insert("java/lang/ref/queue_count".to_string(), count + 1);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                // Manual enqueue does not clear the referent; only
                // GC clearing does. The reference stays registered
                // so a later collection still clears it.
                fields.insert("java/lang/ref/enqueued".to_string(), 1);
            }

            Some(ctx.ok_bool(true))
        }

        ("java/lang/ref/Reference", "isEnqueued") => {
            Some(ctx.ok_bool(field_u32(ctx.vm, ctx.this(), "java/lang/ref/enqueued") != 0))
        }

        ("java/lang/ref/ReferenceQueue", "<init>") => Some(ctx.ok_void()),

        ("java/lang/ref/ReferenceQueue", "poll")
        | ("java/lang/ref/ReferenceQueue", crate::vm::METHOD_REMOVE) => {
            let this_id = ctx.this();
            let mut result = 0;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let count = fields.get("java/lang/ref/queue_count").copied().unwrap_or(0);
                if count > 0 {
                    result = fields.get("java/lang/ref/queue_0").copied().unwrap_or(0);

                    for i in 1..count {
                        let next = fields.get(&format!("java/lang/ref/queue_{}", i)).copied().unwrap_or(0);
                        fields.insert(format!("java/lang/ref/queue_{}", i - 1), next);
                    }

                    // Drop the duplicated tail slot, or it keeps
                    // rooting the last polled reference forever.
                    fields.remove(&format!("java/lang/ref/queue_{}", count - 1));
                    fields.insert("java/lang/ref/queue_count".to_string(), count - 1);
                }
            }
            if result != 0
                && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(result) {
                fields.insert("java/lang/ref/enqueued".to_string(), 0);
                fields.insert("java/lang/ref/queue".to_string(), 0);
            }

            Some(ctx.ok_val(result as u64))
        }

        ("java/lang/Object", "wait") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let (timeout, nanos) = if ctx.args.len() <= 1 {
                (0i64, 0u32)
            } else if ctx.args.len() == 2 {
                (ctx.arg_i32(1) as i64, 0u32)
            } else if ctx.args.len() == 3 {
                (ctx.arg_u64(1) as i64, 0u32)
            } else {
                (ctx.arg_u64(1) as i64, ctx.arg(3))
            };

            if timeout < 0 {
                return Some(Err("java.lang.IllegalArgumentException: timeout value is negative".to_string()));
            }
            if nanos > 999999 {
                return Some(Err("java.lang.IllegalArgumentException: nanosecond timeout value out of range".to_string()));
            }

            let wait_timeout = if timeout == 0 && nanos == 0 {
                None
            } else {
                Some(std::time::Duration::from_millis(timeout as u64) + std::time::Duration::from_nanos(nanos as u64))
            };

            match ctx.vm.object_wait(this_id, wait_timeout) {
                Ok(()) => Some(ctx.ok_void()),
                Err(err) => Some(Err(err)),
            }
        }

        ("java/lang/Object", "notify") | ("java/lang/Object", "notifyAll") => {
            let this_id = ctx.this();
            match ctx.vm.object_notify(this_id, ctx.method == "notifyAll") {
                Ok(()) => Some(ctx.ok_void()),
                Err(err) => Some(Err(err)),
            }
        }

        ("java/lang/Class", "getName")
        | ("java/lang/Class", "getTypeName") => {
            let this_id = ctx.arg(0);
            let name = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) if desc.starts_with('[') => {
                    if ctx.method == "getTypeName" {
                        let dims = desc.chars().take_while(|c| *c == '[').count();
                        let elem = clean_class_name(&desc[dims..]).replace('/', ".");
                        let elem = primitive_name(&elem).map(str::to_string).unwrap_or(elem);

                        format!("{}{}", elem, "[]".repeat(dims))
                    } else {
                        desc.replace('/', ".")
                    }
                }

                Some(DalvikObject::Class(desc)) => {
                    let clean = clean_class_name(desc);
                    match primitive_name(clean) {
                        Some(name) => name.to_string(),
                        None => clean.replace('/', "."),
                    }
                }
                _ => "java.lang.Object".to_string(),
            };

            let id = ctx.vm.heap.alloc_string(&name);
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Class", "getPackage") => {
            let this_id = ctx.arg(0);
            let pkg_name = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) => {
                    let binary = clean_class_name(desc).replace('/', ".");
                    match binary.rfind('.') {
                        Some(i) => binary[..i].to_string(),
                        None => String::new(),
                    }
                }
                _ => String::new(),
            };

            let name_id = ctx.vm.heap.alloc_string(&pkg_name);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/Package;"),
                fields: fields.into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Class", "getMethod") | ("java/lang/Class", "getDeclaredMethod") => {
            let class_id = ctx.arg(0);
            let name_id = ctx.arg(1);
            let method_name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();
            let class_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            let want_params: Option<Vec<String>> = match ctx.vm.heap.get(ctx.arg(2)) {
                Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) => {
                    let mut v = Vec::new();

                    for &cid in elems {
                        match ctx.vm.heap.get(cid) {
                            Some(DalvikObject::Class(d)) => v.push(d.clone()),
                            _ => v.push(String::new()),
                        }
                    }

                    Some(v)
                }

                _ => None,
            };

            // JDK message shape: binary class name, method, parameter
            // type names in parentheses.
            let no_such = {
                let params = want_params.as_ref().map(|want| want.iter().map(|desc| {
                    let clean = clean_class_name(desc);
                    match primitive_name(clean) {
                        Some(name) => name.to_string(),
                        None => clean.replace('/', "."),
                    }
                }).collect::<Vec<_>>().join(", ")).unwrap_or_default();
                format!("java.lang.NoSuchMethodException: {}.{}({})", clean_class_name(&class_desc).replace('/', "."), method_name, params)
            };

            let declared_only = ctx.method == "getDeclaredMethod";
            let chain = dex_class_chain(ctx.vm, &class_desc, declared_only);
            let mut ret_desc = "V".to_string();
            let mut param_types = Vec::new();
            let mut access_flags = 0x0001;
            let mut exact_found = false;
            let mut method_sig: Option<String> = None;
            let mut declaring_desc = class_desc.clone();

            for chain_desc in &chain {
                for dex in &ctx.vm.dex_files {
                    if let Some(def) = dex.find_class(chain_desc) {
                        for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                            if let Some((_, name, proto)) = dex.get_method(m.method_idx)
                                && name == method_name {
                                let cand_params: Vec<String> = proto.parameters.iter().map(|&pidx| dex.get_type_name(pidx as u32).unwrap_or("").to_string()).collect();
                                let is_exact = match &want_params {
                                    Some(want) => *want == cand_params,
                                    None => !exact_found,
                                };

                                if is_exact {
                                    exact_found = true;
                                    method_sig = annotation::get_method_signature(def, m.method_idx);
                                    declaring_desc = chain_desc.clone();
                                    access_flags = m.access_flags;

                                    if let Some(rtype) = dex.get_type_name(proto.return_type_idx) {
                                        ret_desc = rtype.to_string();
                                    }

                                    param_types = cand_params.iter().map(|ptype| ctx.vm.heap.get_or_create_class_object(ptype)).collect();
                                    break;
                                }
                            }
                        }

                        break;
                    }
                }

                if exact_found {
                    break;
                }
            }

            // Native classes have no dex method table, so reflection
            // metadata comes from the native overload table. Without
            // this, getDeclaredMethod("encoding") on Console invented
            // a public void method and reflective invoke dispatched
            // the wrong signature, which is how a reflective probe
            // reached the unimplemented fallthrough.
            if !exact_found {
                // Inherited native methods resolve through registry
                // parents, superclass first, like dispatch does.
                let mut candidates = vec![clean_class_name(&class_desc).to_string()];
                if !declared_only {
                    let mut index = 0;
                    while index < candidates.len() && candidates.len() < 64 {
                        for parent in crate::native::common::native_parents(&candidates[index].clone()) {
                            if !candidates.iter().any(|c| c == parent) {
                                candidates.push(parent.to_string());
                            }
                        }
                        index += 1;
                    }
                }

                for clean in &candidates {
                if let Some((is_static, overloads)) = crate::vm::native_method_overloads(clean, &method_name) {
                    // Console.encoding is private static native in the
                    // JDK; every other table entry here is public.
                    let is_private = clean == "java/io/Console" && method_name == "encoding";
                    if is_private && !declared_only {
                        return Some(Err(no_such.clone()));
                    }
                    if declared_only || !is_private {
                        for sig in overloads {
                            let (cand_params, cand_ret) = parse_sig_params_ret(sig);
                            let is_exact = match &want_params {
                                Some(want) => *want == cand_params,
                                None => true,
                            };
                            if is_exact {
                                exact_found = true;
                                declaring_desc = format!("L{clean};");
                                ret_desc = cand_ret;
                                param_types = cand_params.iter().map(|ptype| ctx.vm.heap.get_or_create_class_object(ptype)).collect();
                                access_flags = if is_private {
                                    0x0002 | 0x0008 | 0x0100
                                } else if is_static {
                                    0x0001 | 0x0008
                                } else {
                                    0x0001
                                };
                                break;
                            }
                        }
                    }
                }
                if exact_found {
                    break;
                }
                }
            }

            if !exact_found {
                let object_method = !declared_only && matches!(method_name.as_str(), crate::vm::METHOD_TO_STRING | crate::vm::METHOD_HASH_CODE | crate::vm::METHOD_EQUALS | "getClass" | "notify" | "notifyAll" | "wait" | "clone");
                if !object_method {
                    return Some(Err(no_such.clone()));
                }
            }

            if !exact_found {
                declaring_desc = "Ljava/lang/Object;".to_string();
            }
            if !exact_found
                && let Some(want) = &want_params {
                param_types = want.iter().map(|ptype| ctx.vm.heap.get_or_create_class_object(ptype)).collect();
            }

            let ret_id = ctx.vm.get_or_create_class_object(&ret_desc);
            let param_arr = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/Class;"),
                data: ArrayData::Object(param_types),
            });

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
            let declaring_id = ctx.vm.get_or_create_class_object(&declaring_desc);
            fields.insert(crate::vm::FIELD_DECLARING_CLASS.to_string(), declaring_id);
            fields.insert("returnType".to_string(), ret_id);
            fields.insert(crate::vm::FIELD_PARAMETER_TYPES.to_string(), param_arr);
            fields.insert(crate::vm::FIELD_MODIFIERS.to_string(), access_flags);
            if let Some(sig) = &method_sig
                && let Some((type_params, generic_params, generic_ret)) =
                    annotation::method_generic_types(&mut ctx.vm.heap, sig, declaring_id) {
                let generic_param_arr = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("Ljava/lang/reflect/Type;"),
                    data: ArrayData::Object(generic_params),
                });
                let type_param_arr = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("Ljava/lang/reflect/TypeVariable;"),
                    data: ArrayData::Object(type_params),
                });
                fields.insert("genericReturnType".to_string(), generic_ret);
                fields.insert("genericParameterTypes".to_string(), generic_param_arr);
                fields.insert("typeParameters".to_string(), type_param_arr);
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/reflect/Method;"),
                fields: fields.into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Class", "getSimpleName") => {
            let this_id = ctx.arg(0);
            let name = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) => simple_name_for_desc(desc),
                _ => "Object".to_string(),
            };

            let id = ctx.vm.heap.alloc_string(&name);
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Class", "getClassLoader") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/ClassLoader;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Class", "getResource")
        | ("java/lang/ClassLoader", "getResource") => {
            Some(ctx.ok_val(0))
        }

        ("java/lang/Class", "getResourceAsStream")
        | ("java/lang/ClassLoader", "getResourceAsStream")
        | ("java/lang/ClassLoader", "getSystemResourceAsStream") => {
            let is_static_sys = ctx.method == "getSystemResourceAsStream";
            let this_id = if is_static_sys { 0 } else { ctx.arg(0) };
            let name_id = if is_static_sys { ctx.arg(0) } else { ctx.arg(1) };
            let name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();

            if name.is_empty() {
                return Some(ctx.ok_val(0));
            }
            let res_path = if let Some(stripped) = name.strip_prefix('/') {
                stripped.to_string()
            } else if is_static_sys || ctx.class.contains("ClassLoader") {
                name.to_string()
            } else {
                let class_name = if let Some(DalvikObject::Class(c)) = ctx.vm.heap.get(this_id) {
                    c.clone()
                } else if let Some(DalvikObject::Instance { class_name, .. }) =
                    ctx.vm.heap.get(this_id)
                {
                    class_name.to_string()
                } else {
                    "".to_string()
                };

                let clean_cn = clean_class_name(&class_name).replace('.', "/");
                if let Some(idx) = clean_cn.rfind('/') {
                    format!("{}/{}", &clean_cn[..idx], name)
                } else {
                    name.clone()
                }
            };

            let res_path = match normalize_resource_path(&res_path) {
                Some(path) => path,
                None => return Some(ctx.ok_val(0)),
            };

            let mut found_bytes = None;
            if let Some(cp) = ctx.vm.properties.get("java.class.path").cloned() {
                for entry in crate::vm::split_paths(&cp) {
                    let clean_res = res_path.replace('\\', "/");
                    if let Some(buf) = ctx.vm.read_zip_entry(entry, &clean_res) {
                        found_bytes = Some(buf);
                        break;
                    }

                    let disk_path = std::path::Path::new(entry).join(&res_path);
                    if disk_path.exists()
                        && let Ok(data) = std::fs::read(disk_path) {
                        found_bytes = Some(data);
                        break;
                    }
                }
            }

            if let Some(bytes) = found_bytes {
                let len = bytes.len();
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("B"),
                    data: ArrayData::Byte(to_i8_vec(&bytes)),
                });

                let mut stream_fields = crate::hash::InternalMap::default();
                stream_fields.insert(crate::vm::FIELD_BUF.to_string(), arr_id);
                stream_fields.insert(crate::vm::FIELD_POS.to_string(), 0);
                stream_fields.insert(crate::vm::FIELD_COUNT.to_string(), len as u32);

                let stream_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/io/ByteArrayInputStream;"),
                    fields: stream_fields.into(),
                });

                return Some(ctx.ok_val(stream_id as u64));
            }

            Some(ctx.ok_val(0))
        }

        ("java/lang/Class", "desiredAssertionStatus") => Some(ctx.ok_val(0)),

        ("java/lang/Class", "forName") => {
            let name_id = ctx.arg(0);
            let name = match ctx.vm.heap.get_string(name_id) {
                Some(name) => name.to_string(),
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let desc = match resolve_class_name(ctx.vm, &name, true) {
                Some(desc) => desc,
                None => return Some(Err(format!("java.lang.ClassNotFoundException: {}", name))),
            };
            let id = ctx.vm.get_or_create_class_object(&desc);

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Class", "getComponentType") => {
            let this_id = ctx.arg(0);
            let comp_type = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) if desc.starts_with('[') => desc[1..].to_string(),
                _ => "".to_string(),
            };

            if comp_type.is_empty() {
                Some(ctx.ok_val(0))
            } else {
                let id = ctx.vm.get_or_create_class_object(&comp_type);
                Some(ctx.ok_val(id as u64))
            }
        }

        ("java/lang/Class", "isArray") => {
            let this_id = ctx.arg(0);
            let is_arr = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(desc)) => desc.starts_with('['),
                _ => false,
            };

            Some(ctx.ok_bool(is_arr))
        }

        ("java/lang/Class", "isInterface")
        | ("java/lang/Class", "isEnum")
        | ("java/lang/Class", "isAnnotation")
        | ("java/lang/Class", "isRecord")
        | ("java/lang/Class", "isSynthetic")
        | ("java/lang/Class", "isAnonymousClass")
        | ("java/lang/Class", "isLocalClass")
        | ("java/lang/Class", "isMemberClass")
        | ("java/lang/Class", "isHidden")
        | ("java/lang/Class", "isSealed") => {
            let class_desc = match ctx.vm.heap.get(ctx.this()) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };
            let mut flags = native_class_modifiers(clean_class_name(&class_desc));
            let mut super_desc = String::new();
            for dex in &ctx.vm.dex_files {
                if let Some(def) = dex.find_class(&class_desc) {
                    flags = def.access_flags;
                    if def.superclass_idx != 0xffffffff
                        && let Some(s) = dex.get_type_name(def.superclass_idx) {
                        super_desc = s.to_string();
                    }
                    break;
                }
            }
            let clean = clean_class_name(&class_desc);
            let simple = clean.rsplit('/').next().unwrap_or(clean);
            let result = match ctx.method {
                "isInterface" => flags & 0x0200 != 0,
                "isAnnotation" => flags & 0x2000 != 0,
                "isEnum" => flags & 0x4000 != 0 || super_desc == "Ljava/lang/Enum;",
                "isRecord" => super_desc == "Ljava/lang/Record;",
                "isSynthetic" => flags & 0x1000 != 0,
                "isAnonymousClass" => simple.rsplit('$').next().is_some_and(|tail| !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit())),
                "isMemberClass" => simple.contains('$') && !simple.rsplit('$').next().is_some_and(|tail| !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit())),
                // Local and hidden/sealed shapes are not recorded in dex
                // class defs; named false rather than guessed.
                _ => false,
            };
            Some(ctx.ok_bool(result))
        }

        ("java/lang/Class", "getRecordComponents") => {
            let class_id = ctx.this();
            let class_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };
            let mut component_ids = Vec::new();
            let mut is_record = false;
            for dex in &ctx.vm.dex_files {
                let Some(def) = dex.find_class(&class_desc) else { continue };
                let super_desc = if def.superclass_idx != 0xffffffff {
                    dex.get_type_name(def.superclass_idx).unwrap_or("")
                } else {
                    ""
                };
                is_record = super_desc == "Ljava/lang/Record;";
                if is_record {
                    for f in &def.instance_fields {
                        let Some((_, type_name, fname)) = dex.get_field(f.field_idx) else { continue };
                        let name_id = ctx.vm.heap.alloc_string(fname);
                        let type_id = ctx.vm.heap.get_or_create_class_object(type_name);
                        let field_sig = annotation::get_field_signature(def, fname);
                        let generic_id = match &field_sig {
                                Some(sig) => annotation::type_from_signature_heap(&mut ctx.vm.heap, sig, class_id),
                                None => type_id,
                            };
                        let mut accessor_id = 0u32;
                        for m in &def.virtual_methods {
                            if let Some((_, mname, proto)) = dex.get_method(m.method_idx)
                                && mname == fname && proto.parameters.is_empty() {
                                let ret_desc = dex.get_type_name(proto.return_type_idx).unwrap_or("V").to_string();
                                let ret_id = ctx.vm.heap.get_or_create_class_object(&ret_desc);
                                let param_arr = ctx.vm.heap.alloc(DalvikObject::Array {
                                    element_type: crate::vm::intern_class_name("Ljava/lang/Class;"),
                                    data: ArrayData::Object(Vec::new()),
                                });
                                let mut mfields = crate::hash::InternalMap::default();
                                mfields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                                mfields.insert(crate::vm::FIELD_DECLARING_CLASS.to_string(), class_id);
                                mfields.insert("returnType".to_string(), ret_id);
                                mfields.insert(crate::vm::FIELD_PARAMETER_TYPES.to_string(), param_arr);
                                mfields.insert(crate::vm::FIELD_MODIFIERS.to_string(), m.access_flags);
                                accessor_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                                    class_name: crate::vm::intern_class_name("Ljava/lang/reflect/Method;"),
                                    fields: mfields.into(),
                                });
                                break;
                            }
                        }
                        let mut fields = crate::hash::InternalMap::default();
                        fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                        fields.insert("type".to_string(), type_id);
                        fields.insert("genericType".to_string(), generic_id);
                        fields.insert(crate::vm::FIELD_DECLARING_CLASS.to_string(), class_id);
                        fields.insert("accessor".to_string(), accessor_id);
                        component_ids.push(ctx.vm.heap.alloc(DalvikObject::Instance {
                            class_name: crate::vm::intern_class_name("Ljava/lang/reflect/RecordComponent;"),
                            fields: fields.into(),
                        }));
                    }
                }
                break;
            }
            if !is_record {
                return Some(ctx.ok_val(0));
            }
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/reflect/RecordComponent;"),
                data: ArrayData::Object(component_ids),
            });
            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/lang/Class", "getEnumConstants") => {
            let class_id = ctx.this();
            let class_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };
            if let Some(ids) = ctx.vm.enum_values.get(&class_desc).cloned() {
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name(&class_desc),
                    data: ArrayData::Object(ids),
                });
                return Some(ctx.ok_val(arr_id as u64));
            }
            let mut constant_names = Vec::new();
            let mut is_enum = false;
            for dex in &ctx.vm.dex_files {
                let Some(def) = dex.find_class(&class_desc) else { continue };
                let super_desc = if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                    dex.get_type_name(def.superclass_idx).unwrap_or("")
                } else {
                    ""
                };
                is_enum = def.access_flags & 0x4000 != 0 || super_desc == "Ljava/lang/Enum;";
                if is_enum {
                    for f in &def.static_fields {
                        if f.access_flags & 0x4000 != 0
                            && let Some((_, _, fname)) = dex.get_field(f.field_idx) {
                            constant_names.push(fname.to_string());
                        }
                    }
                }
                break;
            }
            if !is_enum {
                return Some(ctx.ok_val(0));
            }
            if let Err(e) = crate::interp::ensure_class_initialized_vm_error(ctx.vm, &class_desc) {
                return Some(Err(e.into_message()));
            }
            let mut ids: Vec<u32> = constant_names.iter()
                .map(|name| ctx.vm.get_static_field(&class_desc, name) as u32)
                .collect();
            // Dex static fields sort by name; declaration order is
            // the ordinal each constant carries.
            let ordinals: Vec<u32> = ids.iter()
                .map(|&id| field_u32(ctx.vm, id, crate::vm::FIELD_ORDINAL))
                .collect();
            let mut paired: Vec<(u32, u32)> = ordinals.into_iter().zip(ids.drain(..)).collect();
            paired.sort_by_key(|&(ordinal, _)| ordinal);
            ids = paired.into_iter().map(|(_, id)| id).collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name(&class_desc),
                data: ArrayData::Object(ids),
            });
            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/lang/Class", "isInstance") => {
            let class_id = ctx.this();
            let obj_id = ctx.arg(1);
            let target_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => return Some(ctx.ok_val(0)),
            };

            if obj_id == 0 || is_primitive_desc(&target_desc) {
                return Some(ctx.ok_val(0));
            }

            Some(ctx.ok_bool(crate::interp::is_instance_of(ctx.vm, obj_id, &target_desc)))
        }

        ("java/lang/Class", "cast") => {
            let class_id = ctx.this();
            let obj_id = ctx.arg(1);
            let target_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => return Some(ctx.ok_val(0)),
            };
            if obj_id != 0 && !crate::interp::is_instance_of(ctx.vm, obj_id, &target_desc) {
                return Some(Err(format!(
                    "java.lang.ClassCastException: cannot cast to {}",
                    clean_class_name(&target_desc).replace('/', ".")
                )));
            }
            Some(ctx.ok_val(obj_id as u64))
        }

        ("java/lang/Class", "isAssignableFrom") => {
            let class_id = ctx.this();
            let other_id = ctx.arg(1);
            let to_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => return Some(ctx.ok_val(0)),
            };

            let from_desc = match ctx.vm.heap.get(other_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => return Some(ctx.ok_val(0)),
            };

            Some(ctx.ok_bool(class_assignable(ctx.vm, &from_desc, &to_desc)))
        }

        ("java/lang/Class", "getField") | ("java/lang/Class", "getDeclaredField") => {
            let class_id = ctx.this();
            let name_id = ctx.arg(1);
            let field_name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();
            let class_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            // Member lookup does not initialize the class (JLS 12.4.1).
            let declared_only = ctx.method == "getDeclaredField";
            let chain = dex_class_chain(ctx.vm, &class_desc, declared_only);

            if chain.is_empty() && is_protected_native_field(&field_name) {
                return Some(Err(format!("java.lang.NoSuchFieldException: {}", field_name)));
            }

            let mut access_flags = 0x0001;
            let mut type_desc = "Ljava/lang/Object;".to_string();
            let mut field_sig: Option<String> = None;
            let mut found = false;

            if class_desc == "Lsun/misc/Unsafe;" && field_name == "theUnsafe" {
                access_flags = 0x001a;
                type_desc = "Lsun/misc/Unsafe;".to_string();
                found = true;
                unsafe_instance(ctx.vm);
            }

            for chain_desc in &chain {
                for dex in &ctx.vm.dex_files {
                    if let Some(def) = dex.find_class(chain_desc) {
                        for f in def.instance_fields.iter().chain(def.static_fields.iter()) {
                            if let Some((_, type_name, fname)) = dex.get_field(f.field_idx)
                                && fname == field_name {
                                access_flags = f.access_flags;
                                type_desc = type_name.to_string();
                                field_sig = annotation::get_field_signature(def, fname);
                                found = true;
                                break;
                            }
                        }

                        break;
                    }
                }

                if found {
                    break;
                }
            }

            if !found && !chain.is_empty() {
                return Some(Err(format!("java.lang.NoSuchFieldException: {}", field_name)));
            }

            let type_id = ctx.vm.get_or_create_class_object(&type_desc);

            let generic_type_id = match &field_sig {
                                Some(sig) => annotation::type_from_signature_heap(&mut ctx.vm.heap, sig, class_id),
                                None => type_id,
                            };

            let mut f_fields = crate::hash::InternalMap::default();
            f_fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
            f_fields.insert(crate::vm::FIELD_DECLARING_CLASS.to_string(), class_id);
            f_fields.insert("type".to_string(), type_id);
            f_fields.insert("genericType".to_string(), generic_type_id);
            f_fields.insert(crate::vm::FIELD_MODIFIERS.to_string(), access_flags);

            let fid = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/reflect/Field;"),
                fields: f_fields.into(),
            });

            Some(ctx.ok_val(fid as u64))
        }

        ("java/lang/Class", "getFields") | ("java/lang/Class", "getDeclaredFields") => {
            let class_id = ctx.this();
            let is_declared = ctx.method == "getDeclaredFields";
            let class_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            let mut field_ids = Vec::new();

            for dex in &ctx.vm.dex_files {
                if let Some(def) = dex.find_class(&class_desc) {
                    for f in def.instance_fields.iter().chain(def.static_fields.iter()) {
                        if !is_declared && (f.access_flags & 0x0001 == 0) {
                            continue;
                        }
                        if let Some((_, type_name, fname)) = dex.get_field(f.field_idx) {
                            let name_id = ctx.vm.heap.alloc_string(fname);
                            let type_id =
                                ctx.vm.heap.get_or_create_class_object(type_name);
                            let field_sig = annotation::get_field_signature(def, fname);

                            let generic_type_id = match &field_sig {
                                Some(sig) => annotation::type_from_signature_heap(&mut ctx.vm.heap, sig, class_id),
                                None => type_id,
                            };

                            let mut f_fields = crate::hash::InternalMap::default();
                            f_fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                            f_fields.insert(crate::vm::FIELD_DECLARING_CLASS.to_string(), class_id);
                            f_fields.insert("type".to_string(), type_id);
                            f_fields.insert("genericType".to_string(), generic_type_id);
                            f_fields.insert(crate::vm::FIELD_MODIFIERS.to_string(), f.access_flags);

                            let fid = ctx.vm.heap.alloc(DalvikObject::Instance {
                                class_name: crate::vm::intern_class_name("Ljava/lang/reflect/Field;"),
                                fields: f_fields.into(),
                            });

                            field_ids.push(fid);
                        }
                    }

                    break;
                }
            }

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/reflect/Field;"),
                data: ArrayData::Object(field_ids),
            });

            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/lang/Class", "getConstructor") | ("java/lang/Class", "getDeclaredConstructor") => {
            let class_id = ctx.this();
            let class_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(desc)) => desc.clone(),
                _ => String::new(),
            };
            let want_params: Vec<String> = match ctx.args.get(1).and_then(|&id| ctx.vm.heap.get(id)) {
                Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) => elems.iter().map(|&id| match ctx.vm.heap.get(id) {
                    Some(DalvikObject::Class(desc)) => desc.clone(),
                    _ => String::new(),
                }).collect(),
                _ => Vec::new(),
            };
            let mut modifiers = 0x0001;
            for dex in &ctx.vm.dex_files {
                let Some(def) = dex.find_class(&class_desc) else { continue };
                let mut declared = false;
                let mut found = None;
                for method in &def.direct_methods {
                    let Some((_, name, proto)) = dex.get_method(method.method_idx) else { continue };
                    if name != "<init>" {
                        continue;
                    }
                    declared = true;
                    let parameters: Vec<String> = proto.parameters.iter()
                        .map(|&idx| dex.get_type_name(idx as u32).unwrap_or("").to_string()).collect();
                    if parameters == want_params {
                        found = Some(method.access_flags);
                    }
                }
                let found = found.filter(|access| ctx.method == "getDeclaredConstructor" || access & 0x0001 != 0);
                match found {
                    Some(access) => modifiers = access,
                    None if declared || !want_params.is_empty() => {
                        return Some(Err(format!(
                            "java.lang.NoSuchMethodException: {}.<init>({})",
                            clean_class_name(&class_desc).replace('/', "."),
                            want_params.iter().map(|desc| clean_class_name(desc).replace('/', ".")).collect::<Vec<_>>().join(", ")
                        )));
                    }
                    None => {}
                }
                break;
            }
            let mut c_fields = crate::hash::InternalMap::default();
            c_fields.insert(crate::vm::FIELD_DECLARING_CLASS.to_string(), class_id);
            c_fields.insert(crate::vm::FIELD_MODIFIERS.to_string(), modifiers);
            if let Some(&param_arr_id) = ctx.args.get(1) {
                c_fields.insert(crate::vm::FIELD_PARAMETER_TYPES.to_string(), param_arr_id);
            } else {
                let empty_arr = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("Ljava/lang/Class;"),
                    data: ArrayData::Object(Vec::new()),
                });
                c_fields.insert(crate::vm::FIELD_PARAMETER_TYPES.to_string(), empty_arr);
            }
            let cid = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/reflect/Constructor;"),
                fields: c_fields.into(),
            });
            Some(ctx.ok_val(cid as u64))
        }

        ("java/lang/Class", "getConstructors")
        | ("java/lang/Class", "getDeclaredConstructors") => {
            let class_id = ctx.this();
            let class_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            let mut ctor_ids = Vec::new();
            let mut found_any = false;

            for dex in &ctx.vm.dex_files {
                if let Some(def) = dex.find_class(&class_desc) {
                    for m in def.direct_methods.iter() {
                        if let Some((_, name, proto)) = dex.get_method(m.method_idx)
                            && name == "<init>" {
                            found_any = true;
                            let mut param_class_ids = Vec::new();

                            for &pidx in &proto.parameters {
                                if let Some(ptype) = dex.get_type_name(pidx as u32) {
                                    param_class_ids.push(
                                        ctx.vm.heap.get_or_create_class_object(ptype),
                                    );
                                }
                            }

                            let param_arr = ctx.vm.heap.alloc(DalvikObject::Array {
                                element_type: crate::vm::intern_class_name("Ljava/lang/Class;"),
                                data: ArrayData::Object(param_class_ids),
                            });

                            let mut c_fields = crate::hash::InternalMap::default();
                            c_fields.insert(crate::vm::FIELD_DECLARING_CLASS.to_string(), class_id);
                            c_fields.insert(crate::vm::FIELD_MODIFIERS.to_string(), m.access_flags);
                            c_fields.insert(crate::vm::FIELD_PARAMETER_TYPES.to_string(), param_arr);

                            let cid = ctx.vm.heap.alloc(DalvikObject::Instance {
                                class_name: crate::vm::intern_class_name("Ljava/lang/reflect/Constructor;"),
                                fields: c_fields.into(),
                            });

                            ctor_ids.push(cid);
                        }
                    }

                    break;
                }
            }

            if !found_any {
                let empty_arr = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("Ljava/lang/Class;"),
                    data: ArrayData::Object(Vec::new()),
                });

                let mut c_fields = crate::hash::InternalMap::default();
                c_fields.insert(crate::vm::FIELD_DECLARING_CLASS.to_string(), class_id);
                c_fields.insert(crate::vm::FIELD_MODIFIERS.to_string(), 0x0001);
                c_fields.insert(crate::vm::FIELD_PARAMETER_TYPES.to_string(), empty_arr);

                let cid = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/lang/reflect/Constructor;"),
                    fields: c_fields.into(),
                });

                ctor_ids.push(cid);
            }

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/reflect/Constructor;"),
                data: ArrayData::Object(ctor_ids),
            });

            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/lang/Class", "getMethods") | ("java/lang/Class", "getDeclaredMethods") => {
            let class_id = ctx.this();
            let is_declared = ctx.method == "getDeclaredMethods";
            let class_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            let mut method_ids = Vec::new();

            for dex in &ctx.vm.dex_files {
                if let Some(def) = dex.find_class(&class_desc) {
                    for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                        if !is_declared && (m.access_flags & 0x0001 == 0) {
                            continue;
                        }
                        if let Some((_, name, proto)) = dex.get_method(m.method_idx) {
                            if name == "<init>" || name == "<clinit>" {
                                continue;
                            }
                            let name_id = ctx.vm.heap.alloc_string(name);
                            let ret_type =
                                dex.get_type_name(proto.return_type_idx).unwrap_or("V");
                            let ret_id =
                                ctx.vm.heap.get_or_create_class_object(ret_type);
                            let mut param_class_ids = Vec::new();

                            for &pidx in &proto.parameters {
                                if let Some(ptype) = dex.get_type_name(pidx as u32) {
                                    param_class_ids.push(
                                        ctx.vm.heap.get_or_create_class_object(ptype),
                                    );
                                }
                            }

                            let param_arr = ctx.vm.heap.alloc(DalvikObject::Array {
                                element_type: crate::vm::intern_class_name("Ljava/lang/Class;"),
                                data: ArrayData::Object(param_class_ids),
                            });

                            let mut m_fields = crate::hash::InternalMap::default();
                            m_fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                            m_fields.insert(crate::vm::FIELD_DECLARING_CLASS.to_string(), class_id);
                            m_fields.insert("returnType".to_string(), ret_id);
                            m_fields.insert(crate::vm::FIELD_PARAMETER_TYPES.to_string(), param_arr);
                            m_fields.insert(crate::vm::FIELD_MODIFIERS.to_string(), m.access_flags);
                            if let Some(sig) = annotation::get_method_signature(def, m.method_idx)
                                && let Some((type_params, generic_params, generic_ret)) =
                                    annotation::method_generic_types(&mut ctx.vm.heap, &sig, class_id) {
                                let generic_param_arr = ctx.vm.heap.alloc(DalvikObject::Array {
                                    element_type: crate::vm::intern_class_name("Ljava/lang/reflect/Type;"),
                                    data: ArrayData::Object(generic_params),
                                });
                                let type_param_arr = ctx.vm.heap.alloc(DalvikObject::Array {
                                    element_type: crate::vm::intern_class_name("Ljava/lang/reflect/TypeVariable;"),
                                    data: ArrayData::Object(type_params),
                                });
                                m_fields.insert("genericReturnType".to_string(), generic_ret);
                                m_fields.insert("genericParameterTypes".to_string(), generic_param_arr);
                                m_fields.insert("typeParameters".to_string(), type_param_arr);
                            }

                            let mid = ctx.vm.heap.alloc(DalvikObject::Instance {
                                class_name: crate::vm::intern_class_name("Ljava/lang/reflect/Method;"),
                                fields: m_fields.into(),
                            });

                            method_ids.push(mid);
                        }
                    }

                    break;
                }
            }

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/reflect/Method;"),
                data: ArrayData::Object(method_ids),
            });

            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/lang/Class", "newInstance") => {
            let this_id = ctx.this();
            let class_desc = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => "Ljava/lang/Object;".to_string(),
            };

            let new_id = ctx.vm.alloc_instance(&class_desc, crate::vm::InstanceFields::default());
            if invoke_instance_method(ctx.vm, new_id, "<init>", &[]).is_err() {
                let _ = crate::native::invoke_native(
                    ctx.vm,
                    &class_desc,
                    "<init>",
                    "V",
                    None,
                    false,
                    &[new_id],
                );
            }

            Some(ctx.ok_val(new_id as u64))
        }

        ("java/lang/Class", "getSuperclass") => {
            let this_id = ctx.this();
            let class_desc = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            for dex in &ctx.vm.dex_files {
                if let Some(def) = dex.find_class(&class_desc) {
                    // Interfaces and Object have no superclass, even
                    // though dex records Object as an interface's
                    // superclass entry.
                    if def.access_flags & 0x0200 != 0 {
                        return Some(ctx.ok_val(0));
                    }
                    if def.superclass_idx != 0xffffffff
                        && let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                        let id = ctx.vm.heap.get_or_create_class_object(super_name);
                        return Some(ctx.ok_val(id as u64));
                    }
                    break;
                }
            }

            if class_desc != "Ljava/lang/Object;"
                && !class_desc.is_empty()
                && !class_desc.starts_with('[')
                && class_desc.len() > 1
            {
                let clean = crate::native::common::clean_class_name(&class_desc);
                if native_class_modifiers(clean) & 0x0200 != 0 {
                    return Some(ctx.ok_val(0));
                }
                // Native parent lists mix superclass and interfaces;
                // the superclass is the first non-interface parent.
                let super_desc = match crate::native::common::native_parents(clean)
                    .iter()
                    .find(|parent| native_class_modifiers(parent) & 0x0200 == 0)
                {
                    Some(parent) => format!("L{};", parent),
                    None => "Ljava/lang/Object;".to_string(),
                };

                let id = ctx.vm.get_or_create_class_object(&super_desc);
                return Some(ctx.ok_val(id as u64));
            }

            Some(ctx.ok_val(0))
        }

        ("java/lang/Class", "getGenericSuperclass")
        | ("java/lang/Class", "getGenericInterfaces")
        | ("java/lang/Class", "getTypeParameters") => {
            let class_desc = match ctx.vm.heap.get(ctx.this()) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };
            let mut signature = None;
            let mut super_desc = String::new();
            let mut iface_descs = Vec::new();
            for dex in &ctx.vm.dex_files {
                if let Some(def) = dex.find_class(&class_desc) {
                    signature = annotation::get_class_signature(def);
                    if def.superclass_idx != 0xffffffff
                        && let Some(s) = dex.get_type_name(def.superclass_idx) {
                        super_desc = s.to_string();
                    }
                    for &iface_idx in &def.interfaces {
                        if let Some(s) = dex.get_type_name(iface_idx as u32) {
                            iface_descs.push(s.to_string());
                        }
                    }
                    break;
                }
            }
            let native_sig = if signature.is_none() {
                annotation::native_class_signature(clean_class_name(&class_desc)).map(|s| s.to_string())
            } else {
                None
            };
            let effective_sig = signature.as_ref().or(native_sig.as_ref());
            let (params, generic_super, generic_ifaces) = match effective_sig {
                Some(sig) => annotation::class_signature_types(ctx.vm, sig, ctx.this()),
                None => (Vec::new(), None, Vec::new()),
            };
            match ctx.method {
                "getTypeParameters" => {
                    let id = ctx.vm.heap.alloc(DalvikObject::Array {
                        element_type: crate::vm::intern_class_name("Ljava/lang/reflect/TypeVariable;"),
                        data: ArrayData::Object(params),
                    });
                    Some(ctx.ok_val(id as u64))
                }
                "getGenericInterfaces" => {
                    let elems = if effective_sig.is_some() {
                        generic_ifaces
                    } else {
                        iface_descs.iter().map(|d| ctx.vm.heap.get_or_create_class_object(d)).collect()
                    };
                    let id = ctx.vm.heap.alloc(DalvikObject::Array {
                        element_type: crate::vm::intern_class_name("Ljava/lang/reflect/Type;"),
                        data: ArrayData::Object(elems),
                    });
                    Some(ctx.ok_val(id as u64))
                }
                _ => {
                    if class_desc == "Ljava/lang/Object;" || class_desc.starts_with('[') || class_desc.is_empty()
                        || native_class_modifiers(clean_class_name(&class_desc)) & 0x0200 != 0
                        || ctx.vm.dex_files.iter().any(|dex| dex.find_class(&class_desc).is_some_and(|def| def.access_flags & 0x0200 != 0))
                    {
                        return Some(ctx.ok_val(0));
                    }
                    let id = match generic_super {
                        Some(id) => id,
                        None if !super_desc.is_empty() => ctx.vm.heap.get_or_create_class_object(&super_desc),
                        None => ctx.vm.heap.get_or_create_class_object("Ljava/lang/Object;"),
                    };
                    Some(ctx.ok_val(id as u64))
                }
            }
        }

        ("java/lang/Class", "getDeclaringClass")
        | ("java/lang/Class", "getEnclosingClass")
        | ("java/lang/Class", "getNestHost") => {
            let class_desc = match ctx.vm.heap.get(ctx.this()) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };
            let clean = clean_class_name(&class_desc);
            let outer = clean.rsplit_once('$').and_then(|(outer, tail)| {
                if tail.is_empty() || tail.bytes().all(|b| b.is_ascii_digit()) {
                    None
                } else {
                    Some(outer.to_string())
                }
            });
            match outer {
                Some(outer) => {
                    let id = ctx.vm.heap.get_or_create_class_object(&format!("L{};", outer));
                    Some(ctx.ok_val(id as u64))
                }
                None if ctx.method == "getNestHost" => Some(ctx.ok_val(ctx.this() as u64)),
                None => Some(ctx.ok_val(0)),
            }
        }

        ("java/lang/Class", "getEnclosingMethod")
        | ("java/lang/Class", "getEnclosingConstructor") => {
            Some(ctx.ok_val(0))
        }

        ("java/lang/Class", "getInterfaces") => {
            let this_id = ctx.this();
            let class_desc = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            let mut iface_ids = Vec::new();
            let mut found_def = false;

            for dex in &ctx.vm.dex_files {
                if let Some(def) = dex.find_class(&class_desc) {
                    found_def = true;

                    for &iface_idx in &def.interfaces {
                        if let Some(iname) = dex.get_type_name(iface_idx as u32) {
                            iface_ids.push(
                                ctx.vm.heap.get_or_create_class_object(iname),
                            );
                        }
                    }

                    break;
                }
            }

            if !found_def {
                let clean = crate::native::common::clean_class_name(&class_desc);
                for parent in crate::native::common::native_parents(clean) {
                    if native_class_modifiers(parent) & 0x0200 != 0 {
                        let desc = format!("L{};", parent);
                        iface_ids.push(ctx.vm.get_or_create_class_object(&desc));
                    }
                }
            }

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/Class;"),
                data: ArrayData::Object(iface_ids),
            });

            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/lang/Class", "isPrimitive") => {
            let this_id = ctx.this();
            let is_prim = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(d)) => {
                    matches!(
                        d.as_str(),
                        "Z" | "B" | "C" | "S" | "I" | "J" | "F" | "D" | "V"
                    )
                }

                _ => false,
            };

            Some(ctx.ok_bool(is_prim))
        }

        ("java/lang/Class", "getModifiers") => {
            let this_id = ctx.this();
            let class_desc = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Class(d)) => d.clone(),
                _ => String::new(),
            };

            let mut flags = native_class_modifiers(clean_class_name(&class_desc));

            for dex in &ctx.vm.dex_files {
                if let Some(def) = dex.find_class(&class_desc) {
                    flags = def.access_flags;
                    if let Some(inner) = annotation::inner_class_access_flags(def) {
                        flags |= inner & 0x000f;
                        flags = (flags & !0x0007) | (inner & 0x0007);
                    }
                    break;
                }
            }

            Some(ctx.ok_val(flags as u64))
        }

        ("java/lang/Class", "getAnnotation")
        | ("java/lang/Class", "getDeclaredAnnotation") => {
            let this_id = ctx.this();
            let ann_class_id = ctx.arg(1);
            let ann_obj = annotation::get_class_annotation(ctx.vm, this_id, ann_class_id);

            Some(ctx.ok_val(ann_obj as u64))
        }

        ("java/lang/Class", "isAnnotationPresent") => {
            let this_id = ctx.this();
            let ann_class_id = ctx.arg(1);
            let ann_obj = annotation::get_class_annotation(ctx.vm, this_id, ann_class_id);

            Some(ctx.ok_bool(ann_obj != 0))
        }

        ("java/lang/Class", "getAnnotations")
        | ("java/lang/Class", "getDeclaredAnnotations") => {
            let this_id = ctx.this();
            let arr_id = annotation::get_class_annotations_array(ctx.vm, this_id);

            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/lang/ClassLoader", "getSystemClassLoader") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/ClassLoader;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/ClassLoader", "loadClass") => {
            let name_id = ctx.arg(1);
            let name = match ctx.vm.heap.get_string(name_id) {
                Some(name) => name.to_string(),
                None => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let desc = match resolve_class_name(ctx.vm, &name, false) {
                Some(desc) => desc,
                None => return Some(Err(format!("java.lang.ClassNotFoundException: {}", name))),
            };
            let id = ctx.vm.get_or_create_class_object(&desc);

            Some(ctx.ok_val(id as u64))
        }

        (cls, "<init>")
            if cls.contains("Throwable")
                || cls.contains("Exception")
                || cls.contains("Error") => {
            let this_id = ctx.arg(0);
            if this_id != 0 {
                ctx.vm.record_exception_trace(this_id);
            }
            if ctx.args.len() > 1 {
                let arg1 = ctx.arg(1);
                if ctx.vm.heap.get_string(arg1).is_some() {
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), arg1);
                    }
                } else if matches!(ctx.vm.heap.get(arg1), Some(DalvikObject::Instance { .. }))
                    && crate::native::receiver_belongs_to(ctx.vm, arg1, "java/lang/Throwable") {
                    // Throwable(Throwable): detail message is
                    // the cause toString.
                    let cause_text = match ctx.vm.heap.get(arg1) {
                        Some(DalvikObject::Instance { class_name, fields }) => {
                            let name = clean_class_name(class_name).replace('/', ".");
                            let msg_id = fields.get(crate::vm::FIELD_DETAIL_MESSAGE).copied().unwrap_or(0);
                            match ctx.vm.heap.get_string(msg_id) {
                                Some(msg) => format!("{}: {}", name, msg),
                                None => name,
                            }
                        }
                        _ => String::new(),
                    };
                    let msg_id = ctx.vm.heap.alloc_string(&cause_text);
                    if let Some(DalvikObject::Instance { fields, .. }) =
                        ctx.vm.heap.get_mut(this_id)
                    {
                        fields.insert("cause".to_string(), arg1);
                        fields.insert("exception".to_string(), arg1);
                        fields.insert("causeSet".to_string(), 1);
                        fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), msg_id);
                    }
                }
            }

            if ctx.args.len() > 2 {
                let arg2 = ctx.arg(2);
                if matches!(ctx.vm.heap.get(arg2), Some(DalvikObject::Instance { .. }))
                    && crate::native::receiver_belongs_to(ctx.vm, arg2, "java/lang/Throwable")
                    && let Some(DalvikObject::Instance { fields, .. }) =
                    ctx.vm.heap.get_mut(this_id)
                {
                    fields.insert("cause".to_string(), arg2);
                    fields.insert("exception".to_string(), arg2);
                    fields.insert("causeSet".to_string(), 1);
                }
            }

            Some(ctx.ok_void())
        }

        ("java/lang/ExceptionInInitializerError", "getException") => {
            let this_id = ctx.arg(0);
            let ex_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
            {
                fields
                    .get("exception")
                    .or_else(|| fields.get("cause"))
                    .copied()
                    .unwrap_or(0)
            } else {
                0
            };

            Some(ctx.ok_val(ex_id as u64))
        }

        (cls, "getMessage") | (cls, "getLocalizedMessage")
            if cls.contains("Throwable") || cls.contains("Exception") || cls.contains("Error") => {
            let this_id = ctx.arg(0);
            let msg_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
            {
                fields
                    .get(crate::vm::FIELD_DETAIL_MESSAGE)
                    .or_else(|| fields.get("message"))
                    .copied()
                    .unwrap_or(0)
            } else {
                0
            };

            Some(ctx.ok_val(msg_id as u64))
        }

        (cls, crate::vm::METHOD_TO_STRING)
            if cls.contains("Throwable") || cls.contains("Exception") || cls.contains("Error") => {
            let this_id = ctx.arg(0);
            let (class_name, msg_id) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, fields }) => {
                    let msg_id = fields.get(crate::vm::FIELD_DETAIL_MESSAGE).or_else(|| fields.get("message")).copied().unwrap_or(0);

                    (*class_name, msg_id)
                }

                _ => (crate::vm::intern_class_name(&format!("L{};", cls)), 0),
            };

            let name = clean_class_name(class_name).replace('/', ".");
            let text = match ctx.vm.heap.get_string(msg_id) {
                Some(msg) => format!("{}: {}", name, msg),
                None => name,
            };

            let id = ctx.vm.heap.alloc_string(&text);

            Some(ctx.ok_val(id as u64))
        }

        (cls, "getCause")
            if cls.contains("Throwable") || cls.contains("Exception") || cls.contains("Error") => {
            let this_id = ctx.arg(0);
            let cause_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
            {
                fields
                    .get("cause")
                    .or_else(|| fields.get("exception"))
                    .copied()
                    .unwrap_or(0)
            } else {
                0
            };

            Some(ctx.ok_val(cause_id as u64))
        }

        (cls, "initCause")
            if cls.contains("Throwable") || cls.contains("Exception") || cls.contains("Error") => {
            let this_id = ctx.arg(0);
            let cause_id = ctx.arg(1);

            if cause_id == this_id {
                return Some(Err("java.lang.IllegalArgumentException: Self-causation not permitted".to_string()));
            }
            let already_set = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("causeSet").copied().unwrap_or(0) != 0
                        || fields.get("cause").copied().unwrap_or(0) != 0
                }
                _ => false,
            };
            if already_set {
                return Some(Err("java.lang.IllegalStateException: Can't overwrite cause".to_string()));
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("cause".to_string(), cause_id);
                fields.insert("exception".to_string(), cause_id);
                fields.insert("causeSet".to_string(), 1);
            }

            Some(ctx.ok_val(this_id as u64))
        }

        (cls, "fillInStackTrace")
            if cls.contains("Throwable") || cls.contains("Exception") || cls.contains("Error") => {
            let this_id = ctx.arg(0);
            if this_id != 0 {
                ctx.vm.record_exception_trace(this_id);
            }

            Some(ctx.ok_val(this_id as u64))
        }

        (cls, "getStackTrace")
            if cls.contains("Throwable") || cls.contains("Exception") || cls.contains("Error") => {
            let this_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
                && let Some(&arr_id) = fields.get("stackTrace") {
                return Some(ctx.ok_val(arr_id as u64));
            }

            let frames: Vec<crate::vm::StackFrameInfo> = ctx.vm.exception_traces.get(&this_id).cloned().unwrap_or_else(|| {
                ctx.vm.call_stack.iter().map(|f| crate::vm::StackFrameInfo {
                    class_name: f.class_name().to_string(),
                    method_name: f.method_name().to_string(),
                    pc: f.pc as usize,
                    debug_info_off: f.debug_info_off(),
                }).collect()
            });

            let mut elem_ids = Vec::with_capacity(frames.len());

            for f in frames.iter().rev() {
                let clean_cls = clean_class_name(&f.class_name).replace('/', ".");
                let cls_str_id = ctx.vm.heap.alloc_string(&clean_cls);
                let meth_str_id = ctx.vm.heap.alloc_string(&f.method_name);
                let (source_file, line_num) = ctx.vm.resolve_frame_location(f);
                let file_str_id = ctx.vm.heap.alloc_string(&source_file);
                let line_val = line_num.unwrap_or(0);
                let mut fields = crate::hash::InternalMap::default();

                fields.insert(crate::vm::FIELD_DECLARING_CLASS.to_string(), cls_str_id);
                fields.insert("methodName".to_string(), meth_str_id);
                fields.insert("fileName".to_string(), file_str_id);
                fields.insert("lineNumber".to_string(), line_val);

                let elem_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/lang/StackTraceElement;"),
                    fields: fields.into(),
                });

                elem_ids.push(elem_id);
            }

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/StackTraceElement;"),
                data: ArrayData::Object(elem_ids),
            });

            Some(ctx.ok_val(arr_id as u64))
        }

        (cls, "setStackTrace")
            if cls.contains("Throwable") || cls.contains("Exception") || cls.contains("Error") => {
            let this_id = ctx.arg(0);
            let arr_id = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("stackTrace".to_string(), arr_id);
            }

            Some(ctx.ok_void())
        }

        (cls, "addSuppressed")
            if cls.contains("Throwable") || cls.contains("Exception") || cls.contains("Error") => {
            let this_id = ctx.arg(0);
            let supp_id = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let count = fields.get("suppressed_count").copied().unwrap_or(0);
                fields.insert(format!("suppressed_{}", count), supp_id);
                fields.insert("suppressed_count".to_string(), count + 1);
            }

            Some(ctx.ok_void())
        }

        (cls, "getSuppressed")
            if cls.contains("Throwable") || cls.contains("Exception") || cls.contains("Error") => {
            let this_id = ctx.arg(0);
            let mut list = Vec::new();

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let count = fields.get("suppressed_count").copied().unwrap_or(0);
                for i in 0..count {
                    if let Some(&id) = fields.get(&format!("suppressed_{}", i)) {
                        list.push(id);
                    }
                }
            }

            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/Throwable;"),
                data: ArrayData::Object(list),
            });

            Some(ctx.ok_val(arr_id as u64))
        }

        (cls, "printStackTrace")
            if cls.contains("Throwable") || cls.contains("Exception") || cls.contains("Error") => {
            let this_id = ctx.arg(0);
            let trace = if this_id != 0 {
                ctx.vm.format_exception(this_id)
            } else {
                ctx.vm.format_stack_trace()
            };

            if ctx.args.len() > 1 && ctx.arg(1) != 0 {
                let mut writer_id = ctx.arg(1);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(writer_id)
                    && let Some(&out_id) = fields.get(crate::vm::FIELD_OUT) {
                    writer_id = out_id;
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(writer_id)
                    && let Some(&buf_id) = fields.get(crate::vm::FIELD_BUF) {
                    let mut prev = ctx.vm.heap.get_string(buf_id).unwrap_or("").to_string();
                    prev.push_str(&trace);
                    let new_id = ctx.vm.heap.alloc_string(&prev);

                    if let Some(DalvikObject::Instance { fields: f2, .. }) =
                        ctx.vm.heap.get_mut(writer_id)
                    {
                        f2.insert(crate::vm::FIELD_BUF.to_string(), new_id);
                    }
                }
            } else if !trace.is_empty() {
                eprintln!("{}", trace);
            }

            Some(ctx.ok_void())
        }

        ("java/lang/Enum", "<init>") => {
            let this_id = ctx.arg(0);
            let name_id = ctx.arg(1);
            let ord = ctx.arg(2);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                fields.insert(crate::vm::FIELD_ORDINAL.to_string(), ord);
            }

            Some(ctx.ok_void())
        }

        ("java/lang/Enum", "ordinal") | ("javax/lang/model/SourceVersion", "ordinal") => Some(enum_ordinal(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Enum", "name") | ("java/lang/Enum", crate::vm::METHOD_TO_STRING) | ("javax/lang/model/SourceVersion", "name") | ("javax/lang/model/SourceVersion", crate::vm::METHOD_TO_STRING) => Some(enum_name(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Enum", crate::vm::METHOD_COMPARE_TO) | ("javax/lang/model/SourceVersion", crate::vm::METHOD_COMPARE_TO) => Some(enum_compare_to(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Enum", "getDeclaringClass") => Some(enum_declaring_class(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Enum", crate::vm::METHOD_VALUE_OF) => {
            let class_id = ctx.arg(0);
            let name_id = ctx.arg(1);
            if class_id == 0 || name_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let class_desc = match ctx.vm.heap.get(class_id) {
                Some(DalvikObject::Class(c)) => c.clone(),
                Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
                _ => String::new(),
            };

            let name_str = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();
            if !class_desc.is_empty() {
                if let Err(e) = crate::interp::ensure_class_initialized_vm_error(ctx.vm, &class_desc) {
                    return Some(Err(e.into_message()));
                }

                let val = ctx.vm.get_static_field(&class_desc, &name_str);
                if val != 0 {
                    return Some(ctx.ok_val(val));
                }
            }

            let pretty = clean_class_name(&class_desc).replace(['/', '$'], ".");
            Some(Err(format!("java.lang.IllegalArgumentException: No enum constant {}.{}", pretty, name_str)))
        }

        ("javax/lang/model/SourceVersion", crate::vm::METHOD_VALUE_OF) => {
            let name_id = ctx.arg(0);
            if name_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();
            let val = ctx.vm.get_static_field("Ljavax/lang/model/SourceVersion;", &name);
            if val != 0 {
                return Some(ctx.ok_val(val));
            }

            Some(Err(format!("java.lang.IllegalArgumentException: No enum constant javax.lang.model.SourceVersion.{}", name)))
        }

        ("javax/lang/model/SourceVersion", "values") => {
            let ids = ctx.vm.enum_values.get("Ljavax/lang/model/SourceVersion;").cloned().unwrap_or_default();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljavax/lang/model/SourceVersion;"),
                data: ArrayData::Object(ids),
            });

            Some(ctx.ok_val(arr_id as u64))
        }

        ("javax/lang/model/SourceVersion", "latest") | ("javax/lang/model/SourceVersion", "latestSupported") => {
            let val = ctx.vm.get_static_field("Ljavax/lang/model/SourceVersion;", "RELEASE_17");
            Some(ctx.ok_val(val))
        }

        ("java/lang/System", "currentTimeMillis") => Some(system_current_time_millis(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/System", "nanoTime") => Some(system_nano_time(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/System", "identityHashCode") => Some(system_identity_hash_code(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/System", "lineSeparator") => {
            let sep = ctx.vm.properties["line.separator"].clone();
            let id = ctx.vm.heap.alloc_string(&sep);
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/System", "getProperty") => {
            let key_id = ctx.arg(0);
            let key = ctx.vm.heap.get_string(key_id).unwrap_or("").to_string();
            if let Some(val) = ctx.vm.properties.get(&key) {
                let id = ctx.vm.heap.alloc_string(val);
                Some(ctx.ok_val(id as u64))
            } else if ctx.args.len() > 1 {
                Some(ctx.ok_val(ctx.arg(1) as u64))
            } else {
                Some(ctx.ok_val(0))
            }
        }

        ("java/lang/System", "setProperty") => {
            let key_id = ctx.arg(0);
            let val_id = ctx.arg(1);
            let key = ctx.vm.heap.get_string(key_id).unwrap_or("").to_string();
            let val = ctx.vm.heap.get_string(val_id).unwrap_or("").to_string();

            ctx.vm.properties.insert(key, val);
            Some(ctx.ok_val(val_id as u64))
        }

        ("java/lang/System", "getProperties") => {
            let mut fields = crate::vm::InstanceFields::default();
            let mut size = 0u32;

            for (k, v) in ctx.vm.properties.iter() {
                fields.set_key((size) as usize, ctx.vm.heap.alloc_string(k));
                fields.set_val((size) as usize, ctx.vm.heap.alloc_string(v));
                size += 1;
            }

            fields.set_coll_len((size) as usize);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Properties;"),
                fields,
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/System", "exit") => guest_exit(ctx, ctx.arg_i32(0)),

        ("java/lang/Runtime", "exit") | ("java/lang/Runtime", "halt") => guest_exit(ctx, ctx.arg_i32(1)),

        ("java/lang/System", "arraycopy") => Some(system_arraycopy(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/System", "getenv") => {
            // Guest dispatch carries a receiver slot at arg 0 even
            // for statics; direct calls pass the name at arg 0.
            let name_id = if ctx.args.len() > 1 { ctx.arg(1) } else { ctx.arg(0) };
            if name_id != 0 {
                let name = ctx.vm.heap.get_string(name_id).unwrap_or("");
                if let Ok(val) = std::env::var(name) {
                    let id = ctx.vm.heap.alloc_string(&val);
                    return Some(ctx.ok_val(id as u64));
                }
            }

            Some(ctx.ok_val(0))
        }

        // The unique console instance, or null when standard input
        // or output is not a terminal, exactly the JDK contract.
        // Password callers fall back to System.in on null.
        ("java/lang/System", "console") => {
            if !crate::native::io::console_is_terminal() {
                return Some(ctx.ok_val(0));
            }
            let existing = ctx.vm.get_static_field("Ljava/io/Console;", "cons");
            if existing != 0 {
                return Some(ctx.ok_val(existing));
            }
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/io/Console;"),
                fields: crate::hash::InternalMap::default().into(),
            });
            ctx.vm.set_static_field("Ljava/io/Console;", "cons", id as u64);
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/System", "getSecurityManager") => Some(ctx.ok_val(0)),

        ("java/lang/System", "mapLibraryName") => {
            if ctx.arg(0) == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let libname = ctx.string_arg(0);
            let mapped = format!("lib{}.so", libname);
            let id = ctx.vm.heap.alloc_string(&mapped);

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/System", "load") => {
            let path_id = ctx.arg(0);
            if path_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let path = ctx.vm.heap.get_string(path_id).unwrap_or("").to_string();

            if !std::path::Path::new(&path).exists() {
                return Some(Err(format!("java.lang.UnsatisfiedLinkError: {}: cannot open shared object file: No such file or directory", path)));
            }

            Some(Err(format!("java.lang.UnsatisfiedLinkError: {}: native libraries cannot be loaded by this VM", path)))
        }

        ("java/lang/System", "loadLibrary") => {
            let name_id = ctx.arg(0);
            if name_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let name = ctx.vm.heap.get_string(name_id).unwrap_or("").to_string();

            Some(Err(format!("java.lang.UnsatisfiedLinkError: no {} in java.library.path", name)))
        }

        ("java/lang/Runtime", "getRuntime") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/Runtime;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Runtime", "availableProcessors") => {
            let cores = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4) as u64;
            Some(ctx.ok_val(cores))
        }

        ("java/lang/Runtime", "maxMemory") | ("java/lang/Runtime", "totalMemory") => {
            Some(ctx.ok_val(ctx.vm.max_heap_bytes as u64))
        }
        ("java/lang/Runtime", "freeMemory") => {
            Some(ctx.ok_val((ctx.vm.max_heap_bytes / 2) as u64))
        }

        ("java/lang/Runtime", "gc") | ("java/lang/System", "gc") => {
            ctx.vm.collect_garbage();
            Some(ctx.ok_void())
        }

        ("java/lang/Thread", "<init>") => {
            let this_id = ctx.this();
            let mut target_id = 0;
            let mut name_id = 0;

            for &arg in ctx.rest_args(1) {
                if arg != 0 {
                    match ctx.vm.heap.get(arg) {
                        Some(DalvikObject::String(_)) => {
                            name_id = arg;
                        }

                        Some(DalvikObject::Instance { class_name, .. })
                            if &**class_name != "Ljava/lang/ThreadGroup;" => {
                                target_id = arg;
                            }

                        _ => {}
                    }
                }
            }

            if name_id == 0 {
                let count = ctx.vm.get_static_field("java/lang/Thread", "__threadCount") + 1;
                ctx.vm.set_static_field("java/lang/Thread", "__threadCount", count);
                name_id = ctx.vm.heap.alloc_string_owned(format!("Thread-{}", count));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
                if target_id != 0 {
                    fields.insert(crate::vm::FIELD_TARGET.to_string(), target_id);
                }

                fields.insert("started".to_string(), 0);
                fields.insert(crate::vm::FIELD_ALIVE.to_string(), 0);
                fields.insert("interrupted".to_string(), 0);
                fields.insert("priority".to_string(), 5);
                fields.insert("daemon".to_string(), 0);
            }

            Some(ctx.ok_void())
        }

        ("java/lang/Thread", "currentThread") => {
            let id = ctx.vm.current_thread_object();
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/ThreadLocal", "<init>") | ("java/lang/InheritableThreadLocal", "<init>") => {
            let this_id = ctx.this();
            if clean == "java/lang/InheritableThreadLocal"
                && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("_tl_inheritable".to_string(), 1);
            }
            Some(ctx.ok_void())
        }

        ("java/lang/ThreadLocal", "initialValue") | ("java/lang/InheritableThreadLocal", "initialValue") => {
            Some(ctx.ok_val(0))
        }

        ("java/lang/InheritableThreadLocal", "childValue") => {
            Some(ctx.ok_val(ctx.arg(1) as u64))
        }

        ("java/lang/ThreadLocal", "withInitial") => {
            let supplier_id = ctx.arg(0);
            if supplier_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("_tl_supplier".to_string(), supplier_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/ThreadLocal;"),
                fields: fields.into(),
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/ThreadLocal", "get") | ("java/lang/InheritableThreadLocal", "get") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let thread_id = ctx.vm.current_thread_object();
            let present = field_u32(ctx.vm, thread_id, &thread_local_present_key(this_id)) != 0;
            if present {
                let value = field_u32(ctx.vm, thread_id, &thread_local_value_key(this_id));
                return Some(ctx.ok_val(value as u64));
            }
            let supplier_id = field_u32(ctx.vm, this_id, "_tl_supplier");
            let value = if supplier_id != 0 {
                match invoke_instance_method(ctx.vm, supplier_id, "get", &[]) {
                    Ok(v) => v as u32,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                match invoke_instance_method(ctx.vm, this_id, "initialValue", &[]) {
                    Ok(v) => v as u32,
                    Err(e) => return Some(Err(e)),
                }
            };
            thread_local_set(ctx.vm, this_id, value);
            Some(ctx.ok_val(value as u64))
        }

        ("java/lang/ThreadLocal", "set") | ("java/lang/InheritableThreadLocal", "set") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            thread_local_set(ctx.vm, this_id, ctx.arg(1));
            Some(ctx.ok_void())
        }

        ("java/lang/ThreadLocal", "remove") | ("java/lang/InheritableThreadLocal", "remove") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let thread_id = ctx.vm.current_thread_object();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(thread_id) {
                fields.remove(&thread_local_value_key(this_id));
                fields.remove(&thread_local_present_key(this_id));
            }
            Some(ctx.ok_void())
        }

        ("java/lang/Thread", "getName") => {
            let this_id = ctx.this();
            let name_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get(crate::vm::FIELD_NAME).copied().unwrap_or(0)
                }
                _ => 0,
            };

            let res_id = if name_id != 0 {
                name_id
            } else {
                ctx.vm.heap.alloc_string("main")
            };

            Some(ctx.ok_val(res_id as u64))
        }

        ("java/lang/Thread", "setName") => {
            let this_id = ctx.this();
            let name_id = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
            }

            Some(ctx.ok_void())
        }

        ("java/lang/Thread", "getId") => {
            let this_id = ctx.this();
            Some(ctx.ok_val(this_id as u64))
        }

        ("java/lang/Thread", "getPriority") => {
            let this_id = ctx.this();
            let p = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("priority").copied().unwrap_or(5)
                }
                _ => 5,
            };

            Some(ctx.ok_val(p as u64))
        }

        ("java/lang/Thread", "setPriority") => {
            let this_id = ctx.this();
            let p = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("priority".to_string(), p.clamp(1, 10));
            }

            Some(ctx.ok_void())
        }

        ("java/lang/Thread", "isDaemon") => {
            Some(ctx.ok_bool(field_u32(ctx.vm, ctx.this(), "daemon") != 0))
        }

        ("java/lang/Thread", "setDaemon") => {
            let this_id = ctx.this();
            let d = ctx.arg(1);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("daemon".to_string(), d);
            }

            Some(ctx.ok_void())
        }

        ("java/lang/Thread", "getContextClassLoader") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
                && let Some(&loader_id) = fields.get("contextClassLoader") {
                return Some(ctx.ok_val(loader_id as u64));
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/lang/ClassLoader;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("contextClassLoader".to_string(), id);
            }

            Some(ctx.ok_val(id as u64))
        }

        ("java/lang/Thread", "setContextClassLoader") => {
            let this_id = ctx.this();
            let loader_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("contextClassLoader".to_string(), loader_id);
            }

            Some(ctx.ok_void())
        }

        ("java/lang/Thread", "sleep") => {
            let (millis, nanos) = if ctx.args.len() <= 1 {
                (ctx.arg_i32(0) as i64, 0u32)
            } else if ctx.args.len() == 2 {
                (ctx.arg_u64(0) as i64, 0u32)
            } else {
                (ctx.arg_u64(0) as i64, ctx.arg(2))
            };

            if millis < 0 {
                return Some(Err("java.lang.IllegalArgumentException: timeout value is negative".to_string()));
            }
            if nanos > 999999 {
                return Some(Err("java.lang.IllegalArgumentException: nanosecond timeout value out of range".to_string()));
            }

            let duration = std::time::Duration::from_millis(millis as u64) + std::time::Duration::from_nanos(nanos as u64);
            match ctx.vm.thread_sleep(duration) {
                Ok(()) => Some(ctx.ok_void()),
                Err(err) => Some(Err(err)),
            }
        }

        ("java/lang/Thread", "start") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let (is_started, target_id, daemon) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("started").copied().unwrap_or(0) != 0,
                    fields.get(crate::vm::FIELD_TARGET).copied().unwrap_or(0),
                    fields.get("daemon").copied().unwrap_or(0) != 0,
                ),
                _ => (false, 0, false),
            };

            if is_started {
                return Some(Err("java.lang.IllegalThreadStateException: Thread already started".to_string()));
            }
            if ctx.vm.is_shutdown() {
                return Some(Err("java.lang.IllegalStateException: vm is shut down".to_string()));
            }
            if let Err(e) = inherit_thread_locals(ctx.vm, this_id) {
                return Some(Err(e));
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("started".to_string(), 1);
                fields.insert(crate::vm::FIELD_ALIVE.to_string(), 1);
            }

            let vm_ptr = ctx.vm as *mut Vm as usize;
            let spawned = std::thread::Builder::new()
                .stack_size(64 * 1024 * 1024)
                .spawn(move || {
                    crate::threading::run_guest_thread(move || {
                        crate::threading::set_current_thread(this_id);
                        // SAFETY: run_guest_thread holds the GIL for the whole body, so only one thread uses the Vm at a time. The Vm must stay at a stable address while this thread lives; Vm::shutdown and drop abort and join it before the Vm storage is freed, and the CLI exits the process rather than dropping the Vm while daemon threads live.
                        let vm = unsafe { &mut *(vm_ptr as *mut Vm) };
                        // A guest thread is a new execution owner: swap
                        // in its own call stack before running, or its
                        // frames land on whichever thread ran last and
                        // outlive their FrameInfo locals.
                        crate::vm::exec_enter(vm);
                        let run_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match invoke_instance_method(vm, this_id, "run", &[]) {
                            Ok(_) => Ok(()),
                            Err(e) if target_id != 0 => {
                                if e.contains("not found") {
                                    invoke_instance_method(vm, target_id, "run", &[]).map(|_| ())
                                } else {
                                    Err(e)
                                }
                            }
                            Err(e) if e.contains("not found") => Ok(()),
                            Err(e) => Err(e),
                        }));

                        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                            fields.insert(crate::vm::FIELD_ALIVE.to_string(), 0);
                            fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
                        }

                        match run_res {
                            Ok(Ok(())) => {}
                            Ok(Err(e)) => eprintln!("Exception in thread \"{}\" {}", this_id, e),
                            Err(payload) if payload.downcast_ref::<crate::vm::VmShutdown>().is_none() => {
                                eprintln!("Exception in thread \"{}\" host panic caught, thread terminated", this_id);
                            }
                            Err(_) => {}
                        }
                        crate::vm::exec_exit();
                    });
                });

            match spawned {
                Ok(handle) => {
                    crate::threading::register_for(handle, daemon, vm_ptr);
                    Some(ctx.ok_void())
                }

                Err(e) => {
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert(crate::vm::FIELD_ALIVE.to_string(), 0);
                        fields.insert(crate::vm::FIELD_DONE.to_string(), 1);
                    }

                    Some(Err(format!("java.lang.OutOfMemoryError: unable to create new native thread: {}", e)))
                }
            }
        }

        ("java/lang/Thread", "run") => {
            let this_id = ctx.this();
            let target_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get(crate::vm::FIELD_TARGET).copied().unwrap_or(0)
                }
                _ => 0,
            };

            if target_id != 0
                && let Err(e) = invoke_instance_method(ctx.vm, target_id, "run", &[]) {
                return Some(Err(e));
            }

            Some(ctx.ok_void())
        }

        ("java/lang/Thread", "isAlive") => {
            Some(ctx.ok_bool(field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_ALIVE) != 0))
        }

        ("java/lang/Thread", "join") => {
            let millis = if ctx.args.len() >= 3 {
                ctx.arg_u64(1) as i64
            } else if ctx.args.len() == 2 {
                ctx.arg_i32(1) as i64
            } else {
                0
            };

            if millis < 0 {
                return Some(Err("java.lang.IllegalArgumentException: timeout value is negative".to_string()));
            }

            let this_id = ctx.this();
            let nanos = if ctx.args.len() >= 4 { ctx.arg(3) } else { 0 };
            if nanos > 999999 {
                return Some(Err("java.lang.IllegalArgumentException: nanosecond timeout value out of range".to_string()));
            }

            let deadline = if millis > 0 || nanos > 0 {
                Some(std::time::Instant::now() + std::time::Duration::from_millis(millis as u64) + std::time::Duration::from_nanos(nanos as u64))
            } else {
                None
            };

            let cur_thread = ctx.vm.current_thread_object();
            loop {
                let alive = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        fields.get(crate::vm::FIELD_ALIVE).copied().unwrap_or(0) != 0
                    }
                    _ => false,
                };

                if !alive {
                    break;
                }

                if ctx.vm.take_interrupted(cur_thread) {
                    return Some(Err("java.lang.InterruptedException".to_string()));
                }

                let slice = match deadline {
                    Some(deadline) => {
                        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
                        if remaining.is_zero() {
                            break;
                        }

                        remaining.min(std::time::Duration::from_millis(1))
                    }
                    None => std::time::Duration::from_millis(1),
                };

                ctx.vm.block_current_thread(cur_thread, Some(slice));
            }

            Some(ctx.ok_void())
        }

        ("java/lang/Thread", "interrupt") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            ctx.vm.interrupt_thread(this_id);
            Some(ctx.ok_void())
        }

        ("java/lang/Thread", "isInterrupted") => {
            let this_id = ctx.this();
            Some(ctx.ok_bool(ctx.vm.thread_interrupted(this_id)))
        }

        ("java/lang/Thread", "interrupted") => {
            let cur_thread = ctx.vm.current_thread_object();
            let was_interrupted = ctx.vm.take_interrupted(cur_thread);
            Some(ctx.ok_bool(was_interrupted))
        }

        ("java/lang/Thread", "yield") => {
            crate::threading::yield_releasing();
            Some(ctx.ok_void())
        }

        ("java/lang/Thread", "holdsLock") => {
            let object_id = ctx.arg(0);
            if object_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            Some(ctx.ok_bool(ctx.vm.holds_monitor(object_id)))
        }

        ("java/lang/Math", "min") | ("java/lang/StrictMath", "min") => {
            if ctx.shorty.starts_with("III") { Some(math_min_int(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
            else if ctx.shorty.starts_with("FFF") { Some(math_min_float(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
            else if ctx.shorty.starts_with("DDD") { Some(math_min_double(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
            else { Some(math_min_long(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
        }

        ("java/lang/Math", "max") | ("java/lang/StrictMath", "max") => {
            if ctx.shorty.starts_with("III") { Some(math_max_int(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
            else if ctx.shorty.starts_with("FFF") { Some(math_max_float(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
            else if ctx.shorty.starts_with("DDD") { Some(math_max_double(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
            else { Some(math_max_long(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
        }

        ("java/lang/Math", "abs") | ("java/lang/StrictMath", "abs") => {
            if ctx.shorty.starts_with("II") { Some(math_abs_int(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
            else if ctx.shorty.starts_with("FF") { Some(math_abs_float(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
            else if ctx.shorty.starts_with("DD") { Some(math_abs_double(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
            else { Some(math_abs_long(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
        }

        ("java/lang/Math", "sqrt") => Some(math_sqrt(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Math", "ceil") => Some(math_ceil(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Math", "floor") | ("java/lang/StrictMath", "floor") => Some(math_floor(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/lang/Math", "pow") | ("java/lang/StrictMath", "pow") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            let b = f64::from_bits(ctx.arg_u64(2));

            Some(ctx.ok_val(a.powf(b).to_bits()))
        }

        ("java/lang/Math", "round") | ("java/lang/StrictMath", "round") => {
            if ctx.shorty.starts_with("IF") || ctx.args.len() == 1 { Some(math_round_float(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
            else { Some(math_round_double(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)) }
        }

        ("java/lang/Math", "sin") | ("java/lang/StrictMath", "sin") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.sin().to_bits()))
        }

        ("java/lang/Math", "cos") | ("java/lang/StrictMath", "cos") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.cos().to_bits()))
        }

        ("java/lang/Math", "tan") | ("java/lang/StrictMath", "tan") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.tan().to_bits()))
        }

        ("java/lang/Math", "asin") | ("java/lang/StrictMath", "asin") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.asin().to_bits()))
        }

        ("java/lang/Math", "acos") | ("java/lang/StrictMath", "acos") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.acos().to_bits()))
        }

        ("java/lang/Math", "atan") | ("java/lang/StrictMath", "atan") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.atan().to_bits()))
        }

        ("java/lang/Math", "atan2") | ("java/lang/StrictMath", "atan2") => {
            let y = f64::from_bits(ctx.arg_u64(0));
            let x = f64::from_bits(ctx.arg_u64(2));

            Some(ctx.ok_val(y.atan2(x).to_bits()))
        }

        ("java/lang/Math", "log") | ("java/lang/StrictMath", "log") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.ln().to_bits()))
        }

        ("java/lang/Math", "log10") | ("java/lang/StrictMath", "log10") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.log10().to_bits()))
        }

        ("java/lang/Math", "exp") | ("java/lang/StrictMath", "exp") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.exp().to_bits()))
        }

        ("java/lang/Math", "rint") | ("java/lang/StrictMath", "rint") => {
            if ctx.shorty.starts_with("FF") {
                let a = f32::from_bits(ctx.arg(0));
                Some(ctx.ok_val(a.round_ties_even().to_bits() as u64))
            } else {
                let a = f64::from_bits(ctx.arg_u64(0));
                Some(ctx.ok_val(a.round_ties_even().to_bits()))
            }
        }

        ("java/lang/Math", "signum") | ("java/lang/StrictMath", "signum") => {
            if ctx.shorty.starts_with("FF") {
                let a = f32::from_bits(ctx.arg(0));
                let r = if a.is_nan() || a == 0.0 { a } else { a.signum() };
                Some(ctx.ok_val(r.to_bits() as u64))
            } else {
                let a = f64::from_bits(ctx.arg_u64(0));
                let r = if a.is_nan() || a == 0.0 { a } else { a.signum() };
                Some(ctx.ok_val(r.to_bits()))
            }
        }

        ("java/lang/Math", "ulp") | ("java/lang/StrictMath", "ulp") => {
            if ctx.shorty.starts_with("FF") {
                let a = f32::from_bits(ctx.arg(0));
                Some(ctx.ok_val(java_ulp_f32(a).to_bits() as u64))
            } else {
                let a = f64::from_bits(ctx.arg_u64(0));
                Some(ctx.ok_val(java_ulp_f64(a).to_bits()))
            }
        }

        ("java/lang/Math", "nextUp") | ("java/lang/StrictMath", "nextUp") => {
            if ctx.shorty.starts_with("FF") {
                let a = f32::from_bits(ctx.arg(0));
                Some(ctx.ok_val(java_next_up_f32(a).to_bits() as u64))
            } else {
                let a = f64::from_bits(ctx.arg_u64(0));
                Some(ctx.ok_val(java_next_up_f64(a).to_bits()))
            }
        }

        ("java/lang/Math", "nextDown") | ("java/lang/StrictMath", "nextDown") => {
            if ctx.shorty.starts_with("FF") {
                let a = f32::from_bits(ctx.arg(0));
                Some(ctx.ok_val(java_next_down_f32(a).to_bits() as u64))
            } else {
                let a = f64::from_bits(ctx.arg_u64(0));
                Some(ctx.ok_val(java_next_down_f64(a).to_bits()))
            }
        }

        ("java/lang/Math", "nextAfter") | ("java/lang/StrictMath", "nextAfter") => {
            if ctx.shorty.starts_with("FFD") {
                let a = f32::from_bits(ctx.arg(0));
                let dir = f64::from_bits(ctx.arg_u64(1));
                let r = if a.is_nan() || dir.is_nan() {
                    f32::NAN
                } else if (a as f64) == dir {
                    a
                } else if dir > a as f64 {
                    java_next_up_f32(a)
                } else {
                    java_next_down_f32(a)
                };

                Some(ctx.ok_val(r.to_bits() as u64))
            } else if ctx.shorty.starts_with("FFF") {
                let a = f32::from_bits(ctx.arg(0));
                let dir = f32::from_bits(ctx.arg(1));
                Some(ctx.ok_val(java_next_after_f32(a, dir).to_bits() as u64))
            } else {
                let a = f64::from_bits(ctx.arg_u64(0));
                let dir = f64::from_bits(ctx.arg_u64(2));
                Some(ctx.ok_val(java_next_after_f64(a, dir).to_bits()))
            }
        }

        ("java/lang/Math", "copySign") | ("java/lang/StrictMath", "copySign") => {
            if ctx.shorty.starts_with("FFF") {
                let m = f32::from_bits(ctx.arg(0));
                let s = f32::from_bits(ctx.arg(1));
                Some(ctx.ok_val(m.copysign(s).to_bits() as u64))
            } else {
                let m = f64::from_bits(ctx.arg_u64(0));
                let s = f64::from_bits(ctx.arg_u64(2));
                Some(ctx.ok_val(m.copysign(s).to_bits()))
            }
        }

        ("java/lang/Math", "hypot") | ("java/lang/StrictMath", "hypot") => {
            let x = f64::from_bits(ctx.arg_u64(0));
            let y = f64::from_bits(ctx.arg_u64(2));

            Some(ctx.ok_val(x.hypot(y).to_bits()))
        }

        ("java/lang/Math", "IEEEremainder") | ("java/lang/StrictMath", "IEEEremainder") => {
            let x = f64::from_bits(ctx.arg_u64(0));
            let y = f64::from_bits(ctx.arg_u64(2));

            Some(ctx.ok_val(java_ieee_remainder(x, y).to_bits()))
        }

        ("java/lang/Math", "scalb") | ("java/lang/StrictMath", "scalb") => {
            if ctx.shorty.starts_with("FFI") {
                let a = f32::from_bits(ctx.arg(0));
                let n = ctx.arg_i32(1);
                Some(ctx.ok_val((a * 2f32.powi(n)).to_bits() as u64))
            } else {
                let a = f64::from_bits(ctx.arg_u64(0));
                let n = ctx.arg_i32(2);
                Some(ctx.ok_val((a * 2f64.powi(n)).to_bits()))
            }
        }

        ("java/lang/Math", "getExponent") | ("java/lang/StrictMath", "getExponent") => {
            if ctx.shorty.starts_with("IF") {
                let a = f32::from_bits(ctx.arg(0));
                let exp = ((a.to_bits() >> 23) & 0xff) as i32;
                let r = if exp == 0xff { 128 } else if exp == 0 { -127 } else { exp - 127 };

                Some(ctx.ok_val(r as u32 as u64))
            } else {
                let a = f64::from_bits(ctx.arg_u64(0));
                let exp = ((a.to_bits() >> 52) & 0x7ff) as i32;
                let r = if exp == 0x7ff { 1024 } else if exp == 0 { -1023 } else { exp - 1023 };

                Some(ctx.ok_val(r as u32 as u64))
            }
        }

        ("java/lang/Math", "expm1") | ("java/lang/StrictMath", "expm1") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.exp_m1().to_bits()))
        }

        ("java/lang/Math", "log1p") | ("java/lang/StrictMath", "log1p") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.ln_1p().to_bits()))
        }

        ("java/lang/Math", "cbrt") | ("java/lang/StrictMath", "cbrt") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.cbrt().to_bits()))
        }

        ("java/lang/Math", "sinh") | ("java/lang/StrictMath", "sinh") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.sinh().to_bits()))
        }

        ("java/lang/Math", "cosh") | ("java/lang/StrictMath", "cosh") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.cosh().to_bits()))
        }

        ("java/lang/Math", "tanh") | ("java/lang/StrictMath", "tanh") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val(a.tanh().to_bits()))
        }

        ("java/lang/Math", "toDegrees") | ("java/lang/StrictMath", "toDegrees") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val((a * 180.0 / std::f64::consts::PI).to_bits()))
        }

        ("java/lang/Math", "toRadians") | ("java/lang/StrictMath", "toRadians") => {
            let a = f64::from_bits(ctx.arg_u64(0));
            Some(ctx.ok_val((a / 180.0 * std::f64::consts::PI).to_bits()))
        }

        ("java/lang/Math", "random") | ("java/lang/StrictMath", "random") => {
            let mut seed = ctx.vm.get_static_field("java/lang/Math", "__randomSeed");
            if seed == 0 {
                seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0x123456789ABCDEF0);
            }

            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            ctx.vm.set_static_field("java/lang/Math", "__randomSeed", seed);

            let val = ((seed >> 11) as f64) / ((1u64 << 53) as f64);
            Some(ctx.ok_val(val.to_bits()))
        }

        _ => None,
    }
}

fn java_ulp_f64(v: f64) -> f64 {
    if v.is_nan() {
        return f64::NAN;
    }
    if v.is_infinite() {
        return f64::INFINITY;
    }
    if v == 0.0 {
        return f64::from_bits(1);
    }
    let exp = ((v.to_bits() >> 52) & 0x7ff) as i64;

    if exp == 0 {
        return f64::from_bits(1);
    }
    if exp >= 53 {
        return f64::from_bits(((exp - 52) as u64) << 52);
    }

    f64::from_bits(1u64 << (exp - 1))
}

fn java_ulp_f32(v: f32) -> f32 {
    if v.is_nan() {
        return f32::NAN;
    }
    if v.is_infinite() {
        return f32::INFINITY;
    }
    if v == 0.0 {
        return f32::from_bits(1);
    }
    let exp = ((v.to_bits() >> 23) & 0xff) as i32;

    if exp == 0 {
        return f32::from_bits(1);
    }
    if exp >= 24 {
        return f32::from_bits(((exp - 23) as u32) << 23);
    }

    f32::from_bits(1u32 << (exp - 1))
}

fn java_next_up_f64(v: f64) -> f64 {
    if v.is_nan() || v == f64::INFINITY {
        return v;
    }
    if v == 0.0 {
        return f64::from_bits(1);
    }
    let b = v.to_bits();

    f64::from_bits(if v > 0.0 { b + 1 } else { b - 1 })
}

fn java_next_down_f64(v: f64) -> f64 {
    if v.is_nan() || v == f64::NEG_INFINITY {
        return v;
    }
    if v == 0.0 {
        return -f64::from_bits(1);
    }
    let b = v.to_bits();

    f64::from_bits(if v > 0.0 { b - 1 } else { b + 1 })
}

fn java_next_after_f64(start: f64, dir: f64) -> f64 {
    if start.is_nan() || dir.is_nan() {
        return f64::NAN;
    }
    if start == dir {
        return dir;
    }
    if start == 0.0 {
        return f64::from_bits(1).copysign(dir);
    }
    let b = start.to_bits();

    if dir > start {
        f64::from_bits(if start > 0.0 { b + 1 } else { b - 1 })
    } else {
        f64::from_bits(if start > 0.0 { b - 1 } else { b + 1 })
    }
}

fn java_next_up_f32(v: f32) -> f32 {
    if v.is_nan() || v == f32::INFINITY {
        return v;
    }
    if v == 0.0 {
        return f32::from_bits(1);
    }
    let b = v.to_bits();

    f32::from_bits(if v > 0.0 { b + 1 } else { b - 1 })
}

fn java_next_down_f32(v: f32) -> f32 {
    if v.is_nan() || v == f32::NEG_INFINITY {
        return v;
    }
    if v == 0.0 {
        return -f32::from_bits(1);
    }
    let b = v.to_bits();

    f32::from_bits(if v > 0.0 { b - 1 } else { b + 1 })
}

fn java_next_after_f32(start: f32, dir: f32) -> f32 {
    if start.is_nan() || dir.is_nan() {
        return f32::NAN;
    }
    if start == dir {
        return dir;
    }
    if start == 0.0 {
        return f32::from_bits(1).copysign(dir);
    }
    let b = start.to_bits();

    if dir > start {
        f32::from_bits(if start > 0.0 { b + 1 } else { b - 1 })
    } else {
        f32::from_bits(if start > 0.0 { b - 1 } else { b + 1 })
    }
}

fn java_ieee_remainder(x: f64, y: f64) -> f64 {
    if x.is_nan() || y.is_nan() || x.is_infinite() || y == 0.0 {
        return f64::NAN;
    }
    if y.is_infinite() {
        return x;
    }
    let q = (x / y).round_ties_even();
    let r = x - y * q;

    if r == 0.0 {
        return 0.0f64.copysign(x);
    }

    r
}

fn is_primitive_desc(desc: &str) -> bool {
    desc.len() == 1 && "ZBCSIJFDV".contains(desc)
}

fn primitive_simple_name(desc: &str) -> Option<&'static str> {
    match desc {
        "Z" => Some("boolean"),
        "B" => Some("byte"),
        "C" => Some("char"),
        "S" => Some("short"),
        "I" => Some("int"),
        "J" => Some("long"),
        "F" => Some("float"),
        "D" => Some("double"),
        "V" => Some("void"),
        _ => None,
    }
}

fn simple_name_for_desc(desc: &str) -> String {
    let dims = desc.chars().take_while(|&c| c == '[').count();
    if dims > 0 {
        let base = simple_name_for_desc(&desc[dims..]);
        return format!("{}{}", base, "[]".repeat(dims));
    }
    if let Some(name) = primitive_simple_name(desc) {
        return name.to_string();
    }
    let dotted = clean_class_name(desc).replace('/', ".");
    let segment = dotted.rsplit('.').next().unwrap_or(&dotted);

    if let Some(idx) = segment.rfind('$') {
        let tail = &segment[idx + 1..];
        let stripped = tail.trim_start_matches(|c: char| c.is_ascii_digit());
        if stripped.is_empty() {
            return String::new();
        }

        return stripped.to_string();
    }

    segment.to_string()
}

fn class_assignable(vm: &Vm, from: &str, to: &str) -> bool {
    if from == to {
        return true;
    }
    if is_primitive_desc(from) || is_primitive_desc(to) {
        return false;
    }
    if let Some(from_comp) = from.strip_prefix('[') {
        if to == "Ljava/lang/Object;" || to == "Ljava/lang/Cloneable;" || to == "Ljava/io/Serializable;" {
            return true;
        }
        if let Some(to_comp) = to.strip_prefix('[') {
            if is_primitive_desc(from_comp) || is_primitive_desc(to_comp) {
                return from_comp == to_comp;
            }

            return class_assignable(vm, from_comp, to_comp);
        }

        return false;
    }

    if to.starts_with('[') {
        return false;
    }

    crate::interp::is_type_compatible(vm, from, to)
}

// Registered native bodies: registration resolves each declaring
// identity to exactly one of these through the one native route.

pub(crate) fn object_equals<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0);
    if a == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let b = args.get(1).copied().unwrap_or(0);

    Ok(Some(if a == b { 1 } else { 0 }))

}

pub(crate) fn object_hash_code<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(args.first().copied().unwrap_or(0) as u64))

}

pub(crate) fn object_init<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, _args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(None)

}

pub(crate) fn object_get_class<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if this_id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    if let Some(id) = vm.heap.class_object_for(this_id) {
        return Ok(Some(id as u64));
    }

    let class_str = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
        Some(DalvikObject::String(_)) => crate::vm::intern_class_name("Ljava/lang/String;"),
        Some(DalvikObject::Class(_)) => crate::vm::intern_class_name("Ljava/lang/Class;"),
        Some(DalvikObject::Array { element_type, .. }) => crate::vm::intern_class_name(&format!("[{}", element_type)),
        _ => crate::vm::intern_class_name("Ljava/lang/Object;"),
    };

    let id = vm.get_or_create_class_object(class_str);

    Ok(Some(id as u64))

}

pub(crate) fn math_min_int<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0) as i32;
    let b = args.get(1).copied().unwrap_or(0) as i32;

    Ok(Some(a.min(b) as u32 as u64))

}

pub(crate) fn math_max_int<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0) as i32;
    let b = args.get(1).copied().unwrap_or(0) as i32;

    Ok(Some(a.max(b) as u32 as u64))

}

pub(crate) fn math_abs_int<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0) as i32;
    Ok(Some(a.wrapping_abs() as u32 as u64))

}

pub(crate) fn arg_i64(args: &[u32], idx: usize) -> i64 {
    let low = args.get(idx).copied().unwrap_or(0) as u64;
    let high = args.get(idx + 1).copied().unwrap_or(0) as u64;

    (low | (high << 32)) as i64
}

pub(crate) fn arg_f64(args: &[u32], idx: usize) -> f64 {
    f64::from_bits(arg_i64(args, idx) as u64)
}

pub(crate) fn java_min_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == b {
        if a == 0.0 { return if a.is_sign_negative() { a } else { b }; }
        return a;
    }

    if a < b { a } else { b }
}

pub(crate) fn java_max_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == b {
        if a == 0.0 { return if a.is_sign_negative() { b } else { a }; }
        return a;
    }

    if a > b { a } else { b }
}

pub(crate) fn java_min_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == b {
        if a == 0.0 { return if a.is_sign_negative() { a } else { b }; }
        return a;
    }

    if a < b { a } else { b }
}

pub(crate) fn java_max_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == b {
        if a == 0.0 { return if a.is_sign_negative() { b } else { a }; }
        return a;
    }

    if a > b { a } else { b }
}

pub(crate) fn math_min_long<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(arg_i64(args, 0).min(arg_i64(args, 2)) as u64))

}

pub(crate) fn math_max_long<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(arg_i64(args, 0).max(arg_i64(args, 2)) as u64))

}

pub(crate) fn math_abs_long<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(arg_i64(args, 0).wrapping_abs() as u64))

}

pub(crate) fn math_min_float<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a = f32::from_bits(args.first().copied().unwrap_or(0));
    let b = f32::from_bits(args.get(1).copied().unwrap_or(0));

    Ok(Some(java_min_f32(a, b).to_bits() as u64))

}

pub(crate) fn math_max_float<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a = f32::from_bits(args.first().copied().unwrap_or(0));
    let b = f32::from_bits(args.get(1).copied().unwrap_or(0));

    Ok(Some(java_max_f32(a, b).to_bits() as u64))

}

pub(crate) fn math_abs_float<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a = f32::from_bits(args.first().copied().unwrap_or(0));
    Ok(Some(a.abs().to_bits() as u64))

}

pub(crate) fn math_min_double<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(java_min_f64(arg_f64(args, 0), arg_f64(args, 2)).to_bits()))

}

pub(crate) fn math_max_double<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(java_max_f64(arg_f64(args, 0), arg_f64(args, 2)).to_bits()))

}

pub(crate) fn math_abs_double<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(arg_f64(args, 0).abs().to_bits()))

}

pub(crate) fn math_sqrt<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(arg_f64(args, 0).sqrt().to_bits()))

}

pub(crate) fn math_ceil<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(arg_f64(args, 0).ceil().to_bits()))

}

pub(crate) fn math_floor<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(arg_f64(args, 0).floor().to_bits()))

}

pub(crate) fn math_round_float<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a = f32::from_bits(args.first().copied().unwrap_or(0));
    let res = if a.is_nan() { 0i32 } else { (a + 0.5f32).floor() as i32 };

    Ok(Some(res as u32 as u64))

}

pub(crate) fn math_round_double<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a = arg_f64(args, 0);
    let res = if a.is_nan() { 0i64 } else { (a + 0.5f64).floor() as i64 };

    Ok(Some(res as u64))

}

pub(crate) fn system_identity_hash_code<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(args.first().copied().unwrap_or(0) as u64))

}

pub(crate) fn system_current_time_millis<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, _args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    Ok(Some(ms))

}

pub(crate) fn system_nano_time<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, _args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
    Ok(Some(ns))

}

pub(crate) fn system_arraycopy<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let src_id = args.first().copied().unwrap_or(0);
    let src_pos = args.get(1).copied().unwrap_or(0) as usize;
    let dst_id = args.get(2).copied().unwrap_or(0);
    let dst_pos = args.get(3).copied().unwrap_or(0) as usize;
    let length = args.get(4).copied().unwrap_or(0) as usize;

    crate::native::common::arraycopy_checked(vm, src_id, src_pos, dst_id, dst_pos, length)?;
    Ok(None)

}

fn primitive_name(desc: &str) -> Option<&'static str> {
    match desc {
        "Z" => Some("boolean"),
        "B" => Some("byte"),
        "C" => Some("char"),
        "S" => Some("short"),
        "I" => Some("int"),
        "J" => Some("long"),
        "F" => Some("float"),
        "D" => Some("double"),
        "V" => Some("void"),
        _ => None,
    }
}

pub(crate) fn enum_compare_to<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    let a_ord = match vm.heap.get(a_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(0) as i32,
        _ => 0,
    };

    let b_ord = match vm.heap.get(b_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(0) as i32,
        _ => 0,
    };

    Ok(Some((a_ord - b_ord) as u32 as u64))

}

pub(crate) fn enum_name<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let name = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_NAME).copied().unwrap_or(0),
        _ => 0,
    };

    Ok(Some(name as u64))

}

pub(crate) fn enum_ordinal<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let ord = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(0),
        _ => 0,
    };

    Ok(Some(ord as u64))

}

pub(crate) fn enum_declaring_class<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if this_id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    // JDK rule: the enum class itself, unless the constant has a
    // constant-specific body, whose anonymous subclass superclass is
    // the enum class.
    let class_name = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => clean_class_name(class_name).to_string(),
        _ => return Err("java.lang.IllegalArgumentException".to_string()),
    };

    let desc = format!("L{};", class_name);
    let superclass = vm.dex_files.iter().find_map(|dex| {
        let def = dex.find_class(&desc)?;
        dex.get_type_name(def.superclass_idx).map(|name| clean_class_name(name).to_string())
    }).or_else(|| crate::native::common::native_parents(&class_name).first().map(|parent| parent.to_string()));

    let declaring = match superclass.as_deref() {
        Some("java/lang/Enum") | None => class_name,
        Some(parent) => parent.to_string(),
    };

    let id = vm.get_or_create_class_object(crate::vm::intern_class_name(&format!("L{};", declaring)));
    Ok(Some(id as u64))
}
