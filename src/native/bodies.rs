use super::call::NativeBodyFn;
use crate::vm::{DalvikObject, Vm};


pub(crate) const MAP_RECEIVERS: &[&str] = &["java/util/HashMap", "java/util/LinkedHashMap", "java/util/WeakHashMap", "java/util/Hashtable", "java/util/TreeMap", "java/util/IdentityHashMap", "java/util/concurrent/ConcurrentHashMap"];
pub(crate) const SET_RECEIVERS: &[&str] = &["java/util/HashSet", "java/util/LinkedHashSet", "java/util/TreeSet", "java/util/concurrent/ConcurrentSkipListSet"];
pub(crate) const LIST_RECEIVERS: &[&str] = &["java/util/ArrayList", "java/util/LinkedList", "java/util/ArrayDeque", "java/util/Vector", "java/util/Stack"];
pub(crate) const DEQUE_RECEIVERS: &[&str] = &["java/util/LinkedList", "java/util/ArrayDeque"];
pub(crate) const BUILDER_RECEIVERS: &[&str] = &["java/lang/StringBuilder", "java/lang/StringBuffer"];
pub(crate) const ATOMIC_REFERENCE_RECEIVERS: &[&str] = &["java/util/concurrent/atomic/AtomicReference"];
pub(crate) const ARRAY_LIST_RECEIVERS: &[&str] = &["java/util/ArrayList"];
pub(crate) const BIT_SET_RECEIVERS: &[&str] = &["java/util/BitSet"];

pub(crate) fn check_receiver(vm: &Vm, this_id: u32, classes: &[&str]) -> Result<(), String> {
    if this_id == 0 {
        return Ok(());
    }
    // Exact class match against the whole list first, so a receiver
    // later in the list does not pay a hierarchy check per earlier entry.
    let exact = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => classes.contains(&super::common::clean_class_name(class_name)),
        Some(DalvikObject::String(_)) => classes.contains(&"java/lang/String"),
        Some(DalvikObject::Class(_)) => classes.contains(&"java/lang/Class"),
        _ => false,
    };
    if exact || classes.iter().any(|class| super::receiver_matches_native_class(vm, class, this_id)) {
        return Ok(());
    }
    Err("java.lang.IncompatibleClassChangeError".to_string())
}

// Receiver check for extracted bodies: a receiver-exact proof bit in
// the call state skips the check entirely.
#[inline]
pub(crate) fn check_receiver_unless_exact(vm: &Vm, state: u64, this_id: u32, classes: &[&str]) -> Result<(), String> {
    if state >> 32 & 1 != 0 {
        return Ok(());
    }
    check_receiver(vm, this_id, classes)
}



pub fn registered_body(clean_class: &str, method_name: &str, sig: Option<&str>, is_static: Option<bool>) -> Option<NativeBodyFn> {
    // A missing signature is the internal native-to-native contract,
    // never guest dispatch. Util entries accept it only where the
    // identity has one body and no same-name overload the grouped
    // package arm disambiguates by signature or arity, so a sig-None
    // call reaches the same body a correctly signed call would.
    let entry: Option<(bool, NativeBodyFn)> = match (clean_class, method_name) {
        ("java/lang/Object", "<init>") if matches!(sig, None | Some("()V")) => Some((false, super::lang::object_init)),
        ("java/lang/Object", "getClass") if matches!(sig, None | Some("()Ljava/lang/Class;")) => Some((false, super::lang::object_get_class)),

        ("java/lang/System", "arraycopy") if matches!(sig, None | Some("(Ljava/lang/Object;ILjava/lang/Object;II)V")) => Some((true, super::lang::system_arraycopy)),

        ("java/lang/Enum", crate::vm::METHOD_COMPARE_TO) if sig == Some("(Ljava/lang/Enum;)I") => Some((false, super::lang::enum_compare_to)),
        ("java/lang/Enum", "ordinal") if sig == Some("()I") => Some((false, super::lang::enum_ordinal)),
        ("java/lang/Enum", "getDeclaringClass") if sig == Some("()Ljava/lang/Class;") => Some((false, super::lang::enum_declaring_class)),
        ("java/lang/Enum", "name") | ("java/lang/Enum", crate::vm::METHOD_TO_STRING) if sig == Some("()Ljava/lang/String;") => Some((false, super::lang::enum_name)),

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

        ("java/util/Objects", "isNull") if sig.is_none() || sig == Some("(Ljava/lang/Object;)Z") => Some((true, super::util::objects_is_null)),
        ("java/util/Objects", "nonNull") if sig.is_none() || sig == Some("(Ljava/lang/Object;)Z") => Some((true, super::util::objects_non_null)),
        ("java/util/Objects", "requireNonNull") if sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((true, super::util::objects_require_non_null)),
        ("java/util/Objects", crate::vm::METHOD_EQUALS) if sig.is_none() || sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Z") => Some((true, super::util::objects_equals)),
        ("java/util/Objects", crate::vm::METHOD_HASH_CODE) if sig.is_none() || sig == Some("(Ljava/lang/Object;)I") => Some((true, super::util::objects_hash_code)),

        ("java/lang/System", "identityHashCode") if sig == Some("(Ljava/lang/Object;)I") => Some((true, super::lang::system_identity_hash_code)),
        ("java/lang/System", "currentTimeMillis") if sig == Some("()J") => Some((true, super::lang::system_current_time_millis)),
        ("java/lang/System", "nanoTime") if sig == Some("()J") => Some((true, super::lang::system_nano_time)),

        ("java/util/Arrays", crate::vm::METHOD_EQUALS) if matches!(sig, None | Some("([Ljava/lang/Object;[Ljava/lang/Object;)Z") | Some("([Z[Z)Z") | Some("([B[B)Z") | Some("([C[C)Z") | Some("([S[S)Z") | Some("([I[I)Z") | Some("([J[J)Z") | Some("([F[F)Z") | Some("([D[D)Z")) => Some((true, super::util::arrays_equals)),
        ("java/util/Arrays", crate::vm::METHOD_HASH_CODE) if matches!(sig, None | Some("([Ljava/lang/Object;)I") | Some("([Z)I") | Some("([B)I") | Some("([C)I") | Some("([S)I") | Some("([I)I") | Some("([J)I") | Some("([F)I") | Some("([D)I")) => Some((true, super::util::arrays_hash_code)),

        ("java/util/concurrent/atomic/AtomicReference", crate::vm::METHOD_GET) if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::concurrent::atomic_reference_get)),
        ("java/util/concurrent/atomic/AtomicReference", "set") | ("java/util/concurrent/atomic/AtomicReference", "lazySet") if sig.is_none() || sig == Some("(Ljava/lang/Object;)V") => Some((false, super::util::concurrent::atomic_reference_set)),
        ("java/util/concurrent/atomic/AtomicReference", "getAndSet") if sig.is_none() || sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::concurrent::atomic_reference_get_and_set)),
        ("java/util/concurrent/atomic/AtomicReference", "compareAndSet") | ("java/util/concurrent/atomic/AtomicReference", "weakCompareAndSet") if sig.is_none() || sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Z") => Some((false, super::util::concurrent::atomic_reference_compare_and_set)),

        ("java/lang/String", "toCharArray") if matches!(sig, None | Some("()[C")) => Some((false, super::lang::string::string_to_char_array)),
        ("java/lang/Integer", "parseInt") if matches!(sig, Some("(Ljava/lang/String;)I") | Some("(Ljava/lang/String;I)I")) => Some((true, super::lang::primitives::integer_parse_int)),
        ("java/util/ResourceBundle", "getString") if sig.is_none() || sig == Some("(Ljava/lang/String;)Ljava/lang/String;") => Some((false, super::util::resource_bundle_get_object)),
        ("java/util/ResourceBundle", "getObject") if sig.is_none() || sig == Some("(Ljava/lang/String;)Ljava/lang/Object;") => Some((false, super::util::resource_bundle_get_object)),
        ("java/util/ResourceBundle$KeyEnumeration", "hasMoreElements") if sig.is_none() || sig == Some("()Z") => Some((false, super::util::key_enumeration_has_more)),
        ("java/util/ResourceBundle$KeyEnumeration", "nextElement") if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::key_enumeration_next)),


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
        ("java/lang/String", crate::vm::METHOD_COMPARE_TO) if sig == Some("(Ljava/lang/String;)I") => Some((false, super::lang::string::string_compare_to)),
        ("java/lang/String", "equalsIgnoreCase") if sig == Some("(Ljava/lang/String;)Z") => Some((false, super::lang::string::string_equals_ignore_case)),
        ("java/lang/String", crate::vm::METHOD_EQUALS) if matches!(sig, None | Some("(Ljava/lang/Object;)Z")) => Some((false, super::lang::string::string_equals)),
        ("java/lang/String", crate::vm::METHOD_IS_EMPTY) if matches!(sig, None | Some("()Z")) => Some((false, super::lang::string::string_is_empty)),
        ("java/lang/String", crate::vm::METHOD_HASH_CODE) if matches!(sig, None | Some("()I")) => Some((false, super::lang::string::string_hash_code)),
        ("java/lang/String", crate::vm::METHOD_TO_STRING) if matches!(sig, None | Some("()Ljava/lang/String;")) => Some((false, super::lang::string::string_to_string)),

        ("java/lang/Character", "charCount") if matches!(sig, None | Some("(I)I")) => Some((true, super::lang::primitives::character_char_count)),
        ("java/lang/Character", "isDigit") if matches!(sig, None | Some("(C)Z") | Some("(I)Z")) => Some((true, super::lang::primitives::character_is_digit)),
        ("java/lang/Character", "isWhitespace") if matches!(sig, None | Some("(C)Z") | Some("(I)Z")) => Some((true, super::lang::primitives::character_is_whitespace)),

        ("java/lang/StringBuilder", "length") | ("java/lang/StringBuffer", "length") if matches!(sig, None | Some("()I")) => Some((false, super::lang::string::string_builder_length)),
        ("java/lang/StringBuilder", crate::vm::METHOD_TO_STRING) | ("java/lang/StringBuffer", crate::vm::METHOD_TO_STRING) if matches!(sig, None | Some("()Ljava/lang/String;")) => Some((false, super::lang::string::string_builder_to_string)),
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

        ("java/util/ArrayList", crate::vm::METHOD_SIZE) if sig.is_none() || sig == Some("()I") => Some((false, super::util::array_list_size)),
        ("java/util/ArrayList", crate::vm::METHOD_IS_EMPTY) if sig.is_none() || sig == Some("()Z") => Some((false, super::util::array_list_is_empty)),
        ("java/util/ArrayList", crate::vm::METHOD_GET) if sig.is_none() || sig == Some("(I)Ljava/lang/Object;") => Some((false, super::util::array_list_get)),

        ("java/util/HashMap", crate::vm::METHOD_SIZE) | ("java/util/LinkedHashMap", crate::vm::METHOD_SIZE) | ("java/util/WeakHashMap", crate::vm::METHOD_SIZE) | ("java/util/Hashtable", crate::vm::METHOD_SIZE) | ("java/util/TreeMap", crate::vm::METHOD_SIZE) if sig.is_none() || sig == Some("()I") => Some((false, super::util::hash_map_size)),
        ("java/util/HashMap", crate::vm::METHOD_IS_EMPTY) | ("java/util/LinkedHashMap", crate::vm::METHOD_IS_EMPTY) | ("java/util/WeakHashMap", crate::vm::METHOD_IS_EMPTY) | ("java/util/Hashtable", crate::vm::METHOD_IS_EMPTY) | ("java/util/TreeMap", crate::vm::METHOD_IS_EMPTY) if sig.is_none() || sig == Some("()Z") => Some((false, super::util::hash_map_is_empty)),
        ("java/util/HashMap", crate::vm::METHOD_GET) | ("java/util/LinkedHashMap", crate::vm::METHOD_GET) | ("java/util/WeakHashMap", crate::vm::METHOD_GET) | ("java/util/Hashtable", crate::vm::METHOD_GET) | ("java/util/TreeMap", crate::vm::METHOD_GET) if sig.is_none() || sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::hash_map_get)),
        ("java/util/HashMap", "containsKey") | ("java/util/LinkedHashMap", "containsKey") | ("java/util/WeakHashMap", "containsKey") | ("java/util/Hashtable", "containsKey") | ("java/util/TreeMap", "containsKey") if sig.is_none() || sig == Some("(Ljava/lang/Object;)Z") => Some((false, super::util::hash_map_contains_key)),

        ("java/util/HashSet", crate::vm::METHOD_SIZE) | ("java/util/LinkedHashSet", crate::vm::METHOD_SIZE) | ("java/util/TreeSet", crate::vm::METHOD_SIZE) if sig.is_none() || sig == Some("()I") => Some((false, super::util::hash_set_size)),
        ("java/util/HashSet", crate::vm::METHOD_IS_EMPTY) | ("java/util/LinkedHashSet", crate::vm::METHOD_IS_EMPTY) | ("java/util/TreeSet", crate::vm::METHOD_IS_EMPTY) if sig.is_none() || sig == Some("()Z") => Some((false, super::util::hash_set_is_empty)),
        ("java/util/HashSet", "contains") | ("java/util/LinkedHashSet", "contains") | ("java/util/TreeSet", "contains") if sig.is_none() || sig == Some("(Ljava/lang/Object;)Z") => Some((false, super::util::hash_set_contains)),

        ("java/util/concurrent/ConcurrentHashMap", crate::vm::METHOD_GET) if sig.is_none() || sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::hash_map_get)),

        ("java/util/HashMap", "getOrDefault") | ("java/util/LinkedHashMap", "getOrDefault") | ("java/util/WeakHashMap", "getOrDefault") | ("java/util/TreeMap", "getOrDefault") | ("java/util/concurrent/ConcurrentHashMap", "getOrDefault") if sig.is_none() || sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::map_get_or_default)),
        ("java/util/HashMap", crate::vm::METHOD_PUT) | ("java/util/LinkedHashMap", crate::vm::METHOD_PUT) | ("java/util/WeakHashMap", crate::vm::METHOD_PUT) | ("java/util/Hashtable", crate::vm::METHOD_PUT) | ("java/util/TreeMap", crate::vm::METHOD_PUT) | ("java/util/concurrent/ConcurrentHashMap", crate::vm::METHOD_PUT) if sig.is_none() || sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::map_put)),

        ("java/util/HashSet", crate::vm::METHOD_ADD) if sig.is_none() || sig == Some("(Ljava/lang/Object;)Z") => Some((false, super::util::hash_set_add)),
        ("java/util/HashSet", crate::vm::METHOD_REMOVE) | ("java/util/LinkedHashSet", crate::vm::METHOD_REMOVE) | ("java/util/TreeSet", crate::vm::METHOD_REMOVE) if sig.is_none() || sig == Some("(Ljava/lang/Object;)Z") => Some((false, super::util::hash_set_remove)),

        ("java/util/ArrayList", crate::vm::METHOD_ADD) if sig == Some("(Ljava/lang/Object;)Z") => Some((false, super::util::array_list_add)),

        ("java/util/LinkedList", crate::vm::METHOD_ADD) | ("java/util/ArrayDeque", crate::vm::METHOD_ADD) if sig == Some("(Ljava/lang/Object;)Z") => Some((false, super::util::list_add)),
        ("java/util/LinkedList", "addLast") | ("java/util/ArrayDeque", "addLast") if sig.is_none() || sig == Some("(Ljava/lang/Object;)V") => Some((false, super::util::list_add_last)),
        ("java/util/LinkedList", "removeLast") | ("java/util/ArrayDeque", "removeLast") if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::list_remove_last)),

        ("java/util/ArrayList", "<init>") | ("java/util/LinkedList", "<init>") if matches!(sig, Some("()V") | Some("(I)V")) => Some((false, super::util::list_init)),

        ("java/util/IdentityHashMap", "<init>") | ("java/util/HashMap", "<init>") | ("java/util/LinkedHashMap", "<init>") | ("java/util/WeakHashMap", "<init>") | ("java/util/Hashtable", "<init>") | ("java/util/concurrent/ConcurrentHashMap", "<init>") if matches!(sig, Some("()V") | Some("(I)V") | Some("(IF)V")) => Some((false, super::util::map_init)),

        ("java/util/Arrays", "copyOf") if matches!(sig, None | Some("([Ljava/lang/Object;I)[Ljava/lang/Object;") | Some("([ZI)[Z") | Some("([BI)[B") | Some("([CI)[C") | Some("([SI)[S") | Some("([II)[I") | Some("([JI)[J") | Some("([FI)[F") | Some("([DI)[D")) => Some((true, super::util::arrays_copy_of)),
        ("java/util/Arrays", "asList") if sig.is_none() || sig == Some("([Ljava/lang/Object;)Ljava/util/List;") => Some((true, super::util::arrays_as_list)),

        ("java/util/Collections", "newSetFromMap") if sig.is_none() || sig == Some("(Ljava/util/Map;)Ljava/util/Set;") => Some((true, super::util::new_set_from_map)),

        ("java/lang/Object", crate::vm::METHOD_EQUALS) if matches!(sig, None | Some("(Ljava/lang/Object;)Z")) => Some((false, super::lang::object_equals)),

        ("java/lang/Boolean", crate::vm::METHOD_EQUALS) | ("java/lang/Byte", crate::vm::METHOD_EQUALS) | ("java/lang/Character", crate::vm::METHOD_EQUALS) | ("java/lang/Short", crate::vm::METHOD_EQUALS) | ("java/lang/Integer", crate::vm::METHOD_EQUALS) | ("java/lang/Long", crate::vm::METHOD_EQUALS) | ("java/lang/Float", crate::vm::METHOD_EQUALS) | ("java/lang/Double", crate::vm::METHOD_EQUALS) if matches!(sig, None | Some("(Ljava/lang/Object;)Z")) => Some((false, super::lang::primitives::wrapper_equals)),

        ("java/lang/Object", crate::vm::METHOD_HASH_CODE) | ("java/lang/Class", crate::vm::METHOD_HASH_CODE) if matches!(sig, None | Some("()I")) => Some((false, super::lang::object_hash_code)),

        ("java/lang/Boolean", crate::vm::METHOD_HASH_CODE) | ("java/lang/Byte", crate::vm::METHOD_HASH_CODE) | ("java/lang/Character", crate::vm::METHOD_HASH_CODE) | ("java/lang/Short", crate::vm::METHOD_HASH_CODE) | ("java/lang/Integer", crate::vm::METHOD_HASH_CODE) | ("java/lang/Long", crate::vm::METHOD_HASH_CODE) | ("java/lang/Float", crate::vm::METHOD_HASH_CODE) | ("java/lang/Double", crate::vm::METHOD_HASH_CODE) if matches!(sig, None | Some("()I")) => Some((false, super::lang::primitives::wrapper_hash_code)),

        ("java/util/AbstractMap$SimpleEntry", "getKey") | ("java/util/AbstractMap$SimpleImmutableEntry", "getKey") if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::entry_get_key)),
        ("java/util/AbstractMap$SimpleEntry", "getValue") | ("java/util/AbstractMap$SimpleImmutableEntry", "getValue") if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::entry_get_value)),

        ("java/util/ArrayDeque", "<init>") if matches!(sig, Some("()V") | Some("(I)V")) => Some((false, super::util::list_init)),

        ("java/util/IdentityHashMap", crate::vm::METHOD_GET) if sig.is_none() || sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::hash_map_get)),
        ("java/util/IdentityHashMap", crate::vm::METHOD_REMOVE) | ("java/util/HashMap", crate::vm::METHOD_REMOVE) | ("java/util/LinkedHashMap", crate::vm::METHOD_REMOVE) | ("java/util/WeakHashMap", crate::vm::METHOD_REMOVE) | ("java/util/Hashtable", crate::vm::METHOD_REMOVE) | ("java/util/TreeMap", crate::vm::METHOD_REMOVE) | ("java/util/concurrent/ConcurrentHashMap", crate::vm::METHOD_REMOVE) if sig.is_none() || sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::map_remove)),

        ("java/util/AbstractCollection", "<init>") | ("java/util/AbstractMap", "<init>") | ("java/util/AbstractList", "<init>") | ("java/util/AbstractSet", "<init>") if sig == Some("()V") => Some((false, super::util::noop_init)),

        ("java/util/Collections", "emptyList") if sig.is_none() || sig == Some("()Ljava/util/List;") => Some((true, super::util::empty_list)),
        ("java/util/Collections", "emptySet") if sig.is_none() || sig == Some("()Ljava/util/Set;") => Some((true, super::util::empty_set)),
        ("java/util/Collections", "emptyMap") if sig.is_none() || sig == Some("()Ljava/util/Map;") => Some((true, super::util::empty_map)),

        ("java/util/BitSet", "<init>") if matches!(sig, Some("()V") | Some("(I)V")) => Some((false, super::util::bit_set_init)),

        ("java/util/LinkedHashSet", crate::vm::METHOD_ADD) if sig.is_none() || sig == Some("(Ljava/lang/Object;)Z") => Some((false, super::util::hash_set_add)),

        ("java/util/ArrayList", crate::vm::METHOD_CLEAR) | ("java/util/LinkedList", crate::vm::METHOD_CLEAR) | ("java/util/ArrayDeque", crate::vm::METHOD_CLEAR) if sig.is_none() || sig == Some("()V") => Some((false, super::util::list_clear)),

        ("java/util/ArrayDeque", "removeFirst") | ("java/util/LinkedList", "removeFirst") if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::list_remove_first)),

        ("java/util/LinkedHashSet", "<init>") | ("java/util/HashSet", "<init>") if matches!(sig, Some("()V") | Some("(I)V") | Some("(IF)V")) => Some((false, super::util::set_init)),

        ("java/util/Iterator", crate::vm::METHOD_HAS_NEXT) | ("java/util/ListIterator", crate::vm::METHOD_HAS_NEXT) if sig.is_none() || sig == Some("()Z") => Some((false, super::util::iterator_has_next)),
        ("java/util/Iterator", crate::vm::METHOD_NEXT) | ("java/util/ListIterator", crate::vm::METHOD_NEXT) if sig.is_none() || sig.is_some_and(|s| s.starts_with("()L")) => Some((false, super::util::iterator_next)),
        ("java/util/Iterator", "hasPrevious") | ("java/util/ListIterator", "hasPrevious") if sig.is_none() || sig == Some("()Z") => Some((false, super::util::iterator_has_previous)),
        ("java/util/Iterator", "previous") | ("java/util/ListIterator", "previous") if sig.is_none() || sig.is_some_and(|s| s.starts_with("()L")) => Some((false, super::util::iterator_previous)),
        ("java/util/Iterator", "previousIndex") | ("java/util/ListIterator", "previousIndex") if sig.is_none() || sig == Some("()I") => Some((false, super::util::iterator_previous_index)),
        ("java/util/Iterator", "nextIndex") | ("java/util/ListIterator", "nextIndex") if sig.is_none() || sig == Some("()I") => Some((false, super::util::iterator_next_index)),

        ("java/lang/Runnable", "run") if sig.is_none() || sig == Some("()V") => Some((false, super::util::concurrent::runnable_run)),
        ("java/lang/Iterable", crate::vm::METHOD_ITERATOR) | ("java/util/ArrayList", crate::vm::METHOD_ITERATOR) | ("java/util/LinkedList", crate::vm::METHOD_ITERATOR) | ("java/util/HashSet", crate::vm::METHOD_ITERATOR) | ("java/util/LinkedHashSet", crate::vm::METHOD_ITERATOR) | ("java/util/TreeSet", crate::vm::METHOD_ITERATOR) | ("java/util/Collections$UnmodifiableList", crate::vm::METHOD_ITERATOR) if sig.is_none() || sig == Some("()Ljava/util/Iterator;") => Some((false, super::util::collection_iterator)),

        ("java/util/IdentityHashMap", crate::vm::METHOD_PUT) if sig.is_none() || sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::map_put)),
        ("java/util/HashMap", "putIfAbsent") | ("java/util/LinkedHashMap", "putIfAbsent") | ("java/util/WeakHashMap", "putIfAbsent") | ("java/util/TreeMap", "putIfAbsent") | ("java/util/IdentityHashMap", "putIfAbsent") | ("java/util/concurrent/ConcurrentHashMap", "putIfAbsent") if sig.is_none() || sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::map_put_if_absent)),
        ("java/util/HashMap", "computeIfAbsent") | ("java/util/LinkedHashMap", "computeIfAbsent") | ("java/util/WeakHashMap", "computeIfAbsent") | ("java/util/TreeMap", "computeIfAbsent") | ("java/util/IdentityHashMap", "computeIfAbsent") | ("java/util/concurrent/ConcurrentHashMap", "computeIfAbsent") if sig.is_none() || sig == Some("(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;") => Some((false, super::util::map_compute_if_absent)),
        ("java/util/ArrayList", "listIterator") | ("java/util/LinkedList", "listIterator") if sig.is_none() || sig == Some("()Ljava/util/ListIterator;") || sig == Some("(I)Ljava/util/ListIterator;") => Some((false, super::util::collection_iterator)),

        ("java/util/LinkedList", crate::vm::METHOD_SIZE) | ("java/util/ArrayDeque", crate::vm::METHOD_SIZE) if sig.is_none() || sig == Some("()I") => Some((false, super::util::array_list_size)),
        ("java/util/LinkedList", crate::vm::METHOD_IS_EMPTY) | ("java/util/ArrayDeque", crate::vm::METHOD_IS_EMPTY) if sig.is_none() || sig == Some("()Z") => Some((false, super::util::array_list_is_empty)),
        ("java/util/LinkedList", crate::vm::METHOD_GET) if sig.is_none() || sig == Some("(I)Ljava/lang/Object;") => Some((false, super::util::array_list_get)),

        ("java/lang/Integer", crate::vm::METHOD_VALUE_OF) if sig == Some("(I)Ljava/lang/Integer;") => Some((true, super::lang::primitives::integer_value_of)),
        ("java/lang/Integer", crate::vm::METHOD_COMPARE_TO) if sig == Some("(Ljava/lang/Integer;)I") => Some((false, super::lang::primitives::integer_compare_to)),
        ("java/lang/Integer", "intValue") if sig == Some("()I") => Some((false, super::lang::primitives::integer_int_value)),

        ("java/lang/Long", crate::vm::METHOD_VALUE_OF) if sig == Some("(J)Ljava/lang/Long;") => Some((true, super::lang::primitives::long_value_of)),
        ("java/lang/Long", "longValue") if sig == Some("()J") => Some((false, super::lang::primitives::long_long_value)),

        ("java/lang/Boolean", crate::vm::METHOD_VALUE_OF) if sig == Some("(Z)Ljava/lang/Boolean;") => Some((true, super::lang::primitives::boolean_value_of)),
        ("java/lang/Boolean", "booleanValue") if sig == Some("()Z") => Some((false, super::lang::primitives::wrapper_value)),

        ("java/lang/Byte", crate::vm::METHOD_VALUE_OF) if sig == Some("(B)Ljava/lang/Byte;") => Some((true, super::lang::primitives::byte_value_of)),
        ("java/lang/Byte", "byteValue") if sig == Some("()B") => Some((false, super::lang::primitives::byte_byte_value)),

        ("java/lang/Short", crate::vm::METHOD_VALUE_OF) if sig == Some("(S)Ljava/lang/Short;") => Some((true, super::lang::primitives::short_value_of)),
        ("java/lang/Short", "shortValue") if sig == Some("()S") => Some((false, super::lang::primitives::short_short_value)),

        ("java/lang/Character", crate::vm::METHOD_VALUE_OF) if sig == Some("(C)Ljava/lang/Character;") => Some((true, super::lang::primitives::character_value_of)),
        ("java/lang/Character", "charValue") if sig == Some("()C") => Some((false, super::lang::primitives::character_char_value)),

        ("java/lang/Float", crate::vm::METHOD_VALUE_OF) if sig == Some("(F)Ljava/lang/Float;") => Some((true, super::lang::primitives::float_value_of)),
        ("java/lang/Float", "floatValue") if sig == Some("()F") => Some((false, super::lang::primitives::wrapper_value)),

        ("java/lang/Double", crate::vm::METHOD_VALUE_OF) if sig == Some("(D)Ljava/lang/Double;") => Some((true, super::lang::primitives::double_value_of)),
        ("java/lang/Double", "doubleValue") if sig == Some("()D") => Some((false, super::lang::primitives::long_long_value)),

        ("java/util/BitSet", crate::vm::METHOD_GET) if sig == Some("(I)Z") => Some((false, super::util::bit_set_get)),

        ("java/util/List", crate::vm::METHOD_FOR_EACH) | ("java/util/ArrayList", crate::vm::METHOD_FOR_EACH) | ("java/util/Set", crate::vm::METHOD_FOR_EACH) | ("java/util/Collection", crate::vm::METHOD_FOR_EACH) | ("java/util/AbstractCollection", crate::vm::METHOD_FOR_EACH) | ("java/util/AbstractList", crate::vm::METHOD_FOR_EACH) | ("java/util/AbstractSet", crate::vm::METHOD_FOR_EACH) | ("java/lang/Iterable", crate::vm::METHOD_FOR_EACH) | ("java/util/ArrayDeque", crate::vm::METHOD_FOR_EACH) | ("java/util/LinkedList", crate::vm::METHOD_FOR_EACH) | ("java/util/Deque", crate::vm::METHOD_FOR_EACH) | ("java/util/Queue", crate::vm::METHOD_FOR_EACH) if sig.is_none() || sig == Some("(Ljava/util/function/Consumer;)V") => Some((false, super::util::collection_for_each)),
        ("java/util/List", "sort") | ("java/util/ArrayList", "sort") | ("java/util/AbstractList", "sort") | ("java/util/LinkedList", "sort") | ("java/util/Vector", "sort") if sig.is_none() || sig == Some("(Ljava/util/Comparator;)V") => Some((false, super::util::list_sort)),
        ("java/util/function/Function$AndThen", "apply") if sig.is_none() || sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::function_and_then_apply)),
        ("java/util/function/Function$Identity", "apply") if sig.is_none() || sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::function_identity_apply)),

        ("java/util/Collections", "unmodifiableList") if sig.is_none() || sig == Some("(Ljava/util/List;)Ljava/util/List;") => Some((true, super::util::unmodifiable_list)),

        ("java/util/Collections$UnmodifiableList", crate::vm::METHOD_SIZE) if sig.is_none() || sig == Some("()I") => Some((false, super::util::unmodifiable_list_size)),
        ("java/util/Collections$UnmodifiableList", crate::vm::METHOD_IS_EMPTY) if sig.is_none() || sig == Some("()Z") => Some((false, super::util::unmodifiable_list_is_empty)),
        ("java/util/Collections$UnmodifiableList", crate::vm::METHOD_GET) if sig.is_none() || sig == Some("(I)Ljava/lang/Object;") => Some((false, super::util::unmodifiable_list_get)),
        ("java/lang/Double", "isNaN") if sig == Some("(D)Z") => Some((true, super::lang::primitives::double_is_nan)),
        ("java/lang/Double", "isInfinite") if sig == Some("(D)Z") => Some((true, super::lang::primitives::double_is_infinite)),
        ("java/lang/Float", "isNaN") if sig == Some("(F)Z") => Some((true, super::lang::primitives::float_is_nan)),
        ("java/lang/Float", "isInfinite") if sig == Some("(F)Z") => Some((true, super::lang::primitives::float_is_infinite)),
        ("java/lang/Integer", "rotateLeft") if sig == Some("(II)I") => Some((true, super::lang::primitives::integer_rotate_left)),
        ("java/lang/Integer", "rotateRight") if sig == Some("(II)I") => Some((true, super::lang::primitives::integer_rotate_right)),
        ("java/lang/Long", "rotateLeft") if sig == Some("(JI)J") => Some((true, super::lang::primitives::long_rotate_left)),
        ("java/lang/Long", "rotateRight") if sig == Some("(JI)J") => Some((true, super::lang::primitives::long_rotate_right)),
        ("java/lang/Integer", "compare") if sig == Some("(II)I") => Some((true, super::lang::primitives::integer_compare)),
        ("java/lang/Long", "compare") if sig == Some("(JJ)I") => Some((true, super::lang::primitives::long_compare)),
        ("java/lang/Boolean", "compare") if sig == Some("(ZZ)I") => Some((true, super::lang::primitives::boolean_compare)),
        ("java/lang/Character", "compare") if sig == Some("(CC)I") => Some((true, super::lang::primitives::character_compare)),
        ("java/lang/Float", "compare") if sig == Some("(FF)I") => Some((true, super::lang::primitives::float_compare_static)),
        ("java/lang/Double", "compare") if sig == Some("(DD)I") => Some((true, super::lang::primitives::double_compare_static)),

        ("java/lang/String", "substring") if matches!(sig, Some("(I)Ljava/lang/String;") | Some("(II)Ljava/lang/String;")) => Some((false, super::lang::string::string_substring)),

        ("java/util/BitSet", "set") if matches!(sig, Some("(I)V") | Some("(IZ)V")) => Some((false, super::util::bit_set_set)),
        ("java/util/BitSet", "set") if sig == Some("(II)V") => Some((false, super::util::bit_set_set_range)),

        ("java/util/Collection", crate::vm::METHOD_SIZE) | ("java/util/Set", crate::vm::METHOD_SIZE) | ("java/util/List", crate::vm::METHOD_SIZE) | ("java/util/Map", crate::vm::METHOD_SIZE) | ("java/util/Queue", crate::vm::METHOD_SIZE) | ("java/util/Deque", crate::vm::METHOD_SIZE) if sig.is_none() || sig == Some("()I") => Some((false, super::util::collection_size)),
        ("java/util/Collection", crate::vm::METHOD_IS_EMPTY) | ("java/util/Set", crate::vm::METHOD_IS_EMPTY) | ("java/util/List", crate::vm::METHOD_IS_EMPTY) | ("java/util/Map", crate::vm::METHOD_IS_EMPTY) | ("java/util/Queue", crate::vm::METHOD_IS_EMPTY) | ("java/util/Deque", crate::vm::METHOD_IS_EMPTY) if sig.is_none() || sig == Some("()Z") => Some((false, super::util::collection_is_empty)),

        ("java/util/ArrayDeque", "poll") | ("java/util/ArrayDeque", "pollFirst") | ("java/util/LinkedList", "poll") | ("java/util/LinkedList", "pollFirst") if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::deque_poll_first)),
        ("java/util/ArrayDeque", "pollLast") | ("java/util/LinkedList", "pollLast") if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::deque_poll_last)),
        ("java/util/ArrayDeque", "peek") | ("java/util/ArrayDeque", "peekFirst") | ("java/util/LinkedList", "peek") | ("java/util/LinkedList", "peekFirst") if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::deque_peek_first)),
        ("java/util/ArrayDeque", "peekLast") | ("java/util/LinkedList", "peekLast") if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::deque_peek_last)),

        ("java/util/TreeSet", crate::vm::METHOD_ADD) | ("java/util/concurrent/ConcurrentSkipListSet", crate::vm::METHOD_ADD) if sig.is_none() || sig == Some("(Ljava/lang/Object;)Z") => Some((false, super::util::hash_set_add)),
        ("java/util/IdentityHashMap", "getOrDefault") if sig.is_none() || sig == Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;") => Some((false, super::util::map_get_or_default)),

        ("java/nio/Buffer", "remaining") | ("java/nio/ByteBuffer", "remaining") | ("java/nio/ShortBuffer", "remaining") | ("java/nio/IntBuffer", "remaining") if sig == Some("()I") => Some((false, super::nio::buffer_remaining)),
        ("java/nio/Buffer", "hasRemaining") | ("java/nio/ByteBuffer", "hasRemaining") | ("java/nio/ShortBuffer", "hasRemaining") | ("java/nio/IntBuffer", "hasRemaining") if sig == Some("()Z") => Some((false, super::nio::buffer_has_remaining)),
        ("java/nio/Buffer", "capacity") | ("java/nio/ByteBuffer", "capacity") | ("java/nio/ShortBuffer", "capacity") | ("java/nio/IntBuffer", "capacity") if sig == Some("()I") => Some((false, super::nio::buffer_capacity)),
        ("java/nio/Buffer", "position") | ("java/nio/ByteBuffer", "position") | ("java/nio/ShortBuffer", "position") | ("java/nio/IntBuffer", "position") if sig == Some("()I") => Some((false, super::nio::buffer_position)),
        ("java/nio/Buffer", "limit") | ("java/nio/ByteBuffer", "limit") | ("java/nio/ShortBuffer", "limit") | ("java/nio/IntBuffer", "limit") if sig == Some("()I") => Some((false, super::nio::buffer_limit)),

        ("java/nio/ByteBuffer", crate::vm::METHOD_PUT) if sig == Some("(B)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_byte)),
        ("java/nio/ByteBuffer", crate::vm::METHOD_PUT) if sig == Some("(IB)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_byte_absolute)),
        ("java/nio/ByteBuffer", "putShort") if sig == Some("(S)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<2, false>)),
        ("java/nio/ByteBuffer", "putShort") if sig == Some("(IS)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<2, true>)),
        ("java/nio/ByteBuffer", "putInt") if sig == Some("(I)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<4, false>)),
        ("java/nio/ByteBuffer", "putInt") if sig == Some("(II)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<4, true>)),
        ("java/nio/ByteBuffer", "putLong") if sig == Some("(J)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<8, false>)),
        ("java/nio/ByteBuffer", "putLong") if sig == Some("(IJ)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<8, true>)),
        ("java/nio/ByteBuffer", "putChar") if sig == Some("(C)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<2, false>)),
        ("java/nio/ByteBuffer", "putChar") if sig == Some("(IC)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<2, true>)),
        ("java/nio/ByteBuffer", "putFloat") if sig == Some("(F)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<4, false>)),
        ("java/nio/ByteBuffer", "putFloat") if sig == Some("(IF)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<4, true>)),
        ("java/nio/ByteBuffer", "putDouble") if sig == Some("(D)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<8, false>)),
        ("java/nio/ByteBuffer", "putDouble") if sig == Some("(ID)Ljava/nio/ByteBuffer;") => Some((false, super::nio::byte_buffer_put_width::<8, true>)),
        ("java/nio/ShortBuffer", crate::vm::METHOD_PUT) if sig == Some("(S)Ljava/nio/ShortBuffer;") => Some((false, super::nio::short_buffer_put)),
        ("java/nio/ShortBuffer", crate::vm::METHOD_PUT) if sig == Some("(IS)Ljava/nio/ShortBuffer;") => Some((false, super::nio::short_buffer_put_absolute)),
        ("java/lang/Integer", "numberOfLeadingZeros") if sig == Some("(I)I") => Some((true, super::lang::primitives::integer_number_of_leading_zeros)),
        ("java/lang/Integer", "numberOfTrailingZeros") if sig == Some("(I)I") => Some((true, super::lang::primitives::integer_number_of_trailing_zeros)),
        ("java/lang/Integer", "bitCount") if sig == Some("(I)I") => Some((true, super::lang::primitives::integer_bit_count)),
        ("java/lang/Integer", "highestOneBit") if sig == Some("(I)I") => Some((true, super::lang::primitives::integer_highest_one_bit)),
        ("java/util/IdentityHashMap", "containsKey") | ("java/util/concurrent/ConcurrentHashMap", "containsKey") if sig.is_none() || sig == Some("(Ljava/lang/Object;)Z") => Some((false, super::util::hash_map_contains_key)),
        ("java/util/LinkedList", "getFirst") | ("java/util/ArrayDeque", "getFirst") if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::deque_peek_first)),
        ("java/util/LinkedList", "getLast") | ("java/util/ArrayDeque", "getLast") if sig.is_none() || sig == Some("()Ljava/lang/Object;") => Some((false, super::util::deque_peek_last)),
        ("java/util/LinkedList", crate::vm::METHOD_REMOVE) if sig == Some("()Ljava/lang/Object;") => Some((false, super::util::list_remove_first)),
        ("java/util/TreeSet", "<init>") | ("java/util/concurrent/ConcurrentSkipListSet", "<init>") if sig == Some("()V") => Some((false, super::util::set_init)),
        ("java/util/EnumSet", crate::vm::METHOD_SIZE) | ("java/util/concurrent/ConcurrentSkipListSet", crate::vm::METHOD_SIZE) if sig.is_none() || sig == Some("()I") => Some((false, super::util::collection_size)),
        ("java/util/EnumSet", crate::vm::METHOD_IS_EMPTY) | ("java/util/concurrent/ConcurrentSkipListSet", crate::vm::METHOD_IS_EMPTY) if sig.is_none() || sig == Some("()Z") => Some((false, super::util::collection_is_empty)),

        (c, "getClass") if sig == Some("()Ljava/lang/Class;") && !c.starts_with("java/util/stream/") && !c.starts_with("java/security/") && !c.starts_with("java/util/zip/") => Some((false, super::lang::object_get_class)),

        _ => None,
    };

    let (entry_is_static, func) = entry?;
    if is_static.is_some_and(|want_static| want_static != entry_is_static) {
        return None;
    }

    Some(func)
}

#[inline(always)]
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

#[inline(always)]
pub(crate) fn is_unmodifiable_receiver(vm: &Vm, id: u32) -> bool {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.view_unmodifiable(),
        _ => false,
    }
}
