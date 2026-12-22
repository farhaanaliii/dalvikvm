use super::*;
pub(super) fn stream_elems(vm: &Vm, id: u32) -> Vec<u32> {
    match vm.heap.get(id) {
        Some(DalvikObject::Native(NativeResource::Stream(e))) => e.clone(),
        _ => Vec::new(),
    }
}
pub(super) fn prim_kind(clean: &str) -> Option<u8> {
    match clean {
        "java/util/stream/IntStream" => Some(0),
        "java/util/stream/LongStream" => Some(1),
        "java/util/stream/DoubleStream" => Some(2),
        _ => None,
    }
}
// Primitive stream storage is one Vec<u64> plus a kind tag: 0 int
// (zero-extended u32 bits), 1 long, 2 double (f64 bits). A receiver
// of the wrong kind, a non-stream receiver, or null reads as empty,
// exactly as a mismatched storage variant did before.
pub(super) fn prim_vals(vm: &Vm, id: u32, kind: u8) -> Vec<u64> {
    match vm.heap.get(id) {
        Some(DalvikObject::Native(NativeResource::PrimStream(k, v))) if *k == kind => v.clone(),
        _ => Vec::new(),
    }
}
pub(super) fn alloc_stream(vm: &mut Vm, elems: Vec<u32>) -> u32 {
    vm.heap.alloc(DalvikObject::Native(NativeResource::Stream(elems)))
}
pub(super) fn alloc_prim(vm: &mut Vm, kind: u8, vals: Vec<u64>) -> u32 {
    vm.heap.alloc(DalvikObject::Native(NativeResource::PrimStream(kind, vals)))
}

pub(super) fn prim_apply(kind: u8) -> &'static str {
    match kind {
        0 => "applyAsInt",
        1 => "applyAsLong",
        _ => "applyAsDouble",
    }
}

pub(super) fn prim_mask(kind: u8, v: u64) -> u64 {
    if kind == 0 { v as u32 as u64 } else { v }
}

// Callback argument arity is exact: int callbacks take one word,
// long and double callbacks take two words, low first.
pub(super) fn prim_call(vm: &mut Vm, func_id: u32, name: &str, kind: u8, v: u64) -> Result<u64, String> {
    if kind == 0 {
        invoke_instance_method(vm, func_id, name, &[v as u32])
    } else {
        invoke_instance_method(vm, func_id, name, &[v as u32, (v >> 32) as u32])
    }
}

pub(super) fn prim_binary(vm: &mut Vm, func_id: u32, kind: u8, a: u64, b: u64) -> Result<u64, String> {
    if kind == 0 {
        invoke_instance_method(vm, func_id, prim_apply(kind), &[a as u32, b as u32])
    } else {
        invoke_instance_method(vm, func_id, prim_apply(kind), &[a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32])
    }
}

pub(super) fn make_prim_optional(vm: &mut Vm, kind: u8, val: Option<u64>) -> u32 {
    match kind {
        0 => make_optional_int(vm, val.map(|v| v as u32 as i32)),
        1 => make_optional_long(vm, val.map(|v| v as i64)),
        _ => make_optional_double(vm, val.map(f64::from_bits)),
    }
}

pub(super) const SPLITERATOR_ORDERED: u32 = 0x10;
pub(super) const SPLITERATOR_SIZED: u32 = 0x40;
pub(super) const SPLITERATOR_SUBSIZED: u32 = 0x4000;

pub(super) fn alloc_spliterator(vm: &mut Vm, elems: Vec<u32>, characteristics: u32) -> u32 {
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

pub(super) fn spliterator_parts(vm: &Vm, id: u32) -> (Vec<u32>, u32, u32) {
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

pub(super) fn spliterator_set_cursor(vm: &mut Vm, id: u32, cursor: u32) {
    if let Some(DalvikObject::Instance { fields, .. }) = vm.heap.get_mut(id) {
        fields.set_iterator_cursor(cursor, cursor);
    }
}

pub(super) fn collect_spliterator(vm: &mut Vm, spliterator_id: u32) -> Result<Vec<u32>, String> {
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

pub(super) fn object_array_elems(vm: &Vm, arr_id: u32) -> Vec<u32> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Object(ids), .. }) => ids.clone(),
        _ => Vec::new(),
    }
}

pub(super) fn int_array_vals(vm: &Vm, arr_id: u32) -> Vec<u32> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Int(vals), .. }) => vals.iter().map(|&v| v as u32).collect(),
        _ => Vec::new(),
    }
}

pub(super) fn long_array_vals(vm: &Vm, arr_id: u32) -> Vec<u64> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Long(vals), .. }) => vals.iter().map(|&v| v as u64).collect(),
        _ => Vec::new(),
    }
}

pub(super) fn double_array_vals(vm: &Vm, arr_id: u32) -> Vec<u64> {
    match vm.heap.get(arr_id) {
        Some(DalvikObject::Array { data: ArrayData::Double(vals), .. }) => vals.iter().map(|&v| v.to_bits()).collect(),
        _ => Vec::new(),
    }
}


pub(super) fn double_canonical_bits(v: f64) -> u64 {
    if v.is_nan() {
        0x7ff8000000000000
    } else {
        v.to_bits()
    }
}

pub(super) fn stream_key_equal(vm: &mut Vm, a: u32, b: u32) -> bool {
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

pub(super) fn apply_collector(vm: &mut Vm, collector_id: u32, elems: &[u32]) -> Result<u32, String> {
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
        let supplier_id = field_u32(vm, collector_id, "supplierFn");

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

#[cold]
#[inline(never)]
pub(super) fn stream_invoke(clean: &str, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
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

            let id = alloc_prim(ctx.vm, 1, mapped);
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

                mapped.push(res as u32 as u64);
            }

            let id = alloc_prim(ctx.vm, 0, mapped);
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

            let id = alloc_prim(ctx.vm, 2, mapped);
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

        // sum/min/max/average stay separate per kind: their numeric
        // semantics differ and are excluded from the consolidation.
        ("java/util/stream/IntStream", "sum") => {
            let vals = prim_vals(ctx.vm, ctx.this(), 0);
            let sum: i32 = vals.into_iter().map(|v| v as u32 as i32).sum();
            Some(Ok(Some(sum as u32 as u64)))
        }

        ("java/util/stream/IntStream", "min") => {
            let vals = prim_vals(ctx.vm, ctx.this(), 0);
            let id = make_optional_int(ctx.vm, vals.into_iter().map(|v| v as u32 as i32).min());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "max") => {
            let vals = prim_vals(ctx.vm, ctx.this(), 0);
            let id = make_optional_int(ctx.vm, vals.into_iter().map(|v| v as u32 as i32).max());
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/IntStream", "average") => {
            let vals = prim_vals(ctx.vm, ctx.this(), 0);
            let avg = if vals.is_empty() {
                None
            } else {
                let sum: i64 = vals.iter().map(|&v| v as u32 as i32 as i64).sum();
                Some(sum as f64 / vals.len() as f64)
            };

            let id = make_optional_double(ctx.vm, avg);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "sum") => {
            let vals = prim_vals(ctx.vm, ctx.this(), 1);
            let sum: i64 = vals.into_iter().map(|v| v as i64).sum();
            Some(Ok(Some(sum as u64)))
        }

        ("java/util/stream/LongStream", "min") | ("java/util/stream/LongStream", "max") => {
            let vals = prim_vals(ctx.vm, ctx.this(), 1);
            let found = if ctx.method == "min" {
                vals.into_iter().map(|v| v as i64).min()
            } else {
                vals.into_iter().map(|v| v as i64).max()
            };

            let id = make_optional_long(ctx.vm, found);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/LongStream", "average") => {
            let vals = prim_vals(ctx.vm, ctx.this(), 1);
            let avg = if vals.is_empty() {
                None
            } else {
                let sum: i64 = vals.iter().map(|&v| v as i64).sum();
                Some(sum as f64 / vals.len() as f64)
            };

            let id = make_optional_double(ctx.vm, avg);
            Some(Ok(Some(id as u64)))
        }

        ("java/util/stream/DoubleStream", "sum") => {
            let vals = prim_vals(ctx.vm, ctx.this(), 2);
            let sum: f64 = vals.into_iter().map(f64::from_bits).sum();
            Some(Ok(Some(sum.to_bits())))
        }

        ("java/util/stream/DoubleStream", "min") | ("java/util/stream/DoubleStream", "max") => {
            let vals = prim_vals(ctx.vm, ctx.this(), 2);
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
            let vals = prim_vals(ctx.vm, ctx.this(), 2);
            let avg = if vals.is_empty() {
                None
            } else {
                let sum: f64 = vals.iter().map(|&v| f64::from_bits(v)).sum();
                Some(sum / vals.len() as f64)
            };

            let id = make_optional_double(ctx.vm, avg);
            Some(Ok(Some(id as u64)))
        }

        (c, _) => match prim_kind(c) {
            Some(kind) => prim_stream_invoke(kind, ctx),
            None => None,
        },
    }
}


#[cold]
#[inline(never)]
pub(super) fn prim_stream_invoke(kind: u8, ctx: &mut NativeCall) -> Option<Result<Option<u64>, String>> {
    match ctx.method {
        "of" => {
            let vals = if ctx.sig.unwrap_or("").starts_with("([") {
                match kind {
                    0 => int_array_vals(ctx.vm, ctx.arg(0)).into_iter().map(|v| v as u64).collect(),
                    1 => long_array_vals(ctx.vm, ctx.arg(0)),
                    _ => double_array_vals(ctx.vm, ctx.arg(0)),
                }
            } else if kind == 0 {
                vec![ctx.arg(0) as u64]
            } else {
                vec![ctx.arg_u64(0)]
            };

            let id = alloc_prim(ctx.vm, kind, vals);
            Some(Ok(Some(id as u64)))
        }

        "empty" => {
            let id = alloc_prim(ctx.vm, kind, Vec::new());
            Some(Ok(Some(id as u64)))
        }

        "range" | "rangeClosed" => {
            let inclusive = ctx.method == "rangeClosed";
            let mut vals = Vec::new();

            match kind {
                0 => {
                    let mut i = ctx.this() as i32;
                    let end = ctx.arg(1) as i32;
                    while if inclusive { i <= end } else { i < end } {
                        vals.push(i as u32 as u64);
                        i += 1;
                    }
                }

                1 => {
                    let mut i = ctx.arg_u64(0) as i64;
                    let end = ctx.arg_u64(2) as i64;
                    while if inclusive { i <= end } else { i < end } {
                        vals.push(i as u64);
                        i += 1;
                    }
                }

                _ => return None,
            }

            let id = alloc_prim(ctx.vm, kind, vals);
            Some(Ok(Some(id as u64)))
        }

        "map" | "mapToObj" | "mapToInt" | "mapToLong" | "mapToDouble" => {
            let target = match ctx.method {
                "map" => kind,
                "mapToObj" => 3,
                "mapToInt" => 0,
                "mapToLong" => 1,
                _ => 2,
            };

            if target == kind && ctx.method != "map" {
                return None;
            }

            let func_id = ctx.arg(1);
            let vals = prim_vals(ctx.vm, ctx.this(), kind);
            let name = if target == 3 { "apply" } else { prim_apply(target) };
            let mut mapped = Vec::with_capacity(vals.len());

            for v in vals {
                let res = match prim_call(ctx.vm, func_id, name, kind, v) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                mapped.push(prim_mask(target, res));
            }

            let id = if target == 3 {
                alloc_stream(ctx.vm, mapped.into_iter().map(|v| v as u32).collect())
            } else {
                alloc_prim(ctx.vm, target, mapped)
            };

            Some(Ok(Some(id as u64)))
        }

        "filter" => {
            let pred_id = ctx.arg(1);
            let vals = prim_vals(ctx.vm, ctx.this(), kind);
            let mut filtered = Vec::new();

            for v in vals {
                let res = match prim_call(ctx.vm, pred_id, "test", kind, v) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    filtered.push(v);
                }
            }

            let id = alloc_prim(ctx.vm, kind, filtered);
            Some(Ok(Some(id as u64)))
        }

        "skip" | "limit" => {
            let n = ctx.arg_u64(1) as i64;
            if n < 0 {
                return Some(Err("java.lang.IllegalArgumentException".to_string()));
            }

            let vals = prim_vals(ctx.vm, ctx.this(), kind);
            let out: Vec<u64> = if ctx.method == "skip" {
                vals.into_iter().skip(n as usize).collect()
            } else {
                vals.into_iter().take(n as usize).collect()
            };

            let id = alloc_prim(ctx.vm, kind, out);
            Some(Ok(Some(id as u64)))
        }

        "count" => {
            let vals = prim_vals(ctx.vm, ctx.this(), kind);
            Some(Ok(Some(vals.len() as u64)))
        }

        "sorted" => {
            let mut vals = prim_vals(ctx.vm, ctx.this(), kind);
            match kind {
                0 => vals.sort_by_key(|v| *v as u32 as i32),
                1 => vals.sort_by_key(|v| *v as i64),
                _ => vals.sort_by(|a, b| f64::from_bits(*a).total_cmp(&f64::from_bits(*b))),
            }

            let id = alloc_prim(ctx.vm, kind, vals);
            Some(Ok(Some(id as u64)))
        }

        "distinct" => {
            let vals = prim_vals(ctx.vm, ctx.this(), kind);
            let mut seen: Vec<u64> = Vec::new();
            let mut out: Vec<u64> = Vec::new();

            for v in vals {
                let key = if kind == 2 { double_canonical_bits(f64::from_bits(v)) } else { v };
                if !seen.contains(&key) {
                    seen.push(key);
                    out.push(v);
                }
            }

            let id = alloc_prim(ctx.vm, kind, out);
            Some(Ok(Some(id as u64)))
        }

        crate::vm::METHOD_FOR_EACH | "forEachOrdered" => {
            let consumer_id = ctx.arg(1);
            let vals = prim_vals(ctx.vm, ctx.this(), kind);

            for v in vals {
                if let Err(e) = prim_call(ctx.vm, consumer_id, crate::vm::METHOD_ACCEPT, kind, v) {
                    return Some(Err(e));
                }
            }

            Some(ctx.ok_void())
        }

        "anyMatch" | "allMatch" | "noneMatch" => {
            let pred_id = ctx.arg(1);
            let vals = prim_vals(ctx.vm, ctx.this(), kind);
            let mut seen_match = false;
            let mut seen_nonmatch = false;

            for v in vals {
                let res = match prim_call(ctx.vm, pred_id, "test", kind, v) {
                    Ok(r) => r,
                    Err(e) => return Some(Err(e)),
                };

                if res != 0 {
                    seen_match = true;
                    // Only IntStream.anyMatch stopped at the first
                    // match before; long and double scanned every
                    // element. Keep that difference exact.
                    if kind == 0 && ctx.method == "anyMatch" {
                        return Some(Ok(Some(1)));
                    }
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

        "findFirst" | "findAny" => {
            let vals = prim_vals(ctx.vm, ctx.this(), kind);
            let id = make_prim_optional(ctx.vm, kind, vals.into_iter().next());
            Some(Ok(Some(id as u64)))
        }

        "reduce" => {
            let vals = prim_vals(ctx.vm, ctx.this(), kind);
            let sig_prefix = match kind {
                0 => "(Ljava/util/function/IntBinaryOperator;",
                1 => "(Ljava/util/function/LongBinaryOperator;",
                _ => "(Ljava/util/function/DoubleBinaryOperator;",
            };

            if ctx.sig.unwrap_or("").starts_with(sig_prefix) {
                let op_id = ctx.arg(1);
                let mut iter = vals.into_iter();
                let mut acc = match iter.next() {
                    Some(v) => v,

                    None => {
                        let id = make_prim_optional(ctx.vm, kind, None);
                        return Some(Ok(Some(id as u64)));
                    }
                };

                for v in iter {
                    acc = match prim_binary(ctx.vm, op_id, kind, acc, v) {
                        Ok(r) => prim_mask(kind, r),
                        Err(e) => return Some(Err(e)),
                    };
                }

                let id = make_prim_optional(ctx.vm, kind, Some(acc));
                Some(Ok(Some(id as u64)))
            } else {
                let mut acc = if kind == 0 { ctx.arg(1) as u64 } else { ctx.arg_u64(1) };
                let op_id = if kind == 0 { ctx.arg(2) } else { ctx.arg(3) };

                for v in vals {
                    acc = match prim_binary(ctx.vm, op_id, kind, acc, v) {
                        Ok(r) => prim_mask(kind, r),
                        Err(e) => return Some(Err(e)),
                    };
                }

                Some(Ok(Some(acc)))
            }
        }

        "toArray" => {
            let vals = prim_vals(ctx.vm, ctx.this(), kind);
            let (element_type, data) = match kind {
                0 => ("I", ArrayData::Int(vals.into_iter().map(|v| v as u32 as i32).collect())),
                1 => ("J", ArrayData::Long(vals.into_iter().map(|v| v as i64).collect())),
                _ => ("D", ArrayData::Double(vals.into_iter().map(f64::from_bits).collect())),
            };

            let id = ctx.vm.heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name(element_type),
                data,
            });

            Some(Ok(Some(id as u64)))
        }

        "boxed" => {
            let vals = prim_vals(ctx.vm, ctx.this(), kind);
            let boxed_class = match kind {
                0 => "Ljava/lang/Integer;",
                1 => "Ljava/lang/Long;",
                _ => "Ljava/lang/Double;",
            };

            let mut elems = Vec::with_capacity(vals.len());
            for v in vals {
                let mut fields = crate::hash::InternalMap::default();
                fields.insert(crate::vm::FIELD_VALUE.to_string(), v as u32);
                if kind != 0 {
                    fields.insert(crate::vm::FIELD_VALUE_HIGH.to_string(), (v >> 32) as u32);
                }

                let id = ctx.vm.heap.alloc(DalvikObject::Instance {
                    class_name: crate::vm::intern_class_name(boxed_class),
                    fields: fields.into(),
                });

                elems.push(id);
            }

            let id = alloc_stream(ctx.vm, elems);
            Some(Ok(Some(id as u64)))
        }

        _ => None,
    }
}
