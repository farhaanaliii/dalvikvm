use super::*;
pub(super) fn zeroed_vec<T: Copy>(len: usize, zero: T) -> Option<Vec<T>> {
    let mut values = Vec::new();
    values.try_reserve_exact(len).ok()?;
    values.resize(len, zero);
    Some(values)
}
pub(super) fn throw_pending_oom(
    vm: &mut Vm,
    dex: &DexFile,
    frame: &mut CallFrame,
    pre: &crate::opcode::PredecodedCode,
    pc_before: usize,
) -> Option<Result<usize, VmError>> {
    if !vm.pending_oom {
        return None;
    }
    vm.pending_oom = false;
    vm.heap.oom_pending = false;
    let ex_id = match vm.caught_exception {
        Some(id) if matches!(vm.heap.get(id), Some(DalvikObject::Instance { class_name, .. }) if *class_name == "Ljava/lang/OutOfMemoryError;") => id,
        _ => new_exception_id(vm, "Ljava/lang/OutOfMemoryError;", "Java heap space"),
    };
    vm.update_top_pc(pc_before);
    vm.caught_exception = Some(ex_id);
    vm.record_exception_trace(ex_id);

    if let Some(target_pc) = find_catch_handler(vm, dex, frame.code, pc_before, "Ljava/lang/OutOfMemoryError;") {
        let idx = pre.pc_to_idx.get(target_pc).copied().unwrap_or(u32::MAX) as usize;
        frame.pc = pre.insn_pcs.get(idx).copied().unwrap_or(target_pc as u32) as usize;
        return Some(Ok(idx));
    }

    let formatted = vm.format_exception(ex_id);
    Some(Err(if !formatted.is_empty() {
        formatted
    } else {
        "java.lang.OutOfMemoryError: Java heap space".to_string()
    }.into()))
}

pub(super) fn new_exception_id(vm: &mut Vm, ex_desc: &str, message: &str) -> u32 {
    // An empty internal message means no message: getMessage must
    // return null, as a no-arg Throwable constructor leaves it. A
    // guest constructor called with "" stores that string itself
    // and never passes through here.
    let mut fields = crate::hash::InternalMap::default();
    if !message.is_empty() {
        let msg_id = vm.heap.alloc_string(message);
        fields.insert(crate::vm::FIELD_DETAIL_MESSAGE.to_string(), msg_id);
    }
    vm.alloc_instance(ex_desc, fields.into())
}

pub(super) fn throw_new_exception(
    vm: &mut Vm,
    dex: &DexFile,
    frame: &mut CallFrame,
    pre: &crate::opcode::PredecodedCode,
    pc_before: usize,
    ex_desc: &str,
    message: &str,
) -> Result<usize, VmError> {
    let ex_id = new_exception_id(vm, ex_desc, message);
    vm.update_top_pc(pc_before);
    vm.caught_exception = Some(ex_id);
    vm.record_exception_trace(ex_id);

    if let Some(target_pc) = find_catch_handler(vm, dex, frame.code, pc_before, ex_desc) {
        let idx = pre.pc_to_idx.get(target_pc).copied().unwrap_or(u32::MAX) as usize;
        frame.pc = pre.insn_pcs.get(idx).copied().unwrap_or(target_pc as u32) as usize;
        return Ok(idx);
    }

    let formatted = vm.format_exception(ex_id);
    Err(if !formatted.is_empty() {
        formatted
    } else {
        format!("{}: {}", ex_desc, message)
    }.into())
}

pub(super) fn find_catch_handler(
    vm: &Vm,
    dex: &DexFile,
    code: &CodeItem,
    pc: usize,
    ex_class: &str,
) -> Option<usize> {
    let pc_u32 = pc as u32;
    for try_item in &code.tries {
        if pc_u32 >= try_item.start_addr && pc_u32 < try_item.start_addr + (try_item.insn_count as u32) {
            if let Some(handler) = code.handlers.iter().find(|h| h.offset == try_item.handler_off) {
                for &(type_idx, addr) in &handler.pairs {
                    if let Some(type_name) = dex.get_type_name(type_idx) {
                        if is_type_compatible(vm, ex_class, type_name) || is_exception_subclass(ex_class, type_name) {
                            return Some(addr as usize);
                        }
                    }
                }
                if let Some(addr) = handler.catch_all_addr {
                    return Some(addr as usize);
                }
            }
        }
    }

    None
}

pub(super) fn is_exception_subclass(ex: &str, target: &str) -> bool {
    if ex == target || target == "Ljava/lang/Throwable;" || target == "Ljava/lang/Object;" {
        return true;
    }

    let ex_clean = clean_class_name(ex).replace('/', ".");
    let target_clean = clean_class_name(target).replace('/', ".");

    if ex_clean == target_clean || target_clean == "java.lang.Throwable" || target_clean == "java.lang.Object" {
        return true;
    }

    let is_runtime = matches!(
        ex_clean.as_str(),
        "java.lang.RuntimeException"
            | "java.lang.NullPointerException"
            | "java.lang.IllegalArgumentException"
            | "java.lang.IllegalStateException"
            | "java.lang.IndexOutOfBoundsException"
            | "java.lang.ArrayIndexOutOfBoundsException"
            | "java.lang.StringIndexOutOfBoundsException"
            | "java.lang.ClassCastException"
            | "java.lang.ArithmeticException"
            | "java.lang.ArrayStoreException"
            | "java.lang.NegativeArraySizeException"
            | "java.lang.NumberFormatException"
            | "java.lang.UnsupportedOperationException"
            | "java.lang.IllegalMonitorStateException"
            | "java.util.NoSuchElementException"
            | "java.util.ConcurrentModificationException"
            | "java.security.InvalidParameterException"
            | "java.nio.charset.UnsupportedCharsetException"
            | "java.nio.charset.IllegalCharsetNameException"
    );

    if is_runtime && (target_clean == "java.lang.RuntimeException" || target_clean == "java.lang.Exception") {
        return true;
    }

    let is_illegal_argument = matches!(
        ex_clean.as_str(),
        "java.lang.NumberFormatException"
            | "java.nio.charset.UnsupportedCharsetException"
            | "java.nio.charset.IllegalCharsetNameException"
            | "java.security.InvalidParameterException"
    );

    if is_illegal_argument && target_clean == "java.lang.IllegalArgumentException" {
        return true;
    }

    let is_index_oob = matches!(
        ex_clean.as_str(),
        "java.lang.StringIndexOutOfBoundsException" | "java.lang.ArrayIndexOutOfBoundsException"
    );

    if is_index_oob && target_clean == "java.lang.IndexOutOfBoundsException" {
        return true;
    }

    let is_io = matches!(
        ex_clean.as_str(),
        "java.io.IOException"
            | "java.io.FileNotFoundException"
            | "java.io.EOFException"
            | "java.util.zip.ZipException"
    );

    if is_io && (target_clean == "java.io.IOException" || target_clean == "java.lang.Exception") {
        return true;
    }

    if target_clean == "java.lang.Exception" {
        return !ex_clean.ends_with("Error");
    }

    if target_clean == "java.lang.Error" {
        return ex_clean.ends_with("Error");
    }

    false
}

pub(super) fn array_element_compatible(vm: &Vm, actual: &str, target: &str) -> bool {
    let mut actual = actual;
    let mut target = target;
    while actual.starts_with('[') && target.starts_with('[') {
        actual = &actual[1..];
        target = &target[1..];
    }
    if actual.starts_with('[') {
        return target == "Ljava/lang/Object;" || target == "Ljava/lang/Cloneable;" || target == "Ljava/io/Serializable;";
    }
    if target.starts_with('[') {
        return false;
    }
    if actual.len() == 1 && "ZBCDFIJS".contains(actual) {
        return actual == target;
    }

    is_type_compatible(vm, actual, target)
}

pub(crate) fn is_instance_of(vm: &Vm, obj_id: u32, target_type: &str) -> bool {
    if obj_id == 0 {
        return false;
    }
    if target_type == "Ljava/lang/Object;" || target_type == "java.lang.Object" {
        return true;
    }

    match vm.heap.get(obj_id) {
        Some(DalvikObject::Instance { class_name, .. }) => {
            is_type_compatible(vm, class_name, target_type)
        }

        Some(DalvikObject::Array { element_type, .. }) => {
            target_type == "Ljava/lang/Object;"
                || target_type == "Ljava/lang/Cloneable;"
                || target_type == "Ljava/io/Serializable;"
                || (target_type.starts_with('[') && array_element_compatible(vm, element_type, &target_type[1..]))
        }

        Some(DalvikObject::String(_)) => {
            let t = clean_class_name(target_type).replace('/', ".");
            matches!(
                t.as_str(),
                "java.lang.String"
                    | "java.lang.CharSequence"
                    | "java.lang.Comparable"
                    | "java.io.Serializable"
                    | "java.lang.Object"
            )
        }

        Some(DalvikObject::Class(_)) => {
            let t = clean_class_name(target_type).replace('/', ".");
            t == "java.lang.Class"
                || t == "java.lang.Object"
                || t == "java.io.Serializable"
                || t == "java.lang.reflect.Type"
                || t == "java.lang.reflect.GenericDeclaration"
                || t == "java.lang.reflect.AnnotatedElement"
        }

        _ => target_type == "Ljava/lang/Object;",
    }
}

// Checkcast throws only on provable incompatibility. The native hierarchy
// table is incomplete, so an instance of a native class with no modeled
// parents cast to an unmodeled interface cannot be proven wrong and stays
// lenient; forged ids, array/primitive mismatches, dex-defined targets,
// final targets, and complete hierarchies that never reach the target all
// throw ClassCastException.
pub(crate) fn checkcast_ok(vm: &Vm, obj_id: u32, target_type: &str) -> bool {
    if obj_id == 0 || is_instance_of(vm, obj_id, target_type) {
        return true;
    }

    let class_name = match vm.heap.get(obj_id) {
        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
        Some(DalvikObject::Native(_)) => {
            // Native-resource objects (MessageDigest, Stream, buffers)
            // carry no class_name; only natives create them, so a cast
            // to a non-final, non-dex class cannot be disproven.
            if target_type.starts_with('[') || target_type.len() == 1 {
                return false;
            }

            let target_clean = clean_class_name(target_type);
            if matches!(
                target_clean,
                "java/lang/String" | "java/lang/Integer" | "java/lang/Long" | "java/lang/Double" | "java/lang/Float"
                    | "java/lang/Short" | "java/lang/Byte" | "java/lang/Character" | "java/lang/Boolean"
                    | "java/lang/StringBuilder" | "java/lang/StringBuffer" | "java/lang/Class"
                    | "java/util/regex/Pattern" | "java/util/UUID"
            ) {
                return false;
            }

            return !vm.dex_files.iter().any(|dex| dex.find_class(target_type).is_some());
        }
        _ => return false,
    };

    if target_type.starts_with('[') || target_type.len() == 1 {
        return false;
    }

    let target_clean = clean_class_name(target_type);
    if matches!(
        target_clean,
        "java/lang/String" | "java/lang/Integer" | "java/lang/Long" | "java/lang/Double" | "java/lang/Float"
            | "java/lang/Short" | "java/lang/Byte" | "java/lang/Character" | "java/lang/Boolean"
            | "java/lang/StringBuilder" | "java/lang/StringBuffer" | "java/lang/Class"
            | "java/util/regex/Pattern" | "java/util/UUID"
    ) {
        return false;
    }

    if vm.dex_files.iter().any(|dex| dex.find_class(target_type).is_some()) {
        return false;
    }

    !hierarchy_reaches_object(vm, class_name)
}

pub(super) fn hierarchy_reaches_object(vm: &Vm, actual: &str) -> bool {
    let start = if actual.starts_with('L') && actual.ends_with(';') {
        actual.to_string()
    } else {
        format!("L{};", clean_class_name(actual).replace('.', "/"))
    };

    let mut queue = std::collections::VecDeque::new();
    queue.push_back(start);
    let mut visited = std::collections::HashSet::new();

    while let Some(curr) = queue.pop_front() {
        if curr == "Ljava/lang/Object;" {
            return true;
        }
        if !visited.insert(curr.clone()) {
            continue;
        }

        for dex in &vm.dex_files {
            if let Some(def) = dex.find_class(&curr) {
                if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                    if let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                        queue.push_back(super_name.to_string());
                    }
                }

                for &iface_idx in &def.interfaces {
                    if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                        queue.push_back(iface_name.to_string());
                    }
                }

                break;
            }
        }

        for parent in crate::native::common::native_parents(clean_class_name(&curr)) {
            queue.push_back(format!("L{};", parent));
        }
    }

    false
}

pub(crate) fn is_type_compatible(vm: &Vm, actual: &str, target: &str) -> bool {
    if actual.as_ptr() == target.as_ptr() && actual.len() == target.len() {
        return true;
    }

    if actual == target {
        return true;
    }

    let key_hash = {
        fn sample(s: &str) -> u64 {
            let bytes = s.as_bytes();
            if bytes.len() >= 8 {
                // SAFETY: len >= 8, so the head word and the tail word ending at len are both inside the slice.
                let head = unsafe { u64::from_le(bytes.as_ptr().cast::<u64>().read_unaligned()) };
                // SAFETY: len >= 8, so the tail word ending at len is inside the slice.
                let tail = unsafe { u64::from_le(bytes.as_ptr().add(bytes.len() - 8).cast::<u64>().read_unaligned()) };
                return (head ^ tail.rotate_left(23)) ^ (bytes.len() as u64).wrapping_mul(0x9e3779b97f4a7c15);
            }

            let mut buf = [0u8; 8];
            buf[..bytes.len()].copy_from_slice(bytes);
            u64::from_le_bytes(buf) ^ (bytes.len() as u64).wrapping_mul(0x9e3779b97f4a7c15)
        }

        (sample(actual) ^ sample(target).rotate_left(31)).wrapping_mul(0xbf58476d1ce4e5b9)
    };
    if let Ok(cache) = vm.type_compat_cache.try_borrow() {
        if let Some(entries) = cache.get(&key_hash) {
            for entry in entries {
                if entry.0 == actual && entry.1 == target {
                    return entry.2;
                }
            }
        }
    }

    let result = is_type_compatible_uncached(vm, actual, target);

    if let Ok(mut cache) = vm.type_compat_cache.try_borrow_mut() {
        cache.entry(key_hash).or_default().push((actual.to_string(), target.to_string(), result));
    }
    result
}

pub(super) fn is_type_compatible_uncached(vm: &Vm, actual: &str, target: &str) -> bool {
    let a_clean = clean_class_name(actual).replace('/', ".");
    let t_clean = clean_class_name(target).replace('/', ".");
    if a_clean == t_clean || t_clean == "java.lang.Object" {
        return true;
    }

    if a_clean == "java.lang.String" {
        if matches!(t_clean.as_str(), "java.lang.CharSequence" | "java.lang.Comparable" | "java.io.Serializable") {
            return true;
        }
    }
    if a_clean.ends_with("List") || a_clean.contains("ArrayList") {
        if matches!(t_clean.as_str(), "java.util.List" | "java.util.Collection" | "java.lang.Iterable") {
            return true;
        }
    }
    if a_clean.ends_with("Set") || a_clean.contains("HashSet") {
        if matches!(t_clean.as_str(), "java.util.Set" | "java.util.Collection" | "java.lang.Iterable") {
            return true;
        }
    }
    if a_clean.ends_with("Map") || a_clean.contains("HashMap") {
        if t_clean == "java.util.Map" {
            return true;
        }
    }

    // Crypto interface hierarchy
    if a_clean.contains("RSAPrivateKey") || a_clean.contains("PrivateKey") {
        if matches!(t_clean.as_str(),
            "java.security.PrivateKey" | "java.security.Key" | "java.security.interfaces.RSAPrivateKey") {
            return true;
        }
    }
    if a_clean.contains("X509Certificate") || a_clean.contains("Certificate") {
        if matches!(t_clean.as_str(),
            "java.security.cert.Certificate" | "java.security.cert.X509Certificate") {
            return true;
        }
    }
    if a_clean == "java.lang.reflect.ParameterizedType" {
        if matches!(t_clean.as_str(), "java.lang.reflect.Type" | "java.lang.reflect.ParameterizedType") {
            return true;
        }
    }

    if is_exception_subclass(actual, target) {
        return true;
    }

    let mut queue = std::collections::VecDeque::new();
    queue.push_back(format!("L{};", clean_class_name(actual)));
    let mut visited = std::collections::HashSet::new();
    let target_desc = format!("L{};", clean_class_name(target));

    while let Some(curr) = queue.pop_front() {
        if !visited.insert(curr.clone()) {
            continue;
        }
        if curr == target_desc {
            return true;
        }

        for dex in &vm.dex_files {
            if let Some(def) = dex.find_class(&curr) {
                if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                    if let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                        if super_name == target_desc {
                            return true;
                        }
                        if super_name != "Ljava/lang/Object;" {
                            queue.push_back(super_name.to_string());
                        }
                    }
                }

                for &iface_idx in &def.interfaces {
                    if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                        if iface_name == target_desc {
                            return true;
                        }
                        queue.push_back(iface_name.to_string());
                    }
                }

                break;
            }
        }
        for parent in crate::native::common::native_parents(clean_class_name(&curr)) {
            queue.push_back(format!("L{};", parent));
        }
    }

    false
}
