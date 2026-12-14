use crate::vm::{ArrayData, CollState, DalvikObject, InstanceFields, Vm};


pub(crate) const MAP_RECEIVERS: &[&str] = &["java/util/HashMap", "java/util/LinkedHashMap", "java/util/WeakHashMap", "java/util/Hashtable", "java/util/TreeMap", "java/util/IdentityHashMap", "java/util/concurrent/ConcurrentHashMap"];
pub(crate) const SET_RECEIVERS: &[&str] = &["java/util/HashSet", "java/util/LinkedHashSet", "java/util/TreeSet"];
pub(crate) const LIST_RECEIVERS: &[&str] = &["java/util/ArrayList", "java/util/LinkedList", "java/util/ArrayDeque", "java/util/Vector", "java/util/Stack"];
pub(crate) const DEQUE_RECEIVERS: &[&str] = &["java/util/LinkedList", "java/util/ArrayDeque"];
pub(crate) const BUILDER_RECEIVERS: &[&str] = &["java/lang/StringBuilder", "java/lang/StringBuffer"];
pub(crate) const ATOMIC_REFERENCE_RECEIVERS: &[&str] = &["java/util/concurrent/atomic/AtomicReference"];
pub(crate) const ARRAY_LIST_RECEIVERS: &[&str] = &["java/util/ArrayList"];
pub(crate) const BIT_SET_RECEIVERS: &[&str] = &["java/util/BitSet"];

pub(crate) fn check_receiver(vm: &Vm, this_id: u32, classes: &[&str]) -> Result<(), String> {
    if this_id == 0 || classes.iter().any(|class| super::receiver_matches_native_class(vm, class, this_id)) {
        return Ok(());
    }
    Err("java.lang.IncompatibleClassChangeError".to_string())
}

pub type DirectNativeFn = fn(&mut Vm, &[u32]) -> Result<Option<u64>, String>;

pub fn find_direct_native(clean_class: &str, method_name: &str, sig: Option<&str>, is_static: Option<bool>) -> Option<DirectNativeFn> {
    let entry: Option<(bool, DirectNativeFn)> = match (clean_class, method_name) {
        ("java/lang/Object", "<init>") if matches!(sig, None | Some("()V")) => Some((false, super::lang::object_init)),
        ("java/lang/Object", "getClass") if matches!(sig, None | Some("()Ljava/lang/Class;")) => Some((false, super::lang::object_get_class)),

        ("java/lang/System", "arraycopy") if matches!(sig, None | Some("(Ljava/lang/Object;ILjava/lang/Object;II)V")) => Some((true, super::lang::system_arraycopy)),

        ("java/lang/Enum", "compareTo") if sig == Some("(Ljava/lang/Enum;)I") => Some((false, super::lang::enum_compare_to)),
        ("java/lang/Enum", "ordinal") if sig == Some("()I") => Some((false, super::lang::enum_ordinal)),
        ("java/lang/Enum", "name") | ("java/lang/Enum", "toString") if sig == Some("()Ljava/lang/String;") => Some((false, super::lang::enum_name)),

        ("java/lang/Math", "min") if sig == Some("(II)I") => Some((true, super::lang::math_min_int)),
        ("java/lang/Math", "max") if sig == Some("(II)I") => Some((true, super::lang::math_max_int)),
        ("java/lang/Math", "abs") if sig == Some("(I)I") => Some((true, super::lang::math_abs_int)),
        ("java/lang/Math", "min") if sig == Some("(JJ)J") => Some((true, super::lang::math_min_long)),
        ("java/lang/Math", "max") if sig == Some("(JJ)J") => Some((true, super::lang::math_max_long)),
        ("java/lang/Math", "abs") if sig == Some("(J)J") => Some((true, super::lang::math_abs_long)),
        ("java/lang/Math", "min") if sig == Some("(FF)F") => Some((true, super::lang::math_min_float)),
        ("java/lang/Math", "max") if sig == Some("(FF)F") => Some((true, super::lang::math_max_float)),
        ("java/lang/Math", "abs") if sig == Some("(F)F") => Some((true, super::lang::math_abs_float)),
        ("java/lang/Math", "min") if sig == Some("(DD)D") => Some((true, super::lang::math_min_double)),
        ("java/lang/Math", "max") if sig == Some("(DD)D") => Some((true, super::lang::math_max_double)),
        ("java/lang/Math", "abs") if sig == Some("(D)D") => Some((true, super::lang::math_abs_double)),
        ("java/lang/Math", "sqrt") if sig == Some("(D)D") => Some((true, super::lang::math_sqrt)),
        ("java/lang/Math", "ceil") if sig == Some("(D)D") => Some((true, super::lang::math_ceil)),
        ("java/lang/Math", "floor") if sig == Some("(D)D") => Some((true, super::lang::math_floor)),
        ("java/lang/Math", "round") if sig == Some("(F)I") => Some((true, super::lang::math_round_float)),
        ("java/lang/Math", "round") if sig == Some("(D)J") => Some((true, super::lang::math_round_double)),

        ("java/util/Objects", "isNull") if sig == Some("(Ljava/lang/Object;)Z") => Some((true, objects_is_null)),
        ("java/util/Objects", "nonNull") if sig == Some("(Ljava/lang/Object;)Z") => Some((true, objects_non_null)),
        ("java/util/Objects", "requireNonNull") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((true, objects_require_non_null)),
        ("java/util/Objects", "equals") if sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Z") => Some((true, objects_equals)),
        ("java/util/Objects", "hashCode") if sig == Some("(Ljava/lang/Object;)I") => Some((true, objects_hash_code)),

        ("java/lang/System", "identityHashCode") if sig == Some("(Ljava/lang/Object;)I") => Some((true, super::lang::system_identity_hash_code)),
        ("java/lang/System", "currentTimeMillis") if sig == Some("()J") => Some((true, super::lang::system_current_time_millis)),
        ("java/lang/System", "nanoTime") if sig == Some("()J") => Some((true, super::lang::system_nano_time)),

        ("java/util/Arrays", "equals") if matches!(sig, None | Some("([Ljava/lang/Object;[Ljava/lang/Object;)Z") | Some("([Z[Z)Z") | Some("([B[B)Z") | Some("([C[C)Z") | Some("([S[S)Z") | Some("([I[I)Z") | Some("([J[J)Z") | Some("([F[F)Z") | Some("([D[D)Z")) => Some((true, arrays_equals)),
        ("java/util/Arrays", "hashCode") if matches!(sig, Some("([Ljava/lang/Object;)I") | Some("([Z)I") | Some("([B)I") | Some("([C)I") | Some("([S)I") | Some("([I)I") | Some("([J)I") | Some("([F)I") | Some("([D)I")) => Some((true, arrays_hash_code)),

        ("java/util/concurrent/atomic/AtomicReference", "get") if sig == Some("()Ljava/lang/Object;") => Some((false, atomic_reference_get)),
        ("java/util/concurrent/atomic/AtomicReference", "set") | ("java/util/concurrent/atomic/AtomicReference", "lazySet") if sig == Some("(Ljava/lang/Object;)V") => Some((false, atomic_reference_set)),
        ("java/util/concurrent/atomic/AtomicReference", "getAndSet") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, atomic_reference_get_and_set)),
        ("java/util/concurrent/atomic/AtomicReference", "compareAndSet") | ("java/util/concurrent/atomic/AtomicReference", "weakCompareAndSet") if sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Z") => Some((false, atomic_reference_compare_and_set)),

        ("java/lang/String", "length") if matches!(sig, None | Some("()I")) => Some((false, super::lang::string::string_length)),
        ("java/lang/String", "charAt") if matches!(sig, None | Some("(I)C")) => Some((false, super::lang::string::string_char_at)),
        ("java/lang/String", "codePointAt") if matches!(sig, None | Some("(I)I")) => Some((false, super::lang::string::string_code_point_at)),
        ("java/lang/String", "startsWith") if sig == Some("(Ljava/lang/String;)Z") || sig == Some("(Ljava/lang/String;I)Z") => Some((false, super::lang::string::string_starts_with)),
        ("java/lang/String", "endsWith") if sig == Some("(Ljava/lang/String;)Z") => Some((false, super::lang::string::string_ends_with)),
        ("java/lang/String", "indexOf") if matches!(sig, Some("(Ljava/lang/String;)I") | Some("(Ljava/lang/String;I)I")) => Some((false, super::lang::string::string_index_of)),
        ("java/lang/String", "indexOf") if matches!(sig, Some("(I)I") | Some("(II)I")) => Some((false, super::lang::string::string_index_of_char)),
        ("java/lang/String", "lastIndexOf") if matches!(sig, Some("(Ljava/lang/String;)I") | Some("(Ljava/lang/String;I)I")) => Some((false, super::lang::string::string_last_index_of)),
        ("java/lang/String", "lastIndexOf") if matches!(sig, Some("(I)I") | Some("(II)I")) => Some((false, super::lang::string::string_last_index_of_char)),
        ("java/lang/String", "contains") if sig == Some("(Ljava/lang/CharSequence;)Z") => Some((false, super::lang::string::string_contains)),
        ("java/lang/String", "compareTo") if sig == Some("(Ljava/lang/String;)I") => Some((false, super::lang::string::string_compare_to)),
        ("java/lang/String", "equalsIgnoreCase") if sig == Some("(Ljava/lang/String;)Z") => Some((false, super::lang::string::string_equals_ignore_case)),
        ("java/lang/String", "equals") if matches!(sig, None | Some("(Ljava/lang/Object;)Z")) => Some((false, super::lang::string::string_equals)),
        ("java/lang/String", "isEmpty") if matches!(sig, None | Some("()Z")) => Some((false, super::lang::string::string_is_empty)),
        ("java/lang/String", "hashCode") if matches!(sig, None | Some("()I")) => Some((false, super::lang::string::string_hash_code)),
        ("java/lang/String", "toString") if matches!(sig, None | Some("()Ljava/lang/String;")) => Some((false, super::lang::string::string_to_string)),

        ("java/lang/Character", "charCount") if matches!(sig, None | Some("(I)I")) => Some((true, super::lang::primitives::character_char_count)),
        ("java/lang/Character", "isDigit") if matches!(sig, None | Some("(C)Z") | Some("(I)Z")) => Some((true, super::lang::primitives::character_is_digit)),
        ("java/lang/Character", "isWhitespace") if matches!(sig, None | Some("(C)Z") | Some("(I)Z")) => Some((true, super::lang::primitives::character_is_whitespace)),

        ("java/lang/StringBuilder", "length") | ("java/lang/StringBuffer", "length") if matches!(sig, None | Some("()I")) => Some((false, super::lang::string::string_builder_length)),
        ("java/lang/StringBuilder", "toString") | ("java/lang/StringBuffer", "toString") if matches!(sig, None | Some("()Ljava/lang/String;")) => Some((false, super::lang::string::string_builder_to_string)),
        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append")
            if sig == Some("(Ljava/lang/String;)Ljava/lang/StringBuilder;")
                || sig == Some("(Ljava/lang/String;)Ljava/lang/StringBuffer;")
                || sig == Some("(Ljava/lang/String;)Ljava/lang/Appendable;") =>
        {
            Some((false, super::lang::string::string_builder_append_string))
        }

        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append")
            if matches!(sig, Some("(I)Ljava/lang/StringBuilder;") | Some("(I)Ljava/lang/StringBuffer;")) =>
        {
            Some((false, super::lang::string::string_builder_append_int))
        }

        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append")
            if matches!(sig, Some("(J)Ljava/lang/StringBuilder;") | Some("(J)Ljava/lang/StringBuffer;")) =>
        {
            Some((false, super::lang::string::string_builder_append_long))
        }

        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append")
            if matches!(sig, Some("(Z)Ljava/lang/StringBuilder;") | Some("(Z)Ljava/lang/StringBuffer;")) =>
        {
            Some((false, super::lang::string::string_builder_append_bool))
        }

        ("java/lang/StringBuilder", "append") | ("java/lang/StringBuffer", "append")
            if sig == Some("(C)Ljava/lang/StringBuilder;")
                || sig == Some("(C)Ljava/lang/StringBuffer;")
                || sig == Some("(C)Ljava/lang/Appendable;") =>
        {
            Some((false, super::lang::string::string_builder_append_char))
        }

        ("java/util/ArrayList", "size") if sig == Some("()I") => Some((false, array_list_size)),
        ("java/util/ArrayList", "isEmpty") if sig == Some("()Z") => Some((false, array_list_is_empty)),
        ("java/util/ArrayList", "get") if sig == Some("(I)Ljava/lang/Object;") => Some((false, array_list_get)),

        ("java/util/HashMap", "size") | ("java/util/LinkedHashMap", "size") | ("java/util/WeakHashMap", "size") | ("java/util/Hashtable", "size") | ("java/util/TreeMap", "size") if sig == Some("()I") => Some((false, hash_map_size)),
        ("java/util/HashMap", "isEmpty") | ("java/util/LinkedHashMap", "isEmpty") | ("java/util/WeakHashMap", "isEmpty") | ("java/util/Hashtable", "isEmpty") | ("java/util/TreeMap", "isEmpty") if sig == Some("()Z") => Some((false, hash_map_is_empty)),
        ("java/util/HashMap", "get") | ("java/util/LinkedHashMap", "get") | ("java/util/WeakHashMap", "get") | ("java/util/Hashtable", "get") | ("java/util/TreeMap", "get") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, hash_map_get)),
        ("java/util/HashMap", "containsKey") | ("java/util/LinkedHashMap", "containsKey") | ("java/util/WeakHashMap", "containsKey") | ("java/util/Hashtable", "containsKey") | ("java/util/TreeMap", "containsKey") if sig == Some("(Ljava/lang/Object;)Z") => Some((false, hash_map_contains_key)),

        ("java/util/HashSet", "size") | ("java/util/LinkedHashSet", "size") | ("java/util/TreeSet", "size") if sig == Some("()I") => Some((false, hash_set_size)),
        ("java/util/HashSet", "isEmpty") | ("java/util/LinkedHashSet", "isEmpty") | ("java/util/TreeSet", "isEmpty") if sig == Some("()Z") => Some((false, hash_set_is_empty)),
        ("java/util/HashSet", "contains") | ("java/util/LinkedHashSet", "contains") | ("java/util/TreeSet", "contains") if sig == Some("(Ljava/lang/Object;)Z") => Some((false, hash_set_contains)),

        ("java/util/concurrent/ConcurrentHashMap", "get") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, map_get_raw)),

        ("java/util/HashMap", "getOrDefault") | ("java/util/LinkedHashMap", "getOrDefault") | ("java/util/WeakHashMap", "getOrDefault") | ("java/util/TreeMap", "getOrDefault") | ("java/util/concurrent/ConcurrentHashMap", "getOrDefault") if sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, map_get_or_default)),
        ("java/util/HashMap", "put") | ("java/util/LinkedHashMap", "put") | ("java/util/WeakHashMap", "put") | ("java/util/Hashtable", "put") | ("java/util/TreeMap", "put") | ("java/util/concurrent/ConcurrentHashMap", "put") if sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, map_put)),

        ("java/util/HashSet", "add") if sig == Some("(Ljava/lang/Object;)Z") => Some((false, hash_set_add)),
        ("java/util/HashSet", "remove") | ("java/util/LinkedHashSet", "remove") | ("java/util/TreeSet", "remove") if sig == Some("(Ljava/lang/Object;)Z") => Some((false, hash_set_remove)),

        ("java/util/ArrayList", "add") if sig == Some("(Ljava/lang/Object;)Z") => Some((false, array_list_add)),

        ("java/util/LinkedList", "add") | ("java/util/ArrayDeque", "add") if sig == Some("(Ljava/lang/Object;)Z") => Some((false, list_add)),
        ("java/util/LinkedList", "addLast") | ("java/util/ArrayDeque", "addLast") if sig == Some("(Ljava/lang/Object;)V") => Some((false, list_add_last)),
        ("java/util/LinkedList", "removeLast") | ("java/util/ArrayDeque", "removeLast") if sig == Some("()Ljava/lang/Object;") => Some((false, list_remove_last)),

        ("java/util/ArrayList", "<init>") | ("java/util/LinkedList", "<init>") if matches!(sig, Some("()V") | Some("(I)V")) => Some((false, list_init)),

        ("java/util/IdentityHashMap", "<init>") | ("java/util/HashMap", "<init>") | ("java/util/LinkedHashMap", "<init>") | ("java/util/WeakHashMap", "<init>") | ("java/util/Hashtable", "<init>") | ("java/util/concurrent/ConcurrentHashMap", "<init>") if matches!(sig, Some("()V") | Some("(I)V") | Some("(IF)V")) => Some((false, map_init)),

        ("java/util/Arrays", "asList") if sig == Some("([Ljava/lang/Object;)Ljava/util/List;") => Some((true, arrays_as_list)),

        ("java/util/Collections", "newSetFromMap") if sig == Some("(Ljava/util/Map;)Ljava/util/Set;") => Some((true, new_set_from_map)),

        ("java/lang/Object", "equals") if matches!(sig, None | Some("(Ljava/lang/Object;)Z")) => Some((false, super::lang::object_equals)),

        ("java/lang/Boolean", "equals") | ("java/lang/Byte", "equals") | ("java/lang/Character", "equals") | ("java/lang/Short", "equals") | ("java/lang/Integer", "equals") | ("java/lang/Long", "equals") | ("java/lang/Float", "equals") | ("java/lang/Double", "equals") if matches!(sig, None | Some("(Ljava/lang/Object;)Z")) => Some((false, super::lang::primitives::wrapper_equals)),

        ("java/lang/Object", "hashCode") | ("java/lang/Class", "hashCode") if matches!(sig, None | Some("()I")) => Some((false, super::lang::object_hash_code)),

        ("java/util/AbstractMap$SimpleEntry", "getKey") | ("java/util/AbstractMap$SimpleImmutableEntry", "getKey") if sig == Some("()Ljava/lang/Object;") => Some((false, entry_get_key)),
        ("java/util/AbstractMap$SimpleEntry", "getValue") | ("java/util/AbstractMap$SimpleImmutableEntry", "getValue") if sig == Some("()Ljava/lang/Object;") => Some((false, entry_get_value)),

        ("java/util/ArrayDeque", "<init>") if matches!(sig, Some("()V") | Some("(I)V")) => Some((false, list_init)),

        ("java/util/IdentityHashMap", "get") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, map_get_raw)),
        ("java/util/IdentityHashMap", "remove") | ("java/util/HashMap", "remove") | ("java/util/LinkedHashMap", "remove") | ("java/util/WeakHashMap", "remove") | ("java/util/Hashtable", "remove") | ("java/util/TreeMap", "remove") | ("java/util/concurrent/ConcurrentHashMap", "remove") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, map_remove)),

        ("java/util/AbstractCollection", "<init>") | ("java/util/AbstractMap", "<init>") | ("java/util/AbstractList", "<init>") | ("java/util/AbstractSet", "<init>") if sig == Some("()V") => Some((false, noop_init)),

        ("java/util/Collections", "emptyList") if sig == Some("()Ljava/util/List;") => Some((true, empty_list)),
        ("java/util/Collections", "emptySet") if sig == Some("()Ljava/util/Set;") => Some((true, empty_set)),
        ("java/util/Collections", "emptyMap") if sig == Some("()Ljava/util/Map;") => Some((true, empty_map)),

        ("java/util/BitSet", "<init>") if matches!(sig, Some("()V") | Some("(I)V")) => Some((false, bit_set_init)),

        ("java/util/LinkedHashSet", "add") if sig == Some("(Ljava/lang/Object;)Z") => Some((false, hash_set_add)),

        ("java/util/ArrayList", "clear") | ("java/util/LinkedList", "clear") | ("java/util/ArrayDeque", "clear") if sig == Some("()V") => Some((false, list_clear)),

        ("java/util/ArrayDeque", "removeFirst") | ("java/util/LinkedList", "removeFirst") if sig == Some("()Ljava/lang/Object;") => Some((false, list_remove_first)),

        ("java/util/LinkedHashSet", "<init>") | ("java/util/HashSet", "<init>") if matches!(sig, Some("()V") | Some("(I)V") | Some("(IF)V")) => Some((false, set_init)),

        ("java/util/Iterator", "hasNext") | ("java/util/ListIterator", "hasNext") if sig == Some("()Z") => Some((false, iterator_has_next)),
        ("java/util/Iterator", "next") | ("java/util/ListIterator", "next") if sig == Some("()Ljava/lang/Object;") => Some((false, iterator_next)),
        ("java/util/Iterator", "hasPrevious") | ("java/util/ListIterator", "hasPrevious") if sig == Some("()Z") => Some((false, iterator_has_previous)),
        ("java/util/Iterator", "previous") | ("java/util/ListIterator", "previous") if sig == Some("()Ljava/lang/Object;") => Some((false, iterator_previous)),
        ("java/util/Iterator", "previousIndex") | ("java/util/ListIterator", "previousIndex") if sig == Some("()I") => Some((false, iterator_previous_index)),
        ("java/util/Iterator", "nextIndex") | ("java/util/ListIterator", "nextIndex") if sig == Some("()I") => Some((false, iterator_next_index)),

        ("java/util/ArrayList", "iterator") | ("java/util/LinkedList", "iterator") | ("java/util/HashSet", "iterator") | ("java/util/Collections$UnmodifiableList", "iterator") if sig == Some("()Ljava/util/Iterator;") => Some((false, collection_iterator)),
        ("java/util/ArrayList", "listIterator") | ("java/util/LinkedList", "listIterator") if sig == Some("()Ljava/util/ListIterator;") || sig == Some("(I)Ljava/util/ListIterator;") => Some((false, collection_iterator)),

        ("java/util/LinkedList", "size") | ("java/util/ArrayDeque", "size") if sig == Some("()I") => Some((false, array_list_size)),
        ("java/util/LinkedList", "isEmpty") | ("java/util/ArrayDeque", "isEmpty") if sig == Some("()Z") => Some((false, array_list_is_empty)),
        ("java/util/LinkedList", "get") if sig == Some("(I)Ljava/lang/Object;") => Some((false, array_list_get)),

        ("java/lang/Integer", "valueOf") if sig == Some("(I)Ljava/lang/Integer;") => Some((true, super::lang::primitives::integer_value_of)),
        ("java/lang/Integer", "compareTo") if sig == Some("(Ljava/lang/Integer;)I") => Some((false, super::lang::primitives::integer_compare_to)),
        ("java/lang/Integer", "intValue") if sig == Some("()I") => Some((false, super::lang::primitives::integer_int_value)),

        ("java/lang/Long", "valueOf") if sig == Some("(J)Ljava/lang/Long;") => Some((true, super::lang::primitives::long_value_of)),
        ("java/lang/Long", "longValue") if sig == Some("()J") => Some((false, super::lang::primitives::long_long_value)),

        ("java/lang/Boolean", "valueOf") if sig == Some("(Z)Ljava/lang/Boolean;") => Some((true, super::lang::primitives::boolean_value_of)),
        ("java/lang/Boolean", "booleanValue") if sig == Some("()Z") => Some((false, super::lang::primitives::wrapper_value)),

        ("java/lang/Byte", "valueOf") if sig == Some("(B)Ljava/lang/Byte;") => Some((true, super::lang::primitives::byte_value_of)),
        ("java/lang/Byte", "byteValue") if sig == Some("()B") => Some((false, super::lang::primitives::byte_byte_value)),

        ("java/lang/Short", "valueOf") if sig == Some("(S)Ljava/lang/Short;") => Some((true, super::lang::primitives::short_value_of)),
        ("java/lang/Short", "shortValue") if sig == Some("()S") => Some((false, super::lang::primitives::short_short_value)),

        ("java/lang/Character", "valueOf") if sig == Some("(C)Ljava/lang/Character;") => Some((true, super::lang::primitives::character_value_of)),
        ("java/lang/Character", "charValue") if sig == Some("()C") => Some((false, super::lang::primitives::character_char_value)),

        ("java/lang/Float", "valueOf") if sig == Some("(F)Ljava/lang/Float;") => Some((true, super::lang::primitives::float_value_of)),
        ("java/lang/Float", "floatValue") if sig == Some("()F") => Some((false, super::lang::primitives::wrapper_value)),

        ("java/lang/Double", "valueOf") if sig == Some("(D)Ljava/lang/Double;") => Some((true, super::lang::primitives::double_value_of)),
        ("java/lang/Double", "doubleValue") if sig == Some("()D") => Some((false, super::lang::primitives::long_long_value)),

        ("java/util/BitSet", "get") if sig == Some("(I)Z") => Some((false, bit_set_get)),

        ("java/util/Collections", "unmodifiableList") if sig == Some("(Ljava/util/List;)Ljava/util/List;") => Some((true, unmodifiable_list)),

        ("java/util/Collections$UnmodifiableList", "size") if sig == Some("()I") => Some((false, unmodifiable_list_size)),
        ("java/util/Collections$UnmodifiableList", "isEmpty") if sig == Some("()Z") => Some((false, unmodifiable_list_is_empty)),
        ("java/util/Collections$UnmodifiableList", "get") if sig == Some("(I)Ljava/lang/Object;") => Some((false, unmodifiable_list_get)),
        (c, "getClass") if sig == Some("()Ljava/lang/Class;") && !c.starts_with("java/util/stream/") && !c.starts_with("java/security/") && !c.starts_with("java/util/zip/") => Some((false, super::lang::object_get_class)),

        _ => None,
    };

    let (entry_is_static, func) = entry?;
    if is_static.is_some_and(|want_static| want_static != entry_is_static) {
        return None;
    }

    Some(func)
}

pub(crate) fn resolve_view_id(vm: &Vm, mut id: u32) -> u32 {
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

fn iterator_state(vm: &Vm, this_id: u32) -> Option<(Option<u32>, u32, u32)> {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Some(fields.iterator_state()),
        _ => None,
    }
}

pub(crate) fn iterator_has_next(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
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

pub(crate) fn iterator_next(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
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

    if cursor as usize >= vm.heap.coll_len(target_id).unwrap_or(0) {
        return Err("java.util.NoSuchElementException".to_string());
    }

    let val = vm.heap.coll_get(target_id, cursor as usize).unwrap_or(0);

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.set_iterator_cursor(cursor + 1, cursor);
    }

    Ok(Some(val as u64))
}

pub(crate) fn iterator_has_previous(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    let cursor = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.iterator_state().2,
        _ => return Ok(Some(0)),
    };

    Ok(Some(if cursor > 0 { 1 } else { 0 }))
}

pub(crate) fn iterator_previous(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    let (_, target_id, cursor) = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.iterator_state(),
        _ => return Err("java.util.NoSuchElementException".to_string()),
    };

    if cursor == 0 {
        return Err("java.util.NoSuchElementException".to_string());
    }

    let prev_idx = cursor - 1;

    if (prev_idx as usize) < vm.heap.coll_len(target_id).unwrap_or(0) {
        let val = vm.heap.coll_get(target_id, prev_idx as usize).unwrap_or(0);
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
            fields.set_iterator_cursor(prev_idx, prev_idx);
        }

        return Ok(Some(val as u64));
    }

    Err("java.util.NoSuchElementException".to_string())
}

pub(crate) fn iterator_previous_index(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let cursor = fields.iterator_state().2 as i32;

            Ok(Some((cursor - 1) as u32 as u64))
        }
        _ => Ok(Some((-1i32) as u32 as u64)),
    }
}

pub(crate) fn iterator_next_index(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.iterator_state().2 as u64)),
        _ => Ok(Some(0)),
    }
}

fn collection_iterator(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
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

fn bit_set_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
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

fn unmodifiable_list(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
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

fn unmodifiable_list_size(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let backing_id = resolve_view_id(vm, this_id);
    if backing_is_native_list(vm, backing_id) {
        return array_list_size(vm, args);
    }

    if backing_id == this_id {
        return Ok(Some(0));
    }

    Ok(Some(crate::interp::invoke_instance_method(vm, backing_id, "size", &[])?))
}

fn unmodifiable_list_is_empty(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if unmodifiable_list_size(vm, args)? == Some(0) { 1 } else { 0 }))
}

fn unmodifiable_list_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let backing_id = resolve_view_id(vm, this_id);
    if backing_is_native_list(vm, backing_id) {
        return array_list_get(vm, args);
    }

    if backing_id == this_id {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

    let idx = args.get(1).copied().unwrap_or(0);

    Ok(Some(crate::interp::invoke_instance_method(vm, backing_id, "get", &[idx])?))
}

fn array_list_size(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    if vm.heap.coll_is_set(this_id) {
        return Ok(Some(vm.set_size(this_id) as u64));
    }

    Ok(Some(vm.heap.coll_len(this_id).unwrap_or(0) as u64))
}

fn array_list_is_empty(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if array_list_size(vm, args)? == Some(0) { 1 } else { 0 }))
}

fn array_list_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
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

fn hash_map_size(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    Ok(Some(vm.map_size(this_id) as u64))
}

fn hash_map_is_empty(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if hash_map_size(vm, args)? == Some(0) { 1 } else { 0 }))
}

fn hash_map_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let key_id = args.get(1).copied().unwrap_or(0);

    Ok(Some(vm.map_get(this_id, key_id).unwrap_or(0) as u64))
}

fn hash_map_contains_key(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let key_id = args.get(1).copied().unwrap_or(0);

    Ok(Some(if vm.map_contains_key(this_id, key_id) { 1 } else { 0 }))
}

fn hash_set_size(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    Ok(Some(vm.set_size(this_id) as u64))
}

fn hash_set_is_empty(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if hash_set_size(vm, args)? == Some(0) { 1 } else { 0 }))
}

fn hash_set_contains(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let elem_id = args.get(1).copied().unwrap_or(0);

    Ok(Some(if vm.set_contains(this_id, elem_id) { 1 } else { 0 }))
}

pub(crate) fn is_unmodifiable_receiver(vm: &Vm, id: u32) -> bool {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("_unmodifiable").copied().unwrap_or(0) != 0,
        _ => false,
    }
}

fn map_get_raw(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let key_id = args.get(1).copied().unwrap_or(0);

    Ok(Some(vm.map_get(this_id, key_id).unwrap_or(0) as u64))
}

fn map_get_or_default(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let key_id = args.get(1).copied().unwrap_or(0);
    let default_val = args.get(2).copied().unwrap_or(0);

    Ok(Some(vm.map_get(this_id, key_id).unwrap_or(default_val) as u64))
}

fn map_put(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, MAP_RECEIVERS)?;
    if is_unmodifiable_receiver(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let key_id = args.get(1).copied().unwrap_or(0);
    let val_id = args.get(2).copied().unwrap_or(0);

    Ok(Some(vm.map_put(this_id, key_id, val_id).unwrap_or(0) as u64))
}

fn hash_set_add(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, SET_RECEIVERS)?;
    if is_unmodifiable_receiver(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let elem_id = args.get(1).copied().unwrap_or(0);
    Ok(Some(if vm.set_add(this_id, elem_id) { 1 } else { 0 }))
}

fn hash_set_remove(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, SET_RECEIVERS)?;
    if is_unmodifiable_receiver(vm, this_id) {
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

fn array_list_add(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, ARRAY_LIST_RECEIVERS)?;
    if is_unmodifiable_receiver(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    list_append(vm, this_id, args.get(1).copied().unwrap_or(0));
    Ok(Some(1))
}

fn list_add(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, DEQUE_RECEIVERS)?;
    list_append(vm, this_id, args.get(1).copied().unwrap_or(0));

    Ok(Some(1))
}

fn list_add_last(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, DEQUE_RECEIVERS)?;
    list_append(vm, this_id, args.get(1).copied().unwrap_or(0));

    Ok(None)
}

fn list_remove_last(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, DEQUE_RECEIVERS)?;
    if let Some(coll) = vm.heap.coll_mut(this_id) {
        return Ok(Some(coll.elems.pop().unwrap_or(0) as u64));
    }

    Ok(Some(0))
}

fn list_init(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, LIST_RECEIVERS)?;
    if is_unmodifiable_receiver(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if let Some(coll) = vm.heap.ensure_coll(this_id, crate::vm::CollKind::List) {
        coll.elems.clear();
    }

    Ok(None)
}

fn map_init(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, MAP_RECEIVERS)?;
    vm.ensure_map(this_id);

    Ok(None)
}

fn arrays_as_list(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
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

fn new_set_from_map(vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/HashSet;"),
        fields: InstanceFields::default(),
    });

    Ok(Some(id as u64))
}

fn entry_get_key(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.entry_parts().0 as u64)),
        _ => Ok(Some(0)),
    }
}

fn entry_get_value(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.value_field() as u64)),
        _ => Ok(Some(0)),
    }
}

fn map_remove(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, MAP_RECEIVERS)?;
    if is_unmodifiable_receiver(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let key_id = args.get(1).copied().unwrap_or(0);
    Ok(Some(vm.map_remove(this_id, key_id).unwrap_or(0) as u64))
}

fn noop_init(_vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    Ok(None)
}

fn empty_list(vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_LIST")))
}

fn empty_set(vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_SET")))
}

fn empty_map(vm: &mut Vm, _args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_MAP")))
}

fn bit_set_init(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, BIT_SET_RECEIVERS)?;
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        match fields.extra.get_mut("_words_len") { Some(v) => *v = 0, None => { fields.extra.insert("_words_len".to_string(), 0); } }
    }

    Ok(None)
}

fn list_clear(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, LIST_RECEIVERS)?;
    if is_unmodifiable_receiver(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.clear();
    }

    Ok(None)
}

fn list_remove_first(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, DEQUE_RECEIVERS)?;
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        if let Some(coll) = fields.coll.as_mut() {
            if !coll.elems.is_empty() {
                return Ok(Some(coll.elems.remove(0) as u64));
            }
        }
    }

    Ok(Some(0))
}

fn set_init(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, SET_RECEIVERS)?;
    if is_unmodifiable_receiver(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if let Some(coll) = vm.heap.ensure_coll(this_id, crate::vm::CollKind::List) {
        coll.elems.clear();
    }
    Ok(None)
}

fn objects_is_null(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if args.first().copied().unwrap_or(0) == 0 { 1 } else { 0 }))
}

fn objects_non_null(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    Ok(Some(if args.first().copied().unwrap_or(0) != 0 { 1 } else { 0 }))
}

pub(crate) fn objects_require_non_null(_vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let obj = args.first().copied().unwrap_or(0);
    if obj == 0 {
        return Err("java.lang.NullPointerException: ".to_string());
    }

    Ok(Some(obj as u64))
}

fn objects_equals(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0);
    let b = args.get(1).copied().unwrap_or(0);

    Ok(Some(if crate::native::common::objects_equal(vm, a, b) { 1 } else { 0 }))
}

fn objects_hash_code(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let obj = args.first().copied().unwrap_or(0);
    let h = if obj == 0 { 0 } else { crate::native::common::object_hash(vm, obj) };

    Ok(Some(h as u64))
}

fn atomic_reference_get(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let val = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.value_field(),
        _ => 0,
    };

    Ok(Some(val as u64))
}

fn atomic_reference_set(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, ATOMIC_REFERENCE_RECEIVERS)?;
    let val = args.get(1).copied().unwrap_or(0);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        match fields.get_mut("value") { Some(v) => *v = val, None => { fields.insert("value".to_string(), val); } }
    }

    Ok(None)
}

fn atomic_reference_get_and_set(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, ATOMIC_REFERENCE_RECEIVERS)?;
    let val = args.get(1).copied().unwrap_or(0);
    let mut old = 0;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        old = fields.value_field();
        match fields.get_mut("value") { Some(v) => *v = val, None => { fields.insert("value".to_string(), val); } }
    }

    Ok(Some(old as u64))
}

pub(crate) fn atomic_reference_compare_and_set(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver(vm, this_id, ATOMIC_REFERENCE_RECEIVERS)?;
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

pub(crate) fn arrays_hash_code(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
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

fn arrays_equals(vm: &mut Vm, args: &[u32]) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    let eq = crate::native::common::arrays_equal(vm, a_id, b_id);

    Ok(Some(if eq { 1 } else { 0 }))
}
