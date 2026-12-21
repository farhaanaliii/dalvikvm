pub mod base64;
pub mod concurrent;
pub mod zip;

use crate::interp::{invoke_instance_method, invoke_instance_method_sig};
use crate::native::invoke_native;
use super::bodies::{check_receiver, is_unmodifiable_receiver, resolve_view_id, ARRAY_LIST_RECEIVERS, BIT_SET_RECEIVERS, DEQUE_RECEIVERS, LIST_RECEIVERS, MAP_RECEIVERS, SET_RECEIVERS};
use crate::vm::{ArrayData, CollState, DalvikObject, InstanceFields, NativeResource, Vm};
use super::common::{coll_equals, coll_hash, get_file_path, object_hash, objects_equal};
use super::call::NativeCall;
use crate::native::common::clean_class_name;

// The map family for the shared isEmpty/clear implementations. One
// list drives both methods; the per-method match-arm copies had
// already drifted (clear omitted AbstractMap, so that receiver fell
// through to the unimplemented fallback).
const MAP_CLASSES: &[&str] = &[
    "java/security/Provider",
    "java/util/Properties",
    "java/util/Hashtable",
    "java/util/Map",
    "java/util/AbstractMap",
    "java/util/SortedMap",
    "java/util/NavigableMap",
    "java/util/HashMap",
    "java/util/LinkedHashMap",
    "java/util/TreeMap",
    "java/util/concurrent/ConcurrentSkipListMap",
    "java/util/EnumMap",
    "java/util/IdentityHashMap",
    "java/util/WeakHashMap",
    "java/util/concurrent/ConcurrentHashMap",
    "java/util/jar/Attributes",
];

fn map_is_empty(ctx: &mut NativeCall) -> Result<Option<u64>, String> {
    let this_id = ctx.this();
    if is_dex_map_receiver(ctx.vm, this_id) {
        let entry_set = invoke_instance_method(ctx.vm, this_id, "entrySet", &[])? as u32;
        if entry_set == 0 {
            return Ok(Some(1));
        }

        let iterator = invoke_instance_method(ctx.vm, entry_set, crate::vm::METHOD_ITERATOR, &[])? as u32;
        if iterator == 0 {
            return Ok(Some(1));
        }

        let has_next = invoke_instance_method(ctx.vm, iterator, crate::vm::METHOD_HAS_NEXT, &[])?;
        return Ok(Some(if has_next == 0 { 1 } else { 0 }));
    }

    Ok(Some(if ctx.vm.map_size(this_id) == 0 { 1 } else { 0 }))
}

fn map_clear(ctx: &mut NativeCall) -> Result<Option<u64>, String> {
    let this_id = ctx.this();
    if is_empty_collection(ctx.vm, ctx.raw_this()) {
        return Ok(None);
    }

    if let Some(e) = check_modifiable(ctx) {
        return Err(e);
    }

    ctx.vm.map_clear(this_id);
    Ok(None)
}

fn properties_unescape(chars: &[char]) -> Result<String, String> {
    let mut out = String::with_capacity(chars.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c != '\\' {
            out.push(c);
            continue;
        }

        if i >= chars.len() {
            break;
        }

        let e = chars[i];
        i += 1;
        match e {
            't' => out.push('\t'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            'f' => out.push('\u{c}'),

            'u' => {
                while i < chars.len() && chars[i] == 'u' {
                    i += 1;
                }

                if i + 4 > chars.len() {
                    return Err("java.lang.IllegalArgumentException: Malformed \\uxxxx encoding.".to_string());
                }

                let hex: String = chars[i..i + 4].iter().collect();
                let code = u32::from_str_radix(&hex, 16).map_err(|_| "java.lang.IllegalArgumentException: Malformed \\uxxxx encoding.".to_string())?;
                i += 4;
                out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            }

            _ => out.push(e),
        }
    }

    Ok(out)
}

fn parse_properties_line(line: &str) -> Result<(String, String), String> {
    let chars: Vec<char> = line.chars().collect();
    let limit = chars.len();
    let mut key_len = limit;
    let mut value_start = limit;
    let mut has_sep = false;
    let mut preceding_backslash = false;
    let mut i = 0;

    while i < limit {
        let c = chars[i];
        if (c == '=' || c == ':') && !preceding_backslash {
            key_len = i;
            value_start = i + 1;
            has_sep = true;
            break;
        }

        if (c == ' ' || c == '\t' || c == '\u{c}') && !preceding_backslash {
            key_len = i;
            value_start = i + 1;
            break;
        }

        if c == '\\' {
            preceding_backslash = !preceding_backslash;
        } else {
            preceding_backslash = false;
        }

        i += 1;
        if i == limit {
            key_len = limit;
            value_start = limit;
        }
    }

    while value_start < limit {
        let c = chars[value_start];
        if c != ' ' && c != '\t' && c != '\u{c}' {
            if !has_sep && (c == '=' || c == ':') {
                value_start += 1;
                has_sep = true;
                continue;
            }

            break;
        }

        value_start += 1;
    }

    let mut start = 0;
    while start < key_len && (chars[start] == ' ' || chars[start] == '\t' || chars[start] == '\u{c}') {
        start += 1;
    }

    let key = properties_unescape(&chars[start..key_len])?;
    let value = properties_unescape(&chars[value_start..limit])?;
    Ok((key, value))
}

// Cold path with two call sites in the giant util invoke match.
// Inlining it back into that match bloats the hot function and
// measurably slows unrelated util calls, so keep it out of line.
#[inline(never)]
fn parse_bundle_properties(vm: &mut Vm, text: &str, prop_fields: &mut crate::hash::InternalMap<String, u32>) {
    let mut full_line = String::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            continue;
        }
        let clean_trimmed = if let Some(stripped) = trimmed.strip_prefix('\\') { stripped.trim_start() } else { trimmed };
        if let Some(rest) = clean_trimmed.strip_suffix('\\') {
            full_line.push_str(rest.trim_end());
            full_line.push('\n');
            continue;
        }
        full_line.push_str(clean_trimmed);
        if let Some((k, v)) = full_line.split_once('=') {
            let v_unescaped = v.trim().replace("\\n", "\n").replace("\\t", "\t");
            let v_id = vm.heap.alloc_string(&v_unescaped);
            prop_fields.insert(k.trim().to_string(), v_id);
        }
        full_line.clear();
    }
}

fn compare_objects(vm: &mut Vm, comp_id: u32, a: u32, b: u32) -> std::cmp::Ordering {
    if a == b {
        return std::cmp::Ordering::Equal;
    }

    if comp_id != 0 {
        if let Ok(res) = invoke_instance_method(vm, comp_id, "compare", &[a, b]) {
            let res = res as i32;
            return res.cmp(&0);
        }
    } else {
        if let (Some(sa), Some(sb)) = (vm.heap.get_string(a), vm.heap.get_string(b)) {
            return sa.cmp(sb);
        }

        if let Ok(res) = invoke_instance_method(vm, a, crate::vm::METHOD_COMPARE_TO, &[b]) {
            let res = res as i32;
            return res.cmp(&0);
        }
    }

    a.cmp(&b)
}

fn merge_sort_objects(vm: &mut Vm, comp_id: u32, arr: &mut [u32]) {
    let len = arr.len();
    if len <= 1 {
        return;
    }

    let mid = len / 2;
    merge_sort_objects(vm, comp_id, &mut arr[..mid]);
    merge_sort_objects(vm, comp_id, &mut arr[mid..]);

    let mut merged = Vec::with_capacity(len);
    let mut i = 0;
    let mut j = mid;

    while i < mid && j < len {
        if compare_objects(vm, comp_id, arr[i], arr[j]) == std::cmp::Ordering::Greater {
            merged.push(arr[j]);
            j += 1;
        } else {
            merged.push(arr[i]);
            i += 1;
        }
    }

    merged.extend_from_slice(&arr[i..mid]);
    merged.extend_from_slice(&arr[j..len]);
    arr.copy_from_slice(&merged);
}

fn is_dex_list_receiver(vm: &Vm, list_id: u32) -> bool {
    let class_name = match vm.heap.get(list_id) {
        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
        _ => return false,
    };
    let descriptor = if class_name.starts_with('L') && class_name.ends_with(';') {
        std::borrow::Cow::Borrowed(class_name)
    } else {
        std::borrow::Cow::Owned(format!("L{};", class_name.replace('.', "/")))
    };
    if let Ok(cache) = vm.dex_receiver_cache.try_borrow() {
        if let Some(&hit) = cache.get(&(class_name, "\0listSort")) {
            return hit;
        }
    }
    let hit = vm.dex_files.iter().any(|dex| dex.find_class(descriptor.as_ref()).is_some())
        && matches!(vm.find_method(class_name, crate::vm::METHOD_GET, Some("(I)Ljava/lang/Object;")), Some((_, method, _)) if method.code.is_some())
        && matches!(vm.find_method(class_name, "set", Some("(ILjava/lang/Object;)Ljava/lang/Object;")), Some((_, method, _)) if method.code.is_some());
    if let Ok(mut cache) = vm.dex_receiver_cache.try_borrow_mut() {
        cache.insert((class_name, "\0listSort"), hit);
    }
    hit
}

fn sort_list(vm: &mut Vm, list_id: u32, comp_id: u32) -> Result<(), String> {
    // A dex-defined list (for example a primitive-specialized list
    // backed by an int array) keeps its elements outside the native
    // collection state, so sorting the native state would silently
    // sort nothing and leave the guest order untouched. Sort through
    // the receiver's own get/set, exactly like the List.sort default
    // method does through its list iterator.
    if is_dex_list_receiver(vm, list_id) {
        let size = invoke_instance_method_sig(vm, list_id, crate::vm::METHOD_SIZE, &[], Some("()I"))? as u32;
        let mut items = Vec::with_capacity(size as usize);
        for i in 0..size {
            items.push(invoke_instance_method_sig(vm, list_id, crate::vm::METHOD_GET, &[i], Some("(I)Ljava/lang/Object;"))? as u32);
        }
        merge_sort_objects(vm, comp_id, &mut items);
        for (i, &item) in items.iter().enumerate() {
            invoke_instance_method_sig(vm, list_id, "set", &[i as u32, item], Some("(ILjava/lang/Object;)Ljava/lang/Object;"))?;
        }
        return Ok(());
    }

    if vm.heap.coll_is_set(list_id) {
        let mut entries = vm.heap.coll_elems(list_id).unwrap_or_default();
        merge_sort_objects(vm, comp_id, &mut entries);
        vm.set_clear(list_id);
        vm.set_extend_exact(list_id, &entries);
        return Ok(());
    }

    let mut items = vm.heap.coll_elems(list_id).unwrap_or_default();
    merge_sort_objects(vm, comp_id, &mut items);
    vm.heap.coll_replace(list_id, &items);
    Ok(())
}

fn iterator_for_each(vm: &mut Vm, iter_id: u32, consumer_id: u32) -> Result<(), String> {
    vm.pin_root(iter_id);
    vm.pin_root(consumer_id);
    let result = (|| {
        loop {
            let has_next = invoke_instance_method(vm, iter_id, crate::vm::METHOD_HAS_NEXT, &[])?;
            if has_next == 0 {
                break;
            }
            let item = invoke_instance_method(vm, iter_id, crate::vm::METHOD_NEXT, &[])? as u32;
            vm.pin_root(item);
            let accepted = invoke_instance_method(vm, consumer_id, crate::vm::METHOD_ACCEPT, &[item]);
            vm.unpin_root(item);
            accepted?;
        }
        Ok(())
    })();
    vm.unpin_root(consumer_id);
    vm.unpin_root(iter_id);
    result
}

fn collection_elements(vm: &Vm, coll_id: u32) -> Vec<u32> {
    let coll_id = resolve_view(vm, coll_id);
    vm.heap.coll_elems(coll_id).unwrap_or_default()
}

fn map_entries(vm: &Vm, map_id: u32) -> Vec<(u32, u32)> {
    vm.heap.map_entries(resolve_view(vm, map_id))
}

fn is_dex_map_receiver(vm: &Vm, map_id: u32) -> bool {
    let class_name = match vm.heap.get(map_id) {
        Some(DalvikObject::Instance { class_name, fields, .. }) => {
            // Native-backed state is authoritative; only a receiver
            // without it can be a dex map implementation.
            if fields.coll.is_some() {
                return false;
            }
            *class_name
        }
        _ => return false,
    };

    // Delegation reads entries through the receiver's own entrySet,
    // so it is only sound when entrySet itself resolves to dex code.
    // A native-backed receiver (a native map, a jar Attributes, or a
    // dex subclass of HashMap inheriting the native entrySet) must
    // use its native collection state instead: delegating entrySet
    // to it re-enters the native entrySet arm and recurses forever.
    // The class-name prefix cannot decide this, because a malformed
    // bare name like "java/util/jar/Attributes" fails every prefix
    // test while still being a native receiver.
    let descriptor = if class_name.starts_with('L') && class_name.ends_with(';') {
        std::borrow::Cow::Borrowed(class_name)
    } else {
        std::borrow::Cow::Owned(format!("L{};", class_name.replace('.', "/")))
    };

    if let Ok(cache) = vm.dex_receiver_cache.try_borrow() {
        if let Some(&hit) = cache.get(&(class_name, "\0entrySet")) {
            return hit;
        }
    }

    let hit = vm.dex_files.iter().any(|dex| dex.find_class(descriptor.as_ref()).is_some())
        && matches!(vm.find_method(class_name, "entrySet", Some("()Ljava/util/Set;")), Some((_, method, _)) if method.code.is_some());

    if let Ok(mut cache) = vm.dex_receiver_cache.try_borrow_mut() {
        cache.insert((class_name, "\0entrySet"), hit);
    }

    hit
}

fn is_attributes_receiver(vm: &Vm, map_id: u32) -> bool {
    match vm.heap.get(map_id) {
        Some(DalvikObject::Instance { class_name, .. }) => clean_class_name(class_name) == "java/util/jar/Attributes",
        _ => false,
    }
}

// Attributes keys are Attributes.Name objects, never Strings: the
// Name hash is the lower-case name hash and Name equality is
// case-insensitive, while a String key hashes case-sensitively, so a
// String stored by putValue would never be found by getValue(Name)
// (and the reverse). Wrap String keys on the way in and on lookup.
fn attributes_name_key(vm: &mut Vm, key_id: u32) -> u32 {
    if vm.heap.get_string(key_id).is_none() {
        return key_id;
    }

    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_NAME.to_string(), key_id);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/jar/Attributes$Name;"),
        fields: fields.into(),
    })
}

fn map_key_for_receiver(vm: &mut Vm, map_id: u32, key_id: u32) -> u32 {
    if is_attributes_receiver(vm, map_id) {
        attributes_name_key(vm, key_id)
    } else {
        key_id
    }
}

// Dex map receivers may overload the Map methods with primitive
// variants (fastutil-style get(int) / remove(int) beside
// get(Object) / remove(Object)). Name-only callback resolution
// picks an overload by argument count alone and would pass the
// key object id as a primitive key, so these delegations pin the
// exact Map signatures.
fn dex_map_get(vm: &mut Vm, map_id: u32, key_id: u32) -> Result<u32, String> {
    Ok(invoke_instance_method_sig(vm, map_id, crate::vm::METHOD_GET, &[key_id], Some("(Ljava/lang/Object;)Ljava/lang/Object;"))? as u32)
}

fn dex_map_put(vm: &mut Vm, map_id: u32, key_id: u32, val_id: u32) -> Result<(), String> {
    invoke_instance_method_sig(vm, map_id, crate::vm::METHOD_PUT, &[key_id, val_id], Some("(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"))?;
    Ok(())
}

fn dex_map_remove(vm: &mut Vm, map_id: u32, key_id: u32) -> Result<(), String> {
    invoke_instance_method_sig(vm, map_id, crate::vm::METHOD_REMOVE, &[key_id], Some("(Ljava/lang/Object;)Ljava/lang/Object;"))?;
    Ok(())
}

fn dex_map_entries(vm: &mut Vm, map_id: u32) -> Result<Vec<(u32, u32)>, String> {
    let entry_set = invoke_instance_method(vm, map_id, "entrySet", &[])? as u32;
    if entry_set == 0 {
        return Ok(Vec::new());
    }

    let iterator = invoke_instance_method(vm, entry_set, crate::vm::METHOD_ITERATOR, &[])? as u32;
    if iterator == 0 {
        return Ok(Vec::new());
    }

    let mut entries = Vec::new();
    loop {
        let has_next = invoke_instance_method(vm, iterator, crate::vm::METHOD_HAS_NEXT, &[])?;
        if has_next == 0 {
            break;
        }

        let entry = invoke_instance_method(vm, iterator, crate::vm::METHOD_NEXT, &[])? as u32;
        if entry == 0 {
            continue;
        }

        let key = invoke_instance_method(vm, entry, "getKey", &[])? as u32;
        let value = invoke_instance_method(vm, entry, "getValue", &[])? as u32;
        entries.push((key, value));
    }

    Ok(entries)
}

fn dex_map_find(vm: &mut Vm, map_id: u32, key_id: u32) -> Result<Option<u32>, String> {
    let entry_set = invoke_instance_method(vm, map_id, "entrySet", &[])? as u32;
    if entry_set == 0 {
        return Ok(None);
    }

    let iterator = invoke_instance_method(vm, entry_set, crate::vm::METHOD_ITERATOR, &[])? as u32;
    if iterator == 0 {
        return Ok(None);
    }

    loop {
        if invoke_instance_method(vm, iterator, crate::vm::METHOD_HAS_NEXT, &[])? == 0 {
            return Ok(None);
        }

        let entry = invoke_instance_method(vm, iterator, crate::vm::METHOD_NEXT, &[])? as u32;
        if entry == 0 {
            continue;
        }

        let key = invoke_instance_method(vm, entry, "getKey", &[])? as u32;
        if objects_equal(vm, key, key_id) {
            return Ok(Some(invoke_instance_method(vm, entry, "getValue", &[])? as u32));
        }
    }
}

fn dex_map_remove_entry(vm: &mut Vm, map_id: u32, key_id: u32) -> Result<u32, String> {
    let entry_set = invoke_instance_method(vm, map_id, "entrySet", &[])? as u32;
    if entry_set == 0 {
        return Ok(0);
    }

    let iterator = invoke_instance_method(vm, entry_set, crate::vm::METHOD_ITERATOR, &[])? as u32;
    if iterator == 0 {
        return Ok(0);
    }

    loop {
        let has_next = invoke_instance_method(vm, iterator, crate::vm::METHOD_HAS_NEXT, &[])?;
        if has_next == 0 {
            return Ok(0);
        }

        let entry = invoke_instance_method(vm, iterator, crate::vm::METHOD_NEXT, &[])? as u32;
        if entry == 0 {
            continue;
        }

        let key = invoke_instance_method(vm, entry, "getKey", &[])? as u32;
        if key == key_id || objects_equal(vm, key, key_id) {
            let value = invoke_instance_method(vm, entry, "getValue", &[])? as u32;
            invoke_instance_method(vm, iterator, crate::vm::METHOD_REMOVE, &[])?;
            return Ok(value);
        }
    }
}

fn source_map_entries(vm: &mut Vm, source: u32) -> Result<Vec<(u32, u32)>, String> {
    let source = resolve_view(vm, source);
    if is_dex_map_receiver(vm, source) {
        dex_map_entries(vm, source)
    } else {
        Ok(map_entries(vm, source))
    }
}

fn stream_elems(vm: &Vm, id: u32) -> Vec<u32> {
    match vm.heap.get(id) {
        Some(DalvikObject::Native(NativeResource::Stream(e))) => e.clone(),
        _ => Vec::new(),
    }
}

fn int_stream_vals(vm: &Vm, id: u32) -> Vec<u32> {
    match vm.heap.get(id) {
        Some(DalvikObject::Native(NativeResource::IntStream(v))) => v.clone(),
        _ => Vec::new(),
    }
}

fn long_stream_vals(vm: &Vm, id: u32) -> Vec<u64> {
    match vm.heap.get(id) {
        Some(DalvikObject::Native(NativeResource::LongStream(v))) => v.clone(),
        _ => Vec::new(),
    }
}

fn double_stream_vals(vm: &Vm, id: u32) -> Vec<u64> {
    match vm.heap.get(id) {
        Some(DalvikObject::Native(NativeResource::DoubleStream(v))) => v.clone(),
        _ => Vec::new(),
    }
}

fn alloc_stream(vm: &mut Vm, elems: Vec<u32>) -> u32 {
    vm.heap.alloc(DalvikObject::Native(NativeResource::Stream(elems)))
}

fn alloc_int_stream(vm: &mut Vm, vals: Vec<u32>) -> u32 {
    vm.heap.alloc(DalvikObject::Native(NativeResource::IntStream(vals)))
}

fn alloc_long_stream(vm: &mut Vm, vals: Vec<u64>) -> u32 {
    vm.heap.alloc(DalvikObject::Native(NativeResource::LongStream(vals)))
}

fn alloc_double_stream(vm: &mut Vm, vals: Vec<u64>) -> u32 {
    vm.heap.alloc(DalvikObject::Native(NativeResource::DoubleStream(vals)))
}

const SPLITERATOR_ORDERED: u32 = 0x10;
const SPLITERATOR_SIZED: u32 = 0x40;
const SPLITERATOR_SUBSIZED: u32 = 0x4000;

fn alloc_spliterator(vm: &mut Vm, elems: Vec<u32>, characteristics: u32) -> u32 {
    let mut coll_fields = crate::vm::InstanceFields::default();
    for (i, &eid) in elems.iter().enumerate() {
        coll_fields.set_elem(i, eid);
    }
    coll_fields.set_coll_len(elems.len());
    let coll_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: coll_fields,
    });
    let mut fields = crate::vm::InstanceFields::iterator(coll_id, 0, 0, false);
    fields.insert(crate::vm::FIELD_CHARACTERISTICS.to_string(), characteristics);
    vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/Spliterator;"),
        fields,
    })
}

fn spliterator_parts(vm: &Vm, id: u32) -> (Vec<u32>, u32, u32) {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let (_, target, cursor, _) = fields.iterator_state();
            let elems = vm.heap.coll_elems(target).unwrap_or_default();
            let characteristics = fields.get(crate::vm::FIELD_CHARACTERISTICS).copied().unwrap_or(SPLITERATOR_ORDERED | SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED);
            (elems, cursor, characteristics)
        }
        _ => (Vec::new(), 0, SPLITERATOR_ORDERED | SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED),
    }
}

fn spliterator_set_cursor(vm: &mut Vm, id: u32, cursor: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.set_iterator_cursor(cursor, cursor);
    }
}

fn collect_spliterator(vm: &mut Vm, spliterator_id: u32) -> Result<Vec<u32>, String> {
    let is_native = matches!(vm.heap.get(spliterator_id), Some(DalvikObject::Instance { class_name, .. }) if *class_name == "Ljava/util/Spliterator;");
    if is_native {
        let (elems, cursor, _) = spliterator_parts(vm, spliterator_id);
        spliterator_set_cursor(vm, spliterator_id, elems.len() as u32);
        return Ok(elems[cursor as usize..].to_vec());
    }
    // A dex-defined spliterator (for example a mapping spliterator
    // wrapping another one) keeps its elements in guest state, so
    // drain it through its own tryAdvance with a collecting consumer.
    let coll_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: crate::vm::InstanceFields::default(),
    });
    let mut fields = crate::hash::InternalMap::default();
    fields.insert(crate::vm::FIELD_TARGET.to_string(), coll_id);
    let consumer_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/function/Consumer$Collect;"),
        fields: fields.into(),
    });
    vm.pin_root(spliterator_id);
    vm.pin_root(consumer_id);
    vm.pin_root(coll_id);
    let mut result = Ok(());
    loop {
        match invoke_instance_method_sig(vm, spliterator_id, "tryAdvance", &[consumer_id], Some("(Ljava/util/function/Consumer;)Z")) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => { result = Err(e); break; }
        }
    }
    let elems = vm.heap.coll_elems(coll_id).unwrap_or_default();
    vm.unpin_root(coll_id);
    vm.unpin_root(consumer_id);
    vm.unpin_root(spliterator_id);
    result.map(|()| elems)
}

fn object_array_elems(vm: &Vm, arr_id: u32) -> Vec<u32> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) => ids.clone(),
        _ => Vec::new(),
    }
}

fn int_array_vals(vm: &Vm, arr_id: u32) -> Vec<u32> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Int(vals), .. }) => vals.iter().map(|&v| v as u32).collect(),
        _ => Vec::new(),
    }
}

fn long_array_vals(vm: &Vm, arr_id: u32) -> Vec<u64> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Long(vals), .. }) => vals.iter().map(|&v| v as u64).collect(),
        _ => Vec::new(),
    }
}

fn double_array_vals(vm: &Vm, arr_id: u32) -> Vec<u64> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Double(vals), .. }) => vals.iter().map(|&v| v.to_bits()).collect(),
        _ => Vec::new(),
    }
}

fn make_optional(vm: &mut Vm, val: Option<u32>) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    if let Some(v) = val {
        fields.insert("present".to_string(), 1);
        fields.insert(crate::vm::FIELD_VALUE.to_string(), v);
    }

    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/Optional;"), fields: fields.into() })
}

fn make_optional_int(vm: &mut Vm, val: Option<i32>) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    if let Some(v) = val {
        fields.insert("present".to_string(), 1);
        fields.insert(crate::vm::FIELD_VALUE.to_string(), v as u32);
    }

    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/OptionalInt;"), fields: fields.into() })
}

fn make_optional_long(vm: &mut Vm, val: Option<i64>) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    if let Some(v) = val {
        fields.insert("present".to_string(), 1);
        fields.insert(crate::vm::FIELD_VALUE.to_string(), v as u32);
        fields.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), (v >> 32) as u32);
    }

    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/OptionalLong;"), fields: fields.into() })
}

fn make_optional_double(vm: &mut Vm, val: Option<f64>) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    if let Some(v) = val {
        let bits = v.to_bits();
        fields.insert("present".to_string(), 1);
        fields.insert(crate::vm::FIELD_VALUE.to_string(), bits as u32);
        fields.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), (bits >> 32) as u32);
    }

    vm.heap.alloc(DalvikObject::Instance { class_name: crate::vm::intern_class_name("Ljava/util/OptionalDouble;"), fields: fields.into() })
}

fn optional_long_value(vm: &Vm, id: u32) -> Option<i64> {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id) {
        if fields.get("present").copied().unwrap_or(0) != 0 {
            let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
            let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;
            return Some((low | (high << 32)) as i64);
        }
    }

    None
}

fn optional_double_value(vm: &Vm, id: u32) -> Option<f64> {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(id) {
        if fields.get("present").copied().unwrap_or(0) != 0 {
            let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
            let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;
            return Some(f64::from_bits(low | (high << 32)));
        }
    }

    None
}

fn double_canonical_bits(v: f64) -> u64 {
    if v.is_nan() {
        0x7ff8000000000000
    } else {
        v.to_bits()
    }
}

fn stream_key_equal(vm: &mut Vm, a: u32, b: u32) -> bool {
    if a == b || objects_equal(vm, a, b) {
        return true;
    }

    let both_instances = matches!(vm.heap.get(a), Some(DalvikObject::Instance { .. })) && matches!(vm.heap.get(b), Some(DalvikObject::Instance { .. }));
    if both_instances {
        if let Ok(r) = invoke_instance_method(vm, a, crate::vm::METHOD_EQUALS, &[b]) {
            return r != 0;
        }
    }

    false
}

fn apply_collector(vm: &mut Vm, collector_id: u32, elems: &[u32]) -> Result<u32, String> {
    let collector_class = match vm.heap.get(collector_id) {
        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
        _ => "",
    };

    if &*collector_class == "Ljava/util/stream/Collectors$ToList;" {
        let mut fields = crate::vm::InstanceFields::default();
        for (i, eid) in elems.iter().enumerate() {
            fields.set_elem((i) as usize, *eid);
        }

        fields.set_coll_len((elems.len() as u32) as usize);
        return Ok(vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
            fields: fields,
        }));
    }

    if &*collector_class == "Ljava/util/stream/Collectors$ToCollection;" {
        let supplier_id = match vm.heap.get(collector_id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.get("supplierFn").copied().unwrap_or(0),
            _ => 0,
        };

        if supplier_id == 0 {
            return Err("java.lang.NullPointerException".to_string());
        }

        let collection_id = invoke_instance_method(vm, supplier_id, crate::vm::METHOD_GET, &[])? as u32;
        if collection_id == 0 {
            return Err("java.lang.NullPointerException".to_string());
        }

        for &eid in elems {
            invoke_instance_method(vm, collection_id, crate::vm::METHOD_ADD, &[eid])?;
        }

        return Ok(collection_id);
    }

    if &*collector_class == "Ljava/util/stream/Collectors$ToMap;" {
        let (key_fn, val_fn) = match vm.heap.get(collector_id) {
            Some(DalvikObject::Instance { fields, .. }) => (
                fields.get("keyFn").copied().unwrap_or(0),
                fields.get("valFn").copied().unwrap_or(0),
            ),
            _ => (0, 0),
        };

        let mut fields = crate::vm::InstanceFields::default();
        let mut size = 0u32;
        for &eid in elems {
            let k = invoke_instance_method(vm, key_fn, "apply", &[eid])? as u32;
            let v = invoke_instance_method(vm, val_fn, "apply", &[eid])? as u32;
            fields.set_key((size) as usize, k);
            fields.set_val((size) as usize, v);
            size += 1;
        }

        fields.set_coll_len((size) as usize);
        return Ok(vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/HashMap;"),
            fields: fields,
        }));
    }

    if &*collector_class == "Ljava/util/stream/Collectors$Joining;" {
        let (delim_id, prefix_id, suffix_id) = match vm.heap.get(collector_id) {
            Some(DalvikObject::Instance { fields, .. }) => (
                fields.get("delimiter").copied().unwrap_or(0),
                fields.get("prefix").copied().unwrap_or(0),
                fields.get("suffix").copied().unwrap_or(0),
            ),
            _ => (0, 0, 0),
        };

        let delim = vm.heap.get_string(delim_id).unwrap_or("").to_string();
        let prefix = vm.heap.get_string(prefix_id).unwrap_or("").to_string();
        let suffix = vm.heap.get_string(suffix_id).unwrap_or("").to_string();
        let mut parts = Vec::with_capacity(elems.len());

        for &eid in elems {
            parts.push(value_to_string(vm, eid));
        }

        let joined = format!("{}{}{}", prefix, parts.join(&delim), suffix);
        return Ok(vm.heap.alloc_string(&joined));
    }

    if &*collector_class == "Ljava/util/stream/Collectors$Counting;" {
        let n = elems.len() as i64;
        let mut fields = crate::hash::InternalMap::default();
        fields.insert(crate::vm::FIELD_VALUE.to_string(), n as u32);
        fields.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), (n >> 32) as u32);

        return Ok(vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/lang/Long;"),
            fields: fields.into(),
        }));
    }

    if &*collector_class == "Ljava/util/stream/Collectors$GroupingBy;" {
        let (classifier, downstream) = match vm.heap.get(collector_id) {
            Some(DalvikObject::Instance { fields, .. }) => (
                fields.get("classifierFn").copied().unwrap_or(0),
                fields.get("downstream").copied().unwrap_or(0),
            ),
            _ => (0, 0),
        };

        let mut groups: Vec<(u32, Vec<u32>)> = Vec::new();
        for &eid in elems {
            let key = invoke_instance_method(vm, classifier, "apply", &[eid])? as u32;
            if key == 0 {
                return Err("java.lang.NullPointerException".to_string());
            }

            let mut found = None;
            for (i, (k, _)) in groups.iter().enumerate() {
                if stream_key_equal(vm, *k, key) {
                    found = Some(i);
                    break;
                }
            }

            match found {
                Some(i) => groups[i].1.push(eid),
                None => groups.push((key, vec![eid])),
            }
        }

        let downstream_id = if downstream != 0 {
            downstream
        } else {
            vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/stream/Collectors$ToList;"),
                fields: crate::hash::InternalMap::default().into(),
            })
        };

        let mut fields = crate::vm::InstanceFields::default();
        let mut size = 0u32;
        for (key, group_elems) in &groups {
            let v = apply_collector(vm, downstream_id, group_elems)?;
            fields.set_key((size) as usize, *key);
            fields.set_val((size) as usize, v);
            size += 1;
        }

        fields.set_coll_len((size) as usize);
        return Ok(vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/HashMap;"),
            fields: fields,
        }));
    }

    if &*collector_class == "Ljava/util/stream/Collectors$Mapping;" {
        let (mapper, downstream) = match vm.heap.get(collector_id) {
            Some(DalvikObject::Instance { fields, .. }) => (
                fields.get("mapperFn").copied().unwrap_or(0),
                fields.get("downstream").copied().unwrap_or(0),
            ),
            _ => (0, 0),
        };

        if mapper == 0 || downstream == 0 {
            return Err("java.lang.NullPointerException".to_string());
        }

        let mut mapped = Vec::with_capacity(elems.len());
        for &eid in elems {
            mapped.push(invoke_instance_method(vm, mapper, "apply", &[eid])? as u32);
        }

        return apply_collector(vm, downstream, &mapped);
    }

    // Remaining collector is toSet: duplicates collapse by equality.
    let mut unique: Vec<u32> = Vec::new();
    for &eid in elems {
        if !unique.iter().any(|&kept| stream_key_equal(vm, kept, eid)) {
            unique.push(eid);
        }
    }

    let mut fields = crate::vm::InstanceFields::default();
    for (i, eid) in unique.iter().enumerate() {
        fields.set_elem((i) as usize, *eid);
    }

    fields.set_coll_len((unique.len() as u32) as usize);
    Ok(vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/HashSet;"),
        fields: fields,
    }))
}

pub(crate) fn value_to_string(vm: &mut Vm, id: u32) -> String {
    if id == 0 {
        return "null".to_string();
    }

    match vm.heap.get(id).cloned() {
        Some(DalvikObject::String(_)) => vm.heap.get_string(id).unwrap_or("").to_string(),

        Some(DalvikObject::Instance { class_name, .. }) => {
            match invoke_instance_method(vm, id, crate::vm::METHOD_TO_STRING, &[]) {
                Ok(s_id) if s_id != 0 => vm.heap.get_string(s_id as u32).unwrap_or("").to_string(),
                _ => format!("{}@{:x}", clean_class_name(&class_name).replace('/', "."), id),
            }
        }
        Some(DalvikObject::Array { element_type, .. }) => {
            let desc = format!("[{}", element_type);
            format!("{}@{:x}", clean_class_name(&desc).replace('/', "."), id)
        }
        Some(DalvikObject::Class(name)) => format!("class {}", clean_class_name(&name).replace('/', ".")),
        _ => format!("object@{:x}", id),
    }
}

fn primitive_array_string(data: &ArrayData) -> Option<String> {
    let parts: Vec<String> = match data {
        ArrayData::Boolean(v) => v.iter().map(|&x| if x != 0 { "true".to_string() } else { "false".to_string() }).collect(),
        ArrayData::Byte(v) => v.iter().map(|&x| x.to_string()).collect(),
        ArrayData::Char(v) => v.iter().map(|&x| char::from_u32(x as u32).unwrap_or('\u{FFFD}').to_string()).collect(),
        ArrayData::Short(v) => v.iter().map(|&x| x.to_string()).collect(),
        ArrayData::Int(v) => v.iter().map(|&x| x.to_string()).collect(),
        ArrayData::Long(v) => v.iter().map(|&x| x.to_string()).collect(),
        ArrayData::Float(v) => v.iter().map(|&x| crate::native::common::format_java_float(x)).collect(),
        ArrayData::Double(v) => v.iter().map(|&x| crate::native::common::format_java_double(x)).collect(),
        ArrayData::Object(_) => return None,
    };

    Some(format!("[{}]", parts.join(", ")))
}

fn deep_array_string(vm: &mut Vm, arr_id: u32, seen: &mut Vec<u32>) -> String {
    if seen.contains(&arr_id) {
        return "[...]".to_string();
    }

    seen.push(arr_id);
    let result = match vm.heap.get(arr_id).cloned() {
        Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) => {
            let mut parts: Vec<String> = Vec::new();
            for e in elems {
                if e == 0 {
                    parts.push("null".to_string());
                } else if let Some(DalvikObject::Array { data, .. }) = vm.heap.get(e).cloned() {
                    match data {
                        ArrayData::Object(_) => parts.push(deep_array_string(vm, e, seen)),
                        ref prim => parts.push(primitive_array_string(prim).unwrap_or_default()),
                    }
                } else {
                    parts.push(value_to_string(vm, e));
                }
            }

            format!("[{}]", parts.join(", "))
        }

        Some(DalvikObject::Array { data, .. }) => primitive_array_string(&data).unwrap_or_default(),
        _ => value_to_string(vm, arr_id),
    };

    seen.pop();
    result
}

fn resolve_view(vm: &Vm, id: u32) -> u32 {
    if !vm.heap.has_object_flag(id, 4) {
        return id;
    }

    let mut current = id;
    while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(current) {
        match fields.view_target() {
            Some(target) => current = target,
            None if fields.get(crate::vm::FIELD_VIEW_OF) == Some(&0) => return 0,
            None => break,
        }
    }

    current
}

#[inline(always)]
fn is_unmodifiable(vm: &Vm, id: u32) -> bool {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name, fields, .. }) => {
            fields.view_unmodifiable() || (class_name.contains('$') && class_name.contains("$Unmodifiable"))
        }
        _ => false,
    }
}

fn is_empty_collection(vm: &Vm, id: u32) -> bool {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_EMPTY).copied().unwrap_or(0) != 0,
        _ => false,
    }
}

fn check_modifiable(ctx: &NativeCall) -> Option<String> {
    let raw_id = ctx.raw_this();
    let this_id = ctx.this();
    if is_unmodifiable(ctx.vm, raw_id) || (this_id != raw_id && is_unmodifiable(ctx.vm, this_id)) {
        return Some("java.lang.UnsupportedOperationException".to_string());
    }

    None
}

fn sync_collection_receiver(vm: &mut Vm, raw_id: u32) {
    // Keyset and map-view state lives in extra fields; both sync
    // branches below require them, so a receiver with none cannot
    // need sync. One heap read decides the hot case.
    match vm.heap.get(raw_id) {
        Some(DalvikObject::Instance { fields, .. }) if fields.extra.is_empty() => return,
        Some(DalvikObject::Instance { .. }) => {}
        _ => return,
    }

    match keyset_backing_map(vm, raw_id) {
        Some(map_id) => keyset_sync_from_backing(vm, raw_id, map_id),
        None => map_view_sync(vm, raw_id),
    }
}

fn dex_collection_size(vm: &mut Vm, this_id: u32) -> Option<u64> {
    let class_name = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, fields, .. }) => {
            if fields.coll.is_some() {
                return None;
            }
            *class_name
        }
        _ => return None,
    };
    if !class_name.starts_with("Ljava/util/") && has_dex_method(vm, this_id, crate::vm::METHOD_SIZE) {
        return invoke_instance_method(vm, this_id, crate::vm::METHOD_SIZE, &[]).ok();
    }

    None
}

fn collection_is_backed(vm: &Vm, coll_id: u32) -> bool {
    let coll_id = resolve_view(vm, coll_id);
    vm.heap.coll_is_backed(coll_id) || matches!(vm.heap.get(coll_id), Some(DalvikObject::Array { .. }))
}

fn has_dex_method(vm: &Vm, id: u32, name: &'static str) -> bool {
    let class_name = match vm.heap.get(id) {
        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
        _ => return false,
    };

    if let Ok(cache) = vm.dex_receiver_cache.try_borrow() {
        if let Some(&hit) = cache.get(&(class_name, name)) {
            return hit;
        }
    }

    let hit = vm.find_method(class_name, name, None).is_some();

    if let Ok(mut cache) = vm.dex_receiver_cache.try_borrow_mut() {
        cache.insert((class_name, name), hit);
    }

    hit
}

fn get_collection_items(vm: &mut Vm, coll_id: u32) -> Vec<u32> {
    let coll_id = resolve_view(vm, coll_id);
    map_view_sync(vm, coll_id);
    if let Some(elems) = vm.heap.coll_elems(coll_id) {
        return elems;
    }

    let mut items = Vec::new();
    if let Some(DalvikObject::Array {
        data: ArrayData::Object(obj_ids),
        ..
    }) = vm.heap.get(coll_id)
    {
        return obj_ids.clone();
    }

    if let Ok(iter_id) = invoke_instance_method(vm, coll_id, crate::vm::METHOD_ITERATOR, &[]) {
        let iter_id = iter_id as u32;
        while let Ok(has_next) = invoke_instance_method(vm, iter_id, crate::vm::METHOD_HAS_NEXT, &[]) {
            if has_next == 0 {
                break;
            }

            if let Ok(item) = invoke_instance_method(vm, iter_id, crate::vm::METHOD_NEXT, &[]) {
                items.push(item as u32);
            } else {
                break;
            }
        }
    }

    items
}

fn list_search(vm: &mut Vm, this_id: u32, target_id: u32, reverse: bool) -> Option<i32> {
    let id = resolve_view(vm, this_id);
    let target_hash = vm.heap.string_meta(target_id).map(|meta| meta.1);
    if let Some(DalvikObject::String(target)) = vm.heap.get(target_id) {
        let target = target.as_str();
        let elems = &vm.heap.coll(id)?.elems;
        let target_bytes = target.as_bytes();
        let target_suffix = (target_bytes.len() >= 8).then(|| u64::from_ne_bytes(target_bytes[target_bytes.len() - 8..].try_into().unwrap()));

        for step in 0..elems.len() {
            let idx = if reverse { elems.len() - 1 - step } else { step };
            let val = elems[idx];
            if val == target_id {
                return Some(idx as i32);
            }

            if let (Some(hash), Some(candidate_hash)) = (target_hash, vm.heap.string_hash_cached(val)) {
                if hash != candidate_hash {
                    continue;
                }
            }

            let matched = match vm.heap.get(val) {
                Some(DalvikObject::String(s)) => {
                    let bytes = s.as_bytes();
                    bytes.len() == target_bytes.len()
                        && target_suffix.map_or(true, |suffix| u64::from_ne_bytes(bytes[bytes.len() - 8..].try_into().unwrap()) == suffix)
                        && s.as_str() == target
                }
                _ => vm.heap.get_string(val) == Some(target),
            };

            if matched {
                return Some(idx as i32);
            }
        }

        return Some(-1);
    }

    let len = vm.heap.coll(id)?.elems.len();
    for step in 0..len {
        let idx = if reverse { len - 1 - step } else { step };
        let val = vm.heap.coll(id).and_then(|coll| coll.elems.get(idx).copied())?;
        if vm.key_equals(target_id, val) {
            return Some(idx as i32);
        }
    }

    Some(-1)
}

fn collection_contains_value(vm: &mut Vm, needle: u32, item: u32) -> bool {
    if needle == item {
        return true;
    }

    if needle == 0 {
        return false;
    }

    match invoke_instance_method(vm, needle, crate::vm::METHOD_EQUALS, &[item]) {
        Ok(v) => v != 0,
        Err(_) => false,
    }
}

fn get_matcher_regex_and_text(
    vm: &Vm,
    matcher_id: u32,
) -> Result<(regex::Regex, String), String> {
    let (pattern_id, text_id) = match vm.heap.get(matcher_id) {
        Some(DalvikObject::Instance { fields, .. }) => (
            fields.get(crate::vm::FIELD_PATTERN).copied().unwrap_or(0),
            fields.get("text").copied().unwrap_or(0),
        ),
        _ => return Err("java.lang.NullPointerException".to_string()),
    };

    let (pattern_str, flags) = match vm.heap.get(pattern_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let p_id = fields.get(crate::vm::FIELD_PATTERN).copied().unwrap_or(0);
            let s = vm.heap.get_string(p_id).unwrap_or("").to_string();
            let f = fields.get("flags").copied().unwrap_or(0);
            (s, f)
        }
        _ => ("".to_string(), 0),
    };

    let text = super::common::string_arg(vm, text_id);
    let translated = super::common::java_regex_translate(&pattern_str);
    let mut builder = regex::RegexBuilder::new(&translated);
    builder.case_insensitive((flags & 0x02) != 0);
    builder.multi_line((flags & 0x08) != 0);
    builder.dot_matches_new_line((flags & 0x20) != 0);
    let re = builder
        .build()
        .map_err(|e| format!("java.util.regex.PatternSyntaxException: {}", e))?;

    Ok((re, text))
}

fn lcg_next(seed: &mut u64, bits: u32) -> u32 {
    *seed = seed.wrapping_mul(0x5DEECE66Du64).wrapping_add(0xBu64) & ((1u64 << 48) - 1);
    (*seed >> (48 - bits)) as u32
}

fn get_random_seed(vm: &Vm, this_id: u32) -> u64 {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let low = fields.get("seed_low").copied().unwrap_or(0) as u64;
            let high = fields.get("seed_high").copied().unwrap_or(0) as u64;
            low | (high << 32)
        }
        _ => 0,
    }
}

fn set_random_seed(vm: &mut Vm, this_id: u32, seed: u64) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.insert("seed_low".to_string(), seed as u32);
        fields.insert("seed_high".to_string(), (seed >> 32) as u32);
    }
}

fn generate_random_uuid() -> Result<(u64, u64), String> {
    let bytes = crate::crypto::os_random_bytes(16)?;
    let mut msb = u64::from_be_bytes(bytes[0..8].try_into().unwrap());
    let mut lsb = u64::from_be_bytes(bytes[8..16].try_into().unwrap());

    msb = (msb & 0xFFFFFFFFFFFF0FFFu64) | 0x0000000000004000u64;
    lsb = (lsb & 0x3FFFFFFFFFFFFFFFu64) | 0x8000000000000000u64;
    Ok((msb, lsb))
}

fn parse_uuid_string(s: &str) -> Result<(u64, u64), String> {
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() != 5 {
        return Err(format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s));
    }

    if parts[0].len() != 8 || parts[1].len() != 4 || parts[2].len() != 4 || parts[3].len() != 4 || parts[4].len() != 12 {
        return Err(format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s));
    }

    let p0 = u64::from_str_radix(parts[0], 16)
        .map_err(|_| format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s))?;
    let p1 = u64::from_str_radix(parts[1], 16)
        .map_err(|_| format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s))?;
    let p2 = u64::from_str_radix(parts[2], 16)
        .map_err(|_| format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s))?;
    let p3 = u64::from_str_radix(parts[3], 16)
        .map_err(|_| format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s))?;
    let p4 = u64::from_str_radix(parts[4], 16)
        .map_err(|_| format!("java.lang.IllegalArgumentException: Invalid UUID string: {}", s))?;
    let msb = (p0 << 32) | (p1 << 16) | p2;
    let lsb = (p3 << 48) | p4;

    Ok((msb, lsb))
}

fn format_uuid(msb: u64, lsb: u64) -> String {
    let p0 = (msb >> 32) as u32;
    let p1 = ((msb >> 16) & 0xFFFF) as u16;
    let p2 = (msb & 0xFFFF) as u16;
    let p3 = (lsb >> 48) as u16;
    let p4 = lsb & 0xFFFFFFFFFFFFu64;
    format!("{:08x}-{:04x}-{:04x}-{:04x}-{:012x}", p0, p1, p2, p3, p4)
}

pub(crate) fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = (z - era * 146097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };

    (y as i32, m - 1, d)
}

pub(crate) fn days_from_civil(y: i32, m0: u32, d: u32) -> i64 {
    let m = (m0 + 1) as i64;
    let y2 = if m <= 2 { y - 1 } else { y } as i64;
    let era = (if y2 >= 0 { y2 } else { y2 - 399 }) / 400;
    let yoe = (y2 - era * 400) as u32;
    let mp = (if m > 2 { m - 3 } else { m + 9 }) as u32;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe as i64 - 719468
}

pub(crate) fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub(crate) fn month_len(y: i32, m0: u32) -> u32 {
    match m0 {
        0 | 2 | 4 | 6 | 7 | 9 | 11 => 31,
        3 | 5 | 8 | 10 => 30,
        1 => if is_leap_year(y) { 29 } else { 28 },
        _ => 30,
    }
}

struct CalParts {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    min: u32,
    sec: u32,
    millis: u32,
    doy: u32,
    dow: u32,
}

fn cal_parts(ms: i64, tz_offset: i64) -> CalParts {
    let local = ms + tz_offset;
    let days = local.div_euclid(86400000);
    let rem = local.rem_euclid(86400000);
    let (year, month, day) = civil_from_days(days);
    let jan1 = days_from_civil(year, 0, 1);
    CalParts {
        year,
        month,
        day,
        hour: (rem / 3600000) as u32,
        min: ((rem % 3600000) / 60000) as u32,
        sec: ((rem % 60000) / 1000) as u32,
        millis: (rem % 1000) as u32,
        doy: (days - jan1 + 1) as u32,
        dow: ((days + 4).rem_euclid(7) + 1) as u32,
    }
}

fn week_year_start_days(year: i32) -> i64 {
    let jan1 = days_from_civil(year, 0, 1);
    jan1 - (jan1 + 4).rem_euclid(7)
}

pub(crate) fn cal_week_of_year(year: i32, doy: u32) -> u32 {
    let days = days_from_civil(year, 0, 1) + (doy as i64 - 1);
    if days >= week_year_start_days(year + 1) {
        return 1;
    }

    ((days - week_year_start_days(year)) / 7 + 1) as u32
}

pub(crate) fn cal_weeks_in_year(year: i32) -> u32 {
    ((week_year_start_days(year + 1) - week_year_start_days(year)) / 7) as u32
}

pub(crate) fn cal_week_of_month(year: i32, month: u32, day: u32) -> u32 {
    let first = days_from_civil(year, month, 1);
    let start = first - (first + 4).rem_euclid(7);
    ((first + (day as i64 - 1) - start) / 7 + 1) as u32
}

fn cal_actual_max_year(p: &CalParts, off: i64) -> u32 {
    let mut y = 292278994i32;
    loop {
        let days = days_from_civil(y, p.month, 1) as i128 + (p.day as i128 - 1);
        let ms = days * 86400000i128 + p.hour as i128 * 3600000 + p.min as i128 * 60000 + p.sec as i128 * 1000 + p.millis as i128 - off as i128;
        if ms <= i64::MAX as i128 {
            return y as u32;
        }

        y -= 1;
    }
}

fn cal_ms_from_parts(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32, millis: u32, tz_offset: i64) -> i64 {
    let total_months = year as i64 * 12 + month as i64;
    let y = total_months.div_euclid(12) as i32;
    let m0 = total_months.rem_euclid(12) as u32;
    let days = days_from_civil(y, m0, 1) + (day as i64 - 1);
    days * 86400000 + hour as i64 * 3600000 + min as i64 * 60000 + sec as i64 * 1000 + millis as i64 - tz_offset
}

fn cal_get_millis(vm: &Vm, id: u32) -> i64 {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
            let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
            (low | (high << 32)) as i64
        }
        _ => 0,
    }
}

fn cal_get_offset(vm: &Vm, id: u32) -> i64 {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get("tz_offset").copied().unwrap_or(0) as i32 as i64,
        _ => 0,
    }
}

fn cal_store_millis(vm: &mut Vm, id: u32, ms: i64) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
        fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
        let stale: Vec<&'static str> = fields.keys().filter(|k| k.starts_with("field_")).collect();

        for k in stale {
            fields.remove(k);
        }
    }
}

fn tz_parse(id: &str) -> (i32, String) {
    match id {
        "UTC" | "UT" | "GMT" | "Z" | "Etc/UTC" | "Etc/GMT" | "Greenwich" => return (0, id.to_string()),
        _ => {}
    }

    if let Some(rest) = id.strip_prefix("GMT") {
        if !rest.is_empty() {
            let (sign, digits) = if let Some(r) = rest.strip_prefix('+') {
                (1i64, r)
            } else if let Some(r) = rest.strip_prefix('-') {
                (-1i64, r)
            } else {
                (1i64, rest)
            };

            if !digits.bytes().all(|b| b.is_ascii_digit() || b == b':') {
                return (0, "GMT".to_string());
            }

            let (hh, mm) = if let Some((h, m)) = digits.split_once(':') {
                (h.parse::<i64>().unwrap_or(-1), m.parse::<i64>().unwrap_or(-1))
            } else if digits.len() >= 4 {
                (digits[..2].parse::<i64>().unwrap_or(-1), digits[2..4].parse::<i64>().unwrap_or(-1))
            } else {
                (digits.parse::<i64>().unwrap_or(-1), 0)
            };

            if (0..=23).contains(&hh) && (0..=59).contains(&mm) {
                let offset = sign.checked_mul(hh * 3600000 + mm * 60000).unwrap_or(0);
                return (offset as i32, id.to_string());
            }
        }
    }

    if let Ok(tz) = id.parse::<chrono_tz::Tz>() {
        if let Some(raw) = iana_raw_offset(tz) {
            return (raw, id.to_string());
        }
    }

    (0, "GMT".to_string())
}

pub(crate) fn iana_offsets_at(id: &str, ms: i64) -> Option<(i32, i32)> {
    let tz: chrono_tz::Tz = id.parse().ok()?;
    iana_offsets_for(tz, ms)
}

fn iana_offsets_for(tz: chrono_tz::Tz, ms: i64) -> Option<(i32, i32)> {
    use chrono::TimeZone as _;
    use chrono_tz::OffsetComponents as _;
    let dt = tz.timestamp_millis_opt(ms).single()?;
    let off = dt.offset();

    Some((off.base_utc_offset().num_milliseconds() as i32, off.dst_offset().num_milliseconds() as i32))
}

fn iana_raw_offset(tz: chrono_tz::Tz) -> Option<i32> {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    iana_offsets_for(tz, now_ms).map(|(raw, _)| raw)
}

fn cal_tz_id(vm: &Vm, id: u32) -> Option<String> {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let sid = fields.get(crate::vm::FIELD_TZ_ID).copied().unwrap_or(0);
            if sid != 0 {
                vm.heap.get_string(sid).map(|s| s.to_string())
            } else {
                None
            }
        }

        _ => None,
    }
}

fn cal_effective_offset(vm: &Vm, id: u32, ms: i64) -> (i64, i64, i64) {
    if let Some(zid) = cal_tz_id(vm, id) {
        if let Some((raw, dst)) = iana_offsets_at(&zid, ms) {
            return ((raw + dst) as i64, raw as i64, dst as i64);
        }
    }

    let stored = cal_get_offset(vm, id);
    (stored, stored, 0)
}

fn cal_parts_to_ms(vm: &Vm, id: u32, year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32, millis: u32, base_off: i64) -> i64 {
    let mut ms = cal_ms_from_parts(year, month, day, hour, min, sec, millis, base_off);
    if cal_tz_id(vm, id).is_some() {
        let (total, _, _) = cal_effective_offset(vm, id, ms);
        if total != base_off {
            ms = cal_ms_from_parts(year, month, day, hour, min, sec, millis, total);
        }
    }

    ms
}

fn format_throwable(vm: &Vm, tr_id: u32) -> String {
    if tr_id == 0 {
        return String::new();
    }

    match vm.heap.get(tr_id) {
        Some(DalvikObject::Instance { class_name, fields }) => {
            let clean_name = crate::native::common::clean_class_name(class_name).replace('/', ".");
            let msg = fields
                .get(crate::vm::FIELD_DETAIL_MESSAGE)
                .and_then(|&id| vm.heap.get_string(id))
                .unwrap_or("");
            if msg.is_empty() {
                clean_name
            } else {
                format!("{}: {}", clean_name, msg)
            }
        }

        _ => String::new(),
    }
}

fn log_print(vm: &Vm, level: char, tag_id: u32, arg2: u32, arg3: Option<u32>) -> usize {
    let tag = vm.heap.get_string(tag_id).unwrap_or("?");
    let (msg, tr_id) = match vm.heap.get(arg2) {
        Some(DalvikObject::String(s)) => (s.clone(), arg3),
        Some(DalvikObject::Instance { .. }) => (format_throwable(vm, arg2), None),
        _ => (String::new(), arg3),
    };

    let mut full_msg = msg;
    if let Some(t_id) = tr_id {
        if t_id != 0 {
            let tr_str = format_throwable(vm, t_id);
            if !tr_str.is_empty() {
                if !full_msg.is_empty() {
                    full_msg.push('\n');
                }

                full_msg.push_str(&tr_str);
            }
        }
    }

    eprintln!("{}/{}: {}", level, tag, full_msg);
    full_msg.len() + 10
}

fn read_all_stream_bytes(vm: &Vm, in_id: u32) -> Vec<u8> {
    let mut target_id = in_id;
    while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_id) {
        if !fields.contains_key(crate::vm::FIELD_BUF) && !fields.contains_key(crate::vm::FIELD_PATH) {
            if let Some(&nested) = fields.get(crate::vm::FIELD_IN) {
                if nested != 0 && nested != target_id {
                    target_id = nested;
                    continue;
                }
            }
        }

        break;
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_id) {
        if let Some(&buf_id) = fields.get(crate::vm::FIELD_BUF) {
            let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize;
            let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize;
            if let Some(DalvikObject::Array {
                data: ArrayData::Byte(b),
                ..
            }) = vm.heap.get(buf_id)
            {
                let end = count.min(b.len());
                let start = pos.min(end);
                return b[start..end].iter().map(|&x| x as u8).collect();
            }
        }
    }

    let path = get_file_path(vm, target_id).unwrap_or_default();
    if !path.is_empty() {
        if let Ok(file) = std::fs::File::open(&path) {
            use std::io::Read;
            let mut bytes = Vec::new();
            if file.take(512 * 1024 * 1024 + 1).read_to_end(&mut bytes).is_ok()
                && bytes.len() <= 512 * 1024 * 1024
            {
                return bytes;
            }
        }
    }

    Vec::new()
}

fn write_to_stream(vm: &mut Vm, out_id: u32, data: &[u8]) {
    let mut target_id = out_id;
    while let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_id) {
        if !fields.contains_key(crate::vm::FIELD_BUF) && !fields.contains_key(crate::vm::FIELD_PATH) {
            if let Some(&nested) = fields.get(crate::vm::FIELD_OUT) {
                if nested != 0 && nested != target_id {
                    target_id = nested;
                    continue;
                }
            }
        }

        break;
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(target_id) {
        if let Some(&buf_id) = fields.get(crate::vm::FIELD_BUF) {
            let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize;
            if let Some(DalvikObject::Array {
                data: ArrayData::Byte(buf),
                ..
            }) = vm.heap.get_mut(buf_id)
            {
                let required = count + data.len();
                if required > buf.len() {
                    let new_cap = (buf.len() * 2).max(required).max(32);
                    buf.resize(new_cap, 0);
                }

                for (i, &b) in data.iter().enumerate() {
                    buf[count + i] = b as i8;
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(target_id) {
                fields.insert(crate::vm::FIELD_COUNT.to_string(), (count + data.len()) as u32);
            }

            return;
        }
    }

    let path = get_file_path(vm, target_id).unwrap_or_default();
    if !path.is_empty() {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let _ = f.write_all(data);
        }
    }
}

fn parse_manifest(bytes: &[u8]) -> (Vec<(String, String)>, Vec<(String, Vec<(String, String)>)>) {
    let s = String::from_utf8_lossy(bytes);
    let mut lines: Vec<String> = Vec::new();
    for raw_line in s.lines() {
        let trimmed_end = raw_line.trim_end_matches('\r');
        if trimmed_end.starts_with(' ') {
            if let Some(last) = lines.last_mut() {
                last.push_str(&trimmed_end[1..]);
                continue;
            }
        }

        lines.push(trimmed_end.to_string());
    }

    let mut main_attrs = Vec::new();
    let mut entries = Vec::new();
    let mut current_entry: Option<(String, Vec<(String, String)>)> = None;
    let mut in_main = true;

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if in_main {
                in_main = false;
            } else if let Some(e) = current_entry.take() {
                entries.push(e);
            }

            continue;
        }

        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim().to_string();
            let v = v.trim_start().to_string();
            if in_main {
                main_attrs.push((k, v));
            } else if k.eq_ignore_ascii_case("Name") {
                if let Some(e) = current_entry.take() {
                    entries.push(e);
                }

                current_entry = Some((v, Vec::new()));
            } else if let Some((_, ref mut attrs)) = current_entry {
                attrs.push((k, v));
            }
        }
    }

    if let Some(e) = current_entry.take() {
        entries.push(e);
    }

    (main_attrs, entries)
}

fn write_manifest_line(out: &mut Vec<u8>, line: &str) {
    let bytes = line.as_bytes();
    if bytes.len() <= 72 {
        out.extend_from_slice(bytes);
        out.extend_from_slice(b"\r\n");
    } else {
        out.extend_from_slice(&bytes[..72]);
        out.extend_from_slice(b"\r\n");
        let mut rem = &bytes[72..];

        while rem.len() > 71 {
            out.push(b' ');
            out.extend_from_slice(&rem[..71]);
            out.extend_from_slice(b"\r\n");
            rem = &rem[71..];
        }

        if !rem.is_empty() {
            out.push(b' ');
            out.extend_from_slice(rem);
            out.extend_from_slice(b"\r\n");
        }
    }
}

fn keyset_backing_map(vm: &Vm, this_id: u32) -> Option<u32> {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, fields, .. })
            if !fields.extra.is_empty()
                && (*class_name == "Ljava/util/concurrent/ConcurrentHashMap$KeySetView;" || fields.get(crate::vm::FIELD_SET_FROM_MAP).copied().unwrap_or(0) != 0) =>
        {
            fields.get("map_id").copied().filter(|&id| id != 0)
        }
        _ => None,
    }
}

// A backed view records the backing map version it last synced
// from; while that version is unchanged the view contents are
// already the map contents and a read needs no rescan. The stamp
// is only written after the view and map are known to agree.
fn view_stamp_matches(vm: &Vm, this_id: u32, map_id: u32) -> bool {
    let Some(map_coll) = vm.heap.coll(map_id) else {
        return false;
    };

    vm.heap.coll(this_id).map_or(false, |coll| coll.synced_map == map_id && coll.synced_version == map_coll.version)
}

fn same_id_set(a: &[u32], b: &[u32]) -> bool {
    if a == b {
        return true;
    }

    if a.len() != b.len() {
        return false;
    }

    let mut a_sorted = a.to_vec();
    let mut b_sorted = b.to_vec();
    a_sorted.sort_unstable();
    b_sorted.sort_unstable();
    a_sorted == b_sorted
}

fn stamp_view(vm: &mut Vm, this_id: u32, map_id: u32) {
    let Some(version) = vm.heap.coll(map_id).map(|coll| coll.version) else {
        return;
    };

    if let Some(coll) = vm.heap.coll_mut(this_id) {
        coll.synced_map = map_id;
        coll.synced_version = version;
    }
}

// Map views do not support add: entrySet, keySet and values throw
// UnsupportedOperationException. A set backed by a map through
// Collections.newSetFromMap is not a map view and does support add.
fn is_map_view_no_add(vm: &Vm, this_id: u32) -> bool {
    if keyset_backing_map(vm, this_id).is_some() {
        return false;
    }

    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            fields.get(crate::vm::FIELD_ENTRYSET_VIEW).copied().unwrap_or(0) != 0
                || fields.get(crate::vm::FIELD_KEYSET_VIEW).copied().unwrap_or(0) != 0
                || fields.get(crate::vm::FIELD_VALUES_VIEW).copied().unwrap_or(0) != 0
        }
        _ => false,
    }
}

// Callers of the three sync-to-map helpers have already brought
// the set contents up to date (a sync from the map, then the set
// mutation), so after the map catches up both sides agree and the
// view can be stamped with the new map version.
fn keyset_sync_add(vm: &mut Vm, this_id: u32, elem_id: u32) {
    if let Some(map_id) = keyset_backing_map(vm, this_id) {
        let true_id = vm.get_static_field_resolved("Ljava/lang/Boolean;", "TRUE") as u32;
        vm.map_put(map_id, elem_id, true_id);
        stamp_view(vm, this_id, map_id);
    }
}

fn keyset_sync_remove(vm: &mut Vm, this_id: u32, elem_id: u32) {
    if let Some(map_id) = keyset_backing_map(vm, this_id) {
        vm.map_remove(map_id, elem_id);
        stamp_view(vm, this_id, map_id);
    }
}

fn keyset_sync_rebuild(vm: &mut Vm, this_id: u32) {
    if let Some(map_id) = keyset_backing_map(vm, this_id) {
        let elems = vm.heap.coll(this_id).map(|coll| coll.elems.clone()).unwrap_or_default();
        let true_id = vm.get_static_field_resolved("Ljava/lang/Boolean;", "TRUE") as u32;
        vm.map_clear(map_id);

        for elem_id in elems {
            vm.map_put(map_id, elem_id, true_id);
        }

        stamp_view(vm, this_id, map_id);
    }
}

fn map_view_sync_rebuild(vm: &mut Vm, this_id: u32) {
    if keyset_backing_map(vm, this_id).is_some() {
        keyset_sync_rebuild(vm, this_id);
        return;
    }
    // A map view (entrySet, keySet or values) that was mutated
    // through the view must write through to the backing map:
    // rebuilding only the view set left removed mappings alive in
    // the map, so a later map iteration still saw them.
    let (map_id, kind) = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let map_id = fields.get("map_id").copied().unwrap_or(0);
            let kind = if fields.get(crate::vm::FIELD_ENTRYSET_VIEW).copied().unwrap_or(0) != 0 {
                2
            } else if fields.get(crate::vm::FIELD_KEYSET_VIEW).copied().unwrap_or(0) != 0 {
                1
            } else if fields.get(crate::vm::FIELD_VALUES_VIEW).copied().unwrap_or(0) != 0 {
                0
            } else {
                return;
            };
            (map_id, kind)
        }
        _ => return,
    };
    if map_id == 0 || is_dex_map_receiver(vm, map_id) {
        return;
    }
    let elems = vm.heap.coll(this_id).map(|coll| coll.elems.clone()).unwrap_or_default();
    vm.ensure_map(map_id);
    if kind == 2 {
        let pairs: Vec<(u32, u32)> = elems.iter().map(|&eid| match vm.heap.get(eid) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let (k, v, _) = fields.entry_parts();
                (k, v)
            }
            _ => (0, 0),
        }).collect();
        vm.map_clear(map_id);
        for (k, v) in pairs {
            vm.map_put(map_id, k, v);
        }
    } else {
        let mut kept = elems.clone();
        let entries = vm.heap.map_entries(map_id);
        vm.map_clear(map_id);
        for (k, v) in entries {
            let probe = if kind == 1 { k } else { v };
            if let Some(pos) = kept.iter().position(|&item| item == probe) {
                kept.remove(pos);
                vm.map_put(map_id, k, v);
            }
        }
    }
    stamp_view(vm, this_id, map_id);
    write_descending_view(vm, map_id);
}

fn keyset_sync_from_backing(vm: &mut Vm, this_id: u32, map_id: u32) {
    if view_stamp_matches(vm, this_id, map_id) {
        return;
    }

    vm.ensure_map(map_id);

    let keys = vm.heap.coll(map_id).map(|coll| coll.keys.clone()).unwrap_or_default();
    if vm.heap.coll(this_id).map_or(false, |coll| same_id_set(&coll.elems, &keys)) {
        stamp_view(vm, this_id, map_id);
        return;
    }

    vm.set_clear(this_id);
    vm.set_extend_exact(this_id, &keys);

    stamp_view(vm, this_id, map_id);
}

fn map_view_sync(vm: &mut Vm, this_id: u32) {
    let map_id = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) if !fields.extra.is_empty() => {
            let map_id = fields.get("map_id").copied().unwrap_or(0);
            if map_id == 0 {
                return;
            }
            map_id
        }
        _ => return,
    };

    // A matching stamp already proves a native backing map whose
    // contents the view agrees with, so the view-kind flags, the
    // dex-receiver check and ensure_map are only needed on change.
    if view_stamp_matches(vm, this_id, map_id) {
        return;
    }

    let kind = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            if fields.get(crate::vm::FIELD_VALUES_VIEW).copied().unwrap_or(0) != 0 {
                0
            } else if fields.get(crate::vm::FIELD_KEYSET_VIEW).copied().unwrap_or(0) != 0 {
                1
            } else if fields.get(crate::vm::FIELD_ENTRYSET_VIEW).copied().unwrap_or(0) != 0 {
                2
            } else {
                return;
            }
        }
        _ => return,
    };

    // A dex-defined backing map has no native version to stamp
    // against; its entries are read through guest code each time
    // and compared as slices below.
    let native_map = !is_dex_map_receiver(vm, map_id);
    if native_map {
        vm.ensure_map(map_id);
        if view_stamp_matches(vm, this_id, map_id) {
            return;
        }
    }

    let pairs: Vec<(u32, u32)> = if native_map {
        vm.heap.map_entries(map_id)
    } else {
        match dex_map_entries(vm, map_id) {
            Ok(entries) => entries,
            Err(_) => return,
        }
    };

    if kind == 0 {
        let vals: Vec<u32> = pairs.iter().map(|&(_, v)| v).collect();
        if !vm.heap.coll(this_id).map_or(false, |c| c.elems == vals) {
            vm.heap.coll_replace(this_id, &vals);
        }
    } else if kind == 1 {
        let keys: Vec<u32> = pairs.iter().map(|&(k, _)| k).collect();
        if !vm.heap.coll(this_id).map_or(false, |coll| same_id_set(&coll.elems, &keys)) {
            vm.set_clear(this_id);
            vm.set_extend_exact(this_id, &keys);
        }
    } else {
        let current: Vec<(u32, u32)> = vm.heap.coll(this_id).map(|c| c.elems.clone()).unwrap_or_default().iter().map(|&eid| match vm.heap.get(eid) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let (k, v, _) = fields.entry_parts();
                (k, v)
            }
            _ => (0, 0),
        }).collect();
        let mut current_sorted = current.clone();
        let mut pairs_sorted = pairs.clone();
        current_sorted.sort_unstable();
        pairs_sorted.sort_unstable();
        if current_sorted != pairs_sorted {
            let mut entry_ids = Vec::with_capacity(pairs.len());
            for (k, v) in pairs {
                entry_ids.push(vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/AbstractMap$SimpleEntry;"),
                    fields: crate::vm::InstanceFields::entry(k, v, map_id),
                }));
            }
            vm.set_clear(this_id);
            vm.set_extend_exact(this_id, &entry_ids);
        }
    }

    if native_map {
        stamp_view(vm, this_id, map_id);
    }
}

#[cold]
#[inline(never)]
fn manifest_invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match ctx.method {
    "<init>" => {
        let this_id = ctx.this();
        let in_stream = ctx.arg(1);
        let attr_id = ctx.vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/jar/Attributes;"),
            fields: {
                let mut f = crate::vm::InstanceFields::default();
                f.set_coll_len(0);
                f
            },
        });

        let entries_id = ctx.vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/HashMap;"),
            fields: {
                let mut f = crate::vm::InstanceFields::default();
                f.set_coll_len(0);
                f
            },
        });

        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
            fields.insert("mainAttributes".to_string(), attr_id);
            fields.insert("entries".to_string(), entries_id);
        }

        if in_stream != 0 {
            let bytes = read_all_stream_bytes(ctx.vm, in_stream);
            if !bytes.is_empty() {
                let (main_attrs, entries) = parse_manifest(&bytes);
                let mut main_ids = Vec::new();
                for (k, v) in main_attrs {
                    let kid = ctx.vm.heap.alloc_string(&k);
                    let kid = attributes_name_key(ctx.vm, kid);
                    let vid = ctx.vm.heap.alloc_string(&v);
                    main_ids.push((kid, vid));
                }

                let main_len = main_ids.len() as u32;
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(attr_id) {
                    for (i, (kid, vid)) in main_ids.into_iter().enumerate() {
                        fields.set_key((i) as usize, kid);
                        fields.set_val((i) as usize, vid);
                    }

                    fields.set_coll_len((main_len) as usize);
                }

                let mut entry_objs = Vec::new();
                for (entry_name, entry_attrs) in entries {
                    let name_id = ctx.vm.heap.alloc_string(&entry_name);
                    let mut sub_ids = Vec::new();
                    for (k, v) in entry_attrs {
                        let kid = ctx.vm.heap.alloc_string(&k);
                        let kid = attributes_name_key(ctx.vm, kid);
                        let vid = ctx.vm.heap.alloc_string(&v);
                        sub_ids.push((kid, vid));
                    }

                    let mut f = crate::vm::InstanceFields::default();
                    f.set_coll_len((sub_ids.len() as u32) as usize);
                    for (i, (kid, vid)) in sub_ids.into_iter().enumerate() {
                        f.set_key((i) as usize, kid);
                        f.set_val((i) as usize, vid);
                    }

                    let sub_attr_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                        class_name: crate::vm::intern_class_name("Ljava/util/jar/Attributes;"),
                        fields: f,
                    });

                    entry_objs.push((name_id, sub_attr_id));
                }

                let entry_len = entry_objs.len() as u32;
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(entries_id) {
                    for (i, (name_id, sub_attr_id)) in entry_objs.into_iter().enumerate() {
                        fields.set_key((i) as usize, name_id);
                        fields.set_val((i) as usize, sub_attr_id);
                    }

                    fields.set_coll_len((entry_len) as usize);
                }
            }
        }

        Some(Ok(None))
    }

    "getMainAttributes" => {
        let this_id = ctx.this();
        let attr_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
            fields.get("mainAttributes").copied().unwrap_or(0)
        } else {
            0
        };

        Some(Ok(Some(attr_id as u64)))
    }

    "getEntries" => {
        let this_id = ctx.this();
        let entries_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
            fields.get("entries").copied().unwrap_or(0)
        } else {
            0
        };

        Some(Ok(Some(entries_id as u64)))
    }

    crate::vm::METHOD_CLEAR => {
        let this_id = ctx.this();
        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
            let main_attrs = fields.get("mainAttributes").copied().unwrap_or(0);
            let entries = fields.get("entries").copied().unwrap_or(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(main_attrs) {
                fields.clear();
                fields.set_coll_len((0) as usize);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(entries) {
                fields.clear();
                fields.set_coll_len((0) as usize);
            }
        }

        Some(Ok(None))
    }

    "clone" => {
        let this_id = ctx.this();
        let (main_attrs, entries) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
            (
                fields.get("mainAttributes").copied().unwrap_or(0),
                fields.get("entries").copied().unwrap_or(0),
            )
        } else {
            (0, 0)
        };

        let new_main = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(main_attrs) {
            ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/jar/Attributes;"),
                fields: fields.clone(),
            })
        } else {
            0
        };

        let new_entries = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(entries) {
            ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/HashMap;"),
                fields: fields.clone(),
            })
        } else {
            0
        };

        let new_id = ctx.vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/jar/Manifest;"),
            fields: {
                let mut f = crate::hash::InternalMap::default();
                f.insert("mainAttributes".to_string(), new_main);
                f.insert("entries".to_string(), new_entries);
                f.into()
            },
        });

        Some(Ok(Some(new_id as u64)))
    }

    "write" => {
        let this_id = ctx.this();
        let out_id = ctx.arg(1);
        let (main_attrs, entries) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
            (
                fields.get("mainAttributes").copied().unwrap_or(0),
                fields.get("entries").copied().unwrap_or(0),
            )
        } else {
            (0, 0)
        };

        let mut out_bytes = Vec::new();
        if main_attrs != 0 {
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(main_attrs) {
                let size = fields.coll_len() as u32;
                let mut main_list = Vec::new();
                for i in 0..size {
                    let k_id = fields.key_ref((i) as usize).copied().unwrap_or(0);
                    let v_id = fields.val_ref((i) as usize).copied().unwrap_or(0);
                    let k = super::common::string_arg(ctx.vm, k_id);
                    let v = super::common::string_arg(ctx.vm, v_id);

                    if !k.is_empty() {
                        main_list.push((k, v));
                    }
                }

                if let Some(pos) = main_list.iter().position(|(k, _)| k.eq_ignore_ascii_case("Manifest-Version")) {
                    let (k, v) = main_list.remove(pos);
                    write_manifest_line(&mut out_bytes, &format!("{}: {}", k, v));
                }

                for (k, v) in main_list {
                    write_manifest_line(&mut out_bytes, &format!("{}: {}", k, v));
                }
            }
        }

        out_bytes.extend_from_slice(b"\r\n");
        if entries != 0 {
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(entries) {
                let size = fields.coll_len() as u32;
                for i in 0..size {
                    let name_id = fields.key_ref((i) as usize).copied().unwrap_or(0);
                    let entry_attr_id = fields.val_ref((i) as usize).copied().unwrap_or(0);
                    let name = super::common::string_arg(ctx.vm, name_id);

                    if !name.is_empty() {
                        write_manifest_line(&mut out_bytes, &format!("Name: {}", name));
                        if let Some(DalvikObject::Instance { fields: ef, .. }) = ctx.vm.heap.get(entry_attr_id) {
                            let esize = ef.coll_len() as u32;
                            for j in 0..esize {
                                let ek_id = ef.key_ref((j) as usize).copied().unwrap_or(0);
                                let ev_id = ef.val_ref((j) as usize).copied().unwrap_or(0);
                                let ek = super::common::string_arg(ctx.vm, ek_id);
                                let ev = super::common::string_arg(ctx.vm, ev_id);

                                if !ek.is_empty() {
                                    write_manifest_line(&mut out_bytes, &format!("{}: {}", ek, ev));
                                }
                            }
                        }

                        out_bytes.extend_from_slice(b"\r\n");
                    }
                }
            }
        }

        write_to_stream(ctx.vm, out_id, &out_bytes);
        Some(Ok(None))
    }

        _ => None,
    }
}

#[cold]
#[inline(never)]
fn uuid_invoke(ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match ctx.method {
    "<init>" => {
        let this_id = ctx.this();
        let msb = ctx.arg_u64(1);
        let lsb = ctx.arg_u64(3);

        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
            fields.insert("mostSigBits_low".to_string(), msb as u32);
            fields.insert("mostSigBits_high".to_string(), (msb >> 32) as u32);
            fields.insert("leastSigBits_low".to_string(), lsb as u32);
            fields.insert("leastSigBits_high".to_string(), (lsb >> 32) as u32);
        }

        Some(ctx.ok_void())
    }

    "randomUUID" => {
        let (msb, lsb) = match generate_random_uuid() {
            Ok(pair) => pair,
            Err(e) => return Some(Err(e)),
        };
        let mut fields = crate::hash::InternalMap::default();
        fields.insert("mostSigBits_low".to_string(), msb as u32);
        fields.insert("mostSigBits_high".to_string(), (msb >> 32) as u32);
        fields.insert("leastSigBits_low".to_string(), lsb as u32);
        fields.insert("leastSigBits_high".to_string(), (lsb >> 32) as u32);

        let id = ctx.vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/UUID;"),
            fields: fields.into(),
        });

        Some(ctx.ok_val(id as u64))
    }

    "fromString" => {
        let name_id = ctx.arg(0);
        if name_id == 0 {
            return Some(Err("java.lang.NullPointerException".to_string()));
        }

        let s = ctx.string_arg(0);
        let (msb, lsb) = match parse_uuid_string(&s) {
            Ok(pair) => pair,
            Err(e) => return Some(Err(e)),
        };

        let mut fields = crate::hash::InternalMap::default();
        fields.insert("mostSigBits_low".to_string(), msb as u32);
        fields.insert("mostSigBits_high".to_string(), (msb >> 32) as u32);
        fields.insert("leastSigBits_low".to_string(), lsb as u32);
        fields.insert("leastSigBits_high".to_string(), (lsb >> 32) as u32);

        let id = ctx.vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/UUID;"),
            fields: fields.into(),
        });

        Some(ctx.ok_val(id as u64))
    }

    crate::vm::METHOD_TO_STRING => {
        let this_id = ctx.this();
        let (msb, lsb) = match ctx.vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let m_low = fields.get("mostSigBits_low").copied().unwrap_or(0) as u64;
                let m_high = fields.get("mostSigBits_high").copied().unwrap_or(0) as u64;
                let l_low = fields.get("leastSigBits_low").copied().unwrap_or(0) as u64;
                let l_high = fields.get("leastSigBits_high").copied().unwrap_or(0) as u64;
                (m_low | (m_high << 32), l_low | (l_high << 32))
            }
            _ => (0, 0),
        };

        let s = format_uuid(msb, lsb);
        let id = ctx.vm.heap.alloc_string(&s);
        Some(ctx.ok_val(id as u64))
    }

    "getMostSignificantBits" => {
        let this_id = ctx.this();
        let msb = match ctx.vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let low = fields.get("mostSigBits_low").copied().unwrap_or(0) as u64;
                let high = fields.get("mostSigBits_high").copied().unwrap_or(0) as u64;
                low | (high << 32)
            }
            _ => 0,
        };

        Some(ctx.ok_val(msb))
    }

    "getLeastSignificantBits" => {
        let this_id = ctx.this();
        let lsb = match ctx.vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let low = fields.get("leastSigBits_low").copied().unwrap_or(0) as u64;
                let high = fields.get("leastSigBits_high").copied().unwrap_or(0) as u64;
                low | (high << 32)
            }
            _ => 0,
        };

        Some(ctx.ok_val(lsb))
    }

    crate::vm::METHOD_EQUALS => {
        let this_id = ctx.this();
        let other_id = ctx.arg(1);
        if other_id == 0 {
            return Some(ctx.ok_bool(false));
        }

        let get_bits = |id: u32| match ctx.vm.heap.get(id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let m_low = fields.get("mostSigBits_low").copied().unwrap_or(0) as u64;
                let m_high = fields.get("mostSigBits_high").copied().unwrap_or(0) as u64;
                let l_low = fields.get("leastSigBits_low").copied().unwrap_or(0) as u64;
                let l_high = fields.get("leastSigBits_high").copied().unwrap_or(0) as u64;
                (m_low | (m_high << 32), l_low | (l_high << 32))
            }
            _ => (0, 0),
        };

        let (m1, l1) = get_bits(this_id);
        let (m2, l2) = get_bits(other_id);
        Some(ctx.ok_bool(m1 == m2 && l1 == l2))
    }

    crate::vm::METHOD_HASH_CODE => {
        let this_id = ctx.this();
        let (msb, lsb) = match ctx.vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let m_low = fields.get("mostSigBits_low").copied().unwrap_or(0) as u64;
                let m_high = fields.get("mostSigBits_high").copied().unwrap_or(0) as u64;
                let l_low = fields.get("leastSigBits_low").copied().unwrap_or(0) as u64;
                let l_high = fields.get("leastSigBits_high").copied().unwrap_or(0) as u64;
                (m_low | (m_high << 32), l_low | (l_high << 32))
            }
            _ => (0, 0),
        };

        let hilo = msb ^ lsb;
        let h = ((hilo >> 32) ^ hilo) as i32;
        Some(ctx.ok_val(h as u32 as u64))
    }

        _ => None,
    }
}

#[cold]
#[inline(never)]
fn regex_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("java/util/regex/Pattern", "compile") => {
            let regex_id = ctx.arg(0);
            if regex_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let regex_str = ctx.string_arg(0);
            let flags = ctx.args.get(1).copied().unwrap_or(0);
            let translated = super::common::java_regex_translate(&regex_str);
            let mut builder = regex::RegexBuilder::new(&translated);
            builder.case_insensitive((flags & 0x02) != 0);
            builder.multi_line((flags & 0x08) != 0);
            builder.dot_matches_new_line((flags & 0x20) != 0);

            if let Err(e) = builder.build() {
                return Some(Err(format!("java.util.regex.PatternSyntaxException: {}", e)));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_PATTERN.to_string(), regex_id);
            fields.insert("flags".to_string(), flags);

            let pid = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/regex/Pattern;"),
                fields: fields.into(),
            });

            Some(ctx.ok_val(pid as u64))
        }

        ("java/util/regex/Pattern", "matcher") => {
            let this_id = ctx.this();
            let input_id = ctx.arg(1);
            if input_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut m_fields = crate::hash::InternalMap::default();
            m_fields.insert(crate::vm::FIELD_PATTERN.to_string(), this_id);
            m_fields.insert("text".to_string(), input_id);
            match m_fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = 0, None => { m_fields.insert(crate::vm::FIELD_CURSOR.to_string(), 0); } }
            m_fields.insert("matched".to_string(), 0);
            m_fields.insert("group_count".to_string(), 0);
            m_fields.insert("append_pos".to_string(), 0);
            m_fields.insert("hit_end".to_string(), 0);

            let mid = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/regex/Matcher;"),
                fields: m_fields.into(),
            });

            Some(ctx.ok_val(mid as u64))
        }

        ("java/util/regex/Pattern", "pattern") | ("java/util/regex/Matcher", "pattern") => {
            let this_id = ctx.this();
            let pid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get(crate::vm::FIELD_PATTERN).copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(pid as u64))
        }

        ("java/util/regex/Pattern", "flags") => {
            let this_id = ctx.this();
            let f = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("flags").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(f as u64))
        }

        ("java/util/regex/Pattern", "matches") => {
            let regex_str = ctx.string_arg(0);
            let text = ctx.string_arg(1);
            let anchored = format!("^(?:{})$", super::common::java_regex_translate(&regex_str));

            match regex::Regex::new(&anchored) {
                Ok(re) => Some(ctx.ok_bool(re.is_match(&text))),
                Err(e) => Some(Err(format!("java.util.regex.PatternSyntaxException: {}", e))),
            }
        }

        ("java/util/regex/Pattern", "quote") => {
            let s = ctx.string_arg(0);
            let quoted = super::common::java_pattern_quote(&s);
            let id = ctx.vm.heap.alloc_string(&quoted);
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/regex/Matcher", "quoteReplacement") => {
            let s = ctx.string_arg(0);
            let quoted = super::common::java_quote_replacement(&s);
            let id = ctx.vm.heap.alloc_string(&quoted);
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/regex/Pattern", "split") => {
            let this_id = ctx.this();
            let input_str = ctx.string_arg(1);
            let limit = ctx.args.get(2).copied().unwrap_or(0) as i32;
            let (pattern_str, flags) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let p_id = fields.get(crate::vm::FIELD_PATTERN).copied().unwrap_or(0);
                    let s = ctx.vm.heap.get_string(p_id).unwrap_or("").to_string();
                    let f = fields.get("flags").copied().unwrap_or(0);
                    (s, f)
                }
                _ => ("".to_string(), 0),
            };

            let translated = super::common::java_regex_translate(&pattern_str);
            let mut builder = regex::RegexBuilder::new(&translated);
            builder.case_insensitive((flags & 0x02) != 0);
            let re = match builder.build() {
                Ok(r) => r,
                Err(e) => return Some(Err(format!("java.util.regex.PatternSyntaxException: {}", e))),
            };

            let mut parts: Vec<String> = if limit > 0 {
                re.splitn(&input_str, limit as usize)
                    .map(|s| s.to_string())
                    .collect()
            } else {
                re.split(&input_str).map(|s| s.to_string()).collect()
            };

            if limit == 0 {
                while parts.last().map_or(false, |s| s.is_empty()) {
                    parts.pop();
                }
            }

            let ids: Vec<u32> = parts
                .iter()
                .map(|p| ctx.vm.heap.alloc_string(p))
                .collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/String;"),
                data: ArrayData::Object(ids),
            });

            Some(ctx.ok_val(arr_id as u64))
        }

        ("java/util/regex/Matcher", "find") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let cursor = if ctx.args.len() > 1 {
                let start = ctx.arg_i32(1);
                if start < 0 {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }

                start as usize
            } else {
                match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        fields.get(crate::vm::FIELD_CURSOR).copied().unwrap_or(0) as usize
                    }
                    _ => 0,
                }
            };

            let (re, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            if cursor > text.len() {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("matched".to_string(), 0);
                }

                return Some(ctx.ok_bool(false));
            }

            let search_slice = &text[cursor..];
            if let Some(caps) = re.captures(search_slice) {
                let full = caps.get(0).unwrap();
                let match_start = cursor + full.start();
                let match_end = cursor + full.end();
                let next_cursor = if match_end == match_start {
                    match_end + 1
                } else {
                    match_end
                };

                let group_count = caps.len().saturating_sub(1);
                let mut group_ids = Vec::new();
                let mut start_indices = Vec::new();
                let mut end_indices = Vec::new();

                for i in 0..caps.len() {
                    if let Some(m) = caps.get(i) {
                        let s_id = ctx.vm.heap.alloc_string(m.as_str());
                        group_ids.push(s_id);
                        start_indices.push((cursor + m.start()) as u32);
                        end_indices.push((cursor + m.end()) as u32);
                    } else {
                        group_ids.push(0);
                        start_indices.push(u32::MAX);
                        end_indices.push(u32::MAX);
                    }
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("matched".to_string(), 1);
                    fields.insert("start".to_string(), match_start as u32);
                    fields.insert("end".to_string(), match_end as u32);
                    match fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = next_cursor as u32, None => { fields.insert(crate::vm::FIELD_CURSOR.to_string(), next_cursor as u32); } }
                    fields.insert("hit_end".to_string(), if match_end == text.len() { 1 } else { 0 });
                    fields.insert("group_count".to_string(), group_count as u32);
                    for (i, (&gid, (&st, &en))) in group_ids
                        .iter()
                        .zip(start_indices.iter().zip(end_indices.iter()))
                        .enumerate()
                    {
                        fields.insert(format!("group_{}", i), gid);
                        fields.insert(format!("start_{}", i), st);
                        fields.insert(format!("end_{}", i), en);
                    }
                }

                Some(ctx.ok_bool(true))
            } else {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert("matched".to_string(), 0);
                    fields.insert("hit_end".to_string(), 1);
                    match fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = text.len() as u32 + 1, None => { fields.insert(crate::vm::FIELD_CURSOR.to_string(), text.len() as u32 + 1); } }
                }

                Some(ctx.ok_bool(false))
            }
        }

        ("java/util/regex/Matcher", "matches") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let (re, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            if let Some(caps) = re.captures(&text) {
                let full = caps.get(0).unwrap();
                if full.start() == 0 && full.end() == text.len() {
                    let group_count = caps.len().saturating_sub(1);
                    let mut group_ids = Vec::new();
                    let mut start_indices = Vec::new();
                    let mut end_indices = Vec::new();

                    for i in 0..caps.len() {
                        if let Some(m) = caps.get(i) {
                            let s_id = ctx.vm.heap.alloc_string(m.as_str());
                            group_ids.push(s_id);
                            start_indices.push(m.start() as u32);
                            end_indices.push(m.end() as u32);
                        } else {
                            group_ids.push(0);
                            start_indices.push(u32::MAX);
                            end_indices.push(u32::MAX);
                        }
                    }

                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert("matched".to_string(), 1);
                        fields.insert("start".to_string(), 0);
                        fields.insert("end".to_string(), text.len() as u32);
                        fields.insert("group_count".to_string(), group_count as u32);
                        for (i, (&gid, (&st, &en))) in group_ids
                            .iter()
                            .zip(start_indices.iter().zip(end_indices.iter()))
                            .enumerate()
                        {
                            fields.insert(format!("group_{}", i), gid);
                            fields.insert(format!("start_{}", i), st);
                            fields.insert(format!("end_{}", i), en);
                        }
                    }

                    return Some(ctx.ok_bool(true));
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("matched".to_string(), 0);
            }

            Some(ctx.ok_bool(false))
        }

        ("java/util/regex/Matcher", "lookingAt") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let (re, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            if let Some(caps) = re.captures(&text) {
                let full = caps.get(0).unwrap();
                if full.start() == 0 {
                    let group_count = caps.len().saturating_sub(1);
                    let mut group_ids = Vec::new();
                    let mut start_indices = Vec::new();
                    let mut end_indices = Vec::new();

                    for i in 0..caps.len() {
                        if let Some(m) = caps.get(i) {
                            let s_id = ctx.vm.heap.alloc_string(m.as_str());
                            group_ids.push(s_id);
                            start_indices.push(m.start() as u32);
                            end_indices.push(m.end() as u32);
                        } else {
                            group_ids.push(0);
                            start_indices.push(u32::MAX);
                            end_indices.push(u32::MAX);
                        }
                    }

                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        fields.insert("matched".to_string(), 1);
                        fields.insert("start".to_string(), 0);
                        fields.insert("end".to_string(), full.end() as u32);
                        fields.insert("group_count".to_string(), group_count as u32);
                        for (i, (&gid, (&st, &en))) in group_ids
                            .iter()
                            .zip(start_indices.iter().zip(end_indices.iter()))
                            .enumerate()
                        {
                            fields.insert(format!("group_{}", i), gid);
                            fields.insert(format!("start_{}", i), st);
                            fields.insert(format!("end_{}", i), en);
                        }
                    }

                    return Some(ctx.ok_bool(true));
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("matched".to_string(), 0);
            }

            Some(ctx.ok_bool(false))
        }

        ("java/util/regex/Matcher", "group") => {
            let this_id = ctx.this();
            if ctx.sig_is(&["(Ljava/lang/String;)Ljava/lang/String;"]) {
                let name_id = ctx.arg(1);
                let is_matched = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get("matched").copied().unwrap_or(0) != 0,
                    _ => false,
                };

                if !is_matched {
                    return Some(Err("java.lang.IllegalStateException: No match found".to_string()));
                }

                let name = ctx.vm.heap.get_string(name_id).map(|s| s.to_string()).unwrap_or_default();
                let (re, _) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                    Ok(pair) => pair,
                    Err(e) => return Some(Err(e)),
                };

                let idx = match super::common::capture_index_of(&re, &name) {
                    Some(i) => i,
                    None => return Some(Err(format!("java.lang.IllegalArgumentException: No group with name <{}>", name))),
                };

                let gid = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(&format!("group_{}", idx)).copied().unwrap_or(0),
                    _ => 0,
                };

                return Some(ctx.ok_val(gid as u64));
            }

            let group_idx = ctx.args.get(1).copied().unwrap_or(0);
            let (is_matched, count) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("matched").copied().unwrap_or(0) != 0,
                    fields.get("group_count").copied().unwrap_or(0),
                ),
                _ => (false, 0),
            };

            if !is_matched {
                return Some(Err("java.lang.IllegalStateException: No match found".to_string()));
            }

            if group_idx > count {
                return Some(Err(format!(
                    "java.lang.IndexOutOfBoundsException: No group {}",
                    group_idx
                )));
            }

            let gid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get(&format!("group_{}", group_idx)).copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(gid as u64))
        }

        ("java/util/regex/Matcher", "groupCount") => {
            let this_id = ctx.this();
            let count = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get("group_count").copied().unwrap_or(0)
                }
                _ => 0,
            };

            Some(ctx.ok_val(count as u64))
        }

        ("java/util/regex/Matcher", "start") => {
            let this_id = ctx.this();
            let group_idx = ctx.args.get(1).copied().unwrap_or(0);
            let (is_matched, count) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("matched").copied().unwrap_or(0) != 0,
                    fields.get("group_count").copied().unwrap_or(0),
                ),
                _ => (false, 0),
            };

            if !is_matched {
                return Some(Err("java.lang.IllegalStateException: No match found".to_string()));
            }

            if group_idx > count {
                return Some(Err(format!(
                    "java.lang.IndexOutOfBoundsException: No group {}",
                    group_idx
                )));
            }

            let st = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get(&format!("start_{}", group_idx)).copied().unwrap_or(u32::MAX)
                }
                _ => u32::MAX,
            };

            Some(ctx.ok_val(st as i32 as u32 as u64))
        }

        ("java/util/regex/Matcher", "end") => {
            let this_id = ctx.this();
            let group_idx = ctx.args.get(1).copied().unwrap_or(0);
            let (is_matched, count) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("matched").copied().unwrap_or(0) != 0,
                    fields.get("group_count").copied().unwrap_or(0),
                ),
                _ => (false, 0),
            };

            if !is_matched {
                return Some(Err("java.lang.IllegalStateException: No match found".to_string()));
            }

            if group_idx > count {
                return Some(Err(format!(
                    "java.lang.IndexOutOfBoundsException: No group {}",
                    group_idx
                )));
            }

            let en = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    fields.get(&format!("end_{}", group_idx)).copied().unwrap_or(u32::MAX)
                }
                _ => u32::MAX,
            };

            Some(ctx.ok_val(en as i32 as u32 as u64))
        }

        ("java/util/regex/Matcher", "replaceAll") => {
            let this_id = ctx.this();
            let repl = ctx.string_arg(1);
            let (re, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            match super::common::regex_replace_java(&re, &text, &repl, false) {
                Ok(res) => {
                    let id = ctx.vm.heap.alloc_string(&res);
                    Some(ctx.ok_val(id as u64))
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/regex/Matcher", "replaceFirst") => {
            let this_id = ctx.this();
            let repl = ctx.string_arg(1);
            let (re, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            match super::common::regex_replace_java(&re, &text, &repl, true) {
                Ok(res) => {
                    let id = ctx.vm.heap.alloc_string(&res);
                    Some(ctx.ok_val(id as u64))
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/regex/Matcher", "appendReplacement") => {
            let this_id = ctx.this();
            let sb_id = ctx.arg(1);
            let repl_id = ctx.arg(2);
            let (matched, append_pos, start0, end0, group_count) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("matched").copied().unwrap_or(0) != 0,
                    fields.get("append_pos").copied().unwrap_or(0) as usize,
                    fields.get("start_0").copied().unwrap_or(0) as usize,
                    fields.get("end_0").copied().unwrap_or(0) as usize,
                    fields.get("group_count").copied().unwrap_or(0) as usize,
                ),
                _ => (false, 0, 0, 0, 0),
            };

            if !matched {
                return Some(Err("java.lang.IllegalStateException: No match found".to_string()));
            }

            let (re, text) = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair,
                Err(e) => return Some(Err(e)),
            };

            let repl = ctx.vm.heap.get_string(repl_id).map(|s| s.to_string()).unwrap_or_default();
            let group_strings: Vec<Option<String>> = (0..=group_count)
                .map(|i| match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let gid = fields.get(&format!("group_{}", i)).copied().unwrap_or(0);
                        if gid != 0 { ctx.vm.heap.get_string(gid).map(|s| s.to_string()) } else { None }
                    }
                    _ => None,
                })
                .collect();
            let expanded = match super::common::expand_java_replacement(&repl, group_count, |idx| group_strings.get(idx).cloned().unwrap_or(None), |name| super::common::capture_index_of(&re, name)) {
                Ok(s) => s,
                Err(e) => return Some(Err(e)),
            };

            let mut addition = String::new();
            if append_pos <= start0 && start0 <= text.len() {
                addition.push_str(&text[append_pos..start0]);
            }

            addition.push_str(&expanded);
            let cur = match ctx.vm.heap.get(sb_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let vid = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
                    ctx.vm.heap.get_string(vid).map(|s| s.to_string()).unwrap_or_default()
                }
                _ => String::new(),
            };

            let new_id = ctx.vm.heap.alloc_string_owned(format!("{}{}", cur, addition));
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(sb_id) {
                fields.insert(crate::vm::FIELD_VALUE.to_string(), new_id);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("append_pos".to_string(), end0 as u32);
            }

            Some(ctx.ok_val(sb_id as u64))
        }

        ("java/util/regex/Matcher", "appendTail") => {
            let this_id = ctx.this();
            let sb_id = ctx.arg(1);
            let append_pos = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("append_pos").copied().unwrap_or(0) as usize,
                _ => 0,
            };

            let text = match get_matcher_regex_and_text(ctx.vm, this_id) {
                Ok(pair) => pair.1,
                Err(e) => return Some(Err(e)),
            };

            let tail = if append_pos <= text.len() { text[append_pos..].to_string() } else { String::new() };
            let cur = match ctx.vm.heap.get(sb_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let vid = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0);
                    ctx.vm.heap.get_string(vid).map(|s| s.to_string()).unwrap_or_default()
                }
                _ => String::new(),
            };

            let new_id = ctx.vm.heap.alloc_string_owned(format!("{}{}", cur, tail));
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(sb_id) {
                fields.insert(crate::vm::FIELD_VALUE.to_string(), new_id);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("append_pos".to_string(), text.len() as u32);
            }

            Some(ctx.ok_val(sb_id as u64))
        }

        ("java/util/regex/Matcher", "hitEnd") => {
            let this_id = ctx.this();
            let hit = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get("hit_end").copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_bool(hit != 0))
        }

        ("java/util/regex/Matcher", "reset") => {
            let this_id = ctx.this();
            let new_input = ctx.args.get(1).copied();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                if let Some(input_id) = new_input {
                    fields.insert("text".to_string(), input_id);
                }
                match fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = 0, None => { fields.insert(crate::vm::FIELD_CURSOR.to_string(), 0); } }
                fields.insert("matched".to_string(), 0);
                fields.insert("append_pos".to_string(), 0);
                fields.insert("hit_end".to_string(), 0);
            }

            Some(ctx.ok_val(this_id as u64))
        }

        _ => None,
    }
}

#[cold]
#[inline(never)]
fn optional_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("java/util/Optional", "empty") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Optional;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Optional", "of") | ("java/util/Optional", "ofNullable") => {
            let val_id = ctx.arg(0);
            if ctx.method == "of" && val_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let is_present = if val_id == 0 { 0 } else { 1 };
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("present".to_string(), is_present);
            fields.insert(crate::vm::FIELD_VALUE.to_string(), val_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Optional;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Optional", "isPresent")
        | ("java/util/Optional", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/OptionalLong", "isPresent")
        | ("java/util/OptionalLong", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/OptionalDouble", "isPresent")
        | ("java/util/OptionalDouble", crate::vm::METHOD_IS_EMPTY) => {
            let this_id = ctx.this();
            let present = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("present").copied().unwrap_or(0)
            } else {
                0
            };

            let result = if ctx.method == "isPresent" {
                present
            } else {
                1 - present
            };

            Some(Ok(Some(result as u64)))
        }

        ("java/util/Optional", "ifPresent") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            let (present, val) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get("present").copied().unwrap_or(0), fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            if present != 0 && consumer_id != 0 {
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[val]) {
                    return Some(Err(e));
                }
            }

            Some(Ok(None))
        }

        ("java/util/Optional", crate::vm::METHOD_GET) | ("java/util/OptionalInt", "getAsInt") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/util/Optional", "orElse") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.get("present").copied().unwrap_or(0) != 0 {
                    return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
                }
            }

            Some(Ok(Some(other_id as u64)))
        }

        ("java/util/Optional", "map") => {
            let this_id = ctx.this();
            let func_id = ctx.arg(1);
            let (present, val) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get("present").copied().unwrap_or(0), fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            if present == 0 {
                let id = make_optional(ctx.vm, None);
                return Some(Ok(Some(id as u64)));
            }

            let res = match invoke_instance_method(ctx.vm, func_id, "apply", &[val]) {
                Ok(r) => r as u32,
                Err(e) => return Some(Err(e)),
            };

            let id = make_optional(ctx.vm, if res == 0 { None } else { Some(res) });
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Optional", "filter") => {
            let this_id = ctx.this();
            let pred_id = ctx.arg(1);
            let (present, val) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get("present").copied().unwrap_or(0), fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            if present == 0 {
                let id = make_optional(ctx.vm, None);
                return Some(Ok(Some(id as u64)));
            }

            let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[val]) {
                Ok(r) => r,
                Err(e) => return Some(Err(e)),
            };

            let id = make_optional(ctx.vm, if res != 0 { Some(val) } else { None });
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Optional", "flatMap") => {
            let this_id = ctx.this();
            let func_id = ctx.arg(1);
            let (present, val) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get("present").copied().unwrap_or(0), fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            if present == 0 {
                let id = make_optional(ctx.vm, None);
                return Some(Ok(Some(id as u64)));
            }

            let res = match invoke_instance_method(ctx.vm, func_id, "apply", &[val]) {
                Ok(r) => r as u32,
                Err(e) => return Some(Err(e)),
            };

            if res == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            Some(Ok(Some(res as u64)))
        }

        ("java/util/Optional", "orElseGet") => {
            let this_id = ctx.this();
            let supplier_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.get("present").copied().unwrap_or(0) != 0 {
                    return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
                }
            }

            let res = match invoke_instance_method(ctx.vm, supplier_id, crate::vm::METHOD_GET, &[]) {
                Ok(r) => r,
                Err(e) => return Some(Err(e)),
            };

            Some(Ok(Some(res)))
        }

        ("java/util/Optional", "orElseThrow") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.get("present").copied().unwrap_or(0) != 0 {
                    return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
                }
            }

            if ctx.sig.unwrap_or("").contains("Supplier") {
                let supplier_id = ctx.arg(1);
                let res = match invoke_instance_method(ctx.vm, supplier_id, crate::vm::METHOD_GET, &[]) {
                    Ok(r) => r as u32,
                    Err(e) => return Some(Err(e)),
                };

                let exc_class = match ctx.vm.heap.get(res) {
                    Some(DalvikObject::Instance { class_name, .. }) => crate::native::common::clean_class_name(class_name).replace('/', "."),
                    _ => "java.lang.RuntimeException".to_string(),
                };

                return Some(Err(exc_class));
            }

            Some(Err("java.util.NoSuchElementException".to_string()))
        }

        ("java/util/OptionalInt", "empty") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/OptionalInt;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalInt", "of") => {
            let val = ctx.this();
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("present".to_string(), 1);
            fields.insert(crate::vm::FIELD_VALUE.to_string(), val);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/OptionalInt;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalInt", "isPresent") => {
            let this_id = ctx.this();
            let present = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get("present").copied().unwrap_or(0)
            } else { 0 };
            Some(Ok(Some(present as u64)))
        }

        ("java/util/OptionalInt", "orElse") => {
            let this_id = ctx.this();
            let other = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.get("present").copied().unwrap_or(0) != 0 {
                    return Some(Ok(Some(fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64)));
                }
            }

            Some(Ok(Some(other as u64)))
        }

        ("java/util/OptionalLong", "empty") => {
            let id = make_optional_long(ctx.vm, None);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalLong", "of") => {
            let id = make_optional_long(ctx.vm, Some(ctx.arg_u64(0) as i64));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalLong", "getAsLong") => {
            let this_id = ctx.this();
            match optional_long_value(ctx.vm, this_id) {
                Some(v) => Some(Ok(Some(v as u64))),
                None => Some(Err("java.util.NoSuchElementException".to_string())),
            }
        }

        ("java/util/OptionalLong", "orElse") => {
            let this_id = ctx.this();
            match optional_long_value(ctx.vm, this_id) {
                Some(v) => Some(Ok(Some(v as u64))),
                None => Some(Ok(Some(ctx.arg_u64(1)))),
            }
        }

        ("java/util/OptionalLong", "ifPresent") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            if let Some(v) = optional_long_value(ctx.vm, this_id) {
                if consumer_id != 0 {
                    let bits = v as u64;
                    if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[bits as u32, (bits >> 32) as u32]) {
                        return Some(Err(e));
                    }
                }
            }

            Some(Ok(None))
        }

        ("java/util/OptionalDouble", "empty") => {
            let id = make_optional_double(ctx.vm, None);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalDouble", "of") => {
            let id = make_optional_double(ctx.vm, Some(f64::from_bits(ctx.arg_u64(0))));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/OptionalDouble", "getAsDouble") => {
            let this_id = ctx.this();
            match optional_double_value(ctx.vm, this_id) {
                Some(v) => Some(Ok(Some(v.to_bits()))),
                None => Some(Err("java.util.NoSuchElementException".to_string())),
            }
        }

        ("java/util/OptionalDouble", "orElse") => {
            let this_id = ctx.this();
            match optional_double_value(ctx.vm, this_id) {
                Some(v) => Some(Ok(Some(v.to_bits()))),
                None => Some(Ok(Some(ctx.arg_u64(1)))),
            }
        }

        ("java/util/OptionalDouble", "ifPresent") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            if let Some(v) = optional_double_value(ctx.vm, this_id) {
                if consumer_id != 0 {
                    let bits = v.to_bits();
                    if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[bits as u32, (bits >> 32) as u32]) {
                        return Some(Err(e));
                    }
                }
            }

            Some(Ok(None))
        }

        _ => None,
    }
}

#[cold]
#[inline(never)]
fn calendar_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("java/util/Date", "<init>") => {
            let this_id = ctx.this();
            let ms = if ctx.args.len() > 1 {
                ctx.arg_u64(1)
            } else {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0)
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
                fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
            }

            Some(ctx.ok_void())
        }

        ("java/util/Date", "getTime") | ("java/util/Calendar", "getTimeInMillis") | ("java/util/GregorianCalendar", "getTimeInMillis") => {
            let this_id = ctx.this();
            let ms = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            Some(ctx.ok_val(ms))
        }

        ("java/util/Date", "setTime") | ("java/util/Calendar", "setTimeInMillis") | ("java/util/GregorianCalendar", "setTimeInMillis") => {
            let this_id = ctx.this();
            let ms = ctx.arg_u64(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
                fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
            }

            Some(ctx.ok_void())
        }

        ("java/util/Date", "before") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let get_ms = |id: u32| match ctx.vm.heap.get(id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            Some(ctx.ok_bool(get_ms(this_id) < get_ms(other_id)))
        }

        ("java/util/Date", "after") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let get_ms = |id: u32| match ctx.vm.heap.get(id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            Some(ctx.ok_bool(get_ms(this_id) > get_ms(other_id)))
        }

        ("java/util/Date", crate::vm::METHOD_COMPARE_TO) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let get_ms = |id: u32| match ctx.vm.heap.get(id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            let t1 = get_ms(this_id);
            let t2 = get_ms(other_id);
            let cmp = if t1 < t2 { -1i32 } else if t1 > t2 { 1i32 } else { 0i32 };
            Some(ctx.ok_val(cmp as u32 as u64))
        }

        ("java/util/Date", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let get_ms = |id: u32| match ctx.vm.heap.get(id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            Some(ctx.ok_bool(get_ms(this_id) == get_ms(other_id)))
        }

        ("java/util/Date", "clone") => {
            let this_id = ctx.this();
            let copied = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.clone(),
                _ => crate::vm::InstanceFields::default(),
            };
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Date;"),
                fields: copied,
            });
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/Date", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let ms = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    (low | (high << 32)) as i64
                }
                _ => 0,
            };
            let p = cal_parts(ms, 0);
            let dow_names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
            let month_names = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            let text = format!(
                "{} {} {:02} {:02}:{:02}:{:02} UTC {}",
                dow_names[((p.dow - 1) % 7) as usize],
                month_names[(p.month % 12) as usize],
                p.day, p.hour, p.min, p.sec, p.year
            );
            let id = ctx.vm.heap.alloc_string(&text);
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/Calendar", "getInstance") | ("java/util/GregorianCalendar", "getInstance") => {
            let ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let mut tz_offset = 0i32;
            let mut tz_sid = 0u32;

            for i in 0..ctx.args.len() {
                let a = ctx.arg(i);
                if a != 0 {
                    if let Some(DalvikObject::Instance { class_name, fields }) = ctx.vm.heap.get(a) {
                        if class_name.contains("TimeZone") {
                            tz_offset = fields.get(crate::vm::FIELD_RAW_OFFSET).copied().unwrap_or(0) as i32;
                            tz_sid = fields.get(crate::vm::FIELD_TZ_ID).copied().unwrap_or(0);
                        }
                    }
                }
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
            fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
            fields.insert("tz_offset".to_string(), tz_offset as u32);

            if tz_sid != 0 {
                fields.insert(crate::vm::FIELD_TZ_ID.to_string(), tz_sid);
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/GregorianCalendar;"),
                fields: fields.into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/util/Calendar", "<init>") | ("java/util/GregorianCalendar", "<init>") => {
            let this_id = ctx.this();
            let mut tz_offset = 0i32;
            let mut tz_sid = 0u32;
            let mut numeric: Vec<i32> = Vec::new();
            let sig = ctx.sig.unwrap_or("");

            if sig.contains("TimeZone") {
                let a = ctx.arg(1);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(a) {
                    tz_offset = fields.get(crate::vm::FIELD_RAW_OFFSET).copied().unwrap_or(0) as i32;
                    tz_sid = fields.get(crate::vm::FIELD_TZ_ID).copied().unwrap_or(0);
                }
            } else if !sig.contains('L') {
                for i in 1..ctx.args.len() {
                    numeric.push(ctx.arg(i) as i32);
                }
            }

            let ms = if numeric.len() >= 3 {
                let sec = if numeric.len() >= 6 { numeric[5] as u32 } else { 0 };
                let min = if numeric.len() >= 5 { numeric[4] as u32 } else { 0 };
                let hour = if numeric.len() >= 4 { numeric[3] as u32 } else { 0 };
                cal_ms_from_parts(numeric[0], numeric[1] as u32, numeric[2] as u32, hour, min, sec, 0, tz_offset as i64)
            } else {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0)
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
                fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
                fields.insert("tz_offset".to_string(), tz_offset as u32);

                if tz_sid != 0 {
                    fields.insert(crate::vm::FIELD_TZ_ID.to_string(), tz_sid);
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/GregorianCalendar", "isLeapYear") => {
            let year = ctx.arg(1) as i32;
            Some(ctx.ok_bool(is_leap_year(year)))
        }

        ("java/util/TimeZone", "getTimeZone") => {
            let id_str = ctx.string_arg(0);
            let (offset, out_id) = tz_parse(&id_str);
            let sid = ctx.vm.heap.alloc_string(&out_id);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TZ_ID.to_string(), sid);
            fields.insert(crate::vm::FIELD_RAW_OFFSET.to_string(), offset as u32);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/TimeZone;"),
                fields: fields.into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/util/TimeZone", "setDefault") => {
            let zone = ctx.arg(0);
            ctx.vm.set_static_field("Ljava/util/TimeZone;", "defaultZone", zone as u64);
            Some(ctx.ok_void())
        }

        ("java/util/TimeZone", "getDefault") => {
            let stored = ctx.vm.get_static_field("Ljava/util/TimeZone;", "defaultZone") as u32;
            if stored != 0 {
                if let Some(crate::vm::DalvikObject::Instance { class_name, fields }) = ctx.vm.heap.get(stored).cloned() {
                    let id = ctx.vm.heap.alloc(crate::vm::DalvikObject::Instance { class_name, fields });
                    return Some(ctx.ok_val(id as u64));
                }
            }

            let sid = ctx.vm.heap.alloc_string("GMT");
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TZ_ID.to_string(), sid);
            fields.insert(crate::vm::FIELD_RAW_OFFSET.to_string(), 0);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/TimeZone;"),
                fields: fields.into(),
            });

            Some(ctx.ok_val(id as u64))
        }

        ("java/util/TimeZone", "getID") | ("java/util/TimeZone", "getDisplayName") => {
            let this_id = ctx.this();
            let sid = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_TZ_ID).copied().unwrap_or(0),
                _ => 0,
            };

            if sid != 0 {
                return Some(ctx.ok_val(sid as u64));
            }

            let id = ctx.vm.heap.alloc_string("GMT");
            Some(ctx.ok_val(id as u64))
        }

        ("java/util/TimeZone", "getRawOffset") => {
            let this_id = ctx.this();
            let off = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_RAW_OFFSET).copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(off as u64))
        }

        ("java/util/TimeZone", "getOffset") => {
            let this_id = ctx.this();
            if ctx.sig_is(&["(J)I"]) {
                if let Some(zid) = cal_tz_id(ctx.vm, this_id) {
                    if let Some((raw, dst)) = iana_offsets_at(&zid, ctx.arg_u64(1) as i64) {
                        return Some(ctx.ok_val((raw + dst) as u32 as u64));
                    }
                }
            }

            let off = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_RAW_OFFSET).copied().unwrap_or(0),
                _ => 0,
            };

            Some(ctx.ok_val(off as u64))
        }

        ("java/util/Calendar", "setTimeZone") | ("java/util/GregorianCalendar", "setTimeZone") => {
            let this_id = ctx.this();
            let tz_arg = ctx.arg(1);
            let (off, sid) = match ctx.vm.heap.get(tz_arg) {
                Some(DalvikObject::Instance { fields, .. }) => (fields.get(crate::vm::FIELD_RAW_OFFSET).copied().unwrap_or(0), fields.get(crate::vm::FIELD_TZ_ID).copied().unwrap_or(0)),
                _ => (0, 0),
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("tz_offset".to_string(), off);
                if sid != 0 {
                    fields.insert(crate::vm::FIELD_TZ_ID.to_string(), sid);
                } else {
                    fields.remove(crate::vm::FIELD_TZ_ID);
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/TimeZone", "setRawOffset") => {
            let this_id = ctx.this();
            let off = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_RAW_OFFSET.to_string(), off);
            }

            Some(ctx.ok_void())
        }

        ("java/util/Calendar", "getTime") | ("java/util/GregorianCalendar", "getTime") => {
            let this_id = ctx.this();
            let ms = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            let mut d_fields = crate::hash::InternalMap::default();
            d_fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
            d_fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);

            let d_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Date;"),
                fields: d_fields.into(),
            });

            Some(ctx.ok_val(d_id as u64))
        }

        ("java/util/Calendar", "setTime") | ("java/util/GregorianCalendar", "setTime") => {
            let this_id = ctx.this();
            let date_id = ctx.arg(1);
            let ms = match ctx.vm.heap.get(date_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let low = fields.get(crate::vm::FIELD_TIME_LOW).copied().unwrap_or(0) as u64;
                    let high = fields.get(crate::vm::FIELD_TIME_HIGH).copied().unwrap_or(0) as u64;
                    low | (high << 32)
                }
                _ => 0,
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_TIME_LOW.to_string(), ms as u32);
                fields.insert(crate::vm::FIELD_TIME_HIGH.to_string(), (ms >> 32) as u32);
            }

            Some(ctx.ok_void())
        }

        ("java/util/Calendar", crate::vm::METHOD_GET) | ("java/util/GregorianCalendar", crate::vm::METHOD_GET) => {
            let this_id = ctx.this();
            let field = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if let Some(&val) = fields.get(&format!("field_{}", field)) {
                    return Some(ctx.ok_val(val as u64));
                }
            }

            let ms = cal_get_millis(ctx.vm, this_id);
            let (off, raw, dst) = cal_effective_offset(ctx.vm, this_id, ms);
            let p = cal_parts(ms, off);
            let val: u32 = match field {
                0 => 1,
                1 => p.year as u32,
                2 => p.month,
                3 => cal_week_of_year(p.year, p.doy),
                4 => cal_week_of_month(p.year, p.month, p.day),
                5 => p.day,
                6 => p.doy,
                7 => p.dow,
                8 => (p.day - 1) / 7 + 1,
                9 => if p.hour < 12 { 0 } else { 1 },
                10 => p.hour % 12,
                11 => p.hour,
                12 => p.min,
                13 => p.sec,
                14 => p.millis,
                15 => raw as u32,
                16 => dst as u32,
                _ => 0,
            };

            Some(ctx.ok_val(val as u64))
        }

        ("java/util/Calendar", "set") | ("java/util/GregorianCalendar", "set") => {
            let this_id = ctx.this();
            let (off, _, _) = cal_effective_offset(ctx.vm, this_id, cal_get_millis(ctx.vm, this_id));
            let ms = cal_get_millis(ctx.vm, this_id);
            let p = cal_parts(ms, off);
            let (mut year, mut month, mut day, mut hour, mut min, mut sec, mut millis) = (p.year, p.month, p.day, p.hour, p.min, p.sec, p.millis);

            if ctx.args.len() == 3 {
                let field = ctx.arg(1);
                let value = ctx.arg(2) as i32;
                match field {
                    1 => year = value,
                    2 => month = value as u32,
                    5 => day = value as u32,

                    6 => {
                        let days = days_from_civil(year, 0, 1) + (value as i64 - 1);
                        let (y2, m2, d2) = civil_from_days(days);
                        year = y2;
                        month = m2;
                        day = d2;
                    }
                    9 => hour = (hour % 12) + (value as u32) * 12,
                    10 => hour = (hour / 12) * 12 + (value as u32) % 12,
                    11 => hour = value as u32,
                    12 => min = value as u32,
                    13 => sec = value as u32,
                    14 => millis = value as u32,
                    _ => {}
                }
            } else if ctx.args.len() >= 4 {
                year = ctx.arg(1) as i32;
                month = ctx.arg(2);
                day = ctx.arg(3);

                if ctx.args.len() >= 6 {
                    hour = ctx.arg(4);
                    min = ctx.arg(5);
                }

                if ctx.args.len() >= 7 {
                    sec = ctx.arg(6);
                }
            }

            let new_ms = cal_parts_to_ms(ctx.vm, this_id, year, month, day, hour, min, sec, millis, off);
            cal_store_millis(ctx.vm, this_id, new_ms);
            Some(ctx.ok_void())
        }

        ("java/util/Calendar", "clear") | ("java/util/GregorianCalendar", "clear") => {
            // Millis-based model: clearing resets to epoch defaults,
            // clear(field) resets that one component to its epoch
            // value. Later set calls overwrite components as usual.
            let this_id = ctx.this();
            let ms = cal_get_millis(ctx.vm, this_id);
            let (off, _, _) = cal_effective_offset(ctx.vm, this_id, ms);
            let p = cal_parts(ms, off);
            let (mut year, mut month, mut day, mut hour, mut min, mut sec, mut millis) =
                (p.year, p.month, p.day, p.hour, p.min, p.sec, p.millis);

            if ctx.args.len() == 1 {
                year = 1970;
                month = 0;
                day = 1;
                hour = 0;
                min = 0;
                sec = 0;
                millis = 0;
            } else {
                match ctx.arg(1) {
                    1 => year = 1970,
                    2 => month = 0,
                    5 => day = 1,
                    6 => {
                        month = 0;
                        day = 1;
                    }
                    9 | 10 | 11 => hour = 0,
                    12 => min = 0,
                    13 => sec = 0,
                    14 => millis = 0,
                    _ => {}
                }
            }

            let new_ms = cal_parts_to_ms(ctx.vm, this_id, year, month, day, hour, min, sec, millis, off);
            cal_store_millis(ctx.vm, this_id, new_ms);
            Some(ctx.ok_void())
        }

        ("java/util/Calendar", crate::vm::METHOD_ADD) | ("java/util/GregorianCalendar", crate::vm::METHOD_ADD) => {
            let this_id = ctx.this();
            let field = ctx.arg(1);
            let amount = ctx.arg(2) as i32;
            let ms = cal_get_millis(ctx.vm, this_id);
            let (off, _, _) = cal_effective_offset(ctx.vm, this_id, ms);
            let p = cal_parts(ms, off);
            let new_ms = match field {
                1 => {
                    let y = p.year + amount;
                    let d = p.day.min(month_len(y, p.month));
                    cal_parts_to_ms(ctx.vm, this_id, y, p.month, d, p.hour, p.min, p.sec, p.millis, off)
                }
                2 => {
                    let total = p.year as i64 * 12 + p.month as i64 + amount as i64;
                    let y = total.div_euclid(12) as i32;
                    let m0 = total.rem_euclid(12) as u32;
                    let d = p.day.min(month_len(y, m0));
                    cal_parts_to_ms(ctx.vm, this_id, y, m0, d, p.hour, p.min, p.sec, p.millis, off)
                }
                3 => ms + amount as i64 * 7 * 86400000,
                5 | 6 | 7 => ms + amount as i64 * 86400000,
                9 => ms + amount as i64 * 12 * 3600000,
                10 | 11 => ms + amount as i64 * 3600000,
                12 => ms + amount as i64 * 60000,
                13 => ms + amount as i64 * 1000,
                14 => ms + amount as i64,
                _ => ms,
            };

            cal_store_millis(ctx.vm, this_id, new_ms);
            Some(ctx.ok_void())
        }

        ("java/util/Calendar", "roll") | ("java/util/GregorianCalendar", "roll") => {
            let this_id = ctx.this();
            let field = ctx.arg(1);
            let amount = ctx.arg(2) as i32;
            let ms = cal_get_millis(ctx.vm, this_id);
            let (off, _, _) = cal_effective_offset(ctx.vm, this_id, ms);
            let p = cal_parts(ms, off);
            let new_ms = match field {
                1 => {
                    let y = p.year + amount;
                    let d = p.day.min(month_len(y, p.month));
                    cal_parts_to_ms(ctx.vm, this_id, y, p.month, d, p.hour, p.min, p.sec, p.millis, off)
                }
                2 => {
                    let m0 = (p.month as i64 + amount as i64).rem_euclid(12) as u32;
                    let d = p.day.min(month_len(p.year, m0));
                    cal_parts_to_ms(ctx.vm, this_id, p.year, m0, d, p.hour, p.min, p.sec, p.millis, off)
                }
                5 => {
                    let ml = month_len(p.year, p.month) as i64;
                    let d = ((p.day as i64 - 1 + amount as i64).rem_euclid(ml) + 1) as u32;
                    cal_parts_to_ms(ctx.vm, this_id, p.year, p.month, d, p.hour, p.min, p.sec, p.millis, off)
                }
                6 => {
                    let yl = if is_leap_year(p.year) { 366 } else { 365 };
                    let doy = ((p.doy as i64 - 1 + amount as i64).rem_euclid(yl) + 1) as u32;
                    let days = days_from_civil(p.year, 0, 1) + (doy as i64 - 1);
                    let (_, m2, d2) = civil_from_days(days);
                    cal_parts_to_ms(ctx.vm, this_id, p.year, m2, d2, p.hour, p.min, p.sec, p.millis, off)
                }
                11 => cal_parts_to_ms(ctx.vm, this_id, p.year, p.month, p.day, (p.hour as i64 + amount as i64).rem_euclid(24) as u32, p.min, p.sec, p.millis, off),
                12 => cal_parts_to_ms(ctx.vm, this_id, p.year, p.month, p.day, p.hour, (p.min as i64 + amount as i64).rem_euclid(60) as u32, p.sec, p.millis, off),
                13 => cal_parts_to_ms(ctx.vm, this_id, p.year, p.month, p.day, p.hour, p.min, (p.sec as i64 + amount as i64).rem_euclid(60) as u32, p.millis, off),
                _ => ms,
            };

            cal_store_millis(ctx.vm, this_id, new_ms);
            Some(ctx.ok_void())
        }

        ("java/util/Calendar", crate::vm::METHOD_COMPARE_TO) | ("java/util/GregorianCalendar", crate::vm::METHOD_COMPARE_TO) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let t1 = cal_get_millis(ctx.vm, this_id);
            let t2 = cal_get_millis(ctx.vm, other_id);
            let cmp = if t1 < t2 { -1i32 } else if t1 > t2 { 1i32 } else { 0i32 };

            Some(ctx.ok_val(cmp as u32 as u64))
        }

        ("java/util/Calendar", "getActualMaximum") | ("java/util/GregorianCalendar", "getActualMaximum") => {
            let this_id = ctx.this();
            let field = ctx.arg(1);
            let max_ms = cal_get_millis(ctx.vm, this_id);
            let (max_off, _, _) = cal_effective_offset(ctx.vm, this_id, max_ms);
            let p = cal_parts(max_ms, max_off);
            let val: u32 = match field {
                0 => 1,
                1 => cal_actual_max_year(&p, max_off),
                3 => cal_weeks_in_year(p.year),
                4 => cal_week_of_month(p.year, p.month, month_len(p.year, p.month)),
                5 => month_len(p.year, p.month),
                6 => if is_leap_year(p.year) { 366 } else { 365 },
                7 => 7,
                8 => (month_len(p.year, p.month) - ((p.day - 1) % 7 + 1)) / 7 + 1,
                11 => 23,
                12 | 13 => 59,
                14 => 999,
                _ => 0,
            };

            Some(ctx.ok_val(val as u64))
        }

        ("java/util/Calendar", "getActualMinimum") | ("java/util/GregorianCalendar", "getActualMinimum") => {
            let field = ctx.arg(1);
            let val: u32 = match field {
                5 | 6 => 1,
                1 => 1,
                _ => 0,
            };

            Some(ctx.ok_val(val as u64))
        }

        _ => None,
    }
}

#[cold]
#[inline(never)]
fn locale_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("java/util/Locale", "<init>") => {
            let this_id = ctx.this();
            let lang_id = ctx.arg(1);
            let country_id = ctx.arg(2);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("language".to_string(), lang_id);
                fields.insert("country".to_string(), country_id);
            }

            Some(Ok(None))
        }

        ("java/util/Locale", "getDefault") => {
            let lang_id = ctx.vm.heap.alloc_string("en");
            let country_id = ctx.vm.heap.alloc_string("US");
            let mut f = crate::hash::InternalMap::default();
            f.insert("language".to_string(), lang_id);
            f.insert("country".to_string(), country_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Locale;"),
                fields: f.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Locale", "getLanguage") => {
            let id = ctx.vm.heap.alloc_string("en");
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Locale", "getCountry") => {
            let id = ctx.vm.heap.alloc_string("US");
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Locale", crate::vm::METHOD_TO_STRING) => {
            let id = ctx.vm.heap.alloc_string("en_US");
            Some(Ok(Some(id as u64)))
        }

        ("java/util/ResourceBundle", "getBundle") => {
            let bundle_name_id = ctx.this();
            let bundle_name = ctx
                .vm
                .heap
                .get_string(bundle_name_id)
                .unwrap_or("")
                .to_string();
            let rel_path = format!("{}.properties", bundle_name.replace('.', "/"));
            let mut prop_fields = crate::hash::InternalMap::default();

            if let Some(cp) = ctx.vm.properties.get("java.class.path").cloned() {
                for entry in crate::vm::split_paths(&cp) {
                    let disk_path = std::path::Path::new(entry).join(&rel_path);
                    if let Ok(text) = std::fs::read_to_string(&disk_path) {
                        parse_bundle_properties(ctx.vm, &text, &mut prop_fields);
                        continue;
                    }
                    if let Ok(file) = std::fs::File::open(entry) {
                        if let Ok(mut archive) = ::zip::ZipArchive::new(file) {
                            if let Ok(mut zf) = archive.by_name(&rel_path) {
                                use std::io::Read;
                                let mut text = String::new();
                                if zf.read_to_string(&mut text).is_ok() {
                                    parse_bundle_properties(ctx.vm, &text, &mut prop_fields);
                                }
                            }
                        }
                    }
                }
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ResourceBundle;"),
                fields: prop_fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/ResourceBundle", "getString") | ("java/util/ResourceBundle", "getObject") => Some(resource_bundle_get_object(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/util/ResourceBundle", "getKeys") => {
            let this_id = ctx.this();
            let mut keys: Vec<&'static str> = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.keys().collect(),
                _ => Vec::new(),
            };

            keys.sort();
            let key_ids: Vec<u32> = keys.iter().map(|k| ctx.vm.heap.alloc_string(k)).collect();
            let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("Ljava/lang/String;"),
                data: ArrayData::Object(key_ids),
            });

            let mut enum_fields = crate::hash::InternalMap::default();
            enum_fields.insert("elements".to_string(), arr_id);
            match enum_fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = 0, None => { enum_fields.insert(crate::vm::FIELD_CURSOR.to_string(), 0); } }
            let enum_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ResourceBundle$KeyEnumeration;"),
                fields: enum_fields.into(),
            });

            Some(Ok(Some(enum_id as u64)))
        }

        ("java/util/ResourceBundle$KeyEnumeration", "hasMoreElements") => Some(key_enumeration_has_more(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/util/ResourceBundle$KeyEnumeration", "nextElement") => Some(key_enumeration_next(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        _ => None,
    }
}

#[cold]
#[inline(never)]
fn jar_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("java/util/jar/Attributes", "<init>") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.set_coll_len((0) as usize);
            }

            if other_id != 0 {
                for (k, v) in ctx.vm.heap.map_entries(other_id) {
                    let k = attributes_name_key(ctx.vm, k);
                    ctx.vm.map_put(this_id, k, v);
                }
            }

            Some(Ok(None))
        }

        ("java/util/jar/Attributes", "clone") => {
            let this_id = ctx.this();
            let new_fields = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.clone()
            } else {
                crate::vm::InstanceFields::default()
            };

            let new_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/jar/Attributes;"),
                fields: new_fields.into(),
            });

            Some(Ok(Some(new_id as u64)))
        }

        ("java/util/jar/Attributes$Name", "<init>") => {
            let this_id = ctx.this();
            let name_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_NAME.to_string(), name_id);
            }

            Some(Ok(None))
        }

        ("java/util/jar/Attributes$Name", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let name_of = |vm: &Vm, id: u32| match vm.heap.get(id) {
                Some(DalvikObject::Instance { class_name, fields }) if clean_class_name(class_name) == "java/util/jar/Attributes$Name" => {
                    fields.get(crate::vm::FIELD_NAME).and_then(|&name_id| vm.heap.get_string(name_id)).map(|name| name.to_string())
                }
                _ => None,
            };

            let equal = match (name_of(ctx.vm, this_id), name_of(ctx.vm, other_id)) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(&b),
                _ => false,
            };

            Some(ctx.ok_bool(equal))
        }

        ("java/util/jar/Attributes$Name", crate::vm::METHOD_HASH_CODE) => {
            let this_id = ctx.this();
            Some(ctx.ok_val(crate::native::common::object_hash(ctx.vm, this_id) as u64))
        }

        _ => None,
    }
}

#[cold]
#[inline(never)]
fn random_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("android/util/Log", "v") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'V', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "d") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'D', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "i") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'I', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "w") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'W', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "e") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'E', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "wtf") => {
            let tr_id = if ctx.args.len() >= 3 { Some(ctx.arg(2)) } else { None };
            let written = log_print(ctx.vm, 'A', ctx.arg(0), ctx.arg(1), tr_id);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "println") => {
            let priority = ctx.arg_i32(0);
            let level = match priority {
                2 => 'V',
                3 => 'D',
                4 => 'I',
                5 => 'W',
                6 => 'E',
                7 => 'A',
                _ => 'I',
            };

            let written = log_print(ctx.vm, level, ctx.arg(1), ctx.arg(2), None);
            Some(Ok(Some(written as u64)))
        }

        ("android/util/Log", "isLoggable") => Some(Ok(Some(1))),

        ("android/util/Log", "getStackTraceString") => {
            let s = format_throwable(ctx.vm, ctx.arg(0));
            let id = ctx.vm.heap.alloc_string(&s);
            Some(Ok(Some(id as u64)))
        }

        ("android/util/Log", "<init>") => Some(Ok(None)),

        ("java/util/Random", "<init>") => {
            let this_id = ctx.this();
            let seed_val = if ctx.args.len() > 1 {
                ctx.arg_u64(1)
            } else {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0x123456789ABCDEF0)
            };

            let initial_seed = (seed_val ^ 0x5DEECE66Du64) & ((1u64 << 48) - 1);
            set_random_seed(ctx.vm, this_id, initial_seed);
            Some(ctx.ok_void())
        }

        ("java/util/Random", "setSeed") => {
            let this_id = ctx.this();
            let seed_val = ctx.arg_u64(1);
            let initial_seed = (seed_val ^ 0x5DEECE66Du64) & ((1u64 << 48) - 1);
            set_random_seed(ctx.vm, this_id, initial_seed);

            Some(ctx.ok_void())
        }

        ("java/util/Random", "nextInt") => {
            let this_id = ctx.this();
            let mut seed = get_random_seed(ctx.vm, this_id);
            let val = if ctx.args.len() > 1 {
                let bound = ctx.arg_i32(1);
                if bound <= 0 {
                    return Some(Err("java.lang.IllegalArgumentException: bound must be positive".to_string()));
                }

                let mut r = lcg_next(&mut seed, 31) as i32;
                if (bound & (bound - 1)) == 0 {
                    r = ((bound as i64 * r as i64) >> 31) as i32;
                } else {
                    let mut u = r;
                    loop {
                        r = u % bound;
                        if u - r + (bound - 1) >= 0 {
                            break;
                        }

                        u = lcg_next(&mut seed, 31) as i32;
                    }
                }

                r as u32
            } else {
                lcg_next(&mut seed, 32)
            };

            set_random_seed(ctx.vm, this_id, seed);
            Some(ctx.ok_val(val as u64))
        }

        ("java/util/Random", "nextLong") => {
            let this_id = ctx.this();
            let mut seed = get_random_seed(ctx.vm, this_id);
            let high = lcg_next(&mut seed, 32) as i32 as i64;
            let low = lcg_next(&mut seed, 32) as i32 as i64;
            set_random_seed(ctx.vm, this_id, seed);

            Some(ctx.ok_val(((high << 32) + low) as u64))
        }

        ("java/util/Random", "nextDouble") => {
            let this_id = ctx.this();
            let mut seed = get_random_seed(ctx.vm, this_id);
            let high = lcg_next(&mut seed, 26) as u64;
            let low = lcg_next(&mut seed, 27) as u64;
            let d = ((high << 27) + low) as f64 / ((1u64 << 53) as f64);
            set_random_seed(ctx.vm, this_id, seed);

            Some(ctx.ok_val(d.to_bits()))
        }

        ("java/util/Random", "nextFloat") => {
            let this_id = ctx.this();
            let mut seed = get_random_seed(ctx.vm, this_id);
            let n = lcg_next(&mut seed, 24);
            let f = n as f32 / ((1u32 << 24) as f32);
            set_random_seed(ctx.vm, this_id, seed);

            Some(ctx.ok_val(f.to_bits() as u64))
        }

        ("java/util/Random", "nextBoolean") => {
            let this_id = ctx.this();
            let mut seed = get_random_seed(ctx.vm, this_id);
            let b = lcg_next(&mut seed, 1) != 0;
            set_random_seed(ctx.vm, this_id, seed);

            Some(ctx.ok_bool(b))
        }

        ("java/util/Random", "nextBytes") => {
            let this_id = ctx.this();
            let arr_id = ctx.arg(1);
            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut seed = get_random_seed(ctx.vm, this_id);
            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Byte(b), .. }) => b.len(),
                Some(DalvikObject::Array { data: ArrayData::Boolean(b), .. }) => b.len(),
                _ => 0,
            };

            let mut filled: Vec<i8> = Vec::with_capacity(len);
            let mut i = 0;
            while i < len {
                let mut rnd = lcg_next(&mut seed, 32) as i32;
                let mut n = (len - i).min(4);
                while n > 0 {
                    filled.push((rnd & 0xff) as i8);
                    rnd >>= 8;
                    n -= 1;
                    i += 1;
                }
            }

            if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get_mut(arr_id) {
                match data {
                    ArrayData::Byte(b) => {
                        for (dst, src) in b.iter_mut().zip(filled.iter()) {
                            *dst = *src;
                        }
                    }
                    ArrayData::Boolean(b) => {
                        for (dst, src) in b.iter_mut().zip(filled.iter()) {
                            *dst = *src as u8;
                        }
                    }
                    _ => {}
                }
            }

            set_random_seed(ctx.vm, this_id, seed);
            Some(ctx.ok_void())
        }

        _ => None,
    }
}

#[cold]
#[inline(never)]
fn stream_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match (clean, ctx.method) {
        ("java/util/stream/Stream", "filter") => {
            let this_id = ctx.this();
            let pred_id = ctx.arg(1);
            let elems = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Stream(e))) => e.clone(),
                _ => Vec::new(),
            };

            let mut filtered = Vec::new();
            for eid in elems {
                let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[eid]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    filtered.push(eid);
                }
            }

            let id = ctx
                .vm
                .heap
                .alloc(DalvikObject::Native(NativeResource::Stream(filtered)));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "map") => {
            let this_id = ctx.this();
            let func_id = ctx.arg(1);
            let elems = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Stream(e))) => e.clone(),
                _ => Vec::new(),
            };

            let mut mapped = Vec::with_capacity(elems.len());
            for eid in elems {
                let res = match invoke_instance_method(ctx.vm, func_id, "apply", &[eid]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res as u32);
            }

            let id = ctx
                .vm
                .heap
                .alloc(DalvikObject::Native(NativeResource::Stream(mapped)));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "flatMap") => {
            let func_id = ctx.arg(1);
            if func_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let elems = stream_elems(ctx.vm, ctx.this());
            let mut flattened = Vec::new();
            for eid in elems {
                let inner = match invoke_instance_method(ctx.vm, func_id, "apply", &[eid]) {
                    Ok(r) => r as u32,
                    Err(e) => return Some(Err(e)),
                };

                // A null stream from the mapper is an empty stream.
                if inner != 0 {
                    flattened.extend(stream_elems(ctx.vm, inner));
                }
            }

            let id = alloc_stream(ctx.vm, flattened);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "mapToLong") => {
            let this_id = ctx.this();
            let func_id = ctx.arg(1);
            let elems = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Stream(e))) => e.clone(),
                _ => Vec::new(),
            };

            let mut mapped = Vec::with_capacity(elems.len());
            for eid in elems {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsLong", &[eid]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res);
            }

            let id = ctx
                .vm
                .heap
                .alloc(DalvikObject::Native(NativeResource::LongStream(mapped)));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "mapToInt") => {
            let this_id = ctx.this();
            let func_id = ctx.arg(1);
            let elems = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Stream(e))) => e.clone(),
                _ => Vec::new(),
            };

            let mut mapped = Vec::with_capacity(elems.len());
            for eid in elems {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsInt", &[eid]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res as u32);
            }

            let id = ctx
                .vm
                .heap
                .alloc(DalvikObject::Native(NativeResource::IntStream(mapped)));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "anyMatch") => {
            let this_id = ctx.this();
            let pred_id = ctx.arg(1);
            let elems = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Stream(e))) => e.clone(),
                _ => Vec::new(),
            };

            for eid in elems {
                let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[eid]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    return Some(Ok(Some(1)));
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/stream/Stream", crate::vm::METHOD_FOR_EACH) | ("java/util/stream/Stream", "forEachOrdered") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            let elems = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Stream(e))) => e.clone(),
                _ => Vec::new(),
            };

            for eid in elems {
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[eid]) {
                    return Some(Err(e));
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/stream/Stream", "count") => {
            let this_id = ctx.this();
            let len = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Stream(e))) => e.len() as u64,
                _ => 0,
            };

            Some(Ok(Some(len)))
        }

        ("java/util/stream/Stream", "sorted") => {
            let this_id = ctx.this();
            let mut elems = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Stream(e))) => e.clone(),
                _ => Vec::new(),
            };

            let comp_id = if ctx.args.len() > 1 { ctx.arg(1) } else { 0 };
            for i in 1..elems.len() {
                let mut j = i;
                while j > 0 {
                    let cmp = compare_objects(ctx.vm, comp_id, elems[j - 1], elems[j]);
                    if cmp == std::cmp::Ordering::Greater {
                        elems.swap(j - 1, j);
                        j -= 1;
                    } else {
                        break;
                    }
                }
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Stream(elems)));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Spliterator", "characteristics") => {
            let (_, _, characteristics) = spliterator_parts(ctx.vm, ctx.this());
            Some(Ok(Some(characteristics as u64)))
        }

        ("java/util/Spliterator", "hasCharacteristics") => {
            let (_, _, characteristics) = spliterator_parts(ctx.vm, ctx.this());
            Some(Ok(Some(if characteristics & ctx.arg(1) == ctx.arg(1) { 1 } else { 0 })))
        }

        ("java/util/Spliterator", "estimateSize") | ("java/util/Spliterator", "getExactSizeIfKnown") => {
            let (elems, cursor, characteristics) = spliterator_parts(ctx.vm, ctx.this());
            if ctx.method == "getExactSizeIfKnown" && characteristics & SPLITERATOR_SIZED == 0 {
                return Some(Ok(Some(u64::MAX)));
            }
            Some(Ok(Some(elems.len().saturating_sub(cursor as usize) as u64)))
        }

        ("java/util/Spliterator", "tryAdvance") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            if consumer_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let (elems, cursor, _) = spliterator_parts(ctx.vm, this_id);
            if (cursor as usize) >= elems.len() {
                return Some(Ok(Some(0)));
            }
            let item = elems[cursor as usize];
            spliterator_set_cursor(ctx.vm, this_id, cursor + 1);
            ctx.vm.pin_root(this_id);
            ctx.vm.pin_root(item);
            let accepted = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[item]);
            ctx.vm.unpin_root(item);
            ctx.vm.unpin_root(this_id);
            Some(match accepted {
                Ok(_) => Ok(Some(1)),
                Err(e) => Err(e),
            })
        }

        ("java/util/Spliterator", "forEachRemaining") => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            if consumer_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let (elems, cursor, _) = spliterator_parts(ctx.vm, this_id);
            spliterator_set_cursor(ctx.vm, this_id, elems.len() as u32);
            let checkpoint = ctx.vm.pin_checkpoint();
            for &item in &elems[cursor as usize..] {
                ctx.vm.pin_root(item);
            }
            ctx.vm.pin_root(this_id);
            let mut result = Ok(());
            for &item in &elems[cursor as usize..] {
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[item]) {
                    result = Err(e);
                    break;
                }
            }
            ctx.vm.unpin_to(checkpoint);
            Some(match result {
                Ok(()) => ctx.ok_void(),
                Err(e) => Err(e),
            })
        }

        ("java/util/Spliterator", "trySplit") => {
            let this_id = ctx.this();
            let (elems, cursor, characteristics) = spliterator_parts(ctx.vm, this_id);
            let remaining = elems.len().saturating_sub(cursor as usize);
            if remaining < 2 {
                return Some(Ok(Some(0)));
            }
            let split = cursor as usize + remaining / 2;
            spliterator_set_cursor(ctx.vm, this_id, split as u32);
            let id = alloc_spliterator(ctx.vm, elems[cursor as usize..split].to_vec(), characteristics);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Spliterator", "getComparator") => Some(Ok(Some(0))),

        ("java/util/stream/StreamSupport", "stream") => {
            let spliterator_id = ctx.arg(0);
            // Supplier overload: stream(Supplier, characteristics, parallel)
            let spliterator_id = if ctx.sig.map_or(false, |sig| sig.starts_with("(Ljava/util/function/Supplier;")) {
                match invoke_instance_method(ctx.vm, spliterator_id, crate::vm::METHOD_GET, &[]) {
                    Ok(id) => id as u32,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                spliterator_id
            };
            match collect_spliterator(ctx.vm, spliterator_id) {
                Ok(elems) => {
                    let id = alloc_stream(ctx.vm, elems);
                    Some(Ok(Some(id as u64)))
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/Spliterators", crate::vm::METHOD_ITERATOR) => {
            match collect_spliterator(ctx.vm, ctx.arg(0)) {
                Ok(elems) => {
                    let mut coll_fields = crate::vm::InstanceFields::default();
                    for (i, &eid) in elems.iter().enumerate() {
                        coll_fields.set_elem(i, eid);
                    }
                    coll_fields.set_coll_len(elems.len());
                    let coll_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                        class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                        fields: coll_fields,
                    });
                    let id = ctx.vm.heap.alloc_with_class_id(DalvikObject::Instance {
                        class_name: crate::vm::intern_class_name("Ljava/util/Iterator;"),
                        fields: crate::vm::InstanceFields::iterator(coll_id, 0, 0, false),
                    }, crate::vm::iterator_class_id());
                    Some(Ok(Some(id as u64)))
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/Spliterators", "emptySpliterator") => {
            let id = alloc_spliterator(ctx.vm, Vec::new(), SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "of") => {
            let elems = if ctx.sig.unwrap_or("").starts_with("([") {
                object_array_elems(ctx.vm, ctx.arg(0))
            } else {
                let single = ctx.arg(0);
                if single == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                vec![single]
            };

            let id = alloc_stream(ctx.vm, elems);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "ofNullable") => {
            let single = ctx.arg(0);
            let id = alloc_stream(ctx.vm, if single == 0 { Vec::new() } else { vec![single] });
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "concat") => {
            let mut elems = stream_elems(ctx.vm, ctx.arg(0));
            elems.extend(stream_elems(ctx.vm, ctx.arg(1)));
            let id = alloc_stream(ctx.vm, elems);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "empty") => {
            let id = alloc_stream(ctx.vm, Vec::new());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "reduce") => {
            let elems = stream_elems(ctx.vm, ctx.this());
            let sig = ctx.sig.unwrap_or("");
            if sig.starts_with("(Ljava/util/function/BinaryOperator;") {
                let op_id = ctx.arg(1);
                let mut iter = elems.into_iter();
                let mut acc = match iter.next() {
                    Some(v) => v,

                    None => {
                        let id = make_optional(ctx.vm, None);
                        return Some(Ok(Some(id as u64)));
                    }
                };

                for e in iter {
                    acc = match invoke_instance_method(ctx.vm, op_id, "apply", &[acc, e]) {
                        Ok(r) => r as u32,
                        Err(e) => return Some(Err(e)),
                    };
                }

                let id = make_optional(ctx.vm, Some(acc));
                Some(Ok(Some(id as u64)))
            } else {
                let mut acc = ctx.arg(1);
                let op_id = ctx.arg(2);
                for e in elems {
                    acc = match invoke_instance_method(ctx.vm, op_id, "apply", &[acc, e]) {
                        Ok(r) => r as u32,
                        Err(e) => return Some(Err(e)),
                    };
                }

                Some(Ok(Some(acc as u64)))
            }
        }

        ("java/util/stream/Stream", "findFirst") | ("java/util/stream/Stream", "findAny") => {
            let elems = stream_elems(ctx.vm, ctx.this());
            let id = make_optional(ctx.vm, elems.into_iter().next());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "distinct") => {
            let elems = stream_elems(ctx.vm, ctx.this());
            let mut out: Vec<u32> = Vec::new();
            'outer: for e in elems {
                for &kept in &out {
                    if stream_key_equal(ctx.vm, kept, e) {
                        continue 'outer;
                    }
                }

                out.push(e);
            }

            let id = alloc_stream(ctx.vm, out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "limit") => {
            let n = ctx.arg_u64(1) as i64;
            if n < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            let elems = stream_elems(ctx.vm, ctx.this());
            let id = alloc_stream(ctx.vm, elems.into_iter().take(n as usize).collect());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "skip") => {
            let n = ctx.arg_u64(1) as i64;
            if n < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            let elems = stream_elems(ctx.vm, ctx.this());
            let id = alloc_stream(ctx.vm, elems.into_iter().skip(n as usize).collect());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "min") | ("java/util/stream/Stream", "max") => {
            let want_min = ctx.method == "min";
            let elems = stream_elems(ctx.vm, ctx.this());
            let comp_id = ctx.arg(1);
            let mut best: Option<u32> = None;

            for e in elems {
                match best {
                    None => best = Some(e),

                    Some(b) => {
                        let cmp = compare_objects(ctx.vm, comp_id, e, b);
                        if (want_min && cmp == std::cmp::Ordering::Less) || (!want_min && cmp == std::cmp::Ordering::Greater) {
                            best = Some(e);
                        }
                    }
                }
            }

            let id = make_optional(ctx.vm, best);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "toArray") => {
            let elems = stream_elems(ctx.vm, ctx.this());
            if ctx.sig.unwrap_or("").contains("IntFunction") {
                let gen_id = ctx.arg(1);
                let arr_id = match invoke_instance_method(ctx.vm, gen_id, "apply", &[elems.len() as u32]) {
                    Ok(r) => r as u32,
                    Err(e) => return Some(Err(e)),
                };

                if arr_id != 0 {
                    if let Some(DalvikObject::Array { data: ArrayData::Object(data), .. }) = ctx.vm.heap.get_mut(arr_id) {
                        for (i, &e) in elems.iter().enumerate() {
                            if i < data.len() {
                                data[i] = e;
                            }
                        }
                    }

                    return Some(Ok(Some(arr_id as u64)));
                }
            }

            let id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: crate::vm::intern_class_name("Ljava/lang/Object;"), data: ArrayData::Object(elems) });
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "allMatch") | ("java/util/stream/Stream", "noneMatch") => {
            let pred_id = ctx.arg(1);
            let elems = stream_elems(ctx.vm, ctx.this());
            let mut seen_match = false;
            let mut seen_nonmatch = false;

            for e in elems {
                let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[e]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    seen_match = true;
                } else {
                    seen_nonmatch = true;
                }
            }

            let result = if ctx.method == "allMatch" { !seen_nonmatch } else { !seen_match };
            Some(Ok(Some(result as u64)))
        }

        ("java/util/stream/Stream", "mapToDouble") => {
            let func_id = ctx.arg(1);
            let elems = stream_elems(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(elems.len());

            for e in elems {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsDouble", &[e]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res);
            }

            let id = alloc_double_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Collectors", "joining") => {
            let (delim, prefix, suffix) = match ctx.args.len() {
                0 => (String::new(), String::new(), String::new()),
                1 => (ctx.string_arg(0), String::new(), String::new()),
                _ => (ctx.string_arg(0), ctx.string_arg(1), ctx.string_arg(2)),
            };

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("delimiter".to_string(), ctx.vm.heap.alloc_string(&delim));
            fields.insert("prefix".to_string(), ctx.vm.heap.alloc_string(&prefix));
            fields.insert("suffix".to_string(), ctx.vm.heap.alloc_string(&suffix));

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/stream/Collectors$Joining;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Collectors", "groupingBy") => {
            let classifier = ctx.arg(0);
            let downstream = match ctx.args.len() {
                0 | 1 => 0,
                2 => ctx.arg(1),
                _ => ctx.arg(2),
            };

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("classifierFn".to_string(), classifier);
            fields.insert("downstream".to_string(), downstream);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/stream/Collectors$GroupingBy;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Collectors", "counting") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/stream/Collectors$Counting;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Collectors", "toList") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/stream/Collectors$ToList;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Collectors", "toSet") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/stream/Collectors$ToSet;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Collectors", "toCollection") => {
            let supplier_id = ctx.arg(0);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("supplierFn".to_string(), supplier_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/stream/Collectors$ToCollection;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Collectors", "toMap") => {
            let key_fn = ctx.this();
            let val_fn = ctx.arg(1);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("keyFn".to_string(), key_fn);
            fields.insert("valFn".to_string(), val_fn);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/stream/Collectors$ToMap;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Collectors", "mapping") => {
            let mapper = ctx.arg(0);
            let downstream = ctx.arg(1);
            if mapper == 0 || downstream == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("mapperFn".to_string(), mapper);
            fields.insert("downstream".to_string(), downstream);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/stream/Collectors$Mapping;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "collect") => {
            let this_id = ctx.this();
            let collector_id = ctx.arg(1);
            let elems = stream_elems(ctx.vm, this_id);

            match apply_collector(ctx.vm, collector_id, &elems) {
                Ok(id) => Some(Ok(Some(id as u64))),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/stream/IntStream", "range")
        | ("java/util/stream/IntStream", "rangeClosed") => {
            let start = ctx.this() as i32;
            let end = ctx.arg(1) as i32;
            let inclusive = ctx.method == "rangeClosed";
            let mut vals = Vec::new();
            let mut i = start;

            while if inclusive { i <= end } else { i < end } {
                vals.push(i as u32);
                i += 1;
            }

            let id = ctx
                .vm
                .heap
                .alloc(DalvikObject::Native(NativeResource::IntStream(vals)));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "boxed") => {
            let this_id = ctx.this();
            let vals = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::IntStream(v))) => v.clone(),
                _ => Vec::new(),
            };

            let mut elems = Vec::with_capacity(vals.len());
            for val in vals {
                let mut fields = crate::hash::InternalMap::default();
                fields.insert(crate::vm::FIELD_VALUE.to_string(), val);
                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/lang/Integer;"),
                    fields: fields.into(),
                });

                elems.push(id);
            }

            let id = ctx
                .vm
                .heap
                .alloc(DalvikObject::Native(NativeResource::Stream(elems)));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "anyMatch") => {
            let this_id = ctx.this();
            let pred_id = ctx.arg(1);
            let vals = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::IntStream(v))) => v.clone(),
                _ => Vec::new(),
            };

            for val in vals {
                let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[val]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    return Some(Ok(Some(1)));
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/stream/IntStream", "sum") => {
            let this_id = ctx.this();
            let vals = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::IntStream(v))) => v.clone(),
                _ => Vec::new(),
            };

            let sum: i32 = vals.into_iter().map(|v| v as i32).sum();
            Some(Ok(Some(sum as u32 as u64)))
        }

        ("java/util/stream/IntStream", "min") => {
            let this_id = ctx.this();
            let vals = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::IntStream(v))) => v.clone(),
                _ => Vec::new(),
            };

            if let Some(min_val) = vals.into_iter().map(|v| v as i32).min() {
                let mut fields = crate::hash::InternalMap::default();
                fields.insert("present".to_string(), 1);
                fields.insert(crate::vm::FIELD_VALUE.to_string(), min_val as u32);

                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/OptionalInt;"),
                    fields: fields.into(),
                });

                Some(Ok(Some(id as u64)))
            } else {
                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/OptionalInt;"),
                    fields: crate::hash::InternalMap::default().into(),
                });

                Some(Ok(Some(id as u64)))
            }
        }

        ("java/util/stream/LongStream", "sum") => {
            let this_id = ctx.this();
            let vals = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::LongStream(v))) => v.clone(),
                _ => Vec::new(),
            };

            let sum: i64 = vals.into_iter().map(|v| v as i64).sum();
            Some(Ok(Some(sum as u64)))
        }

        ("java/util/stream/IntStream", "of") => {
            let vals = if ctx.sig.unwrap_or("").starts_with("([") {
                int_array_vals(ctx.vm, ctx.arg(0))
            } else {
                vec![ctx.arg(0)]
            };

            let id = alloc_int_stream(ctx.vm, vals);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "empty") => {
            let id = alloc_int_stream(ctx.vm, Vec::new());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "map") => {
            let func_id = ctx.arg(1);
            let vals = int_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsInt", &[v]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res as u32);
            }

            let id = alloc_int_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "filter") => {
            let pred_id = ctx.arg(1);
            let vals = int_stream_vals(ctx.vm, ctx.this());
            let mut filtered = Vec::new();

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[v]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    filtered.push(v);
                }
            }

            let id = alloc_int_stream(ctx.vm, filtered);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "skip") | ("java/util/stream/IntStream", "limit") => {
            let n = ctx.arg_u64(1) as i64;
            if n < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            let vals = int_stream_vals(ctx.vm, ctx.this());
            let out: Vec<u32> = if ctx.method == "skip" {
                vals.into_iter().skip(n as usize).collect()
            } else {
                vals.into_iter().take(n as usize).collect()
            };

            let id = alloc_int_stream(ctx.vm, out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "count") => {
            let vals = int_stream_vals(ctx.vm, ctx.this());
            Some(Ok(Some(vals.len() as u64)))
        }

        ("java/util/stream/IntStream", "max") => {
            let vals = int_stream_vals(ctx.vm, ctx.this());
            let id = make_optional_int(ctx.vm, vals.into_iter().map(|v| v as i32).max());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "average") => {
            let vals = int_stream_vals(ctx.vm, ctx.this());
            let avg = if vals.is_empty() {
                None
            } else {
                let sum: i64 = vals.iter().map(|&v| v as i32 as i64).sum();
                Some(sum as f64 / vals.len() as f64)
            };

            let id = make_optional_double(ctx.vm, avg);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "sorted") => {
            let mut vals: Vec<i32> = int_stream_vals(ctx.vm, ctx.this()).into_iter().map(|v| v as i32).collect();
            vals.sort();
            let id = alloc_int_stream(ctx.vm, vals.into_iter().map(|v| v as u32).collect());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "distinct") => {
            let vals = int_stream_vals(ctx.vm, ctx.this());
            let mut out: Vec<u32> = Vec::new();
            for v in vals {
                if !out.contains(&v) {
                    out.push(v);
                }
            }

            let id = alloc_int_stream(ctx.vm, out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", crate::vm::METHOD_FOR_EACH) | ("java/util/stream/IntStream", "forEachOrdered") => {
            let consumer_id = ctx.arg(1);
            let vals = int_stream_vals(ctx.vm, ctx.this());
            for v in vals {
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[v]) {
                    return Some(Err(e));
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/stream/IntStream", "allMatch") | ("java/util/stream/IntStream", "noneMatch") => {
            let pred_id = ctx.arg(1);
            let vals = int_stream_vals(ctx.vm, ctx.this());
            let mut seen_match = false;
            let mut seen_nonmatch = false;

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[v]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    seen_match = true;
                } else {
                    seen_nonmatch = true;
                }
            }

            let result = if ctx.method == "allMatch" { !seen_nonmatch } else { !seen_match };
            Some(Ok(Some(result as u64)))
        }

        ("java/util/stream/IntStream", "findFirst") | ("java/util/stream/IntStream", "findAny") => {
            let vals = int_stream_vals(ctx.vm, ctx.this());
            let id = make_optional_int(ctx.vm, vals.into_iter().next().map(|v| v as i32));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "reduce") => {
            let vals = int_stream_vals(ctx.vm, ctx.this());
            if ctx.sig.unwrap_or("").starts_with("(Ljava/util/function/IntBinaryOperator;") {
                let op_id = ctx.arg(1);
                let mut iter = vals.into_iter();
                let mut acc = match iter.next() {
                    Some(v) => v,

                    None => {
                        let id = make_optional_int(ctx.vm, None);
                        return Some(Ok(Some(id as u64)));
                    }
                };

                for v in iter {
                    acc = match invoke_instance_method(ctx.vm, op_id, "applyAsInt", &[acc, v]) {
                        Ok(r) => r as u32,
                        Err(e) => return Some(Err(e)),
                    };
                }

                let id = make_optional_int(ctx.vm, Some(acc as i32));
                Some(Ok(Some(id as u64)))
            } else {
                let mut acc = ctx.arg(1);
                let op_id = ctx.arg(2);
                for v in vals {
                    acc = match invoke_instance_method(ctx.vm, op_id, "applyAsInt", &[acc, v]) {
                        Ok(r) => r as u32,
                        Err(e) => return Some(Err(e)),
                    };
                }

                Some(Ok(Some(acc as u64)))
            }
        }

        ("java/util/stream/IntStream", "toArray") => {
            let vals = int_stream_vals(ctx.vm, ctx.this());
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("I"),
                data: ArrayData::Int(vals.into_iter().map(|v| v as i32).collect()),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "mapToObj") => {
            let func_id = ctx.arg(1);
            let vals = int_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "apply", &[v]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res as u32);
            }

            let id = alloc_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "mapToLong") => {
            let func_id = ctx.arg(1);
            let vals = int_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsLong", &[v]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res);
            }

            let id = alloc_long_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "mapToDouble") => {
            let func_id = ctx.arg(1);
            let vals = int_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsDouble", &[v]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res);
            }

            let id = alloc_double_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "of") => {
            let vals = if ctx.sig.unwrap_or("").starts_with("([") {
                long_array_vals(ctx.vm, ctx.arg(0))
            } else {
                vec![ctx.arg_u64(0)]
            };

            let id = alloc_long_stream(ctx.vm, vals);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "empty") => {
            let id = alloc_long_stream(ctx.vm, Vec::new());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "range") | ("java/util/stream/LongStream", "rangeClosed") => {
            let start = ctx.arg_u64(0) as i64;
            let end = ctx.arg_u64(2) as i64;
            let inclusive = ctx.method == "rangeClosed";
            let mut vals = Vec::new();
            let mut i = start;

            while if inclusive { i <= end } else { i < end } {
                vals.push(i as u64);
                i += 1;
            }

            let id = alloc_long_stream(ctx.vm, vals);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "map") => {
            let func_id = ctx.arg(1);
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsLong", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res);
            }

            let id = alloc_long_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "filter") => {
            let pred_id = ctx.arg(1);
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let mut filtered = Vec::new();

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    filtered.push(v);
                }
            }

            let id = alloc_long_stream(ctx.vm, filtered);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "skip") | ("java/util/stream/LongStream", "limit") => {
            let n = ctx.arg_u64(1) as i64;
            if n < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            let vals = long_stream_vals(ctx.vm, ctx.this());
            let out: Vec<u64> = if ctx.method == "skip" {
                vals.into_iter().skip(n as usize).collect()
            } else {
                vals.into_iter().take(n as usize).collect()
            };

            let id = alloc_long_stream(ctx.vm, out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "count") => {
            let vals = long_stream_vals(ctx.vm, ctx.this());
            Some(Ok(Some(vals.len() as u64)))
        }

        ("java/util/stream/LongStream", "min") | ("java/util/stream/LongStream", "max") => {
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let found = if ctx.method == "min" {
                vals.into_iter().map(|v| v as i64).min()
            } else {
                vals.into_iter().map(|v| v as i64).max()
            };

            let id = make_optional_long(ctx.vm, found);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "average") => {
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let avg = if vals.is_empty() {
                None
            } else {
                let sum: i64 = vals.iter().map(|&v| v as i64).sum();
                Some(sum as f64 / vals.len() as f64)
            };

            let id = make_optional_double(ctx.vm, avg);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "sorted") => {
            let mut vals: Vec<i64> = long_stream_vals(ctx.vm, ctx.this()).into_iter().map(|v| v as i64).collect();
            vals.sort();
            let id = alloc_long_stream(ctx.vm, vals.into_iter().map(|v| v as u64).collect());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "distinct") => {
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let mut out: Vec<u64> = Vec::new();
            for v in vals {
                if !out.contains(&v) {
                    out.push(v);
                }
            }

            let id = alloc_long_stream(ctx.vm, out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", crate::vm::METHOD_FOR_EACH) | ("java/util/stream/LongStream", "forEachOrdered") => {
            let consumer_id = ctx.arg(1);
            let vals = long_stream_vals(ctx.vm, ctx.this());
            for v in vals {
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[v as u32, (v >> 32) as u32]) {
                    return Some(Err(e));
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/stream/LongStream", "anyMatch") | ("java/util/stream/LongStream", "allMatch") | ("java/util/stream/LongStream", "noneMatch") => {
            let pred_id = ctx.arg(1);
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let mut seen_match = false;
            let mut seen_nonmatch = false;

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    seen_match = true;
                } else {
                    seen_nonmatch = true;
                }
            }

            let result = match ctx.method {
                "anyMatch" => seen_match,
                "allMatch" => !seen_nonmatch,
                _ => !seen_match,
            };

            Some(Ok(Some(result as u64)))
        }

        ("java/util/stream/LongStream", "findFirst") | ("java/util/stream/LongStream", "findAny") => {
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let id = make_optional_long(ctx.vm, vals.into_iter().next().map(|v| v as i64));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "reduce") => {
            let vals = long_stream_vals(ctx.vm, ctx.this());
            if ctx.sig.unwrap_or("").starts_with("(Ljava/util/function/LongBinaryOperator;") {
                let op_id = ctx.arg(1);
                let mut iter = vals.into_iter();
                let mut acc = match iter.next() {
                    Some(v) => v,

                    None => {
                        let id = make_optional_long(ctx.vm, None);
                        return Some(Ok(Some(id as u64)));
                    }
                };

                for v in iter {
                    acc = match invoke_instance_method(ctx.vm, op_id, "applyAsLong", &[acc as u32, (acc >> 32) as u32, v as u32, (v >> 32) as u32]) {
                        Ok(r) => r,
                        Err(e) => return Some(Err(e)),
                    };
                }

                let id = make_optional_long(ctx.vm, Some(acc as i64));
                Some(Ok(Some(id as u64)))
            } else {
                let mut acc = ctx.arg_u64(1);
                let op_id = ctx.arg(3);
                for v in vals {
                    acc = match invoke_instance_method(ctx.vm, op_id, "applyAsLong", &[acc as u32, (acc >> 32) as u32, v as u32, (v >> 32) as u32]) {
                        Ok(r) => r,
                        Err(e) => return Some(Err(e)),
                    };
                }

                Some(Ok(Some(acc)))
            }
        }

        ("java/util/stream/LongStream", "toArray") => {
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("J"),
                data: ArrayData::Long(vals.into_iter().map(|v| v as i64).collect()),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "boxed") => {
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let mut elems = Vec::with_capacity(vals.len());
            for v in vals {
                let mut fields = crate::hash::InternalMap::default();
                fields.insert(crate::vm::FIELD_VALUE.to_string(), v as u32);
                fields.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), (v >> 32) as u32);

                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/lang/Long;"),
                    fields: fields.into(),
                });

                elems.push(id);
            }

            let id = alloc_stream(ctx.vm, elems);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "mapToObj") => {
            let func_id = ctx.arg(1);
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "apply", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res as u32);
            }

            let id = alloc_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "mapToInt") => {
            let func_id = ctx.arg(1);
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsInt", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res as u32);
            }

            let id = alloc_int_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "mapToDouble") => {
            let func_id = ctx.arg(1);
            let vals = long_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsDouble", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res);
            }

            let id = alloc_double_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "of") => {
            let vals = if ctx.sig.unwrap_or("").starts_with("([") {
                double_array_vals(ctx.vm, ctx.arg(0))
            } else {
                vec![ctx.arg_u64(0)]
            };

            let id = alloc_double_stream(ctx.vm, vals);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "empty") => {
            let id = alloc_double_stream(ctx.vm, Vec::new());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "map") => {
            let func_id = ctx.arg(1);
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsDouble", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res);
            }

            let id = alloc_double_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "filter") => {
            let pred_id = ctx.arg(1);
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let mut filtered = Vec::new();

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    filtered.push(v);
                }
            }

            let id = alloc_double_stream(ctx.vm, filtered);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "skip") | ("java/util/stream/DoubleStream", "limit") => {
            let n = ctx.arg_u64(1) as i64;
            if n < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            let vals = double_stream_vals(ctx.vm, ctx.this());
            let out: Vec<u64> = if ctx.method == "skip" {
                vals.into_iter().skip(n as usize).collect()
            } else {
                vals.into_iter().take(n as usize).collect()
            };

            let id = alloc_double_stream(ctx.vm, out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "count") => {
            let vals = double_stream_vals(ctx.vm, ctx.this());
            Some(Ok(Some(vals.len() as u64)))
        }

        ("java/util/stream/DoubleStream", "sum") => {
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let sum: f64 = vals.into_iter().map(f64::from_bits).sum();
            Some(Ok(Some(sum.to_bits())))
        }

        ("java/util/stream/DoubleStream", "min") | ("java/util/stream/DoubleStream", "max") => {
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let mut best: Option<f64> = None;
            for v in vals.into_iter().map(f64::from_bits) {
                match best {
                    None => best = Some(v),

                    Some(b) => {
                        let cmp = v.total_cmp(&b);
                        if (ctx.method == "min" && cmp == std::cmp::Ordering::Less) || (ctx.method == "max" && cmp == std::cmp::Ordering::Greater) {
                            best = Some(v);
                        }
                    }
                }
            }

            let id = make_optional_double(ctx.vm, best);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "average") => {
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let avg = if vals.is_empty() {
                None
            } else {
                let sum: f64 = vals.iter().map(|&v| f64::from_bits(v)).sum();
                Some(sum / vals.len() as f64)
            };

            let id = make_optional_double(ctx.vm, avg);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "sorted") => {
            let mut vals: Vec<f64> = double_stream_vals(ctx.vm, ctx.this()).into_iter().map(f64::from_bits).collect();
            vals.sort_by(|a, b| a.total_cmp(b));
            let id = alloc_double_stream(ctx.vm, vals.into_iter().map(|v| v.to_bits()).collect());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "distinct") => {
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let mut seen: Vec<u64> = Vec::new();
            let mut out: Vec<u64> = Vec::new();

            for v in vals {
                let key = double_canonical_bits(f64::from_bits(v));
                if !seen.contains(&key) {
                    seen.push(key);
                    out.push(v);
                }
            }

            let id = alloc_double_stream(ctx.vm, out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", crate::vm::METHOD_FOR_EACH) | ("java/util/stream/DoubleStream", "forEachOrdered") => {
            let consumer_id = ctx.arg(1);
            let vals = double_stream_vals(ctx.vm, ctx.this());
            for v in vals {
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[v as u32, (v >> 32) as u32]) {
                    return Some(Err(e));
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/stream/DoubleStream", "anyMatch") | ("java/util/stream/DoubleStream", "allMatch") | ("java/util/stream/DoubleStream", "noneMatch") => {
            let pred_id = ctx.arg(1);
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let mut seen_match = false;
            let mut seen_nonmatch = false;

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, pred_id, "test", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    seen_match = true;
                } else {
                    seen_nonmatch = true;
                }
            }

            let result = match ctx.method {
                "anyMatch" => seen_match,
                "allMatch" => !seen_nonmatch,
                _ => !seen_match,
            };

            Some(Ok(Some(result as u64)))
        }

        ("java/util/stream/DoubleStream", "findFirst") | ("java/util/stream/DoubleStream", "findAny") => {
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let id = make_optional_double(ctx.vm, vals.into_iter().next().map(f64::from_bits));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "reduce") => {
            let vals = double_stream_vals(ctx.vm, ctx.this());
            if ctx.sig.unwrap_or("").starts_with("(Ljava/util/function/DoubleBinaryOperator;") {
                let op_id = ctx.arg(1);
                let mut iter = vals.into_iter();
                let mut acc = match iter.next() {
                    Some(v) => v,

                    None => {
                        let id = make_optional_double(ctx.vm, None);
                        return Some(Ok(Some(id as u64)));
                    }
                };

                for v in iter {
                    acc = match invoke_instance_method(ctx.vm, op_id, "applyAsDouble", &[acc as u32, (acc >> 32) as u32, v as u32, (v >> 32) as u32]) {
                        Ok(r) => r,
                        Err(e) => return Some(Err(e)),
                    };
                }

                let id = make_optional_double(ctx.vm, Some(f64::from_bits(acc)));
                Some(Ok(Some(id as u64)))
            } else {
                let mut acc = ctx.arg_u64(1);
                let op_id = ctx.arg(3);
                for v in vals {
                    acc = match invoke_instance_method(ctx.vm, op_id, "applyAsDouble", &[acc as u32, (acc >> 32) as u32, v as u32, (v >> 32) as u32]) {
                        Ok(r) => r,
                        Err(e) => return Some(Err(e)),
                    };
                }

                Some(Ok(Some(acc)))
            }
        }

        ("java/util/stream/DoubleStream", "toArray") => {
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("D"),
                data: ArrayData::Double(vals.into_iter().map(f64::from_bits).collect()),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "boxed") => {
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let mut elems = Vec::with_capacity(vals.len());
            for v in vals {
                let mut fields = crate::hash::InternalMap::default();
                fields.insert(crate::vm::FIELD_VALUE.to_string(), v as u32);
                fields.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), (v >> 32) as u32);

                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/lang/Double;"),
                    fields: fields.into(),
                });

                elems.push(id);
            }

            let id = alloc_stream(ctx.vm, elems);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "mapToObj") => {
            let func_id = ctx.arg(1);
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "apply", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res as u32);
            }

            let id = alloc_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "mapToInt") => {
            let func_id = ctx.arg(1);
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsInt", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res as u32);
            }

            let id = alloc_int_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "mapToLong") => {
            let func_id = ctx.arg(1);
            let vals = double_stream_vals(ctx.vm, ctx.this());
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match invoke_instance_method(ctx.vm, func_id, "applyAsLong", &[v as u32, (v >> 32) as u32]) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(res);
            }

            let id = alloc_long_stream(ctx.vm, mapped);
            Some(Ok(Some(id as u64)))
        }

        _ => None,
    }
}


fn descending_view_owner(vm: &Vm, id: u32) -> Option<(u32, bool)> {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let owner = fields.get("descending_owner").copied().unwrap_or(0);
            if owner == 0 {
                None
            } else {
                Some((owner, fields.get("descending_reversed").copied().unwrap_or(0) != 0))
            }
        }
        _ => None,
    }
}

// A descendingMap view is live: refresh its contents from the
// backing map before each operation and write mutations back after.
// The view keeps its own reversed comparator, so ordering, firstKey
// and navigation run through the ordinary sorted-map arms.
fn sync_descending_view(vm: &mut Vm, view_id: u32) {
    let Some((owner, reversed)) = descending_view_owner(vm, view_id) else {
        return;
    };

    vm.ensure_map(owner);
    let mut pairs = vm.heap.map_entries(owner);
    if reversed {
        pairs.reverse();
    }

    vm.map_clear(view_id);
    for (key, value) in pairs {
        vm.map_put(view_id, key, value);
    }
}

fn write_descending_view(vm: &mut Vm, view_id: u32) {
    let Some((owner, _)) = descending_view_owner(vm, view_id) else {
        return;
    };

    vm.ensure_map(view_id);
    let pairs = vm.heap.map_entries(view_id);
    vm.map_clear(owner);
    for (key, value) in pairs {
        vm.map_put(owner, key, value);
    }
}

pub fn invoke(ctx: &mut NativeCall, sub: u8) -> Option<Result<Option<u64>, String>> {
    let raw_id = ctx.raw_this();
    let is_descending_view = !ctx.is_static && descending_view_owner(ctx.vm, raw_id).is_some();

    if is_descending_view {
        sync_descending_view(ctx.vm, raw_id);
    }

    let result = invoke_inner(ctx, sub);

    if is_descending_view && matches!(ctx.method, "put" | "putAll" | "putIfAbsent" | "remove" | "clear" | "replace" | "replaceAll" | "compute" | "computeIfAbsent" | "computeIfPresent" | "merge" | "pollFirstEntry" | "pollLastEntry") {
        write_descending_view(ctx.vm, raw_id);
    }

    result
}

fn invoke_inner(ctx: &mut NativeCall, sub: u8) -> Option<Result<Option<u64>, String>> {
    // Recursive update of a concurrent map from its own compute
    // callback: rejected before the mutation applies, as the JDK
    // does. Reads stay legal. The guard is keyed by guest thread,
    // so another thread updating during a blocking callback is not
    // rejected here; see map_compute_family for that limit.
    if !ctx.vm.active_map_computes.is_empty()
        && matches!(ctx.method, "put" | "putAll" | "putIfAbsent" | "remove" | "clear" | "replace" | "replaceAll" | "compute" | "computeIfAbsent" | "computeIfPresent" | "merge")
    {
        let target = resolve_view(ctx.vm, ctx.raw_this());
        let owner = ctx.vm.exec_owner;
        if ctx.vm.active_map_computes.iter().any(|&(map_id, thread)| thread == owner && (map_id == target || map_id == ctx.raw_this())) {
            return Some(Err("java.lang.IllegalStateException: Recursive update".to_string()));
        }
    }

    if ctx.class_name() == "java/util/concurrent/ConcurrentHashMap$KeySetView" && ctx.method == "getMap" {
        let this_id = ctx.raw_this();
        return Some(Ok(keyset_backing_map(ctx.vm, this_id).map(|id| id as u64)));
    }

    if matches!(ctx.method, "contains" | crate::vm::METHOD_SIZE | crate::vm::METHOD_IS_EMPTY | crate::vm::METHOD_ITERATOR | "toArray" | "containsAll" | crate::vm::METHOD_FOR_EACH | "stream" | "spliterator" | crate::vm::METHOD_EQUALS | crate::vm::METHOD_HASH_CODE | crate::vm::METHOD_TO_STRING | crate::vm::METHOD_ADD | "addAll" | crate::vm::METHOD_CLEAR | crate::vm::METHOD_REMOVE | "removeAll" | "retainAll" | "removeIf") {
        sync_collection_receiver(ctx.vm, ctx.raw_this());
    }

    let (class, may_view) = match ctx.class_name() {
        "java/util/concurrent/ConcurrentHashMap$KeySetView" => ("java/util/Set", false),
        "java/util/Collections$UnmodifiableList" | "java/util/Collections$SynchronizedList" | "java/util/Arrays$ArrayList" | "java/util/Collections$EmptyList" | "java/util/Collections$SingletonList" | "java/util/AbstractList$SubList" | "java/util/AbstractList$RandomAccessSubList" | "java/util/ImmutableCollections$List12" | "java/util/ImmutableCollections$ListN" | "java/util/ImmutableCollections$AbstractImmutableList" => ("java/util/List", true),
        "java/util/Collections$UnmodifiableSet" | "java/util/Collections$SynchronizedSet" | "java/util/Collections$EmptySet" | "java/util/Collections$SingletonSet" | "java/util/ImmutableCollections$Set12" | "java/util/ImmutableCollections$SetN" | "java/util/ImmutableCollections$AbstractImmutableSet" => ("java/util/Set", true),
        "java/util/Collections$UnmodifiableMap" | "java/util/Collections$SynchronizedMap" | "java/util/Collections$EmptyMap" | "java/util/Collections$SingletonMap" | "java/util/ImmutableCollections$Map1" | "java/util/ImmutableCollections$MapN" | "java/util/ImmutableCollections$AbstractImmutableMap" => ("java/util/Map", true),
        "java/util/Collections$UnmodifiableCollection" | "java/util/Collections$SynchronizedCollection" | "java/util/Collections$EmptyCollection" | "java/util/AbstractCollection" => ("java/util/Collection", true),
        "java/util/Collections$UnmodifiableSortedSet" | "java/util/Collections$SynchronizedSortedSet" => ("java/util/SortedSet", true),
        "java/util/Collections$UnmodifiableNavigableSet" | "java/util/Collections$SynchronizedNavigableSet" => ("java/util/NavigableSet", true),
        "java/util/Collections$UnmodifiableSortedMap" | "java/util/Collections$SynchronizedSortedMap" => ("java/util/SortedMap", true),
        "java/util/Collections$UnmodifiableNavigableMap" | "java/util/Collections$SynchronizedNavigableMap" => ("java/util/NavigableMap", true),
        "java/util/List" | "java/util/Set" | "java/util/Map" | "java/util/Collection" | "java/util/SortedSet" | "java/util/NavigableSet" | "java/util/SortedMap" | "java/util/NavigableMap" | "java/lang/Iterable" => (ctx.class_name(), true),
        other => (other, false),
    };

    // The grouped arms match on the canonical collection class, so
    // swap in a local identity carrying it. The local lives until
    // invoke returns and every arm runs inside that scope.
    let mut identity = *ctx.identity;
    identity.class = class;
    ctx.identity = unsafe { &*(&identity as *const crate::native::NativeIdentity) };
    if may_view && !ctx.is_static {
        let target = resolve_view(ctx.vm, ctx.raw_this());
        if target != ctx.raw_this() {
            ctx.set_view_target(target);
        }
    }

    // Sub-routed classes are terminal here: no main-match arms exist for
    // them, and ConcurrentHashMap/ConcurrentLinkedQueue route to sub 0.
    if sub != 0 {
        return match sub {
            1 => base64::invoke(ctx),
            2 => zip::invoke(ctx),
            _ => concurrent::invoke(ctx),
        };
    }

    let clean = crate::native::common::clean_class_name(ctx.class_name());
    if MAP_CLASSES.contains(&clean) {
        match ctx.method {
            crate::vm::METHOD_IS_EMPTY => return Some(map_is_empty(ctx)),
            crate::vm::METHOD_CLEAR => return Some(map_clear(ctx)),
            _ => {}
        }
    }

    match (clean, ctx.method) {
        ("java/util/concurrent/ConcurrentLinkedQueue", "poll") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len() as u32;
                if size > 0 {
                    let val = fields.elem_ref(0).copied().unwrap_or(0);
                    for i in 1..size {
                        if let Some(&v) = fields.elem_ref((i) as usize) {
                            fields.set_elem((i - 1) as usize, v);
                        }
                    }

                    fields.remove_elem((size - 1) as usize);
                    fields.set_coll_len((size - 1) as usize);
                    return Some(Ok(Some(val as u64)));
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/AbstractQueue", "remove") | ("java/util/AbstractQueue", "element")
        | ("java/util/AbstractQueue", "peek") => {
            let this_id = ctx.this();
            if ctx.method == "remove" && ctx.args.len() > 1 {
                // Collection.remove(Object) on a queue.
                let elem = ctx.arg(1);
                let mut removed = false;
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    let size = fields.coll_len();
                    for idx in 0..size {
                        if fields.elem_ref(idx).copied().unwrap_or(0) == elem {
                            for i in idx + 1..size {
                                let next = fields.elem_ref(i).copied().unwrap_or(0);
                                fields.set_elem(i - 1, next);
                            }
                            fields.remove_elem(size - 1);
                            fields.set_coll_len(size - 1);
                            removed = true;
                            break;
                        }
                    }
                }
                return Some(Ok(Some(if removed { 1 } else { 0 })));
            }
            let head = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    if fields.coll_len() == 0 {
                        None
                    } else {
                        Some(fields.elem_ref(0).copied().unwrap_or(0))
                    }
                }
                _ => None,
            };
            match head {
                None => {
                    if ctx.method == "peek" {
                        Some(Ok(Some(0)))
                    } else {
                        Some(Err("java.util.NoSuchElementException".to_string()))
                    }
                }
                Some(val) => {
                    if ctx.method == "remove" {
                        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                            let size = fields.coll_len();
                            for i in 1..size {
                                let next = fields.elem_ref(i).copied().unwrap_or(0);
                                fields.set_elem(i - 1, next);
                            }
                            fields.remove_elem(size - 1);
                            fields.set_coll_len(size - 1);
                        }
                    }
                    Some(Ok(Some(val as u64)))
                }
            }
        }

        ("android/util/Log", _) | ("java/util/Random", _) => return random_invoke(clean, ctx),

        ("java/util/regex/Pattern", _) | ("java/util/regex/Matcher", _) => return regex_invoke(clean, ctx),

        ("java/util/UUID", _) => return uuid_invoke(ctx),

        ("java/util/Calendar", _) | ("java/util/Date", _) | ("java/util/GregorianCalendar", _) | ("java/util/TimeZone", _) => return calendar_invoke(clean, ctx),

        ("java/util/function/BiPredicate", "test") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let a = ctx.arg(1);
            let b = ctx.arg(2);
            let res = match invoke_instance_method(ctx.vm, this_id, "test", &[a, b]) {
                Ok(r) => r,
                Err(e) => return Some(Err(e)),
            };

            Some(Ok(Some(res)))
        }

        ("java/util/function/Predicate", "test") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let arg = ctx.arg(1);
            let res = match invoke_instance_method(ctx.vm, this_id, "test", &[arg]) {
                Ok(r) => r,
                Err(e) => return Some(Err(e)),
            };

            Some(Ok(Some(res)))
        }

        ("java/util/HashMap", "<init>")
        | ("java/util/LinkedHashMap", "<init>")
        | ("java/util/WeakHashMap", "<init>")
        | ("java/util/IdentityHashMap", "<init>")
        | ("java/util/concurrent/ConcurrentHashMap", "<init>")
        | ("java/util/Hashtable", "<init>")
        | ("java/util/EnumMap", "<init>") => {
            let this_id = ctx.this();
            ctx.vm.ensure_map(this_id);
            let sig = ctx.sig.unwrap_or("");

            if sig.contains("Map;") {
                let source = ctx.arg(1);
                if source == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                let pairs = match source_map_entries(ctx.vm, source) {
                    Ok(entries) => entries,
                    Err(e) => return Some(Err(e)),
                };

                for (k, v) in pairs {
                    ctx.vm.map_put(this_id, k, v);
                }
            }

            Some(Ok(None))
        }

        ("java/util/StringJoiner", "<init>") => {
            let this_id = ctx.this();
            let delim = ctx.arg(1);
            let (prefix, suffix) = if ctx.args.len() > 3 {
                (ctx.arg(2), ctx.arg(3))
            } else {
                (0, 0)
            };

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("delimiter".to_string(), delim);
                fields.insert("prefix".to_string(), prefix);
                fields.insert("suffix".to_string(), suffix);
                fields.insert("empty_value".to_string(), 0);
                fields.set_coll_len((0) as usize);
            }

            Some(Ok(None))
        }

        ("java/util/StringJoiner", crate::vm::METHOD_ADD) => {
            let this_id = ctx.this();
            let part = value_to_string(ctx.vm, ctx.arg(1));
            let part_id = ctx.vm.heap.alloc_string(&part);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len() as u32;
                fields.set_elem((size) as usize, part_id);
                fields.set_coll_len((size + 1) as usize);
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/util/StringJoiner", "merge") => {
            let this_id = ctx.this();
            let other = ctx.arg(1);
            if other == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let (other_delim_id, part_ids) = match ctx.vm.heap.get(other) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let size = fields.coll_len() as u32;
                    (
                        fields.get("delimiter").copied().unwrap_or(0),
                        (0..size).map(|i| fields.elem_ref((i) as usize).copied().unwrap_or(0)).collect::<Vec<u32>>(),
                    )
                }
                _ => (0, Vec::new()),
            };

            if !part_ids.is_empty() {
                let other_delim = ctx.vm.heap.get_string(other_delim_id).unwrap_or("").to_string();
                let parts: Vec<String> = part_ids.iter().map(|&id| ctx.vm.heap.get_string(id).unwrap_or("").to_string()).collect();
                let merged_id = ctx.vm.heap.alloc_string_owned(parts.join(&other_delim));

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    let size = fields.coll_len() as u32;
                    fields.set_elem((size) as usize, merged_id);
                    fields.set_coll_len((size + 1) as usize);
                }
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/util/StringJoiner", "setEmptyValue") => {
            let this_id = ctx.this();
            let empty_value = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert("empty_value".to_string(), empty_value);
            }

            Some(Ok(Some(this_id as u64)))
        }

        ("java/util/StringJoiner", "length") | ("java/util/StringJoiner", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let (delim_id, prefix_id, suffix_id, empty_id, part_ids) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let size = fields.coll_len() as u32;
                    (
                        fields.get("delimiter").copied().unwrap_or(0),
                        fields.get("prefix").copied().unwrap_or(0),
                        fields.get("suffix").copied().unwrap_or(0),
                        fields.get("empty_value").copied().unwrap_or(0),
                        (0..size).map(|i| fields.elem_ref((i) as usize).copied().unwrap_or(0)).collect::<Vec<u32>>(),
                    )
                }

                _ => (0, 0, 0, 0, Vec::new()),
            };

            let joined = if part_ids.is_empty() && empty_id != 0 {
                ctx.vm.heap.get_string(empty_id).unwrap_or("").to_string()
            } else {
                let delim = ctx.vm.heap.get_string(delim_id).unwrap_or("").to_string();
                let prefix = ctx.vm.heap.get_string(prefix_id).unwrap_or("").to_string();
                let suffix = ctx.vm.heap.get_string(suffix_id).unwrap_or("").to_string();
                let parts: Vec<String> = part_ids.iter().map(|&id| ctx.vm.heap.get_string(id).unwrap_or("").to_string()).collect();
                format!("{}{}{}", prefix, parts.join(&delim), suffix)
            };

            if ctx.method == "length" {
                Some(Ok(Some(joined.chars().count() as u64)))
            } else {
                Some(Ok(Some(ctx.vm.heap.alloc_string(&joined) as u64)))
            }
        }

        ("java/util/TreeMap", "<init>") | ("java/util/concurrent/ConcurrentSkipListMap", "<init>") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.set_coll_len((0) as usize);
            }

            if ctx.args.len() > 1 {
                let arg = ctx.arg(1);
                if arg != 0 {
                    let arg_class = match ctx.vm.heap.get(arg) {
                        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                        _ => "",
                    };

                    if arg_class.contains("TreeMap") || arg_class.contains("SortedMap") {
                        let inherited = match ctx.vm.heap.get(arg) {
                            Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_COMPARATOR).copied().unwrap_or(0),
                            _ => 0,
                        };

                        if inherited != 0 {
                            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                                fields.insert(crate::vm::FIELD_COMPARATOR.to_string(), inherited);
                            }
                        }

                        ctx.vm.ensure_map(arg);
                        let pairs: Vec<(u32, u32)> = ctx.vm.heap.map_entries(arg);
                        for (k, v) in pairs {
                            ctx.vm.map_put(this_id, k, v);
                        }
                    } else if !ctx.sig.unwrap_or("").contains("Comparator") && (arg_class.contains("Map") || is_dex_map_receiver(ctx.vm, arg)) {
                        let pairs = match source_map_entries(ctx.vm, arg) {
                            Ok(entries) => entries,
                            Err(e) => return Some(Err(e)),
                        };

                        for (k, v) in pairs {
                            ctx.vm.map_put(this_id, k, v);
                        }
                    } else {
                        if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                            fields.insert(crate::vm::FIELD_COMPARATOR.to_string(), arg);
                        }
                    }
                }
            }

            Some(Ok(None))
        }

        ("java/util/TreeMap", "firstKey") | ("java/util/TreeMap", "lastKey") | ("java/util/concurrent/ConcurrentSkipListMap", "firstKey") | ("java/util/concurrent/ConcurrentSkipListMap", "lastKey") => {
            let this_id = ctx.this();
            ctx.vm.ensure_map(this_id);
            let key = ctx.vm.heap.coll(this_id).and_then(|c| {
                if ctx.method == "firstKey" {
                    c.keys.first().copied()
                } else {
                    c.keys.last().copied()
                }
            });

            Some(Ok(key.map(|k| k as u64)))
        }

        ("java/util/TreeMap", "firstEntry") | ("java/util/TreeMap", "lastEntry") | ("java/util/concurrent/ConcurrentSkipListMap", "firstEntry") | ("java/util/concurrent/ConcurrentSkipListMap", "lastEntry") => {
            let this_id = ctx.this();
            ctx.vm.ensure_map(this_id);
            let pairs = ctx.vm.heap.map_entries(this_id);
            let pair = if ctx.method == "firstEntry" { pairs.first().copied() } else { pairs.last().copied() };
            let entry_id = pair.map(|(k, v)| {
                ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/AbstractMap$SimpleEntry;"),
                    fields: crate::vm::InstanceFields::entry(k, v, this_id),
                })
            });

            Some(Ok(entry_id.map(|e| e as u64)))
        }

        ("java/security/Provider", crate::vm::METHOD_PUT)
        | ("java/util/Properties", crate::vm::METHOD_PUT)
        | ("java/util/Properties", "setProperty")
        | ("java/util/Map", crate::vm::METHOD_PUT)
        | ("java/util/SortedMap", crate::vm::METHOD_PUT)
        | ("java/util/NavigableMap", crate::vm::METHOD_PUT)
        | ("java/util/concurrent/ConcurrentSkipListMap", crate::vm::METHOD_PUT)
        | ("java/util/EnumMap", crate::vm::METHOD_PUT)
        | ("java/util/jar/Attributes", crate::vm::METHOD_PUT)
        | ("java/util/jar/Attributes", "putValue") => {
            let this_id = ctx.this();
            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            let key_id = map_key_for_receiver(ctx.vm, this_id, ctx.arg(1));
            let val_id = ctx.arg(2);
            let old = ctx.vm.map_put(this_id, key_id, val_id);
            Some(Ok(Some(old.unwrap_or(0) as u64)))
        }

        ("java/security/Provider", crate::vm::METHOD_GET)
        | ("java/util/Properties", crate::vm::METHOD_GET)
        | ("java/util/AbstractMap", crate::vm::METHOD_GET)
        | ("java/util/Map", crate::vm::METHOD_GET)
        | ("java/util/SortedMap", crate::vm::METHOD_GET)
        | ("java/util/NavigableMap", crate::vm::METHOD_GET)
        | ("java/util/concurrent/ConcurrentSkipListMap", crate::vm::METHOD_GET)
        | ("java/util/EnumMap", crate::vm::METHOD_GET)
        | ("java/util/jar/Attributes", crate::vm::METHOD_GET)
        | ("java/util/jar/Attributes", "getValue") => {
            let this_id = ctx.this();
            let key_id = map_key_for_receiver(ctx.vm, this_id, ctx.arg(1));
            if is_dex_map_receiver(ctx.vm, this_id) {
                let val = match dex_map_find(ctx.vm, this_id, key_id) {
                    Ok(found) => found.unwrap_or(0),
                    Err(e) => return Some(Err(e)),
                };
                return Some(Ok(Some(val as u64)));
            }

            let val = ctx.vm.map_get(this_id, key_id).unwrap_or(0);
            Some(Ok(Some(val as u64)))
        }

        ("java/security/Provider", "getOrDefault")
        | ("java/util/Properties", "getOrDefault")
        | ("java/util/Hashtable", "getOrDefault")
        | ("java/util/AbstractMap", "getOrDefault")
        | ("java/util/Map", "getOrDefault")
        | ("java/util/SortedMap", "getOrDefault")
        | ("java/util/NavigableMap", "getOrDefault")
        | ("java/util/concurrent/ConcurrentSkipListMap", "getOrDefault")
        | ("java/util/EnumMap", "getOrDefault") => {
            let this_id = ctx.this();
            let key_id = map_key_for_receiver(ctx.vm, this_id, ctx.arg(1));
            let default_val = ctx.arg(2);

            if is_dex_map_receiver(ctx.vm, this_id) {
                let val = match dex_map_find(ctx.vm, this_id, key_id) {
                    Ok(found) => found.unwrap_or(default_val),
                    Err(e) => return Some(Err(e)),
                };
                return Some(Ok(Some(val as u64)));
            }

            let val = ctx.vm.map_get(this_id, key_id).unwrap_or(default_val);
            Some(Ok(Some(val as u64)))
        }

        ("java/util/Properties", "getProperty") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let default_val = if ctx.args.len() > 2 { ctx.arg(2) } else { 0 };
            let val = ctx.vm.map_get(this_id, key_id).unwrap_or(default_val);

            Some(Ok(Some(val as u64)))
        }

        ("java/util/Properties", "load") => {
            let this_id = ctx.this();
            let stream_arg = ctx.arg(1);
            if stream_arg == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let (stream_id, _) = crate::native::io::resolve_wrapped_stream(ctx.vm, stream_arg);
            let mut bytes = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(stream_id) {
                let buf_id = fields.get(crate::vm::FIELD_BUF).copied().unwrap_or(0);
                let pos = fields.get(crate::vm::FIELD_POS).copied().unwrap_or(0) as usize;
                let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0) as usize;

                if let Some(DalvikObject::Array { data: ArrayData::Byte(arr), .. }) = ctx.vm.heap.get(buf_id) {
                    let total = count.min(arr.len());
                    if pos < total {
                        bytes = arr[pos..total].iter().map(|&b| b as u8).collect();
                    }
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(stream_id) {
                let count = fields.get(crate::vm::FIELD_COUNT).copied().unwrap_or(0);
                fields.insert(crate::vm::FIELD_POS.to_string(), count);
            }

            let text: String = bytes.iter().map(|&b| b as char).collect();
            let mut physical = text.split('\n').peekable();
            while let Some(first) = physical.next() {
                let mut line = first.strip_suffix('\r').unwrap_or(first).to_string();
                let lead = line.len() - line.trim_start_matches([' ', '\t', '\u{c}']).len();
                let first_non_ws = line[lead..].chars().next();

                if first_non_ws.is_none() || first_non_ws == Some('#') || first_non_ws == Some('!') {
                    continue;
                }

                loop {
                    let trailing = line.chars().rev().take_while(|&c| c == '\\').count();
                    if trailing % 2 == 1 {
                        line.pop();
                        match physical.next() {
                            Some(next) => {
                                let next = next.strip_suffix('\r').unwrap_or(next);
                                line.push_str(next.trim_start_matches([' ', '\t', '\u{c}']));
                            }
                            None => break,
                        }
                    } else {
                        break;
                    }
                }

                match parse_properties_line(&line) {
                    Ok((k, v)) => {
                        let k_id = ctx.vm.heap.alloc_string(&k);
                        let v_id = ctx.vm.heap.alloc_string(&v);
                        ctx.vm.map_put(this_id, k_id, v_id);
                    }
                    Err(e) => return Some(Err(e)),
                }
            }

            Some(Ok(None))
        }

        ("java/security/Provider", "containsKey")
        | ("java/util/Properties", "containsKey")
        | ("java/util/AbstractMap", "containsKey")
        | ("java/util/Map", "containsKey")
        | ("java/util/SortedMap", "containsKey")
        | ("java/util/NavigableMap", "containsKey")
        | ("java/util/concurrent/ConcurrentSkipListMap", "containsKey")
        | ("java/util/EnumMap", "containsKey")
        | ("java/util/jar/Attributes", "containsKey") => {
            let this_id = ctx.this();
            let key_id = map_key_for_receiver(ctx.vm, this_id, ctx.arg(1));
            if is_dex_map_receiver(ctx.vm, this_id) {
                let contains = match dex_map_find(ctx.vm, this_id, key_id) {
                    Ok(found) => found.is_some(),
                    Err(e) => return Some(Err(e)),
                };
                return Some(Ok(Some(if contains { 1 } else { 0 })));
            }

            let contains = ctx.vm.map_contains_key(this_id, key_id);
            Some(Ok(Some(if contains { 1 } else { 0 })))
        }

        ("java/security/Provider", crate::vm::METHOD_REMOVE)
        | ("java/util/AbstractMap", crate::vm::METHOD_REMOVE)
        | ("java/util/Properties", crate::vm::METHOD_REMOVE)
        | ("java/util/Map", crate::vm::METHOD_REMOVE)
        | ("java/util/SortedMap", crate::vm::METHOD_REMOVE)
        | ("java/util/NavigableMap", crate::vm::METHOD_REMOVE)
        | ("java/util/concurrent/ConcurrentSkipListMap", crate::vm::METHOD_REMOVE)
        | ("java/util/EnumMap", crate::vm::METHOD_REMOVE)
        | ("java/util/jar/Attributes", crate::vm::METHOD_REMOVE) => {
            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            let this_id = ctx.this();
            let key_id = map_key_for_receiver(ctx.vm, this_id, ctx.arg(1));
            if is_dex_map_receiver(ctx.vm, this_id) {
                return Some(match dex_map_remove_entry(ctx.vm, this_id, key_id) {
                    Ok(old) => Ok(Some(old as u64)),
                    Err(e) => Err(e),
                });
            }

            let old = ctx.vm.map_remove(this_id, key_id).unwrap_or(0);
            Some(Ok(Some(old as u64)))
        }

        ("java/security/Provider", crate::vm::METHOD_SIZE)
        | ("java/util/Properties", crate::vm::METHOD_SIZE)
        | ("java/util/Map", crate::vm::METHOD_SIZE)
        | ("java/util/AbstractMap", crate::vm::METHOD_SIZE)
        | ("java/util/SortedMap", crate::vm::METHOD_SIZE)
        | ("java/util/NavigableMap", crate::vm::METHOD_SIZE)
        | ("java/util/concurrent/ConcurrentSkipListMap", crate::vm::METHOD_SIZE)
        | ("java/util/EnumMap", crate::vm::METHOD_SIZE)
        | ("java/util/IdentityHashMap", crate::vm::METHOD_SIZE)
        | ("java/util/concurrent/ConcurrentHashMap", crate::vm::METHOD_SIZE)
        | ("java/util/jar/Attributes", crate::vm::METHOD_SIZE) => {
            let this_id = ctx.this();
            if is_dex_map_receiver(ctx.vm, this_id) {
                let entries = match dex_map_entries(ctx.vm, this_id) {
                    Ok(entries) => entries,
                    Err(e) => return Some(Err(e)),
                };

                return Some(Ok(Some(entries.len() as u64)));
            }

            Some(Ok(Some(ctx.vm.map_size(this_id) as u64)))
        }

        ("java/util/AbstractMap", "entrySet")
        | ("java/util/Hashtable", "entrySet")
        | ("java/util/Map", "entrySet")
        | ("java/util/SortedMap", "entrySet")
        | ("java/util/NavigableMap", "entrySet")
        | ("java/util/HashMap", "entrySet")
        | ("java/util/LinkedHashMap", "entrySet")
        | ("java/util/TreeMap", "entrySet")
        | ("java/util/concurrent/ConcurrentSkipListMap", "entrySet")
        | ("java/util/EnumMap", "entrySet")
        | ("java/util/IdentityHashMap", "entrySet")
        | ("java/util/WeakHashMap", "entrySet")
        | ("java/util/concurrent/ConcurrentHashMap", "entrySet")
        | ("java/util/jar/Attributes", "entrySet") => {
            let this_id = ctx.this();
            let dex_receiver = is_dex_map_receiver(ctx.vm, this_id);
            static ENTRY_IDS: std::sync::OnceLock<(&'static str, u32, &'static str, u32)> = std::sync::OnceLock::new();
            let (entry_class_name, entry_class_id, set_class_name, set_class_id) = *ENTRY_IDS.get_or_init(|| (crate::vm::intern_class_name("Ljava/util/AbstractMap$SimpleEntry;"), crate::vm::intern_class_id("Ljava/util/AbstractMap$SimpleEntry;"), crate::vm::intern_class_name("Ljava/util/HashSet;"), crate::vm::intern_class_id("Ljava/util/HashSet;")));
            let mut entry_ids = Vec::new();

            if dex_receiver {
                let pairs = match dex_map_entries(ctx.vm, this_id) {
                    Ok(entries) => entries,
                    Err(e) => return Some(Err(e)),
                };
                entry_ids.reserve(pairs.len());
                for (k, v) in pairs {
                    entry_ids.push(ctx.vm.heap.alloc_with_class_id(DalvikObject::Instance {
                        class_name: entry_class_name,
                        fields: crate::vm::InstanceFields::entry(k, v, this_id),
                    }, entry_class_id));
                }
            } else {
                ctx.vm.ensure_map(this_id);
                let len = ctx.vm.heap.coll(this_id).map_or(0, |coll| coll.keys.len());
                entry_ids.reserve(len);
                for idx in 0..len {
                    let (k, v) = match ctx.vm.heap.coll(this_id) {
                        Some(coll) => (coll.keys[idx], coll.vals[idx]),
                        None => break,
                    };
                    entry_ids.push(ctx.vm.heap.alloc_with_class_id(DalvikObject::Instance {
                        class_name: entry_class_name,
                        fields: crate::vm::InstanceFields::entry(k, v, this_id),
                    }, entry_class_id));
                }
            }

            let mut set_fields = crate::hash::InternalMap::default();
            set_fields.insert("map_id".to_string(), this_id);
            set_fields.insert(crate::vm::FIELD_ENTRYSET_VIEW.to_string(), 1);
            let set_id = ctx.vm.heap.alloc_with_class_id(DalvikObject::Instance {
                class_name: set_class_name,
                fields: set_fields.into(),
            }, set_class_id);

            ctx.vm.set_replace_exact_deferred(set_id, entry_ids);
            if !dex_receiver {
                stamp_view(ctx.vm, set_id, this_id);
            }
            Some(Ok(Some(set_id as u64)))
        }

        ("java/util/AbstractMap", "keySet")
        | ("java/security/Provider", "keySet")
        | ("java/util/Properties", "keySet")
        | ("java/util/Hashtable", "keySet")
        | ("java/util/Map", "keySet")
        | ("java/util/SortedMap", "keySet")
        | ("java/util/NavigableMap", "keySet")
        | ("java/util/HashMap", "keySet")
        | ("java/util/LinkedHashMap", "keySet")
        | ("java/util/TreeMap", "keySet")
        | ("java/util/concurrent/ConcurrentSkipListMap", "keySet")
        | ("java/util/EnumMap", "keySet")
        | ("java/util/IdentityHashMap", "keySet")
        | ("java/util/WeakHashMap", "keySet")
        | ("java/util/concurrent/ConcurrentHashMap", "keySet")
        | ("java/util/jar/Attributes", "keySet")
        | ("java/util/Properties", "stringPropertyNames") => {
            let this_id = ctx.this();
            let dex_receiver = is_dex_map_receiver(ctx.vm, this_id);
            let keys: Vec<u32> = if dex_receiver {
                match dex_map_entries(ctx.vm, this_id) {
                    Ok(entries) => entries.iter().map(|&(k, _)| k).collect(),
                    Err(e) => return Some(Err(e)),
                }
            } else {
                ctx.vm.ensure_map(this_id);
                ctx.vm.heap.coll(this_id).map(|c| c.keys.clone()).unwrap_or_default()
            };

            let mut set_fields = crate::hash::InternalMap::default();
            set_fields.insert("map_id".to_string(), this_id);
            set_fields.insert(crate::vm::FIELD_KEYSET_VIEW.to_string(), 1);
            let set_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/HashSet;"),
                fields: set_fields.into(),
            });

            ctx.vm.set_extend_exact(set_id, &keys);
            if !dex_receiver {
                stamp_view(ctx.vm, set_id, this_id);
            }
            Some(Ok(Some(set_id as u64)))
        }

        ("java/util/concurrent/ConcurrentHashMap", "newKeySet") => {
            if ctx.sig == Some("(I)Ljava/util/concurrent/ConcurrentHashMap$KeySetView;") && (ctx.arg(0) as i32) < 0 {
                return Some(Err("java.lang.IllegalArgumentException: Initial capacity cannot be negative".to_string()));
            }

            let map_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/concurrent/ConcurrentHashMap;"),
                fields: crate::vm::InstanceFields::default(),
            });
            ctx.vm.ensure_map(map_id);

            let mut set_fields = crate::hash::InternalMap::default();
            set_fields.insert("map_id".to_string(), map_id);
            let set_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/concurrent/ConcurrentHashMap$KeySetView;"),
                fields: set_fields.into(),
            });
            ctx.vm.ensure_set(set_id);
            stamp_view(ctx.vm, set_id, map_id);
            Some(Ok(Some(set_id as u64)))
        }

        // The compute family: one shared body for every Map
        // receiver identity resolution can produce. Concrete
        // computeIfAbsent also has an exact registered body that
        // delegates to the same implementation.
        (class, method)
            if matches!(method, "compute" | "computeIfAbsent" | "computeIfPresent" | "merge")
                && matches!(class, "java/util/concurrent/ConcurrentHashMap" | "java/util/HashMap" | "java/util/IdentityHashMap" | "java/util/WeakHashMap" | "java/util/LinkedHashMap" | "java/util/TreeMap" | "java/util/concurrent/ConcurrentSkipListMap" | "java/util/EnumMap" | "java/util/Hashtable" | "java/util/Properties" | "java/security/Provider" | "java/util/jar/Attributes" | "java/util/SortedMap" | "java/util/NavigableMap" | "java/util/AbstractMap" | "java/util/Map") =>
        {
            let (key_id, val_id, func_id) = if ctx.method == "merge" {
                (ctx.arg(1), ctx.arg(2), ctx.arg(3))
            } else {
                (ctx.arg(1), 0, ctx.arg(2))
            };
            Some(map_compute_family(ctx.vm, ctx.raw_this(), ctx.this(), ctx.method, key_id, val_id, func_id))
        }

        ("java/util/concurrent/ConcurrentHashMap", crate::vm::METHOD_FOR_EACH)
        | ("java/util/HashMap", crate::vm::METHOD_FOR_EACH)
        | ("java/util/IdentityHashMap", crate::vm::METHOD_FOR_EACH)
        | ("java/util/WeakHashMap", crate::vm::METHOD_FOR_EACH)
        | ("java/util/LinkedHashMap", crate::vm::METHOD_FOR_EACH)
        | ("java/util/TreeMap", crate::vm::METHOD_FOR_EACH)
        | ("java/util/concurrent/ConcurrentSkipListMap", crate::vm::METHOD_FOR_EACH)
        | ("java/util/EnumMap", crate::vm::METHOD_FOR_EACH)
        | ("java/util/SortedMap", crate::vm::METHOD_FOR_EACH)
        | ("java/util/NavigableMap", crate::vm::METHOD_FOR_EACH)
        | ("java/util/AbstractMap", crate::vm::METHOD_FOR_EACH)
        | ("java/util/Map", crate::vm::METHOD_FOR_EACH) => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            if is_dex_map_receiver(ctx.vm, this_id) {
                let pairs = match dex_map_entries(ctx.vm, this_id) {
                    Ok(entries) => entries,
                    Err(e) => return Some(Err(e)),
                };

                for (k, v) in pairs {
                    if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[k, v]) {
                        return Some(Err(e));
                    }
                }

                return Some(Ok(None));
            }

            ctx.vm.ensure_map(this_id);
            let pairs: Vec<(u32, u32)> = ctx.vm.heap.map_entries(this_id);
            for (k, v) in pairs {
                if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[k, v]) {
                    return Some(Err(e));
                }
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/ConcurrentHashMap", "replaceAll")
        | ("java/util/HashMap", "replaceAll")
        | ("java/util/IdentityHashMap", "replaceAll")
        | ("java/util/WeakHashMap", "replaceAll")
        | ("java/util/LinkedHashMap", "replaceAll")
        | ("java/util/TreeMap", "replaceAll")
        | ("java/util/concurrent/ConcurrentSkipListMap", "replaceAll")
        | ("java/util/EnumMap", "replaceAll")
        | ("java/util/SortedMap", "replaceAll")
        | ("java/util/NavigableMap", "replaceAll")
        | ("java/util/AbstractMap", "replaceAll")
        | ("java/util/Map", "replaceAll") => {
            let this_id = ctx.this();
            let function_id = ctx.arg(1);
            if function_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            if is_dex_map_receiver(ctx.vm, this_id) {
                let pairs = match dex_map_entries(ctx.vm, this_id) {
                    Ok(entries) => entries,
                    Err(e) => return Some(Err(e)),
                };

                for (k, v) in pairs {
                    let new_val = match invoke_instance_method(ctx.vm, function_id, "apply", &[k, v]) {
                        Ok(val) => val as u32,
                        Err(e) => return Some(Err(e)),
                    };

                    if let Err(e) = dex_map_put(ctx.vm, this_id, k, new_val) {
                        return Some(Err(e));
                    }
                }

                return Some(Ok(None));
            }

            ctx.vm.ensure_map(this_id);
            let pairs: Vec<(u32, u32)> = ctx.vm.heap.map_entries(this_id);
            for (k, v) in pairs {
                let new_val = match invoke_instance_method(ctx.vm, function_id, "apply", &[k, v]) {
                    Ok(val) => val as u32,
                    Err(e) => return Some(Err(e)),
                };

                ctx.vm.map_put(this_id, k, new_val);
            }

            Some(Ok(None))
        }

        ("java/util/concurrent/ConcurrentSkipListMap", "putIfAbsent")
        | ("java/util/EnumMap", "putIfAbsent")
        | ("java/util/SortedMap", "putIfAbsent")
        | ("java/util/NavigableMap", "putIfAbsent")
        | ("java/util/AbstractMap", "putIfAbsent")
        | ("java/util/Map", "putIfAbsent") => {
            Some({ let delegate_args = [ctx.this(), ctx.arg(1), ctx.arg(2)]; map_put_if_absent(&mut *ctx.vm, ctx.identity, &delegate_args, ctx.state) })
        }

        ("java/util/Optional", _) | ("java/util/OptionalInt", _) | ("java/util/OptionalLong", _) | ("java/util/OptionalDouble", _) => return optional_invoke(clean, ctx),

        ("java/util/Arrays", "copyOfRange") => {
            let arr_id = ctx.this();
            let from_i32 = ctx.arg(1) as i32;
            let to_i32 = ctx.arg(2) as i32;
            let src_len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data, .. }) => data.len(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            if from_i32 < 0 || from_i32 as usize > src_len {
                return Some(Err("java.lang.ArrayIndexOutOfBoundsException".to_string()));
            }

            if to_i32 < from_i32 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            if to_i32 as i64 - from_i32 as i64 > 128 * 1024 * 1024 {
                return Some(Err("java.lang.OutOfMemoryError: copy too large".to_string()));
            }

            let from = from_i32 as usize;
            let to = to_i32 as usize;
            fn ranged<T: Copy>(values: &[T], from: usize, len: usize, zero: T) -> Vec<T> {
                let mut out = vec![zero; len];
                let take = values.len().saturating_sub(from).min(len);
                out[..take].copy_from_slice(&values[from..from + take]);
                out
            }

            if let Some(DalvikObject::Array { element_type, data }) = ctx.vm.heap.get(arr_id) {
                let elem_type = *element_type;
                let len = to.saturating_sub(from);
                let new_data = match data {
                    ArrayData::Byte(v) => ArrayData::Byte(ranged(v, from, len, 0)),
                    ArrayData::Char(v) => ArrayData::Char(ranged(v, from, len, 0)),
                    ArrayData::Short(v) => ArrayData::Short(ranged(v, from, len, 0)),
                    ArrayData::Int(v) => ArrayData::Int(ranged(v, from, len, 0)),
                    ArrayData::Long(v) => ArrayData::Long(ranged(v, from, len, 0)),
                    ArrayData::Float(v) => ArrayData::Float(ranged(v, from, len, 0.0)),
                    ArrayData::Double(v) => ArrayData::Double(ranged(v, from, len, 0.0)),
                    ArrayData::Boolean(v) => ArrayData::Boolean(ranged(v, from, len, 0)),
                    ArrayData::Object(v) => ArrayData::Object(ranged(v, from, len, 0)),
                };

                let id = ctx.vm.heap.alloc(DalvikObject::Array { element_type: elem_type, data: new_data });
                return Some(Ok(Some(id as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/util/Collections", "unmodifiableSet")
        | ("java/util/Collections", "unmodifiableMap")
        | ("java/util/Collections", "unmodifiableCollection")
        | ("java/util/Collections", "unmodifiableSortedSet")
        | ("java/util/Collections", "unmodifiableNavigableSet")
        | ("java/util/Collections", "unmodifiableSortedMap")
        | ("java/util/Collections", "unmodifiableNavigableMap")
        | ("java/util/Collections", "synchronizedList")
        | ("java/util/Collections", "synchronizedSet")
        | ("java/util/Collections", "synchronizedMap")
        | ("java/util/Collections", "synchronizedCollection")
        | ("java/util/Collections", "synchronizedSortedSet")
        | ("java/util/Collections", "synchronizedNavigableSet")
        | ("java/util/Collections", "synchronizedSortedMap")
        | ("java/util/Collections", "synchronizedNavigableMap") => {
            let src = ctx.this();
            if !matches!(ctx.vm.heap.get(src), Some(DalvikObject::Instance { .. })) {
                return Some(Ok(Some(src as u64)));
            }

            let class_name = match ctx.method {
                "unmodifiableList" => "Ljava/util/Collections$UnmodifiableList;",
                "unmodifiableSet" => "Ljava/util/Collections$UnmodifiableSet;",
                "unmodifiableMap" => "Ljava/util/Collections$UnmodifiableMap;",
                "unmodifiableCollection" => "Ljava/util/Collections$UnmodifiableCollection;",
                "unmodifiableSortedSet" => "Ljava/util/Collections$UnmodifiableSortedSet;",
                "unmodifiableNavigableSet" => "Ljava/util/Collections$UnmodifiableNavigableSet;",
                "unmodifiableSortedMap" => "Ljava/util/Collections$UnmodifiableSortedMap;",
                "unmodifiableNavigableMap" => "Ljava/util/Collections$UnmodifiableNavigableMap;",
                "synchronizedList" => "Ljava/util/Collections$SynchronizedList;",
                "synchronizedSet" => "Ljava/util/Collections$SynchronizedSet;",
                "synchronizedMap" => "Ljava/util/Collections$SynchronizedMap;",
                "synchronizedCollection" => "Ljava/util/Collections$SynchronizedCollection;",
                "synchronizedSortedSet" => "Ljava/util/Collections$SynchronizedSortedSet;",
                "synchronizedNavigableSet" => "Ljava/util/Collections$SynchronizedNavigableSet;",
                "synchronizedSortedMap" => "Ljava/util/Collections$SynchronizedSortedMap;",
                _ => "Ljava/util/Collections$SynchronizedNavigableMap;",
            };

            let class_name = crate::vm::intern_class_name(class_name);
            let fields = crate::vm::InstanceFields::view(src, ctx.method.starts_with("unmodifiable"));
            let id = ctx.vm.heap.alloc(DalvikObject::Instance { class_name, fields });
            ctx.vm.heap.set_object_flag(id, 4);

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Collections", "list") => {
            let enumeration = ctx.this();
            if enumeration == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            let mut elems = Vec::new();
            loop {
                match invoke_instance_method(ctx.vm, enumeration, "hasMoreElements", &[]) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(e) => return Some(Err(e)),
                }
                match invoke_instance_method(ctx.vm, enumeration, "nextElement", &[]) {
                    Ok(elem) => elems.push(elem as u32),
                    Err(e) => return Some(Err(e)),
                }
            }
            let mut fields = crate::vm::InstanceFields::default();
            fields.set_coll_len(elems.len());
            for (index, elem) in elems.into_iter().enumerate() {
                fields.set_elem(index, elem);
            }
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields,
            });
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Collections", "singletonList") => {
            let item = ctx.this();
            let mut fields = crate::vm::InstanceFields::default();
            fields.set_coll_len((1) as usize);
            fields.set_elem(0, item);
            fields.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields: fields,
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Collections", "singleton") => {
            let item = ctx.this();
            let mut fields = crate::vm::InstanceFields::default();
            fields.set_coll_len((1) as usize);
            fields.set_elem(0, item);
            fields.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/HashSet;"),
                fields: fields,
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Collections", "singletonMap") => {
            let key = ctx.this();
            let value = ctx.arg(1);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/HashMap;"),
                fields: fields.into(),
            });

            ctx.vm.map_put(id, key, value);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Collections", "addAll") => {
            let coll_id = ctx.arg(0);
            let arr_id = ctx.arg(1);
            let mut added = false;

            if let Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) = ctx.vm.heap.get(arr_id).cloned() {
                for e in elems {
                    if let Ok(r) = invoke_instance_method(ctx.vm, coll_id, crate::vm::METHOD_ADD, &[e]) {
                        if r != 0 {
                            added = true;
                        }
                    }
                }
            }

            Some(Ok(Some(if added { 1 } else { 0 })))
        }

        ("java/util/HashSet", crate::vm::METHOD_FOR_EACH)
        | ("java/util/TreeSet", crate::vm::METHOD_FOR_EACH)
        | ("java/util/concurrent/ConcurrentSkipListSet", crate::vm::METHOD_FOR_EACH)
        | ("java/util/LinkedHashSet", crate::vm::METHOD_FOR_EACH) => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            let mut elems = Vec::new();

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len() as u32;
                for i in 0..size {
                    if let Some(&e) = fields.elem_ref((i) as usize) {
                        elems.push(e);
                    }
                }
            }

            for e in elems {
                if let Err(err) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[e]) {
                    return Some(Err(err));
                }
            }

            Some(Ok(None))
        }

        ("java/util/ArrayDeque", "push")
        | ("java/util/ArrayDeque", "addFirst")
        | ("java/util/LinkedList", "push")
        | ("java/util/LinkedList", "addFirst") => {
            let this_id = ctx.this();
            let val_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len() as u32;
                for i in (0..size).rev() {
                    if let Some(&e) = fields.elem_ref((i) as usize) {
                        fields.set_elem((i + 1) as usize, e);
                    }
                }

                fields.set_elem(0, val_id);
                fields.set_coll_len((size + 1) as usize);
            }

            Some(Ok(None))
        }

        ("java/util/AbstractMap", "putAll")
        | ("java/util/Map", "putAll")
        | ("java/util/HashMap", "putAll")
        | ("java/util/WeakHashMap", "putAll")
        | ("java/util/LinkedHashMap", "putAll")
        | ("java/util/TreeMap", "putAll")
        | ("java/util/concurrent/ConcurrentSkipListMap", "putAll")
        | ("java/util/EnumMap", "putAll")
        | ("java/util/IdentityHashMap", "putAll")
        | ("java/util/Hashtable", "putAll")
        | ("java/util/Properties", "putAll")
        | ("java/util/concurrent/ConcurrentHashMap", "putAll")
        | ("java/security/Provider", "putAll")
        | ("java/util/jar/Attributes", "putAll") => {
            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if other_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let pairs = match source_map_entries(ctx.vm, other_id) {
                Ok(entries) => entries,
                Err(e) => return Some(Err(e)),
            };

            for (k, v) in pairs {
                let k = map_key_for_receiver(ctx.vm, this_id, k);
                ctx.vm.map_put(this_id, k, v);
            }

            Some(Ok(None))
        }

        ("java/util/AbstractMap", "values")
        | ("java/security/Provider", "values")
        | ("java/util/Properties", "values")
        | ("java/util/Hashtable", "values")
        | ("java/util/Map", "values")
        | ("java/util/SortedMap", "values")
        | ("java/util/NavigableMap", "values")
        | ("java/util/HashMap", "values")
        | ("java/util/LinkedHashMap", "values")
        | ("java/util/TreeMap", "values")
        | ("java/util/concurrent/ConcurrentSkipListMap", "values")
        | ("java/util/EnumMap", "values")
        | ("java/util/IdentityHashMap", "values")
        | ("java/util/WeakHashMap", "values")
        | ("java/util/concurrent/ConcurrentHashMap", "values")
        | ("java/util/jar/Attributes", "values") => {
            let this_id = ctx.this();
            let dex_receiver = is_dex_map_receiver(ctx.vm, this_id);
            let vals: Vec<u32> = if dex_receiver {
                match dex_map_entries(ctx.vm, this_id) {
                    Ok(entries) => entries.iter().map(|&(_, v)| v).collect(),
                    Err(e) => return Some(Err(e)),
                }
            } else {
                ctx.vm.ensure_map(this_id);
                ctx.vm.heap.coll(this_id).map(|c| c.vals.clone()).unwrap_or_default()
            };

            let mut sfields = crate::vm::InstanceFields::default();
            for (n, v) in vals.iter().enumerate() {
                sfields.set_elem((n) as usize, *v);
            }

            sfields.set_coll_len((vals.len() as u32) as usize);
            sfields.insert("map_id".to_string(), this_id);
            sfields.insert(crate::vm::FIELD_VALUES_VIEW.to_string(), 1);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields: sfields,
            });

            if !dex_receiver {
                stamp_view(ctx.vm, id, this_id);
            }
            Some(Ok(Some(id as u64)))
        }

        ("java/util/AbstractMap$SimpleImmutableEntry", "<init>")
        | ("java/util/AbstractMap$SimpleEntry", "<init>") => {
            let this_id = ctx.this();
            let key_id = ctx.arg(1);
            let val_id = ctx.arg(2);

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.init_entry(key_id, val_id);
            }

            Some(Ok(None))
        }

        ("java/util/Map$Entry", "getKey") => Some(entry_get_key(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/util/Map$Entry", "getValue") => Some(entry_get_value(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/util/AbstractMap$SimpleImmutableEntry", "setValue") => {
            Some(Err("java.lang.UnsupportedOperationException".to_string()))
        }

        ("java/util/AbstractMap$SimpleEntry", "setValue")
        | ("java/util/Map$Entry", "setValue") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let new_val = ctx.arg(1);
            let (old_val, map_id, key_id) = match ctx.vm.heap.get_mut(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let (kid, old, mid) = fields.entry_parts();
                    fields.insert(crate::vm::FIELD_VALUE.to_string(), new_val);
                    (old, mid, kid)
                }
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            if map_id != 0 {
                ctx.vm.map_put(map_id, key_id, new_val);
            }

            Some(Ok(Some(old_val as u64)))
        }

        ("java/util/AbstractMap$SimpleImmutableEntry", crate::vm::METHOD_TO_STRING)
        | ("java/util/AbstractMap$SimpleEntry", crate::vm::METHOD_TO_STRING)
        | ("java/util/Map$Entry", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let (key, value) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let (key, value, _) = fields.entry_parts();
                    (key, value)
                }
                _ => (0, 0),
            };

            let text = format!("{}={}", value_to_string(ctx.vm, key), value_to_string(ctx.vm, value));
            Some(Ok(Some(ctx.vm.heap.alloc_string(&text) as u64)))
        }

        ("java/util/AbstractMap$SimpleImmutableEntry", crate::vm::METHOD_HASH_CODE)
        | ("java/util/AbstractMap$SimpleEntry", crate::vm::METHOD_HASH_CODE)
        | ("java/util/Map$Entry", crate::vm::METHOD_HASH_CODE) => {
            let this_id = ctx.this();
            let (key, value) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let (key, value, _) = fields.entry_parts();
                    (key, value)
                }
                _ => (0, 0),
            };

            let hash = crate::native::common::object_hash(ctx.vm, key) ^ crate::native::common::object_hash(ctx.vm, value);
            Some(Ok(Some(hash as u64)))
        }

        ("java/util/AbstractMap$SimpleImmutableEntry", crate::vm::METHOD_EQUALS)
        | ("java/util/AbstractMap$SimpleEntry", crate::vm::METHOD_EQUALS)
        | ("java/util/Map$Entry", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other = ctx.arg(1);
            if other == 0 {
                return Some(ctx.ok_bool(false));
            }

            let (key, value) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let (key, value, _) = fields.entry_parts();
                    (key, value)
                }
                _ => (0, 0),
            };

            let other_key = match invoke_instance_method(ctx.vm, other, "getKey", &[]) {
                Ok(v) => v as u32,
                Err(_) => return Some(ctx.ok_bool(false)),
            };

            let other_value = match invoke_instance_method(ctx.vm, other, "getValue", &[]) {
                Ok(v) => v as u32,
                Err(_) => return Some(ctx.ok_bool(false)),
            };

            let equal = objects_equal(ctx.vm, key, other_key) && objects_equal(ctx.vm, value, other_value);
            Some(ctx.ok_bool(equal))
        }

        ("java/util/jar/Attributes", _) | ("java/util/jar/Attributes$Name", _) => return jar_invoke(clean, ctx),

        ("java/util/jar/Manifest", _) => return manifest_invoke(ctx),

        ("java/util/EnumSet", "of") | ("java/util/EnumSet", "allOf") | ("java/util/EnumSet", "noneOf") | ("java/util/EnumSet", "range") | ("java/util/EnumSet", "complementOf") | ("java/util/EnumSet", "copyOf") => {
            let set_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/EnumSet;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            ctx.vm.ensure_set(set_id);
            let mut elems: Vec<u32> = Vec::new();
            match ctx.method {
                "of" => {
                    for &a in ctx.args.iter() {
                        match ctx.vm.heap.get(a) {
                            Some(DalvikObject::Array { data, .. }) => {
                                if let crate::vm::ArrayData::Object(items) = data {
                                    elems.extend(items.iter().copied());
                                }
                            }
                            Some(DalvikObject::Instance { .. }) => elems.push(a),
                            _ => {}
                        }
                    }
                }

                "noneOf" => {}
                "allOf" => {
                    let class_id = ctx.arg(0);
                    elems = match enum_constants(ctx.vm, class_id) {
                        Ok(v) => v,
                        Err(e) => return Some(Err(e)),
                    };
                }
                "range" => {
                    let from = ctx.arg(0);
                    let to = ctx.arg(1);
                    let ord_of = |vm: &Vm, id: u32| -> i32 {
                        match vm.heap.get(id) {
                            Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(0) as i32,
                            _ => 0,
                        }
                    };

                    let lo = ord_of(ctx.vm, from);
                    let hi = ord_of(ctx.vm, to);
                    if let Some(DalvikObject::Instance { class_name, .. }) = ctx.vm.heap.get(from) {
                        let class_name = *class_name;
                        let class_id = ctx.vm.get_or_create_class_object(&class_name);
                        let constants = match enum_constants(ctx.vm, class_id) {
                            Ok(v) => v,
                            Err(e) => return Some(Err(e)),
                        };

                        for c in constants {
                            let o = ord_of(ctx.vm, c);
                            if o >= lo && o <= hi {
                                elems.push(c);
                            }
                        }
                    }
                }

                "complementOf" => {
                    let other = ctx.arg(0);
                    let members = get_collection_items(ctx.vm, other);
                    if let Some(&first) = members.first() {
                        if let Some(DalvikObject::Instance { class_name, .. }) = ctx.vm.heap.get(first) {
                            let class_name = *class_name;
                            let class_id = ctx.vm.get_or_create_class_object(&class_name);
                            let constants = match enum_constants(ctx.vm, class_id) {
                            Ok(v) => v,
                            Err(e) => return Some(Err(e)),
                        };

                        for c in constants {
                                if !members.contains(&c) {
                                    elems.push(c);
                                }
                            }
                        }
                    }
                }

                "copyOf" => {
                    let src_id = ctx.arg(0);
                    elems = get_collection_items(ctx.vm, src_id);
                }
                _ => {}
            }

            for e in elems {
                ctx.vm.set_add(set_id, e);
            }

            Some(Ok(Some(set_id as u64)))
        }

        ("java/util/List", crate::vm::METHOD_ADD)
        | ("java/util/ArrayList", crate::vm::METHOD_ADD)
        | ("java/util/Vector", crate::vm::METHOD_ADD)
        | ("java/util/Stack", crate::vm::METHOD_ADD)
        | ("java/util/Set", crate::vm::METHOD_ADD)
        | ("java/util/EnumSet", crate::vm::METHOD_ADD)
        | ("java/util/Collection", crate::vm::METHOD_ADD)
        | ("java/util/AbstractCollection", crate::vm::METHOD_ADD)
        | ("java/util/AbstractList", crate::vm::METHOD_ADD)
        | ("java/util/AbstractSet", crate::vm::METHOD_ADD)
        | ("java/util/AbstractQueue", crate::vm::METHOD_ADD)
        | ("java/util/Queue", crate::vm::METHOD_ADD)
        | ("java/util/Deque", crate::vm::METHOD_ADD)
        | ("java/util/ArrayDeque", crate::vm::METHOD_ADD)
        | ("java/util/LinkedList", crate::vm::METHOD_ADD)
        | ("java/util/concurrent/ConcurrentLinkedQueue", crate::vm::METHOD_ADD) => {
            let this_id = ctx.this();

            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            if ctx.args.len() >= 3 {
                let idx = ctx.arg(1) as usize;
                let item_id = ctx.arg(2);
                let size = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.coll_len() as u32 as usize,
                    _ => 0,
                };

                if idx > size {
                    return Some(Err(format!("java.lang.IndexOutOfBoundsException: Index {} out of bounds for length {}", idx, size)));
                }

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert_elem(idx, item_id);
                }

                return Some(Ok(None));
            }

            let item_id = ctx.arg(1);
            if is_map_view_no_add(ctx.vm, this_id) {
                return Some(Err("java.lang.UnsupportedOperationException".to_string()));
            }
            if item_id == 0 && matches!(ctx.class_name(), "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet" | "java/util/EnumSet") {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let is_set = ctx.class_name().contains("Set") || ctx.vm.heap.coll_is_set(this_id);
            if is_set {
                let added = ctx.vm.set_add(this_id, item_id);
                if matches!(ctx.class_name(), "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") && !ctx.vm.heap.coll(this_id).map_or(false, |coll| coll.sorted) {
                    let comp_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                        fields.get(crate::vm::FIELD_COMPARATOR).copied().unwrap_or(0)
                    } else {
                        0
                    };

                    if let Err(e) = sort_list(ctx.vm, this_id, comp_id) {
                        return Some(Err(e));
                    }
                }

                if added {
                    keyset_sync_add(ctx.vm, this_id, item_id);
                }

                return Some(Ok(Some(if added { 1 } else { 0 })));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.push_elem(item_id);
            }

            if matches!(ctx.class_name(), "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") {
                let comp_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    fields.get(crate::vm::FIELD_COMPARATOR).copied().unwrap_or(0)
                } else {
                    0
                };

                if let Err(e) = sort_list(ctx.vm, this_id, comp_id) {
                    return Some(Err(e));
                }
            }

            Some(Ok(Some(1)))
        }

        ("java/util/ArrayList", "<init>")
        | ("java/util/Vector", "<init>")
        | ("java/util/HashSet", "<init>")
        | ("java/util/LinkedHashSet", "<init>")
        | ("java/util/TreeSet", "<init>")
        | ("java/util/concurrent/ConcurrentSkipListSet", "<init>")
        | ("java/util/LinkedList", "<init>") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.set_coll_len((0) as usize);
            }

            let comparator_ctor = matches!(ctx.class_name(), "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet")
                && ctx.args.len() > 1
                && (ctx.sig_has_param("Ljava/util/Comparator;")
                    || (ctx.sig.is_none()
                        && match ctx.vm.heap.get(ctx.arg(1)) {
                            Some(DalvikObject::Instance { class_name, .. }) => class_name.contains("Comparator") || class_name.contains("Lambda"),
                            _ => false,
                        }));

            if comparator_ctor {
                let arg = ctx.arg(1);
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.insert(crate::vm::FIELD_COMPARATOR.to_string(), arg);
                }
            }

            if !comparator_ctor && ctx.shorty.starts_with("VL") && ctx.args.len() > 1 {
                let coll_id = ctx.arg(1);
                if coll_id != 0 {
                    let mut items_to_add = get_collection_items(ctx.vm, coll_id);
                    let use_iterator = items_to_add.is_empty() && !collection_is_backed(ctx.vm, coll_id);
                    if use_iterator {
                        let coll_class = match ctx.vm.heap.get(coll_id) {
                            Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                            _ => "",
                        };

                        let clean_class = clean_class_name(&coll_class).to_string();
                        let iter_id = match invoke_instance_method(ctx.vm, coll_id, crate::vm::METHOD_ITERATOR, &[]) {
                            Ok(id) => id as u32,
                            Err(_) => match invoke_native(
                                ctx.vm,
                                &clean_class,
                                crate::vm::METHOD_ITERATOR,
                                "L",
                                None,
                                false,
                                &[coll_id],
                            ) {
                                Ok(opt) => opt.unwrap_or(0) as u32,
                                Err(e) => return Some(Err(e)),
                            },
                        };

                        let iter_class = match ctx.vm.heap.get(iter_id) {
                            Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                            _ => "",
                        };

                        let iter_clean = clean_class_name(&iter_class).to_string();
                        loop {
                            let has_next = match invoke_instance_method(ctx.vm, iter_id, crate::vm::METHOD_HAS_NEXT, &[]) {
                                Ok(v) => v,
                                Err(_) => match invoke_native(
                                    ctx.vm,
                                    &iter_clean,
                                    crate::vm::METHOD_HAS_NEXT,
                                    "Z",
                                    None,
                                    false,
                                    &[iter_id],
                                ) {
                                    Ok(opt) => opt.unwrap_or(0),
                                    Err(e) => return Some(Err(e)),
                                },
                            };

                            if has_next == 0 {
                                break;
                            }

                            let next_val = match invoke_instance_method(ctx.vm, iter_id, crate::vm::METHOD_NEXT, &[]) {
                                Ok(v) => v,
                                Err(_) => match invoke_native(
                                    ctx.vm,
                                    &iter_clean,
                                    crate::vm::METHOD_NEXT,
                                    "L",
                                    None,
                                    false,
                                    &[iter_id],
                                ) {
                                    Ok(opt) => opt.unwrap_or(0),
                                    Err(e) => return Some(Err(e)),
                                },
                            };

                            items_to_add.push(next_val as u32);
                        }
                    }

                    if matches!(ctx.class_name(), "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") {
                        for val in items_to_add {
                            if val == 0 {
                                return Some(Err("java.lang.NullPointerException".to_string()));
                            }

                            ctx.vm.set_add(this_id, val);
                        }
                    } else if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        let mut size = fields.coll_len() as u32;
                        for val in items_to_add {
                            fields.set_elem((size) as usize, val);
                            size += 1;
                        }

                        fields.set_coll_len((size) as usize);
                    }
                }
            }

            Some(Ok(None))
        }

        ("java/util/ArrayDeque", "<init>") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.set_coll_len((0) as usize);
            }

            if ctx.shorty.starts_with("VL") && ctx.args.len() > 1 {
                let coll_id = ctx.arg(1);
                if coll_id != 0 {
                    let mut items_to_add = get_collection_items(ctx.vm, coll_id);
                    if items_to_add.is_empty() && !collection_is_backed(ctx.vm, coll_id) {
                        if let Ok(iter_id) = invoke_instance_method(ctx.vm, coll_id, crate::vm::METHOD_ITERATOR, &[]) {
                            let iter_id = iter_id as u32;
                            loop {
                                match invoke_instance_method(ctx.vm, iter_id, crate::vm::METHOD_HAS_NEXT, &[]) {
                                    Ok(0) => break,
                                    Ok(_) => {}
                                    Err(_) => break,
                                }

                                match invoke_instance_method(ctx.vm, iter_id, crate::vm::METHOD_NEXT, &[]) {
                                    Ok(v) => items_to_add.push(v as u32),
                                    Err(_) => break,
                                }
                            }
                        }
                    }

                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        let mut size = 0;
                        for val in items_to_add {
                            fields.set_elem((size) as usize, val);
                            size += 1;
                        }

                        fields.set_coll_len((size) as usize);
                    }
                }
            }

            Some(Ok(None))
        }

        ("java/util/ArrayDeque", "offer")
        | ("java/util/ArrayDeque", "offerLast")
        | ("java/util/LinkedList", "offer")
        | ("java/util/LinkedList", "offerLast")
        | ("java/util/concurrent/ConcurrentLinkedQueue", "offer") => {
            let this_id = ctx.this();
            let item_id = ctx.arg(1);

            if item_id == 0 && ctx.class_name() != "java/util/LinkedList" {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len() as u32;
                fields.set_elem((size) as usize, item_id);
                fields.set_coll_len((size + 1) as usize);
            }

            Some(Ok(Some(1)))
        }

        ("java/util/ArrayDeque", "offerFirst") | ("java/util/LinkedList", "offerFirst") => {
            let this_id = ctx.this();
            let val_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len() as u32;
                for i in (0..size).rev() {
                    if let Some(&e) = fields.elem_ref((i) as usize) {
                        fields.set_elem((i + 1) as usize, e);
                    }
                }

                fields.set_elem(0, val_id);
                fields.set_coll_len((size + 1) as usize);
            }

            Some(Ok(Some(1)))
        }

        ("java/util/ArrayDeque", "pop")
        | ("java/util/LinkedList", "pop")
        | ("java/util/ArrayDeque", crate::vm::METHOD_REMOVE) | ("java/util/LinkedList", crate::vm::METHOD_REMOVE) if ctx.args.len() <= 1 => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len() as u32;
                if size > 0 {
                    let val = fields.remove_elem(0).unwrap_or(0);
                    for i in 1..size {
                        if let Some(&e) = fields.elem_ref((i) as usize) {
                            fields.set_elem((i - 1) as usize, e);
                        }
                    }

                    fields.remove_elem((size - 1) as usize);
                    fields.set_coll_len((size - 1) as usize);
                    return Some(Ok(Some(val as u64)));
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/ArrayDeque", "element")
        | ("java/util/LinkedList", "element") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.coll_len() as u32 > 0 {
                    return Some(Ok(Some(fields.elem_ref(0).copied().unwrap_or(0) as u64)));
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/List", "addAll")
        | ("java/util/ArrayList", "addAll")
        | ("java/util/Vector", "addAll")
        | ("java/util/Set", "addAll")
        | ("java/util/HashSet", "addAll")
        | ("java/util/EnumSet", "addAll")
        | ("java/util/LinkedHashSet", "addAll")
        | ("java/util/TreeSet", "addAll")
        | ("java/util/concurrent/ConcurrentSkipListSet", "addAll")
        | ("java/util/Collection", "addAll")
        | ("java/util/AbstractCollection", "addAll")
        | ("java/util/AbstractList", "addAll")
        | ("java/util/AbstractSet", "addAll")
        | ("java/util/LinkedList", "addAll")
        | ("java/util/ArrayDeque", "addAll")
        | ("java/util/Deque", "addAll")
        | ("java/util/Queue", "addAll")
        | ("java/util/PriorityQueue", "addAll") => {
            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            let this_id = ctx.this();
            let (insert_idx, coll_id) = if ctx.args.len() >= 3 {
                (Some(ctx.arg(1) as usize), ctx.arg(2))
            } else {
                (None, ctx.arg(1))
            };

            let mut items_to_add = get_collection_items(ctx.vm, coll_id);
            let use_iterator = coll_id != 0 && items_to_add.is_empty() && !collection_is_backed(ctx.vm, coll_id);
            if use_iterator {
                let coll_class = match ctx.vm.heap.get(coll_id) {
                    Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                    _ => "",
                };

                let clean_class = clean_class_name(&coll_class).to_string();
                let iter_id = match invoke_instance_method(ctx.vm, coll_id, crate::vm::METHOD_ITERATOR, &[]) {
                    Ok(id) => id as u32,
                    Err(_) => match invoke_native(
                        ctx.vm,
                        &clean_class,
                        crate::vm::METHOD_ITERATOR,
                        "L",
                        None,
                        false,
                        &[coll_id],
                    ) {
                        Ok(opt) => opt.unwrap_or(0) as u32,
                        Err(e) => return Some(Err(e)),
                    },
                };

                let iter_class = match ctx.vm.heap.get(iter_id) {
                    Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                    _ => "",
                };

                let iter_clean = clean_class_name(&iter_class).to_string();
                loop {
                    let has_next = match invoke_instance_method(ctx.vm, iter_id, crate::vm::METHOD_HAS_NEXT, &[]) {
                        Ok(v) => v,
                        Err(_) => match invoke_native(
                            ctx.vm,
                            &iter_clean,
                            crate::vm::METHOD_HAS_NEXT,
                            "Z",
                            None,
                            false,
                            &[iter_id],
                        ) {
                            Ok(opt) => opt.unwrap_or(0),
                            Err(e) => return Some(Err(e)),
                        },
                    };

                    if has_next == 0 {
                        break;
                    }

                    let next_val = match invoke_instance_method(ctx.vm, iter_id, crate::vm::METHOD_NEXT, &[]) {
                        Ok(v) => v,
                        Err(_) => match invoke_native(
                            ctx.vm,
                            &iter_clean,
                            crate::vm::METHOD_NEXT,
                            "L",
                            None,
                            false,
                            &[iter_id],
                        ) {
                            Ok(opt) => opt.unwrap_or(0),
                            Err(e) => return Some(Err(e)),
                        },
                    };

                    items_to_add.push(next_val as u32);
                }
            }

            let receiver_class = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => clean_class_name(class_name).to_string(),
                _ => String::new(),
            };

            let template_add_all = matches!(ctx.class_name(), "java/util/Collection" | "java/util/AbstractCollection" | "java/util/AbstractSet" | "java/util/Set");
            if insert_idx.is_none() && template_add_all && !receiver_class.starts_with("java/") && !ctx.vm.heap.coll_is_set(this_id) {
                let mut changed = false;
                for item in items_to_add {
                    match invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_ADD, &[item]) {
                        Ok(v) => {
                            if v != 0 {
                                changed = true;
                            }
                        }
                        Err(e) => return Some(Err(e)),
                    }
                }

                return Some(Ok(Some(if changed { 1 } else { 0 })));
            }

            let is_set = ctx.class_name().contains("Set") || ctx.vm.heap.coll_is_set(this_id);
            if is_set {
                let mut changed = false;
                for item in items_to_add {
                    if ctx.vm.set_add(this_id, item) {
                        changed = true;
                    }
                }

                if matches!(ctx.class_name(), "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") && !ctx.vm.heap.coll(this_id).map_or(false, |coll| coll.sorted) {
                    let comp_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                        fields.get(crate::vm::FIELD_COMPARATOR).copied().unwrap_or(0)
                    } else {
                        0
                    };

                    if let Err(e) = sort_list(ctx.vm, this_id, comp_id) {
                        return Some(Err(e));
                    }
                }

                if changed {
                    map_view_sync_rebuild(ctx.vm, this_id);
                }

                return Some(Ok(Some(if changed { 1 } else { 0 })));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len() as u32 as usize;
                let k = items_to_add.len();
                if let Some(idx) = insert_idx {
                    let idx = idx.min(size);
                    for i in (idx..size).rev() {
                        if let Some(&v) = fields.elem_ref((i) as usize) {
                            fields.set_elem((i + k) as usize, v);
                        }
                    }

                    for (i, val) in items_to_add.into_iter().enumerate() {
                        fields.set_elem((idx + i) as usize, val);
                    }

                    fields.set_coll_len(((size + k) as u32) as usize);
                } else {
                    let mut cur = size;
                    for val in items_to_add {
                        fields.set_elem((cur) as usize, val);
                        cur += 1;
                    }

                    fields.set_coll_len((cur as u32) as usize);
                }
            }

            if matches!(ctx.class_name(), "java/util/PriorityQueue" | "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") {
                let comp_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                    fields.get(crate::vm::FIELD_COMPARATOR).copied().unwrap_or(0)
                } else {
                    0
                };

                if let Err(e) = sort_list(ctx.vm, this_id, comp_id) {
                    return Some(Err(e));
                }
            }

            Some(Ok(Some(1)))
        }

        ("java/util/List", crate::vm::METHOD_GET)
        | ("java/util/Vector", crate::vm::METHOD_GET) => {
            let this_id = ctx.this();
            let idx = ctx.arg(1);
            if !collection_is_backed(ctx.vm, this_id) && has_dex_method(ctx.vm, this_id, crate::vm::METHOD_GET) {
                return Some(match invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_GET, &[idx]) {
                    Ok(v) => Ok(Some(v)),
                    Err(e) => Err(e),
                });
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len() as u32;
                if idx >= size {
                    return Some(Err(format!("java.lang.IndexOutOfBoundsException: Index {} out of bounds for length {}", idx, size)));
                }

                let val = fields.elem_ref((idx) as usize).copied().unwrap_or(0);
                return Some(Ok(Some(val as u64)));
            }

            Some(Ok(Some(0)))
        }

        ("java/util/Vector", "elementAt") => {
            let this_id = ctx.this();
            let idx = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len() as u32;
                if idx >= size {
                    return Some(Err(format!("java.lang.ArrayIndexOutOfBoundsException: {} >= {}", idx, size)));
                }
                let val = fields.elem_ref(idx as usize).copied().unwrap_or(0);
                return Some(Ok(Some(val as u64)));
            }
            Some(Ok(Some(0)))
        }

        ("java/util/Vector", "firstElement") | ("java/util/Vector", "lastElement") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len();
                if size == 0 {
                    return Some(Err("java.util.NoSuchElementException".to_string()));
                }
                let idx = if ctx.method == "firstElement" { 0 } else { size - 1 };
                let val = fields.elem_ref(idx).copied().unwrap_or(0);
                return Some(Ok(Some(val as u64)));
            }
            Some(Ok(Some(0)))
        }

        ("java/util/Vector", "addElement") => {
            let this_id = ctx.this();
            let elem = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len();
                fields.set_elem(size, elem);
                fields.set_coll_len(size + 1);
            }
            Some(Ok(None))
        }

        ("java/util/Vector", "insertElementAt") => {
            let this_id = ctx.this();
            let elem = ctx.arg(1);
            let idx = ctx.arg(2) as usize;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len();
                if idx > size {
                    return Some(Err(format!("java.lang.ArrayIndexOutOfBoundsException: {} > {}", idx, size)));
                }
                for i in (idx..size).rev() {
                    let val = fields.elem_ref(i).copied().unwrap_or(0);
                    fields.set_elem(i + 1, val);
                }
                fields.set_elem(idx, elem);
                fields.set_coll_len(size + 1);
            }
            Some(Ok(None))
        }

        ("java/util/Vector", "removeElementAt") => {
            let this_id = ctx.this();
            let idx = ctx.arg(1) as usize;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len();
                if idx >= size {
                    return Some(Err(format!("java.lang.ArrayIndexOutOfBoundsException: {} >= {}", idx, size)));
                }
                for i in idx..size - 1 {
                    let val = fields.elem_ref(i + 1).copied().unwrap_or(0);
                    fields.set_elem(i, val);
                }
                fields.set_coll_len(size - 1);
            }
            Some(Ok(None))
        }

        ("java/util/Vector", "setElementAt") => {
            let this_id = ctx.this();
            let elem = ctx.arg(1);
            let idx = ctx.arg(2);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len() as u32;
                if idx >= size {
                    return Some(Err(format!("java.lang.ArrayIndexOutOfBoundsException: {} >= {}", idx, size)));
                }
                fields.set_elem(idx as usize, elem);
            }
            Some(Ok(None))
        }

        ("java/util/Vector", "removeElement") => {
            let this_id = ctx.this();
            let elem = ctx.arg(1);
            let mut removed = false;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len();
                for idx in 0..size {
                    if fields.elem_ref(idx).copied().unwrap_or(0) == elem {
                        for i in idx..size - 1 {
                            let val = fields.elem_ref(i + 1).copied().unwrap_or(0);
                            fields.set_elem(i, val);
                        }
                        fields.set_coll_len(size - 1);
                        removed = true;
                        break;
                    }
                }
            }
            Some(Ok(Some(if removed { 1 } else { 0 })))
        }

        ("java/util/Stack", "push") => {
            let this_id = ctx.this();
            let elem = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len();
                fields.set_elem(size, elem);
                fields.set_coll_len(size + 1);
            }
            Some(Ok(Some(elem as u64)))
        }

        ("java/util/Stack", "pop") | ("java/util/Stack", "peek") => {
            let this_id = ctx.this();
            let is_pop = ctx.method == "pop";
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len();
                if size == 0 {
                    return Some(Err("java.util.EmptyStackException".to_string()));
                }
                let val = fields.elem_ref(size - 1).copied().unwrap_or(0);
                if is_pop {
                    fields.set_coll_len(size - 1);
                }
                return Some(Ok(Some(val as u64)));
            }
            Some(Ok(Some(0)))
        }

        ("java/util/Stack", "empty") => {
            let this_id = ctx.this();
            let empty = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.coll_len() == 0,
                _ => true,
            };
            Some(Ok(Some(if empty { 1 } else { 0 })))
        }

        ("java/util/Stack", "search") => {
            let this_id = ctx.this();
            let elem = ctx.arg(1);
            let mut result = -1i32;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len();
                for idx in (0..size).rev() {
                    if fields.elem_ref(idx).copied().unwrap_or(0) == elem {
                        result = (size - idx) as i32;
                        break;
                    }
                }
            }
            Some(Ok(Some(result as u32 as u64)))
        }

        ("java/util/List", "set")
        | ("java/util/ArrayList", "set")
        | ("java/util/Vector", "set")
        | ("java/util/LinkedList", "set")
        | ("java/util/AbstractList", "set") => {
            let this_id = ctx.this();
            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            let idx = ctx.arg(1);
            let elem = ctx.arg(2);
            let size = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.coll_len() as u32,
                _ => 0,
            };

            if idx >= size {
                return Some(Err(format!("java.lang.IndexOutOfBoundsException: Index {} out of bounds for length {}", idx, size)));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let old_val = fields.elem_ref(idx as usize).copied().unwrap_or(0);
                fields.set_elem(idx as usize, elem);
                return Some(ctx.ok_val(old_val as u64));
            }

            Some(ctx.ok_val(0))
        }

        ("java/util/List", "subList")
        | ("java/util/ArrayList", "subList")
        | ("java/util/Vector", "subList")
        | ("java/util/LinkedList", "subList")
        | ("java/util/AbstractList", "subList") => {
            let this_id = ctx.this();
            let from = ctx.arg(1) as usize;
            let to = ctx.arg(2) as usize;
            let mut sub_fields = crate::vm::InstanceFields::default();
            let mut sub_len = 0u32;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len() as u32 as usize;
                let actual_from = from.min(size);
                let actual_to = to.min(size);

                if actual_from < actual_to {
                    for i in actual_from..actual_to {
                        if let Some(&val) = fields.elem_ref((i) as usize) {
                            sub_fields.set_elem((sub_len) as usize, val);
                            sub_len += 1;
                        }
                    }
                }
            }

            sub_fields.set_coll_len((sub_len) as usize);
            if is_unmodifiable(ctx.vm, ctx.raw_this()) {
                sub_fields.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);
            }

            let sub_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields: sub_fields,
            });

            Some(ctx.ok_val(sub_id as u64))
        }

        ("java/util/List", "contains")
        | ("java/util/ArrayList", "contains")
        | ("java/util/Vector", "contains")
        | ("java/util/Set", "contains")
        | ("java/util/EnumSet", "contains")
        | ("java/util/concurrent/ConcurrentSkipListSet", "contains")
        | ("java/util/Collection", "contains")
        | ("java/util/AbstractCollection", "contains")
        | ("java/util/AbstractList", "contains")
        | ("java/util/AbstractSet", "contains")
        | ("java/util/ArrayDeque", "contains")
        | ("java/util/LinkedList", "contains")
        | ("java/util/PriorityQueue", "contains") => {
            let this_id = ctx.this();
            let target_id = ctx.arg(1);
            if ctx.class_name().contains("Set") || ctx.vm.heap.coll_is_set(this_id) {
                let contains = ctx.vm.set_contains(this_id, target_id);
                return Some(Ok(Some(if contains { 1 } else { 0 })));
            }

            if let Some(found) = list_search(ctx.vm, this_id, target_id, false) {
                return Some(Ok(Some(if found >= 0 { 1 } else { 0 })));
            } else {
                let items = get_collection_items(ctx.vm, this_id);
                if items.into_iter().any(|val| collection_contains_value(ctx.vm, target_id, val)) {
                    return Some(Ok(Some(1)));
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/Set", "containsAll")
        | ("java/util/HashSet", "containsAll")
        | ("java/util/EnumSet", "containsAll")
        | ("java/util/LinkedHashSet", "containsAll")
        | ("java/util/TreeSet", "containsAll")
        | ("java/util/concurrent/ConcurrentSkipListSet", "containsAll")
        | ("java/util/Collection", "containsAll")
        | ("java/util/AbstractCollection", "containsAll")
        | ("java/util/AbstractList", "containsAll")
        | ("java/util/AbstractSet", "containsAll")
        | ("java/util/List", "containsAll")
        | ("java/util/ArrayList", "containsAll")
        | ("java/util/Vector", "containsAll")
        | ("java/util/LinkedList", "containsAll")
        | ("java/util/ArrayDeque", "containsAll")
        | ("java/util/Deque", "containsAll")
        | ("java/util/Queue", "containsAll")
        | ("java/util/PriorityQueue", "containsAll") => {
            let this_id = ctx.this();
            let coll_id = ctx.arg(1);
            let other_items = get_collection_items(ctx.vm, coll_id);
            let all_contained = other_items.into_iter().all(|item| {
                match invoke_instance_method(ctx.vm, this_id, "contains", &[item]) {
                    Ok(v) => v != 0,
                    Err(_) => false,
                }
            });

            Some(Ok(Some(if all_contained { 1 } else { 0 })))
        }

        ("java/util/List", "indexOf")
        | ("java/util/ArrayList", "indexOf")
        | ("java/util/Vector", "indexOf")
        | ("java/util/Stack", "indexOf")
        | ("java/util/LinkedList", "indexOf")
        | ("java/util/AbstractList", "indexOf") => {
            let this_id = ctx.this();
            let target_id = ctx.arg(1);
            if let Some(found) = list_search(ctx.vm, this_id, target_id, false) {
                return Some(Ok(Some(found as u32 as u64)));
            }

            let items = get_collection_items(ctx.vm, this_id);
            let mut found = -1i32;
            for (i, val) in items.into_iter().enumerate() {
                if collection_contains_value(ctx.vm, target_id, val) {
                    found = i as i32;
                    break;
                }
            }

            Some(Ok(Some(found as u32 as u64)))
        }

        ("java/util/List", "lastIndexOf")
        | ("java/util/ArrayList", "lastIndexOf")
        | ("java/util/Vector", "lastIndexOf")
        | ("java/util/Stack", "lastIndexOf")
        | ("java/util/LinkedList", "lastIndexOf")
        | ("java/util/AbstractList", "lastIndexOf") => {
            let this_id = ctx.this();
            let target_id = ctx.arg(1);
            if let Some(found) = list_search(ctx.vm, this_id, target_id, true) {
                return Some(Ok(Some(found as u32 as u64)));
            }

            let items = get_collection_items(ctx.vm, this_id);
            let mut found = -1i32;
            for (i, val) in items.into_iter().enumerate().rev() {
                if collection_contains_value(ctx.vm, target_id, val) {
                    found = i as i32;
                    break;
                }
            }

            Some(Ok(Some(found as u32 as u64)))
        }

        ("java/util/Map", crate::vm::METHOD_EQUALS)
        | ("java/util/HashMap", crate::vm::METHOD_EQUALS)
        | ("java/util/LinkedHashMap", crate::vm::METHOD_EQUALS)
        | ("java/util/TreeMap", crate::vm::METHOD_EQUALS)
        | ("java/util/concurrent/ConcurrentSkipListMap", crate::vm::METHOD_EQUALS)
        | ("java/util/EnumMap", crate::vm::METHOD_EQUALS)
        | ("java/util/IdentityHashMap", crate::vm::METHOD_EQUALS)
        | ("java/util/WeakHashMap", crate::vm::METHOD_EQUALS)
        | ("java/util/Hashtable", crate::vm::METHOD_EQUALS)
        | ("java/util/Properties", crate::vm::METHOD_EQUALS)
        | ("java/util/AbstractMap", crate::vm::METHOD_EQUALS)
        | ("java/util/concurrent/ConcurrentHashMap", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if this_id == other_id {
                return Some(Ok(Some(1)));
            }

            if other_id == 0 {
                return Some(Ok(Some(0)));
            }

            ctx.vm.ensure_map(this_id);
            let other_resolved = resolve_view(ctx.vm, other_id);
            ctx.vm.ensure_map(other_resolved);
            let equal = match coll_equals(&ctx.vm.heap, this_id, other_resolved) {
                Some(equal) => equal,
                None => {
                    let entries1 = match source_map_entries(ctx.vm, this_id) {
                        Ok(entries) => entries,
                        Err(e) => return Some(Err(e)),
                    };

                    let entries2 = match source_map_entries(ctx.vm, other_id) {
                        Ok(entries) => entries,
                        Err(e) => return Some(Err(e)),
                    };

                    entries1.len() == entries2.len() && entries1.iter().all(|&(k1, v1)| entries2.iter().any(|&(k2, v2)| objects_equal(ctx.vm, k1, k2) && objects_equal(ctx.vm, v1, v2)))
                }
            };

            Some(Ok(Some(if equal { 1 } else { 0 })))
        }

        ("java/util/List", crate::vm::METHOD_HASH_CODE)
        | ("java/util/ArrayList", crate::vm::METHOD_HASH_CODE)
        | ("java/util/Vector", crate::vm::METHOD_HASH_CODE)
        | ("java/util/LinkedList", crate::vm::METHOD_HASH_CODE)
        | ("java/util/AbstractList", crate::vm::METHOD_HASH_CODE)
        | ("java/util/Set", crate::vm::METHOD_HASH_CODE)
        | ("java/util/HashSet", crate::vm::METHOD_HASH_CODE)
        | ("java/util/EnumSet", crate::vm::METHOD_HASH_CODE)
        | ("java/util/LinkedHashSet", crate::vm::METHOD_HASH_CODE)
        | ("java/util/TreeSet", crate::vm::METHOD_HASH_CODE)
        | ("java/util/concurrent/ConcurrentSkipListSet", crate::vm::METHOD_HASH_CODE)
        | ("java/util/AbstractSet", crate::vm::METHOD_HASH_CODE)
        | ("java/util/Map", crate::vm::METHOD_HASH_CODE)
        | ("java/util/HashMap", crate::vm::METHOD_HASH_CODE)
        | ("java/util/LinkedHashMap", crate::vm::METHOD_HASH_CODE)
        | ("java/util/TreeMap", crate::vm::METHOD_HASH_CODE)
        | ("java/util/concurrent/ConcurrentSkipListMap", crate::vm::METHOD_HASH_CODE)
        | ("java/util/EnumMap", crate::vm::METHOD_HASH_CODE)
        | ("java/util/IdentityHashMap", crate::vm::METHOD_HASH_CODE)
        | ("java/util/WeakHashMap", crate::vm::METHOD_HASH_CODE)
        | ("java/util/Hashtable", crate::vm::METHOD_HASH_CODE)
        | ("java/util/Properties", crate::vm::METHOD_HASH_CODE)
        | ("java/util/AbstractMap", crate::vm::METHOD_HASH_CODE)
        | ("java/util/concurrent/ConcurrentHashMap", crate::vm::METHOD_HASH_CODE) => {
            let this_id = ctx.this();
            if ctx.class_name().contains("Map") || ctx.class_name().contains("Hashtable") || ctx.class_name().contains("Properties") {
                ctx.vm.ensure_map(this_id);
            } else if ctx.class_name().contains("Set") {
                ctx.vm.ensure_set(this_id);
            }

            let hash = match coll_hash(&ctx.vm.heap, this_id) {
                Some(hash) => hash,
                None if ctx.class_name().contains("Map") || ctx.class_name().contains("Hashtable") || ctx.class_name().contains("Properties") => {
                    let entries = match source_map_entries(ctx.vm, ctx.raw_this()) {
                        Ok(entries) => entries,
                        Err(e) => return Some(Err(e)),
                    };

                    entries.iter().fold(0i32, |h, &(k, v)| h.wrapping_add((crate::native::common::object_hash(ctx.vm, k) ^ crate::native::common::object_hash(ctx.vm, v)) as i32)) as u32
                }
                None if ctx.class_name().contains("Set") => {
                    get_collection_items(ctx.vm, ctx.raw_this()).iter().fold(0i32, |h, &e| h.wrapping_add(crate::native::common::object_hash(ctx.vm, e) as i32)) as u32
                }
                None => {
                    get_collection_items(ctx.vm, ctx.raw_this()).iter().fold(1i32, |h, &e| h.wrapping_mul(31).wrapping_add(crate::native::common::object_hash(ctx.vm, e) as i32)) as u32
                }
            };

            Some(Ok(Some(hash as u64)))
        }

        ("java/util/List", crate::vm::METHOD_EQUALS)
        | ("java/util/ArrayList", crate::vm::METHOD_EQUALS)
        | ("java/util/Vector", crate::vm::METHOD_EQUALS)
        | ("java/util/LinkedList", crate::vm::METHOD_EQUALS)
        | ("java/util/AbstractList", crate::vm::METHOD_EQUALS)
        | ("java/util/Collection", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if this_id == other_id {
                return Some(Ok(Some(1)));
            }

            if other_id == 0 {
                return Some(Ok(Some(0)));
            }

            if !matches!(ctx.vm.heap.get(other_id), Some(DalvikObject::Instance { .. })) {
                return Some(Ok(Some(0)));
            }

            let elems1 = get_collection_items(ctx.vm, ctx.raw_this());
            let elems2 = get_collection_items(ctx.vm, other_id);
            if elems1.len() != elems2.len() {
                return Some(Ok(Some(0)));
            }

            for (&v1, &v2) in elems1.iter().zip(elems2.iter()) {
                if !objects_equal(ctx.vm, v1, v2) {
                    return Some(Ok(Some(0)));
                }
            }

            Some(Ok(Some(1)))
        }

        ("java/util/Set", crate::vm::METHOD_EQUALS)
        | ("java/util/HashSet", crate::vm::METHOD_EQUALS)
        | ("java/util/EnumSet", crate::vm::METHOD_EQUALS)
        | ("java/util/LinkedHashSet", crate::vm::METHOD_EQUALS)
        | ("java/util/TreeSet", crate::vm::METHOD_EQUALS)
        | ("java/util/concurrent/ConcurrentSkipListSet", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if this_id == other_id {
                return Some(Ok(Some(1)));
            }

            if other_id == 0 {
                return Some(Ok(Some(0)));
            }

            if !matches!(ctx.vm.heap.get(other_id), Some(DalvikObject::Instance { .. })) {
                return Some(Ok(Some(0)));
            }

            ctx.vm.ensure_set(this_id);
            ctx.vm.ensure_set(other_id);
            if let Some(equal) = coll_equals(&ctx.vm.heap, this_id, other_id) {
                return Some(Ok(Some(if equal { 1 } else { 0 })));
            }

            let elems1 = get_collection_items(ctx.vm, ctx.raw_this());
            let elems2 = get_collection_items(ctx.vm, other_id);
            if elems1.len() != elems2.len() {
                return Some(Ok(Some(0)));
            }

            let mut used = vec![false; elems2.len()];
            for &v1 in &elems1 {
                let mut found = false;
                for (j, &v2) in elems2.iter().enumerate() {
                    if !used[j] && objects_equal(ctx.vm, v1, v2) {
                        used[j] = true;
                        found = true;
                        break;
                    }
                }

                if !found {
                    return Some(Ok(Some(0)));
                }
            }

            Some(Ok(Some(1)))
        }

        ("java/util/List", crate::vm::METHOD_SIZE)
        | ("java/util/Vector", crate::vm::METHOD_SIZE)
        | ("java/util/Set", crate::vm::METHOD_SIZE)
        | ("java/util/Collection", crate::vm::METHOD_SIZE)
        | ("java/util/AbstractCollection", crate::vm::METHOD_SIZE)
        | ("java/util/AbstractList", crate::vm::METHOD_SIZE)
        | ("java/util/AbstractSet", crate::vm::METHOD_SIZE)
        | ("java/util/AbstractQueue", crate::vm::METHOD_SIZE)
        | ("java/util/AbstractSequentialList", crate::vm::METHOD_SIZE)
        | ("java/util/PriorityQueue", crate::vm::METHOD_SIZE)
        | ("java/util/concurrent/ConcurrentLinkedQueue", crate::vm::METHOD_SIZE) => {
            let this_id = ctx.this();
            if ctx.class_name().contains("Set") || ctx.vm.heap.coll_is_set(this_id) {
                return Some(Ok(Some(ctx.vm.set_size(this_id) as u64)));
            }

            if let Some(DalvikObject::Instance { class_name, fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.coll.is_some() {
                    return Some(Ok(Some(fields.coll_len() as u64)));
                }

                if !class_name.starts_with("Ljava/util/") && has_dex_method(ctx.vm, this_id, crate::vm::METHOD_SIZE) {
                    if let Ok(size) = invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_SIZE, &[]) {
                        return Some(Ok(Some(size)));
                    }
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/Set", crate::vm::METHOD_REMOVE)
        | ("java/util/EnumSet", crate::vm::METHOD_REMOVE)
        | ("java/util/concurrent/ConcurrentSkipListSet", crate::vm::METHOD_REMOVE)
        | ("java/util/Collection", crate::vm::METHOD_REMOVE)
        | ("java/util/AbstractCollection", crate::vm::METHOD_REMOVE)
        | ("java/util/AbstractList", crate::vm::METHOD_REMOVE)
        | ("java/util/AbstractSet", crate::vm::METHOD_REMOVE)
        | ("java/util/List", crate::vm::METHOD_REMOVE)
        | ("java/util/ArrayList", crate::vm::METHOD_REMOVE)
        | ("java/util/Vector", crate::vm::METHOD_REMOVE)
        | ("java/util/LinkedList", crate::vm::METHOD_REMOVE)
        | ("java/util/ArrayDeque", crate::vm::METHOD_REMOVE)
        | ("java/util/Deque", crate::vm::METHOD_REMOVE)
        | ("java/util/Queue", crate::vm::METHOD_REMOVE)
        | ("java/util/PriorityQueue", crate::vm::METHOD_REMOVE) => {
            let this_id = ctx.this();
            let arg1 = ctx.arg(1);
            let is_index = ctx.sig.map(|s| s.contains("(I)L")).unwrap_or(false);

            if !is_index && is_empty_collection(ctx.vm, ctx.raw_this()) {
                return Some(Ok(Some(0)));
            }

            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            if !is_index && (ctx.class_name().contains("Set") || ctx.vm.heap.coll_is_set(this_id)) {
                let removed = ctx.vm.set_remove(this_id, arg1);
                if removed {
                    keyset_sync_remove(ctx.vm, this_id, arg1);
                    map_view_sync_rebuild(ctx.vm, this_id);
                }

                return Some(Ok(Some(if removed { 1 } else { 0 })));
            }

            let mut remove_idx = None;
            let mut elems = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len() as u32 as usize;
                if is_index {
                    let idx = arg1 as usize;
                    if idx >= size {
                        return Some(Err(format!("java.lang.IndexOutOfBoundsException: Index {} out of bounds for length {}", idx, size)));
                    }

                    remove_idx = Some(idx);
                } else {
                    for i in 0..size {
                        elems.push(fields.elem_ref((i) as usize).copied().unwrap_or(0));
                    }
                }
            }

            if !is_index {
                for (i, val) in elems.into_iter().enumerate() {
                    if collection_contains_value(ctx.vm, arg1, val) {
                        remove_idx = Some(i);
                        break;
                    }
                }
            }

            if let Some(idx) = remove_idx {
                let removed = match ctx.vm.heap.get_mut(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let size = fields.coll_len() as u32 as usize;
                        let removed = fields.elem_ref((idx) as usize).copied().unwrap_or(0);
                        for j in idx..size.saturating_sub(1) {
                            let next = fields.elem_ref((j + 1) as usize).copied().unwrap_or(0);
                            fields.set_elem((j) as usize, next);
                        }

                        fields.remove_elem((size - 1) as usize);
                        fields.set_coll_len((size.saturating_sub(1) as u32) as usize);
                        Some(removed)
                    }
                    _ => None,
                };

                if let Some(removed) = removed {
                    map_view_sync_rebuild(ctx.vm, this_id);
                    if is_index {
                        return Some(Ok(Some(removed as u64)));
                    } else {
                        return Some(Ok(Some(1)));
                    }
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/Set", "removeAll")
        | ("java/util/HashSet", "removeAll")
        | ("java/util/EnumSet", "removeAll")
        | ("java/util/LinkedHashSet", "removeAll")
        | ("java/util/TreeSet", "removeAll")
        | ("java/util/concurrent/ConcurrentSkipListSet", "removeAll")
        | ("java/util/Collection", "removeAll")
        | ("java/util/AbstractCollection", "removeAll")
        | ("java/util/AbstractList", "removeAll")
        | ("java/util/AbstractSet", "removeAll")
        | ("java/util/List", "removeAll")
        | ("java/util/ArrayList", "removeAll")
        | ("java/util/Vector", "removeAll")
        | ("java/util/LinkedList", "removeAll")
        | ("java/util/ArrayDeque", "removeAll")
        | ("java/util/Deque", "removeAll")
        | ("java/util/Queue", "removeAll")
        | ("java/util/PriorityQueue", "removeAll")
        | ("java/util/Set", "retainAll")
        | ("java/util/HashSet", "retainAll")
        | ("java/util/EnumSet", "retainAll")
        | ("java/util/LinkedHashSet", "retainAll")
        | ("java/util/TreeSet", "retainAll")
        | ("java/util/concurrent/ConcurrentSkipListSet", "retainAll")
        | ("java/util/Collection", "retainAll")
        | ("java/util/AbstractCollection", "retainAll")
        | ("java/util/AbstractList", "retainAll")
        | ("java/util/AbstractSet", "retainAll")
        | ("java/util/List", "retainAll")
        | ("java/util/ArrayList", "retainAll")
        | ("java/util/Vector", "retainAll")
        | ("java/util/LinkedList", "retainAll")
        | ("java/util/ArrayDeque", "retainAll")
        | ("java/util/Deque", "retainAll")
        | ("java/util/Queue", "retainAll")
        | ("java/util/PriorityQueue", "retainAll") => {
            if !is_empty_collection(ctx.vm, ctx.raw_this()) {
                if let Some(e) = check_modifiable(ctx) {
                    return Some(Err(e));
                }
            }

            let this_id = ctx.this();
            let coll_id = ctx.arg(1);
            let mut items_to_remove = Vec::new();

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(coll_id) {
                if fields.coll.is_some() {
                    let size = fields.coll_len() as u32;
                    for i in 0..size {
                        if let Some(&val) = fields.elem_ref((i) as usize) {
                            items_to_remove.push(val);
                        }
                    }
                }
            } else if let Some(DalvikObject::Array {
                data: ArrayData::Object(obj_ids),
                ..
            }) = ctx.vm.heap.get(coll_id) {
                items_to_remove.extend(obj_ids.iter().copied());
            }

            let mut listed_by_hash: crate::hash::InternalMap<u32, Vec<u32>> = crate::hash::InternalMap::default();
            for &item in &items_to_remove {
                listed_by_hash.entry(object_hash(ctx.vm, item)).or_default().push(item);
            }

            let mut kept = Vec::new();
            let mut changed = false;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len() as u32;
                for i in 0..size {
                    if let Some(&val) = fields.elem_ref((i) as usize) {
                        let listed = listed_by_hash.get(&object_hash(ctx.vm, val)).map_or(false, |items| items.iter().any(|&item| val == item || objects_equal(ctx.vm, val, item)));
                        let remove = if ctx.method == "retainAll" { !listed } else { listed };
                        if remove {
                            changed = true;
                        } else {
                            kept.push(val);
                        }
                    }
                }
            }

            if changed {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    let old_size = fields.coll_len() as u32 as usize;
                    for (i, &val) in kept.iter().enumerate() {
                        fields.set_elem((i) as usize, val);
                    }

                    for i in kept.len()..old_size {
                        fields.remove_elem((i) as usize);
                    }

                    fields.set_coll_len((kept.len() as u32) as usize);
                }
            }

            if changed {
                map_view_sync_rebuild(ctx.vm, this_id);
            }

            Some(Ok(Some(if changed { 1 } else { 0 })))
        }

        ("java/util/Set", "removeIf")
        | ("java/util/HashSet", "removeIf")
        | ("java/util/EnumSet", "removeIf")
        | ("java/util/LinkedHashSet", "removeIf")
        | ("java/util/TreeSet", "removeIf")
        | ("java/util/concurrent/ConcurrentSkipListSet", "removeIf")
        | ("java/util/Collection", "removeIf")
        | ("java/util/AbstractCollection", "removeIf")
        | ("java/util/AbstractList", "removeIf")
        | ("java/util/AbstractSet", "removeIf")
        | ("java/util/List", "removeIf")
        | ("java/util/ArrayList", "removeIf")
        | ("java/util/Vector", "removeIf")
        | ("java/util/LinkedList", "removeIf")
        | ("java/util/ArrayDeque", "removeIf")
        | ("java/util/Deque", "removeIf")
        | ("java/util/Queue", "removeIf")
        | ("java/util/PriorityQueue", "removeIf") => {
            if !is_empty_collection(ctx.vm, ctx.raw_this()) {
                if let Some(e) = check_modifiable(ctx) {
                    return Some(Err(e));
                }
            }

            let this_id = ctx.this();
            let pred_id = ctx.arg(1);
            let mut cur_items = Vec::new();

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len() as u32;
                for i in 0..size {
                    if let Some(&val) = fields.elem_ref((i) as usize) {
                        cur_items.push(val);
                    }
                }
            }

            let mut kept = Vec::new();
            let mut changed = false;
            for val in cur_items {
                let matches = if pred_id != 0 {
                    let pred_class = match ctx.vm.heap.get(pred_id) {
                        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                        _ => "",
                    };

                    let clean_class = clean_class_name(&pred_class).to_string();
                    match invoke_instance_method(ctx.vm, pred_id, "test", &[val]) {
                        Ok(res) => res != 0,
                        Err(_) => match invoke_native(
                            ctx.vm,
                            &clean_class,
                            "test",
                            "ZL",
                            None,
                            false,
                            &[pred_id, val],
                        ) {
                            Ok(Some(res)) => res != 0,
                            _ => false,
                        },
                    }
                } else {
                    false
                };

                if matches {
                    changed = true;
                } else {
                    kept.push(val);
                }
            }

            if changed {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    let old_size = fields.coll_len() as u32 as usize;
                    for (i, &val) in kept.iter().enumerate() {
                        fields.set_elem((i) as usize, val);
                    }

                    for i in kept.len()..old_size {
                        fields.remove_elem((i) as usize);
                    }

                    fields.set_coll_len((kept.len() as u32) as usize);
                }
            }

            if changed {
                map_view_sync_rebuild(ctx.vm, this_id);
            }

            Some(Ok(Some(if changed { 1 } else { 0 })))
        }

        ("java/util/List", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/Vector", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/Set", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/Collection", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/AbstractCollection", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/AbstractList", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/AbstractSet", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/AbstractQueue", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/AbstractSequentialList", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/PriorityQueue", crate::vm::METHOD_IS_EMPTY)
        | ("java/util/concurrent/ConcurrentLinkedQueue", crate::vm::METHOD_IS_EMPTY) => {
            let this_id = ctx.this();
            if ctx.class_name().contains("Set") || ctx.vm.heap.coll_is_set(this_id) {
                return Some(Ok(Some(if ctx.vm.set_size(this_id) == 0 { 1 } else { 0 })));
            }

            if let Some(DalvikObject::Instance { class_name, fields, .. }) = ctx.vm.heap.get(this_id) {
                if fields.coll.is_some() {
                    return Some(Ok(Some(if fields.coll_len() == 0 { 1 } else { 0 })));
                }

                if !class_name.starts_with("Ljava/util/") && has_dex_method(ctx.vm, this_id, crate::vm::METHOD_SIZE) {
                    if let Ok(size) = invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_SIZE, &[]) {
                        return Some(Ok(Some(if size == 0 { 1 } else { 0 })));
                    }
                }
            }

            Some(Ok(Some(1)))
        }

        ("java/util/List", crate::vm::METHOD_CLEAR)
        | ("java/util/Vector", crate::vm::METHOD_CLEAR)
        | ("java/util/Set", crate::vm::METHOD_CLEAR)
        | ("java/util/HashSet", crate::vm::METHOD_CLEAR)
        | ("java/util/EnumSet", crate::vm::METHOD_CLEAR)
        | ("java/util/LinkedHashSet", crate::vm::METHOD_CLEAR)
        | ("java/util/TreeSet", crate::vm::METHOD_CLEAR)
        | ("java/util/concurrent/ConcurrentSkipListSet", crate::vm::METHOD_CLEAR)
        | ("java/util/Collection", crate::vm::METHOD_CLEAR)
        | ("java/util/AbstractCollection", crate::vm::METHOD_CLEAR)
        | ("java/util/AbstractList", crate::vm::METHOD_CLEAR)
        | ("java/util/AbstractSet", crate::vm::METHOD_CLEAR)
        | ("java/util/PriorityQueue", crate::vm::METHOD_CLEAR) => {
            let this_id = ctx.this();
            if is_empty_collection(ctx.vm, ctx.raw_this()) {
                return Some(Ok(None));
            }

            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            if ctx.class_name().contains("Set") || ctx.vm.heap.coll_is_set(this_id) {
                ctx.vm.set_clear(this_id);
                map_view_sync_rebuild(ctx.vm, this_id);
                return Some(Ok(None));
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.clear();
            }

            Some(Ok(None))
        }

        ("java/util/List", "toArray")
        | ("java/util/ArrayList", "toArray")
        | ("java/util/Collection", "toArray")
        | ("java/util/Set", "toArray")
        | ("java/util/HashSet", "toArray")
        | ("java/util/EnumSet", "toArray")
        | ("java/util/TreeSet", "toArray")
        | ("java/util/concurrent/ConcurrentSkipListSet", "toArray")
        | ("java/util/LinkedHashSet", "toArray")
        | ("java/util/AbstractCollection", "toArray")
        | ("java/util/AbstractList", "toArray")
        | ("java/util/AbstractSet", "toArray")
        | ("java/util/ArrayDeque", "toArray")
        | ("java/util/LinkedList", "toArray") => {
            let this_id = ctx.this();
            let items = get_collection_items(ctx.vm, this_id);
            if ctx.args.len() > 1 && ctx.arg(1) != 0 {
                let arr_id = ctx.arg(1);
                let (arr_len, elem_type) = match ctx.vm.heap.get(arr_id) {
                    Some(DalvikObject::Array {
                        data: ArrayData::Object(obj_ids),
                        element_type,
                    }) => (obj_ids.len(), *element_type),
                    _ => (0, crate::vm::intern_class_name("Ljava/lang/Object;")),
                };

                if arr_len < items.len() {
                    let new_id = ctx.vm.heap.alloc(DalvikObject::Array {
                        element_type: elem_type,
                        data: ArrayData::Object(items),
                    });

                    Some(Ok(Some(new_id as u64)))
                } else {
                    for (i, &val) in items.iter().enumerate() {
                        if let Some(DalvikObject::Array {
                            data: ArrayData::Object(obj_ids),
                            ..
                        }) = ctx.vm.heap.get_mut(arr_id)
                        {
                            obj_ids[i] = val;
                        }
                    }

                    if items.len() < arr_len {
                        if let Some(DalvikObject::Array {
                            data: ArrayData::Object(obj_ids),
                            ..
                        }) = ctx.vm.heap.get_mut(arr_id)
                        {
                            obj_ids[items.len()] = 0;
                        }
                    }

                    Some(Ok(Some(arr_id as u64)))
                }
            } else {
                let arr_id = ctx.vm.heap.alloc(DalvikObject::Array {
                    element_type: crate::vm::intern_class_name("Ljava/lang/Object;"),
                    data: ArrayData::Object(items),
                });

                Some(Ok(Some(arr_id as u64)))
            }
        }

        ("java/util/List", crate::vm::METHOD_ITERATOR)
        | ("java/util/List", "listIterator")
        | ("java/util/Vector", "listIterator")
        | ("java/util/Stack", "listIterator")
        | ("java/util/Set", crate::vm::METHOD_ITERATOR)
        | ("java/util/EnumSet", crate::vm::METHOD_ITERATOR)
        | ("java/util/concurrent/ConcurrentSkipListSet", crate::vm::METHOD_ITERATOR)
        | ("java/util/Collection", crate::vm::METHOD_ITERATOR)
        | ("java/util/AbstractCollection", crate::vm::METHOD_ITERATOR)
        | ("java/util/AbstractList", crate::vm::METHOD_ITERATOR)
        | ("java/util/AbstractSet", crate::vm::METHOD_ITERATOR)
        | ("java/util/ArrayDeque", crate::vm::METHOD_ITERATOR)
        | ("java/util/Deque", crate::vm::METHOD_ITERATOR)
        | ("java/util/Queue", crate::vm::METHOD_ITERATOR)
        | ("java/util/concurrent/ConcurrentLinkedQueue", crate::vm::METHOD_ITERATOR) => {
            let this_id = ctx.this();
            let start_cursor = if ctx.args.len() > 1 { ctx.arg(1) } else { 0 };
            if !collection_is_backed(ctx.vm, this_id) && !has_dex_method(ctx.vm, this_id, crate::vm::METHOD_ITERATOR) {
                let size = match invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_SIZE, &[]) {
                    Ok(v) => v as u32,
                    Err(e) => return Some(Err(e)),
                };

                let mut snap_fields = crate::vm::InstanceFields::default();
                snap_fields.set_coll_len((size) as usize);
                for i in 0..size {
                    match invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_GET, &[i]) {
                        Ok(v) => {
                            snap_fields.set_elem((i) as usize, v as u32);
                        }
                        Err(e) => return Some(Err(e)),
                    }
                }

                let snap_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                    fields: snap_fields,
                });

                let id = ctx.vm.heap.alloc_with_class_id(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/Iterator;"),
                    fields: crate::vm::InstanceFields::iterator(snap_id, start_cursor, 0, is_unmodifiable(ctx.vm, ctx.raw_this())),
                }, crate::vm::iterator_class_id());
                return Some(Ok(Some(id as u64)));
            }

            if !collection_is_backed(ctx.vm, this_id) {
                let delegate = match invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_ITERATOR, &[]) {
                    Ok(v) => v as u32,
                    Err(e) => return Some(Err(e)),
                };

                for _ in 0..start_cursor {
                    if let Err(e) = invoke_instance_method(ctx.vm, delegate, crate::vm::METHOD_NEXT, &[]) {
                        return Some(Err(e));
                    }
                }

                let id = ctx.vm.heap.alloc_with_class_id(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/Iterator;"),
                    fields: crate::vm::InstanceFields::iterator(0, start_cursor, delegate, is_unmodifiable(ctx.vm, ctx.raw_this())),
                }, crate::vm::iterator_class_id());
                return Some(Ok(Some(id as u64)));
            }

            let id = ctx.vm.heap.alloc_with_class_id(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Iterator;"),
                fields: crate::vm::InstanceFields::iterator(this_id, start_cursor, 0, is_unmodifiable(ctx.vm, ctx.raw_this())),
            }, crate::vm::iterator_class_id());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/ArrayDeque", "descendingIterator")
        | ("java/util/LinkedList", "descendingIterator")
        | ("java/util/Deque", "descendingIterator")
        | ("java/util/TreeSet", "descendingIterator")
        | ("java/util/concurrent/ConcurrentSkipListSet", "descendingIterator")
        | ("java/util/NavigableSet", "descendingIterator") => {
            let this_id = ctx.this();
            let (target_id, size) = if collection_is_backed(ctx.vm, this_id) {
                (this_id, ctx.vm.heap.coll_len(this_id).unwrap_or(0) as u32)
            } else {
                let items = get_collection_items(ctx.vm, this_id);
                let size = items.len() as u32;
                let mut snap_fields = crate::vm::InstanceFields::default();
                snap_fields.set_coll_len(items.len());
                for (i, item) in items.into_iter().enumerate() {
                    snap_fields.set_elem(i, item);
                }

                let snap_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                    fields: snap_fields,
                });

                (snap_id, size)
            };

            let id = ctx.vm.heap.alloc_with_class_id(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Iterator;"),
                fields: crate::vm::InstanceFields::iterator_descending(target_id, size, is_unmodifiable(ctx.vm, ctx.raw_this())),
            }, crate::vm::iterator_class_id());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/AbstractList", "listIterator") => {
            let this_id = ctx.this();
            let start_cursor = if ctx.args.len() > 1 { ctx.arg(1) } else { 0 };
            let class_name = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                _ => "",
            };

            if ctx.vm.find_method(&class_name, "listIterator", Some("(I)Ljava/util/ListIterator;")).is_some() {
                match invoke_instance_method(ctx.vm, this_id, "listIterator", &[start_cursor]) {
                    Ok(v) => return Some(Ok(Some(v))),
                    Err(e) => return Some(Err(e)),
                }
            }

            let id = ctx.vm.heap.alloc_with_class_id(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Iterator;"),
                fields: crate::vm::InstanceFields::iterator(this_id, start_cursor, 0, is_unmodifiable(ctx.vm, ctx.raw_this())),
            }, crate::vm::iterator_class_id());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/List", crate::vm::METHOD_FOR_EACH)
        | ("java/util/Set", crate::vm::METHOD_FOR_EACH)
        | ("java/util/Collection", crate::vm::METHOD_FOR_EACH)
        | ("java/lang/Iterable", crate::vm::METHOD_FOR_EACH) => {
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);

            if consumer_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let resolved_id = resolve_view(ctx.vm, this_id);
            map_view_sync(ctx.vm, resolved_id);

            if let Some(items) = ctx.vm.heap.coll_elems(resolved_id) {
                let checkpoint = ctx.vm.pin_checkpoint();
                for &item in &items {
                    ctx.vm.pin_root(item);
                }
                let mut result = Ok(());
                for &item in &items {
                    if let Err(e) = invoke_instance_method(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, &[item]) {
                        result = Err(e);
                        break;
                    }
                }
                ctx.vm.unpin_to(checkpoint);
                return Some(match result {
                    Ok(()) => ctx.ok_void(),
                    Err(e) => Err(e),
                });
            }

            let iter_id = match invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_ITERATOR, &[]) {
                Ok(id) => id as u32,
                Err(e) => return Some(Err(e)),
            };

            Some(match iterator_for_each(ctx.vm, iter_id, consumer_id) {
                Ok(()) => ctx.ok_void(),
                Err(e) => Err(e),
            })
        }

        ("java/util/Iterator", "forEachRemaining") | ("java/util/ListIterator", "forEachRemaining") => {
            let iter_id = ctx.this();
            let consumer_id = ctx.arg(1);

            if consumer_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            Some(match iterator_for_each(ctx.vm, iter_id, consumer_id) {
                Ok(()) => ctx.ok_void(),
                Err(e) => Err(e),
            })
        }

        ("java/util/Iterator", "set") | ("java/util/ListIterator", "set") => {
            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            let this_id = ctx.this();
            let val = ctx.arg(1);
            let (target_id, lastret) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get(crate::vm::FIELD_TARGET).copied().unwrap_or(0), fields.get("lastret").copied().unwrap_or(u32::MAX))
            } else {
                (0, u32::MAX)
            };

            if lastret == u32::MAX {
                return Some(Err("java.lang.IllegalStateException".to_string()));
            }

            if let Some(DalvikObject::Instance { fields: target_fields, .. }) = ctx.vm.heap.get_mut(target_id) {
                target_fields.set_elem((lastret) as usize, val);
            }

            Some(ctx.ok_void())
        }

        ("java/util/Iterator", crate::vm::METHOD_ADD) | ("java/util/ListIterator", crate::vm::METHOD_ADD) => {
            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            let this_id = ctx.this();
            let val = ctx.arg(1);
            let (target_id, cursor) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get(crate::vm::FIELD_TARGET).copied().unwrap_or(0), fields.get(crate::vm::FIELD_CURSOR).copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            if let Some(DalvikObject::Instance { fields: target_fields, .. }) = ctx.vm.heap.get_mut(target_id) {
                let size = target_fields.coll_len() as u32;
                for i in (cursor..size).rev() {
                    if let Some(&e) = target_fields.elem_ref((i) as usize) {
                        target_fields.set_elem((i + 1) as usize, e);
                    }
                }

                target_fields.set_elem((cursor) as usize, val);
                target_fields.set_coll_len((size + 1) as usize);
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                match fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = cursor + 1, None => { fields.insert(crate::vm::FIELD_CURSOR.to_string(), cursor + 1); } }
                match fields.get_mut("lastret") { Some(v) => *v = u32::MAX, None => { fields.insert("lastret".to_string(), u32::MAX); } }
            }

            Some(ctx.ok_void())
        }

        ("java/util/Iterator", crate::vm::METHOD_REMOVE) | ("java/util/ListIterator", crate::vm::METHOD_REMOVE) => {
            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            let this_id = ctx.this();
            let (target_id, lastret) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get(crate::vm::FIELD_TARGET).copied().unwrap_or(0), fields.get("lastret").copied().unwrap_or(u32::MAX))
            } else {
                (0, u32::MAX)
            };

            if lastret == u32::MAX {
                return Some(Err("java.lang.IllegalStateException".to_string()));
            }

            {
                let remove_idx = lastret;
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    match fields.get_mut(crate::vm::FIELD_CURSOR) { Some(v) => *v = remove_idx, None => { fields.insert(crate::vm::FIELD_CURSOR.to_string(), remove_idx); } }
                    match fields.get_mut("lastret") { Some(v) => *v = u32::MAX, None => { fields.insert("lastret".to_string(), u32::MAX); } }
                }

                let view_map_id = match ctx.vm.heap.get(target_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get("map_id").copied().unwrap_or(0),
                    _ => 0,
                };

                if ctx.vm.heap.coll_is_set(target_id) {
                    if let Some(elem) = ctx.vm.heap.coll_get(target_id, remove_idx as usize) {
                        if view_map_id != 0 {
                            let key = match ctx.vm.heap.get(elem) {
                                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_KEY).copied().unwrap_or(elem),
                                _ => elem,
                            };

                            if is_dex_map_receiver(ctx.vm, view_map_id) {
                                if let Err(e) = dex_map_remove_entry(ctx.vm, view_map_id, key) {
                                    return Some(Err(e));
                                }
                            } else {
                                ctx.vm.map_remove(view_map_id, key);
                            }
                        }

                        ctx.vm.set_remove_index(target_id, remove_idx as usize, elem);
                    }
                } else if ctx.vm.heap.coll_is_map(target_id) {
                    if let Some(key) = ctx.vm.heap.coll(target_id).and_then(|c| c.keys.get(remove_idx as usize).copied()) {
                        ctx.vm.map_remove(target_id, key);
                    }
                } else {
                    let (size, removed_val) = match ctx.vm.heap.get(target_id) {
                        Some(DalvikObject::Instance { fields, .. }) => (fields.coll_len() as u32, fields.elem_ref((remove_idx) as usize).copied().unwrap_or(0)),
                        _ => (0, 0),
                    };

                    if remove_idx < size {
                        if view_map_id != 0 {
                            if is_dex_map_receiver(ctx.vm, view_map_id) {
                                let entries = match dex_map_entries(ctx.vm, view_map_id) {
                                    Ok(entries) => entries,
                                    Err(e) => return Some(Err(e)),
                                };
                                if let Some(key) = entries.iter().find(|&&(_, v)| v == removed_val).map(|&(k, _)| k) {
                                    if let Err(e) = dex_map_remove_entry(ctx.vm, view_map_id, key) {
                                        return Some(Err(e));
                                    }
                                }
                            } else {
                                let found_key = ctx.vm.heap.map_entries(view_map_id).iter().find(|&&(_, v)| v == removed_val).map(|&(k, _)| k);
                                if let Some(key) = found_key {
                                    ctx.vm.map_remove(view_map_id, key);
                                }
                            }
                        }

                        if let Some(DalvikObject::Instance { fields: target_fields, .. }) = ctx.vm.heap.get_mut(target_id) {
                            for i in remove_idx..size.saturating_sub(1) {
                                let next_val = target_fields.elem_ref((i + 1) as usize).copied().unwrap_or(0);
                                target_fields.set_elem((i) as usize, next_val);
                            }

                            target_fields.remove_elem((size - 1) as usize);
                            target_fields.set_coll_len((size - 1) as usize);
                        }
                    }
                }
            }

            Some(Ok(None))
        }

        ("java/util/Collection", "stream")
        | ("java/util/Collection", "parallelStream")
        | ("java/util/List", "stream")
        | ("java/util/List", "parallelStream")
        | ("java/util/Set", "stream")
        | ("java/util/Set", "parallelStream")
        | ("java/util/ArrayList", "stream")
        | ("java/util/ArrayList", "parallelStream")
        | ("java/util/HashSet", "stream")
        | ("java/util/HashSet", "parallelStream")
        | ("java/util/EnumSet", "stream")
        | ("java/util/EnumSet", "parallelStream")
        | ("java/util/LinkedHashSet", "stream")
        | ("java/util/LinkedHashSet", "parallelStream")
        | ("java/util/TreeSet", "stream")
        | ("java/util/concurrent/ConcurrentSkipListSet", "stream")
        | ("java/util/TreeSet", "parallelStream")
        | ("java/util/concurrent/ConcurrentSkipListSet", "parallelStream") => {
            let this_id = ctx.this();
            let elems = get_collection_items(ctx.vm, this_id);
            let id = ctx
                .vm
                .heap
                .alloc(DalvikObject::Native(NativeResource::Stream(elems)));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "onClose") | ("java/util/stream/BaseStream", "onClose") => {
            Some(Ok(Some(ctx.this() as u64)))
        }

        ("java/util/stream/Stream", "isParallel") | ("java/util/stream/BaseStream", "isParallel") => {
            let parallel = ctx.vm.parallel_streams.contains(&ctx.this());
            Some(Ok(Some(if parallel { 1 } else { 0 })))
        }

        ("java/util/stream/Stream", crate::vm::METHOD_CLOSE) | ("java/util/stream/BaseStream", crate::vm::METHOD_CLOSE) => {
            Some(ctx.ok_void())
        }

        ("java/util/stream/Stream", "parallel")
        | ("java/util/stream/Stream", "sequential")
        | ("java/util/stream/BaseStream", "parallel")
        | ("java/util/stream/BaseStream", "sequential") => {
            let this_id = ctx.this();
            if ctx.method == "parallel" {
                ctx.vm.parallel_streams.insert(this_id);
            } else {
                ctx.vm.parallel_streams.remove(&this_id);
            }
            Some(Ok(Some(this_id as u64)))
        }

        ("java/util/stream/Stream", "unordered") | ("java/util/stream/BaseStream", "unordered") => {
            Some(Ok(Some(ctx.this() as u64)))
        }

        (c, "nextInt") | (c, "nextLong") | (c, "nextDouble")
            if c.contains("PrimitiveIterator") || c == "java/util/Iterator" => {
            let this_id = ctx.this();
            match invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_NEXT, &[]) {
                Ok(boxed) => {
                    let value = match ctx.vm.heap.get(boxed as u32) {
                        Some(DalvikObject::Instance { fields, .. }) => {
                            let low = fields.get(crate::vm::FIELD_VALUE).copied().unwrap_or(0) as u64;
                            let high = fields.get(crate::vm::FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;
                            low | (high << 32)
                        }
                        _ => 0,
                    };
                    Some(Ok(Some(value)))
                }
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/stream/Stream", crate::vm::METHOD_ITERATOR) | ("java/util/stream/BaseStream", crate::vm::METHOD_ITERATOR) => {
            let this_id = ctx.this();
            let (raw_values, iterator_class, boxed_class) = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Native(NativeResource::Stream(e))) => {
                    (e.iter().map(|&id| id as u64).collect::<Vec<u64>>(), "Ljava/util/Iterator;", "")
                }
                Some(DalvikObject::Native(NativeResource::IntStream(vals))) => {
                    (vals.iter().map(|&v| v as u64).collect(), "Ljava/util/PrimitiveIterator$OfInt;", "Ljava/lang/Integer;")
                }
                Some(DalvikObject::Native(NativeResource::LongStream(vals))) => {
                    (vals.clone(), "Ljava/util/PrimitiveIterator$OfLong;", "Ljava/lang/Long;")
                }
                Some(DalvikObject::Native(NativeResource::DoubleStream(vals))) => {
                    (vals.clone(), "Ljava/util/PrimitiveIterator$OfDouble;", "Ljava/lang/Double;")
                }
                _ => (Vec::new(), "Ljava/util/Iterator;", ""),
            };
            let elems: Vec<u32> = if boxed_class.is_empty() {
                raw_values.iter().map(|&v| v as u32).collect()
            } else {
                raw_values.iter().map(|&val| {
                    let mut fields = crate::hash::InternalMap::default();
                    fields.insert(crate::vm::FIELD_VALUE.to_string(), val as u32);
                    fields.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), (val >> 32) as u32);
                    ctx.vm.heap.alloc(DalvikObject::Instance {
                        class_name: crate::vm::intern_class_name(boxed_class),
                        fields: fields.into(),
                    })
                }).collect()
            };

            let mut coll_fields = crate::vm::InstanceFields::default();
            for (i, &eid) in elems.iter().enumerate() {
                coll_fields.set_elem((i) as usize, eid);
            }

            coll_fields.set_coll_len((elems.len() as u32) as usize);
            let coll_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields: coll_fields,
            });

            let id = ctx.vm.heap.alloc_with_class_id(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(iterator_class),
                fields: crate::vm::InstanceFields::iterator(coll_id, 0, 0, false),
            }, crate::vm::iterator_class_id());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/Stream", "spliterator")
        | ("java/util/stream/BaseStream", "spliterator")
        | ("java/util/Collection", "spliterator")
        | ("java/util/List", "spliterator")
        | ("java/util/Set", "spliterator")
        | ("java/util/ArrayList", "spliterator")
        | ("java/util/LinkedList", "spliterator")
        | ("java/util/HashSet", "spliterator")
        | ("java/util/LinkedHashSet", "spliterator")
        | ("java/lang/Iterable", "spliterator") => {
            let this_id = ctx.this();
            let elems = if matches!(ctx.vm.heap.get(this_id), Some(DalvikObject::Native(NativeResource::Stream(_)))) {
                stream_elems(ctx.vm, this_id)
            } else if let Some(elems) = ctx.vm.heap.coll_elems(resolve_view(ctx.vm, this_id)) {
                elems
            } else {
                let iter_id = match invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_ITERATOR, &[]) {
                    Ok(id) => id as u32,
                    Err(e) => return Some(Err(e)),
                };
                ctx.vm.pin_root(iter_id);
                let mut elems = Vec::new();
                let mut result = Ok(());
                loop {
                    match invoke_instance_method(ctx.vm, iter_id, crate::vm::METHOD_HAS_NEXT, &[]) {
                        Ok(0) => break,
                        Ok(_) => match invoke_instance_method(ctx.vm, iter_id, crate::vm::METHOD_NEXT, &[]) {
                            Ok(item) => elems.push(item as u32),
                            Err(e) => { result = Err(e); break; }
                        },
                        Err(e) => { result = Err(e); break; }
                    }
                }
                ctx.vm.unpin_root(iter_id);
                if let Err(e) = result {
                    return Some(Err(e));
                }
                elems
            };
            let id = alloc_spliterator(ctx.vm, elems, SPLITERATOR_ORDERED | SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Arrays", "spliterator") => {
            let elems = object_array_elems(ctx.vm, ctx.arg(0));
            let id = alloc_spliterator(ctx.vm, elems, SPLITERATOR_ORDERED | SPLITERATOR_SIZED | SPLITERATOR_SUBSIZED);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/BitSet", "<init>") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_WORDS_LEN.to_string(), 0);
            }

            Some(ctx.ok_void())
        }

        ("java/util/BitSet", crate::vm::METHOD_GET) => Some(bit_set_get(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state)),

        ("java/util/BitSet", "set") => {
            let this_id = ctx.this();
            if (ctx.arg(1) as i32) < 0 {
                return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
            }

            if ctx.args.len() == 3 && ctx.sig.map(|s| s.contains("(II)")).unwrap_or(false) {
                let from = ctx.arg(1) as i32;
                let to = ctx.arg(2) as i32;
                if to < from {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }

                if to as i64 - from as i64 > 16 * 1024 * 1024 {
                    return Some(Err("java.lang.OutOfMemoryError: BitSet range too large".to_string()));
                }
            }

            if ctx.args.len() == 2 {
                let bit_idx = ctx.arg(1) as usize;
                let word_idx = bit_idx / 32;
                let bit_off = bit_idx % 32;

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    let word = fields.get(&format!("word_{}", word_idx)).copied().unwrap_or(0);
                    fields.insert(format!("word_{}", word_idx), word | (1 << bit_off));
                    let cur_len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                    fields.insert(crate::vm::FIELD_WORDS_LEN.to_string(), cur_len.max(word_idx + 1) as u32);
                }
            } else if ctx.args.len() == 3 {
                let a = ctx.arg(1) as usize;
                let b = ctx.arg(2);
                let is_range = ctx.sig.map(|s| s.contains("(II)")).unwrap_or(false);

                if is_range {
                    let from = a;
                    let to = b as usize;
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        for bit_idx in from..to {
                            let word_idx = bit_idx / 32;
                            let bit_off = bit_idx % 32;
                            let word = fields.get(&format!("word_{}", word_idx)).copied().unwrap_or(0);
                            fields.insert(format!("word_{}", word_idx), word | (1 << bit_off));
                            let cur_len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                            fields.insert(crate::vm::FIELD_WORDS_LEN.to_string(), cur_len.max(word_idx + 1) as u32);
                        }
                    }
                } else {
                    let bit_idx = a;
                    let val = b;
                    let word_idx = bit_idx / 32;
                    let bit_off = bit_idx % 32;

                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        let word = fields.get(&format!("word_{}", word_idx)).copied().unwrap_or(0);
                        if val != 0 {
                            fields.insert(format!("word_{}", word_idx), word | (1 << bit_off));
                            let cur_len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                            fields.insert(crate::vm::FIELD_WORDS_LEN.to_string(), cur_len.max(word_idx + 1) as u32);
                        } else {
                            fields.insert(format!("word_{}", word_idx), word & !(1 << bit_off));
                        }
                    }
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/BitSet", crate::vm::METHOD_CLEAR) => {
            let this_id = ctx.this();
            if ctx.args.len() == 1 {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.clear();
                    fields.insert(crate::vm::FIELD_WORDS_LEN.to_string(), 0);
                }
            } else if ctx.args.len() == 2 {
                let bit_idx = ctx.arg(1) as usize;
                let word_idx = bit_idx / 32;
                let bit_off = bit_idx % 32;

                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    let word = fields.get(&format!("word_{}", word_idx)).copied().unwrap_or(0);
                    fields.insert(format!("word_{}", word_idx), word & !(1 << bit_off));
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/BitSet", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let mut bits: Vec<String> = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                for i in 0..len {
                    if let Some(&word) = fields.get(&format!("word_{}", i)) {
                        for bit in 0..32 {
                            if word & (1u32 << bit) != 0 {
                                bits.push((i * 32 + bit).to_string());
                            }
                        }
                    }
                }
            }

            let id = ctx.vm.heap.alloc_string(&format!("{{{}}}", bits.join(", ")));
            Some(Ok(Some(id as u64)))
        }

        ("java/util/BitSet", "cardinality") => {
            let this_id = ctx.this();
            let mut count = 0u32;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                for i in 0..len {
                    if let Some(&word) = fields.get(&format!("word_{}", i)) {
                        count += word.count_ones();
                    }
                }
            }

            Some(Ok(Some(count as u64)))
        }

        ("java/util/BitSet", crate::vm::METHOD_IS_EMPTY) => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                for i in 0..len {
                    if let Some(&word) = fields.get(&format!("word_{}", i)) {
                        if word != 0 {
                            return Some(Ok(Some(0)));
                        }
                    }
                }
            }

            Some(Ok(Some(1)))
        }

        ("java/util/BitSet", "length") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                for i in (0..len).rev() {
                    if let Some(&word) = fields.get(&format!("word_{}", i)) {
                        if word != 0 {
                            let highest_bit = 31 - word.leading_zeros() as usize;
                            return Some(Ok(Some((i * 32 + highest_bit + 1) as u64)));
                        }
                    }
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/BitSet", "nextSetBit") => {
            let this_id = ctx.this();
            let from_idx = ctx.arg(1) as usize;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                let start_word = from_idx / 32;
                for i in start_word..len {
                    if let Some(&word) = fields.get(&format!("word_{}", i)) {
                        let bit_off = from_idx % 32;
                        let mask = if i == start_word {
                            if bit_off == 0 {
                                !0u32
                            } else {
                                !((1u32 << bit_off) - 1)
                            }
                        } else {
                            !0u32
                        };

                        let masked = word & mask;
                        if masked != 0 {
                            let bit = masked.trailing_zeros() as usize;
                            return Some(Ok(Some((i * 32 + bit) as u64)));
                        }
                    }
                }
            }

            Some(Ok(Some((-1i32) as u32 as u64)))
        }

        ("java/util/BitSet", "nextClearBit") => {
            let this_id = ctx.this();
            let from_idx = ctx.arg(1) as usize;
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                let start_word = from_idx / 32;
                for i in start_word..len {
                    let word = fields.get(&format!("word_{}", i)).copied().unwrap_or(0);
                    let bit_off = from_idx % 32;
                    let mask = if i == start_word {
                        if bit_off == 0 {
                            0u32
                        } else {
                            (1u32 << bit_off) - 1
                        }
                    } else {
                        0u32
                    };

                    let inverted = (!word) & !mask;
                    if inverted != 0 {
                        let bit = inverted.trailing_zeros() as usize;
                        return Some(Ok(Some((i * 32 + bit) as u64)));
                    }
                }

                return Some(Ok(Some((len * 32).max(from_idx) as u64)));
            }

            Some(Ok(Some(from_idx as u64)))
        }

        ("java/util/BitSet", "or") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if let Some(DalvikObject::Instance { fields: other_fields, .. }) = ctx.vm.heap.get(other_id).cloned() {
                let other_len = other_fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    let cur_len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                    let max_len = cur_len.max(other_len);
                    for i in 0..other_len {
                        if let Some(&other_w) = other_fields.get(&format!("word_{}", i)) {
                            let cur_w = fields.get(&format!("word_{}", i)).copied().unwrap_or(0);
                            fields.insert(format!("word_{}", i), cur_w | other_w);
                        }
                    }

                    fields.insert(crate::vm::FIELD_WORDS_LEN.to_string(), max_len as u32);
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/BitSet", "clone") => {
            let this_id = ctx.this();
            let fields_copy = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.clone()
            } else {
                crate::vm::InstanceFields::default()
            };

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/BitSet;"),
                fields: fields_copy.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/BitSet", crate::vm::METHOD_EQUALS) => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            if this_id == other_id {
                return Some(Ok(Some(1)));
            }

            if let (Some(DalvikObject::Instance { fields: f1, .. }), Some(DalvikObject::Instance { fields: f2, .. })) =
                (ctx.vm.heap.get(this_id), ctx.vm.heap.get(other_id))
            {
                let l1 = f1.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                let l2 = f2.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                let max_l = l1.max(l2);

                for i in 0..max_l {
                    let w1 = f1.get(&format!("word_{}", i)).copied().unwrap_or(0);
                    let w2 = f2.get(&format!("word_{}", i)).copied().unwrap_or(0);
                    if w1 != w2 {
                        return Some(Ok(Some(0)));
                    }
                }

                return Some(Ok(Some(1)));
            }

            Some(Ok(Some(0)))
        }

        ("java/util/function/Function", "identity")
        | ("java/util/function/UnaryOperator", "identity") => {
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/function/Function$Identity;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(Ok(Some(id as u64)))
        }

        (cls, "andThen")
            if cls == "java/util/function/Function"
                || cls == "java/util/function/Function$AndThen"
                || cls == "java/util/function/Function$Identity" => {
            let this_id = ctx.this();
            let after_id = ctx.arg(1);

            if after_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_FIRST.to_string(), this_id);
            fields.insert(crate::vm::FIELD_AFTER.to_string(), after_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/function/Function$AndThen;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        (cls, "compose")
            if cls == "java/util/function/Function"
                || cls == "java/util/function/Function$AndThen"
                || cls == "java/util/function/Function$Identity" => {
            let this_id = ctx.this();
            let before_id = ctx.arg(1);

            if before_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_FIRST.to_string(), before_id);
            fields.insert(crate::vm::FIELD_AFTER.to_string(), this_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/function/Function$AndThen;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        (cls, "andThen")
            if cls == "java/util/function/Consumer"
                || cls == "java/util/function/Consumer$AndThen" => {
            let this_id = ctx.this();
            let after_id = ctx.arg(1);

            if after_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_FIRST.to_string(), this_id);
            fields.insert(crate::vm::FIELD_AFTER.to_string(), after_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/function/Consumer$AndThen;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/function/Consumer$Collect", crate::vm::METHOD_ACCEPT) => {
            let this_id = ctx.this();
            let target_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get(crate::vm::FIELD_TARGET).copied().unwrap_or(0)
            } else {
                0
            };
            list_append(ctx.vm, target_id, ctx.arg(1));
            Some(ctx.ok_void())
        }

        ("java/util/function/Consumer$AndThen", crate::vm::METHOD_ACCEPT) => {
            let this_id = ctx.this();
            let (first_id, after_id) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0), fields.get(crate::vm::FIELD_AFTER).copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            let arg0 = ctx.arg(1);
            if let Err(e) = invoke_instance_method(ctx.vm, first_id, crate::vm::METHOD_ACCEPT, &[arg0]) {
                return Some(Err(e));
            }

            if let Err(e) = invoke_instance_method(ctx.vm, after_id, crate::vm::METHOD_ACCEPT, &[arg0]) {
                return Some(Err(e));
            }

            Some(ctx.ok_void())
        }

        (cls, "andThen")
            if cls == "java/util/function/BiConsumer"
                || cls == "java/util/function/BiConsumer$AndThen" => {
            let this_id = ctx.this();
            let after_id = ctx.arg(1);

            if after_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_FIRST.to_string(), this_id);
            fields.insert(crate::vm::FIELD_AFTER.to_string(), after_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/function/BiConsumer$AndThen;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/function/BiConsumer$AndThen", crate::vm::METHOD_ACCEPT) => {
            let this_id = ctx.this();
            let (first_id, after_id) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0), fields.get(crate::vm::FIELD_AFTER).copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            let a = ctx.arg(1);
            let b = ctx.arg(2);
            if let Err(e) = invoke_instance_method(ctx.vm, first_id, crate::vm::METHOD_ACCEPT, &[a, b]) {
                return Some(Err(e));
            }

            if let Err(e) = invoke_instance_method(ctx.vm, after_id, crate::vm::METHOD_ACCEPT, &[a, b]) {
                return Some(Err(e));
            }

            Some(ctx.ok_void())
        }

        (cls, "and")
            if cls.starts_with("java/util/function/Predicate") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);

            if other_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_FIRST.to_string(), this_id);
            fields.insert("other".to_string(), other_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/function/Predicate$And;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        (cls, "or")
            if cls.starts_with("java/util/function/Predicate") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);

            if other_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_FIRST.to_string(), this_id);
            fields.insert("other".to_string(), other_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/function/Predicate$Or;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        (cls, "negate")
            if cls.starts_with("java/util/function/Predicate") => {
            let this_id = ctx.this();
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TARGET.to_string(), this_id);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/function/Predicate$Not;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/function/Predicate", "not") => {
            let target_id = ctx.arg(0);
            if target_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_TARGET.to_string(), target_id);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/function/Predicate$Not;"),
                fields: fields.into(),
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/function/Predicate$And", "test") => {
            let this_id = ctx.this();
            let (first_id, other_id) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0), fields.get("other").copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            let arg0 = ctx.arg(1);
            let r1 = match invoke_instance_method(ctx.vm, first_id, "test", &[arg0]) {
                Ok(v) => v != 0,
                Err(e) => return Some(Err(e)),
            };

            if !r1 {
                return Some(Ok(Some(0)));
            }

            let r2 = match invoke_instance_method(ctx.vm, other_id, "test", &[arg0]) {
                Ok(v) => v != 0,
                Err(e) => return Some(Err(e)),
            };

            Some(Ok(Some(if r2 { 1 } else { 0 })))
        }

        ("java/util/function/Predicate$Or", "test") => {
            let this_id = ctx.this();
            let (first_id, other_id) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0), fields.get("other").copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            let arg0 = ctx.arg(1);
            let r1 = match invoke_instance_method(ctx.vm, first_id, "test", &[arg0]) {
                Ok(v) => v != 0,
                Err(e) => return Some(Err(e)),
            };

            if r1 {
                return Some(Ok(Some(1)));
            }

            let r2 = match invoke_instance_method(ctx.vm, other_id, "test", &[arg0]) {
                Ok(v) => v != 0,
                Err(e) => return Some(Err(e)),
            };

            Some(Ok(Some(if r2 { 1 } else { 0 })))
        }

        ("java/util/function/Predicate$Not", "test") => {
            let this_id = ctx.this();
            let target_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get(crate::vm::FIELD_TARGET).copied().unwrap_or(0)
            } else {
                0
            };

            let arg0 = ctx.arg(1);
            let r = match invoke_instance_method(ctx.vm, target_id, "test", &[arg0]) {
                Ok(v) => v != 0,
                Err(e) => return Some(Err(e)),
            };

            Some(Ok(Some(if !r { 1 } else { 0 })))
        }

        ("java/util/function/BooleanSupplier", "getAsBoolean") => {
            let this_id = ctx.this();
            let res = match invoke_instance_method(ctx.vm, this_id, "getAsBoolean", &[]) {
                Ok(v) => v,
                Err(e) => return Some(Err(e)),
            };

            Some(Ok(Some(res)))
        }

        ("java/util/Collections", "nCopies") => {
            let n_i32 = ctx.this() as i32;
            if n_i32 < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            if n_i32 > 16 * 1024 * 1024 {
                return Some(Err("java.lang.OutOfMemoryError: nCopies too large".to_string()));
            }

            let n = n_i32 as usize;
            let obj_id = ctx.arg(1);
            let mut fields = crate::vm::InstanceFields::default();

            for i in 0..n {
                fields.set_elem((i) as usize, obj_id);
            }

            fields.set_coll_len((n as u32) as usize);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields: fields,
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/List", "sort") => {
            let this_id = ctx.this();
            let comp_id = ctx.arg(1);
            match sort_list(ctx.vm, this_id, comp_id) {
                Ok(()) => Some(ctx.ok_void()),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/Collections", "reverse") => {
            let list_id = ctx.arg(0);
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(list_id) {
                let size = fields.coll_len() as u32 as usize;
                for i in 0..size / 2 {
                    let a = fields.elem_ref((i) as usize).copied().unwrap_or(0);
                    let b = fields.elem_ref((size - 1 - i) as usize).copied().unwrap_or(0);
                    fields.set_elem((i) as usize, b);
                    fields.set_elem((size - 1 - i) as usize, a);
                }
            }

            Some(Ok(None))
        }

        ("java/util/Collections", "sort") => {
            let list_id = ctx.arg(0);
            let comp_id = if ctx.args.len() > 1 { ctx.arg(1) } else { 0 };
            match sort_list(ctx.vm, list_id, comp_id) {
                Ok(()) => Some(ctx.ok_void()),
                Err(e) => Some(Err(e)),
            }
        }

        ("java/util/PriorityQueue", "<init>") => {
            let this_id = ctx.this();
            let mut comp_id = 0;
            let mut coll_id = 0;

            if ctx.args.len() > 1 {
                let arg = ctx.arg(1);
                if let Some(DalvikObject::Instance { class_name, .. }) = ctx.vm.heap.get(arg) {
                    if class_name.contains("Comparator") || class_name.contains("Lambda") {
                        comp_id = arg;
                    } else if class_name.contains("Collection") || class_name.contains("List") || class_name.contains("Set") {
                        coll_id = arg;
                    }
                }
            }

            if ctx.args.len() > 2 {
                let arg2 = ctx.arg(2);
                if let Some(DalvikObject::Instance { class_name, .. }) = ctx.vm.heap.get(arg2) {
                    if class_name.contains("Comparator") || class_name.contains("Lambda") {
                        comp_id = arg2;
                    }
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.set_coll_len((0) as usize);
                if comp_id != 0 {
                    fields.insert(crate::vm::FIELD_COMPARATOR.to_string(), comp_id);
                }
            }

            if coll_id != 0 {
                let _ = invoke_native(ctx.vm, "java/util/PriorityQueue", "addAll", "ZL", None, false, &[this_id, coll_id]);
            }

            Some(ctx.ok_void())
        }

        ("java/util/PriorityQueue", crate::vm::METHOD_ADD) | ("java/util/PriorityQueue", "offer") => {
            let this_id = ctx.this();
            let item_id = ctx.arg(1);
            let comp_id = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                fields.get(crate::vm::FIELD_COMPARATOR).copied().unwrap_or(0)
            } else {
                0
            };

            let mut items = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len() as u32;
                for i in 0..size {
                    if let Some(&val) = fields.elem_ref((i) as usize) {
                        items.push(val);
                    }
                }
            }

            items.push(item_id);
            for i in 1..items.len() {
                let mut j = i;
                while j > 0 {
                    let cmp = compare_objects(ctx.vm, comp_id, items[j - 1], items[j]);
                    if cmp == std::cmp::Ordering::Greater {
                        items.swap(j - 1, j);
                        j -= 1;
                    } else {
                        break;
                    }
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                for (i, &val) in items.iter().enumerate() {
                    fields.set_elem((i) as usize, val);
                }

                fields.set_coll_len((items.len() as u32) as usize);
            }

            Some(Ok(Some(1)))
        }

        ("java/util/PriorityQueue", "poll") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let size = fields.coll_len() as u32 as usize;
                if size > 0 {
                    let head = fields.elem_ref(0).copied().unwrap_or(0);
                    for i in 1..size {
                        let next = fields.elem_ref((i) as usize).copied().unwrap_or(0);
                        fields.set_elem((i - 1) as usize, next);
                    }

                    fields.remove_elem((size - 1) as usize);
                    fields.set_coll_len(((size - 1) as u32) as usize);
                    return Some(Ok(Some(head as u64)));
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/PriorityQueue", "peek") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len() as u32;
                if size > 0 {
                    let head = fields.elem_ref(0).copied().unwrap_or(0);
                    return Some(Ok(Some(head as u64)));
                }
            }

            Some(Ok(Some(0)))
        }

        ("java/util/TreeSet", "first") | ("java/util/concurrent/ConcurrentSkipListSet", "first") => {
            let this_id = ctx.this();
            match ctx.vm.set_first(this_id) {
                Some(first) => Some(Ok(Some(first as u64))),
                None => Some(Err("java.util.NoSuchElementException".to_string())),
            }
        }

        ("java/util/TreeSet", "last") | ("java/util/concurrent/ConcurrentSkipListSet", "last") => {
            let this_id = ctx.this();
            match ctx.vm.set_last(this_id) {
                Some(last) => Some(Ok(Some(last as u64))),
                None => Some(Err("java.util.NoSuchElementException".to_string())),
            }
        }

        ("java/util/TreeSet", "pollFirst") | ("java/util/concurrent/ConcurrentSkipListSet", "pollFirst") => {
            let this_id = ctx.this();
            let head = ctx.vm.set_poll_first(this_id).unwrap_or(0);
            Some(Ok(Some(head as u64)))
        }

        ("java/util/TreeSet", "pollLast") | ("java/util/concurrent/ConcurrentSkipListSet", "pollLast") => {
            let this_id = ctx.this();
            let tail = ctx.vm.set_poll_last(this_id).unwrap_or(0);
            Some(Ok(Some(tail as u64)))
        }

        ("java/util/TreeSet", "lower")
        | ("java/util/TreeSet", "higher")
        | ("java/util/TreeSet", "floor")
        | ("java/util/TreeSet", "ceiling")
        | ("java/util/concurrent/ConcurrentSkipListSet", "lower")
        | ("java/util/concurrent/ConcurrentSkipListSet", "higher")
        | ("java/util/concurrent/ConcurrentSkipListSet", "floor")
        | ("java/util/concurrent/ConcurrentSkipListSet", "ceiling")
        | ("java/util/NavigableSet", "lower")
        | ("java/util/NavigableSet", "higher")
        | ("java/util/NavigableSet", "floor")
        | ("java/util/NavigableSet", "ceiling") => {
            let this_id = ctx.this();
            let key = ctx.arg(1);
            if key == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            ctx.vm.ensure_set(this_id);
            let (elems, comp_id) = match ctx.vm.heap.coll(this_id) {
                Some(coll) => (coll.elems.clone(), coll.comparator()),
                None => (Vec::new(), 0),
            };

            let mut result = 0;
            for elem in elems {
                let ord = ctx.vm.key_compare(comp_id, elem, key);
                let take = match ctx.method {
                    "lower" => ord < 0,
                    "floor" => ord <= 0,
                    "higher" => ord > 0,
                    _ => ord >= 0,
                };

                if take {
                    result = elem;
                    if matches!(ctx.method, "higher" | "ceiling") {
                        break;
                    }
                }
            }

            Some(Ok(Some(result as u64)))
        }

        ("java/util/TreeSet", "headSet")
        | ("java/util/TreeSet", "tailSet")
        | ("java/util/TreeSet", "subSet")
        | ("java/util/concurrent/ConcurrentSkipListSet", "headSet")
        | ("java/util/concurrent/ConcurrentSkipListSet", "tailSet")
        | ("java/util/concurrent/ConcurrentSkipListSet", "subSet")
        | ("java/util/NavigableSet", "headSet")
        | ("java/util/NavigableSet", "tailSet")
        | ("java/util/NavigableSet", "subSet")
        | ("java/util/SortedSet", "headSet")
        | ("java/util/SortedSet", "tailSet")
        | ("java/util/SortedSet", "subSet") => {
            let this_id = ctx.this();
            ctx.vm.ensure_set(this_id);
            let (elems, comp_id, class_name) = match (ctx.vm.heap.coll(this_id), ctx.vm.heap.get(this_id)) {
                (Some(coll), Some(DalvikObject::Instance { class_name, .. })) => (coll.elems.clone(), coll.comparator(), *class_name),
                _ => (Vec::new(), 0, "Ljava/util/TreeSet;"),
            };

            let (from, from_inclusive, to, to_inclusive) = match ctx.method {
                "headSet" => (0, true, ctx.arg(1), ctx.args.len() > 2 && ctx.arg(2) != 0),
                "tailSet" => (ctx.arg(1), ctx.args.len() <= 2 || ctx.arg(2) != 0, 0, true),
                _ if ctx.args.len() > 4 => (ctx.arg(1), ctx.arg(2) != 0, ctx.arg(3), ctx.arg(4) != 0),
                _ => (ctx.arg(1), true, ctx.arg(2), false),
            };

            if (ctx.method != "tailSet" && to == 0) || (ctx.method != "headSet" && from == 0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = InstanceFields::default();
            if comp_id != 0 {
                fields.extra.insert(crate::vm::FIELD_COMPARATOR.to_string(), comp_id);
            }

            let subset_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(class_name),
                fields,
            });

            for elem in elems {
                let after_from = if from == 0 {
                    true
                } else {
                    let ord = ctx.vm.key_compare(comp_id, elem, from);
                    ord > 0 || (ord == 0 && from_inclusive)
                };

                let before_to = if to == 0 {
                    true
                } else {
                    let ord = ctx.vm.key_compare(comp_id, elem, to);
                    ord < 0 || (ord == 0 && to_inclusive)
                };

                if after_from && before_to {
                    ctx.vm.set_add(subset_id, elem);
                }
            }

            Some(Ok(Some(subset_id as u64)))
        }

        ("java/util/TreeSet", "descendingSet")
        | ("java/util/concurrent/ConcurrentSkipListSet", "descendingSet")
        | ("java/util/NavigableSet", "descendingSet") => {
            let this_id = ctx.this();
            ctx.vm.ensure_set(this_id);
            let (mut elems, comp_id, class_name) = match (ctx.vm.heap.coll(this_id), ctx.vm.heap.get(this_id)) {
                (Some(coll), Some(DalvikObject::Instance { class_name, .. })) => (coll.elems.clone(), coll.comparator(), *class_name),
                _ => (Vec::new(), 0, "Ljava/util/TreeSet;"),
            };

            elems.reverse();
            let mut fields = InstanceFields::default();
            if comp_id != 0 {
                fields.extra.insert(crate::vm::FIELD_COMPARATOR.to_string(), comp_id);
            }

            fields.extra.insert(crate::vm::FIELD_DESCENDING_SET.to_string(), 1);
            let set_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(class_name),
                fields,
            });

            for elem in elems {
                ctx.vm.set_add(set_id, elem);
            }

            Some(Ok(Some(set_id as u64)))
        }

        ("java/util/TreeMap", "lowerKey")
        | ("java/util/TreeMap", "higherKey")
        | ("java/util/concurrent/ConcurrentSkipListMap", "higherKey")
        | ("java/util/TreeMap", "floorKey")
        | ("java/util/concurrent/ConcurrentSkipListMap", "floorKey")
        | ("java/util/TreeMap", "ceilingKey")
        | ("java/util/concurrent/ConcurrentSkipListMap", "ceilingKey")
        | ("java/util/concurrent/ConcurrentSkipListMap", "lowerKey")
        | ("java/util/NavigableMap", "lowerKey")
        | ("java/util/NavigableMap", "higherKey")
        | ("java/util/NavigableMap", "floorKey")
        | ("java/util/NavigableMap", "ceilingKey") => {
            let this_id = ctx.this();
            let key = ctx.arg(1);
            if key == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            ctx.vm.ensure_map(this_id);
            let (keys, comp_id) = match ctx.vm.heap.coll(this_id) {
                Some(coll) => (coll.keys.clone(), coll.comparator()),
                None => (Vec::new(), 0),
            };

            let mut result = 0;
            for candidate in keys {
                let ord = ctx.vm.key_compare(comp_id, candidate, key);
                let take = match ctx.method {
                    "lowerKey" => ord < 0,
                    "floorKey" => ord <= 0,
                    "higherKey" => ord > 0,
                    _ => ord >= 0,
                };

                if take {
                    result = candidate;
                    if matches!(ctx.method, "higherKey" | "ceilingKey") {
                        break;
                    }
                }
            }

            Some(Ok(Some(result as u64)))
        }

        ("java/util/TreeMap", "comparator")
        | ("java/util/concurrent/ConcurrentSkipListMap", "comparator")
        | ("java/util/NavigableMap", "comparator")
        | ("java/util/SortedMap", "comparator") => {
            let this_id = ctx.this();
            let comp_id = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_COMPARATOR).copied().unwrap_or(0),
                _ => 0,
            };

            Some(Ok(Some(comp_id as u64)))
        }

        ("java/util/TreeMap", "descendingMap")
        | ("java/util/concurrent/ConcurrentSkipListMap", "descendingMap")
        | ("java/util/NavigableMap", "descendingMap") => {
            let this_id = ctx.this();
            ctx.vm.ensure_map(this_id);
            let (mut pairs, comp_id, class_name) = match (ctx.vm.heap.coll(this_id), ctx.vm.heap.get(this_id)) {
                (Some(coll), Some(DalvikObject::Instance { class_name, .. })) => (
                    coll.keys.iter().copied().zip(coll.vals.iter().copied()).collect::<Vec<_>>(),
                    coll.comparator(),
                    *class_name,
                ),
                _ => (Vec::new(), 0, "Ljava/util/TreeMap;"),
            };

            let (owner_id, reversed) = match descending_view_owner(ctx.vm, this_id) {
                Some((owner, was_reversed)) => (owner, !was_reversed),
                None => (this_id, true),
            };

            if reversed {
                pairs.reverse();
            }

            let comp_class = match ctx.vm.heap.get(comp_id) {
                Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                _ => "",
            };
            let reversed_comp = if comp_id == 0 {
                ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/Comparator$ReverseOrder;"),
                    fields: crate::hash::InternalMap::default().into(),
                })
            } else if comp_class == "Ljava/util/Comparator$ReverseOrder;" {
                match ctx.vm.heap.get(comp_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0),
                    _ => 0,
                }
            } else {
                let mut fields = crate::hash::InternalMap::default();
                fields.insert(crate::vm::FIELD_FIRST.to_string(), comp_id);
                ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/Comparator$ReverseOrder;"),
                    fields: fields.into(),
                })
            };

            let mut fields = InstanceFields::default();
            if reversed_comp != 0 {
                fields.extra.insert(crate::vm::FIELD_COMPARATOR.to_string(), reversed_comp);
            }

            fields.extra.insert("descending_owner".to_string(), owner_id);
            fields.extra.insert("descending_reversed".to_string(), u32::from(reversed));

            let descending_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(class_name),
                fields,
            });

            for (key, value) in pairs {
                ctx.vm.map_put(descending_id, key, value);
            }

            Some(Ok(Some(descending_id as u64)))
        }

        ("java/util/TreeMap", "headMap")
        | ("java/util/TreeMap", "tailMap")
        | ("java/util/concurrent/ConcurrentSkipListMap", "tailMap")
        | ("java/util/TreeMap", "subMap")
        | ("java/util/concurrent/ConcurrentSkipListMap", "subMap")
        | ("java/util/concurrent/ConcurrentSkipListMap", "headMap")
        | ("java/util/NavigableMap", "headMap")
        | ("java/util/NavigableMap", "tailMap")
        | ("java/util/NavigableMap", "subMap")
        | ("java/util/SortedMap", "headMap")
        | ("java/util/SortedMap", "tailMap")
        | ("java/util/SortedMap", "subMap") => {
            let this_id = ctx.this();
            ctx.vm.ensure_map(this_id);
            let (pairs, comp_id, class_name) = match (ctx.vm.heap.coll(this_id), ctx.vm.heap.get(this_id)) {
                (Some(coll), Some(DalvikObject::Instance { class_name, .. })) => (
                    coll.keys.iter().copied().zip(coll.vals.iter().copied()).collect::<Vec<_>>(),
                    coll.comparator(),
                    *class_name,
                ),
                _ => (Vec::new(), 0, "Ljava/util/TreeMap;"),
            };

            let (from, from_inclusive, to, to_inclusive) = match ctx.method {
                "headMap" => (0, true, ctx.arg(1), ctx.args.len() > 2 && ctx.arg(2) != 0),
                "tailMap" => (ctx.arg(1), ctx.args.len() <= 2 || ctx.arg(2) != 0, 0, true),
                _ if ctx.args.len() > 4 => (ctx.arg(1), ctx.arg(2) != 0, ctx.arg(3), ctx.arg(4) != 0),
                _ => (ctx.arg(1), true, ctx.arg(2), false),
            };

            if (ctx.method != "tailMap" && to == 0) || (ctx.method != "headMap" && from == 0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = InstanceFields::default();
            if comp_id != 0 {
                fields.extra.insert(crate::vm::FIELD_COMPARATOR.to_string(), comp_id);
            }

            let submap_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(class_name),
                fields,
            });

            for (key, value) in pairs {
                let after_from = if from == 0 {
                    true
                } else {
                    let ord = ctx.vm.key_compare(comp_id, key, from);
                    ord > 0 || (ord == 0 && from_inclusive)
                };

                let before_to = if to == 0 {
                    true
                } else {
                    let ord = ctx.vm.key_compare(comp_id, key, to);
                    ord < 0 || (ord == 0 && to_inclusive)
                };

                if after_from && before_to {
                    ctx.vm.map_put(submap_id, key, value);
                }
            }

            Some(Ok(Some(submap_id as u64)))
        }

        ("java/util/Collections", "disjoint") => {
            let first = get_collection_items(ctx.vm, ctx.arg(0));
            let second = get_collection_items(ctx.vm, ctx.arg(1));
            let mut disjoint = true;
            for elem in &first {
                if second.iter().any(|other| ctx.vm.key_equals(*elem, *other)) {
                    disjoint = false;
                    break;
                }
            }

            Some(ctx.ok_bool(disjoint))
        }

        ("java/util/Collections", "rotate") => {
            let list_id = ctx.arg(0);
            let distance = ctx.arg_i32(1);
            if let Some(coll) = ctx.vm.heap.coll_mut(list_id) {
                coll.bump_version();
                let len = coll.elems.len();
                if len > 1 {
                    let shift = distance.rem_euclid(len as i32) as usize;
                    coll.elems.rotate_right(shift);
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/Collections", "indexOfSubList") | ("java/util/Collections", "lastIndexOfSubList") => {
            let source = get_collection_items(ctx.vm, ctx.arg(0));
            let target = get_collection_items(ctx.vm, ctx.arg(1));
            let mut result = -1i32;
            if target.is_empty() {
                result = if ctx.method == "indexOfSubList" { 0 } else { source.len() as i32 };
            } else if target.len() <= source.len() {
                for start in 0..=source.len() - target.len() {
                    let mut matched = true;
                    for offset in 0..target.len() {
                        if !ctx.vm.key_equals(source[start + offset], target[offset]) {
                            matched = false;
                            break;
                        }
                    }

                    if matched {
                        result = start as i32;
                        if ctx.method == "indexOfSubList" {
                            break;
                        }
                    }
                }
            }

            Some(Ok(Some(result as u32 as u64)))
        }

        ("java/util/Comparator", "comparing")
        | ("java/util/Comparator", "comparingInt")
        | ("java/util/Comparator", "comparingLong") => {
            let func_id = ctx.arg(0);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("key_extractor".to_string(), func_id);

            if ctx.method == "comparingInt" {
                fields.insert("is_int".to_string(), 1);
            } else if ctx.method == "comparingLong" {
                fields.insert("is_long".to_string(), 1);
            }

            let comp_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Comparator$Comparing;"),
                fields: fields.into(),
            });

            Some(Ok(Some(comp_id as u64)))
        }

        ("java/util/Comparator", "naturalOrder") => {
            let comp_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Comparator$NaturalOrder;"),
                fields: crate::hash::InternalMap::default().into(),
            });

            Some(Ok(Some(comp_id as u64)))
        }

        ("java/util/Comparator", "reverseOrder") | ("java/util/Collections", "reverseOrder") => {
            let wrapped = if ctx.sig.map_or(false, |sig| sig.contains("Comparator")) { ctx.arg(0) } else { 0 };
            let mut fields = crate::hash::InternalMap::default();
            if wrapped != 0 {
                fields.insert(crate::vm::FIELD_FIRST.to_string(), wrapped);
            }

            let comp_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Comparator$ReverseOrder;"),
                fields: fields.into(),
            });

            Some(Ok(Some(comp_id as u64)))
        }

        ("java/util/Comparator", "nullsFirst") | ("java/util/Comparator", "nullsLast") => {
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_FIRST.to_string(), ctx.arg(0));
            fields.insert("null_first".to_string(), if ctx.method == "nullsFirst" { 1 } else { 0 });

            let comp_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Comparator$NullComparator;"),
                fields: fields.into(),
            });

            Some(Ok(Some(comp_id as u64)))
        }

        ("java/util/Comparator", "reversed")
        | ("java/util/Comparator$Comparing", "reversed")
        | ("java/util/Comparator$NaturalOrder", "reversed")
        | ("java/util/Comparator$ReverseOrder", "reversed")
        | ("java/util/Comparator$ThenComparing", "reversed")
        | ("java/util/Comparator$NullComparator", "reversed") => {
            let this_id = ctx.this();
            let this_class = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                _ => "",
            };

            if this_class == "Ljava/util/Comparator$NullComparator;" {
                let (wrapped, null_first) = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => (
                        fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0),
                        fields.get("null_first").copied().unwrap_or(0),
                    ),
                    _ => (0, 0),
                };
                let mut rev_fields = crate::hash::InternalMap::default();
                if wrapped != 0 {
                    rev_fields.insert(crate::vm::FIELD_FIRST.to_string(), wrapped);
                }
                let rev_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/Comparator$ReverseOrder;"),
                    fields: rev_fields.into(),
                });
                let mut fields = crate::hash::InternalMap::default();
                fields.insert(crate::vm::FIELD_FIRST.to_string(), rev_id);
                fields.insert("null_first".to_string(), if null_first == 1 { 0 } else { 1 });
                let comp_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/Comparator$NullComparator;"),
                    fields: fields.into(),
                });
                return Some(Ok(Some(comp_id as u64)));
            }

            if this_class == "Ljava/util/Comparator$NaturalOrder;" {
                let comp_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/Comparator$ReverseOrder;"),
                    fields: crate::hash::InternalMap::default().into(),
                });
                return Some(Ok(Some(comp_id as u64)));
            }

            if this_class == "Ljava/util/Comparator$ReverseOrder;" {
                let wrapped = match ctx.vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0),
                    _ => 0,
                };
                if wrapped != 0 {
                    return Some(Ok(Some(wrapped as u64)));
                }

                let comp_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/Comparator$NaturalOrder;"),
                    fields: crate::hash::InternalMap::default().into(),
                });
                return Some(Ok(Some(comp_id as u64)));
            }

            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_FIRST.to_string(), this_id);
            let comp_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Comparator$ReverseOrder;"),
                fields: fields.into(),
            });

            Some(Ok(Some(comp_id as u64)))
        }

        ("java/util/Comparator$Comparing", "compare") => {
            let this_id = ctx.this();
            let a = ctx.arg(1);
            let b = ctx.arg(2);
            let (func_id, is_int, is_long) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (
                    fields.get("key_extractor").copied().unwrap_or(0),
                    fields.get("is_int").copied().unwrap_or(0) == 1,
                    fields.get("is_long").copied().unwrap_or(0) == 1,
                )
            } else {
                (0, false, false)
            };

            if is_int {
                let ka = if func_id != 0 {
                    match invoke_instance_method(ctx.vm, func_id, "applyAsInt", &[a]) {
                        Ok(v) => v as i32,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    a as i32
                };

                let kb = if func_id != 0 {
                    match invoke_instance_method(ctx.vm, func_id, "applyAsInt", &[b]) {
                        Ok(v) => v as i32,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    b as i32
                };

                let res = match ka.cmp(&kb) {
                    std::cmp::Ordering::Less => -1i32,
                    std::cmp::Ordering::Equal => 0i32,
                    std::cmp::Ordering::Greater => 1i32,
                };

                return Some(Ok(Some(res as u32 as u64)));
            }

            if is_long {
                let ka = if func_id != 0 {
                    match invoke_instance_method(ctx.vm, func_id, "applyAsLong", &[a]) {
                        Ok(v) => v as i64,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    a as i64
                };

                let kb = if func_id != 0 {
                    match invoke_instance_method(ctx.vm, func_id, "applyAsLong", &[b]) {
                        Ok(v) => v as i64,
                        Err(e) => return Some(Err(e)),
                    }
                } else {
                    b as i64
                };

                let res = match ka.cmp(&kb) {
                    std::cmp::Ordering::Less => -1i32,
                    std::cmp::Ordering::Equal => 0i32,
                    std::cmp::Ordering::Greater => 1i32,
                };

                return Some(Ok(Some(res as u32 as u64)));
            }

            let ka = if func_id != 0 {
                invoke_instance_method(ctx.vm, func_id, "apply", &[a]).unwrap_or(a as u64) as u32
            } else {
                a
            };

            let kb = if func_id != 0 {
                invoke_instance_method(ctx.vm, func_id, "apply", &[b]).unwrap_or(b as u64) as u32
            } else {
                b
            };

            let cmp = compare_objects(ctx.vm, 0, ka, kb);
            let res = match cmp {
                std::cmp::Ordering::Less => -1i32,
                std::cmp::Ordering::Equal => 0i32,
                std::cmp::Ordering::Greater => 1i32,
            };

            Some(Ok(Some(res as u32 as u64)))
        }

        ("java/util/Comparator$NaturalOrder", "compare") => {
            let a = ctx.arg(1);
            let b = ctx.arg(2);
            let cmp = compare_objects(ctx.vm, 0, a, b);
            let res = match cmp {
                std::cmp::Ordering::Less => -1i32,
                std::cmp::Ordering::Equal => 0i32,
                std::cmp::Ordering::Greater => 1i32,
            };

            Some(Ok(Some(res as u32 as u64)))
        }

        ("java/util/Comparator$ReverseOrder", "compare") => {
            let a = ctx.arg(1);
            let b = ctx.arg(2);
            let wrapped = match ctx.vm.heap.get(ctx.this()) {
                Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0),
                _ => 0,
            };
            let cmp = compare_objects(ctx.vm, wrapped, b, a);
            let res = match cmp {
                std::cmp::Ordering::Less => -1i32,
                std::cmp::Ordering::Equal => 0i32,
                std::cmp::Ordering::Greater => 1i32,
            };

            Some(Ok(Some(res as u32 as u64)))
        }

        ("java/util/Comparator$NullComparator", "compare") => {
            let a = ctx.arg(1);
            let b = ctx.arg(2);
            let (wrapped, null_first) = match ctx.vm.heap.get(ctx.this()) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0),
                    fields.get("null_first").copied().unwrap_or(0) == 1,
                ),
                _ => (0, true),
            };
            let res: i32 = if a == b {
                0
            } else if a == 0 {
                if null_first { -1 } else { 1 }
            } else if b == 0 {
                if null_first { 1 } else { -1 }
            } else {
                match compare_objects(ctx.vm, wrapped, a, b) {
                    std::cmp::Ordering::Less => -1,
                    std::cmp::Ordering::Equal => 0,
                    std::cmp::Ordering::Greater => 1,
                }
            };

            Some(Ok(Some(res as u32 as u64)))
        }

        ("java/util/Comparator", "thenComparing")
        | ("java/util/Comparator$Comparing", "thenComparing")
        | ("java/util/Comparator$NaturalOrder", "thenComparing")
        | ("java/util/Comparator$ReverseOrder", "thenComparing")
        | ("java/util/Comparator$ThenComparing", "thenComparing")
        | ("java/util/Comparator$NullComparator", "thenComparing") => {
            let this_id = ctx.this();
            let other_arg = ctx.arg(1);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_FIRST.to_string(), this_id);
            fields.insert("second".to_string(), other_arg);

            let comp_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Comparator$ThenComparing;"),
                fields: fields.into(),
            });

            Some(Ok(Some(comp_id as u64)))
        }

        ("java/util/Comparator$ThenComparing", "compare") => {
            let this_id = ctx.this();
            let a = ctx.arg(1);
            let b = ctx.arg(2);
            let (first_id, second_id) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0), fields.get("second").copied().unwrap_or(0))
            } else {
                (0, 0)
            };

            let res = compare_objects(ctx.vm, first_id, a, b);
            let final_res = if res == std::cmp::Ordering::Equal {
                let sres = if let Some(DalvikObject::Instance { class_name, .. }) = ctx.vm.heap.get(second_id) {
                    if class_name.contains("Function") || class_name.contains("Lambda") {
                        let ka = invoke_instance_method(ctx.vm, second_id, "apply", &[a]).unwrap_or(a as u64) as u32;
                        let kb = invoke_instance_method(ctx.vm, second_id, "apply", &[b]).unwrap_or(b as u64) as u32;
                        compare_objects(ctx.vm, 0, ka, kb)
                    } else {
                        compare_objects(ctx.vm, second_id, a, b)
                    }
                } else {
                    compare_objects(ctx.vm, second_id, a, b)
                };

                match sres {
                    std::cmp::Ordering::Less => -1i32,
                    std::cmp::Ordering::Equal => 0i32,
                    std::cmp::Ordering::Greater => 1i32,
                }
            } else {
                match res {
                    std::cmp::Ordering::Less => -1i32,
                    std::cmp::Ordering::Equal => 0i32,
                    std::cmp::Ordering::Greater => 1i32,
                }
            };

            Some(Ok(Some(final_res as u32 as u64)))
        }

        ("java/util/List", "of") => {
            let elems = if ctx.sig.unwrap_or("").starts_with("([") {
                object_array_elems(ctx.vm, ctx.arg(0))
            } else {
                ctx.args.to_vec()
            };

            if elems.iter().any(|&e| e == 0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = crate::vm::InstanceFields::default();
            for (i, &val) in elems.iter().enumerate() {
                fields.set_elem((i) as usize, val);
            }

            fields.set_coll_len((elems.len() as u32) as usize);
            fields.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields: fields,
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Arrays", "stream") => {
            let arr_id = ctx.this();
            match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data: ArrayData::Object(obj_ids), .. }) => {
                    let (from, to) = if ctx.args.len() >= 3 {
                        (ctx.arg(1) as usize, ctx.arg(2) as usize)
                    } else {
                        (0, obj_ids.len())
                    };

                    let slice = obj_ids.get(from..to).unwrap_or(&[]).to_vec();
                    let id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Stream(slice)));
                    Some(Ok(Some(id as u64)))
                }

                Some(DalvikObject::Array { data: ArrayData::Int(ints), .. }) => {
                    let (from, to) = if ctx.args.len() >= 3 {
                        (ctx.arg(1) as usize, ctx.arg(2) as usize)
                    } else {
                        (0, ints.len())
                    };

                    let slice: Vec<u32> = ints.get(from..to).unwrap_or(&[]).iter().map(|&x| x as u32).collect();
                    let id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::IntStream(slice)));
                    Some(Ok(Some(id as u64)))
                }

                Some(DalvikObject::Array { data: ArrayData::Long(longs), .. }) => {
                    let (from, to) = if ctx.args.len() >= 3 {
                        (ctx.arg(1) as usize, ctx.arg(2) as usize)
                    } else {
                        (0, longs.len())
                    };

                    let slice: Vec<u64> = longs.get(from..to).unwrap_or(&[]).iter().map(|&x| x as u64).collect();
                    let id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::LongStream(slice)));
                    Some(Ok(Some(id as u64)))
                }

                Some(DalvikObject::Array { data: ArrayData::Double(doubles), .. }) => {
                    let (from, to) = if ctx.args.len() >= 3 {
                        (ctx.arg(1) as usize, ctx.arg(2) as usize)
                    } else {
                        (0, doubles.len())
                    };

                    let slice: Vec<u64> = doubles.get(from..to).unwrap_or(&[]).iter().map(|&x| x.to_bits()).collect();
                    let id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::DoubleStream(slice)));
                    Some(Ok(Some(id as u64)))
                }

                _ => {
                    let id = ctx.vm.heap.alloc(DalvikObject::Native(NativeResource::Stream(Vec::new())));
                    Some(Ok(Some(id as u64)))
                }
            }
        }

        ("java/util/ArrayList", crate::vm::METHOD_TO_STRING)
        | ("java/util/LinkedList", crate::vm::METHOD_TO_STRING)
        | ("java/util/Vector", crate::vm::METHOD_TO_STRING)
        | ("java/util/Stack", crate::vm::METHOD_TO_STRING)
        | ("java/util/ArrayDeque", crate::vm::METHOD_TO_STRING)
        | ("java/util/HashSet", crate::vm::METHOD_TO_STRING)
        | ("java/util/LinkedHashSet", crate::vm::METHOD_TO_STRING)
        | ("java/util/TreeSet", crate::vm::METHOD_TO_STRING)
        | ("java/util/concurrent/ConcurrentSkipListSet", crate::vm::METHOD_TO_STRING)
        | ("java/util/PriorityQueue", crate::vm::METHOD_TO_STRING)
        | ("java/util/AbstractCollection", crate::vm::METHOD_TO_STRING)
        | ("java/util/AbstractList", crate::vm::METHOD_TO_STRING)
        | ("java/util/AbstractSet", crate::vm::METHOD_TO_STRING)
        | ("java/util/Collection", crate::vm::METHOD_TO_STRING)
        | ("java/util/List", crate::vm::METHOD_TO_STRING)
        | ("java/util/Set", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let elems = if collection_is_backed(ctx.vm, this_id) {
                collection_elements(ctx.vm, this_id)
            } else {
                get_collection_items(ctx.vm, this_id)
            };

            let mut out = String::from("[");
            for (i, e) in elems.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }

                if *e == this_id {
                    out.push_str("(this Collection)");
                } else {
                    out.push_str(&value_to_string(ctx.vm, *e));
                }
            }

            out.push(']');
            let id = ctx.vm.heap.alloc_string(&out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/HashMap", crate::vm::METHOD_TO_STRING)
        | ("java/util/LinkedHashMap", crate::vm::METHOD_TO_STRING)
        | ("java/util/TreeMap", crate::vm::METHOD_TO_STRING)
        | ("java/util/concurrent/ConcurrentSkipListMap", crate::vm::METHOD_TO_STRING)
        | ("java/util/Hashtable", crate::vm::METHOD_TO_STRING)
        | ("java/util/Properties", crate::vm::METHOD_TO_STRING)
        | ("java/util/EnumMap", crate::vm::METHOD_TO_STRING)
        | ("java/util/IdentityHashMap", crate::vm::METHOD_TO_STRING)
        | ("java/util/WeakHashMap", crate::vm::METHOD_TO_STRING)
        | ("java/util/concurrent/ConcurrentHashMap", crate::vm::METHOD_TO_STRING)
        | ("java/util/AbstractMap", crate::vm::METHOD_TO_STRING)
        | ("java/util/Map", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let entries = map_entries(ctx.vm, this_id);
            let mut out = String::from("{");

            for (i, (k, v)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }

                if *k == this_id {
                    out.push_str("(this Map)");
                } else {
                    out.push_str(&value_to_string(ctx.vm, *k));
                }

                out.push('=');
                if *v == this_id {
                    out.push_str("(this Map)");
                } else {
                    out.push_str(&value_to_string(ctx.vm, *v));
                }
            }

            out.push('}');
            let id = ctx.vm.heap.alloc_string(&out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Arrays", crate::vm::METHOD_TO_STRING) => {
            let arr_id = ctx.this();
            if arr_id == 0 {
                let id = ctx.vm.heap.alloc_string("null");
                return Some(Ok(Some(id as u64)));
            }

            let out = match ctx.vm.heap.get(arr_id).cloned() {
                Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) => {
                    let parts: Vec<String> = elems.iter().map(|&e| value_to_string(ctx.vm, e)).collect();
                    format!("[{}]", parts.join(", "))
                }
                Some(DalvikObject::Array { data, .. }) => primitive_array_string(&data).unwrap_or_default(),
                _ => "null".to_string(),
            };

            let id = ctx.vm.heap.alloc_string(&out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Arrays", "deepToString") => {
            let arr_id = ctx.this();
            if arr_id == 0 {
                let id = ctx.vm.heap.alloc_string("null");
                return Some(Ok(Some(id as u64)));
            }

            let out = deep_array_string(ctx.vm, arr_id, &mut Vec::new());
            let id = ctx.vm.heap.alloc_string(&out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Objects", crate::vm::METHOD_TO_STRING) => {
            let obj_id = ctx.arg(0);
            if obj_id == 0 {
                let def = if ctx.args.len() > 1 {
                    ctx.vm.heap.get_string(ctx.arg(1)).unwrap_or("null").to_string()
                } else {
                    "null".to_string()
                };

                let id = ctx.vm.heap.alloc_string(&def);
                return Some(Ok(Some(id as u64)));
            }

            let out = value_to_string(ctx.vm, obj_id);
            let id = ctx.vm.heap.alloc_string(&out);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/Objects", "hash") => {
            let arr_id = ctx.arg(0);
            let mut result: i32 = 1;
            if let Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) = ctx.vm.heap.get(arr_id) {
                let elems = elems.clone();
                for elem in elems {
                    let h = if elem == 0 {
                        0
                    } else {
                        crate::native::common::object_hash(ctx.vm, elem) as i32
                    };

                    result = result.wrapping_mul(31).wrapping_add(h);
                }
            }

            Some(Ok(Some(result as u32 as u64)))
        }

        ("java/util/Objects", "deepEquals") => {
            let a = ctx.arg(0);
            let b = ctx.arg(1);
            Some(ctx.ok_bool(crate::native::common::objects_deep_equal(ctx.vm, a, b)))
        }

        ("java/util/Objects", "requireNonNull") => {
            if ctx.sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") || (ctx.sig.is_none() && ctx.args.len() == 1) {
                return Some(objects_require_non_null(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state));
            }

            let obj_id = ctx.arg(0);
            if obj_id == 0 {
                if ctx.sig.map_or(false, |s| s.contains("Supplier")) {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                let msg = if ctx.args.len() > 1 {
                    ctx.vm.heap.get_string(ctx.arg(1)).unwrap_or("").to_string()
                } else {
                    String::new()
                };

                return Some(Err(format!("java.lang.NullPointerException: {}", msg)));
            }

            Some(Ok(Some(obj_id as u64)))
        }

        ("java/util/Collections", "max") | ("java/util/Collections", "min") => {
            let coll_id = ctx.arg(0);
            let comp_id = if ctx.args.len() > 1 { ctx.arg(1) } else { 0 };
            let elems = collection_elements(ctx.vm, coll_id);

            if elems.is_empty() {
                return Some(Err("java.util.NoSuchElementException".to_string()));
            }

            let want_max = ctx.method == "max";
            let mut best = elems[0];
            for &e in &elems[1..] {
                let ord = compare_objects(ctx.vm, comp_id, e, best);
                if (want_max && ord == std::cmp::Ordering::Greater) || (!want_max && ord == std::cmp::Ordering::Less) {
                    best = e;
                }
            }

            Some(Ok(Some(best as u64)))
        }

        ("java/util/Collections", "frequency") => {
            let coll_id = ctx.arg(0);
            let target = ctx.arg(1);
            let count = collection_elements(ctx.vm, coll_id).iter().filter(|&&e| e == target || objects_equal(ctx.vm, e, target)).count();
            Some(Ok(Some(count as u64)))
        }

        ("java/util/Collections", "binarySearch") => {
            let list_id = ctx.arg(0);
            let key = ctx.arg(1);
            let comp_id = if ctx.args.len() > 2 { ctx.arg(2) } else { 0 };
            let elems = collection_elements(ctx.vm, list_id);
            let mut lo: i32 = 0;
            let mut hi: i32 = elems.len() as i32 - 1;
            let mut found: Option<i32> = None;

            while lo <= hi {
                let mid = (lo + hi) / 2;
                match compare_objects(ctx.vm, comp_id, elems[mid as usize], key) {
                    std::cmp::Ordering::Less => lo = mid + 1,
                    std::cmp::Ordering::Greater => hi = mid - 1,

                    std::cmp::Ordering::Equal => {
                        found = Some(mid);
                        break;
                    }
                }
            }

            let result = found.unwrap_or(-lo - 1);
            Some(Ok(Some(result as u32 as u64)))
        }

        ("java/util/Arrays", "deepEquals") => {
            let a_id = ctx.this();
            let b_id = ctx.arg(1);
            let eq = crate::native::common::arrays_deep_equal(ctx.vm, a_id, b_id);
            Some(Ok(Some(if eq { 1 } else { 0 })))
        }

        ("java/util/Arrays", "deepHashCode") => {
            if ctx.method == crate::vm::METHOD_HASH_CODE && matches!(ctx.sig, None | Some("([Ljava/lang/Object;)I") | Some("([Z)I") | Some("([B)I") | Some("([C)I") | Some("([S)I") | Some("([I)I") | Some("([J)I") | Some("([F)I") | Some("([D)I")) {
                return Some(arrays_hash_code(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state));
            }

            let arr_id = ctx.this();
            if arr_id == 0 {
                return Some(Ok(Some(0)));
            }

            let hash = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data, .. }) => match data {
                    ArrayData::Byte(b) => {
                        let mut res: i32 = 1;
                        for &v in b {
                            res = res.wrapping_mul(31).wrapping_add(v as i32);
                        }

                        res as u32
                    }
                    ArrayData::Char(c) => {
                        let mut res: i32 = 1;
                        for &v in c {
                            res = res.wrapping_mul(31).wrapping_add(v as i32);
                        }

                        res as u32
                    }
                    ArrayData::Short(s) => {
                        let mut res: i32 = 1;
                        for &v in s {
                            res = res.wrapping_mul(31).wrapping_add(v as i32);
                        }

                        res as u32
                    }
                    ArrayData::Int(ints) => {
                        let mut res: i32 = 1;
                        for &v in ints {
                            res = res.wrapping_mul(31).wrapping_add(v);
                        }

                        res as u32
                    }
                    ArrayData::Long(l) => {
                        let mut res: i32 = 1;
                        for &v in l {
                            let elem_hash = (v ^ ((v as u64 >> 32) as i64)) as i32;
                            res = res.wrapping_mul(31).wrapping_add(elem_hash);
                        }

                        res as u32
                    }

                    ArrayData::Boolean(bools) => {
                        let mut res: i32 = 1;
                        for &v in bools {
                            res = res.wrapping_mul(31).wrapping_add(if v != 0 { 1231 } else { 1237 });
                        }

                        res as u32
                    }
                    ArrayData::Float(f) => {
                        let mut res: i32 = 1;
                        for &v in f {
                            res = res.wrapping_mul(31).wrapping_add(crate::native::common::java_float_bits(v) as i32);
                        }

                        res as u32
                    }
                    ArrayData::Double(d) => {
                        let mut res: i32 = 1;
                        for &v in d {
                            let bits = crate::native::common::java_double_bits(v);
                            let elem_hash = (bits ^ (bits >> 32)) as i32;
                            res = res.wrapping_mul(31).wrapping_add(elem_hash);
                        }

                        res as u32
                    }

                    ArrayData::Object(objs) => {
                        let mut res: i32 = 1;
                        for &v in objs {
                            let h = if ctx.method == "deepHashCode" {
                                crate::native::common::object_deep_hash(ctx.vm, v)
                            } else {
                                crate::native::common::object_hash(ctx.vm, v)
                            };

                            res = res.wrapping_mul(31).wrapping_add(h as i32);
                        }

                        res as u32
                    }
                },

                _ => 0,
            };

            Some(Ok(Some(hash as u64)))
        }

        ("java/util/Arrays", "fill") => {
            let arr_id = ctx.arg(0);
            let (from, to, val_idx) = if ctx.args.len() >= 4 {
                (ctx.arg(1) as usize, ctx.arg(2) as usize, 3)
            } else {
                (0, usize::MAX, 1)
            };

            let val = ctx.arg(val_idx);
            let wide = ctx.arg_u64(val_idx);
            if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get_mut(arr_id) {
                match data {
                    ArrayData::Byte(v) => {
                        let end = to.min(v.len());
                        if from < end {
                            v[from..end].fill(val as i8);
                        }
                    }
                    ArrayData::Boolean(v) => {
                        let end = to.min(v.len());
                        if from < end {
                            v[from..end].fill(val as u8);
                        }
                    }
                    ArrayData::Char(v) => {
                        let end = to.min(v.len());
                        if from < end {
                            v[from..end].fill(val as u16);
                        }
                    }
                    ArrayData::Short(v) => {
                        let end = to.min(v.len());
                        if from < end {
                            v[from..end].fill(val as i16);
                        }
                    }
                    ArrayData::Int(v) => {
                        let end = to.min(v.len());
                        if from < end {
                            v[from..end].fill(val as i32);
                        }
                    }
                    ArrayData::Long(v) => {
                        let end = to.min(v.len());
                        if from < end {
                            v[from..end].fill(wide as i64);
                        }
                    }
                    ArrayData::Float(v) => {
                        let end = to.min(v.len());
                        if from < end {
                            v[from..end].fill(f32::from_bits(val));
                        }
                    }
                    ArrayData::Double(v) => {
                        let end = to.min(v.len());
                        if from < end {
                            v[from..end].fill(f64::from_bits(wide));
                        }
                    }
                    ArrayData::Object(v) => {
                        let end = to.min(v.len());
                        if from < end {
                            v[from..end].fill(val);
                        }
                    }
                }
            }

            Some(Ok(None))
        }

        ("java/util/Arrays", "sort") => {
            let arr_id = ctx.arg(0);
            if arr_id == 0 {
                return Some(ctx.ok_void());
            }

            let (from, to, comp_id) = match ctx.args.len() {
                1 => (0, usize::MAX, 0),
                2 => (0, usize::MAX, ctx.arg(1)),
                3 => (ctx.arg(1) as usize, ctx.arg(2) as usize, 0),
                4.. => (ctx.arg(1) as usize, ctx.arg(2) as usize, ctx.arg(3)),
                _ => (0, usize::MAX, 0),
            };

            if let Some(DalvikObject::Array {
                data: ArrayData::Object(obj_ids),
                ..
            }) = ctx.vm.heap.get(arr_id)
            {
                let len = obj_ids.len();
                let start = from.min(len);
                let end = to.min(len);

                if start < end {
                    let mut slice = obj_ids[start..end].to_vec();
                    merge_sort_objects(ctx.vm, comp_id, &mut slice);
                    if let Some(DalvikObject::Array {
                        data: ArrayData::Object(target),
                        ..
                    }) = ctx.vm.heap.get_mut(arr_id)
                    {
                        target[start..end].copy_from_slice(&slice);
                    }
                }

                return Some(ctx.ok_void());
            }

            if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get_mut(arr_id) {
                match data {
                    ArrayData::Int(v) => {
                        let start = from.min(v.len());
                        let end = to.min(v.len());
                        if start < end {
                            v[start..end].sort_unstable();
                        }
                    }
                    ArrayData::Byte(v) => {
                        let start = from.min(v.len());
                        let end = to.min(v.len());
                        if start < end {
                            v[start..end].sort_unstable();
                        }
                    }
                    ArrayData::Char(v) => {
                        let start = from.min(v.len());
                        let end = to.min(v.len());
                        if start < end {
                            v[start..end].sort_unstable();
                        }
                    }
                    ArrayData::Short(v) => {
                        let start = from.min(v.len());
                        let end = to.min(v.len());
                        if start < end {
                            v[start..end].sort_unstable();
                        }
                    }
                    ArrayData::Long(v) => {
                        let start = from.min(v.len());
                        let end = to.min(v.len());
                        if start < end {
                            v[start..end].sort_unstable();
                        }
                    }
                    ArrayData::Float(v) => {
                        let start = from.min(v.len());
                        let end = to.min(v.len());
                        if start < end {
                            v[start..end].sort_unstable_by(|a, b| crate::native::common::java_float_cmp(*a, *b));
                        }
                    }
                    ArrayData::Double(v) => {
                        let start = from.min(v.len());
                        let end = to.min(v.len());
                        if start < end {
                            v[start..end].sort_unstable_by(|a, b| crate::native::common::java_double_cmp(*a, *b));
                        }
                    }
                    _ => {}
                }
            }

            Some(ctx.ok_void())
        }

        ("java/util/Arrays", "binarySearch") => {
            let arr_id = ctx.arg(0);
            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let sig = ctx.sig.unwrap_or("");
            let has_range = sig.matches('I').count() >= 2 && !sig.starts_with("([I");
            let (from, to, key_index) = if has_range {
                (ctx.arg_i32(1), ctx.arg_i32(2), 3usize)
            } else {
                (0, i32::MAX, 1usize)
            };

            let comp_id = if ctx.sig_has_param("Ljava/util/Comparator;") {
                ctx.arg(ctx.args.len() - 1)
            } else {
                0
            };

            macro_rules! search {
                ($values:expr, $key:expr, $cmp:expr) => {{
                    let values = $values;
                    let len = values.len() as i32;
                    let end = if to == i32::MAX { len } else { to };
                    if from < 0 || end > len || from > end {
                        return Some(Err(format!(
                            "java.lang.ArrayIndexOutOfBoundsException: fromIndex={}, toIndex={}, length={}",
                            from, end, len
                        )));
                    }

                    let mut lo = from;
                    let mut hi = end - 1;
                    let mut result = -end - 1;
                    while lo <= hi {
                        let mid = ((lo as i64 + hi as i64) / 2) as i32;
                        let ord: std::cmp::Ordering = $cmp(&values[mid as usize], &$key);
                        match ord {
                            std::cmp::Ordering::Less => lo = mid + 1,
                            std::cmp::Ordering::Greater => hi = mid - 1,
                            std::cmp::Ordering::Equal => {
                                result = mid;
                                break;
                            }
                        }

                        result = -lo - 1;
                    }

                    Some(Ok(Some(result as u32 as u64)))
                }};
            }

            let array_data = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data, .. }) => data.clone(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            match array_data {
                ArrayData::Object(values) => {
                    let key = ctx.arg(key_index);
                    let mut lo = from;
                    let len = values.len() as i32;
                    let end = if to == i32::MAX { len } else { to };
                    if from < 0 || end > len || from > end {
                        return Some(Err(format!(
                            "java.lang.ArrayIndexOutOfBoundsException: fromIndex={}, toIndex={}, length={}",
                            from, end, len
                        )));
                    }

                    let mut hi = end - 1;
                    let mut result = -end - 1;
                    while lo <= hi {
                        let mid = ((lo as i64 + hi as i64) / 2) as i32;
                        let ord = ctx.vm.key_compare(comp_id, values[mid as usize], key);
                        if ord < 0 {
                            lo = mid + 1;
                        } else if ord > 0 {
                            hi = mid - 1;
                        } else {
                            result = mid;
                            break;
                        }

                        result = -lo - 1;
                    }

                    Some(Ok(Some(result as u32 as u64)))
                }
                ArrayData::Byte(values) => search!(values, ctx.arg(key_index) as u8 as i8, |a: &i8, b: &i8| a.cmp(b)),
                ArrayData::Char(values) => search!(values, ctx.arg(key_index) as u16, |a: &u16, b: &u16| a.cmp(b)),
                ArrayData::Short(values) => search!(values, ctx.arg(key_index) as u16 as i16, |a: &i16, b: &i16| a.cmp(b)),
                ArrayData::Int(values) => search!(values, ctx.arg_i32(key_index), |a: &i32, b: &i32| a.cmp(b)),
                ArrayData::Long(values) => search!(values, ctx.arg_u64(key_index) as i64, |a: &i64, b: &i64| a.cmp(b)),
                ArrayData::Float(values) => search!(values, f32::from_bits(ctx.arg(key_index)), |a: &f32, b: &f32| crate::native::common::java_float_cmp(*a, *b)),
                ArrayData::Double(values) => search!(values, f64::from_bits(ctx.arg_u64(key_index)), |a: &f64, b: &f64| crate::native::common::java_double_cmp(*a, *b)),
                _ => Some(Err("java.lang.NullPointerException".to_string())),
            }
        }

        ("java/util/Arrays", "compare") | ("java/util/Arrays", "compareUnsigned") | ("java/util/Arrays", "mismatch") => {
            let sig = ctx.sig.unwrap_or("");
            let unsigned = ctx.method == "compareUnsigned";
            let mismatch = ctx.method == "mismatch";
            let comp_id = if ctx.sig_has_param("Ljava/util/Comparator;") {
                ctx.arg(ctx.args.len() - 1)
            } else {
                0
            };

            let (a_id, a_from, a_to, b_id, b_from, b_to) = if ctx.args.len() >= 6 {
                (ctx.arg(0), ctx.arg_i32(1), ctx.arg_i32(2), ctx.arg(3), ctx.arg_i32(4), ctx.arg_i32(5))
            } else {
                (ctx.arg(0), 0, i32::MAX, ctx.arg(1), 0, i32::MAX)
            };

            if a_id == 0 || b_id == 0 {
                if mismatch {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }

                return Some(Ok(Some(if a_id == b_id { 0 } else if a_id == 0 { (-1i32) as u32 as u64 } else { 1 })));
            }

            let a_data = match ctx.vm.heap.get(a_id) {
                Some(DalvikObject::Array { data, .. }) => data.clone(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            let b_data = match ctx.vm.heap.get(b_id) {
                Some(DalvikObject::Array { data, .. }) => data.clone(),
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            macro_rules! compare_arrays {
                ($a:expr, $b:expr, $cmp:expr) => {{
                    let a_values = $a;
                    let b_values = $b;
                    let a_end = if a_to == i32::MAX { a_values.len() as i32 } else { a_to };
                    let b_end = if b_to == i32::MAX { b_values.len() as i32 } else { b_to };
                    if a_from < 0 || a_end > a_values.len() as i32 || a_from > a_end || b_from < 0 || b_end > b_values.len() as i32 || b_from > b_end {
                        return Some(Err("java.lang.ArrayIndexOutOfBoundsException".to_string()));
                    }

                    let a_slice = &a_values[a_from as usize..a_end as usize];
                    let b_slice = &b_values[b_from as usize..b_end as usize];
                    let common = a_slice.len().min(b_slice.len());
                    let mut result = 0i32;
                    for i in 0..common {
                        let ord: std::cmp::Ordering = $cmp(&a_slice[i], &b_slice[i]);
                        if ord != std::cmp::Ordering::Equal {
                            result = if mismatch {
                                i as i32
                            } else if ord == std::cmp::Ordering::Less {
                                -1
                            } else {
                                1
                            };
                            break;
                        }
                    }

                    if result == 0 && a_slice.len() != b_slice.len() {
                        result = if mismatch {
                            common as i32
                        } else if a_slice.len() < b_slice.len() {
                            -1
                        } else {
                            1
                        };
                    } else if mismatch && result == 0 {
                        result = -1;
                    }

                    Some(Ok(Some(result as u32 as u64)))
                }};
            }

            let _ = sig;
            match (a_data, b_data) {
                (ArrayData::Object(a_values), ArrayData::Object(b_values)) => {
                    let a_end = if a_to == i32::MAX { a_values.len() as i32 } else { a_to };
                    let b_end = if b_to == i32::MAX { b_values.len() as i32 } else { b_to };
                    if a_from < 0 || a_end > a_values.len() as i32 || a_from > a_end || b_from < 0 || b_end > b_values.len() as i32 || b_from > b_end {
                        return Some(Err("java.lang.ArrayIndexOutOfBoundsException".to_string()));
                    }

                    let a_slice = &a_values[a_from as usize..a_end as usize];
                    let b_slice = &b_values[b_from as usize..b_end as usize];
                    let common = a_slice.len().min(b_slice.len());
                    let mut result = 0i32;
                    for i in 0..common {
                        let ord = if mismatch && comp_id == 0 {
                            if ctx.vm.key_equals(a_slice[i], b_slice[i]) { 0 } else { 1 }
                        } else {
                            ctx.vm.key_compare(comp_id, a_slice[i], b_slice[i])
                        };

                        if ord != 0 {
                            result = if mismatch { i as i32 } else if ord < 0 { -1 } else { 1 };
                            break;
                        }
                    }

                    if result == 0 && a_slice.len() != b_slice.len() {
                        result = if mismatch {
                            common as i32
                        } else if a_slice.len() < b_slice.len() {
                            -1
                        } else {
                            1
                        };
                    } else if mismatch && result == 0 {
                        result = -1;
                    }

                    Some(Ok(Some(result as u32 as u64)))
                }
                (ArrayData::Boolean(a_values), ArrayData::Boolean(b_values)) => compare_arrays!(a_values, b_values, |a: &u8, b: &u8| a.cmp(b)),
                (ArrayData::Byte(a_values), ArrayData::Byte(b_values)) => {
                    if unsigned {
                        compare_arrays!(a_values, b_values, |a: &i8, b: &i8| (*a as u8).cmp(&(*b as u8)))
                    } else {
                        compare_arrays!(a_values, b_values, |a: &i8, b: &i8| a.cmp(b))
                    }
                }
                (ArrayData::Char(a_values), ArrayData::Char(b_values)) => compare_arrays!(a_values, b_values, |a: &u16, b: &u16| a.cmp(b)),
                (ArrayData::Short(a_values), ArrayData::Short(b_values)) => {
                    if unsigned {
                        compare_arrays!(a_values, b_values, |a: &i16, b: &i16| (*a as u16).cmp(&(*b as u16)))
                    } else {
                        compare_arrays!(a_values, b_values, |a: &i16, b: &i16| a.cmp(b))
                    }
                }
                (ArrayData::Int(a_values), ArrayData::Int(b_values)) => {
                    if unsigned {
                        compare_arrays!(a_values, b_values, |a: &i32, b: &i32| (*a as u32).cmp(&(*b as u32)))
                    } else {
                        compare_arrays!(a_values, b_values, |a: &i32, b: &i32| a.cmp(b))
                    }
                }
                (ArrayData::Long(a_values), ArrayData::Long(b_values)) => {
                    if unsigned {
                        compare_arrays!(a_values, b_values, |a: &i64, b: &i64| (*a as u64).cmp(&(*b as u64)))
                    } else {
                        compare_arrays!(a_values, b_values, |a: &i64, b: &i64| a.cmp(b))
                    }
                }
                (ArrayData::Float(a_values), ArrayData::Float(b_values)) => compare_arrays!(a_values, b_values, |a: &f32, b: &f32| crate::native::common::java_float_cmp(*a, *b)),
                (ArrayData::Double(a_values), ArrayData::Double(b_values)) => compare_arrays!(a_values, b_values, |a: &f64, b: &f64| crate::native::common::java_double_cmp(*a, *b)),
                _ => Some(Err("java.lang.IllegalArgumentException".to_string())),
            }
        }

        ("java/util/Locale", _) | ("java/util/ResourceBundle", _) | ("java/util/ResourceBundle$KeyEnumeration", _) => return locale_invoke(clean, ctx),

        ("java/util/Spliterator", _) | ("java/util/Spliterators", _) | ("java/util/stream/Collectors", _) | ("java/util/stream/DoubleStream", _) | ("java/util/stream/IntStream", _) | ("java/util/stream/LongStream", _) | ("java/util/stream/Stream", _) | ("java/util/stream/StreamSupport", _) => return stream_invoke(clean, ctx),

        _ => None,
    }
}

pub fn enum_constants(vm: &mut Vm, class_id: u32) -> Result<Vec<u32>, String> {
    let class_desc = match vm.heap.get(class_id) {
        Some(DalvikObject::Class(c)) => c.clone(),
        Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
        _ => return Ok(Vec::new()),
    };

    crate::interp::ensure_class_initialized(vm, &class_desc)?;
    let values_id = vm.get_static_field(&class_desc, "$VALUES") as u32;
    if values_id != 0 {
        if let Some(DalvikObject::Array { data, .. }) = vm.heap.get(values_id) {
            if let crate::vm::ArrayData::Object(items) = data {
                return Ok(items.iter().copied().filter(|&id| id != 0).collect());
            }
        }
    }

    let mut field_names: Vec<String> = Vec::new();
    for dex in vm.dex_files.iter() {
        if let Some(def) = dex.find_class(&class_desc) {
            for f in def.static_fields.iter() {
                if let Some((_, fname, ftype)) = dex.get_field(f.field_idx) {
                    if ftype == class_desc {
                        field_names.push(fname.to_string());
                    }
                }
            }

            break;
        }
    }

    let mut constants: Vec<u32> = Vec::new();
    for fname in field_names {
        let v = vm.get_static_field(&class_desc, &fname) as u32;
        if v != 0 {
            constants.push(v);
        }
    }

    constants.sort_by_key(|&id| match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_ORDINAL).copied().unwrap_or(0),
        _ => 0,
    });

    Ok(constants)
}

// Registered native bodies: registration resolves each declaring
// identity to exactly one of these through the one native route.

#[inline(always)]
pub(crate) fn iterator_state(vm: &Vm, this_id: u32) -> Option<(Option<u32>, u32, u32, bool)> {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Some(fields.iterator_state()),
        _ => None,
    }
}

pub(crate) fn iterator_has_next<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let Some((delegate, target_id, cursor, descending)) = iterator_state(vm, this_id) else {
        return Ok(Some(0));
    };

    if let Some(delegate) = delegate {
        return Ok(Some(crate::interp::invoke_instance_method(vm, delegate, crate::vm::METHOD_HAS_NEXT, &[])?));
    }

    if descending {
        return Ok(Some(if cursor > 0 { 1 } else { 0 }));
    }

    let size = vm.heap.coll_len(target_id).unwrap_or(0) as u32;

    Ok(Some(if cursor < size { 1 } else { 0 }))

}

pub(crate) fn iterator_next<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let Some((delegate, target_id, cursor, descending)) = iterator_state(vm, this_id) else {
        return Err("java.util.NoSuchElementException".to_string());
    };

    if let Some(delegate) = delegate {
        let val = crate::interp::invoke_instance_method(vm, delegate, crate::vm::METHOD_NEXT, &[])?;
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
            fields.set_iterator_cursor(cursor + 1, cursor);
        }

        return Ok(Some(val));
    }

    if descending {
        if cursor == 0 {
            return Err("java.util.NoSuchElementException".to_string());
        }

        let idx = cursor - 1;
        let val = vm.heap.coll_elem_at(target_id, idx as usize).unwrap_or(0);

        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
            fields.set_iterator_cursor(idx, idx);
        }

        return Ok(Some(val as u64));
    }

    let Some(val) = vm.heap.coll_elem_at(target_id, cursor as usize) else {
        return Err("java.util.NoSuchElementException".to_string());
    };


    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.set_iterator_cursor(cursor + 1, cursor);
    }

    Ok(Some(val as u64))

}

pub(crate) fn iterator_has_previous<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    let cursor = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.iterator_state().2,
        _ => return Ok(Some(0)),
    };

    Ok(Some(if cursor > 0 { 1 } else { 0 }))

}

pub(crate) fn iterator_previous<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    let (_, target_id, cursor, _) = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.iterator_state(),
        _ => return Err("java.util.NoSuchElementException".to_string()),
    };

    if cursor == 0 {
        return Err("java.util.NoSuchElementException".to_string());
    }

    let prev_idx = cursor - 1;

    if let Some(val) = vm.heap.coll_elem_at(target_id, prev_idx as usize) {
        if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
            fields.set_iterator_cursor(prev_idx, prev_idx);
        }

        return Ok(Some(val as u64));
    }

    Err("java.util.NoSuchElementException".to_string())

}

pub(crate) fn iterator_previous_index<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let cursor = fields.iterator_state().2 as i32;

            Ok(Some((cursor - 1) as u32 as u64))
        }
        _ => Ok(Some((-1i32) as u32 as u64)),
    }

}

pub(crate) fn iterator_next_index<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.iterator_state().2 as u64)),
        _ => Ok(Some(0)),
    }

}

pub(crate) fn collection_iterator<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    let start_cursor = if args.len() > 1 { args[1] } else { 0 };

    let backed = vm.heap.coll_is_backed(this_id) || matches!(vm.heap.get(this_id), Some(DalvikObject::Array { .. }));

    if !backed && !has_dex_method(vm, this_id, crate::vm::METHOD_ITERATOR) {
        let size = invoke_instance_method(vm, this_id, crate::vm::METHOD_SIZE, &[])? as u32;
        let mut snap_fields = crate::vm::InstanceFields::default();
        snap_fields.set_coll_len(size as usize);
        for i in 0..size {
            let value = invoke_instance_method(vm, this_id, crate::vm::METHOD_GET, &[i])? as u32;
            snap_fields.set_elem(i as usize, value);
        }

        let snap_id = vm.heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
            fields: snap_fields,
        });
        let id = vm.heap.alloc_with_class_id(DalvikObject::Instance {
            class_name: crate::vm::iterator_class_name(),
            fields: InstanceFields::iterator(snap_id, start_cursor, 0, is_unmodifiable(vm, raw_id)),
        }, crate::vm::iterator_class_id());
        return Ok(Some(id as u64));
    }

    if !backed {
        let delegate = invoke_instance_method(vm, this_id, crate::vm::METHOD_ITERATOR, &[])? as u32;
        for _ in 0..start_cursor {
            invoke_instance_method(vm, delegate, crate::vm::METHOD_NEXT, &[])?;
        }

        let id = vm.heap.alloc_with_class_id(DalvikObject::Instance {
            class_name: crate::vm::iterator_class_name(),
            fields: InstanceFields::iterator(0, start_cursor, delegate, is_unmodifiable(vm, raw_id)),
        }, crate::vm::iterator_class_id());
        return Ok(Some(id as u64));
    }

    let unmodifiable = match vm.heap.get(raw_id) {
        Some(DalvikObject::Instance { class_name, fields, .. }) => fields.view_unmodifiable() || (class_name.contains('$') && class_name.contains("$Unmodifiable")),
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

pub(crate) fn collection_for_each<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    let consumer_id = args.get(1).copied().unwrap_or(0);
    if consumer_id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    if let Some(items) = vm.heap.coll_elems(this_id) {
        let checkpoint = vm.pin_checkpoint();
        for &item in &items {
            vm.pin_root(item);
        }
        let mut result = Ok(());
        for &item in &items {
            if let Err(e) = invoke_instance_method(vm, consumer_id, crate::vm::METHOD_ACCEPT, &[item]) {
                result = Err(e);
                break;
            }
        }
        vm.unpin_to(checkpoint);
        return result.map(|()| None);
    }

    let iter_id = invoke_instance_method(vm, raw_id, crate::vm::METHOD_ITERATOR, &[])? as u32;
    iterator_for_each(vm, iter_id, consumer_id).map(|()| None)
}

pub(crate) fn list_sort<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let comp_id = args.get(1).copied().unwrap_or(0);
    sort_list(vm, this_id, comp_id).map(|()| None)
}

pub(crate) fn function_and_then_apply<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let (first_id, after_id) = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => (fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0), fields.get(crate::vm::FIELD_AFTER).copied().unwrap_or(0)),
        _ => (0, 0),
    };
    let arg0 = args.get(1).copied().unwrap_or(0);
    let mid = invoke_instance_method(vm, first_id, "apply", &[arg0])? as u32;
    Ok(Some(invoke_instance_method(vm, after_id, "apply", &[mid])?))
}

pub(crate) fn function_identity_apply<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
    Ok(Some(call.args.get(1).copied().unwrap_or(0) as u64))
}

pub(crate) fn bit_set_get<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn unmodifiable_list<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn unmodifiable_list_size<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = args.first().copied().unwrap_or(0);
    let backing_id = resolve_view_id(vm, this_id);
    if let Some((kind, len)) = vm.heap.coll_kind_len(backing_id) {
        let raw_extra_empty = match vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.extra_is_empty(),
            _ => false,
        };
        if raw_extra_empty && kind != crate::vm::CollKind::Set {
            return Ok(Some(len as u64));
        }
        return array_list_size(&mut *call.vm, call.identity, call.args, call.state);
    }

    if backing_id == this_id {
        return Ok(Some(0));
    }

    Ok(Some(crate::interp::invoke_instance_method(vm, backing_id, crate::vm::METHOD_SIZE, &[])?))

}

pub(crate) fn unmodifiable_list_is_empty<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
    Ok(Some(if unmodifiable_list_size(&mut *call.vm, call.identity, call.args, call.state)? == Some(0) { 1 } else { 0 }))

}

pub(crate) fn unmodifiable_list_get<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = args.first().copied().unwrap_or(0);
    let backing_id = resolve_view_id(vm, this_id);
    let idx = args.get(1).copied().unwrap_or(0);
    if let Some((size, val)) = vm.heap.coll_len_elem(backing_id, idx as usize) {
        if idx as usize >= size {
            return Err(format!("java.lang.IndexOutOfBoundsException: Index {} out of bounds for length {}", idx, size));
        }
        return Ok(Some(val as u64));
    }

    if backing_id == this_id {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }


    Ok(Some(crate::interp::invoke_instance_method(vm, backing_id, crate::vm::METHOD_GET, &[idx])?))

}

pub(crate) fn array_list_size<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let raw_id = args.first().copied().unwrap_or(0);
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    if let Some((kind, len)) = vm.heap.coll_kind_len(this_id) {
        if kind == crate::vm::CollKind::Set {
            return Ok(Some(vm.set_size(this_id) as u64));
        }
        return Ok(Some(len as u64));
    }

    if !(call.state >> 32 & 1 != 0) {
        if let Some(size) = dex_collection_size(vm, this_id) {
            return Ok(Some(size));
        }
    }

    Ok(Some(0))

}

pub(crate) fn array_list_is_empty<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
    Ok(Some(if array_list_size(&mut *call.vm, call.identity, call.args, call.state)? == Some(0) { 1 } else { 0 }))

}

pub(crate) fn array_list_get<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let idx = args.get(1).copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) && !collection_is_backed(vm, this_id) && has_dex_method(vm, this_id, crate::vm::METHOD_GET) {
        return Ok(Some(invoke_instance_method(vm, this_id, crate::vm::METHOD_GET, &[idx])?));
    }

    if let Some((size, val)) = vm.heap.coll_len_elem(this_id, idx as usize) {
        if idx as usize >= size {
            return Err(format!("java.lang.IndexOutOfBoundsException: Index {} out of bounds for length {}", idx, size));
        }

        return Ok(Some(val as u64));
    }

    Ok(Some(0))

}

pub(crate) fn hash_map_size<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    sync_descending_view(vm, this_id);
    if !(call.state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(dex_map_entries(vm, this_id)?.len() as u64));
    }

    Ok(Some(vm.map_size(this_id) as u64))

}

pub(crate) fn hash_map_is_empty<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
    Ok(Some(if hash_map_size(&mut *call.vm, call.identity, call.args, call.state)? == Some(0) { 1 } else { 0 }))

}

pub(crate) fn hash_map_get<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    sync_descending_view(vm, this_id);
    let key_id = if (call.state >> 32 & 1 != 0) && call.identity.class != "java/util/jar/Attributes" { args.get(1).copied().unwrap_or(0) } else { map_key_for_receiver(vm, this_id, args.get(1).copied().unwrap_or(0)) };
    if !(call.state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(dex_map_find(vm, this_id, key_id)?.unwrap_or(0) as u64));
    }

    Ok(Some(vm.map_get(this_id, key_id).unwrap_or(0) as u64))

}

pub(crate) fn hash_map_contains_key<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    sync_descending_view(vm, this_id);
    let key_id = if (call.state >> 32 & 1 != 0) && call.identity.class != "java/util/jar/Attributes" { args.get(1).copied().unwrap_or(0) } else { map_key_for_receiver(vm, this_id, args.get(1).copied().unwrap_or(0)) };
    if !(call.state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(if dex_map_find(vm, this_id, key_id)?.is_some() { 1 } else { 0 }));
    }

    Ok(Some(if vm.map_contains_key(this_id, key_id) { 1 } else { 0 }))

}

pub(crate) fn hash_set_size<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    Ok(Some(vm.set_size(this_id) as u64))

}

pub(crate) fn hash_set_is_empty<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
    Ok(Some(if hash_set_size(&mut *call.vm, call.identity, call.args, call.state)? == Some(0) { 1 } else { 0 }))

}

pub(crate) fn hash_set_contains<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);

    let elem_id = args.get(1).copied().unwrap_or(0);
    let found = vm.set_contains(this_id, elem_id);

    Ok(Some(if found { 1 } else { 0 }))

}

pub(crate) fn map_get_raw<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    sync_descending_view(vm, this_id);
    let key_id = if (call.state >> 32 & 1 != 0) && call.identity.class != "java/util/jar/Attributes" { args.get(1).copied().unwrap_or(0) } else { map_key_for_receiver(vm, this_id, args.get(1).copied().unwrap_or(0)) };
    if !(call.state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(dex_map_find(vm, this_id, key_id)?.unwrap_or(0) as u64));
    }

    Ok(Some(vm.map_get(this_id, key_id).unwrap_or(0) as u64))

}

pub(crate) fn map_get_or_default<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    sync_descending_view(vm, this_id);
    let key_id = if (call.state >> 32 & 1 != 0) && call.identity.class != "java/util/jar/Attributes" { args.get(1).copied().unwrap_or(0) } else { map_key_for_receiver(vm, this_id, args.get(1).copied().unwrap_or(0)) };
    let default_val = args.get(2).copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(dex_map_find(vm, this_id, key_id)?.unwrap_or(default_val) as u64));
    }

    Ok(Some(vm.map_get(this_id, key_id).unwrap_or(default_val) as u64))

}

// Recursive update of a concurrent map from its own compute
// callback, rejected before the mutation applies. Exact registered
// bodies bypass invoke_inner, so they call this directly.
fn check_recursive_update(vm: &Vm, raw_id: u32, this_id: u32) -> Option<String> {
    if vm.active_map_computes.is_empty() {
        return None;
    }
    let owner = vm.exec_owner;
    if vm.active_map_computes.iter().any(|&(map_id, thread)| thread == owner && (map_id == this_id || map_id == raw_id)) {
        return Some("java.lang.IllegalStateException: Recursive update".to_string());
    }
    None
}

pub(crate) fn map_put<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let raw_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, raw_id, MAP_RECEIVERS)?;

    }
    let this_id = resolve_view_id(vm, raw_id);
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if let Some(e) = check_recursive_update(vm, raw_id, this_id) {
        return Err(e);
    }

    sync_descending_view(vm, this_id);
    let key_id = if (call.state >> 32 & 1 != 0) && call.identity.class != "java/util/jar/Attributes" { args.get(1).copied().unwrap_or(0) } else { map_key_for_receiver(vm, this_id, args.get(1).copied().unwrap_or(0)) };
    let val_id = args.get(2).copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        let old = dex_map_get(vm, this_id, key_id)?;
        dex_map_put(vm, this_id, key_id, val_id)?;
        return Ok(Some(old as u64));
    }

    let old = vm.map_put(this_id, key_id, val_id).unwrap_or(0);
    write_descending_view(vm, this_id);
    Ok(Some(old as u64))

}

pub(crate) fn map_put_if_absent<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = args.first().copied().unwrap_or(0);
    let key_id = args.get(1).copied().unwrap_or(0);
    let val_id = args.get(2).copied().unwrap_or(0);
    if let Some(e) = check_recursive_update(vm, this_id, this_id) {
        return Err(e);
    }

    if !(call.state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        let old = dex_map_get(vm, this_id, key_id)?;

        if old == 0 {
            dex_map_put(vm, this_id, key_id, val_id)?;
        }

        return Ok(Some(old as u64));
    }

    sync_descending_view(vm, this_id);
    let old = vm.map_put_if_absent(this_id, key_id, val_id).unwrap_or(0);
    write_descending_view(vm, this_id);
    Ok(Some(old as u64))

}

// One body for the whole Map compute family, reached through
// identity resolution for every registered Map receiver: HashMap,
// LinkedHashMap, WeakHashMap, IdentityHashMap, TreeMap, EnumMap,
// Hashtable and its subclasses, ConcurrentHashMap,
// ConcurrentSkipListMap, jar Attributes, the Collections wrappers
// (canonicalised to Map/SortedMap/NavigableMap by invoke_inner),
// descending views, and dex guest maps through their own
// get/put/remove. Receiver class, not declaring class, decides the
// null rules, because a ConcurrentHashMap reached through the Map
// interface still rejects null keys.
//
// Semantics, diffed against the JDK in MapComputeBehavior:
// - A null remapping function is a NullPointerException in all
//   four methods, present key or not. merge also rejects a null
//   value argument. Concurrent and sorted-natural and Hashtable
//   and EnumMap receivers reject a null key; HashMap family and
//   guest maps accept it.
// - compute passes the old value or null, a null result removes.
// - computeIfAbsent computes when the key is absent or mapped to
//   null, and does not store a null result.
// - computeIfPresent computes only when the key is present with a
//   non-null value; absent or mapped to null returns null without
//   invoking the function, and a null result removes.
// - merge stores the value when absent or mapped to null, else
//   remaps old and given, and a null result removes.
// - Exceptions from the callback propagate unchanged and the outer
//   write does not happen.
// - HashMap family: a callback that structurally modifies the map
//   is a ConcurrentModificationException after it returns, and its
//   own modification stays, matching the JDK modCount check.
// - Concurrent family: a mutating call on the same map from the
//   same guest thread during the callback is an
//   IllegalStateException before it applies, matching the JDK
//   recursive-update rejection. Atomicity shape, stated plainly:
//   guest threads are serialised by the interpreter lock, so the
//   read, callback, and write cannot interleave with another
//   thread except when the callback blocks, sleeps, waits, or is
//   preempted at a backedge checkpoint. In that window another
//   thread can update the map and the outer write then wins; the
//   JDK bin lock would have made the other update wait and win
//   last. That ordering difference is the known limit, recorded
//   in COMPATIBILITY.md.
fn map_compute_family(vm: &mut Vm, raw_id: u32, this_id: u32, method: &str, key_id: u32, val_id: u32, func_id: u32) -> Result<Option<u64>, String> {
    if let Some(e) = check_recursive_update(vm, raw_id, this_id) {
        return Err(e);
    }
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if func_id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }
    if method == "merge" && val_id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    let receiver = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => clean_class_name(class_name).to_string(),
        _ => String::new(),
    };
    let concurrent = matches!(receiver.as_str(), "java/util/concurrent/ConcurrentHashMap" | "java/util/concurrent/ConcurrentSkipListMap");
    let null_key_rejected = concurrent || matches!(receiver.as_str(), "java/util/TreeMap" | "java/util/Hashtable" | "java/util/Properties" | "java/security/Provider" | "java/util/EnumMap");
    if key_id == 0 && null_key_rejected {
        return Err("java.lang.NullPointerException".to_string());
    }
    let hash_family = matches!(receiver.as_str(), "java/util/HashMap" | "java/util/LinkedHashMap" | "java/util/WeakHashMap" | "java/util/IdentityHashMap" | "java/util/TreeMap" | "java/util/EnumMap");

    sync_descending_view(vm, this_id);
    let dex_receiver = is_dex_map_receiver(vm, this_id);
    let store_key = map_key_for_receiver(vm, this_id, key_id);

    // Present-with-null is distinct from absent: native state
    // returns Some(0) for it, and a dex map is asked through
    // containsKey because its get cannot tell the two apart.
    let existing: Option<u32> = if dex_receiver {
        let present = invoke_instance_method_sig(vm, this_id, "containsKey", &[key_id], Some("(Ljava/lang/Object;)Z"))? != 0;
        if present {
            Some(dex_map_get(vm, this_id, key_id)?)
        } else {
            None
        }
    } else {
        vm.map_get(this_id, store_key)
    };

    let keys_before: Vec<u32> = if hash_family && !dex_receiver {
        vm.heap.coll(this_id).map(|coll| coll.keys.clone()).unwrap_or_default()
    } else {
        Vec::new()
    };

    let owner = vm.exec_owner;
    if concurrent {
        vm.active_map_computes.push((this_id, owner));
    }
    let callback = (|| -> Result<Option<u32>, String> {
        match method {
            "compute" => Ok(Some(invoke_instance_method(vm, func_id, "apply", &[key_id, existing.unwrap_or(0)])? as u32)),
            "computeIfAbsent" => {
                if let Some(old) = existing {
                    if old != 0 {
                        return Ok(None);
                    }
                }
                Ok(Some(invoke_instance_method(vm, func_id, "apply", &[key_id])? as u32))
            }
            "computeIfPresent" => {
                match existing {
                    Some(old) if old != 0 => Ok(Some(invoke_instance_method(vm, func_id, "apply", &[key_id, old])? as u32)),
                    _ => Ok(None),
                }
            }
            _ => {
                // merge
                match existing {
                    Some(old) if old != 0 => Ok(Some(invoke_instance_method(vm, func_id, "apply", &[old, val_id])? as u32)),
                    _ => Ok(Some(val_id)),
                }
            }
        }
    })();
    if concurrent {
        vm.active_map_computes.retain(|&(map_id, thread)| !(map_id == this_id && thread == owner));
    }
    let new_val = match callback? {
        Some(v) => v,
        None => {
            // computeIfAbsent with a present value, or
            // computeIfPresent with an absent key: no write.
            return Ok(Some(existing.unwrap_or(0) as u64));
        }
    };

    if hash_family && !dex_receiver {
        let keys_after: Vec<u32> = vm.heap.coll(this_id).map(|coll| coll.keys.clone()).unwrap_or_default();
        let mut before_sorted = keys_before.clone();
        let mut after_sorted = keys_after.clone();
        before_sorted.sort_unstable();
        after_sorted.sort_unstable();
        if before_sorted != after_sorted {
            return Err("java.util.ConcurrentModificationException".to_string());
        }
    }

    if new_val != 0 {
        if dex_receiver {
            dex_map_put(vm, this_id, key_id, new_val)?;
        } else {
            vm.map_put(this_id, store_key, new_val);
            write_descending_view(vm, this_id);
        }
    } else if existing.is_some() {
        if dex_receiver {
            dex_map_remove(vm, this_id, key_id)?;
        } else {
            vm.map_remove(this_id, store_key);
            write_descending_view(vm, this_id);
        }
    }

    Ok(Some(new_val as u64))
}

pub(crate) fn map_compute_if_absent<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let key_id = args.get(1).copied().unwrap_or(0);
    let func_id = args.get(2).copied().unwrap_or(0);
    map_compute_family(vm, this_id, this_id, "computeIfAbsent", key_id, 0, func_id)
}

pub(crate) fn hash_set_add<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let raw_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, raw_id, SET_RECEIVERS)?;

    }
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let elem_id = args.get(1).copied().unwrap_or(0);
    let declaring = call.identity.class;
    if is_map_view_no_add(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if elem_id == 0 && matches!(declaring, "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet" | "java/util/EnumSet") {
        return Err("java.lang.NullPointerException".to_string());
    }

    let added = vm.set_add(this_id, elem_id);
    if matches!(declaring, "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") && !vm.heap.coll(this_id).map_or(false, |coll| coll.sorted) {
        let comp_id = match vm.heap.get(this_id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.get(crate::vm::FIELD_COMPARATOR).copied().unwrap_or(0),
            _ => 0,
        };
        sort_list(vm, this_id, comp_id)?;
    }

    if added {
        keyset_sync_add(vm, this_id, elem_id);
    }

    Ok(Some(if added { 1 } else { 0 }))

}

pub(crate) fn hash_set_remove<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let raw_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, raw_id, SET_RECEIVERS)?;

    }
    if is_empty_collection(vm, raw_id) {
        return Ok(Some(0));
    }

    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let elem_id = args.get(1).copied().unwrap_or(0);
    let removed = vm.set_remove(this_id, elem_id);
    if removed {
        keyset_sync_remove(vm, this_id, elem_id);
        map_view_sync_rebuild(vm, this_id);
    }

    Ok(Some(if removed { 1 } else { 0 }))

}

pub(crate) fn list_append(vm: &mut Vm, this_id: u32, item_id: u32) {
    if let Some(coll) = vm.heap.ensure_coll(this_id, crate::vm::CollKind::List) {
        coll.bump_version_append();
        coll.elems.push(item_id);
    }
}

pub(crate) fn array_list_add<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let raw_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, raw_id, ARRAY_LIST_RECEIVERS)?;

    }
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let item_id = args.get(1).copied().unwrap_or(0);
    if vm.heap.coll_is_set(this_id) {
        return Ok(Some(if vm.set_add(this_id, item_id) { 1 } else { 0 }));
    }

    list_append(vm, this_id, item_id);
    Ok(Some(1))

}

pub(crate) fn list_add<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let raw_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, raw_id, DEQUE_RECEIVERS)?;

    }
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let item_id = args.get(1).copied().unwrap_or(0);
    if vm.heap.coll_is_set(this_id) {
        return Ok(Some(if vm.set_add(this_id, item_id) { 1 } else { 0 }));
    }

    list_append(vm, this_id, item_id);

    Ok(Some(1))

}



pub(crate) fn list_add_last<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, this_id, DEQUE_RECEIVERS)?;

    }
    list_append(vm, this_id, args.get(1).copied().unwrap_or(0));

    Ok(None)

}

pub(crate) fn list_remove_last<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, this_id, DEQUE_RECEIVERS)?;

    }
    if let Some(coll) = vm.heap.coll_mut(this_id) {
        coll.bump_version_truncate();
        let v = coll.elems.pop().unwrap_or(0);
        return Ok(Some(v as u64));
    }

    Ok(Some(0))

}

pub(crate) fn list_init<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, this_id, LIST_RECEIVERS)?;

    }
    if is_unmodifiable_receiver(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if let Some(coll) = vm.heap.ensure_coll(this_id, crate::vm::CollKind::List) {
        coll.bump_version();
        coll.elems.clear();
    }

    Ok(None)

}

pub(crate) fn map_init<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, this_id, MAP_RECEIVERS)?;

    }
    vm.ensure_map(this_id);

    Ok(None)

}

pub(crate) fn arrays_copy_of<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    fn resized<T: Copy>(values: &[T], new_len: usize, zero: T) -> Vec<T> {
        let mut out = vec![zero; new_len];
        let take = values.len().min(new_len);
        out[..take].copy_from_slice(&values[..take]);
        out
    }

    let src_id = args.first().copied().unwrap_or(0);
    let new_len_i32 = args.get(1).copied().unwrap_or(0) as i32;
    if new_len_i32 < 0 {
        return Err("java.lang.NegativeArraySizeException".to_string());
    }

    if new_len_i32 > 128 * 1024 * 1024 {
        return Err("java.lang.OutOfMemoryError: copy too large".to_string());
    }

    let new_len = new_len_i32 as usize;
    let new_arr = match vm.heap.get(src_id) {
        Some(DalvikObject::Array { element_type, data }) => {
            let elem_type = *element_type;
            let new_data = match data {
                ArrayData::Byte(v) => ArrayData::Byte(resized(v, new_len, 0)),
                ArrayData::Char(v) => ArrayData::Char(resized(v, new_len, 0)),
                ArrayData::Short(v) => ArrayData::Short(resized(v, new_len, 0)),
                ArrayData::Int(v) => ArrayData::Int(resized(v, new_len, 0)),
                ArrayData::Long(v) => ArrayData::Long(resized(v, new_len, 0)),
                ArrayData::Float(v) => ArrayData::Float(resized(v, new_len, 0.0)),
                ArrayData::Double(v) => ArrayData::Double(resized(v, new_len, 0.0)),
                ArrayData::Boolean(v) => ArrayData::Boolean(resized(v, new_len, 0)),
                ArrayData::Object(v) => ArrayData::Object(resized(v, new_len, 0)),
            };

            Some(DalvikObject::Array {
                element_type: elem_type,
                data: new_data,
            })
        }

        _ => None,
    };

    if let Some(arr) = new_arr {
        let id = vm.heap.alloc(arr);
        Ok(Some(id as u64))
    } else {
        Ok(Some(0))
    }

}

pub(crate) fn arrays_as_list<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let arr_id = args.first().copied().unwrap_or(0);
    let mut fields = InstanceFields::default();
    if let Some(DalvikObject::Array { data: ArrayData::Object(obj_ids), .. }) = vm.heap.get(arr_id) {
        let elems = obj_ids.clone();
        fields.extra.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);
        fields.coll = Some(Box::new(CollState { elems, ..CollState::default() }));
    }

    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields,
    });

    Ok(Some(id as u64))

}

pub(crate) fn new_set_from_map<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let map_id = args.first().copied().unwrap_or(0);
    if map_id == 0 {
        return Err("java.lang.NullPointerException".to_string());
    }

    vm.ensure_map(map_id);
    if vm.heap.coll_len(map_id).unwrap_or(0) != 0 {
        return Err("java.lang.IllegalArgumentException: Map is non-empty".to_string());
    }

    let (map_class, comparator) = match vm.heap.get(map_id) {
        Some(DalvikObject::Instance { class_name, fields, .. }) => (*class_name, fields.get(crate::vm::FIELD_COMPARATOR).copied().unwrap_or(0)),
        _ => return Err("java.lang.NullPointerException".to_string()),
    };

    let mut fields = InstanceFields::default();
    fields.extra.insert("map_id".to_string(), map_id);
    fields.extra.insert(crate::vm::FIELD_SET_FROM_MAP.to_string(), 1);
    if map_class.contains("IdentityHashMap") {
        fields.extra.insert(crate::vm::FIELD_IDENTITY_SET.to_string(), 1);
    }

    if map_class.contains("TreeMap") || map_class.contains("ConcurrentSkipListMap") {
        fields.extra.insert(crate::vm::FIELD_SORTED_SET.to_string(), 1);
        if comparator != 0 {
            fields.extra.insert(crate::vm::FIELD_COMPARATOR.to_string(), comparator);
        }
    }

    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/HashSet;"),
        fields,
    });

    vm.ensure_set(id);
    if !is_dex_map_receiver(vm, map_id) {
        stamp_view(vm, id, map_id);
    }
    Ok(Some(id as u64))

}

pub(crate) fn entry_get_key<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.entry_parts().0 as u64)),
        _ => Ok(Some(0)),
    }

}

pub(crate) fn entry_get_value<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.value_field() as u64)),
        _ => Ok(Some(0)),
    }

}

pub(crate) fn map_remove<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let raw_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, raw_id, MAP_RECEIVERS)?;

    }
    if is_empty_collection(vm, raw_id) {
        return Ok(Some(0));
    }

    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if let Some(e) = check_recursive_update(vm, raw_id, this_id) {
        return Err(e);
    }

    sync_descending_view(vm, this_id);
    let key_id = if (call.state >> 32 & 1 != 0) && call.identity.class != "java/util/jar/Attributes" { args.get(1).copied().unwrap_or(0) } else { map_key_for_receiver(vm, this_id, args.get(1).copied().unwrap_or(0)) };
    if !(call.state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(dex_map_remove_entry(vm, this_id, key_id)? as u64));
    }

    let removed = vm.map_remove(this_id, key_id).unwrap_or(0);
    write_descending_view(vm, this_id);
    Ok(Some(removed as u64))

}

pub(crate) fn noop_init<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let _args = call.args;
    Ok(None)

}

pub(crate) fn empty_list<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let _args = call.args;
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_LIST")))

}

pub(crate) fn empty_set<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let _args = call.args;
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_SET")))

}

pub(crate) fn empty_map<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let _args = call.args;
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_MAP")))

}

pub(crate) fn bit_set_init<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, this_id, BIT_SET_RECEIVERS)?;

    }
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        match fields.extra.get_mut(crate::vm::FIELD_WORDS_LEN) { Some(v) => *v = 0, None => { fields.extra.insert(crate::vm::FIELD_WORDS_LEN.to_string(), 0); } }
    }

    Ok(None)

}

pub(crate) fn list_clear<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let raw_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, raw_id, LIST_RECEIVERS)?;

    }
    if is_empty_collection(vm, raw_id) {
        return Ok(None);
    }

    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    if call.identity.class.contains("Set") || vm.heap.coll_is_set(this_id) {
        vm.set_clear(this_id);
        map_view_sync_rebuild(vm, this_id);
        return Ok(None);
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.clear();
    }

    Ok(None)

}

pub(crate) fn list_remove_first<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, this_id, DEQUE_RECEIVERS)?;

    }
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        if let Some(coll) = fields.coll.as_mut() {
            if !coll.elems.is_empty() {
                coll.bump_version();
                return Ok(Some(coll.elems.remove(0) as u64));
            }
        }
    }

    Ok(Some(0))

}

pub(crate) fn set_init<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = args.first().copied().unwrap_or(0);
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, this_id, SET_RECEIVERS)?;

    }
    if is_unmodifiable_receiver(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if let Some(coll) = vm.heap.ensure_coll(this_id, crate::vm::CollKind::List) {
        coll.bump_version();
        coll.elems.clear();
    }
    Ok(None)

}

pub(crate) fn objects_is_null<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    Ok(Some(if args.first().copied().unwrap_or(0) == 0 { 1 } else { 0 }))

}

pub(crate) fn objects_non_null<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    Ok(Some(if args.first().copied().unwrap_or(0) != 0 { 1 } else { 0 }))

}

pub(crate) fn objects_require_non_null<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let _vm = &mut *call.vm;
        let args = call.args;
    let obj = args.first().copied().unwrap_or(0);
    if obj == 0 {
        return Err("java.lang.NullPointerException: ".to_string());
    }

    Ok(Some(obj as u64))

}

pub(crate) fn objects_equals<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0);
    let b = args.get(1).copied().unwrap_or(0);

    Ok(Some(if crate::native::common::objects_equal(vm, a, b) { 1 } else { 0 }))

}

pub(crate) fn objects_hash_code<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let obj = args.first().copied().unwrap_or(0);
    let h = if obj == 0 { 0 } else { crate::native::common::object_hash(vm, obj) };

    Ok(Some(h as u64))

}

pub(crate) fn arrays_hash_code<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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
            ArrayData::Float(f) => f.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(crate::native::common::java_float_bits(v) as i32)),
            ArrayData::Double(d) => d.iter().fold(1i32, |r, &v| { let bits = crate::native::common::java_double_bits(v); r.wrapping_mul(31).wrapping_add((bits ^ (bits >> 32)) as i32) }),
            ArrayData::Object(objs) => objs.iter().fold(1i32, |r, &v| r.wrapping_mul(31).wrapping_add(crate::native::common::object_hash(vm, v) as i32)),
        },
        _ => 0,
    };

    Ok(Some(hash as u32 as u64))

}

pub(crate) fn arrays_equals<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    let eq = crate::native::common::arrays_equal(vm, a_id, b_id);

    Ok(Some(if eq { 1 } else { 0 }))

}

pub(crate) fn collection_size<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let raw_id = args.first().copied().unwrap_or(0);
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    sync_descending_view(vm, this_id);
    if call.identity.class.contains("Set") || vm.heap.coll_is_set(this_id) {
        return Ok(Some(vm.set_size(this_id) as u64));
    }

    if let Some(len) = vm.heap.coll_len(this_id) {
        return Ok(Some(len as u64));
    }

    if !(call.state >> 32 & 1 != 0) {
        if let Some(size) = dex_collection_size(vm, this_id) {
            return Ok(Some(size));
        }
    }

    if matches!(call.identity.class, "java/util/Map" | "java/util/Queue" | "java/util/Deque") && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(dex_map_entries(vm, this_id)?.len() as u64));
    }

    Ok(Some(0))

}

pub(crate) fn resource_bundle_get_object<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let key_id = args.get(1).copied().unwrap_or(0);
    let key = vm.heap.get_string(key_id).unwrap_or("").to_string();
    let mut val_id = 0;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id) {
        if let Some(&id) = fields.get(&key) {
            val_id = id;
        }
    }

    if val_id == 0 {
        val_id = vm.heap.alloc_string(&key);
    }

    Ok(Some(val_id as u64))

}

fn key_enumeration_state(vm: &Vm, args: &[u32]) -> (u32, usize, usize) {
    let this_id = args.first().copied().unwrap_or(0);
    let (elements_id, cursor) = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => (fields.get("elements").copied().unwrap_or(0), fields.get(crate::vm::FIELD_CURSOR).copied().unwrap_or(0) as usize),
        _ => (0, 0),
    };

    let len = match vm.heap.get(elements_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(items), .. }) => items.len(),
        _ => 0,
    };

    (elements_id, cursor, len)
}

pub(crate) fn key_enumeration_has_more<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let (_, cursor, len) = key_enumeration_state(vm, args);

    Ok(Some(if cursor < len { 1 } else { 0 }))

}

pub(crate) fn key_enumeration_next<'a, 'b>(vm: &'a mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let (elements_id, cursor, _) = key_enumeration_state(vm, args);
    let item = match vm.heap.get(elements_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(items), .. }) => items.get(cursor).copied(),
        _ => None,
    };

    match item {
        Some(item_id) => {
            if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
                fields.insert(crate::vm::FIELD_CURSOR.to_string(), (cursor + 1) as u32);
            }

            Ok(Some(item_id as u64))
        }
        None => Err("java.util.NoSuchElementException".to_string()),
    }

}

pub(crate) fn collection_is_empty<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
    Ok(Some(if collection_size(&mut *call.vm, call.identity, call.args, call.state)? == Some(0) { 1 } else { 0 }))

}

pub(crate) fn deque_poll_first<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
    list_remove_first(&mut *call.vm, call.identity, call.args, call.state)

}

pub(crate) fn deque_poll_last<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
    list_remove_last(&mut *call.vm, call.identity, call.args, call.state)

}

pub(crate) fn deque_peek_first<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, this_id, DEQUE_RECEIVERS)?;

    }
    Ok(Some(vm.heap.coll_get(this_id, 0).unwrap_or(0) as u64))

}

pub(crate) fn deque_peek_last<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, this_id, DEQUE_RECEIVERS)?;

    }
    let len = vm.heap.coll_len(this_id).unwrap_or(0);
    if len == 0 {
        return Ok(Some(0));
    }

    Ok(Some(vm.heap.coll_get(this_id, len - 1).unwrap_or(0) as u64))

}

pub(crate) fn bit_set_set<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, this_id, BIT_SET_RECEIVERS)?;

    }
    let from = args.get(1).copied().unwrap_or(0) as i32;
    if from < 0 {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

    if args.len() == 2 {
        bit_set_write(vm, this_id, from as usize, true);
        return Ok(None);
    }

    bit_set_write(vm, this_id, from as usize, args.get(2).copied().unwrap_or(0) != 0);
    Ok(None)

}

pub(crate) fn bit_set_set_range<'a, 'b>(vm: &'a mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
        let mut call_owned = crate::native::call::NativeCall::with_state(vm, identity, args, state);
        let call = &mut call_owned;
        let vm = &mut *call.vm;
        let args = call.args;
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    if !(call.state >> 32 & 1 != 0) {

        check_receiver(vm, this_id, BIT_SET_RECEIVERS)?;

    }
    let from = args.get(1).copied().unwrap_or(0) as i32;
    let to = args.get(2).copied().unwrap_or(0) as i32;
    if from < 0 || to < from {
        return Err("java.lang.IndexOutOfBoundsException".to_string());
    }

    if to as i64 - from as i64 > 16 * 1024 * 1024 {
        return Err("java.lang.OutOfMemoryError: BitSet range too large".to_string());
    }

    for bit_idx in from as usize..to as usize {
        bit_set_write(vm, this_id, bit_idx, true);
    }

    Ok(None)

}

fn bit_set_write(vm: &mut Vm, this_id: u32, bit_idx: usize, value: bool) {
    let word_idx = bit_idx / 32;
    let bit_off = bit_idx % 32;
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        let key = format!("word_{}", word_idx);
        let word = fields.get(&key).copied().unwrap_or(0);
        if value {
            fields.insert(key, word | (1 << bit_off));
            let cur_len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
            fields.insert(crate::vm::FIELD_WORDS_LEN.to_string(), cur_len.max(word_idx + 1) as u32);
        } else {
            fields.insert(key, word & !(1 << bit_off));
        }
    }
}
