pub mod base64;
pub mod concurrent;
pub mod zip;
mod properties;
use properties::*;
mod manifest;
use manifest::*;
mod uuid;
use uuid::*;
mod random_log;
use random_log::*;
mod regex;
use regex::*;
mod optional;
use optional::*;
mod calendar;
pub(crate) use calendar::*;
mod locale_jar;
use locale_jar::*;
mod streams;
use streams::*;
mod tostring;
pub(crate) use tostring::*;

use crate::interp::{invoke_instance_method, invoke_instance_method_sig};
use crate::native::invoke_native;
use super::bodies::{check_receiver_unless_exact, is_unmodifiable_receiver, resolve_view_id, ARRAY_LIST_RECEIVERS, BIT_SET_RECEIVERS, DEQUE_RECEIVERS, LIST_RECEIVERS, MAP_RECEIVERS, SET_RECEIVERS};
use crate::vm::{ArrayData, CollState, DalvikObject, InstanceFields, NativeResource, Vm};
use super::common::{field_u32, get_file_path, object_hash, objects_equal, set_field};
use super::call::NativeCall;
use crate::native::common::clean_class_name;

// The map family for the shared isEmpty/clear implementations. One
// list drives both methods; the per-method match-arm copies had
// already drifted (clear omitted AbstractMap, so that receiver fell
// through to the unimplemented fallback).
const MAP_CLASSES: &[&str] = &[
    "java/util/Properties",
    "java/util/Map",
    "java/util/AbstractMap",
    "java/util/SortedMap",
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


pub(crate) fn compare_objects(vm: &mut Vm, comp_id: u32, a: u32, b: u32) -> std::cmp::Ordering {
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

// JDK Arrays range contract: from > to is IllegalArgumentException,
// a range outside the array is ArrayIndexOutOfBoundsException. The
// clamping helpers below only run after this check passes.
fn check_array_range(from: i32, to: i32, len: usize) -> Option<String> {
    if from > to {
        return Some(format!("java.lang.IllegalArgumentException: fromIndex({from}) > toIndex({to})"));
    }

    if from < 0 || to as usize > len {
        return Some("java.lang.ArrayIndexOutOfBoundsException".to_string());
    }

    None
}

fn array_range(len: usize, from: usize, to: usize) -> std::ops::Range<usize> {
    let start = from.min(len);
    start..to.min(len).max(start)
}

fn fill_slice<T: Copy>(values: &mut [T], from: usize, to: usize, val: T) {
    let range = array_range(values.len(), from, to);
    values[range].fill(val);
}

fn sort_slice_by<T, F: FnMut(&T, &T) -> std::cmp::Ordering>(values: &mut [T], from: usize, to: usize, cmp: F) {
    let range = array_range(values.len(), from, to);
    values[range].sort_unstable_by(cmp);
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
    if let Ok(cache) = vm.dex_receiver_cache.try_borrow()
        && let Some(&hit) = cache.get(&(class_name, "\0listSort")) {
        return hit;
    }
    let hit = vm.dex_files.iter().any(|dex| dex.find_class(descriptor.as_ref()).is_some())
        && matches!(vm.find_method(class_name, crate::vm::METHOD_GET, Some("(I)Ljava/lang/Object;")), Some((_, method, _)) if method.code.is_some())
        && matches!(vm.find_method(class_name, "set", Some("(ILjava/lang/Object;)Ljava/lang/Object;")), Some((_, method, _)) if method.code.is_some());
    if let Ok(mut cache) = vm.dex_receiver_cache.try_borrow_mut() {
        cache.insert((class_name, "\0listSort"), hit);
    }
    hit
}

pub(crate) fn sort_list(vm: &mut Vm, list_id: u32, comp_id: u32) -> Result<(), String> {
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
            // Native-backed entries are authoritative. An empty
            // native state proves nothing: native arms such as
            // AbstractMap hashCode ensure_map on any receiver, and
            // that must not reclassify a dex map implementation.
            if fields.coll_len() > 0 {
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

    if let Ok(cache) = vm.dex_receiver_cache.try_borrow()
        && let Some(&hit) = cache.get(&(class_name, "\0entrySet")) {
        return hit;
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

    if let Ok(cache) = vm.dex_receiver_cache.try_borrow()
        && let Some(&hit) = cache.get(&(class_name, name)) {
        return hit;
    }

    let hit = vm.find_method(class_name, name, None).is_some();

    if let Ok(mut cache) = vm.dex_receiver_cache.try_borrow_mut() {
        cache.insert((class_name, name), hit);
    }

    hit
}

pub(crate) fn get_collection_items(vm: &mut Vm, coll_id: u32) -> Vec<u32> {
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

            if let (Some(hash), Some(candidate_hash)) = (target_hash, vm.heap.string_hash_cached(val))
                && hash != candidate_hash {
                continue;
            }

            let matched = match vm.heap.get(val) {
                Some(DalvikObject::String(s)) => {
                    let bytes = s.as_bytes();
                    bytes.len() == target_bytes.len()
                        && target_suffix.is_none_or(|suffix| u64::from_ne_bytes(bytes[bytes.len() - 8..].try_into().unwrap()) == suffix)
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

    vm.heap.coll(this_id).is_some_and(|coll| coll.synced_map == map_id && coll.synced_version == map_coll.version)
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
    if vm.heap.coll(this_id).is_some_and(|coll| same_id_set(&coll.elems, &keys)) {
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
        if !vm.heap.coll(this_id).is_some_and(|c| c.elems == vals) {
            vm.heap.coll_replace(this_id, &vals);
        }
    } else if kind == 1 {
        let keys: Vec<u32> = pairs.iter().map(|&(k, _)| k).collect();
        if !vm.heap.coll(this_id).is_some_and(|coll| same_id_set(&coll.elems, &keys)) {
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


// A subList view is backed by its parent list: refresh the window
// from the parent before each operation and write mutations back
// after, the same shape as the descending-map view above. The
// stored length is the window size at last sync, so a write-back
// splices exactly that segment of the parent.
fn sublist_owner(vm: &Vm, id: u32) -> Option<(u32, usize, usize)> {
    match vm.heap.get(id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let owner = fields.get("sublist_owner").copied().unwrap_or(0);
            if owner == 0 {
                None
            } else {
                Some((owner, fields.get("sublist_from").copied().unwrap_or(0) as usize, fields.get("sublist_len").copied().unwrap_or(0) as usize))
            }
        }
        _ => None,
    }
}

fn sync_sublist_view(vm: &mut Vm, view_id: u32) {
    let Some((owner, from, _)) = sublist_owner(vm, view_id) else {
        return;
    };

    sync_sublist_view(vm, owner);
    let parent = vm.heap.coll_elems(owner).unwrap_or_default();
    let window: Vec<u32> = parent.iter().skip(from).take(sublist_owner(vm, view_id).map(|(_, _, len)| len).unwrap_or(0)).copied().collect();

    vm.heap.coll_replace(view_id, &window);
}

fn write_sublist_view(vm: &mut Vm, view_id: u32, owner: u32, from: usize, old_len: usize) {

    let window = vm.heap.coll_elems(view_id).unwrap_or_default();
    let mut parent = vm.heap.coll_elems(owner).unwrap_or_default();
    let start = from.min(parent.len());
    let end = (from + old_len).min(parent.len());

    parent.splice(start..end, window.iter().copied());
    vm.heap.coll_replace(owner, &parent);
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(view_id) {
        fields.insert("sublist_owner".to_string(), owner);
        fields.insert("sublist_from".to_string(), from as u32);
        fields.insert("sublist_len".to_string(), window.len() as u32);
    }

    if let Some((grand, gfrom, glen)) = sublist_owner(vm, owner) {
        write_sublist_view(vm, owner, grand, gfrom, glen);
    }
}

pub fn invoke(ctx: &mut NativeCall, sub: u8) -> Option<Result<Option<u64>, String>> {
    let raw_id = ctx.raw_this();
    let is_descending_view = !ctx.is_static && descending_view_owner(ctx.vm, raw_id).is_some();

    if is_descending_view {
        sync_descending_view(ctx.vm, raw_id);
    }

    // Capture the window before the operation: clear wipes extra
    // fields, including the owner link the write-back needs.
    let sublist = if ctx.is_static { None } else { sublist_owner(ctx.vm, raw_id) };
    if sublist.is_some() {
        sync_sublist_view(ctx.vm, raw_id);
    }

    let result = invoke_inner(ctx, sub);

    if let Some((owner, from, old_len)) = sublist
        && matches!(ctx.method, "set" | "add" | "addAll" | "remove" | "removeAll" | "retainAll" | "removeIf" | "clear" | "sort" | "replaceAll")
    {
        write_sublist_view(ctx.vm, raw_id, owner, from, old_len);
    }

    if is_descending_view && matches!(ctx.method, "put" | "putAll" | "putIfAbsent" | "remove" | "clear" | "replace" | "replaceAll" | "compute" | "computeIfAbsent" | "computeIfPresent" | "merge" | "pollFirstEntry" | "pollLastEntry") {
        write_descending_view(ctx.vm, raw_id);
    }

    result
}

// Concurrent maps reject null keys and values in every operation
// that takes them, whichever declaring identity reached the body:
// a ConcurrentHashMap used through the Map interface is still a
// ConcurrentHashMap. Receiver class decides, not declaring class.
fn is_concurrent_map_receiver(vm: &Vm, this_id: u32) -> bool {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => matches!(clean_class_name(class_name), "java/util/concurrent/ConcurrentHashMap" | "java/util/concurrent/ConcurrentSkipListMap"),
        _ => false,
    }
}

fn check_concurrent_map_nulls(vm: &Vm, this_id: u32, key_id: u32, val_id: Option<u32>) -> Result<(), String> {
    if is_concurrent_map_receiver(vm, this_id) && (key_id == 0 || val_id == Some(0)) {
        return Err("java.lang.NullPointerException".to_string());
    }
    Ok(())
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


    // JDK abstract collection methods are defined by delegation to
    // virtual methods: AbstractQueue.add calls offer, AbstractMap
    // .putAll calls put, AbstractCollection.addAll/containsAll/
    // removeAll call add/contains/remove. When the receiver is a dex
    // class overriding the delegate, the native arm must not bypass
    // it into native collection state (Guava AccessQueue.add losing
    // its linked list, HashBiMap.putAll losing its inverse map).
    if !ctx.is_static && ctx.args.len() > 1
        && matches!(ctx.class_name(), "java/util/Queue" | "java/util/AbstractQueue" | "java/util/Collection" | "java/util/AbstractCollection" | "java/util/Map" | "java/util/AbstractMap")
    {
        let this_id = ctx.raw_this();
        let receiver_dex = match ctx.vm.heap.get(this_id) {
            Some(DalvikObject::Instance { class_name, .. }) => {
                ctx.vm.dex_files.iter().any(|dex| dex.find_class(class_name).is_some())
            }
            _ => false,
        };
        if receiver_dex {
            match ctx.method {
                crate::vm::METHOD_ADD if ctx.args.len() == 2 && has_dex_method(ctx.vm, this_id, "offer") => {
                    let item = ctx.arg(1);
                    return Some(match invoke_instance_method(ctx.vm, this_id, "offer", &[item]) {
                        Ok(0) => Err("java.lang.IllegalStateException: Queue full".to_string()),
                        Ok(_) => Ok(Some(1)),
                        Err(e) => Err(e),
                    });
                }
                "putAll" if has_dex_method(ctx.vm, this_id, crate::vm::METHOD_PUT) => {
                    let source = ctx.arg(1);
                    if source == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    let entries = match source_map_entries(ctx.vm, source) {
                        Ok(entries) => entries,
                        Err(e) => return Some(Err(e)),
                    };
                    for (key, value) in entries {
                        if let Err(e) = invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_PUT, &[key, value]) {
                            return Some(Err(e));
                        }
                    }
                    return Some(ctx.ok_void());
                }
                "addAll" if has_dex_method(ctx.vm, this_id, crate::vm::METHOD_ADD) => {
                    let items = get_collection_items(ctx.vm, ctx.arg(1));
                    let mut changed = false;
                    for item in items {
                        match invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_ADD, &[item]) {
                            Ok(v) => changed |= v != 0,
                            Err(e) => return Some(Err(e)),
                        }
                    }
                    return Some(ctx.ok_bool(changed));
                }
                "containsAll" if has_dex_method(ctx.vm, this_id, "contains") => {
                    let items = get_collection_items(ctx.vm, ctx.arg(1));
                    for item in items {
                        match invoke_instance_method(ctx.vm, this_id, "contains", &[item]) {
                            Ok(0) => return Some(ctx.ok_bool(false)),
                            Ok(_) => {}
                            Err(e) => return Some(Err(e)),
                        }
                    }
                    return Some(ctx.ok_bool(true));
                }
                "removeAll" if has_dex_method(ctx.vm, this_id, crate::vm::METHOD_REMOVE) => {
                    let items = get_collection_items(ctx.vm, ctx.arg(1));
                    let mut changed = false;
                    for item in items {
                        match invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_REMOVE, &[item]) {
                            Ok(v) => changed |= v != 0,
                            Err(e) => return Some(Err(e)),
                        }
                    }
                    return Some(ctx.ok_bool(changed));
                }
                _ => {}
            }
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
    // SAFETY: identity is a local that lives until invoke returns and every arm runs inside that scope.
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
        ("java/util/concurrent/ConcurrentLinkedQueue", "<init>") => {
            let this_id = ctx.this();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.set_coll_len(0_usize);
            }
            if ctx.args.len() > 1 {
                let coll_id = ctx.arg(1);
                if coll_id == 0 {
                    return Some(Err("java.lang.NullPointerException".to_string()));
                }
                for elem in get_collection_items(ctx.vm, coll_id) {
                    if elem == 0 {
                        return Some(Err("java.lang.NullPointerException".to_string()));
                    }
                    if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        let size = fields.coll_len();
                        fields.set_elem(size, elem);
                        fields.set_coll_len(size + 1);
                    }
                }
            }
            Some(Ok(None))
        }

        ("java/util/concurrent/ConcurrentLinkedQueue", "contains")
        | ("java/util/concurrent/ConcurrentLinkedQueue", crate::vm::METHOD_CLEAR) => {
            let this_id = ctx.this();
            if ctx.method == crate::vm::METHOD_CLEAR {
                if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                    fields.set_coll_len(0_usize);
                }
                return Some(Ok(None));
            }
            let elem = ctx.arg(1);
            let found = elem != 0 && ctx.vm.heap.coll_elems(this_id).unwrap_or_default().iter().any(|&id| objects_equal(ctx.vm, id, elem));
            Some(ctx.ok_bool(found))
        }

        ("java/util/concurrent/ConcurrentLinkedQueue", "peek")
        | ("java/util/concurrent/ConcurrentLinkedQueue", "element") => {
            let this_id = ctx.this();
            let head = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) if fields.coll_len() > 0 => fields.elem_ref(0).copied().unwrap_or(0),
                _ => 0,
            };
            if head == 0 && ctx.method == "element" {
                return Some(Err("java.util.NoSuchElementException".to_string()));
            }
            Some(Ok(Some(head as u64)))
        }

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
                    if ctx.method == "remove"
                        && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                        let size = fields.coll_len();
                        for i in 1..size {
                            let next = fields.elem_ref(i).copied().unwrap_or(0);
                            fields.set_elem(i - 1, next);
                        }
                        fields.remove_elem(size - 1);
                        fields.set_coll_len(size - 1);
                    }
                    Some(Ok(Some(val as u64)))
                }
            }
        }

        ("android/util/Log", _) | ("java/util/Random", _) => random_invoke(clean, ctx),

        ("java/util/regex/Pattern", _) | ("java/util/regex/Matcher", _) => regex_invoke(clean, ctx),

        ("java/util/UUID", _) => uuid_invoke(ctx),

        ("java/util/Calendar", _) | ("java/util/Date", _) | ("java/util/GregorianCalendar", _) | ("java/util/TimeZone", _) => calendar_invoke(clean, ctx),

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
                fields.set_coll_len(0_usize);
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
            set_field(ctx.vm, this_id, "empty_value", empty_value);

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
                fields.set_coll_len(0_usize);
            }

            if ctx.args.len() > 1 {
                let arg = ctx.arg(1);
                if arg != 0 {
                    let arg_class = match ctx.vm.heap.get(arg) {
                        Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                        _ => "",
                    };

                    // Dispatch on the constructor signature, never on
                    // the argument class name: a guest map class whose
                    // name merely contains TreeMap is still a guest
                    // map whose entries live in dex code.
                    if ctx.sig.unwrap_or("").contains("Comparator") {
                        set_field(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR, arg);
                    } else {
                        if matches!(arg_class, "Ljava/util/TreeMap;" | "Ljava/util/concurrent/ConcurrentSkipListMap;") {
                            let inherited = field_u32(ctx.vm, arg, crate::vm::FIELD_COMPARATOR);
                            if inherited != 0 {
                                set_field(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR, inherited);
                            }
                        }
                        let pairs = match source_map_entries(ctx.vm, arg) {
                            Ok(entries) => entries,
                            Err(e) => return Some(Err(e)),
                        };
                        for (k, v) in pairs {
                            ctx.vm.map_put(this_id, k, v);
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
            if let Err(e) = check_concurrent_map_nulls(ctx.vm, this_id, key_id, Some(val_id)) {
                return Some(Err(e));
            }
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
            if let Err(e) = check_concurrent_map_nulls(ctx.vm, this_id, ctx.arg(1), None) {
                return Some(Err(e));
            }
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
            if let Err(e) = check_concurrent_map_nulls(ctx.vm, this_id, ctx.arg(1), None) {
                return Some(Err(e));
            }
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
            if let Err(e) = check_concurrent_map_nulls(ctx.vm, this_id, ctx.arg(1), None) {
                return Some(Err(e));
            }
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
            if ctx.args.len() > 2 {
                return Some(map_replace_remove(ctx.vm, ctx.raw_this(), ctx.this(), "remove", ctx.arg(1), ctx.arg(2), None));
            }
            if let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            let this_id = ctx.this();
            if let Err(e) = check_concurrent_map_nulls(ctx.vm, this_id, ctx.arg(1), None) {
                return Some(Err(e));
            }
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


        ("java/util/concurrent/ConcurrentHashMap" | "java/util/concurrent/ConcurrentSkipListMap" | "java/util/concurrent/ConcurrentMap" | "java/util/HashMap" | "java/util/LinkedHashMap" | "java/util/WeakHashMap" | "java/util/IdentityHashMap" | "java/util/TreeMap" | "java/util/EnumMap" | "java/util/Hashtable" | "java/util/SortedMap" | "java/util/NavigableMap" | "java/util/AbstractMap" | "java/util/Map", "replace") =>
        {
            let new_val = if ctx.args.len() > 3 { Some(ctx.arg(3)) } else { None };
            Some(map_replace_remove(ctx.vm, ctx.raw_this(), ctx.this(), "replace", ctx.arg(1), ctx.arg(2), new_val))
        }

        ("java/util/concurrent/ConcurrentHashMap", crate::vm::METHOD_REMOVE)
        | ("java/util/concurrent/ConcurrentMap", crate::vm::METHOD_REMOVE) if ctx.args.len() > 2 => {
            Some(map_replace_remove(ctx.vm, ctx.raw_this(), ctx.this(), "remove", ctx.arg(1), ctx.arg(2), None))
        }

        ("java/util/concurrent/ConcurrentHashMap", "mappingCount")
        | ("java/util/concurrent/ConcurrentHashMap", "forEachKey")
        | ("java/util/concurrent/ConcurrentHashMap", "forEachValue")
        | ("java/util/concurrent/ConcurrentHashMap", "forEachEntry")
        | ("java/util/concurrent/ConcurrentHashMap", "search")
        | ("java/util/concurrent/ConcurrentHashMap", "searchKeys")
        | ("java/util/concurrent/ConcurrentHashMap", "searchValues")
        | ("java/util/concurrent/ConcurrentHashMap", "searchEntries")
        | ("java/util/concurrent/ConcurrentHashMap", "reduce")
        | ("java/util/concurrent/ConcurrentHashMap", "reduceKeys")
        | ("java/util/concurrent/ConcurrentHashMap", "reduceValues")
        | ("java/util/concurrent/ConcurrentHashMap", "reduceEntries") => Some(chm_bulk(ctx)),

        ("java/util/concurrent/ConcurrentHashMap" | "java/util/concurrent/ConcurrentSkipListMap" | "java/util/HashMap" | "java/util/LinkedHashMap" | "java/util/WeakHashMap" | "java/util/IdentityHashMap" | "java/util/TreeMap" | "java/util/EnumMap" | "java/util/Hashtable" | "java/util/SortedMap" | "java/util/NavigableMap" | "java/util/AbstractMap" | "java/util/Map", "containsValue") =>
        {
            let this_id = ctx.this();
            let needle = ctx.arg(1);
            if let Err(e) = check_concurrent_map_nulls(ctx.vm, this_id, needle, None) {
                return Some(Err(e));
            }
            let pairs: Vec<(u32, u32)> = if is_dex_map_receiver(ctx.vm, this_id) {
                match dex_map_entries(ctx.vm, this_id) {
                    Ok(entries) => entries,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                ctx.vm.ensure_map(this_id);
                ctx.vm.heap.map_entries(this_id)
            };
            let found = pairs.iter().any(|&(_, v)| objects_equal(ctx.vm, v, needle));
            Some(ctx.ok_bool(found))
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
            if ctx.args.len() > 2 {
                return Some(chm_bulk(ctx));
            }
            let this_id = ctx.this();
            let consumer_id = ctx.arg(1);
            if consumer_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }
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

        ("java/util/Optional", _) | ("java/util/OptionalInt", _) | ("java/util/OptionalLong", _) | ("java/util/OptionalDouble", _) => optional_invoke(clean, ctx),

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
            fields.set_coll_len(1_usize);
            fields.set_elem(0, item);
            fields.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields,
            });

            Some(Ok(Some(id as u64)))
        }

        ("java/util/Collections", "singleton") => {
            let item = ctx.this();
            let mut fields = crate::vm::InstanceFields::default();
            fields.set_coll_len(1_usize);
            fields.set_elem(0, item);
            fields.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);

            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/HashSet;"),
                fields,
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
                    if let Ok(r) = invoke_instance_method(ctx.vm, coll_id, crate::vm::METHOD_ADD, &[e])
                        && r != 0 {
                        added = true;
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
                if let Err(e) = check_concurrent_map_nulls(ctx.vm, this_id, k, Some(v)) {
                    return Some(Err(e));
                }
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
                sfields.set_elem(n, *v);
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

        ("java/util/Map$Entry", "setValue") => {
            let this_id = ctx.this();
            if this_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let new_val = ctx.arg(1);
            let (old_val, map_id, key_id) = match ctx.vm.heap.get_mut(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => {
                    let (kid, old, mid) = fields.entry_parts();
                    fields.insert(crate::vm::FIELD_VALUE.to_string(), new_val);
                    if fields.get("_entry_value").is_some() {
                        fields.insert("_entry_value".to_string(), new_val);
                    }
                    (old, mid, kid)
                }
                _ => return Some(Err("java.lang.NullPointerException".to_string())),
            };

            if map_id != 0 {
                ctx.vm.map_put(map_id, key_id, new_val);
            }

            Some(Ok(Some(old_val as u64)))
        }

        ("java/util/Map$Entry", crate::vm::METHOD_TO_STRING) => {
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

        ("java/util/Map$Entry", crate::vm::METHOD_HASH_CODE) => {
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

        ("java/util/jar/Attributes", _) | ("java/util/jar/Attributes$Name", _) => jar_invoke(clean, ctx),

        ("java/util/jar/Manifest", _) => manifest_invoke(ctx),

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
                            Some(DalvikObject::Array { data: crate::vm::ArrayData::Object(items), .. }) => {
                                elems.extend(items.iter().copied());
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
                        let class_id = ctx.vm.get_or_create_class_object(class_name);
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
                    if let Some(&first) = members.first()
                        && let Some(DalvikObject::Instance { class_name, .. }) = ctx.vm.heap.get(first) {
                        let class_name = *class_name;
                        let class_id = ctx.vm.get_or_create_class_object(class_name);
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
            if item_id == 0 && matches!(ctx.class_name(), "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet" | "java/util/EnumSet" | "java/util/concurrent/ConcurrentLinkedQueue") {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let is_set = ctx.class_name().contains("Set") || ctx.vm.heap.coll_is_set(this_id);
            if is_set {
                let added = ctx.vm.set_add(this_id, item_id);
                if matches!(ctx.class_name(), "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") && !ctx.vm.heap.coll(this_id).is_some_and(|coll| coll.sorted) {
                    let comp_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR);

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
                let comp_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR);

                if let Err(e) = sort_list(ctx.vm, this_id, comp_id) {
                    return Some(Err(e));
                }
            }

            Some(Ok(Some(1)))
        }

        ("java/util/ArrayList", "ensureCapacity")
        | ("java/util/Vector", "ensureCapacity")
        | ("java/util/ArrayList", "trimToSize")
        | ("java/util/Vector", "trimToSize") => {
            // Capacity is not observable through the List API; the
            // native storage grows on demand.
            Some(ctx.ok_void())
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
                fields.set_coll_len(0_usize);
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
                set_field(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR, arg);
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

                        let clean_class = clean_class_name(coll_class).to_string();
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

                        let iter_clean = clean_class_name(iter_class).to_string();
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

                    if matches!(ctx.class_name(), "java/util/HashSet" | "java/util/LinkedHashSet" | "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") {
                        for val in items_to_add {
                            if val == 0 && matches!(ctx.class_name(), "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") {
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
                fields.set_coll_len(0_usize);
            }

            if ctx.shorty.starts_with("VL") && ctx.args.len() > 1 {
                let coll_id = ctx.arg(1);
                if coll_id != 0 {
                    let mut items_to_add = get_collection_items(ctx.vm, coll_id);
                    if items_to_add.is_empty() && !collection_is_backed(ctx.vm, coll_id)
                        && let Ok(iter_id) = invoke_instance_method(ctx.vm, coll_id, crate::vm::METHOD_ITERATOR, &[]) {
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
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id)
                && fields.coll_len() as u32 > 0 {
                return Some(Ok(Some(fields.elem_ref(0).copied().unwrap_or(0) as u64)));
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

                let clean_class = clean_class_name(coll_class).to_string();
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

                let iter_clean = clean_class_name(iter_class).to_string();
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

                if matches!(ctx.class_name(), "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") && !ctx.vm.heap.coll(this_id).is_some_and(|coll| coll.sorted) {
                    let comp_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR);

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
                        if let Some(&v) = fields.elem_ref(i) {
                            fields.set_elem(i + k, v);
                        }
                    }

                    for (i, val) in items_to_add.into_iter().enumerate() {
                        fields.set_elem(idx + i, val);
                    }

                    fields.set_coll_len(((size + k) as u32) as usize);
                } else {
                    let mut cur = size;
                    for val in items_to_add {
                        fields.set_elem(cur, val);
                        cur += 1;
                    }

                    fields.set_coll_len((cur as u32) as usize);
                }
            }

            if matches!(ctx.class_name(), "java/util/PriorityQueue" | "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") {
                let comp_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR);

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
            let from = ctx.arg(1) as i32;
            let to = ctx.arg(2) as i32;
            let size = match ctx.vm.heap.get(this_id) {
                Some(DalvikObject::Instance { fields, .. }) => fields.coll_len() as i32,
                _ => 0,
            };

            if from < 0 || to > size {
                return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
            }

            if from > to {
                return Some(Err(format!("java.lang.IllegalArgumentException: fromIndex({from}) > toIndex({to})")));
            }

            let mut sub_fields = crate::vm::InstanceFields::default();
            let mut sub_len = 0u32;

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                for i in from..to {
                    if let Some(&val) = fields.elem_ref(i as usize) {
                        sub_fields.set_elem((sub_len) as usize, val);
                        sub_len += 1;
                    }
                }
            }

            sub_fields.set_coll_len((sub_len) as usize);
            sub_fields.insert("sublist_owner".to_string(), this_id);
            sub_fields.insert("sublist_from".to_string(), from as u32);
            sub_fields.insert("sublist_len".to_string(), sub_len);
            if is_unmodifiable(ctx.vm, ctx.raw_this()) {
                sub_fields.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);
            }

            let sub_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/AbstractList$SubList;"),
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

            let entries1 = match source_map_entries(ctx.vm, this_id) {
                Ok(entries) => entries,
                Err(e) => return Some(Err(e)),
            };
            let entries2 = match source_map_entries(ctx.vm, other_id) {
                Ok(entries) => entries,
                Err(e) => return Some(Err(e)),
            };
            let equal = entries1.len() == entries2.len() && entries1.iter().all(|&(k1, v1)| entries2.iter().any(|&(k2, v2)| ctx.vm.key_equals(k1, k2) && ctx.vm.key_equals(v1, v2)));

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

            // Element hash dispatch, not field comparison: a guest
            // element may cache its hash in a field, so equal
            // elements can differ in field state.
            let hash = if ctx.class_name().contains("Map") || ctx.class_name().contains("Hashtable") || ctx.class_name().contains("Properties") {
                let entries = match source_map_entries(ctx.vm, ctx.raw_this()) {
                    Ok(entries) => entries,
                    Err(e) => return Some(Err(e)),
                };
                entries.iter().fold(0i32, |h, &(k, v)| h.wrapping_add((ctx.vm.key_hash(k) ^ ctx.vm.key_hash(v)) as i32)) as u32
            } else if ctx.class_name().contains("Set") {
                get_collection_items(ctx.vm, ctx.raw_this()).iter().fold(0i32, |h, &e| h.wrapping_add(ctx.vm.key_hash(e) as i32)) as u32
            } else {
                get_collection_items(ctx.vm, ctx.raw_this()).iter().fold(1i32, |h, &e| h.wrapping_mul(31).wrapping_add(ctx.vm.key_hash(e) as i32)) as u32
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
                if !ctx.vm.key_equals(v1, v2) {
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

            let elems1 = get_collection_items(ctx.vm, ctx.raw_this());
            let elems2 = get_collection_items(ctx.vm, other_id);
            if elems1.len() != elems2.len() {
                return Some(Ok(Some(0)));
            }

            let mut used = vec![false; elems2.len()];
            for &v1 in &elems1 {
                let mut found = false;
                for (j, &v2) in elems2.iter().enumerate() {
                    if !used[j] && ctx.vm.key_equals(v1, v2) {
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

                if !class_name.starts_with("Ljava/util/") && has_dex_method(ctx.vm, this_id, crate::vm::METHOD_SIZE)
                    && let Ok(size) = invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_SIZE, &[]) {
                    return Some(Ok(Some(size)));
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
                        elems.push(fields.elem_ref(i).copied().unwrap_or(0));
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
                        let removed = fields.elem_ref(idx).copied().unwrap_or(0);
                        for j in idx..size.saturating_sub(1) {
                            let next = fields.elem_ref(j + 1).copied().unwrap_or(0);
                            fields.set_elem(j, next);
                        }

                        fields.remove_elem(size - 1);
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
            if !is_empty_collection(ctx.vm, ctx.raw_this())
                && let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
            }

            let this_id = ctx.this();
            let coll_id = ctx.arg(1);
            // Element equality and hash dispatch to the guest equals
            // and hashCode, as the JDK does. Field comparison misses
            // equal elements whose field state differs, for example a
            // cached hash computed on one side only.
            let items_to_remove = get_collection_items(ctx.vm, coll_id);
            let mut listed_by_hash: crate::hash::InternalMap<u32, Vec<u32>> = crate::hash::InternalMap::default();
            for &item in &items_to_remove {
                let hash = ctx.vm.key_hash(item);
                listed_by_hash.entry(hash).or_default().push(item);
            }

            let mut current = Vec::new();
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                let size = fields.coll_len() as u32;
                for i in 0..size {
                    if let Some(&val) = fields.elem_ref((i) as usize) {
                        current.push(val);
                    }
                }
            }
            if current.is_empty() {
                current = get_collection_items(ctx.vm, this_id);
            }

            let mut kept = Vec::new();
            let mut changed = false;
            for val in current {
                let hash = ctx.vm.key_hash(val);
                let mut listed = false;
                if let Some(items) = listed_by_hash.get(&hash).cloned() {
                    for item in items {
                        if val == item || ctx.vm.key_equals(val, item) {
                            listed = true;
                            break;
                        }
                    }
                }
                let remove = if ctx.method == "retainAll" { !listed } else { listed };
                if remove {
                    changed = true;
                } else {
                    kept.push(val);
                }
            }

            if changed
                && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let old_size = fields.coll_len() as u32 as usize;
                for (i, &val) in kept.iter().enumerate() {
                    fields.set_elem(i, val);
                }

                for i in kept.len()..old_size {
                    fields.remove_elem(i);
                }

                fields.set_coll_len((kept.len() as u32) as usize);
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
            if !is_empty_collection(ctx.vm, ctx.raw_this())
                && let Some(e) = check_modifiable(ctx) {
                return Some(Err(e));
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

                    let clean_class = clean_class_name(pred_class).to_string();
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

            if changed
                && let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                let old_size = fields.coll_len() as u32 as usize;
                for (i, &val) in kept.iter().enumerate() {
                    fields.set_elem(i, val);
                }

                for i in kept.len()..old_size {
                    fields.remove_elem(i);
                }

                fields.set_coll_len((kept.len() as u32) as usize);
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

                if !class_name.starts_with("Ljava/util/") && has_dex_method(ctx.vm, this_id, crate::vm::METHOD_SIZE)
                    && let Ok(size) = invoke_instance_method(ctx.vm, this_id, crate::vm::METHOD_SIZE, &[]) {
                    return Some(Ok(Some(if size == 0 { 1 } else { 0 })));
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

                    if items.len() < arr_len
                        && let Some(DalvikObject::Array {
                        data: ArrayData::Object(obj_ids),
                        ..
                    }) = ctx.vm.heap.get_mut(arr_id)
                    {
                        obj_ids[items.len()] = 0;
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

        ("java/lang/Iterable", crate::vm::METHOD_ITERATOR)
        | ("java/util/List", crate::vm::METHOD_ITERATOR)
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
            if receiver_is(ctx.vm, this_id, "java/util/concurrent/CopyOnWriteArrayList") {
                if start_cursor as usize > ctx.vm.heap.coll_len(this_id).unwrap_or(0) {
                    return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
                }
                return Some(Ok(Some(snapshot_iterator(ctx.vm, this_id, start_cursor))));
            }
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

        ("java/util/Deque", "descendingIterator")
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

            if ctx.vm.find_method(class_name, "listIterator", Some("(I)Ljava/util/ListIterator;")).is_some() {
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

                let view_map_id = field_u32(ctx.vm, target_id, "map_id");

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
                                if let Some(key) = entries.iter().find(|&&(_, v)| v == removed_val).map(|&(k, _)| k)
                                    && let Err(e) = dex_map_remove_entry(ctx.vm, view_map_id, key) {
                                    return Some(Err(e));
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
            // The collection is read when a terminal operation
            // pulls, not when the stream is created.
            let data = crate::vm::StreamData { kind: 3, source: crate::vm::StreamSource::Collection(this_id), ops: Vec::new(), used: false, close_handlers: Vec::new() };
            let id = alloc_data(ctx.vm, data);
            if ctx.method == "parallelStream" {
                ctx.vm.parallel_streams.insert(id);
            }
            Some(Ok(Some(id as u64)))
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
                match drain_stream(ctx.vm, this_id) {
                    Ok((kind, vals)) => {
                        if kind == 3 {
                            vals.into_iter().map(|v| v as u32).collect()
                        } else {
                            vals.into_iter().map(|v| box_value(ctx.vm, kind, v)).collect()
                        }
                    }
                    Err(e) => return Some(Err(e)),
                }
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
            set_field(ctx.vm, this_id, crate::vm::FIELD_WORDS_LEN, 0);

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
                    if let Some(&word) = fields.get(&format!("word_{}", i))
                        && word != 0 {
                        return Some(Ok(Some(0)));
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
                    if let Some(&word) = fields.get(&format!("word_{}", i))
                        && word != 0 {
                        let highest_bit = 31 - word.leading_zeros() as usize;
                        return Some(Ok(Some((i * 32 + highest_bit + 1) as u64)));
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

        ("java/util/BitSet", "and") | ("java/util/BitSet", "xor") | ("java/util/BitSet", "andNot") | ("java/util/BitSet", "intersects") => {
            let this_id = ctx.this();
            let other_id = ctx.arg(1);
            let words_of = |vm: &Vm, id: u32| -> Vec<u32> {
                match vm.heap.get(id) {
                    Some(DalvikObject::Instance { fields, .. }) => {
                        let len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                        (0..len).map(|i| fields.get(&format!("word_{}", i)).copied().unwrap_or(0)).collect()
                    }
                    _ => Vec::new(),
                }
            };
            let mine = words_of(ctx.vm, this_id);
            let other = words_of(ctx.vm, other_id);
            if ctx.method == "intersects" {
                let hit = mine.iter().zip(other.iter()).any(|(a, b)| a & b != 0);
                return Some(Ok(Some(if hit { 1 } else { 0 })));
            }
            let len = mine.len().max(other.len());
            let mut out = Vec::with_capacity(len);
            for i in 0..len {
                let a = mine.get(i).copied().unwrap_or(0);
                let b = other.get(i).copied().unwrap_or(0);
                out.push(match ctx.method {
                    "and" => a & b,
                    "xor" => a ^ b,
                    _ => a & !b,
                });
            }
            while out.last() == Some(&0) {
                out.pop();
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                for (i, w) in out.iter().enumerate() {
                    fields.insert(format!("word_{}", i), *w);
                }
                fields.insert(crate::vm::FIELD_WORDS_LEN.to_string(), out.len() as u32);
            }
            Some(ctx.ok_void())
        }

        ("java/util/BitSet", "previousSetBit") | ("java/util/BitSet", "previousClearBit") => {
            let this_id = ctx.this();
            let from = ctx.arg(1) as i32;
            if from < -1 {
                return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
            }
            if from == -1 {
                return Some(Ok(Some((-1i32) as u32 as u64)));
            }
            let from = from as usize;
            let word_at = |vm: &Vm, i: usize| -> u32 {
                match vm.heap.get(this_id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(&format!("word_{}", i)).copied().unwrap_or(0),
                    _ => 0,
                }
            };
            let start_word = from / 32;
            for i in (0..=start_word).rev() {
                let mut word = word_at(ctx.vm, i);
                if ctx.method == "previousClearBit" {
                    word = !word;
                }
                if i == start_word {
                    let bit_off = from % 32;
                    if bit_off != 31 {
                        word &= (1u32 << (bit_off + 1)) - 1;
                    }
                }
                if word != 0 {
                    let bit = 31 - word.leading_zeros() as usize;
                    return Some(Ok(Some((i * 32 + bit) as u64)));
                }
            }
            Some(Ok(Some((-1i32) as u32 as u64)))
        }

        ("java/util/BitSet", "flip") => {
            let this_id = ctx.this();
            let from = ctx.arg(1) as i32;
            let to = if ctx.args.len() > 2 { ctx.arg(2) as i32 } else { from + 1 };
            if from < 0 || to < from {
                return Some(Err("java.lang.IndexOutOfBoundsException".to_string()));
            }
            if to as i64 - from as i64 > 16 * 1024 * 1024 {
                return Some(Err("java.lang.OutOfMemoryError: BitSet range too large".to_string()));
            }
            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                for bit_idx in from as usize..to as usize {
                    let word_idx = bit_idx / 32;
                    let bit_off = bit_idx % 32;
                    let word = fields.get(&format!("word_{}", word_idx)).copied().unwrap_or(0);
                    fields.insert(format!("word_{}", word_idx), word ^ (1 << bit_off));
                    let cur_len = fields.get(crate::vm::FIELD_WORDS_LEN).copied().unwrap_or(0) as usize;
                    fields.insert(crate::vm::FIELD_WORDS_LEN.to_string(), cur_len.max(word_idx + 1) as u32);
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
                fields: fields_copy,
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

        ("java/util/function/Function", "identity") => {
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
            let target_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_TARGET);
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
            let target_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_TARGET);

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
                fields.set_elem(i, obj_id);
            }

            fields.set_coll_len((n as u32) as usize);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields,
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
                    let a = fields.elem_ref(i).copied().unwrap_or(0);
                    let b = fields.elem_ref(size - 1 - i).copied().unwrap_or(0);
                    fields.set_elem(i, b);
                    fields.set_elem(size - 1 - i, a);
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

            // The constructor signature decides which argument is the
            // comparator and which is the collection. A guest
            // comparator class name need not contain "Comparator" or
            // "Lambda" (obfuscated names do not), and guessing from
            // the name silently drops the comparator.
            let sig = ctx.sig.unwrap_or("");
            if sig.contains("Comparator") {
                comp_id = if ctx.args.len() > 2 { ctx.arg(2) } else if ctx.args.len() > 1 { ctx.arg(1) } else { 0 };
            } else if ctx.args.len() > 1
                && (sig.contains("Collection") || sig.contains("PriorityQueue") || sig.contains("SortedSet"))
            {
                coll_id = ctx.arg(1);
                if sig.contains("SortedSet") {
                    comp_id = field_u32(ctx.vm, coll_id, crate::vm::FIELD_COMPARATOR);
                }
            } else if ctx.sig.is_none() && ctx.args.len() > 1 {
                let arg = ctx.arg(1);
                if let Some(DalvikObject::Instance { class_name, .. }) = ctx.vm.heap.get(arg) {
                    if class_name.contains("Comparator") || class_name.contains("Lambda") {
                        comp_id = arg;
                    } else if class_name.contains("Collection") || class_name.contains("List") || class_name.contains("Set") {
                        coll_id = arg;
                    }
                }
            }

            if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get_mut(this_id) {
                fields.set_coll_len(0_usize);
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
            let comp_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR);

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
                    fields.set_elem(i, val);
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
                        let next = fields.elem_ref(i).copied().unwrap_or(0);
                        fields.set_elem(i - 1, next);
                    }

                    fields.remove_elem(size - 1);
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

        ("java/util/NavigableSet", "lower")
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

        ("java/util/SortedSet", "headSet")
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

        ("java/util/NavigableSet", "descendingSet") => {
            let this_id = ctx.this();
            ctx.vm.ensure_set(this_id);
            let (mut elems, comp_id, class_name) = match (ctx.vm.heap.coll(this_id), ctx.vm.heap.get(this_id)) {
                (Some(coll), Some(DalvikObject::Instance { class_name, .. })) => (coll.elems.clone(), coll.comparator(), *class_name),
                _ => (Vec::new(), 0, "Ljava/util/TreeSet;"),
            };

            elems.reverse();
            // The view orders by the reversed comparator. Keeping the
            // original comparator and reversing the elements is not
            // enough: set_add inserts in comparator order, which
            // sorts the view back to ascending.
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
                let mut wrap = crate::hash::InternalMap::default();
                wrap.insert(crate::vm::FIELD_FIRST.to_string(), comp_id);
                ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/Comparator$ReverseOrder;"),
                    fields: wrap.into(),
                })
            };
            let mut fields = InstanceFields::default();
            if reversed_comp != 0 {
                fields.extra.insert(crate::vm::FIELD_COMPARATOR.to_string(), reversed_comp);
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

        (class, method)
            if matches!(class, "java/util/NavigableMap" | "java/util/TreeMap" | "java/util/concurrent/ConcurrentSkipListMap")
                && matches!(method, "descendingKeySet" | "navigableKeySet") => {
            let this_id = ctx.this();
            ctx.vm.ensure_map(this_id);
            let (keys, comp_id) = match ctx.vm.heap.coll(this_id) {
                Some(coll) => (coll.keys.clone(), coll.comparator()),
                None => (Vec::new(), 0),
            };
            let descending = ctx.method == "descendingKeySet";
            let comp_class = match ctx.vm.heap.get(comp_id) {
                Some(DalvikObject::Instance { class_name, .. }) => *class_name,
                _ => "",
            };
            let set_comp = if !descending {
                comp_id
            } else if comp_id == 0 {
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
                let mut wrap = crate::hash::InternalMap::default();
                wrap.insert(crate::vm::FIELD_FIRST.to_string(), comp_id);
                ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name("Ljava/util/Comparator$ReverseOrder;"),
                    fields: wrap.into(),
                })
            };
            let mut fields = InstanceFields::default();
            if set_comp != 0 {
                fields.extra.insert(crate::vm::FIELD_COMPARATOR.to_string(), set_comp);
            }
            if descending {
                fields.extra.insert(crate::vm::FIELD_DESCENDING_SET.to_string(), 1);
            }
            let set_id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/TreeSet;"),
                fields,
            });
            for key in keys {
                ctx.vm.set_add(set_id, key);
            }
            Some(Ok(Some(set_id as u64)))
        }

        (class, method)
            if matches!(class, "java/util/NavigableMap" | "java/util/TreeMap" | "java/util/concurrent/ConcurrentSkipListMap")
                && matches!(method, "lowerKey" | "higherKey" | "floorKey" | "ceilingKey") => {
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

        ("java/util/SortedMap", "comparator")
        | ("java/util/TreeMap", "comparator")
        | ("java/util/concurrent/ConcurrentSkipListMap", "comparator") => {
            let this_id = ctx.this();
            let comp_id = field_u32(ctx.vm, this_id, crate::vm::FIELD_COMPARATOR);

            Some(Ok(Some(comp_id as u64)))
        }

        ("java/util/NavigableMap", "descendingMap")
        | ("java/util/TreeMap", "descendingMap")
        | ("java/util/concurrent/ConcurrentSkipListMap", "descendingMap") => {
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

        (class, method)
            if matches!(class, "java/util/SortedMap" | "java/util/NavigableMap" | "java/util/TreeMap" | "java/util/concurrent/ConcurrentSkipListMap")
                && matches!(method, "headMap" | "tailMap" | "subMap") => {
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
        | ("java/util/Comparator", "comparingLong")
        | ("java/util/Comparator", "comparingDouble") => {
            let func_id = ctx.arg(0);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("key_extractor".to_string(), func_id);
            if ctx.args.len() > 1 {
                fields.insert("key_comparator".to_string(), ctx.arg(1));
            }

            if ctx.method == "comparingInt" {
                fields.insert("is_int".to_string(), 1);
            } else if ctx.method == "comparingLong" {
                fields.insert("is_long".to_string(), 1);
            } else if ctx.method == "comparingDouble" {
                fields.insert("is_double".to_string(), 1);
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
            let wrapped = if ctx.sig.is_some_and(|sig| sig.contains("Comparator")) { ctx.arg(0) } else { 0 };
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

        ("java/util/Comparator", "reversed") => {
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
                let wrapped = field_u32(ctx.vm, this_id, crate::vm::FIELD_FIRST);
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
            let (func_id, is_int, is_long, is_double, key_comparator) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (
                    fields.get("key_extractor").copied().unwrap_or(0),
                    fields.get("is_int").copied().unwrap_or(0) == 1,
                    fields.get("is_long").copied().unwrap_or(0) == 1,
                    fields.get("is_double").copied().unwrap_or(0) == 1,
                    fields.get("key_comparator").copied().unwrap_or(0),
                )
            } else {
                (0, false, false, false, 0)
            };

            if is_double {
                let ka = match invoke_instance_method(ctx.vm, func_id, "applyAsDouble", &[a]) {
                    Ok(v) => f64::from_bits(v),
                    Err(e) => return Some(Err(e)),
                };
                let kb = match invoke_instance_method(ctx.vm, func_id, "applyAsDouble", &[b]) {
                    Ok(v) => f64::from_bits(v),
                    Err(e) => return Some(Err(e)),
                };
                let res = match ka.total_cmp(&kb) {
                    std::cmp::Ordering::Less => -1i32,
                    std::cmp::Ordering::Equal => 0i32,
                    std::cmp::Ordering::Greater => 1i32,
                };
                return Some(Ok(Some(res as u32 as u64)));
            }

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

            let cmp = compare_objects(ctx.vm, key_comparator, ka, kb);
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
            let wrapped = field_u32(ctx.vm, ctx.this(), crate::vm::FIELD_FIRST);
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
        | ("java/util/Comparator", "thenComparingInt")
        | ("java/util/Comparator", "thenComparingLong")
        | ("java/util/Comparator", "thenComparingDouble") => {
            let this_id = ctx.this();
            // Mode: 0 comparator, 1 key function, 2 int key, 3 long
            // key, 4 double key. The signature separates the two
            // thenComparing overloads that take one argument, and a
            // key comparator may ride in the second slot.
            let sig = ctx.sig.unwrap_or("");
            let mode = match ctx.method {
                "thenComparingInt" => 2,
                "thenComparingLong" => 3,
                "thenComparingDouble" => 4,
                _ if sig.contains("Ljava/util/function/Function;") => 1,
                _ => 0,
            };
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(crate::vm::FIELD_FIRST.to_string(), this_id);
            fields.insert("second".to_string(), ctx.arg(1));
            fields.insert("mode".to_string(), mode);
            if ctx.args.len() > 2 {
                fields.insert("key_comparator".to_string(), ctx.arg(2));
            }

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
            let (first_id, second_id, mode, key_comparator) = if let Some(DalvikObject::Instance { fields, .. }) = ctx.vm.heap.get(this_id) {
                (
                    fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0),
                    fields.get("second").copied().unwrap_or(0),
                    fields.get("mode").copied().unwrap_or(0),
                    fields.get("key_comparator").copied().unwrap_or(0),
                )
            } else {
                (0, 0, 0, 0)
            };

            let first = compare_objects(ctx.vm, first_id, a, b);
            if first != std::cmp::Ordering::Equal {
                let res = match first {
                    std::cmp::Ordering::Less => -1i32,
                    _ => 1i32,
                };
                return Some(Ok(Some(res as u32 as u64)));
            }
            let second = match mode {
                1 => {
                    let ka = match invoke_instance_method(ctx.vm, second_id, "apply", &[a]) {
                        Ok(v) => v as u32,
                        Err(e) => return Some(Err(e)),
                    };
                    let kb = match invoke_instance_method(ctx.vm, second_id, "apply", &[b]) {
                        Ok(v) => v as u32,
                        Err(e) => return Some(Err(e)),
                    };
                    compare_objects(ctx.vm, key_comparator, ka, kb)
                }
                2 => {
                    let ka = match invoke_instance_method(ctx.vm, second_id, "applyAsInt", &[a]) {
                        Ok(v) => v as i32,
                        Err(e) => return Some(Err(e)),
                    };
                    let kb = match invoke_instance_method(ctx.vm, second_id, "applyAsInt", &[b]) {
                        Ok(v) => v as i32,
                        Err(e) => return Some(Err(e)),
                    };
                    ka.cmp(&kb)
                }
                3 => {
                    let ka = match invoke_instance_method(ctx.vm, second_id, "applyAsLong", &[a]) {
                        Ok(v) => v as i64,
                        Err(e) => return Some(Err(e)),
                    };
                    let kb = match invoke_instance_method(ctx.vm, second_id, "applyAsLong", &[b]) {
                        Ok(v) => v as i64,
                        Err(e) => return Some(Err(e)),
                    };
                    ka.cmp(&kb)
                }
                4 => {
                    let ka = match invoke_instance_method(ctx.vm, second_id, "applyAsDouble", &[a]) {
                        Ok(v) => f64::from_bits(v),
                        Err(e) => return Some(Err(e)),
                    };
                    let kb = match invoke_instance_method(ctx.vm, second_id, "applyAsDouble", &[b]) {
                        Ok(v) => f64::from_bits(v),
                        Err(e) => return Some(Err(e)),
                    };
                    ka.total_cmp(&kb)
                }
                _ => compare_objects(ctx.vm, second_id, a, b),
            };
            let res = match second {
                std::cmp::Ordering::Less => -1i32,
                std::cmp::Ordering::Equal => 0i32,
                std::cmp::Ordering::Greater => 1i32,
            };
            Some(Ok(Some(res as u32 as u64)))
        }

        ("java/util/List", "of") => {
            let elems = if ctx.sig.unwrap_or("").starts_with("([") {
                object_array_elems(ctx.vm, ctx.arg(0))
            } else {
                ctx.args.to_vec()
            };

            if elems.contains(&0) {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let mut fields = crate::vm::InstanceFields::default();
            for (i, &val) in elems.iter().enumerate() {
                fields.set_elem(i, val);
            }

            fields.set_coll_len((elems.len() as u32) as usize);
            fields.insert(crate::vm::FIELD_UNMODIFIABLE.to_string(), 1);
            let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
                fields,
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
                    let id = alloc_stream(ctx.vm, slice);
                    Some(Ok(Some(id as u64)))
                }

                Some(DalvikObject::Array { data: ArrayData::Int(ints), .. }) => {
                    let (from, to) = if ctx.args.len() >= 3 {
                        (ctx.arg(1) as usize, ctx.arg(2) as usize)
                    } else {
                        (0, ints.len())
                    };

                    let slice: Vec<u64> = ints.get(from..to).unwrap_or(&[]).iter().map(|&x| x as u32 as u64).collect();
                    let id = alloc_prim(ctx.vm, 0, slice);
                    Some(Ok(Some(id as u64)))
                }

                Some(DalvikObject::Array { data: ArrayData::Long(longs), .. }) => {
                    let (from, to) = if ctx.args.len() >= 3 {
                        (ctx.arg(1) as usize, ctx.arg(2) as usize)
                    } else {
                        (0, longs.len())
                    };

                    let slice: Vec<u64> = longs.get(from..to).unwrap_or(&[]).iter().map(|&x| x as u64).collect();
                    let id = alloc_prim(ctx.vm, 1, slice);
                    Some(Ok(Some(id as u64)))
                }

                Some(DalvikObject::Array { data: ArrayData::Double(doubles), .. }) => {
                    let (from, to) = if ctx.args.len() >= 3 {
                        (ctx.arg(1) as usize, ctx.arg(2) as usize)
                    } else {
                        (0, doubles.len())
                    };

                    let slice: Vec<u64> = doubles.get(from..to).unwrap_or(&[]).iter().map(|&x| x.to_bits()).collect();
                    let id = alloc_prim(ctx.vm, 2, slice);
                    Some(Ok(Some(id as u64)))
                }

                _ => {
                    let id = alloc_stream(ctx.vm, Vec::new());
                    Some(Ok(Some(id as u64)))
                }
            }
        }

        ("java/util/AbstractCollection", crate::vm::METHOD_TO_STRING)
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

        ("java/util/Map", crate::vm::METHOD_TO_STRING) => {
            let this_id = ctx.this();
            let entries = if is_dex_map_receiver(ctx.vm, this_id) {
                match dex_map_entries(ctx.vm, this_id) {
                    Ok(entries) => entries,
                    Err(e) => return Some(Err(e)),
                }
            } else {
                map_entries(ctx.vm, this_id)
            };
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
                        ctx.vm.key_hash(elem) as i32
                    };

                    result = result.wrapping_mul(31).wrapping_add(h);
                }
            }

            Some(Ok(Some(result as u32 as u64)))
        }

        ("java/util/Objects", "deepEquals") => {
            let a = ctx.arg(0);
            let b = ctx.arg(1);
            let eq = deep_equals_key(ctx.vm, a, b);
            Some(ctx.ok_bool(eq))
        }

        ("java/util/Objects", "requireNonNull") => {
            if ctx.sig == Some("(Ljava/lang/Object;)Ljava/lang/Object;") || (ctx.sig.is_none() && ctx.args.len() == 1) {
                return Some(objects_require_non_null(&mut *ctx.vm, ctx.identity, ctx.args, ctx.state));
            }

            let obj_id = ctx.arg(0);
            if obj_id == 0 {
                if ctx.sig.is_some_and(|s| s.contains("Supplier")) {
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
            let mut count = 0usize;
            for e in collection_elements(ctx.vm, coll_id) {
                if e == target || ctx.vm.key_equals(e, target) {
                    count += 1;
                }
            }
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
            let eq = deep_equals_key(ctx.vm, a_id, b_id);
            Some(Ok(Some(if eq { 1 } else { 0 })))
        }

        ("java/util/Arrays", "deepHashCode") => {
            Some(Ok(Some(deep_hash_key(ctx.vm, ctx.this()) as u64)))
        }

        ("java/util/Arrays", "fill") => {
            let arr_id = ctx.arg(0);
            if arr_id == 0 {
                return Some(Err("java.lang.NullPointerException".to_string()));
            }

            let (from, to, val_idx) = if ctx.args.len() >= 4 {
                (ctx.arg(1) as i32, ctx.arg(2) as i32, 3)
            } else {
                (0, i32::MAX, 1)
            };

            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data, .. }) => data.len(),
                _ => 0,
            };
            let to = if to == i32::MAX { len as i32 } else { to };
            if let Some(e) = check_array_range(from, to, len) {
                return Some(Err(e));
            }

            let (from, to) = (from as usize, to as usize);

            let val = ctx.arg(val_idx);
            let wide = ctx.arg_u64(val_idx);
            if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get_mut(arr_id) {
                match data {
                    ArrayData::Byte(v) => fill_slice(v, from, to, val as i8),
                    ArrayData::Boolean(v) => fill_slice(v, from, to, val as u8),
                    ArrayData::Char(v) => fill_slice(v, from, to, val as u16),
                    ArrayData::Short(v) => fill_slice(v, from, to, val as i16),
                    ArrayData::Int(v) => fill_slice(v, from, to, val as i32),
                    ArrayData::Long(v) => fill_slice(v, from, to, wide as i64),
                    ArrayData::Float(v) => fill_slice(v, from, to, f32::from_bits(val)),
                    ArrayData::Double(v) => fill_slice(v, from, to, f64::from_bits(wide)),
                    ArrayData::Object(v) => fill_slice(v, from, to, val),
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
                1 => (0, i32::MAX, 0),
                2 => (0, i32::MAX, ctx.arg(1)),
                3 => (ctx.arg(1) as i32, ctx.arg(2) as i32, 0),
                4.. => (ctx.arg(1) as i32, ctx.arg(2) as i32, ctx.arg(3)),
                _ => (0, i32::MAX, 0),
            };

            let len = match ctx.vm.heap.get(arr_id) {
                Some(DalvikObject::Array { data, .. }) => data.len(),
                _ => 0,
            };
            let to = if to == i32::MAX { len as i32 } else { to };
            if let Some(e) = check_array_range(from, to, len) {
                return Some(Err(e));
            }

            let (from, to) = (from as usize, to as usize);

            if let Some(DalvikObject::Array {
                data: ArrayData::Object(obj_ids),
                ..
            }) = ctx.vm.heap.get(arr_id)
            {
                let range = array_range(obj_ids.len(), from, to);
                if !range.is_empty() {
                    let mut slice = obj_ids[range.clone()].to_vec();
                    merge_sort_objects(ctx.vm, comp_id, &mut slice);
                    if let Some(DalvikObject::Array {
                        data: ArrayData::Object(target),
                        ..
                    }) = ctx.vm.heap.get_mut(arr_id)
                    {
                        target[range].copy_from_slice(&slice);
                    }
                }

                return Some(ctx.ok_void());
            }

            if let Some(DalvikObject::Array { data, .. }) = ctx.vm.heap.get_mut(arr_id) {
                match data {
                    ArrayData::Int(v) => sort_slice_by(v, from, to, Ord::cmp),
                    ArrayData::Byte(v) => sort_slice_by(v, from, to, Ord::cmp),
                    ArrayData::Char(v) => sort_slice_by(v, from, to, Ord::cmp),
                    ArrayData::Short(v) => sort_slice_by(v, from, to, Ord::cmp),
                    ArrayData::Long(v) => sort_slice_by(v, from, to, Ord::cmp),
                    ArrayData::Float(v) => sort_slice_by(v, from, to, |a, b| crate::native::common::java_float_cmp(*a, *b)),
                    ArrayData::Double(v) => sort_slice_by(v, from, to, |a, b| crate::native::common::java_double_cmp(*a, *b)),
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

        ("java/util/Locale", _) | ("java/util/ResourceBundle", _) | ("java/util/ResourceBundle$KeyEnumeration", _) => locale_invoke(clean, ctx),

        ("java/util/Spliterator", _) | ("java/util/Spliterators", _) | ("java/util/IntSummaryStatistics", _) | ("java/util/LongSummaryStatistics", _) | ("java/util/DoubleSummaryStatistics", _) | ("java/util/stream/BaseStream", _) | ("java/util/stream/Collector", _) | ("java/util/stream/Collectors", _) | ("java/util/stream/DoubleStream", _) | ("java/util/stream/DoubleStream$Builder", _) | ("java/util/stream/IntStream", _) | ("java/util/stream/IntStream$Builder", _) | ("java/util/stream/LongStream", _) | ("java/util/stream/LongStream$Builder", _) | ("java/util/stream/Stream", _) | ("java/util/stream/Stream$Builder", _) | ("java/util/stream/StreamSupport", _) => stream_invoke(clean, ctx),

        _ => None,
    }
}

pub fn enum_constants(vm: &mut Vm, class_id: u32) -> Result<Vec<u32>, String> {
    let class_desc = match vm.heap.get(class_id) {
        Some(DalvikObject::Class(c)) => c.clone(),
        Some(DalvikObject::Instance { class_name, .. }) => class_name.to_string(),
        _ => return Ok(Vec::new()),
    };

    crate::interp::ensure_class_initialized_vm_error(vm, &class_desc).map_err(|e| e.into_message())?;
    let values_id = vm.get_static_field(&class_desc, "$VALUES") as u32;
    if values_id != 0
        && let Some(DalvikObject::Array { data: crate::vm::ArrayData::Object(items), .. }) = vm.heap.get(values_id) {
        return Ok(items.iter().copied().filter(|&id| id != 0).collect());
    }

    let mut field_names: Vec<String> = Vec::new();
    for dex in vm.dex_files.iter() {
        if let Some(def) = dex.find_class(&class_desc) {
            for f in def.static_fields.iter() {
                if let Some((_, fname, ftype)) = dex.get_field(f.field_idx)
                    && ftype == class_desc {
                    field_names.push(fname.to_string());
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

pub(crate) fn iterator_has_next<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn iterator_next<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn iterator_has_previous<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    let cursor = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => fields.iterator_state().2,
        _ => return Ok(Some(0)),
    };

    Ok(Some(if cursor > 0 { 1 } else { 0 }))

}

pub(crate) fn iterator_previous<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn iterator_previous_index<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => {
            let cursor = fields.iterator_state().2 as i32;

            Ok(Some((cursor - 1) as u32 as u64))
        }
        _ => Ok(Some((-1i32) as u32 as u64)),
    }

}

pub(crate) fn iterator_next_index<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);

    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.iterator_state().2 as u64)),
        _ => Ok(Some(0)),
    }

}

// Snapshot iterator for copy-on-write and weakly consistent
// queue receivers: elements are copied at creation, later
// mutation of the backing collection is not visible, and
// iterator mutation is unsupported.
pub(crate) fn snapshot_iterator(vm: &mut Vm, this_id: u32, start_cursor: u32) -> u64 {
    let items = vm.heap.coll_elems(this_id).unwrap_or_default();
    let mut snap_fields = crate::vm::InstanceFields::default();
    snap_fields.set_coll_len(items.len());
    for (i, item) in items.into_iter().enumerate() {
        snap_fields.set_elem(i, item);
    }
    let snap_id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
        fields: snap_fields,
    });
    vm.heap.alloc_with_class_id(DalvikObject::Instance {
        class_name: crate::vm::iterator_class_name(),
        fields: InstanceFields::iterator(snap_id, start_cursor, 0, true),
    }, crate::vm::iterator_class_id()) as u64
}

pub(crate) fn receiver_is(vm: &Vm, this_id: u32, class: &str) -> bool {
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { class_name, .. }) => clean_class_name(class_name) == class,
        _ => false,
    }
}

pub(crate) fn collection_iterator<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    let start_cursor = if args.len() > 1 { args[1] } else { 0 };
    if receiver_is(vm, this_id, "java/util/concurrent/CopyOnWriteArrayList") {
        if start_cursor as usize > vm.heap.coll_len(this_id).unwrap_or(0) {
            return Err("java.lang.IndexOutOfBoundsException".to_string());
        }
        return Ok(Some(snapshot_iterator(vm, this_id, start_cursor)));
    }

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

pub(crate) fn collection_for_each<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn list_sort<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let comp_id = args.get(1).copied().unwrap_or(0);
    sort_list(vm, this_id, comp_id).map(|()| None)
}

pub(crate) fn function_and_then_apply<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let (first_id, after_id) = match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => (fields.get(crate::vm::FIELD_FIRST).copied().unwrap_or(0), fields.get(crate::vm::FIELD_AFTER).copied().unwrap_or(0)),
        _ => (0, 0),
    };
    let arg0 = args.get(1).copied().unwrap_or(0);
    let mid = invoke_instance_method(vm, first_id, "apply", &[arg0])? as u32;
    Ok(Some(invoke_instance_method(vm, after_id, "apply", &[mid])?))
}

pub(crate) fn function_identity_apply<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(args.get(1).copied().unwrap_or(0) as u64))
}

pub(crate) fn bit_set_get<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn unmodifiable_list<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn unmodifiable_list_size<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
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
        return array_list_size(&mut *vm, identity, args, state);
    }

    if backing_id == this_id {
        return Ok(Some(0));
    }

    Ok(Some(crate::interp::invoke_instance_method(vm, backing_id, crate::vm::METHOD_SIZE, &[])?))

}

pub(crate) fn unmodifiable_list_is_empty<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    Ok(Some(if unmodifiable_list_size(&mut *vm, identity, args, state)? == Some(0) { 1 } else { 0 }))

}

pub(crate) fn unmodifiable_list_get<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn array_list_size<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    if let Some((kind, len)) = vm.heap.coll_kind_len(this_id) {
        if kind == crate::vm::CollKind::Set {
            return Ok(Some(vm.set_size(this_id) as u64));
        }
        return Ok(Some(len as u64));
    }

    if !(state >> 32 & 1 != 0)
        && let Some(size) = dex_collection_size(vm, this_id) {
        return Ok(Some(size));
    }

    Ok(Some(0))

}

pub(crate) fn array_list_is_empty<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    Ok(Some(if array_list_size(&mut *vm, identity, args, state)? == Some(0) { 1 } else { 0 }))

}

pub(crate) fn array_list_get<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let idx = args.get(1).copied().unwrap_or(0);
    if !(state >> 32 & 1 != 0) && !collection_is_backed(vm, this_id) && has_dex_method(vm, this_id, crate::vm::METHOD_GET) {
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

pub(crate) fn hash_map_size<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    sync_descending_view(vm, this_id);
    if !(state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(dex_map_entries(vm, this_id)?.len() as u64));
    }

    Ok(Some(vm.map_size(this_id) as u64))

}

pub(crate) fn hash_map_is_empty<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    Ok(Some(if hash_map_size(&mut *vm, identity, args, state)? == Some(0) { 1 } else { 0 }))

}

pub(crate) fn hash_map_get<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    check_concurrent_map_nulls(vm, this_id, args.get(1).copied().unwrap_or(0), None)?;
    sync_descending_view(vm, this_id);
    let key_id = if (state >> 32 & 1 != 0) && identity.class != "java/util/jar/Attributes" { args.get(1).copied().unwrap_or(0) } else { map_key_for_receiver(vm, this_id, args.get(1).copied().unwrap_or(0)) };
    if !(state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(dex_map_find(vm, this_id, key_id)?.unwrap_or(0) as u64));
    }

    Ok(Some(vm.map_get(this_id, key_id).unwrap_or(0) as u64))

}

pub(crate) fn hash_map_contains_key<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    check_concurrent_map_nulls(vm, this_id, args.get(1).copied().unwrap_or(0), None)?;
    sync_descending_view(vm, this_id);
    let key_id = if (state >> 32 & 1 != 0) && identity.class != "java/util/jar/Attributes" { args.get(1).copied().unwrap_or(0) } else { map_key_for_receiver(vm, this_id, args.get(1).copied().unwrap_or(0)) };
    if !(state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(if dex_map_find(vm, this_id, key_id)?.is_some() { 1 } else { 0 }));
    }

    Ok(Some(if vm.map_contains_key(this_id, key_id) { 1 } else { 0 }))

}

pub(crate) fn hash_set_size<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    Ok(Some(vm.set_size(this_id) as u64))

}

pub(crate) fn hash_set_is_empty<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    Ok(Some(if hash_set_size(&mut *vm, identity, args, state)? == Some(0) { 1 } else { 0 }))

}

pub(crate) fn hash_set_contains<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);

    let elem_id = args.get(1).copied().unwrap_or(0);
    let found = vm.set_contains(this_id, elem_id);

    Ok(Some(if found { 1 } else { 0 }))

}

pub(crate) fn map_get_or_default<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    check_concurrent_map_nulls(vm, this_id, args.get(1).copied().unwrap_or(0), None)?;
    sync_descending_view(vm, this_id);
    let key_id = if (state >> 32 & 1 != 0) && identity.class != "java/util/jar/Attributes" { args.get(1).copied().unwrap_or(0) } else { map_key_for_receiver(vm, this_id, args.get(1).copied().unwrap_or(0)) };
    let default_val = args.get(2).copied().unwrap_or(0);
    if !(state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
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

pub(crate) fn map_put<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, raw_id, MAP_RECEIVERS)?;
    let this_id = resolve_view_id(vm, raw_id);
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if let Some(e) = check_recursive_update(vm, raw_id, this_id) {
        return Err(e);
    }

    sync_descending_view(vm, this_id);
    let key_id = if (state >> 32 & 1 != 0) && identity.class != "java/util/jar/Attributes" { args.get(1).copied().unwrap_or(0) } else { map_key_for_receiver(vm, this_id, args.get(1).copied().unwrap_or(0)) };
    let val_id = args.get(2).copied().unwrap_or(0);
    check_concurrent_map_nulls(vm, this_id, key_id, Some(val_id))?;
    if !(state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        let old = dex_map_get(vm, this_id, key_id)?;
        dex_map_put(vm, this_id, key_id, val_id)?;
        return Ok(Some(old as u64));
    }

    let old = vm.map_put(this_id, key_id, val_id).unwrap_or(0);
    write_descending_view(vm, this_id);
    Ok(Some(old as u64))

}

pub(crate) fn map_put_if_absent<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    let key_id = args.get(1).copied().unwrap_or(0);
    let val_id = args.get(2).copied().unwrap_or(0);
    check_concurrent_map_nulls(vm, this_id, key_id, Some(val_id))?;
    if let Some(e) = check_recursive_update(vm, this_id, this_id) {
        return Err(e);
    }

    if !(state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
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
                if let Some(old) = existing
                    && old != 0 {
                    return Ok(None);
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

pub(crate) fn map_compute_if_absent<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let key_id = args.get(1).copied().unwrap_or(0);
    let func_id = args.get(2).copied().unwrap_or(0);
    map_compute_family(vm, this_id, this_id, "computeIfAbsent", key_id, 0, func_id)
}


// Map.replace(K,V), Map.replace(K,old,new), and
// Map.remove(K,V) for every receiver identity resolution can
// produce. Concurrent receivers reject null key and values;
// other maps follow the Map default and allow them. Equality of
// the expected value is guest equals, through objects_equal.
fn map_replace_remove(vm: &mut Vm, raw_id: u32, this_id: u32, method: &str, key_id: u32, val_id: u32, new_val: Option<u32>) -> Result<Option<u64>, String> {
    if let Some(e) = check_recursive_update(vm, raw_id, this_id) {
        return Err(e);
    }
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    check_concurrent_map_nulls(vm, this_id, key_id, None)?;
    if method == "remove" && val_id == 0 && is_concurrent_map_receiver(vm, this_id) {
        // Concurrent remove(K,V) with a null value is false, not
        // a NullPointerException, in the JDK.
        return Ok(Some(0));
    }
    check_concurrent_map_nulls(vm, this_id, key_id, Some(val_id))?;
    if let Some(new_id) = new_val {
        check_concurrent_map_nulls(vm, this_id, key_id, Some(new_id))?;
    }
    sync_descending_view(vm, this_id);
    let dex_receiver = is_dex_map_receiver(vm, this_id);
    let store_key = map_key_for_receiver(vm, this_id, key_id);
    let existing: Option<u32> = if dex_receiver {
        let present = invoke_instance_method_sig(vm, this_id, "containsKey", &[key_id], Some("(Ljava/lang/Object;)Z"))? != 0;
        if present { Some(dex_map_get(vm, this_id, key_id)?) } else { None }
    } else {
        vm.map_get(this_id, store_key)
    };
    let Some(current) = existing else {
        return Ok(Some(0));
    };
    if (method == "remove" || new_val.is_some()) && !objects_equal(vm, current, val_id) {
        return Ok(Some(0));
    }
    if method == "remove" {
        if dex_receiver {
            dex_map_remove(vm, this_id, key_id)?;
        } else {
            vm.map_remove(this_id, store_key);
            write_descending_view(vm, this_id);
        }
        return Ok(Some(1));
    }
    let replacement = new_val.unwrap_or(val_id);
    if dex_receiver {
        dex_map_put(vm, this_id, key_id, replacement)?;
    } else {
        vm.map_put(this_id, store_key, replacement);
        write_descending_view(vm, this_id);
    }
    Ok(Some(if new_val.is_some() { 1 } else { current as u64 }))
}

fn make_map_entry(vm: &mut Vm, key_id: u32, val_id: u32) -> u32 {
    let mut fields = crate::hash::InternalMap::default();
    fields.insert("key".to_string(), key_id);
    fields.insert("value".to_string(), val_id);
    let id = vm.heap.alloc(DalvikObject::Instance {
        class_name: crate::vm::intern_class_name("Ljava/util/AbstractMap$SimpleEntry;"),
        fields: fields.into(),
    });
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.init_entry(key_id, val_id);
    }
    id
}

// ConcurrentHashMap bulk operations. Guest threads are serialised
// by the interpreter lock, so the parallelism threshold changes
// nothing observable except validation: a null function is a
// NullPointerException, search returns the first non-null result
// in entry order, reduce folds transformed values and skips null
// transforms, and an empty reduce is null. Entry order here is
// insertion order, which the JDK does not specify either.
fn chm_bulk(ctx: &mut NativeCall) -> Result<Option<u64>, String> {
    let this_id = ctx.this();
    ctx.vm.ensure_map(this_id);
    let pairs: Vec<(u32, u32)> = ctx.vm.heap.map_entries(this_id);
    let method = ctx.method;
    if method == "mappingCount" {
        return Ok(Some(pairs.len() as u64));
    }
    // Threshold forms carry a long at args 1 and 2, so the first
    // function sits at arg 3. Plain forEach has it at arg 1.
    let func_at = if method == crate::vm::METHOD_FOR_EACH && ctx.args.len() <= 2 { 1 } else { 3 };
    let func_id = ctx.arg(func_at);
    // Transformer forms take one more reference parameter than
    // plain forms; the signature, not a null second argument,
    // decides which shape this call is.
    let ref_params = ctx.sig.map(|sig| sig.split(')').next().unwrap_or("").matches(';').count()).unwrap_or(0);
    let has_second = method == "reduce" || ref_params >= 3 || (ctx.sig.is_none() && ctx.args.len() > func_at + 1);
    let second_id = if has_second { ctx.arg(func_at + 1) } else { 0 };
    if func_id == 0 || (has_second && second_id == 0) {
        return Err("java.lang.NullPointerException".to_string());
    }
    let is_reduce = method.starts_with("reduce");
    let mut reduced: Option<u32> = None;
    for (k, v) in pairs {
        match method {
            crate::vm::METHOD_FOR_EACH => {
                invoke_instance_method(ctx.vm, func_id, crate::vm::METHOD_ACCEPT, &[k, v])?;
            }
            "forEachKey" | "forEachValue" | "forEachEntry" => {
                if has_second {
                    let input = match method {
                        "forEachKey" => k,
                        "forEachValue" => v,
                        _ => make_map_entry(ctx.vm, k, v),
                    };
                    let transformed = invoke_instance_method(ctx.vm, func_id, "apply", &[input])? as u32;
                    if transformed != 0 {
                        invoke_instance_method(ctx.vm, second_id, crate::vm::METHOD_ACCEPT, &[transformed])?;
                    }
                } else {
                    let arg = match method {
                        "forEachKey" => k,
                        "forEachValue" => v,
                        _ => make_map_entry(ctx.vm, k, v),
                    };
                    invoke_instance_method(ctx.vm, func_id, crate::vm::METHOD_ACCEPT, &[arg])?;
                }
            }
            "search" | "searchKeys" | "searchValues" | "searchEntries" => {
                let found = match method {
                    "search" => invoke_instance_method(ctx.vm, func_id, "apply", &[k, v])? as u32,
                    "searchKeys" => invoke_instance_method(ctx.vm, func_id, "apply", &[k])? as u32,
                    "searchValues" => invoke_instance_method(ctx.vm, func_id, "apply", &[v])? as u32,
                    _ => {
                        let entry = make_map_entry(ctx.vm, k, v);
                        invoke_instance_method(ctx.vm, func_id, "apply", &[entry])? as u32
                    }
                };
                if found != 0 {
                    return Ok(Some(found as u64));
                }
            }
            _ => {
                // reduce family: an optional transformer first,
                // then the reducer folds non-null results.
                let (transformer, reducer) = if has_second {
                    (Some(func_id), second_id)
                } else {
                    (None, func_id)
                };
                let item = match (method, transformer) {
                    ("reduce", Some(t)) => invoke_instance_method(ctx.vm, t, "apply", &[k, v])? as u32,
                    ("reduceKeys", Some(t)) => invoke_instance_method(ctx.vm, t, "apply", &[k])? as u32,
                    ("reduceValues", Some(t)) => invoke_instance_method(ctx.vm, t, "apply", &[v])? as u32,
                    (_, Some(t)) => {
                        let entry = make_map_entry(ctx.vm, k, v);
                        invoke_instance_method(ctx.vm, t, "apply", &[entry])? as u32
                    }
                    ("reduceKeys", None) => k,
                    ("reduceValues", None) => v,
                    _ => make_map_entry(ctx.vm, k, v),
                };
                if item == 0 {
                    continue;
                }
                reduced = Some(match reduced {
                    None => item,
                    Some(acc) => invoke_instance_method(ctx.vm, reducer, "apply", &[acc, item])? as u32,
                });
            }
        }
    }
    if is_reduce {
        return Ok(Some(reduced.unwrap_or(0) as u64));
    }
    if method.starts_with("search") {
        return Ok(Some(0));
    }
    Ok(None)
}

pub(crate) fn hash_set_add<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, raw_id, SET_RECEIVERS)?;
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    let elem_id = args.get(1).copied().unwrap_or(0);
    let declaring = identity.class;
    if is_map_view_no_add(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if elem_id == 0 && matches!(declaring, "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet" | "java/util/EnumSet") {
        return Err("java.lang.NullPointerException".to_string());
    }

    let added = vm.set_add(this_id, elem_id);
    if matches!(declaring, "java/util/TreeSet" | "java/util/concurrent/ConcurrentSkipListSet") && !vm.heap.coll(this_id).is_some_and(|coll| coll.sorted) {
        let comp_id = field_u32(vm, this_id, crate::vm::FIELD_COMPARATOR);
        sort_list(vm, this_id, comp_id)?;
    }

    if added {
        keyset_sync_add(vm, this_id, elem_id);
    }

    Ok(Some(if added { 1 } else { 0 }))

}

pub(crate) fn hash_set_remove<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, raw_id, SET_RECEIVERS)?;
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

fn list_add_checked(vm: &mut crate::vm::Vm, args: &[u32], state: u64, receivers: &[&str]) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, raw_id, receivers)?;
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

pub(crate) fn array_list_add<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    list_add_checked(vm, args, state, ARRAY_LIST_RECEIVERS)
}

pub(crate) fn list_add<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    list_add_checked(vm, args, state, DEQUE_RECEIVERS)
}


pub(crate) fn list_add_last<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, this_id, DEQUE_RECEIVERS)?;
    list_append(vm, this_id, args.get(1).copied().unwrap_or(0));

    Ok(None)

}

pub(crate) fn list_remove_last<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, this_id, DEQUE_RECEIVERS)?;
    if let Some(coll) = vm.heap.coll_mut(this_id) {
        coll.bump_version_truncate();
        let v = coll.elems.pop().unwrap_or(0);
        return Ok(Some(v as u64));
    }

    Ok(Some(0))

}

pub(crate) fn list_init<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, this_id, LIST_RECEIVERS)?;
    if is_unmodifiable_receiver(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if let Some(coll) = vm.heap.ensure_coll(this_id, crate::vm::CollKind::List) {
        coll.bump_version();
        coll.elems.clear();
    }

    Ok(None)

}

pub(crate) fn map_init<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, this_id, MAP_RECEIVERS)?;
    vm.ensure_map(this_id);

    Ok(None)

}

pub(crate) fn arrays_copy_of<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn arrays_as_list<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn new_set_from_map<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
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

pub(crate) fn entry_get_key<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.entry_parts().0 as u64)),
        _ => Ok(Some(0)),
    }

}

pub(crate) fn entry_get_value<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    match vm.heap.get(this_id) {
        Some(DalvikObject::Instance { fields, .. }) => Ok(Some(fields.value_field() as u64)),
        _ => Ok(Some(0)),
    }

}

pub(crate) fn map_remove<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, raw_id, MAP_RECEIVERS)?;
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
    let key_id = if (state >> 32 & 1 != 0) && identity.class != "java/util/jar/Attributes" { args.get(1).copied().unwrap_or(0) } else { map_key_for_receiver(vm, this_id, args.get(1).copied().unwrap_or(0)) };
    check_concurrent_map_nulls(vm, this_id, key_id, None)?;
    if !(state >> 32 & 1 != 0) && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(dex_map_remove_entry(vm, this_id, key_id)? as u64));
    }

    let removed = vm.map_remove(this_id, key_id).unwrap_or(0);
    write_descending_view(vm, this_id);
    Ok(Some(removed as u64))

}

pub(crate) fn noop_init<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, _args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(None)

}

pub(crate) fn empty_list<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, _args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_LIST")))

}

pub(crate) fn empty_set<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, _args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_SET")))

}

pub(crate) fn empty_map<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, _args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(vm.get_static_field("Ljava/util/Collections;", "EMPTY_MAP")))

}

pub(crate) fn bit_set_init<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, this_id, BIT_SET_RECEIVERS)?;
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        match fields.extra.get_mut(crate::vm::FIELD_WORDS_LEN) { Some(v) => *v = 0, None => { fields.extra.insert(crate::vm::FIELD_WORDS_LEN.to_string(), 0); } }
    }

    Ok(None)

}

pub(crate) fn list_clear<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, raw_id, LIST_RECEIVERS)?;
    if is_empty_collection(vm, raw_id) {
        return Ok(None);
    }

    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    if is_unmodifiable(vm, raw_id) || (this_id != raw_id && is_unmodifiable(vm, this_id)) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }

    if identity.class.contains("Set") || vm.heap.coll_is_set(this_id) {
        vm.set_clear(this_id);
        map_view_sync_rebuild(vm, this_id);
        return Ok(None);
    }

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id) {
        fields.clear();
    }

    Ok(None)

}

pub(crate) fn list_remove_first<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, this_id, DEQUE_RECEIVERS)?;
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(this_id)
        && let Some(coll) = fields.coll.as_mut()
        && !coll.elems.is_empty() {
        coll.bump_version();
        return Ok(Some(coll.elems.remove(0) as u64));
    }

    Ok(Some(0))

}

pub(crate) fn set_init<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    check_receiver_unless_exact(vm, state, this_id, SET_RECEIVERS)?;
    if is_unmodifiable_receiver(vm, this_id) {
        return Err("java.lang.UnsupportedOperationException".to_string());
    }
    if let Some(coll) = vm.heap.ensure_coll(this_id, crate::vm::CollKind::List) {
        coll.bump_version();
        coll.elems.clear();
    }
    Ok(None)

}

pub(crate) fn objects_is_null<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(if args.first().copied().unwrap_or(0) == 0 { 1 } else { 0 }))

}

pub(crate) fn objects_non_null<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    Ok(Some(if args.first().copied().unwrap_or(0) != 0 { 1 } else { 0 }))

}

pub(crate) fn objects_require_non_null<'b>(_vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let obj = args.first().copied().unwrap_or(0);
    if obj == 0 {
        return Err("java.lang.NullPointerException: ".to_string());
    }

    Ok(Some(obj as u64))

}

fn object_array_elems_opt(vm: &crate::vm::Vm, id: u32) -> Option<Vec<u32>> {
    match vm.heap.get(id) {
        Some(DalvikObject::Array { data: ArrayData::Object(elems), .. }) => Some(elems.clone()),
        _ => None,
    }
}

// Element equality and hash must dispatch to the guest equals and
// hashCode, as the JDK does. Field comparison is not a substitute:
// a guest class may cache its hash in a field, so two equal objects
// can differ in field state (hash computed vs not yet computed).
pub(crate) fn deep_equals_key(vm: &mut crate::vm::Vm, a: u32, b: u32) -> bool {
    if a == b {
        return true;
    }
    match (object_array_elems_opt(vm, a), object_array_elems_opt(vm, b)) {
        (Some(x), Some(y)) => x.len() == y.len() && x.iter().zip(y.iter()).all(|(&u, &v)| deep_equals_key(vm, u, v)),
        (None, None) => {
            let a_array = matches!(vm.heap.get(a), Some(DalvikObject::Array { .. }));
            let b_array = matches!(vm.heap.get(b), Some(DalvikObject::Array { .. }));
            if a_array || b_array {
                a_array && b_array && crate::native::common::arrays_equal(vm, a, b)
            } else {
                vm.key_equals(a, b)
            }
        }
        _ => false,
    }
}

pub(crate) fn deep_hash_key(vm: &mut crate::vm::Vm, id: u32) -> u32 {
    if id == 0 {
        return 0;
    }
    match object_array_elems_opt(vm, id) {
        Some(elems) => elems.iter().fold(1i32, |r, &e| r.wrapping_mul(31).wrapping_add(deep_hash_key(vm, e) as i32)) as u32,
        None if matches!(vm.heap.get(id), Some(DalvikObject::Array { .. })) => crate::native::common::array_hash(vm, id, true),
        None => vm.key_hash(id),
    }
}

pub(crate) fn objects_equals<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a = args.first().copied().unwrap_or(0);
    let b = args.get(1).copied().unwrap_or(0);

    Ok(Some(if vm.key_equals(a, b) { 1 } else { 0 }))

}

pub(crate) fn objects_hash_code<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let obj = args.first().copied().unwrap_or(0);
    let h = if obj == 0 { 0 } else { vm.key_hash(obj) };

    Ok(Some(h as u64))

}

pub(crate) fn arrays_hash_code<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let arr_id = args.first().copied().unwrap_or(0);
    let h = match object_array_elems_opt(vm, arr_id) {
        Some(elems) => elems.iter().fold(1i32, |r, &e| r.wrapping_mul(31).wrapping_add(if e == 0 { 0 } else { vm.key_hash(e) as i32 })) as u32,
        None => crate::native::common::array_hash(vm, arr_id, false),
    };
    Ok(Some(h as u64))
}

pub(crate) fn arrays_equals<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let a_id = args.first().copied().unwrap_or(0);
    let b_id = args.get(1).copied().unwrap_or(0);
    let eq = match (object_array_elems_opt(vm, a_id), object_array_elems_opt(vm, b_id)) {
        (Some(x), Some(y)) => x.len() == y.len() && x.iter().zip(y.iter()).all(|(&u, &v)| vm.key_equals(u, v)),
        _ => crate::native::common::arrays_equal(vm, a_id, b_id),
    };

    Ok(Some(if eq { 1 } else { 0 }))

}

pub(crate) fn collection_size<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let raw_id = args.first().copied().unwrap_or(0);
    sync_collection_receiver(vm, raw_id);
    let this_id = resolve_view_id(vm, raw_id);
    sync_descending_view(vm, this_id);
    if identity.class.contains("Set") || vm.heap.coll_is_set(this_id) {
        return Ok(Some(vm.set_size(this_id) as u64));
    }

    if let Some(len) = vm.heap.coll_len(this_id) {
        return Ok(Some(len as u64));
    }

    if !(state >> 32 & 1 != 0)
        && let Some(size) = dex_collection_size(vm, this_id) {
        return Ok(Some(size));
    }

    if matches!(identity.class, "java/util/Map" | "java/util/Queue" | "java/util/Deque") && is_dex_map_receiver(vm, this_id) {
        return Ok(Some(dex_map_entries(vm, this_id)?.len() as u64));
    }

    Ok(Some(0))

}

pub(crate) fn resource_bundle_get_object<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let key_id = args.get(1).copied().unwrap_or(0);
    let key = vm.heap.get_string(key_id).unwrap_or("").to_string();
    let mut val_id = 0;

    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get(this_id)
        && let Some(&id) = fields.get(&key) {
        val_id = id;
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

pub(crate) fn key_enumeration_has_more<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let (_, cursor, len) = key_enumeration_state(vm, args);

    Ok(Some(if cursor < len { 1 } else { 0 }))

}

pub(crate) fn key_enumeration_next<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], _state: u64) -> Result<Option<u64>, String> {
    let this_id = args.first().copied().unwrap_or(0);
    let (elements_id, cursor, _) = key_enumeration_state(vm, args);
    let item = match vm.heap.get(elements_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(items), .. }) => items.get(cursor).copied(),
        _ => None,
    };

    match item {
        Some(item_id) => {
            set_field(vm, this_id, crate::vm::FIELD_CURSOR, (cursor + 1) as u32);

            Ok(Some(item_id as u64))
        }
        None => Err("java.util.NoSuchElementException".to_string()),
    }

}

pub(crate) fn collection_is_empty<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    Ok(Some(if collection_size(&mut *vm, identity, args, state)? == Some(0) { 1 } else { 0 }))

}

pub(crate) fn deque_poll_first<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    list_remove_first(&mut *vm, identity, args, state)

}

pub(crate) fn deque_poll_last<'b>(vm: &mut crate::vm::Vm, identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    list_remove_last(&mut *vm, identity, args, state)

}

pub(crate) fn deque_peek_first<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    check_receiver_unless_exact(vm, state, this_id, DEQUE_RECEIVERS)?;
    Ok(Some(vm.heap.coll_get(this_id, 0).unwrap_or(0) as u64))

}

pub(crate) fn deque_peek_last<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    check_receiver_unless_exact(vm, state, this_id, DEQUE_RECEIVERS)?;
    let len = vm.heap.coll_len(this_id).unwrap_or(0);
    if len == 0 {
        return Ok(Some(0));
    }

    Ok(Some(vm.heap.coll_get(this_id, len - 1).unwrap_or(0) as u64))

}

pub(crate) fn bit_set_set<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    check_receiver_unless_exact(vm, state, this_id, BIT_SET_RECEIVERS)?;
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

pub(crate) fn bit_set_set_range<'b>(vm: &mut crate::vm::Vm, _identity: &'b crate::native::call::NativeIdentity<'b>, args: &'b [u32], state: u64) -> Result<Option<u64>, String> {
    let this_id = resolve_view_id(vm, args.first().copied().unwrap_or(0));
    check_receiver_unless_exact(vm, state, this_id, BIT_SET_RECEIVERS)?;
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
