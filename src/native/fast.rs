use crate::vm::{ArrayData, CollState, DalvikObject, InstanceFields, Vm};


fn check_fast_receiver(vm: &Vm, this_id: u32, classes: &[&str]) -> Result<(), String> {
    if this_id == 0 || classes.iter().any(|class| super::receiver_matches_native_class(vm, class, this_id)) {
        return Ok(());
    }
    Err("java.lang.IncompatibleClassChangeError".to_string())
}

pub type FastNativeFn = fn(&mut Vm, &[u32]) -> Result<Option<u64>, String>;

pub fn find_fast_native(clean_class: &str, method_name: &str, sig: Option<&str>) -> Option<FastNativeFn> {
    match (clean_class, method_name) {
        ("java/lang/Object", "<init>") if matches!(sig, None | Some("()V")) => Some(fast_object_init),
        ("java/lang/Object", "getClass") if matches!(sig, None | Some("()Ljava/lang/Class;")) => Some(fast_object_get_class),

        ("java/lang/System", "arraycopy") if matches!(sig, None | Some("(Ljava/lang/Object;ILjava/lang/Object;II)V")) => Some(fast_system_arraycopy),

        ("java/lang/Enum", "compareTo") if sig == Some("(Ljava/lang/Enum;)I") => Some(fast_enum_compare_to),
        ("java/lang/Enum", "ordinal") if sig == Some("()I") => Some(fast_enum_ordinal),
        ("java/lang/Enum", "name") | ("java/lang/Enum", "toString") if sig == Some("()Ljava/lang/String;") => Some(fast_enum_name),

        ("java/lang/Math", "min") if sig == Some("(II)I") => Some(fast_math_min_int),
        ("java/lang/Math", "max") if sig == Some("(II)I") => Some(fast_math_max_int),
        ("java/lang/Math", "abs") if sig == Some("(I)I") => Some(fast_math_abs_int),
        ("java/lang/Math", "min") if sig == Some("(JJ)J") => Some(fast_math_min_long),
        ("java/lang/Math", "max") if sig == Some("(JJ)J") => Some(fast_math_max_long),
        ("java/lang/Math", "abs") if sig == Some("(J)J") => Some(fast_math_abs_long),
        ("java/lang/Math", "min") if sig == Some("(FF)F") => Some(fast_math_min_float),
        ("java/lang/Math", "max") if sig == Some("(FF)F") => Some(fast_math_max_float),
        ("java/lang/Math", "abs") if sig == Some("(F)F") => Some(fast_math_abs_float),
        ("java/lang/Math", "min") if sig == Some("(DD)D") => Some(fast_math_min_double),
        ("java/lang/Math", "max") if sig == Some("(DD)D") => Some(fast_math_max_double),
        ("java/lang/Math", "abs") if sig == Some("(D)D") => Some(fast_math_abs_double),
        ("java/lang/Math", "sqrt") if sig == Some("(D)D") => Some(fast_math_sqrt),
        ("java/lang/Math", "ceil") if sig == Some("(D)D") => Some(fast_math_ceil),
        ("java/lang/Math", "floor") if sig == Some("(D)D") => Some(fast_math_floor),
        ("java/lang/Math", "round") if sig == Some("(F)I") => Some(fast_math_round_float),
        ("java/lang/Math", "round") if sig == Some("(D)J") => Some(fast_math_round_double),

        ("java/util/Objects", "isNull") if sig == Some("(Ljava/lang/Object;)Z") => Some(fast_objects_is_null),
        ("java/util/Objects", "nonNull") if sig == Some("(Ljava/lang/Object;)Z") => Some(fast_objects_non_null),
        ("java/util/Objects", "requireNonNull") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some(fast_objects_require_non_null),
        ("java/util/Objects", "equals") if sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Z") => Some(fast_objects_equals),
        ("java/util/Objects", "hashCode") if sig == Some("(Ljava/lang/Object;)I") => Some(fast_objects_hash_code),

        ("java/lang/System", "identityHashCode") if sig == Some("(Ljava/lang/Object;)I") => Some(fast_system_identity_hash_code),
        ("java/lang/System", "currentTimeMillis") if sig == Some("()J") => Some(fast_system_current_time_millis),
        ("java/lang/System", "nanoTime") if sig == Some("()J") => Some(fast_system_nano_time),

        ("java/util/Arrays", "equals") if matches!(sig, None | Some("([Ljava/lang/Object;[Ljava/lang/Object;)Z") | Some("([Z[Z)Z") | Some("([B[B)Z") | Some("([C[C)Z") | Some("([S[S)Z") | Some("([I[I)Z") | Some("([J[J)Z") | Some("([F[F)Z") | Some("([D[D)Z")) => Some(fast_arrays_equals),
        ("java/util/Arrays", "hashCode") if matches!(sig, Some("([Ljava/lang/Object;)I") | Some("([Z)I") | Some("([B)I") | Some("([C)I") | Some("([S)I") | Some("([I)I") | Some("([J)I") | Some("([F)I") | Some("([D)I")) => Some(fast_arrays_hash_code),

        ("java/util/concurrent/atomic/AtomicReference", "get") if sig == Some("()Ljava/lang/Object;") => Some(fast_atomic_reference_get),
        ("java/util/concurrent/atomic/AtomicReference", "set") | ("java/util/concurrent/atomic/AtomicReference", "lazySet") if sig == Some("(Ljava/lang/Object;)V") => Some(fast_atomic_reference_set),
        ("java/util/concurrent/atomic/AtomicReference", "getAndSet") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some(fast_atomic_reference_get_and_set),
        ("java/util/concurrent/atomic/AtomicReference", "compareAndSet") | ("java/util/concurrent/atomic/AtomicReference", "weakCompareAndSet") if sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Z") => Some(fast_atomic_reference_compare_and_set),

        ("java/lang/String", "length") if matches!(sig, None | Some("()I")) => Some(fast_string_length),
        ("java/lang/String", "charAt") if matches!(sig, None | Some("(I)C")) => Some(fast_string_char_at),
        ("java/lang/String", "codePointAt") if matches!(sig, None | Some("(I)I")) => Some(fast_string_code_point_at),
        ("java/lang/String", "startsWith") if sig == Some("(Ljava/lang/String;)Z") || sig == Some("(Ljava/lang/String;I)Z") => Some(fast_string_starts_with),
        ("java/lang/String", "endsWith") if sig == Some("(Ljava/lang/String;)Z") => Some(fast_string_ends_with),
        ("java/lang/String", "indexOf") if matches!(sig, Some("(Ljava/lang/String;)I") | Some("(Ljava/lang/String;I)I")) => Some(fast_string_index_of),
        ("java/lang/String", "indexOf") if matches!(sig, Some("(I)I") | Some("(II)I")) => Some(fast_string_index_of_char),
        ("java/lang/String", "lastIndexOf") if matches!(sig, Some("(Ljava/lang/String;)I") | Some("(Ljava/lang/String;I)I")) => Some(fast_string_last_index_of),
        ("java/lang/String", "lastIndexOf") if matches!(sig, Some("(I)I") | Some("(II)I")) => Some(fast_string_last_index_of_char),
        ("java/lang/String", "contains") if sig == Some("(Ljava/lang/CharSequence;)Z") => Some(fast_string_contains),
        ("java/lang/String", "compareTo") if sig == Some("(Ljava/lang/String;)I") => Some(fast_string_compare_to),
        ("java/lang/String", "equalsIgnoreCase") if sig == Some("(Ljava/lang/String;)Z") => Some(fast_string_equals_ignore_case),
        ("java/lang/String", "equals") if matches!(sig, None | Some("(Ljava/lang/Object;)Z")) => Some(fast_string_equals),
        ("java/lang/String", "isEmpty") if matches!(sig, None | Some("()Z")) => Some(fast_string_is_empty),
        ("java/lang/String", "hashCode") if matches!(sig, None | Some("()I")) => Some(fast_string_hash_code),
        ("java/lang/String", "toString") if matches!(sig, None | Some("()Ljava/lang/String;")) => Some(fast_string_to_string),

        ("java/lang/Character", "charCount") if matches!(sig, None | Some("(I)I")) => Some(fast_character_char_count),
        ("java/lang/Character", "isDigit") if matches!(sig, None | Some("(C)Z") | Some("(I)Z")) => Some(fast_character_is_digit),
        ("java/lang/Character", "isWhitespace") if matches!(sig, None | Some("(C)Z") | Some("(I)Z")) => Some(fast_character_is_whitespace),

        ("java/lang/StringBuilder", "length") | ("java/lang/StringBuffer", "length") if matches!(sig, None | Some("()I")) => Some(fast_string_builder_length),
        ("java/lang/StringBuilder", "toString") | ("java/lang/StringBuffer", "toString") if matches!(sig, None | Some("()Ljava/lang/String;")) => Some(fast_string_builder_to_string),
        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append")
            if sig == Some("(Ljava/lang/String;)Ljava/lang/StringBuilder;")
                || sig == Some("(Ljava/lang/String;)Ljava/lang/StringBuffer;")
                || sig == Some("(Ljava/lang/String;)Ljava/lang/Appendable;") =>
        {
            Some(fast_string_builder_append_string)
        }

        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append")
            if matches!(sig, Some("(I)Ljava/lang/StringBuilder;") | Some("(I)Ljava/lang/StringBuffer;")) =>
        {
            Some(fast_string_builder_append_int)
        }

        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append")
            if matches!(sig, Some("(J)Ljava/lang/StringBuilder;") | Some("(J)Ljava/lang/StringBuffer;")) =>
        {
            Some(fast_string_builder_append_long)
        }

        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append")
            if matches!(sig, Some("(Z)Ljava/lang/StringBuilder;") | Some("(Z)Ljava/lang/StringBuffer;")) =>
        {
            Some(fast_string_builder_append_bool)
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

        ("java/util/HashMap", "size") | ("java/util/LinkedHashMap", "size") | ("java/util/WeakHashMap", "size") | ("java/util/Hashtable", "size") | ("java/util/TreeMap", "size") if sig == Some("()I") => Some(fast_hash_map_size),
        ("java/util/HashMap", "isEmpty") | ("java/util/LinkedHashMap", "isEmpty") | ("java/util/WeakHashMap", "isEmpty") | ("java/util/Hashtable", "isEmpty") | ("java/util/TreeMap", "isEmpty") if sig == Some("()Z") => Some(fast_hash_map_is_empty),
        ("java/util/HashMap", "get") | ("java/util/LinkedHashMap", "get") | ("java/util/WeakHashMap", "get") | ("java/util/Hashtable", "get") | ("java/util/TreeMap", "get") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some(fast_hash_map_get),
        ("java/util/HashMap", "containsKey") | ("java/util/LinkedHashMap", "containsKey") | ("java/util/WeakHashMap", "containsKey") | ("java/util/Hashtable", "containsKey") | ("java/util/TreeMap", "containsKey") if sig == Some("(Ljava/lang/Object;)Z") => Some(fast_hash_map_contains_key),

        ("java/util/HashSet", "size") | ("java/util/LinkedHashSet", "size") | ("java/util/TreeSet", "size") if sig == Some("()I") => Some(fast_hash_set_size),
        ("java/util/HashSet", "isEmpty") | ("java/util/LinkedHashSet", "isEmpty") | ("java/util/TreeSet", "isEmpty") if sig == Some("()Z") => Some(fast_hash_set_is_empty),
        ("java/util/HashSet", "contains") | ("java/util/LinkedHashSet", "contains") | ("java/util/TreeSet", "contains") if sig == Some("(Ljava/lang/Object;)Z") => Some(fast_hash_set_contains),

        ("java/util/concurrent/ConcurrentHashMap", "get") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some(fast_map_get_raw),

        ("java/util/HashMap", "getOrDefault") | ("java/util/LinkedHashMap", "getOrDefault") | ("java/util/WeakHashMap", "getOrDefault") | ("java/util/TreeMap", "getOrDefault") | ("java/util/concurrent/ConcurrentHashMap", "getOrDefault") if sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;") => Some(fast_map_get_or_default),
        ("java/util/HashMap", "put") | ("java/util/LinkedHashMap", "put") | ("java/util/WeakHashMap", "put") | ("java/util/Hashtable", "put") | ("java/util/TreeMap", "put") | ("java/util/concurrent/ConcurrentHashMap", "put") if sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;") => Some(fast_map_put),

        ("java/util/HashSet", "add") if sig == Some("(Ljava/lang/Object;)Z") => Some(fast_hash_set_add),
        ("java/util/HashSet", "remove") | ("java/util/LinkedHashSet", "remove") | ("java/util/TreeSet", "remove") if sig == Some("(Ljava/lang/Object;)Z") => Some(fast_hash_set_remove),

        ("java/util/ArrayList", "add") if sig == Some("(Ljava/lang/Object;)Z") => Some(fast_array_list_add),

        ("java/util/LinkedList", "add") | ("java/util/ArrayDeque", "add") if sig == Some("(Ljava/lang/Object;)Z") => Some(fast_list_add),
        ("java/util/LinkedList", "addLast") | ("java/util/ArrayDeque", "addLast") if sig == Some("(Ljava/lang/Object;)V") => Some(fast_list_add_last),
        ("java/util/LinkedList", "removeLast") | ("java/util/ArrayDeque", "removeLast") if sig == Some("()Ljava/lang/Object;") => Some(fast_list_remove_last),

        ("java/util/ArrayList", "<init>") | ("java/util/LinkedList", "<init>") if matches!(sig, Some("()V") | Some("(I)V")) => Some(fast_list_init),

        ("java/util/IdentityHashMap", "<init>") | ("java/util/HashMap", "<init>") | ("java/util/LinkedHashMap", "<init>") | ("java/util/WeakHashMap", "<init>") | ("java/util/Hashtable", "<init>") | ("java/util/concurrent/ConcurrentHashMap", "<init>") if matches!(sig, Some("()V") | Some("(I)V") | Some("(IF)V")) => Some(fast_map_init),

        ("java/util/Arrays", "asList") if sig == Some("([Ljava/lang/Object;)Ljava/util/List;") => Some(fast_arrays_as_list),

        ("java/util/Collections", "newSetFromMap") if sig == Some("(Ljava/util/Map;)Ljava/util/Set;") => Some(fast_new_set_from_map),

        ("java/lang/Object", "equals") if matches!(sig, None | Some("(Ljava/lang/Object;)Z")) => Some(fast_object_equals),

        ("java/lang/Boolean", "equals") | ("java/lang/Byte", "equals") | ("java/lang/Character", "equals") | ("java/lang/Short", "equals") | ("java/lang/Integer", "equals") | ("java/lang/Long", "equals") | ("java/lang/Float", "equals") | ("java/lang/Double", "equals") if matches!(sig, None | Some("(Ljava/lang/Object;)Z")) => Some(fast_wrapper_equals),

        ("java/lang/Object", "hashCode") | ("java/lang/Class", "hashCode") if matches!(sig, None | Some("()I")) => Some(fast_object_hash_code),

        ("java/util/AbstractMap$SimpleEntry", "getKey") | ("java/util/AbstractMap$SimpleImmutableEntry", "getKey") if sig == Some("()Ljava/lang/Object;") => Some(fast_entry_get_key),
        ("java/util/AbstractMap$SimpleEntry", "getValue") | ("java/util/AbstractMap$SimpleImmutableEntry", "getValue") if sig == Some("()Ljava/lang/Object;") => Some(fast_entry_get_value),

        ("java/util/ArrayDeque", "<init>") if matches!(sig, Some("()V") | Some("(I)V")) => Some(fast_list_init),

        ("java/util/IdentityHashMap", "get") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some(fast_map_get_raw),
        ("java/util/IdentityHashMap", "remove") | ("java/util/HashMap", "remove") | ("java/util/LinkedHashMap", "remove") | ("java/util/WeakHashMap", "remove") | ("java/util/Hashtable", "remove") | ("java/util/TreeMap", "remove") | ("java/util/concurrent/ConcurrentHashMap", "remove") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some(fast_map_remove),

        ("java/util/AbstractCollection", "<init>") | ("java/util/AbstractMap", "<init>") | ("java/util/AbstractList", "<init>") | ("java/util/AbstractSet", "<init>") if sig == Some("()V") => Some(fast_noop_init),

        ("java/util/Collections", "emptyList") if sig == Some("()Ljava/util/List;") => Some(fast_empty_list),
        ("java/util/Collections", "emptySet") if sig == Some("()Ljava/util/Set;") => Some(fast_empty_set),
        ("java/util/Collections", "emptyMap") if sig == Some("()Ljava/util/Map;") => Some(fast_empty_map),

        ("java/util/BitSet", "<init>") if matches!(sig, Some("()V") | Some("(I)V")) => Some(fast_bit_set_init),

        ("java/util/LinkedHashSet", "add") if sig == Some("(Ljava/lang/Object;)Z") => Some(fast_hash_set_add),

        ("java/util/ArrayList", "clear") | ("java/util/LinkedList", "clear") | ("java/util/ArrayDeque", "clear") if sig == Some("()V") => Some(fast_list_clear),

        ("java/util/ArrayDeque", "removeFirst") | ("java/util/LinkedList", "removeFirst") if sig == Some("()Ljava/lang/Object;") => Some(fast_list_remove_first),

        ("java/util/LinkedHashSet", "<init>") | ("java/util/HashSet", "<init>") if matches!(sig, Some("()V") | Some("(I)V") | Some("(IF)V")) => Some(fast_set_init),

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

        ("java/lang/Long", "valueOf") if sig == Some("(J)Ljava/lang/Long;") => Some(fast_long_value_of),
        ("java/lang/Long", "longValue") if sig == Some("()J") => Some(fast_long_long_value),

        ("java/lang/Boolean", "valueOf") if sig == Some("(Z)Ljava/lang/Boolean;") => Some(fast_boolean_value_of),
        ("java/lang/Boolean", "booleanValue") if sig == Some("()Z") => Some(fast_wrapper_value),

        ("java/lang/Byte", "valueOf") if sig == Some("(B)Ljava/lang/Byte;") => Some(fast_byte_value_of),
        ("java/lang/Byte", "byteValue") if sig == Some("()B") => Some(fast_byte_byte_value),

        ("java/lang/Short", "valueOf") if sig == Some("(S)Ljava/lang/Short;") => Some(fast_short_value_of),
        ("java/lang/Short", "shortValue") if sig == Some("()S") => Some(fast_short_short_value),

        ("java/lang/Character", "valueOf") if sig == Some("(C)Ljava/lang/Character;") => Some(fast_character_value_of),
        ("java/lang/Character", "charValue") if sig == Some("()C") => Some(fast_character_char_value),

        ("java/lang/Float", "valueOf") if sig == Some("(F)Ljava/lang/Float;") => Some(fast_float_value_of),
        ("java/lang/Float", "floatValue") if sig == Some("()F") => Some(fast_wrapper_value),

        ("java/lang/Double", "valueOf") if sig == Some("(D)Ljava/lang/Double;") => Some(fast_double_value_of),
        ("java/lang/Double", "doubleValue") if sig == Some("()D") => Some(fast_long_long_value),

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
    if !vm.heap.has_object_flag(id, 4) {
        return id;
    }

    for _ in 0..16 {
        match vm.heap.get(id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                match fields.view_target() {
                    Some(target) if target != id => id = target,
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
        Some(DalvikObject::Instance { fields, .. }) => Some(fields.iterator_state()),
        _ => None,
    }
}

pub(crate) fn fast_iterator_has_next(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let Some((delegate, target_id, cursor)) = iterator_state(vm, this_id) else {
        return Ok(Some(0));
    };

    if let Some(delegate) = delegate {
        return Ok(Some(crate::interp::invoke_instance_method(vm, delegate, "hasNext", &[])?));
    }

    let size = vm.heap.coll_len(target_id).unwrap_or(0) as u32;

    Ok(Some(if cursor < size { 1 } else { 0 }))
}

pub(crate) fn fast_iterator_next(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let Some((delegate, target_id, cursor)) = iterator_state(vm, this_id) else {
        return Err("java.util.NoSuchElementException".to_string());
    };

    if let Some(delegate) = delegate {
        let val = crate::interp::invoke_instance_method(vm, delegate, "next", &[])?;
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
            fields.set_iterator_cursor(cursor + 1, cursor);
        }

        return Ok(Some(val));
    }

    let Some(val) = vm.heap.coll_get(target_id, cursor as usize) else {
        return Err("java.util.NoSuchElementException".to_string());
    };

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.set_iterator_cursor(cursor + 1, cursor);
    }

    Ok(Some(val as u64))
}

pub(crate) fn fast_iterator_has_previous(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    let cursor = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.iterator_state().2,
        _ => return Ok(Some(0)),
    };

    Ok(Some(if cursor > 0 { 1 } else { 0 }))
}

pub(crate) fn fast_iterator_previous(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    let (_, target_id, cursor) = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.iterator_state(),
        _ => return Err("java.util.NoSuchElementException".to_string()),
    };

    if cursor == 0 {
        return Err("java.util.NoSuchElementException".to_string());
    }

    let prev_idx = cursor - 1;

    if let Some(val) = vm.heap.coll_get(target_id, prev_idx as usize) {
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
            fields.set_iterator_cursor(prev_idx, prev_idx);
        }

        return Ok(Some(val as u64));
    }

    Err("java.util.NoSuchElementException".to_string())
}

pub(crate) fn fast_iterator_previous_index(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let cursor = fields.iterator_state().2 as i32;

            Ok(Some((cursor - 1) as u32 as u64))
        }
        _ => Ok(Some((-1i32) as u32 as u64)),
    }
}

pub(crate) fn fast_iterator_next_index(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.iterator_state().2 as u64)),
        _ => Ok(Some(0)),
    }
}

fn fast_collection_iterator(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    let this_id = resolve_view_id(vm, raw_id);
    let start_cursor = if args.len() > 1 { args[1] } else { 0 };

    let backed = vm.heap.coll_is_backed(this_id) || matches!(vm.heap.get(this_id), Some(DalvikObject::Array { .. }));

    if !backed {
        let class_name = match vm.heap.get(raw_id) {
            Some(DalvikObject::Instance { class_name, .. }) => *class_name,
            _ => return Ok(Some(0)),
        };

        let clean = crate::native::common::clean_class_name(&class_name).to_string();
        let sig = if args.len() > 1 { "(I)Ljava/util/ListIterator;" } else { "()Ljava/util/Iterator;" };

        return crate::native::invoke_native(vm, &clean, if args.len() > 1 { "listIterator" } else { "iterator" }, "", Some(sig), false, args);
    }

    let unmodifiable = match vm.heap.get(raw_id) {
        Some(DalvikObject::Instance { class_name, fields, .. }) => fields.view_unmodifiable() || class_name.contains("$Unmodifiable"),
        _ => false,
    };

    if unmodifiable && start_cursor == 0 && vm.heap.coll_len(this_id) == Some(0) {
        return Ok(Some(vm.heap.empty_iterator() as u64));
    }

    let id = vm.heap.alloc_with_class_id(DalvikObject::Instance {
        class_name: crate::vm::iterator_class_name(),
        fields: InstanceFields::iterator(this_id, start_cursor, 0, unmodifiable),
    }, crate::vm::iterator_class_id());

    Ok(Some(id as u64))
}

fn fast_integer_value_of(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let val = args.first().copied().unwrap_or(0);
    Ok(Some(vm.heap.integer_value_of(val) as u64))
}

fn fast_integer_compare_to(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field() as i32,
        _ => 0,
    };

    let b = match vm.heap.get(args.get(1).copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field() as i32,
        _ => 0,
    };

    Ok(Some((a.cmp(&b) as i32) as u32 as u64))
}

fn fast_integer_int_value(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.value_field() as u64)),
        _ => Ok(Some(0)),
    }
}

fn wrapper_value_of(vm: &mut Vm, class: &'static str, low: u32, high: Option<u32>, cacheable: bool) -> Result<Option<u64>, String> {
    let bits = (low as u64) | ((high.unwrap_or(0) as u64) << 32);
    let cache_key = (class, bits);
    if cacheable {
        if let Some(&cached) = vm.heap.valueof_cache.get(&cache_key) {
            return Ok(Some(cached as u64));
        }
    }

    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name(class),
        fields: InstanceFields::wrapper(low, high),
    });

    if cacheable {
        vm.heap.valueof_cache.insert(cache_key, id);
    }

    Ok(Some(id as u64))
}

fn fast_long_value_of(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let low = args.first().copied().unwrap_or(0);
    let high = args.get(1).copied().unwrap_or(0);
    let bits = (low as u64) | ((high as u64) << 32);

    wrapper_value_of(vm, "Ljava/lang/Long;", low, Some(high), (-128..=127).contains(&(bits as i64)))
}

fn fast_boolean_value_of(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let val = if args.first().copied().unwrap_or(0) != 0 { 1 } else { 0 };
    wrapper_value_of(vm, "Ljava/lang/Boolean;", val, None, true)
}

fn fast_byte_value_of(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let val = (args.first().copied().unwrap_or(0) as i8 as u8) as u32;
    wrapper_value_of(vm, "Ljava/lang/Byte;", val, None, true)
}

fn fast_short_value_of(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let val = (args.first().copied().unwrap_or(0) as i16 as u16) as u32;
    wrapper_value_of(vm, "Ljava/lang/Short;", val, None, val <= 127 || val >= 65408)
}

fn fast_character_value_of(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let val = args.first().copied().unwrap_or(0);
    wrapper_value_of(vm, "Ljava/lang/Character;", val, None, val <= 127)
}

fn fast_float_value_of(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    wrapper_value_of(vm, "Ljava/lang/Float;", args.first().copied().unwrap_or(0), None, false)
}

fn fast_double_value_of(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let low = args.first().copied().unwrap_or(0);
    let high = args.get(1).copied().unwrap_or(0);

    wrapper_value_of(vm, "Ljava/lang/Double;", low, Some(high), false)
}

fn fast_wrapper_value(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.value_field() as u64)),
        _ => Ok(Some(0)),
    }
}

pub(crate) fn fast_wrapper_equals(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    if a_id == b_id {
        return Ok(Some(1));
    }

    let eq = match (vm.heap.get(a_id), vm.heap.get(b_id)) {
        (Some(DalvikObject::Instance { class_name: ca, fields: fa }), Some(DalvikObject::Instance { class_name: cb, fields: fb })) => {
            if ca != cb {
                false
            } else if &**ca == "Ljava/lang/Float;" {
                let a = f32::from_bits(fa.value_field());
                let b = f32::from_bits(fb.value_field());

                a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
            } else if &**ca == "Ljava/lang/Double;" {
                let a = f64::from_bits(fa.wrapper_wide());
                let b = f64::from_bits(fb.wrapper_wide());

                a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
            } else if &**ca == "Ljava/lang/Long;" {
                fa.wrapper_wide() == fb.wrapper_wide()
            } else {
                fa.value_field() == fb.value_field()
            }
        }
        _ => false,
    };

    Ok(Some(if eq { 1 } else { 0 }))
}

fn fast_long_long_value(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.wrapper_wide())),
        _ => Ok(Some(0)),
    }
}

fn fast_byte_byte_value(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some((fields.value_field() as u8) as u64)),
        _ => Ok(Some(0)),
    }
}

fn fast_short_short_value(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some((fields.value_field() as i16 as u16) as u64)),
        _ => Ok(Some(0)),
    }
}

fn fast_character_char_value(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    match vm.heap.get(args.first().copied().unwrap_or(0)) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some((fields.value_field() as u16) as u64)),
        _ => Ok(Some(0)),
    }
}

fn fast_bit_set_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    if (args.get(1).copied().unwrap_or(0) as i32) < 0 {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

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

    let id = vm.heap.alloc_with_class_id(DalvikObject::Instance {
        class_name: crate::vm::unmodifiable_list_class_name(),
        fields: crate::vm::InstanceFields::view(src, true),
    }, crate::vm::unmodifiable_list_class_id());
    vm.heap.set_object_flag(id, 4);

    Ok(Some(id as u64))
}

fn backing_is_native_list(vm: &Vm, backing_id: u32) -> bool {
    vm.heap.coll_is_backed(backing_id)
}

fn fast_unmodifiable_list_size(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let backing_id = resolve_view_id(vm, this_id);
    if backing_is_native_list(vm, backing_id) {
        return fast_array_list_size(vm, args);
    }

    if backing_id == this_id {
        return Ok(Some(0));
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

    if backing_id == this_id {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

    let idx = args.get(1).copied().unwrap_or(0);

    Ok(Some(crate::interp::invoke_instance_method(vm, backing_id, "get", &[idx])?))
}

fn fast_array_list_size(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    if vm.heap.coll_is_set(this_id) {
        return Ok(Some(vm.set_size(this_id) as u64));
    }

    Ok(Some(vm.heap.coll_len(this_id).unwrap_or(0) as u64))
}

fn fast_array_list_is_empty(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if fast_array_list_size(vm, args)? == Some(0) { 1 } else { 0 }))
}

fn fast_array_list_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let idx = args.get(1).copied().unwrap_or(0);
    if let Some(size) = vm.heap.coll_len(this_id) {
        if idx as usize >= size {
            return Err(format!("java.lang.IndexOutOfBoundsException: Index {} out of bounds for length {}", idx, size));
        }

        return Ok(Some(vm.heap.coll_get(this_id, idx as usize).unwrap_or(0) as u64));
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

fn is_unmodifiable_fast(vm: &Vm, id: u32) -> bool {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("_unmodifiable").copied().unwrap_or(0) != 0,
        _ => false,
    }
}

fn fast_map_get_raw(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let key_id = args.get(1).copied().unwrap_or(0);

    Ok(Some(vm.map_get(this_id, key_id).unwrap_or(0) as u64))
}

fn fast_map_get_or_default(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let key_id = args.get(1).copied().unwrap_or(0);
    let default_val = args.get(2).copied().unwrap_or(0);

    Ok(Some(vm.map_get(this_id, key_id).unwrap_or(default_val) as u64))
}

fn fast_map_put(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/HashMap", "java/util/LinkedHashMap", "java/util/WeakHashMap", "java/util/Hashtable", "java/util/TreeMap", "java/util/IdentityHashMap", "java/util/concurrent/ConcurrentHashMap"])?;
    if is_unmodifiable_fast(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let key_id = args.get(1).copied().unwrap_or(0);
    let val_id = args.get(2).copied().unwrap_or(0);

    Ok(Some(vm.map_put(this_id, key_id, val_id).unwrap_or(0) as u64))
}

fn fast_hash_set_add(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/HashSet", "java/util/LinkedHashSet", "java/util/TreeSet"])?;
    if is_unmodifiable_fast(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let elem_id = args.get(1).copied().unwrap_or(0);
    Ok(Some(if vm.set_add(this_id, elem_id) { 1 } else { 0 }))
}

fn fast_hash_set_remove(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/HashSet", "java/util/LinkedHashSet", "java/util/TreeSet"])?;
    if is_unmodifiable_fast(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let elem_id = args.get(1).copied().unwrap_or(0);

    Ok(Some(if vm.set_remove(this_id, elem_id) { 1 } else { 0 }))
}

fn list_append(vm: &mut Vm, this_id: u32, item_id: u32) {
    if let Some(coll) = vm.heap.ensure_coll(this_id, crate::vm::CollKind::List) {
        coll.elems.push(item_id);
    }
}

fn fast_array_list_add(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/ArrayList"])?;
    if is_unmodifiable_fast(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    list_append(vm, this_id, args.get(1).copied().unwrap_or(0));
    Ok(Some(1))
}

fn fast_list_add(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/LinkedList", "java/util/ArrayDeque"])?;
    list_append(vm, this_id, args.get(1).copied().unwrap_or(0));

    Ok(Some(1))
}

fn fast_list_add_last(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/LinkedList", "java/util/ArrayDeque"])?;
    list_append(vm, this_id, args.get(1).copied().unwrap_or(0));

    Ok(None)
}

fn fast_list_remove_last(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/LinkedList", "java/util/ArrayDeque"])?;
    if let Some(coll) = vm.heap.coll_mut(this_id) {
        return Ok(Some(coll.elems.pop().unwrap_or(0) as u64));
    }

    Ok(Some(0))
}

fn fast_list_init(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/ArrayList", "java/util/LinkedList", "java/util/ArrayDeque", "java/util/Vector", "java/util/Stack"])?;
    if is_unmodifiable_fast(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if let Some(coll) = vm.heap.ensure_coll(this_id, crate::vm::CollKind::List) {
        coll.elems.clear();
    }

    Ok(None)
}

fn fast_map_init(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/HashMap", "java/util/LinkedHashMap", "java/util/WeakHashMap", "java/util/Hashtable", "java/util/TreeMap", "java/util/IdentityHashMap", "java/util/concurrent/ConcurrentHashMap"])?;
    vm.ensure_map(this_id);

    Ok(None)
}

fn fast_arrays_as_list(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let arr_id = args.first().copied().unwrap_or(0);
    let mut fields = InstanceFields::default();
    if let Some(DalvikObject::Array { data: ArrayData::Object(obj_ids), .. }) = vm.heap.get(arr_id) {
        let elems = obj_ids.clone();
        fields.extra.insert("_unmodifiable".to_string(), 1);
        fields.coll = Some(Box::new(CollState { elems, ..CollState::default() }));
    }

    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields,
    });

    Ok(Some(id as u64))
}

fn fast_new_set_from_map(vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/HashSet;"),
        fields: InstanceFields::default(),
    });

    Ok(Some(id as u64))
}

pub(crate) fn fast_object_hash_code(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(args.first().copied().unwrap_or(0) as u64))
}

fn fast_entry_get_key(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.entry_parts().0 as u64)),
        _ => Ok(Some(0)),
    }
}

fn fast_entry_get_value(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.value_field() as u64)),
        _ => Ok(Some(0)),
    }
}

fn fast_map_remove(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/HashMap", "java/util/LinkedHashMap", "java/util/WeakHashMap", "java/util/Hashtable", "java/util/TreeMap", "java/util/IdentityHashMap", "java/util/concurrent/ConcurrentHashMap"])?;
    if is_unmodifiable_fast(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let key_id = args.get(1).copied().unwrap_or(0);
    Ok(Some(vm.map_remove(this_id, key_id).unwrap_or(0) as u64))
}

fn fast_noop_init(_vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    Ok(None)
}

fn fast_empty_list(vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_LIST")))
}

fn fast_empty_set(vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_SET")))
}

fn fast_empty_map(vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_MAP")))
}

fn fast_bit_set_init(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/BitSet"])?;
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        match fields.extra.get_mut("_words_len") { Some(v) => *v = 0, None => { fields.extra.insert("_words_len".to_string(), 0); } }
    }

    Ok(None)
}

fn fast_list_clear(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/ArrayList", "java/util/LinkedList", "java/util/ArrayDeque", "java/util/Vector", "java/util/Stack"])?;
    if is_unmodifiable_fast(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.clear();
    }

    Ok(None)
}

fn fast_list_remove_first(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/LinkedList", "java/util/ArrayDeque"])?;
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        if let Some(coll) = fields.coll.as_mut() {
            if !coll.elems.is_empty() {
                return Ok(Some(coll.elems.remove(0) as u64));
            }
        }
    }

    Ok(Some(0))
}

fn fast_set_init(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/HashSet", "java/util/LinkedHashSet", "java/util/TreeSet"])?;
    if is_unmodifiable_fast(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if let Some(coll) = vm.heap.ensure_coll(this_id, crate::vm::CollKind::List) {
        coll.elems.clear();
    }
    Ok(None)
}

fn fast_string_length(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let len = vm.heap.string_len_ascii(this_id).map(|meta| meta.0).unwrap_or(0);

    Ok(Some(len as u64))
}

fn fast_string_char_at(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let idx = args.get(1).copied().unwrap_or(0) as i32;
    if idx > 64 && vm.heap.string_ascii_cached(this_id).is_none() {
        vm.heap.string_len_ascii(this_id);
    }

    let s = vm.heap.get_string(this_id).unwrap_or("");

    if idx >= 0 && (idx as usize) < s.len() && (vm.heap.string_ascii_cached(this_id) == Some(true) || s.as_bytes()[..=idx as usize].is_ascii()) {
        return Ok(Some(s.as_bytes()[idx as usize] as u64));
    }

    if idx < 0 {
        return Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx));
    }

    match s.encode_utf16().nth(idx as usize) {
        Some(unit) => Ok(Some(unit as u64)),
        None => Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx)),
    }
}

fn fast_string_code_point_at(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let idx = args.get(1).copied().unwrap_or(0) as i32;
    if idx > 64 && vm.heap.string_ascii_cached(this_id).is_none() {
        vm.heap.string_len_ascii(this_id);
    }

    let s = vm.heap.get_string(this_id).unwrap_or("");

    if idx >= 0 && (idx as usize) < s.len() && (vm.heap.string_ascii_cached(this_id) == Some(true) || s.as_bytes()[..=idx as usize].is_ascii()) {
        return Ok(Some(s.as_bytes()[idx as usize] as u64));
    }

    if idx < 0 {
        return Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx));
    }

    let mut units = s.encode_utf16().skip(idx as usize);
    let first = match units.next() {
        Some(unit) => unit,
        None => return Err(format!("java.lang.StringIndexOutOfBoundsException: String index out of range: {}", idx)),
    };

    if (0xD800..0xDC00).contains(&first) {
        if let Some(second) = units.next() {
            if (0xDC00..0xE000).contains(&second) {
                let cp = 0x10000 + (((first as u32 - 0xD800) << 10) | (second as u32 - 0xDC00));
                return Ok(Some(cp as u64));
            }
        }
    }

    Ok(Some(first as u64))
}

pub(crate) fn fast_string_starts_with(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let prefix_id = args.get(1).copied().unwrap_or(0);
    let offset = args.get(2).copied().unwrap_or(0) as i32;
    vm.heap.string_len_ascii(this_id);
    vm.heap.string_len_ascii(prefix_id);

    let matches = match (
        vm.heap.get_string(this_id),
        vm.heap.get_string(prefix_id),
    ) {
        (Some(s), Some(pre)) => {
            if offset < 0 {
                false
            } else if vm.heap.string_ascii_cached(this_id).unwrap_or_else(|| s.is_ascii()) && vm.heap.string_ascii_cached(prefix_id).unwrap_or_else(|| pre.is_ascii()) {
                s.get(offset as usize..).map_or(false, |tail| tail.starts_with(pre))
            } else {
                let units: Vec<u16> = s.encode_utf16().collect();
                let pre_units: Vec<u16> = pre.encode_utf16().collect();

                units.get(offset as usize..).map_or(false, |tail| tail.starts_with(&pre_units))
            }
        }

        _ => false,
    };

    Ok(Some(if matches { 1 } else { 0 }))
}

fn utf16_index(s: &str, byte_idx: usize) -> i32 {
    if s.is_ascii() {
        byte_idx as i32
    } else {
        s[..byte_idx].encode_utf16().count() as i32
    }
}

fn byte_index_for_utf16(s: &str, utf16_idx: i32) -> Option<usize> {
    if utf16_idx < 0 {
        return None;
    }

    if s.is_ascii() {
        return if (utf16_idx as usize) <= s.len() { Some(utf16_idx as usize) } else { None };
    }

    let mut count = 0usize;

    for (byte_idx, ch) in s.char_indices() {
        if count == utf16_idx as usize {
            return Some(byte_idx);
        }

        count += ch.len_utf16();

        if count > utf16_idx as usize {
            return Some(byte_idx);
        }
    }

    if count == utf16_idx as usize { Some(s.len()) } else { None }
}

fn fast_string_index_of(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let s = vm.heap.get_string(this_id).unwrap_or("");
    let from = if args.len() > 2 { args[2] as i32 } else { 0 };
    let from_byte = match byte_index_for_utf16(s, from.max(0)) {
        Some(b) => b,
        None => return Ok(Some((-1i32) as u32 as u64)),
    };

    let target_id = args.get(1).copied().unwrap_or(0);
    let found = match vm.heap.get_string(target_id) {
        Some(sub) if sub.is_empty() => Some(from_byte),
        Some(sub) => s[from_byte..].find(sub).map(|i| i + from_byte),
        None => None,
    };

    let idx = found.map(|b| utf16_index(s, b)).unwrap_or(-1);

    Ok(Some(idx as u32 as u64))
}

fn fast_string_last_index_of(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let s = vm.heap.get_string(this_id).unwrap_or("");
    let target_id = args.get(1).copied().unwrap_or(0);
    let limit_byte = if args.len() > 2 {
        let from = args[2] as i32;
        if from < 0 {
            return Ok(Some((-1i32) as u32 as u64));
        }

        byte_index_for_utf16(s, from).unwrap_or(s.len())
    } else {
        s.len()
    };

    let found = match vm.heap.get_string(target_id) {
        Some(sub) if sub.is_empty() => Some(limit_byte.min(s.len())),
        Some(sub) => s[..limit_byte.min(s.len())].rfind(sub),
        None => None,
    };

    let idx = found.map(|b| utf16_index(s, b)).unwrap_or(-1);

    Ok(Some(idx as u32 as u64))
}

fn fast_string_contains(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let target_id = args.get(1).copied().unwrap_or(0);
    let found = match (vm.heap.get_string(this_id), vm.heap.get_string(target_id)) {
        (Some(s), Some(sub)) => s.contains(sub),
        _ => false,
    };

    Ok(Some(if found { 1 } else { 0 }))
}

fn fast_string_compare_to(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    let a_ascii = vm.heap.string_len_ascii(a_id).map(|m| m.1).unwrap_or(false);
    let b_ascii = vm.heap.string_len_ascii(b_id).map(|m| m.1).unwrap_or(false);
    let cmp = match (vm.heap.get_string(a_id), vm.heap.get_string(b_id)) {
        (Some(a), Some(b)) => {
            if a_ascii && b_ascii {
                let mut result = 0i32;
                for (x, y) in a.bytes().zip(b.bytes()) {
                    if x != y {
                        result = x as i32 - y as i32;
                        break;
                    }
                }

                if result == 0 {
                    result = a.len() as i32 - b.len() as i32;
                }

                result
            } else {
                let mut result = 0i32;
                let mut ai = a.encode_utf16();
                let mut bi = b.encode_utf16();

                loop {
                    match (ai.next(), bi.next()) {
                        (Some(x), Some(y)) if x == y => continue,
                        (Some(x), Some(y)) => { result = x as i32 - y as i32; break; }
                        (Some(_), None) => { result = 1; break; }
                        (None, Some(_)) => { result = -1; break; }
                        (None, None) => break,
                    }
                }

                result
            }
        }

        _ => 0,
    };

    Ok(Some(cmp as u32 as u64))
}

fn fast_string_equals_ignore_case(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    let eq = match (vm.heap.get_string(a_id), vm.heap.get_string(b_id)) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        _ => false,
    };

    Ok(Some(if eq { 1 } else { 0 }))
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

    if let (Some(a), Some(b)) = (vm.heap.string_len_cached(a_id), vm.heap.string_len_cached(b_id)) {
        if a != b {
            return Ok(Some(0));
        }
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
    let h = vm.heap.string_meta(this_id).map(|meta| meta.1 as u32).unwrap_or(0);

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
    let str_id = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field(),
        _ => 0,
    };

    let len = vm.heap.string_len_ascii(str_id).map(|meta| meta.0 as usize).unwrap_or(0);

    Ok(Some(len as u64))
}

fn fast_string_builder_to_string(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let value_id = builder_value_id(vm, this_id);
    let text = if value_id != 0 {
        vm.heap.get_string(value_id).unwrap_or("").to_string()
    } else {
        String::new()
    };

    let result_id = vm.heap.alloc_string_owned(text);

    Ok(Some(result_id as u64))
}

fn fast_object_init(_vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    Ok(None)
}

pub(crate) fn fast_object_get_class(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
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

fn arg_i64(args: &[u32], idx: usize) -> i64 {
    let low = args.get(idx).copied().unwrap_or(0) as u64;
    let high = args.get(idx + 1).copied().unwrap_or(0) as u64;

    (low | (high << 32)) as i64
}

fn arg_f64(args: &[u32], idx: usize) -> f64 {
    f64::from_bits(arg_i64(args, idx) as u64)
}

fn java_min_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == b {
        if a == 0.0 { return if a.is_sign_negative() { a } else { b }; }
        return a;
    }

    if a < b { a } else { b }
}

fn java_max_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == b {
        if a == 0.0 { return if a.is_sign_negative() { b } else { a }; }
        return a;
    }

    if a > b { a } else { b }
}

fn java_min_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == b {
        if a == 0.0 { return if a.is_sign_negative() { a } else { b }; }
        return a;
    }

    if a < b { a } else { b }
}

fn java_max_f32(a: f32, b: f32) -> f32 {
    if a.is_nan() { return a; }
    if b.is_nan() { return b; }
    if a == b {
        if a == 0.0 { return if a.is_sign_negative() { b } else { a }; }
        return a;
    }

    if a > b { a } else { b }
}

fn fast_math_min_long(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(arg_i64(args, 0).min(arg_i64(args, 2)) as u64))
}

fn fast_math_max_long(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(arg_i64(args, 0).max(arg_i64(args, 2)) as u64))
}

fn fast_math_abs_long(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(arg_i64(args, 0).wrapping_abs() as u64))
}

fn fast_math_min_float(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = f32::from_bits(args.first().copied().unwrap_or(0));
    let b = f32::from_bits(args.get(1).copied().unwrap_or(0));

    Ok(Some(java_min_f32(a, b).to_bits() as u64))
}

fn fast_math_max_float(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = f32::from_bits(args.first().copied().unwrap_or(0));
    let b = f32::from_bits(args.get(1).copied().unwrap_or(0));

    Ok(Some(java_max_f32(a, b).to_bits() as u64))
}

fn fast_math_abs_float(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = f32::from_bits(args.first().copied().unwrap_or(0));
    Ok(Some(a.abs().to_bits() as u64))
}

fn fast_math_min_double(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(java_min_f64(arg_f64(args, 0), arg_f64(args, 2)).to_bits()))
}

fn fast_math_max_double(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(java_max_f64(arg_f64(args, 0), arg_f64(args, 2)).to_bits()))
}

fn fast_math_abs_double(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(arg_f64(args, 0).abs().to_bits()))
}

fn fast_math_sqrt(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(arg_f64(args, 0).sqrt().to_bits()))
}

fn fast_math_ceil(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(arg_f64(args, 0).ceil().to_bits()))
}

fn fast_math_floor(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(arg_f64(args, 0).floor().to_bits()))
}

fn fast_math_round_float(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = f32::from_bits(args.first().copied().unwrap_or(0));
    let res = if a.is_nan() { 0i32 } else { (a + 0.5f32).floor() as i32 };

    Ok(Some(res as u32 as u64))
}

fn fast_math_round_double(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = arg_f64(args, 0);
    let res = if a.is_nan() { 0i64 } else { (a + 0.5f64).floor() as i64 };

    Ok(Some(res as u64))
}

fn fast_objects_is_null(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if args.first().copied().unwrap_or(0) == 0 { 1 } else { 0 }))
}

fn fast_objects_non_null(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if args.first().copied().unwrap_or(0) != 0 { 1 } else { 0 }))
}

pub(crate) fn fast_objects_require_non_null(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let obj = args.first().copied().unwrap_or(0);
    if obj == 0 {
        return Err("java.lang.NullPointerException: ".to_string());
    }

    Ok(Some(obj as u64))
}

fn fast_objects_equals(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0);
    let b = args.get(1).copied().unwrap_or(0);

    Ok(Some(if crate::native::common::objects_equal(vm, a, b) { 1 } else { 0 }))
}

fn fast_objects_hash_code(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let obj = args.first().copied().unwrap_or(0);
    let h = if obj == 0 { 0 } else { crate::native::common::object_hash(vm, obj) };

    Ok(Some(h as u64))
}

fn fast_system_identity_hash_code(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(args.first().copied().unwrap_or(0) as u64))
}

fn fast_system_current_time_millis(_vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
    Ok(Some(ms))
}

fn fast_system_nano_time(_vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    let ns = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64;
    Ok(Some(ns))
}

fn fast_atomic_reference_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let val = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field(),
        _ => 0,
    };

    Ok(Some(val as u64))
}

fn fast_atomic_reference_set(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/concurrent/atomic/AtomicReference"])?;
    let val = args.get(1).copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        match fields.get_mut("value") { Some(v) => *v = val, None => { fields.insert("value".to_string(), val); } }
    }

    Ok(None)
}

fn fast_atomic_reference_get_and_set(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/concurrent/atomic/AtomicReference"])?;
    let val = args.get(1).copied().unwrap_or(0);
    let mut old = 0;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        old = fields.value_field();
        match fields.get_mut("value") { Some(v) => *v = val, None => { fields.insert("value".to_string(), val); } }
    }

    Ok(Some(old as u64))
}

pub(crate) fn fast_atomic_reference_compare_and_set(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/util/concurrent/atomic/AtomicReference"])?;
    let expect = args.get(1).copied().unwrap_or(0);
    let update = args.get(2).copied().unwrap_or(0);
    let mut swapped = false;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        if fields.value_field() == expect {
            match fields.get_mut("value") { Some(v) => *v = update, None => { fields.insert("value".to_string(), update); } }
            swapped = true;
        }
    }

    Ok(Some(if swapped { 1 } else { 0 }))
}

pub(crate) fn fast_arrays_hash_code(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let arr_id = args.first().copied().unwrap_or(0);
    if arr_id == 0 {
        return Ok(Some(0));
    }

    let hash = match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data, .. }) => match data {
            ArrayData::Byte(b) => b.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(v as i32)),
            ArrayData::Char(c) => c.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(v as i32)),
            ArrayData::Short(s) => s.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(v as i32)),
            ArrayData::Int(ints) => ints.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(v)),
            ArrayData::Long(l) => l.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add((v ^ ((v as u64 >> 32) as i64)) as i32)),
            ArrayData::Boolean(bools) => bools.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(if v != 0 { 1231 } else { 1237 })),
            ArrayData::Float(f) => f.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(v.to_bits() as i32)),
            ArrayData::Double(d) => d.iter().fold(1i32, |r, &v| { let bits = v.to_bits(); r.wrapping_mul(31).wrapping_add((bits ^ (bits >> 32)) as i32) }),
            ArrayData::Object(objs) => objs.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(crate::native::common::object_hash(vm, v) as i32)),
        },
        _ => 0,
    };

    Ok(Some(hash as u32 as u64))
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

pub(crate) fn fast_enum_compare_to(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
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

pub(crate) fn fast_enum_name(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let name = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("name").copied().unwrap_or(0),
        _ => 0,
    };

    Ok(Some(name as u64))
}

pub(crate) fn fast_enum_ordinal(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let ord = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("ordinal").copied().unwrap_or(0),
        _ => 0,
    };

    Ok(Some(ord as u64))
}

fn builder_value_id(vm: &Vm, this_id: u32) -> u32 {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field(),
        _ => 0,
    }
}

fn set_builder_value(vm: &mut Vm, this_id: u32, new_str_id: u32) {
    vm.attach_layout(this_id);
    let class_name = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => Some(*class_name),
        _ => None,
    };

    let slot = class_name.and_then(|c| vm.get_or_compute_field_slot(&c, "value"));

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.remove_extra("value");
    }

    match slot {
        Some(s) => vm.heap.set_slot(this_id, s as usize, new_str_id),
        None => {
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert("value".to_string(), new_str_id);
            }
        }
    }
}

fn fast_string_builder_append_string(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/lang/StringBuilder", "java/lang/StringBuffer"])?;
    if this_id == 0 {
        return Ok(Some(0));
    }

    let str_arg_id = args.get(1).copied().unwrap_or(0);
    let value_id = builder_value_id(vm, this_id);

    if value_id != 0 {
        if str_arg_id == 0 {
            if vm.heap.append_str_to_string(value_id, "null") {
                return Ok(Some(this_id as u64));
            }
        } else if vm.heap.append_to_string(value_id, str_arg_id) {
            return Ok(Some(this_id as u64));
        }
    }

    let init = if str_arg_id != 0 {
        vm.heap.get_string(str_arg_id).unwrap_or("").to_string()
    } else {
        "null".to_string()
    };

    let new_str_id = vm.heap.alloc_string_owned(init);
    set_builder_value(vm, this_id, new_str_id);

    Ok(Some(this_id as u64))
}

fn fast_string_builder_append_char(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/lang/StringBuilder", "java/lang/StringBuffer"])?;
    if this_id == 0 {
        return Ok(Some(0));
    }

    let char_code = args.get(1).copied().unwrap_or(0);
    let ch = char::from_u32(char_code).unwrap_or('?');
    let value_id = builder_value_id(vm, this_id);

    if value_id != 0 && vm.heap.push_to_string(value_id, ch) {
        return Ok(Some(this_id as u64));
    }

    let mut s = String::with_capacity(4);
    s.push(ch);
    let new_str_id = vm.heap.alloc_string_owned(s);
    set_builder_value(vm, this_id, new_str_id);

    Ok(Some(this_id as u64))
}

fn append_builder_text(vm: &mut Vm, this_id: u32, text: &str) -> Result<Option<u64>, String> {
    if this_id == 0 {
        return Ok(Some(0));
    }

    let value_id = builder_value_id(vm, this_id);

    if value_id != 0 && vm.heap.append_str_to_string(value_id, text) {
        return Ok(Some(this_id as u64));
    }

    let new_str_id = vm.heap.alloc_string(text);
    set_builder_value(vm, this_id, new_str_id);

    Ok(Some(this_id as u64))
}

fn fast_string_builder_append_int(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/lang/StringBuilder", "java/lang/StringBuffer"])?;
    let value = args.get(1).copied().unwrap_or(0) as i32;
    let mut buf = [0u8; 12];
    let text = format_int(value as i64, &mut buf);

    append_builder_text(vm, this_id, text)
}

fn fast_string_builder_append_long(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/lang/StringBuilder", "java/lang/StringBuffer"])?;
    let low = args.get(1).copied().unwrap_or(0) as u64;
    let high = args.get(2).copied().unwrap_or(0) as u64;
    let value = (low | (high << 32)) as i64;
    let mut buf = [0u8; 20];
    let text = format_int(value, &mut buf);

    append_builder_text(vm, this_id, text)
}

fn fast_string_builder_append_bool(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_fast_receiver(vm, this_id, &["java/lang/StringBuilder", "java/lang/StringBuffer"])?;
    let value = args.get(1).copied().unwrap_or(0) != 0;

    append_builder_text(vm, this_id, if value { "true" } else { "false" })
}

fn format_int(value: i64, buf: &mut [u8]) -> &str {
    let mut pos = buf.len();
    let mut n = value.unsigned_abs();
    loop {
        pos -= 1;
        buf[pos] = b'0' + (n % 10) as u8;
        n /= 10;

        if n == 0 {
            break;
        }
    }

    if value < 0 {
        pos -= 1;
        buf[pos] = b'-';
    }

    std::str::from_utf8(&buf[pos..]).unwrap_or("0")
}

fn fast_string_index_of_char(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let s = vm.heap.get_string(this_id).unwrap_or("");
    let from = if args.len() > 2 { args[2] as i32 } else { 0 };
    let from_byte = match byte_index_for_utf16(s, from.max(0)) {
        Some(b) => b,
        None => return Ok(Some((-1i32) as u32 as u64)),
    };

    let code = args.get(1).copied().unwrap_or(0);
    let found = char::from_u32(code).and_then(|ch| s[from_byte..].find(ch).map(|i| i + from_byte));
    let idx = found.map(|b| utf16_index(s, b)).unwrap_or(-1);

    Ok(Some(idx as u32 as u64))
}

fn fast_string_last_index_of_char(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let s = vm.heap.get_string(this_id).unwrap_or("");
    let limit_byte = if args.len() > 2 {
        let from = args[2] as i32;
        if from < 0 {
            return Ok(Some((-1i32) as u32 as u64));
        }

        byte_index_for_utf16(s, from).unwrap_or(s.len())
    } else {
        s.len()
    };

    let code = args.get(1).copied().unwrap_or(0);
    let found = char::from_u32(code).and_then(|ch| s[..limit_byte.min(s.len())].rfind(ch));
    let idx = found.map(|b| utf16_index(s, b)).unwrap_or(-1);

    Ok(Some(idx as u32 as u64))
}
