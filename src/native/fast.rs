use crate::vm::{DalvikObject, Vm};

pub type FastNativeFn = fn(&mut Vm, &[u32]) -> Result<Option<u64>, String>;

pub fn find_fast_native(clean_class: &str, method_name: &str, sig: Option<&str>) -> Option<FastNativeFn> {
    match (clean_class, method_name) {
        ("java/lang/Object", "<init>") => Some(fast_object_init),
        ("java/lang/Object", "getClass") => Some(fast_object_get_class),
        ("java/lang/System", "arraycopy") => Some(fast_system_arraycopy),
        ("java/lang/Enum", "compareTo") => Some(fast_enum_compare_to),
        ("java/lang/Enum", "ordinal") => Some(fast_enum_ordinal),
        ("java/lang/Math", "min") if sig == Some("(II)I") => Some(fast_math_min_int),
        ("java/lang/Math", "max") if sig == Some("(II)I") => Some(fast_math_max_int),
        ("java/lang/Math", "abs") if sig == Some("(I)I") => Some(fast_math_abs_int),
        ("java/util/Arrays", "equals") => Some(fast_arrays_equals),
        ("java/lang/String", "length") => Some(fast_string_length),
        ("java/lang/String", "charAt") => Some(fast_string_char_at),
        ("java/lang/String", "codePointAt") => Some(fast_string_code_point_at),
        ("java/lang/String", "startsWith") => Some(fast_string_starts_with),
        ("java/lang/String", "endsWith") => Some(fast_string_ends_with),
        ("java/lang/String", "equals") => Some(fast_string_equals),
        ("java/lang/String", "isEmpty") => Some(fast_string_is_empty),
        ("java/lang/String", "hashCode") => Some(fast_string_hash_code),
        ("java/lang/String", "toString") => Some(fast_string_to_string),
        ("java/lang/Character", "charCount") => Some(fast_character_char_count),
        ("java/lang/Character", "isDigit") => Some(fast_character_is_digit),
        ("java/lang/Character", "isWhitespace") => Some(fast_character_is_whitespace),
        ("java/lang/StringBuilder", "length") | ("java/lang/StringBuffer", "length") => Some(fast_string_builder_length),
        ("java/lang/StringBuilder", "toString") | ("java/lang/StringBuffer", "toString") => Some(fast_string_builder_to_string),
        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append")
            if sig == Some("(Ljava/lang/String;)Ljava/lang/StringBuilder;")
                || sig == Some("(Ljava/lang/String;)Ljava/lang/StringBuffer;")
                || sig == Some("(Ljava/lang/String;)Ljava/lang/Appendable;") =>
        {
            Some(fast_string_builder_append_string)
        }
        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append")
            if sig == Some("(C)Ljava/lang/StringBuilder;")
                || sig == Some("(C)Ljava/lang/StringBuffer;")
                || sig == Some("(C)Ljava/lang/Appendable;") =>
        {
            Some(fast_string_builder_append_char)
        }
        ("java/util/ArrayList", "size") if sig == Some("()I") => Some(fast_array_list_size),
        ("java/util/ArrayList", "isEmpty") if sig == Some("()Z") => Some(fast_array_list_is_empty),
        ("java/util/ArrayList", "get") if sig == Some("(I)Ljava/lang/Object;") => Some(fast_array_list_get),
        ("java/util/HashMap", "size") if sig == Some("()I") => Some(fast_hash_map_size),
        ("java/util/HashMap", "isEmpty") if sig == Some("()Z") => Some(fast_hash_map_is_empty),
        ("java/util/HashMap", "get") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some(fast_hash_map_get),
        ("java/util/HashMap", "containsKey") if sig == Some("(Ljava/lang/Object;)Z") => Some(fast_hash_map_contains_key),
        ("java/util/HashSet", "size") if sig == Some("()I") => Some(fast_hash_set_size),
        ("java/util/HashSet", "isEmpty") if sig == Some("()Z") => Some(fast_hash_set_is_empty),
        ("java/util/HashSet", "contains") if sig == Some("(Ljava/lang/Object;)Z") => Some(fast_hash_set_contains),
        ("java/util/Iterator", "hasNext") | ("java/util/ListIterator", "hasNext") if sig == Some("()Z") => Some(fast_iterator_has_next),
        ("java/util/Iterator", "next") | ("java/util/ListIterator", "next") if sig == Some("()Ljava/lang/Object;") => Some(fast_iterator_next),
        ("java/util/Iterator", "hasPrevious") | ("java/util/ListIterator", "hasPrevious") if sig == Some("()Z") => Some(fast_iterator_has_previous),
        ("java/util/Iterator", "previous") | ("java/util/ListIterator", "previous") if sig == Some("()Ljava/lang/Object;") => Some(fast_iterator_previous),
        ("java/util/Iterator", "previousIndex") | ("java/util/ListIterator", "previousIndex") if sig == Some("()I") => Some(fast_iterator_previous_index),
        ("java/util/Iterator", "nextIndex") | ("java/util/ListIterator", "nextIndex") if sig == Some("()I") => Some(fast_iterator_next_index),
        ("java/util/ArrayList", "iterator") | ("java/util/LinkedList", "iterator") | ("java/util/HashSet", "iterator") | ("java/util/Collections$UnmodifiableList", "iterator") if sig == Some("()Ljava/util/Iterator;") => Some(fast_collection_iterator),
        ("java/util/ArrayList", "listIterator") | ("java/util/LinkedList", "listIterator") if sig == Some("()Ljava/util/ListIterator;") || sig == Some("(I)Ljava/util/ListIterator;") => Some(fast_collection_iterator),
        ("java/util/LinkedList", "size") | ("java/util/ArrayDeque", "size") if sig == Some("()I") => Some(fast_array_list_size),
        ("java/util/LinkedList", "isEmpty") | ("java/util/ArrayDeque", "isEmpty") if sig == Some("()Z") => Some(fast_array_list_is_empty),
        ("java/util/LinkedList", "get") if sig == Some("(I)Ljava/lang/Object;") => Some(fast_array_list_get),
        ("java/lang/Integer", "valueOf") if sig == Some("(I)Ljava/lang/Integer;") => Some(fast_integer_value_of),
        ("java/lang/Integer", "compareTo") if sig == Some("(Ljava/lang/Integer;)I") => Some(fast_integer_compare_to),
        ("java/lang/Integer", "intValue") if sig == Some("()I") => Some(fast_integer_int_value),
        ("java/util/BitSet", "get") if sig == Some("(I)Z") => Some(fast_bit_set_get),
        ("java/util/Collections", "unmodifiableList") if sig == Some("(Ljava/util/List;)Ljava/util/List;") => Some(fast_unmodifiable_list),
        ("java/util/Collections$UnmodifiableList", "size") if sig == Some("()I") => Some(fast_unmodifiable_list_size),
        ("java/util/Collections$UnmodifiableList", "isEmpty") if sig == Some("()Z") => Some(fast_unmodifiable_list_is_empty),
        ("java/util/Collections$UnmodifiableList", "get") if sig == Some("(I)Ljava/lang/Object;") => Some(fast_unmodifiable_list_get),
        (c, "getClass") if sig == Some("()Ljava/lang/Class;") && !c.starts_with("java/util/stream/") && !c.starts_with("java/security/") && !c.starts_with("java/util/zip/") => Some(fast_object_get_class),
        _ => None,
    }
}

fn resolve_view_id(vm: &Vm, mut id: u32) -> u32 {
    for _ in 0..16 {
        match vm.heap.get(id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                match fields.get("_view_of").copied() {
                    Some(target) if target != 0 && target != id => id = target,
                    _ => break,
                }
            }
            _ => break,
        }
    }
    id
}

pub fn fast_object_equals(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0);
    if a == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }
    let b = args.get(1).copied().unwrap_or(0);
    Ok(Some(if a == b { 1 } else { 0 }))
}

fn iterator_state(vm: &Vm, this_id: u32) -> Option<(Option<u32>, u32, u32)> {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Some((
            fields.get("_delegate_iter").copied(),
            fields.get("target").copied().unwrap_or(0),
            fields.get("cursor").copied().unwrap_or(0),
        )),
        _ => None,
    }
}

fn fast_iterator_has_next(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let Some((delegate, target_id, cursor)) = iterator_state(vm, this_id) else {
        return Ok(Some(0));
    };
    if let Some(delegate) = delegate {
        return Ok(Some(crate::interp::invoke_instance_method(vm, delegate, "hasNext", &[])?));
    }
    if let Some(set) = vm.native_sets.get(&target_id) {
        return Ok(Some(if (cursor as usize) < set.entries.len() { 1 } else { 0 }));
    }
    let size = match vm.heap.get(target_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("_size").copied().unwrap_or(0),
        _ => 0,
    };
    Ok(Some(if cursor < size { 1 } else { 0 }))
}

fn fast_iterator_next(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let Some((delegate, target_id, cursor)) = iterator_state(vm, this_id) else {
        return Ok(Some(0));
    };
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        match fields.get_mut("cursor") { Some(v) => *v = cursor + 1, None => { fields.insert("cursor".to_string(), cursor + 1); } }
        match fields.get_mut("lastret") { Some(v) => *v = cursor, None => { fields.insert("lastret".to_string(), cursor); } }
    }
    if let Some(delegate) = delegate {
        return Ok(Some(crate::interp::invoke_instance_method(vm, delegate, "next", &[])?));
    }
    if let Some(set) = vm.native_sets.get(&target_id) {
        if let Some(&val) = set.entries.get(cursor as usize) {
            return Ok(Some(val as u64));
        }
    }
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_id) {
        let mut buf = [0u8; 16];
        let key = {
            use std::io::Write;
            let mut cursor_buf = std::io::Cursor::new(&mut buf[..]);
            let _ = write!(cursor_buf, "elem_{}", cursor);
            let len = cursor_buf.position() as usize;
            std::str::from_utf8(&buf[..len]).unwrap_or("")
        };
        return Ok(Some(fields.get(key).copied().unwrap_or(0) as u64));
    }
    Ok(Some(0))
}

fn fast_iterator_has_previous(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    let cursor = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("cursor").copied().unwrap_or(0),
        _ => return Ok(Some(0)),
    };

    Ok(Some(if cursor > 0 { 1 } else { 0 }))
}

fn fast_iterator_previous(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    let (target_id, cursor) = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => (fields.get("target").copied().unwrap_or(0), fields.get("cursor").copied().unwrap_or(0)),
        _ => return Ok(Some(0)),
    };

    if cursor == 0 {
        return Ok(Some(0));
    }

    let prev_idx = cursor - 1;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        match fields.get_mut("cursor") { Some(v) => *v = prev_idx, None => { fields.insert("cursor".to_string(), prev_idx); } }
        match fields.get_mut("lastret") { Some(v) => *v = prev_idx, None => { fields.insert("lastret".to_string(), prev_idx); } }
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_id) {
        let mut buf = [0u8; 16];
        let key = {
            use std::io::Write;
            let mut cursor_buf = std::io::Cursor::new(&mut buf[..]);
            let _ = write!(cursor_buf, "elem_{}", prev_idx);
            let len = cursor_buf.position() as usize;
            std::str::from_utf8(&buf[..len]).unwrap_or("")
        };

        return Ok(Some(fields.get(key).copied().unwrap_or(0) as u64));
    }

    Ok(Some(0))
}

fn fast_iterator_previous_index(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let cursor = fields.get("cursor").copied().unwrap_or(0) as i32;

            Ok(Some((cursor - 1) as u32 as u64))
        }
        _ => Ok(Some((-1i32) as u32 as u64)),
    }
}

fn fast_iterator_next_index(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.get("cursor").copied().unwrap_or(0) as u64)),
        _ => Ok(Some(0)),
    }
}

fn fast_collection_iterator(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    let this_id = resolve_view_id(vm, raw_id);
    let start_cursor = if args.len() > 1 { args[1] } else { 0 };

    let backed = vm.native_sets.contains_key(&this_id) || vm.native_maps.contains_key(&this_id) || match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.contains_key("_size"),
        Some(DalvikObject::Array { .. }) => true,
        _ => false,
    };

    if !backed {
        let class_name = match vm.heap.get(raw_id) {
            Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
            _ => return Ok(Some(0)),
        };
        let clean = crate::native::common::clean_class_name(&class_name).to_string();
        let sig = if args.len() > 1 { "(I)Ljava/util/ListIterator;" } else { "()Ljava/util/Iterator;" };

        return crate::native::invoke_native(vm, &clean, if args.len() > 1 { "listIterator" } else { "iterator" }, "", Some(sig), false, args);
    }

    let unmodifiable = match vm.heap.get(raw_id) {
        Some(DalvikObject::Instance { class_name, fields, .. }) => class_name.contains("$Unmodifiable") || fields.get("_unmodifiable").copied().unwrap_or(0) != 0,
        _ => false,
    };

    let mut iter_fields = crate::fast_hash::FastHashMap::default();
    iter_fields.insert("target".to_string(), this_id);
    iter_fields.insert("cursor".to_string(), start_cursor);
    iter_fields.insert("lastret".to_string(), u32::MAX);

    if unmodifiable {
        iter_fields.insert("_unmodifiable".to_string(), 1);
    }

    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/util/Iterator;".to_string(),
        fields: iter_fields,
    });

    Ok(Some(id as u64))
}

fn fast_integer_value_of(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let val = args.first().copied().unwrap_or(0);
    let cache_key = ("Ljava/lang/Integer;", val as u64);

    if (-128..=127).contains(&(val as i32)) {
        if let Some(&cached) = vm.heap.valueof_cache.get(&cache_key) {
            return Ok(Some(cached as u64));
        }
    }

    let mut fields = crate::fast_hash::FastHashMap::default();
    fields.insert("value".to_string(), val);

    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/lang/Integer;".to_string(),
        fields,
    });

    if (-128..=127).contains(&(val as i32)) {
        vm.heap.valueof_cache.insert(cache_key, id);
    }

    Ok(Some(id as u64))
}

fn fast_integer_compare_to(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) as i32,
        _ => 0,
    };
    let b = match vm.heap.get(args.get(1).copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("value").copied().unwrap_or(0) as i32,
        _ => 0,
    };

    Ok(Some((a.cmp(&b) as i32) as u32 as u64))
}

fn fast_integer_int_value(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.get("value").copied().unwrap_or(0) as u64)),
        _ => Ok(Some(0)),
    }
}

fn fast_bit_set_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let bit_idx = args.get(1).copied().unwrap_or(0) as usize;
    let word_idx = bit_idx / 32;
    let bit_off = bit_idx % 32;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        let mut buf = [0u8; 16];
        let key = {
            use std::io::Write;
            let mut cursor_buf = std::io::Cursor::new(&mut buf[..]);
            let _ = write!(cursor_buf, "word_{}", word_idx);
            let len = cursor_buf.position() as usize;
            std::str::from_utf8(&buf[..len]).unwrap_or("")
        };
        let word = fields.get(key).copied().unwrap_or(0);

        return Ok(Some(((word >> bit_off) & 1) as u64));
    }

    Ok(Some(0))
}

fn fast_unmodifiable_list(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let src = args.first().copied().unwrap_or(0);
    if !matches!(vm.heap.get(src), Some(DalvikObject::Instance { .. })) {
        return Ok(Some(src as u64));
    }
    let mut fields = crate::fast_hash::FastHashMap::default();
    fields.insert("_view_of".to_string(), src);
    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: "Ljava/util/Collections$UnmodifiableList;".to_string(),
        fields,
    });
    Ok(Some(id as u64))
}

fn backing_is_native_list(vm: &Vm, backing_id: u32) -> bool {
    if vm.native_sets.contains_key(&backing_id) {
        return true;
    }
    match vm.heap.get(backing_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.contains_key("_size"),
        _ => false,
    }
}

fn fast_unmodifiable_list_size(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let backing_id = resolve_view_id(vm, this_id);
    if backing_is_native_list(vm, backing_id) {
        return fast_array_list_size(vm, args);
    }
    Ok(Some(crate::interp::invoke_instance_method(vm, backing_id, "size", &[])?))
}

fn fast_unmodifiable_list_is_empty(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if fast_unmodifiable_list_size(vm, args)? == Some(0) { 1 } else { 0 }))
}

fn fast_unmodifiable_list_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let backing_id = resolve_view_id(vm, this_id);
    if backing_is_native_list(vm, backing_id) {
        return fast_array_list_get(vm, args);
    }
    let idx = args.get(1).copied().unwrap_or(0);
    Ok(Some(crate::interp::invoke_instance_method(vm, backing_id, "get", &[idx])?))
}

fn fast_array_list_size(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    if vm.native_sets.contains_key(&this_id) {
        return Ok(Some(vm.set_size(this_id) as u64));
    }
    let size = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("_size").copied().unwrap_or(0),
        _ => 0,
    };
    Ok(Some(size as u64))
}

fn fast_array_list_is_empty(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if fast_array_list_size(vm, args)? == Some(0) { 1 } else { 0 }))
}

fn fast_array_list_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let idx = args.get(1).copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        let size = fields.get("_size").copied().unwrap_or(0);
        if idx >= size {
            return Err(format!("java.lang.IndexOutOfBoundsException: Index {} out of bounds for length {}", idx, size));
        }
        let mut buf = [0u8; 16];
        let key = {
            use std::io::Write;
            let mut cursor = std::io::Cursor::new(&mut buf[..]);
            let _ = write!(cursor, "elem_{}", idx);
            let len = cursor.position() as usize;
            std::str::from_utf8(&buf[..len]).unwrap_or("")
        };
        return Ok(Some(fields.get(key).copied().unwrap_or(0) as u64));
    }
    Ok(Some(0))
}

fn fast_hash_map_size(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    Ok(Some(vm.map_size(this_id) as u64))
}

fn fast_hash_map_is_empty(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if fast_hash_map_size(vm, args)? == Some(0) { 1 } else { 0 }))
}

fn fast_hash_map_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let key_id = args.get(1).copied().unwrap_or(0);
    Ok(Some(vm.map_get(this_id, key_id).unwrap_or(0) as u64))
}

fn fast_hash_map_contains_key(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let key_id = args.get(1).copied().unwrap_or(0);
    Ok(Some(if vm.map_contains_key(this_id, key_id) { 1 } else { 0 }))
}

fn fast_hash_set_size(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    Ok(Some(vm.set_size(this_id) as u64))
}

fn fast_hash_set_is_empty(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if fast_hash_set_size(vm, args)? == Some(0) { 1 } else { 0 }))
}

fn fast_hash_set_contains(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let elem_id = args.get(1).copied().unwrap_or(0);
    Ok(Some(if vm.set_contains(this_id, elem_id) { 1 } else { 0 }))
}

fn fast_string_length(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let len = vm.heap.get_string(this_id).map(|s| s.encode_utf16().count()).unwrap_or(0);
    Ok(Some(len as u64))
}

fn fast_string_char_at(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let idx = args.get(1).copied().unwrap_or(0) as i32;
    let s = vm.heap.get_string(this_id).unwrap_or("");
    if s.is_ascii() {
        if idx < 0 || idx as usize >= s.len() {
            return Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx));
        }
        return Ok(Some(s.as_bytes()[idx as usize] as u64));
    }
    let units: Vec<u16> = s.encode_utf16().collect();
    if idx < 0 || idx as usize >= units.len() {
        return Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx));
    }
    Ok(Some(units[idx as usize] as u64))
}

fn fast_string_code_point_at(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let idx = args.get(1).copied().unwrap_or(0) as i32;
    let s = vm.heap.get_string(this_id).unwrap_or("");
    if s.is_ascii() {
        if idx < 0 || idx as usize >= s.len() {
            return Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx));
        }
        return Ok(Some(s.as_bytes()[idx as usize] as u64));
    }
    let units: Vec<u16> = s.encode_utf16().collect();
    if idx < 0 || idx as usize >= units.len() {
        return Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx));
    }
    let first = units[idx as usize];
    if (0xD800..0xDC00).contains(&first) && idx as usize + 1 < units.len() && (0xDC00..0xE000).contains(&units[idx as usize + 1]) {
        let cp = 0x10000 + (((first as u32 - 0xD800) << 10) | (units[idx as usize + 1] as u32 - 0xDC00));
        return Ok(Some(cp as u64));
    }
    Ok(Some(first as u64))
}

fn fast_string_starts_with(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let prefix_id = args.get(1).copied().unwrap_or(0);
    let matches = match (
        vm.heap.get_string(this_id),
        vm.heap.get_string(prefix_id),
    ) {
        (Some(s), Some(pre)) => s.starts_with(pre),
        _ => false,
    };
    Ok(Some(if matches { 1 } else { 0 }))
}

fn fast_string_ends_with(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let suffix_id = args.get(1).copied().unwrap_or(0);
    let matches = match (
        vm.heap.get_string(this_id),
        vm.heap.get_string(suffix_id),
    ) {
        (Some(s), Some(suf)) => s.ends_with(suf),
        _ => false,
    };
    Ok(Some(if matches { 1 } else { 0 }))
}

fn fast_string_equals(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    if a_id == b_id {
        return Ok(Some(1));
    }
    let eq = match (vm.heap.get_string(a_id), vm.heap.get_string(b_id)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    };
    Ok(Some(if eq { 1 } else { 0 }))
}

fn fast_string_is_empty(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let empty = vm.heap.get_string(this_id).map(|s| s.is_empty()).unwrap_or(true);
    Ok(Some(if empty { 1 } else { 0 }))
}

fn fast_string_hash_code(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let h = match vm.heap.get_string(this_id) {
        Some(s) => {
            let mut hash: i32 = 0;
            for ch in s.encode_utf16() {
                hash = hash.wrapping_mul(31).wrapping_add(ch as i32);
            }
            hash as u32
        }
        None => 0,
    };
    Ok(Some(h as u64))
}

fn fast_string_to_string(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    Ok(Some(this_id as u64))
}

fn fast_character_char_count(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let cp = args.first().copied().unwrap_or(0);
    Ok(Some(if cp >= 0x10000 { 2 } else { 1 }))
}

fn fast_character_is_digit(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let cp = args.first().copied().unwrap_or(0);
    let b = if cp <= 127 {
        (cp as u8).is_ascii_digit()
    } else {
        char::from_u32(cp).map_or(false, |c| c.is_numeric())
    };
    Ok(Some(if b { 1 } else { 0 }))
}

fn fast_character_is_whitespace(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let cp = args.first().copied().unwrap_or(0);
    let b = if cp <= 127 {
        (cp as u8).is_ascii_whitespace()
    } else {
        char::from_u32(cp).map_or(false, |c| c.is_whitespace())
    };
    Ok(Some(if b { 1 } else { 0 }))
}

fn fast_string_builder_length(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let len = if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        if let Some(&str_id) = fields.get("value") {
            vm.heap.get_string(str_id).map(|s| s.encode_utf16().count()).unwrap_or(0)
        } else {
            0
        }
    } else {
        0
    };
    Ok(Some(len as u64))
}

fn fast_string_builder_to_string(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let mut result_id = 0;
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        if let Some(&str_id) = fields.get("value") {
            result_id = str_id;
        }
    }
    if result_id == 0 {
        result_id = vm.heap.alloc_string("");
    }
    Ok(Some(result_id as u64))
}

fn fast_object_init(_vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    Ok(None)
}

fn fast_object_get_class(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if this_id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }
    let class_str = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => class_name.clone(),
        Some(DalvikObject::String(_)) => "Ljava/lang/String;".to_string(),
        Some(DalvikObject::Class(_)) => "Ljava/lang/Class;".to_string(),
        Some(DalvikObject::Array { element_type, .. }) => format!("[{}", element_type),
        _ => "Ljava/lang/Object;".to_string(),
    };
    let id = vm.get_or_create_class_object(&class_str);
    Ok(Some(id as u64))
}

fn fast_math_min_int(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0) as i32;
    let b = args.get(1).copied().unwrap_or(0) as i32;
    Ok(Some(a.min(b) as u32 as u64))
}

fn fast_math_max_int(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0) as i32;
    let b = args.get(1).copied().unwrap_or(0) as i32;
    Ok(Some(a.max(b) as u32 as u64))
}

fn fast_math_abs_int(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0) as i32;
    Ok(Some(a.wrapping_abs() as u32 as u64))
}

fn fast_arrays_equals(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    let eq = crate::native::common::arrays_equal(vm, a_id, b_id);
    Ok(Some(if eq { 1 } else { 0 }))
}

fn fast_system_arraycopy(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let src_id = args.first().copied().unwrap_or(0);
    let src_pos = args.get(1).copied().unwrap_or(0) as usize;
    let dst_id = args.get(2).copied().unwrap_or(0);
    let dst_pos = args.get(3).copied().unwrap_or(0) as usize;
    let length = args.get(4).copied().unwrap_or(0) as usize;

    crate::native::common::arraycopy_checked(vm, src_id, src_pos, dst_id, dst_pos, length)?;
    Ok(None)
}

fn fast_enum_compare_to(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    let a_ord = match vm.heap.get(a_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("ordinal").copied().unwrap_or(0) as i32,
        _ => 0,
    };
    let b_ord = match vm.heap.get(b_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("ordinal").copied().unwrap_or(0) as i32,
        _ => 0,
    };
    Ok(Some((a_ord - b_ord) as u32 as u64))
}

fn fast_enum_ordinal(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let ord = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("ordinal").copied().unwrap_or(0),
        _ => 0,
    };
    Ok(Some(ord as u64))
}

fn get_builder_value_info(vm: &mut Vm, this_id: u32) -> (Option<u32>, Option<String>) {
    let class_name = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => Some(class_name.clone()),
        _ => None,
    };
    let slot = if let Some(cname) = &class_name {
        vm.get_or_compute_field_slot(cname, "value")
    } else {
        None
    };
    let cur_str_id = {
        let from_slot = slot.and_then(|s| vm.heap.get_slot(this_id, s as usize)).filter(|&id| id != 0);
        if let Some(id) = from_slot {
            id
        } else if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
            fields.get("value").copied().unwrap_or(0)
        } else {
            0
        }
    };
    let cur_str = if cur_str_id != 0 {
        vm.heap.get_string(cur_str_id).map(|s| s.to_string())
    } else {
        None
    };
    (slot, cur_str)
}

fn set_builder_value(vm: &mut Vm, this_id: u32, slot: Option<u32>, new_str_id: u32) {
    if let Some(s) = slot {
        vm.heap.set_slot(this_id, s as usize, new_str_id);
    }
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        if let Some(entry) = fields.get_mut("value") {
            *entry = new_str_id;
        } else {
            fields.insert("value".to_string(), new_str_id);
        }
    }
}

fn fast_string_builder_append_string(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if this_id == 0 {
        return Ok(Some(0));
    }
    let str_arg_id = args.get(1).copied().unwrap_or(0);
    let (slot, cur_str) = get_builder_value_info(vm, this_id);

    let new_str_id = if let Some(mut s) = cur_str {
        if !s.is_empty() {
            let append_str = if str_arg_id != 0 {
                vm.heap.get_string(str_arg_id).unwrap_or("")
            } else {
                "null"
            };
            s.push_str(append_str);
            vm.heap.alloc_string(&s)
        } else if str_arg_id != 0 {
            str_arg_id
        } else {
            vm.heap.alloc_string("null")
        }
    } else if str_arg_id != 0 {
        str_arg_id
    } else {
        vm.heap.alloc_string("null")
    };

    set_builder_value(vm, this_id, slot, new_str_id);
    Ok(Some(this_id as u64))
}

fn fast_string_builder_append_char(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    if this_id == 0 {
        return Ok(Some(0));
    }
    let char_code = args.get(1).copied().unwrap_or(0);
    let ch = char::from_u32(char_code).unwrap_or('?');

    let (slot, cur_str) = get_builder_value_info(vm, this_id);
    let new_str_id = if let Some(mut s) = cur_str {
        s.push(ch);
        vm.heap.alloc_string(&s)
    } else {
        let mut s = String::with_capacity(4);
        s.push(ch);
        vm.heap.alloc_string(&s)
    };

    set_builder_value(vm, this_id, slot, new_str_id);
    Ok(Some(this_id as u64))
}
